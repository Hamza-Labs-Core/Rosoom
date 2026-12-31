// SPDX-License-Identifier: MPL-2.0
use super::*;
use std::sync::OnceLock;
use usvg::fontdb::{Database, Family};

/// Maximum number of font files accepted by [`SvgFonts::from_bytes`].
pub const MAX_SVG_FONT_FILES: usize = 32;
/// Maximum aggregate font bytes accepted by [`SvgFonts::from_bytes`].
pub const MAX_SVG_FONT_BYTES: usize = 32 * 1024 * 1024;
/// Maximum total font faces (including TrueType collections) accepted by [`SvgFonts::from_bytes`].
pub const MAX_SVG_FONT_FACES: usize = 64;

/// Reusable, in-memory fonts for standalone SVG attachments.
#[derive(Clone)]
pub struct SvgFonts(Arc<Database>);

fn declared_font_faces(bytes: &[u8]) -> Result<usize> {
    ensure!(!bytes.is_empty(), "empty SVG font");
    if bytes.starts_with(b"ttcf") {
        ensure!(bytes.len() >= 12, "truncated SVG font collection");
        let declared = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        ensure!(
            declared > 0 && declared <= MAX_SVG_FONT_FACES as u32,
            "SVG font collection face limit"
        );
        let declared = declared as usize;
        let min_header = 12usize
            .checked_add(declared.saturating_mul(4))
            .context("SVG font collection header overflow")?;
        ensure!(bytes.len() >= min_header, "truncated SVG font collection");
        Ok(declared)
    } else {
        Ok(1)
    }
}

impl SvgFonts {
    /// Load trusted font files in order. The first family is the fallback for
    /// missing or unspecified SVG families. Each file must supply a valid face
    /// within [`MAX_SVG_FONT_FILES`], [`MAX_SVG_FONT_BYTES`], and [`MAX_SVG_FONT_FACES`].
    pub fn from_bytes(files: impl IntoIterator<Item = Vec<u8>>) -> Result<Self> {
        let files = files.into_iter();
        ensure!(
            files.size_hint().0 <= MAX_SVG_FONT_FILES,
            "SVG font file limit"
        );
        let mut db = Database::new();
        let mut file_count = 0usize;
        let mut total_bytes = 0usize;
        let mut declared_faces = 0usize;
        for bytes in files {
            file_count += 1;
            ensure!(file_count <= MAX_SVG_FONT_FILES, "SVG font file limit");
            total_bytes = total_bytes
                .checked_add(bytes.len())
                .filter(|&n| n <= MAX_SVG_FONT_BYTES)
                .context("SVG font byte limit")?;
            let faces = declared_font_faces(&bytes)?;
            declared_faces = declared_faces
                .checked_add(faces)
                .filter(|&n| n <= MAX_SVG_FONT_FACES)
                .context("SVG font face limit")?;
            let count = db.len();
            db.load_font_data(bytes);
            ensure!(
                db.len() > count && db.len() <= MAX_SVG_FONT_FACES,
                "invalid SVG font"
            );
        }
        let family = db
            .faces()
            .next()
            .and_then(|face| face.families.first())
            .context("missing SVG font family")?
            .0
            .clone();
        // usvg appends the generic serif family to every font query.
        db.set_serif_family(family);
        Ok(Self(Arc::new(db)))
    }

    /// As [`crate::parse`], using only these fonts for SVG text.
    pub fn parse(&self, bytes: &[u8]) -> Result<Document> {
        super::parse_impl(bytes, Some(self))
    }
}

pub fn options() -> usvg::Options<'static> {
    static FONTS: OnceLock<Arc<Database>> = OnceLock::new();
    let db = FONTS.get_or_init(|| {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut db = Database::new();
            db.load_system_fonts();
            Arc::new(db)
        }
        #[cfg(target_arch = "wasm32")]
        Arc::default()
    });
    let family = if cfg!(target_os = "linux") {
        "DejaVu Sans"
    } else {
        "Arial"
    };
    svg_options(db, family)
}

