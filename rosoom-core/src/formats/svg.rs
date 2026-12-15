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
        let b = n.abs_bounding_box();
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
                        st.width().get() <= 1024. && st.dasharray().is_none(),
                        "unsafe SVG stroke"
                    )
                }
            }
            usvg::Node::Image(_) => bail!("SVG image disabled"),
        }
    }
    Ok(())
}
pub fn load(d: &mut Document, s: &str, root: Node) -> Result<()> {
    ensure!(
        s.len() <= 32768 && root.descendants().count() <= 2000,
        "SVG size limit"
    );
    let mut p = Page::new("SVG", 1., 1.);
    for n in root.descendants().filter(Node::is_element) {
        ensure!(
            matches!(
                tag(n),
                "svg"
                    | "g"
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
            // Bound numeric tokens before usvg computes derived boxes and strokes.
            if matches!(
                a.name(),
                "d" | "points"
                    | "transform"
                    | "viewBox"
                    | "width"
                    | "height"
                    | "x"
                    | "y"
                    | "r"
                    | "rx"
                    | "ry"
                    | "stroke-width"
                    | "font-size"
            ) {
                let mut it = v.char_indices().peekable();
                while let Some((start, c)) = it.next() {
                    if !c.is_ascii_digit() && c != '.' {
                        continue;
                    }
                    while it
                        .peek()
                        .is_some_and(|(_, c)| c.is_ascii_digit() || *c == '.')
                    {
                        it.next();
                    }
                    if it.peek().is_some_and(|(_, c)| *c == 'e') {
                        it.next();
                        if it.peek().is_some_and(|(_, c)| matches!(c, '+' | '-')) {
                            it.next();
                        }
                        while it.peek().is_some_and(|(_, c)| c.is_ascii_digit()) {
                            it.next();
                        }
                    }
                    let end = it.peek().map(|(i, _)| *i).unwrap_or(v.len());
                    let token = &v[start..end];
                    ensure!(
                        token.parse::<f64>().is_ok_and(|n| n <= 10000.),
                        "invalid SVG number"
                    );
                }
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
    p.items.insert(0, Item::Svg(Arc::new(t)));
    push_page(d, p)?;
    Ok(())
}
