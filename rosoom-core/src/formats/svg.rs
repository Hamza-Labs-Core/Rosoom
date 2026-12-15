// SPDX-License-Identifier: MPL-2.0
use super::*;
use std::sync::OnceLock;
pub fn options() -> usvg::Options<'static> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    let db = FONTS.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        Arc::new(db)
    });
    usvg::Options {
        fontdb: db.clone(),
        font_family: if cfg!(target_os = "linux") {
            "DejaVu Sans"
        } else {
            "Arial"
        }
        .into(),
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    }
}
fn validate(g: &usvg::Group, budget: &mut usize) -> Result<()> {
    ensure!(!g.should_isolate(), "SVG compositing layer disabled");
    for n in g.children() {
        let t = n.abs_transform();
        let scale = max_scale(t);
        ensure!(t.is_valid() && scale <= 10000., "SVG transform scale");
        let b = n.abs_stroke_bounding_box();
        ensure!(
            [b.x(), b.y(), b.width(), b.height()]
                .iter()
                .all(|x| x.is_finite() && x.abs() <= 100000.),
            "SVG bounds"
        );
        match n {
            usvg::Node::Group(group) => validate(group, budget)?,
            usvg::Node::Text(t) => validate(t.flattened(), budget)?,
            usvg::Node::Path(p) => {
                *budget = budget
                    .checked_sub(p.data().points().len())
                    .context("SVG path limit")?;
                ensure!(
                    p.data()
                        .points()
                        .iter()
                        .all(|pt| pt.x.abs() <= 100000. && pt.y.abs() <= 100000.),
                    "unsafe path coordinates"
                );
                if let Some(st) = p.stroke() {
                    ensure!(
                        st.width().get() * scale <= 1024.
                            && st.miterlimit().get() <= 32.
                            && st.dasharray().is_none(),
                        "unsafe SVG stroke"
                    )
                }
            }
            usvg::Node::Image(_) => bail!("SVG image disabled"),
        }
    }
    Ok(())
}
// Largest singular value, including shear.
pub fn max_scale(t: Transform) -> f32 {
    ((t.sx + t.sy).hypot(t.kx - t.ky) + (t.sx - t.sy).hypot(t.kx + t.ky)) * 0.5
}
fn numbers(v: &str) -> Result<()> {
    let b = v.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'#' {
            i += 1;
            while i < b.len() && b[i].is_ascii_hexdigit() {
                i += 1
            }
            continue;
        }
        if !b[i].is_ascii_digit() && !(b[i] == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            i += 1;
            continue;
        }
        let start = i;
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1
        }
        if b.get(i) == Some(&b'.') {
            i += 1;
            while b.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1
            }
        }
        if b.get(i) == Some(&b'e') {
            let j = i + 1 + usize::from(matches!(b.get(i + 1), Some(b'+' | b'-')));
            if b.get(j).is_some_and(u8::is_ascii_digit) {
                i = j;
                while b.get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1
                }
            }
        }
        ensure!(
            v[start..i].parse::<f64>().is_ok_and(|n| n <= 10000.),
            "invalid SVG number"
        );
    }
    Ok(())
}
// Walk the expansion before usvg follows references, counting every instance.
fn expansion<'a, 'b>(
    n: Node<'a, 'b>,
    ids: &HashMap<&str, Node<'a, 'b>>,
    depth: usize,
    left: &mut usize,
    bytes: &mut usize,
) -> Result<()> {
    ensure!(depth <= 64 && *left > 0, "SVG expansion depth or count");
    *left -= 1;
    *bytes = bytes
        .checked_sub(
            n.attributes().map(|a| a.value().len()).sum::<usize>() + n.text().map_or(0, str::len),
        )
        .context("SVG expansion bytes")?;
    if matches!(tag(n), "use" | "linearGradient" | "radialGradient") {
        ensure!(
            n.attributes().filter(|a| a.name() == "href").count() <= 1,
            "ambiguous SVG reference"
        );
        if let Some(href) = field(n, "href") {
            let id = href.strip_prefix('#').context("external SVG reference")?;
            let target = *ids.get(id).context("missing SVG reference")?;
            ensure!(
                tag(n) == "use" || matches!(tag(target), "linearGradient" | "radialGradient"),
                "gradient target"
            );
            expansion(target, ids, depth + 1, left, bytes)?;
        }
    }
    for child in n.children().filter(Node::is_element) {
        expansion(child, ids, depth + 1, left, bytes)?
    }
    Ok(())
}
pub fn load(d: &mut Document, s: &str, root: Node) -> Result<()> {
    ensure!(
        s.len() <= 32768 && root.descendants().count() <= 2000,
        "SVG size limit"
    );
    let ids: HashMap<_, _> = root
        .descendants()
        .filter_map(|n| Some((field(n, "id")?, n)))
        .collect();
    expansion(root, &ids, 0, &mut 4000, &mut 262144)?;
    if let Some(v) = field(root, "viewBox") {
        let values = v
            .split(|c: char| c == ',' || c.is_ascii_whitespace())
            .filter(|s| !s.is_empty())
            .map(str::parse::<f64>)
            .collect::<Result<Vec<_>, _>>()?;
        ensure!(values.len() == 4, "invalid viewBox");
        for (i, k) in [(2, "width"), (3, "height")] {
            let size = field(root, k).and_then(|s| num(s).ok()).unwrap_or(1.);
            ensure!(
                values[i] >= 0.0001 && size as f64 / values[i] <= 10000.,
                "viewBox scale"
            )
        }
    }
    let mut p = Page::new("SVG", 1., 1.);
    for n in root.descendants().filter(Node::is_element) {
        ensure!(
            matches!(
                tag(n),
                "svg"
                    | "g"
                    | "use"
                    | "symbol"
                    | "defs"
                    | "title"
                    | "desc"
                    | "path"
                    | "rect"
                    | "circle"
                    | "ellipse"
                    | "line"
                    | "polyline"
                    | "polygon"
                    | "linearGradient"
                    | "radialGradient"
                    | "stop"
                    | "text"
                    | "tspan"
                    | "image"
                    | "a"
                    | "metadata"
            ),
            "unsupported SVG element {}",
            tag(n)
        );
        ensure!(tag(n) != "svg" || n == root, "nested viewport");
        for a in n.attributes() {
            let v = a.value().to_ascii_lowercase();
            if matches!(
                a.name(),
                "d" | "style"
                    | "points"
                    | "transform"
                    | "gradientTransform"
                    | "viewBox"
                    | "width"
                    | "height"
                    | "x"
                    | "y"
                    | "r"
                    | "rx"
                    | "ry"
                    | "x1"
                    | "y1"
                    | "x2"
                    | "y2"
                    | "cx"
                    | "cy"
                    | "fx"
                    | "fy"
                    | "fr"
                    | "dx"
                    | "dy"
                    | "stroke-width"
                    | "stroke-miterlimit"
                    | "font-size"
            ) {
                numbers(&v)?;
            }
            ensure!(
                !v.contains("var(")
                    && !v.contains("stroke-dasharray")
                    && a.name() != "stroke-dasharray",
                "unsafe SVG style"
            );
            if v.contains("url(") && !v.contains("url(#") {
                reference(d, &mut p, Box2::new(0., 0., 24., 24.), a.value(), false)?
            }
            if a.name() == "href" {
                if matches!(tag(n), "use" | "linearGradient" | "radialGradient") {
                    continue;
                }
                ensure!(matches!(tag(n), "image" | "a"), "reference chain");
                let target = if tag(n) == "a" {
                    n.first_element_child().unwrap_or(n)
                } else {
                    n
                };
                let b = Box2::new(
                    val(target, "x", 0.)?,
                    val(target, "y", 0.)?,
                    val(target, "width", 24.)?,
                    val(target, "height", 24.)?,
                );
                reference(d, &mut p, b, a.value(), tag(n) == "a")?;
            }
        }
    }
    ensure!(
        root.attribute("width")
            .is_none_or(|w| !matches!(w, "0" | "0px")),
        "empty SVG"
    );
    let t = usvg::Tree::from_xmltree(root.document(), &options())?;
    ensure!(
        t.size().width() <= 10000.
            && t.size().height() <= 10000.
            && t.patterns().is_empty()
            && t.filters().is_empty()
            && t.masks().is_empty()
            && t.clip_paths().is_empty(),
        "SVG layer limit"
    );
    validate(t.root(), &mut 250000)?;
    p.width = t.size().width();
    p.height = t.size().height();
    p.items.insert(0, Item::Svg(SvgTree(Arc::new(t))));
    push_page(d, p)?;
    Ok(())
}