fn svg_options(db: &Arc<Database>, family: &str) -> usvg::Options<'static> {
    usvg::Options {
        fontdb: db.clone(),
        font_family: family.into(),
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    }
}
fn validate(g: &usvg::Group, budget: &mut usize, embedded: bool) -> Result<()> {
    ensure!(
        g.blend_mode() == usvg::BlendMode::Normal,
        "unsupported blend"
    );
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
            usvg::Node::Group(group) => validate(group, budget, embedded)?,
            usvg::Node::Text(t) => validate(t.flattened(), budget, embedded)?,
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
                    let dash_ok = match st.dasharray() {
                        None => true,
                        Some(arr) => {
                            embedded
                                && !arr.is_empty()
                                && arr.len() <= 32
                                && arr
                                    .iter()
                                    .all(|v| v.is_finite() && *v >= 0.5 && *v <= 10000.)
                        }
                    };
                    ensure!(
                        st.width().get() * scale <= 1024.
                            && st.miterlimit().get() <= 32.
                            && dash_ok,
                        "unsafe SVG stroke"
                    )
                }
            }
            usvg::Node::Image(image) => {
                ensure!(
                    matches!(image.kind(), usvg::ImageKind::PNG(_)),
                    "unsupported image"
                );
            }
        }
    }
    Ok(())
}
// Largest singular value, including shear.
pub fn max_scale(t: Transform) -> f32 {
    ((t.sx + t.sy).hypot(t.kx - t.ky) + (t.sx - t.sy).hypot(t.kx + t.ky)) * 0.5
}
// Replace CSS comments with a space, as a CSS tokenizer does. An unclosed
// comment runs to the end of the value.
fn uncomment(v: &str) -> std::borrow::Cow<'_, str> {
    if !v.contains("/*") {
        return v.into();
    }
    let mut out = String::with_capacity(v.len());
    let mut rest = v;
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        out.push(' ');
        rest = rest[i + 2..].find("*/").map_or("", |j| &rest[i + j + 4..]);
    }
    out.push_str(rest);
    out.into()
}
fn numbers(v: &str) -> Result<()> {
    let v = &*uncomment(v);
    let b = v.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'#' {
            i += 1;
            while i < b.len()
                && !matches!(
                    b[i],
                    b')' | b'\'' | b'"' | b';' | b',' | b' ' | b'\t' | b'\n'
                )
            {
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
    chars: &mut usize,
) -> Result<()> {
    ensure!(depth <= 64 && *left > 0, "SVG expansion depth or count");
    *left -= 1;
    for child in n.children().filter(Node::is_text) {
        let value = child.text().unwrap_or_default();
        *chars = chars
            .checked_sub(value.chars().count())
            .context("SVG text expansion limit")?;
        *bytes = bytes
            .checked_sub(value.len())
            .context("SVG expansion bytes")?;
    }
    *bytes = bytes
        .checked_sub(n.attributes().map(|a| a.value().len()).sum::<usize>())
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
            expansion(target, ids, depth + 1, left, bytes, chars)?;
        }
    }
    for child in n.children().filter(Node::is_element) {
        expansion(child, ids, depth + 1, left, bytes, chars)?
    }
    Ok(())
}
pub(super) fn load(d: &mut Document, s: &str, root: Node, fonts: Option<&SvgFonts>) -> Result<()> {
    ensure!(
        s.len() <= XML_LIMIT && root.descendants().count() <= 30000,
        "SVG size limit"
    );
    let mut ids = HashMap::new();
    for n in root.descendants().filter(Node::is_element) {
        for a in n.attributes().filter(|a| a.name() == "id") {
            ensure!(ids.insert(a.value(), n).is_none(), "duplicate SVG id");
        }
    }
    // Validate every reference before handing the document to usvg.
    // References inside a reusable group can multiply work recursively.
    // Only allow the larger, still metered budget for one-level instances.
    let mut references = false;
    let mut flat_uses = true;
    for n in root
        .descendants()
        .filter(|n| n.is_element() && field(*n, "href").is_some())
    {
        if matches!(tag(n), "use" | "linearGradient" | "radialGradient") {
            references = true;
            if tag(n) != "use" || n.ancestors().any(|a| field(a, "id").is_some()) {
                flat_uses = false;
                break;
            }
        }
    }
    let (mut nodes, mut bytes) = if references && flat_uses {
        (30000, MAX)
    } else if references {
        (4000, crate::cloud::MAX_ART_BYTES)
    } else {
        (30000, XML_LIMIT)
    };
    expansion(root, &ids, 0, &mut nodes, &mut bytes, &mut 16384)?;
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
    let embedded = root.attribute("data-rosoom-export") == Some("1");
    let mut raster_budget = 32 * 1024 * 1024usize;
    let effect = |n: Node| {
        matches!(tag(n), "clipPath" | "mask" | "pattern" | "marker")
            || (embedded && tag(n) == "style")
    };
    // Check and report the original tree: the effects removed below can hold
    // scripts and external references too.
    for n in root.descendants().filter(Node::is_element) {
        // A resource inside an effect is reported without a place on the page.
        let mut hidden = Page::new("", 1., 1.);
        let inside = n.ancestors().any(effect);
        if embedded && tag(n) == "style" {
            let css = n.text().unwrap_or_default().to_ascii_lowercase();
            ensure!(
                !css.contains("url(") && !css.contains("@import"),
                "unsafe SVG style"
            );
            numbers(&css)?;
        }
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
                    | "clipPath"
                    | "mask"
                    | "pattern"
                    | "marker"
            ) || (embedded && tag(n) == "style"),
            "unsupported SVG element {}",
            tag(n)
        );
        ensure!(tag(n) != "svg" || n == root, "nested viewport");
        for a in n.attributes() {
            // The name of a layer can be any words, and nothing reads them.
            if embedded && a.namespace() == Some(crate::write::INKSCAPE) && a.name() == "label" {
                continue;
            }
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
                    | "rotate"
                    | "baseline-shift"
                    | "letter-spacing"
                    | "word-spacing"
                    | "textLength"
            ) {
                numbers(&v)?;
            }
            if embedded && a.name() == "stroke-dasharray" {
                numbers(&v)?;
                let vals: Vec<f64> = v
                    .split(|c: char| c == ',' || c.is_ascii_whitespace())
                    .filter(|s| !s.is_empty())
                    .map(str::parse::<f64>)
                    .collect::<std::result::Result<_, _>>()?;
                ensure!(
                    !vals.is_empty()
                        && vals.len() <= 32
                        && vals
                            .iter()
                            .all(|x| x.is_finite() && (0.5..=10000.).contains(x)),
                    "unsafe SVG style"
                );
            } else {
                ensure!(
                    !v.contains("var(")
                        && !v.contains("stroke-dasharray")
                        && a.name() != "stroke-dasharray",
                    "unsafe SVG style"
                );
            }
            if a.name() == "gradientTransform" {
                let t = a.value().parse::<svgtypes::Transform>()?;
                let t =
                    Transform::from_row(t.a as _, t.b as _, t.c as _, t.d as _, t.e as _, t.f as _);
                ensure!(
                    t.is_valid()
                        && max_scale(t) <= 10000.
                        && t.tx.abs() <= 100000.
                        && t.ty.abs() <= 100000.,
                    "gradient transform"
                );
            }
            for (i, _) in v.match_indices("url(") {
                let url = a.value()[i + 4..]
                    .split(')')
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .trim_matches(['\'', '"']);
                if !url.starts_with('#') {
                    let page = if inside { &mut hidden } else { &mut p };
                    reference(d, page, Box2::new(0., 0., 24., 24.), url, false)?
                }
            }
            if a.name() == "href" && embedded && tag(n) == "image" {
                use base64::{Engine, engine::general_purpose::STANDARD};
                let payload = a
                    .value()
                    .strip_prefix("data:image/png;base64,")
                    .context("only embedded PNG images")?;
                // A vector definition elsewhere on the page may be reused,
                // but the PNG itself must never be a use target or inside one.
                ensure!(
                    !inside && (!references || !n.ancestors().any(|a| field(a, "id").is_some())),
                    "image references"
                );
                let png = crate::cloud::Raster::decode(&STANDARD.decode(payload)?)?;
                raster_budget = raster_budget
                    .checked_sub(png.memory())
                    .context("image memory budget")?;
                continue;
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
                let coord = |key, axis, fallback| {
                    field(target, key)
                        .and_then(|v| {
                            if let Some(pct) = v.strip_suffix('%') {
                                Some(num(pct).ok()? * val(root, axis, 100.).ok()? / 100.)
                            } else {
                                num(v).ok()
                            }
                        })
                        .unwrap_or(fallback)
                        .clamp(-100000., 100000.)
                };
                let b = Box2::new(
                    coord("x", "width", 0.),
                    coord("y", "height", 0.),
                    coord("width", "width", 24.).max(0.),
                    coord("height", "height", 24.).max(0.),
                );
                let page = if inside { &mut hidden } else { &mut p };
                reference(d, page, b, a.value(), tag(n) == "a")?;
            }
        }
    }
    ensure!(
        root.attribute("width")
            .is_none_or(|w| !matches!(w, "0" | "0px")),
        "empty SVG"
    );
    // Remove unsupported resources before resource resolution, including their
    // descendants. Substitute a neutral paint for a referenced pattern.
    let clean;
    let document;
    let source = if root.descendants().any(effect) {
        let mut edits = Vec::new();
        for n in root.descendants().filter(Node::is_element) {
            if n.ancestors().skip(1).any(effect) {
                continue;
            }
            if tag(n) == "use"
                && field(n, "href")
                    .and_then(|v| v.strip_prefix('#'))
                    .and_then(|id| ids.get(id))
                    .is_some_and(|target| target.ancestors().any(effect))
            {
                edits.push((n.range(), String::new()));
                continue;
            }
            if effect(n) {
                let replacement = if let Some(id) = field(n, "id").filter(|_| tag(n) == "pattern") {
                    let id = id
                        .replace('&', "&amp;")
                        .replace('"', "&quot;")
                        .replace('<', "&lt;");
                    format!(
                        r#"<linearGradient xmlns="http://www.w3.org/2000/svg" id="{id}"><stop stop-color="gray" stop-opacity=".22"/></linearGradient>"#
                    )
                } else {
                    String::new()
                };
                edits.push((n.range(), replacement));
            } else {
                for a in n.attributes().filter(|a| {
                    matches!(
                        a.name(),
                        "mask"
                            | "clip-path"
                            | "marker"
                            | "marker-start"
                            | "marker-mid"
                            | "marker-end"
                    )
                }) {
                    edits.push((a.range(), String::new()))
                }
            }
        }
        let mut rewritten = s.to_owned();
        let mut end = s.len();
        for (range, value) in edits.into_iter().rev() {
            ensure!(range.end <= end, "overlapping SVG effects");
            end = range.start;
            rewritten.replace_range(range, &value)
        }
        clean = rewritten;
        document = xml(&clean)?;
        &document
    } else {
        root.document()
    };
    let mut opts = match fonts {
        Some(SvgFonts(db)) => svg_options(db, db.family_name(&Family::Serif)),
        None => options(),
    };
    if embedded {
        opts.image_href_resolver.resolve_data =
            Box::new(|mime, bytes, _| (mime == "image/png").then_some(usvg::ImageKind::PNG(bytes)));
    }
    let t = usvg::Tree::from_xmltree(source, &opts)?;
    ensure!(
        t.size().width() <= 10000.
            && t.size().height() <= 10000.
            && t.patterns().is_empty()
            && t.filters().is_empty()
            && t.masks().is_empty()
            && t.clip_paths().is_empty(),
        "SVG layer limit"
    );
    validate(t.root(), &mut 250000, embedded)?;
    p.width = t.size().width();
    p.height = t.size().height();
    p.items.insert(0, Item::Svg(SvgTree(Arc::new(t))));
    push_page(d, p)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_fonts_rejects_excess_file_count() {
        let files = vec![vec![0u8; 16]; MAX_SVG_FONT_FILES + 1];
        let err = SvgFonts::from_bytes(files).err().expect("expected error");
        assert!(
            err.to_string().contains("file limit"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn svg_fonts_rejects_empty_font() {
        let err = SvgFonts::from_bytes([Vec::new()])
            .err()
            .expect("expected error");
        assert!(
            err.to_string().contains("empty SVG font"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn svg_fonts_rejects_excess_total_bytes() {
        let oversized = vec![0u8; MAX_SVG_FONT_BYTES + 1];
        let err = SvgFonts::from_bytes([oversized])
            .err()
            .expect("expected error");
        assert!(
            err.to_string().contains("byte limit"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn svg_fonts_rejects_oversized_ttcf_face_count() {
        let mut header = Vec::from(*b"ttcf");
        header.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        header.extend_from_slice(&u32::MAX.to_be_bytes());
        let err = SvgFonts::from_bytes([header])
            .err()
            .expect("expected error");
        assert!(
            err.to_string().contains("face limit"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn svg_fonts_rejects_zero_ttcf_face_count() {
        let mut header = Vec::from(*b"ttcf");
        header.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        header.extend_from_slice(&0u32.to_be_bytes());
        let err = SvgFonts::from_bytes([header])
            .err()
            .expect("expected error");
        assert!(
            err.to_string().contains("face limit"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn svg_fonts_rejects_truncated_ttcf_table() {
        let mut header = Vec::from(*b"ttcf");
        header.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        header.extend_from_slice(&(MAX_SVG_FONT_FACES as u32).to_be_bytes());
        let err = SvgFonts::from_bytes([header])
            .err()
            .expect("expected error");
        assert!(
            err.to_string().contains("truncated"),
            "unexpected error: {err}"
        );
    }
}
