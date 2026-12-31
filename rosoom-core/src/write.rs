// SPDX-License-Identifier: MPL-2.0
//! Deterministic, injection-safe `.svg` and multi-page `.drawio` (`<mxfile>`) serializers.

use crate::edit::{DiagramSession, NodeKind};
use crate::{Box2, Color};
use anyhow::{Context, Result, ensure};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
};

fn escape_xml_text(s: &str, out: &mut String) {
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
}

fn optional_attr(name: &str, value: Option<&str>, out: &mut String) {
    if let Some(value) = value {
        out.push(' ');
        out.push_str(name);
        out.push_str("=\"");
        escape_xml_attr(value, out);
        out.push('"');
    }
}

/// XML attribute escaping that also encodes `\n`, `\r`, `\t` as numeric character references
/// so XML attribute-value normalization never collapses multiline labels.
pub(crate) fn escape_xml_attr(s: &str, out: &mut String) {
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\t' => out.push_str("&#9;"),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
}

fn hex_rgba(c: Color) -> (String, f32) {
    (
        format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]),
        f32::from(c[3]) / 255.0,
    )
}

fn write_svg_path_d(path: &crate::Path, out: &mut String) {
    use usvg::tiny_skia_path::PathSegment;
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(p) => out.push_str(&format!("M{:.2} {:.2} ", p.x, p.y)),
            PathSegment::LineTo(p) => out.push_str(&format!("L{:.2} {:.2} ", p.x, p.y)),
            PathSegment::QuadTo(a, b) => {
                out.push_str(&format!("Q{:.2} {:.2} {:.2} {:.2} ", a.x, a.y, b.x, b.y))
            }
            PathSegment::CubicTo(a, b, c) => out.push_str(&format!(
                "C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} ",
                a.x, a.y, b.x, b.y, c.x, c.y
            )),
            PathSegment::Close => out.push_str("Z "),
        }
    }
}

// Emit connector & arrowhead geometry directly from `crate::arrow::build_connector`,
// ensuring screen, PNG, SVG, and PDF share the exact same curves, fitted dashes,
// arrowheads, diamond merges, and transparent label gaps.
fn svg_connector(
    out: &mut String,
    pts: &[(f32, f32)],
    stroke: &crate::Stroke,
    color: &str,
    alpha: f32,
    flow: Option<(usize, f32)>,
) -> Result<()> {
    let mut geom_stroke = stroke.clone();
    if flow.is_some() {
        geom_stroke.dash.clear();
    }
    let mut built = crate::arrow::build_geometry(pts, &geom_stroke, None, false, 1)?;
    // The SVG reader bounds individual numeric literals. Keep long shafts
    // and their arrowheads in the same local coordinate system.
    let extent = built
        .shaft_paths
        .iter()
        .chain(&built.head_fills)
        .chain(&built.head_strokes)
        .chain(built.head_blanks.iter().flatten())
        .map(|path| {
            let b = path.bounds();
            b.left()
                .abs()
                .max(b.right().abs())
                .max(b.top().abs())
                .max(b.bottom().abs())
        })
        .fold(0_f32, f32::max);
    let unit = (extent / 10000.).ceil().max(1.);
    if unit > 1. {
        let tf = crate::Transform::from_scale(1. / unit, 1. / unit);
        for path in built
            .shaft_paths
            .iter_mut()
            .chain(&mut built.head_fills)
            .chain(&mut built.head_strokes)
            .chain(built.head_blanks.iter_mut().flatten())
        {
            *path = path
                .clone()
                .transform(tf)
                .context("SVG connector coordinates")?;
        }
        out.push_str(&format!(r#"<g transform="scale({unit})">"#));
    }
    let cap = match built.shaft_cap {
        crate::LineCap::Round => "round",
        crate::LineCap::Square => "square",
        crate::LineCap::Butt => "butt",
    };
    let join = match built.shaft_join {
        crate::LineJoin::Round => "round",
        crate::LineJoin::Bevel => "bevel",
        crate::LineJoin::Miter | crate::LineJoin::MiterClip => "miter",
    };
    let line = format!(
        r#"fill="none" stroke="{color}" stroke-opacity="{alpha:.3}" stroke-width="{}" stroke-linecap="{cap}" stroke-linejoin="{join}""#,
        stroke.width / unit
    );
    let fill = format!(r#"fill="{color}" fill-opacity="{alpha:.3}""#);

    if !built.shaft_paths.is_empty() {
        ensure!(out.len() <= 16 * 1024 * 1024, "SVG path budget");
        out.push_str("<path d=\"");
        for path in &built.shaft_paths {
            write_svg_path_d(path, out);
        }
        out.push_str(&format!("\" {line}"));
        if let Some((kf_idx, duration_ms)) = flow {
            let mut raw = if stroke.dash.is_empty() {
                crate::edit::FLOW_DEFAULT_DASH.to_vec()
            } else {
                stroke.dash.clone()
            };
            if !raw.len().is_multiple_of(2) {
                let copy = raw.clone();
                raw.extend_from_slice(&copy);
            }
            let arr = raw
                .into_iter()
                .map(|v| format!("{:.2}", (v / unit).clamp(0.5, 9999.0)))
                .collect::<Vec<_>>()
                .join(" ");
            let secs = (duration_ms / 1000.0).clamp(0.1, 10.0);
            out.push_str(&format!(
                r#" class="rosoom-flow" stroke-dasharray="{arr}" style="animation: rosoom-flow-{kf_idx} {secs:.3}s linear infinite;""#
            ));
        }
        out.push_str("/>\n");
    }
    for (path, [r, g, b]) in built.head_blanks.iter().zip(stroke.paper) {
        let Some(path) = path else { continue };
        out.push_str("<path d=\"");
        write_svg_path_d(path, out);
        out.push_str(&format!(
            "\" fill=\"#{r:02x}{g:02x}{b:02x}\" fill-opacity=\"{alpha:.3}\"/>\n"
        ));
    }
    for path in &built.head_fills {
        out.push_str("<path d=\"");
        write_svg_path_d(path, out);
        out.push_str(&format!("\" {fill}/>\n"));
    }
    for path in &built.head_strokes {
        out.push_str("<path d=\"");
        write_svg_path_d(path, out);
        out.push_str(&format!(
            "\" fill=\"none\" stroke=\"{color}\" stroke-opacity=\"{alpha:.3}\" stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"{}\"/>\n",
            built.head_stroke_width/unit,
            if built.head_stroke_join == crate::LineJoin::Round {
                "round"
            } else {
                "miter"
            }
        ));
    }
    if unit > 1. {
        out.push_str("</g>");
    }
    Ok(())
}

fn svg_logo(
    out: &mut String,
    logos: &mut std::collections::HashMap<String, usize>,
    tree: &crate::SvgTree,
    b: crate::Box2,
) -> Result<()> {
    let (cx, cy) = b.center();
    let size = tree.size();
    let scale = (b.w / size.width()).min(b.h / size.height());
    let x = cx - size.width() * scale / 2.;
    let y = cy - size.height() * scale / 2.;
    let key = tree.to_string(&Default::default());
    let id = if let Some(&id) = logos.get(&key) {
        id
    } else {
        let id = logos.len();
        let svg = tree.to_string(&usvg::WriteOptions {
            id_prefix: Some(format!("logo{id}_")),
            ..Default::default()
        });
        let start = svg.find('>').context("invalid icon root")? + 1;
        let end = svg.rfind("</svg>").context("missing icon root")?;
        ensure!(
            start <= end && out.len() + svg.len() <= crate::MAX_DOCUMENT_BYTES,
            "SVG export budget"
        );
        out.push_str(&format!(
            r#"<defs><g id="logo{id}" xmlns:xlink="http://www.w3.org/1999/xlink">{}</g></defs>"#,
            &svg[start..end]
        ));
        logos.insert(key, id);
        id
    };
    out.push_str(&format!(r##"<use xmlns:xlink="http://www.w3.org/1999/xlink" xlink:href="#logo{id}" transform="translate({x} {y}) scale({scale})"/>"##));
    Ok(())
}
/// Serialize page `page_idx` of `session` into a sanitized standalone SVG 1.1 document
/// (zero scripts, zero external URLs, strictly escaped XML, explicit RTL direction on Arabic labels).
pub fn write_svg(session: &DiagramSession, page_idx: usize) -> Result<String> {
    write_svg_with_options(session, page_idx, Default::default())
}
pub fn write_svg_with_options(
    session: &DiagramSession,
    page_idx: usize,
    options: crate::picture::PictureOptions,
) -> Result<String> {
    ensure!(page_idx < session.pages().len(), "page index out of bounds");
    let page = &session.shown_page(page_idx);
    svg_view(page, page.picture_bounds(), options, None, None)
}
pub fn write_svg_region(session: &DiagramSession, page_idx: usize, region: Box2) -> Result<String> {
    write_svg_region_with_options(session, page_idx, region, Default::default())
}
pub fn write_svg_region_with_options(
    session: &DiagramSession,
    page_idx: usize,
    region: Box2,
    options: crate::picture::PictureOptions,
) -> Result<String> {
    ensure!(page_idx < session.pages().len(), "page index out of bounds");
    svg_view(&session.shown_page(page_idx), region, options, None, None)
}
// Readers without the requested family need an explicit fallback, including
// headless SVG engines that have only the application's bundled faces.
fn svg_font(out: &mut String, family: &str) {
    out.push_str(" font-family=\"");
    if !family.is_empty() {
        escape_xml_attr(family, out);
        out.push_str(", ");
    }
    out.push_str("Carlito, Calibri, Arial, sans-serif\"");
}

fn svg_label(out: &mut String, t: &crate::TextBox, angle: f32) -> Result<()> {
    use crate::Align;
    use std::fmt::Write;
    let b = t.content_box();
    if b.w <= 0. || b.h <= 0. {
        return Ok(());
    }
    if let Some(halo) = t.halo {
        // The letters take the line from here, and it is painted before them.
        let (color, alpha) = hex_rgba(halo);
        write!(
            out,
            r#"<g stroke="{color}" stroke-opacity="{alpha:.3}" stroke-width="{}" stroke-linejoin="round" paint-order="stroke">"#,
            t.halo_width()
        )?;
        let text = crate::TextBox {
            halo: None,
            ..t.clone()
        };
        svg_label(out, &text, angle)?;
        out.push_str("</g>");
        return Ok(());
    }
    if t.has_math() && crate::math::write_svg_math(out, t, angle)? {
        return Ok(());
    }
    let lines = t.shaped_lines().unwrap_or_default();
    // A truncated line still contains exactly the visible range painted by PNG.
    // Only fall back to explicit breaks when no fonts are available.
    let fallback = lines.is_empty();
    let (ranges, sizes) = if fallback {
        let mut start = 0;
        let ranges: Vec<_> = t
            .text
            .split('\n')
            .map(|line| {
                let range = start..start + line.len();
                start = range.end + 1;
                range
            })
            .collect();
        let sizes = ranges
            .iter()
            .map(|range| {
                t.runs
                    .iter()
                    .filter(|r| r.range.start < range.end && r.range.end > range.start)
                    .map(|r| r.size.unwrap_or(t.size))
                    .reduce(f32::max)
                    .unwrap_or(t.size)
            })
            .collect();
        (ranges, sizes)
    } else {
        (
            lines.iter().map(|l| l.range.clone()).collect(),
            t.line_sizes(&lines),
        )
    };
    let mut y = t.first_baseline(&sizes);
    let (ink, alpha) = hex_rgba(t.color);
    if angle != 0. {
        let (cx, cy) = t.bounds.center();
        write!(out, r#"<g transform="rotate({angle} {cx} {cy})">"#)?;
    }
    // The raster renderer clips overflowing outlines to the label box.
    // Use local coordinates so rotated labels carry their clip with them.
    let clip = lines
        .iter()
        .any(|line| line.truncated || line.width > t.bounds.w)
        || lines.len() > 1 && sizes.iter().sum::<f32>() * 1.3 > t.clip_box().h;
    if clip {
        let Box2 { x, y, w, h } = t.clip_box();
        let id = out.len();
        write!(
            out,
            r#"<defs><clipPath id="caption{id}"><rect x="{x}" y="{y}" width="{w}" height="{h}"/></clipPath></defs><g clip-path="url(#caption{id})">"#
        )?;
    }
    for (i, range) in ranges.into_iter().enumerate() {
        if i > 0 {
            y += sizes[i] * 1.3;
        }
        let line = t
            .text
            .get(range.clone())
            .context("invalid label range")?
            .trim_end_matches(['\r', '\n']);
        let ellipsis = t.ellipsize && !fallback && lines[i].truncated;
        if line.is_empty() && !ellipsis {
            continue;
        }
        // Short words may have been scaled to fit by the shared shaper.
        let font_size = |span: Option<usize>, original: f32| {
            if fallback {
                return original;
            }
            lines[i]
                .glyphs
                .iter()
                .find(|g| g.span == span)
                .map_or(original, |g| g.size)
        };
        let base_size = if t.runs.is_empty() {
            font_size(Some(0), t.size)
        } else {
            t.size
        };
        let rtl = crate::edit::label_rtl(t.rtl_at(range.start), line);
        let dir = if rtl { "rtl" } else { "ltr" };
        // Some SVG readers interpret "start" as physical left even in RTL.
        // Anchor a measured RTL line at its physical midpoint in both readers.
        let (x, anchor) = match t.align_at(range.start) {
            Align::Right if rtl && !fallback => (b.x + b.w - lines[i].width / 2., "middle"),
            Align::Left if rtl && !fallback => (b.x + lines[i].width / 2., "middle"),
            Align::Left => (b.x, if rtl { "end" } else { "start" }),
            Align::Right => (b.x + b.w, if rtl { "start" } else { "end" }),
            Align::Center => (b.center().0, "middle"),
        };
        write!(
            out,
            r#"<text x="{x}" y="{y}" direction="{dir}" text-anchor="{anchor}" xml:space="preserve" font-size="{}" fill="{ink}" fill-opacity="{alpha:.3}""#,
            base_size
        )?;
        svg_font(out, &t.font);
        if !fallback && lines[i].width > 0. {
            write!(
                out,
                r#" textLength="{}" lengthAdjust="spacingAndGlyphs""#,
                lines[i].width
            )?;
        }
        optional_attr("font-weight", t.bold.then_some("700"), out);
        optional_attr("font-style", t.italic.then_some("italic"), out);
        optional_attr("text-decoration", t.underline.then_some("underline"), out);
        out.push('>');
        let mut pos = range.start;
        let end = pos + line.len();
        for (index, run) in t.runs.iter().enumerate() {
            let lo = run.range.start.max(pos);
            let hi = run.range.end.min(end);
            if lo >= hi {
                continue;
            }
            escape_xml_text(&t.text[pos..lo], out);
            out.push_str("<tspan");
            if let Some(font) = &run.font {
                svg_font(out, font);
            }
            optional_attr("font-weight", run.bold.then_some("700"), out);
            optional_attr("font-style", run.italic.then_some("italic"), out);
            let line = run.underline.then_some("underline");
            optional_attr("text-decoration", line, out);
            let size = font_size(Some(index), run.size.unwrap_or(t.size));
            if size != base_size {
                write!(out, r#" font-size="{size}""#)?;
            }
            if let Some(color) = run.color {
                write!(out, r#" fill="{}""#, hex_rgba(color).0)?;
            }
            out.push('>');
            escape_xml_text(&t.text[lo..hi], out);
            out.push_str("</tspan>");
            pos = hi;
        }
        escape_xml_text(&t.text[pos..end], out);
        if ellipsis {
            out.push('…');
        }
        out.push_str("</text>\n");
        ensure!(out.len() <= crate::MAX_DOCUMENT_BYTES, "SVG export budget");
    }
    if clip {
        out.push_str("</g>");
    }
    if angle != 0. {
        out.push_str("</g>");
    }
    Ok(())
}

/// A label with lines between its parts, turned around the middle of `around`.
fn svg_sections(
    engine: Option<&dyn crate::TextEngine>,
    out: &mut String,
    sections: &crate::sections::Sections,
    angle: f32,
    around: Box2,
) -> Result<()> {
    use std::fmt::Write;
    let (cx, cy) = around.center();
    write!(out, r#"<g transform="rotate({angle} {cx} {cy})">"#)?;
    if let Some(Box2 { x, y, w, h }) = sections.clip {
        let id = out.len();
        write!(
            out,
            r#"<defs><clipPath id="sections{id}"><rect x="{x}" y="{y}" width="{w}" height="{h}"/></clipPath></defs><g clip-path="url(#sections{id})">"#
        )?;
    }
    for rule in &sections.rules {
        let ((x, y), (color, alpha)) = (rule.from, hex_rgba(rule.color));
        write!(
            out,
            r#"<path d="M{x} {y}H{}" fill="none" stroke="{color}" stroke-opacity="{alpha:.3}" stroke-width="1"/>"#,
            rule.to
        )?;
    }
    for text in &sections.texts {
        portable_label(engine, out, text, 0.)?;
    }
    if sections.clip.is_some() {
        out.push_str("</g>");
    }
    out.push_str("</g>");
    Ok(())
}

fn svg_description(out: &mut String, description: &str) {
    if !description.is_empty() {
        out.push_str("<desc>");
        escape_xml_text(description, out);
        out.push_str("</desc>");
    }
}

fn portable_label(
    engine: Option<&dyn crate::TextEngine>,
    out: &mut String,
    t: &crate::TextBox,
    angle: f32,
) -> Result<()> {
    use std::fmt::Write;
    let Some(engine) = engine.filter(|_| {
        t.has_math()
            || t.text.chars().any(|c| {
                matches!(
                    c,
                    '\u{600}'..='\u{8ff}' | '\u{fb50}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}'
                )
            })
    }) else {
        return svg_label(out, t, angle);
    };
    let (cx, cy) = t.bounds.center();
    let Box2 { x, y, w, h } = t.clip_box();
    let id = out.len();
    write!(out, r#"<g transform="rotate({angle} {cx} {cy})"><title>"#)?;
    escape_xml_text(&t.text, out);
    write!(
        out,
        r#"</title><defs><clipPath id="glyph{id}"><rect x="{x}" y="{y}" width="{w}" height="{h}"/></clipPath></defs><g clip-path="url(#glyph{id})">"#
    )?;
    for item in engine.layout(t)? {
        if let crate::Item::Shape(shape) = item {
            if let Some(crate::Fill::Solid(color)) = shape.fill {
                let (ink, alpha) = hex_rgba(color);
                write!(out, r#"<path fill="{ink}" fill-opacity="{alpha}" d=""#)?;
                write_svg_path_d(&shape.path, out);
                out.push_str("\"/>");
                ensure!(out.len() <= crate::MAX_DOCUMENT_BYTES, "large SVG");
            }
            if let Some(stroke) = shape.stroke
                && stroke.width > 0.
            {
                let (ink, alpha) = hex_rgba(stroke.color);
                let cap = match stroke.cap {
                    crate::LineCap::Round => "round",
                    crate::LineCap::Square => "square",
                    crate::LineCap::Butt => "butt",
                };
                let join = match stroke.join {
                    crate::LineJoin::Round => "round",
                    crate::LineJoin::Bevel => "bevel",
                    crate::LineJoin::Miter | crate::LineJoin::MiterClip => "miter",
                };
                write!(
                    out,
                    r#"<path fill="none" stroke="{ink}" stroke-opacity="{alpha}" stroke-width="{}" stroke-linecap="{cap}" stroke-linejoin="{join}" d=""#,
                    stroke.width
                )?;
                write_svg_path_d(&shape.path, out);
                out.push_str("\"/>");
                ensure!(out.len() <= crate::MAX_DOCUMENT_BYTES, "large SVG");
            }
        }
    }
    out.push_str("</g></g>");
    Ok(())
}

/// Export a detached page with the same shaped Arabic outlines as the raster renderer.
pub fn portable_svg(
    page: &crate::edit::DiagramPage,
    view: Box2,
    options: crate::picture::PictureOptions,
    size: (u32, u32),
    engine: &dyn crate::TextEngine,
    diagram: Option<&str>,
) -> Result<String> {
    svg_view(
        page,
        view,
        options,
        Some(Portable {
            size,
            engine,
            diagram,
        }),
        None,
    )
}

mod odf;
mod text;
pub(crate) use odf::{CHECK, COPY, OWN, check};
pub use odf::{write_fodg, write_odg, write_otg};
pub(crate) use text::{
    COMPASS, DOT_SHAPES, FRAME_FILL, MERMAID_SHAPES, PAGES, THICK_WIDTH, web_link,
};
pub use text::{write_dot, write_mermaid};
#[cfg(not(target_arch = "wasm32"))]
mod web;
#[cfg(not(target_arch = "wasm32"))]
pub use web::interactive_html;

/// Other programs find the layers of a picture by this.
pub(crate) const INKSCAPE: &str = "http://www.inkscape.org/namespaces/inkscape";

/// The groups of a page as elements of its picture. The order in which the
/// parts are painted stays, so a group can come in several pieces.
struct Groups {
    parents: std::collections::HashMap<u64, Option<u64>>,
    /// Those with something in them.
    used: std::collections::HashSet<u64>,
    open: Vec<u64>,
}

impl Groups {
    /// Groups inside each other, as elements. The rest is in the last one. A
    /// reader takes 64 elements in each other, and a shape has some of its own.
    const DEPTH: usize = 24;

    fn of(page: &crate::edit::DiagramPage) -> Self {
        let nodes = page.nodes.iter();
        let held = nodes.clone().filter_map(|n| n.group_id);
        Self {
            parents: nodes.map(|n| (n.id, n.group_id)).collect(),
            used: held
                .chain(page.edges.iter().filter_map(|e| e.group_id))
                .collect(),
            open: Vec::new(),
        }
    }

    /// Go to the inside of `inner`, or out of all groups.
    fn enter(&mut self, inner: Option<u64>, out: &mut String) {
        let up = |id: &u64| self.parents.get(id).copied().flatten();
        let mut path: Vec<u64> = std::iter::successors(inner, up)
            .take(self.parents.len())
            .collect();
        path.reverse();
        path.truncate(Self::DEPTH);
        let same = self.open.iter().zip(&path).take_while(|(a, b)| a == b);
        let same = same.count();
        for _ in same..self.open.len() {
            out.push_str("</g>\n");
        }
        for id in &path[same..] {
            out.push_str(&format!("<g data-rosoom-group=\"{id}\">"));
        }
        self.open = path;
    }

    /// Before a shape. One that holds others is in its own group.
    fn enter_for(&mut self, node: &crate::edit::DiagramNode, out: &mut String) {
        let own = Some(node.id).filter(|id| self.used.contains(id));
        self.enter(own.or(node.group_id), out);
    }
}

struct Portable<'a> {
    size: (u32, u32),
    engine: &'a dyn crate::TextEngine,
    diagram: Option<&'a str>,
}

fn svg_view(
    page: &crate::edit::DiagramPage,
    view: Box2,
    options: crate::picture::PictureOptions,
    portable: Option<Portable<'_>>,
    mut painted: Option<&mut std::collections::HashSet<u64>>,
) -> Result<String> {
    ensure!(
        view.w > 0.
            && view.h > 0.
            && [view.x, view.y, view.w, view.h]
                .iter()
                .all(|v| v.is_finite()),
        "invalid SVG viewport"
    );
    // Preserve aspect ratio within the reader's maximum canvas dimensions.
    let extent = view.w.max(view.h).max(view.x.abs()).max(view.y.abs());
    let scale = if extent > 10000. { 9999. / extent } else { 1. };
    let view = Box2::new(
        view.x * scale,
        view.y * scale,
        view.w * scale,
        view.h * scale,
    );
    let mut out = String::with_capacity(2048);
    let engine = portable.as_ref().map(|p| p.engine);
    let (width, height) = portable
        .as_ref()
        .map_or((view.w, view.h), |p| (p.size.0 as f32, p.size.1 as f32));
    out.push_str(&format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <svg xmlns=\"http://www.w3.org/2000/svg\" data-rosoom-export=\"1\" width=\"{width}\" height=\"{height}\" viewBox=\"{} {} {} {}\"",
        view.x, view.y, view.w, view.h
    ));
    // Each Arabic letter is an element. A file for people has the room of a
    // diagram, which is what the reader gives it when it opens it again.
    let most = if portable.is_some() {
        crate::formats::USUAL.nodes
    } else {
        30_000
    };
    let diagram = portable.and_then(|p| p.diagram);
    out.push_str(&format!(" xmlns:inkscape=\"{INKSCAPE}\""));
    optional_attr("content", diagram, &mut out);
    out.push_str(">\n");

    let page = &options.prepare(page);
    svg_description(&mut out, page.description());
    if let Some(color) = options.background(page) {
        let (hex, a) = hex_rgba(color);
        out.push_str(&format!(r#"<rect id="page-background" x="{}" y="{}" width="{}" height="{}" fill="{hex}" fill-opacity="{a}"/>"#,view.x,view.y,view.w,view.h));
    }
    if scale < 1. {
        out.push_str(&format!(r#"<g transform="scale({scale})">"#));
    }
    let mut logos = std::collections::HashMap::new();
    if let Some(pic) = &page.paper.image {
        let b = page.paper.area;
        match &pic.content {
            crate::embedded::Content::Raster { original, mime, .. } => {
                use base64::{Engine, engine::general_purpose::STANDARD};
                out.push_str(&format!(r#"<image x="{}" y="{}" width="{}" height="{}" preserveAspectRatio="none" xmlns:xlink="http://www.w3.org/1999/xlink" xlink:href="data:{mime};base64,{}"/>"#,b.x,b.y,b.w,b.h,STANDARD.encode(original)));
            }
            crate::embedded::Content::Svg(tree) => svg_logo(&mut out, &mut logos, tree, b)?,
            _ => {}
        }
    }
    let hidden = page.hidden();
    let mut table_lines = page.table_lines(&hidden);
    let descriptions: std::collections::HashMap<_, _> = page
        .edges
        .iter()
        .filter(|e| !e.description().is_empty())
        .map(|e| (e.id, e.description()))
        .collect();
    let mut flow_keyframes: Vec<i32> = Vec::new();
    let mut flow_edges: std::collections::HashMap<u64, (usize, f32)> =
        std::collections::HashMap::new();
    for e in &page.edges {
        if !hidden.contains(&e.id)
            && !page.layers[e.layer].hidden
            && let Some(anim) = e.flow_animation()
        {
            let mut raw = if e.stroke.dash.is_empty() {
                crate::edit::FLOW_DEFAULT_DASH.to_vec()
            } else {
                e.stroke.dash.clone()
            };
            if !raw.len().is_multiple_of(2) {
                let copy = raw.clone();
                raw.extend_from_slice(&copy);
            }
            let cycle: f32 = raw.into_iter().map(|v| v.clamp(0.5, 4096.0)).sum();
            let signed = if anim.reverse {
                cycle.round() as i32
            } else {
                -(cycle.round() as i32)
            };
            let idx = flow_keyframes
                .iter()
                .position(|&c| c == signed)
                .unwrap_or_else(|| {
                    flow_keyframes.push(signed);
                    flow_keyframes.len() - 1
                });
            flow_edges.insert(e.id, (idx, anim.duration_ms));
        }
    }
    if !flow_keyframes.is_empty() {
        out.push_str("<defs><style>");
        for (idx, offset) in flow_keyframes.iter().enumerate() {
            out.push_str(&format!(
                "@keyframes rosoom-flow-{idx}{{to{{stroke-dashoffset:{offset};}}}}"
            ));
        }
        out.push_str(
            "@media (prefers-reduced-motion: reduce){.rosoom-flow{animation:none !important;}}</style></defs>\n",
        );
    }
    let has_schematic = page.has_schematic_nodes();
    let mut groups = Groups::of(page);
    let line_groups: std::collections::HashMap<_, _> =
        page.edges.iter().map(|e| (e.id, e.group_id)).collect();
    for (at, (nodes, lines)) in page.paint_layers().enumerate() {
        let layer = page.layers.get(at);
        if layer.is_some_and(|layer| layer.hidden) {
            // Nothing of it is seen, and its name is not for everybody.
            continue;
        }
        out.push_str(&format!(
            "<g data-rosoom-layer=\"{at}\" inkscape:groupmode=\"layer\""
        ));
        let name = layer.map(|layer| layer.name.as_str());
        optional_attr("inkscape:label", name.filter(|n| !n.is_empty()), &mut out);
        out.push_str(">\n");
        let mut layer_walls: Vec<(crate::Box2, &str, Color, f32)> = Vec::new();
        for node in nodes.filter(|n| !hidden.contains(&n.id)) {
            if node.source_style.is_wall() && node.rotation_deg.abs() < 0.1 {
                layer_walls.push((
                    node.bounds,
                    &node.source_style,
                    node.fill.unwrap_or(crate::shapes::floorplan::WALL_FILL),
                    node.stroke_width,
                ));
            }
            let b = node.bounds;
            let (cx, cy) = b.center();
            let tf = if node.rotation_deg.abs() > 0.01 {
                format!(" transform=\"rotate({} {} {})\"", node.rotation_deg, cx, cy)
            } else {
                String::new()
            };
            let family = if node.font_family == "Alexandria" {
                r#" font-family="Alexandria""#
            } else {
                ""
            };
            groups.enter_for(node, &mut out);
            if let Some(ids) = painted.as_deref_mut() {
                ids.insert(node.id);
                out.push_str(&format!(r#"<g data-cell="{}">"#, node.id));
            }
            out.push_str(&format!("<g{tf}{family}>"));
            if !node.label.is_empty() {
                out.push_str("<title>");
                escape_xml_text(&node.label, &mut out);
                out.push_str("</title>");
            }
            svg_description(&mut out, node.description());
            let mut caption = node.caption_bounds();
            if let Some(tree) = node.logo()? {
                svg_logo(&mut out, &mut logos, &tree, b)?;
            } else if node.picture.is_none()
                && let Some(raw) = node.cloud_style.as_deref()
            {
                let sign = crate::cloud::colored_symbol(
                    crate::cloud::category(raw),
                    options.frame_ink(page),
                )?;
                svg_logo(&mut out, &mut logos, &sign, b)?;
            } else if node.kind != NodeKind::TextBox
                && node.picture.as_ref().is_none_or(|p| p.label)
            {
                use std::fmt::Write;
                use usvg::tiny_skia_path::PathSegment::*;
                let g = node.outline()?;
                if node.frame.is_none() && node.picture.is_none() {
                    caption = g.text_rect;
                }
                for layer in g.layers.into_iter().flat_map(|s| {
                    crate::effects::shadow(&s, &node.source_style)
                        .into_iter()
                        .chain(std::iter::once(s))
                }) {
                    let mut attrs = String::new();
                    let id = out.len();
                    match &layer.fill {
                        Some(crate::Fill::Solid(c)) => {
                            let (h, a) = hex_rgba(*c);
                            write!(attrs, r#"fill="{h}" fill-opacity="{a:.3}""#)?;
                        }
                        Some(crate::Fill::Linear { start, end, stops }) => {
                            write!(
                                out,
                                r#"<defs><linearGradient id="paint{id}" gradientUnits="userSpaceOnUse" x1="{}" y1="{}" x2="{}" y2="{}">"#,
                                start.0, start.1, end.0, end.1
                            )?;
                            for &(at, c) in stops {
                                let (h, a) = hex_rgba(c);
                                write!(
                                    out,
                                    r#"<stop offset="{at}" stop-color="{h}" stop-opacity="{a:.3}"/>"#
                                )?;
                            }
                            write!(out, "</linearGradient></defs>")?;
                            write!(attrs, r#"fill="url(#paint{id})""#)?;
                        }
                        Some(crate::Fill::Hatch {
                            foreground, tile, ..
                        }) => {
                            let (h, a) = hex_rgba(*foreground);
                            let step = if tile[0].count_ones() > 1 { 2 } else { 4 };
                            let dy = if tile[0] & 1 == 1 { step } else { -step };
                            write!(
                                out,
                                r#"<defs><linearGradient id="paint{id}" gradientUnits="userSpaceOnUse" spreadMethod="repeat" x1="0" y1="0" x2="{step}" y2="{dy}"><stop offset="0" stop-color="{h}" stop-opacity="{a}"/><stop offset="0.18" stop-color="{h}" stop-opacity="{a}"/><stop offset="0.19" stop-color="{h}" stop-opacity="0"/></linearGradient></defs>"#
                            )?;
                            write!(attrs, r#"fill="url(#paint{id})""#)?;
                        }
                        _ => attrs.push_str(r#"fill="none""#),
                    }
                    if layer.rule == crate::FillRule::EvenOdd {
                        attrs.push_str(r#" fill-rule="evenodd""#);
                    }
                    if let Some(st) = layer.stroke {
                        let (h, a) = hex_rgba(st.color);
                        // Keep the closed fill intact. Only the border is split into
                        // subpaths, so the gaps stay transparent on any background.
                        if !st.dash.is_empty() {
                            let bounds = layer.path.bounds();
                            let cycle = st.dash.iter().sum::<f32>();
                            let repeats = 2. * (bounds.width() + bounds.height()) / cycle;
                            if repeats * st.dash.len() as f32
                                <= 2. * crate::arrow::MAX_DASH_SUBPATHS as f32
                                && let Some(dash) = usvg::tiny_skia_path::StrokeDash::new(
                                    st.dash.clone(),
                                    st.dash_offset,
                                )
                                && let Some(border) = layer.path.dash(&dash, 2.)
                            {
                                ensure!(out.len() <= 16 * 1024 * 1024, "SVG path budget");
                                if layer.fill.is_some() {
                                    out.push_str(r#"<path d=""#);
                                    write_svg_path_d(&layer.path, &mut out);
                                    write!(out, r#"" {attrs}/>"#)?;
                                }
                                out.push_str(r#"<path d=""#);
                                write_svg_path_d(&border, &mut out);
                                write!(
                                    out,
                                    r#"" fill="none" stroke="{h}" stroke-opacity="{a:.3}" stroke-width="{}"/>"#,
                                    st.width
                                )?;
                                continue;
                            }
                        }
                        write!(
                            attrs,
                            r#" stroke="{h}" stroke-opacity="{a:.3}" stroke-width="{}""#,
                            st.width
                        )?;
                    }
                    if crate::shapes::key(&node.source_style) == "triangle"
                        && crate::effects::sketch(&node.source_style) == 0.
                    {
                        let points = layer
                            .path
                            .points()
                            .iter()
                            .map(|p| format!("{},{}", p.x, p.y))
                            .collect::<Vec<_>>()
                            .join(" ");
                        write!(out, r#"<polygon points="{points}" {attrs}/>"#)?;
                        continue;
                    }
                    out.push_str(r#"<path d=""#);
                    for segment in layer.path.segments() {
                        match segment {
                            MoveTo(p) => write!(out, "M{} {}", p.x, p.y)?,
                            LineTo(p) => write!(out, "L{} {}", p.x, p.y)?,
                            QuadTo(p, q) => write!(out, "Q{} {} {} {}", p.x, p.y, q.x, q.y)?,
                            CubicTo(p, q, r) => {
                                write!(out, "C{} {} {} {} {} {}", p.x, p.y, q.x, q.y, r.x, r.y)?
                            }
                            Close => out.push('Z'),
                        }
                    }
                    write!(out, r#"" {attrs}/>"#)?;
                }
            }
            {
                if let Some(pic) = &node.picture {
                    use crate::embedded::Content;
                    let clip = pic
                        .crop
                        .filter(|_| pic.is_shown())
                        .and_then(|crop| crop.outline(pic.rect(b)));
                    let mirror = pic.mirror(b);
                    if let Some(t) = mirror {
                        out.push_str(&format!(
                            r#"<g transform="translate({} {}) scale({} {})">"#,
                            t.tx, t.ty, t.sx, t.sy
                        ));
                    }
                    if let Some(path) = &clip {
                        let id = node.id;
                        out.push_str(&format!(r#"<defs><clipPath id="crop{id}"><path d=""#));
                        write_svg_path_d(path, &mut out);
                        out.push_str(&format!(
                            r#""/></clipPath></defs><g clip-path="url(#crop{id})">"#
                        ));
                    }
                    let r = pic.whole(b);
                    match &pic.content {
                        Content::Svg(tree) => {
                            out.push_str(&format!(
                                r#"<g transform="translate({} {}) scale({} {})">"#,
                                r.x,
                                r.y,
                                r.w / tree.size().width(),
                                r.h / tree.size().height()
                            ));
                            svg_logo(
                                &mut out,
                                &mut logos,
                                tree,
                                crate::Box2::new(0., 0., tree.size().width(), tree.size().height()),
                            )?;
                            out.push_str("</g>");
                        }
                        Content::Raster {
                            original: bytes,
                            mime,
                            ..
                        } => {
                            use base64::{Engine, engine::general_purpose::STANDARD};
                            ensure!(
                                out.len() + bytes.len().div_ceil(3) * 4 + 256
                                    <= crate::MAX_DOCUMENT_BYTES,
                                "SVG image budget"
                            );
                            out.push_str(&format!(r#"<image x="{}" y="{}" width="{}" height="{}" preserveAspectRatio="none" xmlns:xlink="http://www.w3.org/1999/xlink" xlink:href="data:{mime};base64,{}"/>"#,r.x,r.y,r.w,r.h,STANDARD.encode(bytes)));
                        }
                        Content::Link(url) | Content::Unavailable(url) => {
                            out.push_str(&format!(r##"<rect x="{}" y="{}" width="{}" height="{}" fill="#f0f3f7" stroke="#64748b"/>"##,r.x,r.y,r.w,r.h));
                            let (x, y) = pic.message_bounds(r).center();
                            let caption: String = url.chars().take(96).collect();
                            let count = caption.lines().count() as f32;
                            let size = if r.w >= 260. { 13. } else { 11. };
                            for (i, line) in caption.lines().enumerate() {
                                let baseline =
                                    y + (i as f32 - (count - 1.) / 2.) * size * 1.3 + size * 0.35;
                                out.push_str(&format!(r#"<text x="{x}" y="{baseline}" text-anchor="middle" font-size="{size}">"#));
                                escape_xml_text(line, &mut out);
                                out.push_str("</text>");
                            }
                        }
                    }
                    if clip.is_some() {
                        out.push_str("</g>");
                    }
                    if mirror.is_some() {
                        out.push_str("</g>");
                    }
                }
                if node.frame.is_some() && b.w >= 54. && b.h >= 36. {
                    let rtl = crate::edit::label_rtl(node.rtl, &node.label);
                    let x = if rtl { b.x + b.w - 31. } else { b.x + 11. };
                    svg_logo(
                        &mut out,
                        &mut logos,
                        &crate::cloud::colored_symbol(
                            node.frame_symbol(),
                            options.frame_ink(page),
                        )?,
                        crate::Box2::new(x, b.y + 9., 20., 20.),
                    )?;
                }
                let computed_dim = if node.label.is_empty() && node.source_style.is_dimension() {
                    crate::shapes::floorplan::dimension_label_for(
                        &node.source_style,
                        node.bounds,
                        page.paper.plan_scale,
                        page.paper.plan_unit,
                        page.paper.arabic_digits,
                    )
                } else {
                    None
                };
                let effective_label = computed_dim.as_deref().unwrap_or(&node.label);
                if !effective_label.is_empty() {
                    let (text, angle, subtitle) =
                        node.caption_text_with_math(caption, effective_label, page.paper.math);
                    match node.sections(&text) {
                        Some(sections) => {
                            svg_sections(engine, &mut out, &sections, angle, text.bounds)?
                        }
                        None => portable_label(engine, &mut out, &text, angle)?,
                    }
                    if let Some(sub) = subtitle {
                        portable_label(engine, &mut out, &sub, 0.)?;
                    }
                }
            }
            if let Some(service) = node.service_text() {
                portable_label(engine, &mut out, &service, 0.)?;
            }
            out.push_str("</g>\n");
            for lines in table_lines.remove(&node.id).into_iter().flatten() {
                svg_lines(&mut out, &lines)?;
            }
            if painted.is_some() {
                out.push_str("</g>");
            }
        }
        groups.enter(None, &mut out);
        if layer_walls.len() >= 2 {
            for patch in crate::shapes::floorplan::wall_seam_patches(&layer_walls) {
                if let Some(crate::Fill::Solid(c)) = patch.fill {
                    let (h, a) = hex_rgba(c);
                    out.push_str("<path d=\"");
                    write_svg_path_d(&patch.path, &mut out);
                    out.push_str(&format!("\" fill=\"{h}\" fill-opacity=\"{a:.3}\"/>\n"));
                }
            }
        }
        let junction_dots = if has_schematic {
            page.junction_shapes_for(&lines)
        } else {
            Vec::new()
        };

        // The standalone SVG reader accepts paths but rejects CSS dash arrays.
        for conn in lines {
            if conn.points.len() < 2 {
                continue;
            }
            let group = conn.edge.and_then(|id| line_groups.get(&id).copied());
            groups.enter(group.flatten(), &mut out);
            if let (Some(ids), Some(id)) = (painted.as_deref_mut(), conn.edge) {
                ids.insert(id);
                out.push_str(&format!(r#"<g data-cell="{id}">"#));
            }
            let description = conn.edge.and_then(|id| descriptions.get(&id));
            if let Some(text) = description {
                out.push_str("<g>");
                svg_description(&mut out, text);
            }
            let flow = conn.edge.and_then(|id| flow_edges.get(&id).copied());
            let (sh, sa) = hex_rgba(conn.stroke.color);
            if conn.stroke.width > 0. {
                if conn.stroke.shadow {
                    out.push_str(r#"<g transform="translate(2 3)">"#);
                    svg_connector(
                        &mut out,
                        &conn.points,
                        &conn.stroke,
                        "#000000",
                        sa * 0.2,
                        flow,
                    )?;
                    out.push_str("</g>");
                }
                svg_connector(&mut out, &conn.points, &conn.stroke, &sh, sa, flow)?;
            }
            for caption in conn.labels {
                let lbl = caption.text;
                out.push_str("<g><title>");
                escape_xml_text(&lbl.text, &mut out);
                out.push_str("</title>");
                portable_label(engine, &mut out, &lbl, caption.angle)?;
                out.push_str("</g>");
            }
            if painted.is_some() && conn.edge.is_some() {
                out.push_str("</g>");
            }
            if description.is_some() {
                out.push_str("</g>");
            }
        }
        groups.enter(None, &mut out);
        for dot in junction_dots {
            if let Some(crate::Fill::Solid(c)) = dot.fill {
                let (h, a) = hex_rgba(c);
                out.push_str("<path d=\"");
                write_svg_path_d(&dot.path, &mut out);
                out.push_str(&format!("\" fill=\"{h}\" fill-opacity=\"{a:.3}\"/>\n"));
            }
        }
        out.push_str("</g>\n");
    }
    if scale < 1. {
        out.push_str("</g>");
    }
    out.push_str("</svg>\n");
    ensure!(out.len() <= crate::MAX_DOCUMENT_BYTES, "SVG export budget");
    roxmltree::Document::parse_with_options(
        &out,
        roxmltree::ParsingOptions {
            nodes_limit: most,
            allow_dtd: false,
            ..Default::default()
        },
    )?;
    Ok(out)
}

fn svg_lines(out: &mut String, lines: &crate::Shape) -> Result<()> {
    use std::fmt::Write;
    use usvg::tiny_skia_path::PathSegment::{LineTo, MoveTo};
    let Some(stroke) = &lines.stroke else {
        return Ok(());
    };
    out.push_str("<path d=\"");
    for segment in lines.path.segments() {
        match segment {
            MoveTo(p) => write!(out, "M{} {}", p.x, p.y)?,
            LineTo(p) => write!(out, "L{} {}", p.x, p.y)?,
            _ => {}
        }
    }
    let (color, alpha) = hex_rgba(stroke.color);
    writeln!(
        out,
        r#"" fill="none" stroke="{color}" stroke-opacity="{alpha:.3}" stroke-width="{}"/>"#,
        stroke.width
    )?;
    Ok(())
}

fn cloud_style(node: &crate::edit::DiagramNode, raw: &str, generated: &str) -> Result<String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let sign = crate::cloud::style_sign(raw);
    let resource = crate::cloud::from_style(raw);
    let custom = sign.is_none() && resource.is_none();
    let mut out = String::new();
    let fallback = raw.contains("rosoomProduct=") && crate::embedded::source(raw).is_none();
    if fallback {
        let svg = crate::cloud::symbol_svg(crate::cloud::category(raw), crate::cloud::SIGN_INK)?;
        out.push_str(&format!("shape=image;aspect=fixed;image=data:image/svg+xml,{};rosoomFallback=1;fillColor=none;strokeColor=none;", STANDARD.encode(svg)));
    }
    let mut seen = std::collections::HashSet::new();
    let mut kept = Vec::new();
    for field in raw.split(';').rev().filter(|s| !s.is_empty()) {
        let key = field.split('=').next().unwrap_or_default();
        if matches!(
            key,
            "rosoomPadX" | "rosoomPadY" | "imageAspect" | "rosoomServiceLabel"
        ) {
            continue;
        }
        if custom
            && !matches!(
                key,
                "rotation"
                    | "textDirection"
                    | "fontSize"
                    | "fontColor"
                    | "textOpacity"
                    | "strokeWidth"
                    | "strokeOpacity"
                    | "html"
            )
        {
            if seen.insert(key) {
                kept.push(field);
            }
            continue;
        }
        if matches!(
            key,
            "html"
                | "shape"
                | "image"
                | "prIcon"
                | "rosoomSign"
                | "rosoomKube"
                | "aspect"
                | "fillColor"
                | "strokeColor"
                | "strokeWidth"
                | "strokeOpacity"
                | "rotation"
                | "textDirection"
                | "fontSize"
                | "fontColor"
                | "textOpacity"
                | "rosoomStroke"
        ) || !seen.insert(key)
        {
            continue;
        }
        kept.push(field);
    }
    if let Some(name) = sign {
        let svg = crate::cloud::symbol_svg(name, node.stroke)?;
        out.push_str(&format!("shape=image;aspect=fixed;image=data:image/svg+xml,{};rosoomSign={};fillColor=none;strokeColor=none;rosoomStroke={};",STANDARD.encode(svg),name.replace(' ', "_"),hex_rgba(node.stroke).0));
    } else if let Some(icon) = resource {
        out.push_str(
            icon.style
                .split("verticalLabelPosition=")
                .next()
                .unwrap_or_default(),
        );
    }
    if custom && kept.last().is_some_and(|v| !v.contains('=')) {
        out.push_str(kept.pop().unwrap());
        out.push(';');
    }
    out.push_str("html=0;");
    for field in kept
        .into_iter()
        .rev()
        .chain(generated.split(';').filter(|s| {
            matches!(
                s.split('=').next(),
                Some(
                    "rotation"
                        | "textDirection"
                        | "fontSize"
                        | "fontColor"
                        | "textOpacity"
                        | "strokeWidth"
                        | "strokeOpacity"
                )
            )
        }))
    {
        out.push_str(field);
        out.push(';');
    }
    Ok(out)
}
/// The style of a shape from a file that has an opacity as a whole.
fn whole_opacity(node: &crate::edit::DiagramNode) -> Option<&str> {
    let raw: &str = if let Some(raw) = node.cloud_style.as_deref() {
        raw
    } else if let Some(pic) = node.picture.as_deref() {
        &pic.style
    } else if node.source_style.has_opacity() {
        &node.source_style
    } else {
        return None;
    };
    // `fillOpacity` and the others have a capital letter there.
    if !raw.contains("opacity=") {
        return None;
    }
    let whole = crate::edit::style_value(raw, "opacity")?;
    crate::formats::num(whole).is_ok().then_some(raw)
}
/// One page, before a save looks at the size of the whole file.
const PAGE_MOST: usize = crate::formats::WIDE.file;

/// What the XML of a page is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// What a file that was just opened has. A save is compared with it.
    Opened,
    Saved,
    /// The style of a cell as text.
    Shown,
}

pub(crate) fn canonical_page(
    page: &crate::edit::DiagramPage,
    p_idx: usize,
    purpose: Purpose,
) -> Result<String> {
    page_xml(page, p_idx, purpose, false)
}

fn page_xml(
    page: &crate::edit::DiagramPage,
    p_idx: usize,
    purpose: Purpose,
    plain_recovery: bool,
) -> Result<String> {
    let saving = purpose == Purpose::Saved;
    let mut out = String::new();
    out.push_str("  <diagram id=\"");
    if let Some(id) = &page.origin.1 {
        escape_xml_attr(id, &mut out);
    } else {
        out.push_str(&format!("page-{}", p_idx + 1));
    }
    out.push_str("\" name=\"");
    escape_xml_attr(&page.name, &mut out);
    out.push_str("\">\n    <mxGraphModel page=\"1\" pageScale=\"1\"");
    optional_attr("background", page.background.as_deref(), &mut out);
    let p = &page.paper;
    // Plain recovery is read by Rosoom, which supplies its own default.
    // Normal draw.io files need explicit spacing for other editors.
    if !plain_recovery || p.grid != crate::edit::Paper::default().grid {
        optional_attr("gridSize", Some(&p.grid.to_string()), &mut out);
    }
    optional_attr("gridColor", p.grid_color.as_deref(), &mut out);
    optional_attr("backgroundImage", p.source.as_deref(), &mut out);
    optional_attr("rosoomUnit", Some(p.unit.symbol()), &mut out);
    if p.plan_unit != crate::edit::PlanUnit::Meter {
        optional_attr("rosoomPlanUnit", Some(p.plan_unit.symbol()), &mut out);
    }
    if (p.plan_scale - 100.).abs() > 1e-3 {
        optional_attr("rosoomPlanScale", Some(&p.plan_scale.to_string()), &mut out);
    }
    if p.arabic_digits {
        optional_attr("rosoomArabicDigits", Some("1"), &mut out);
    }
    optional_attr("rosoomMargin", Some(&p.margin.to_string()), &mut out);
    optional_attr(
        "rosoomRuler",
        Some(if p.ruler { "1" } else { "0" }),
        &mut out,
    );
    optional_attr(
        "rosoomRight",
        Some(if p.right { "1" } else { "0" }),
        &mut out,
    );
    optional_attr("math", p.math.then_some("1"), &mut out);
    for (name, values) in [
        ("rosoomVertical", &p.vertical),
        ("rosoomHorizontal", &p.horizontal),
    ] {
        if !values.is_empty() {
            optional_attr(
                name,
                Some(
                    &values
                        .iter()
                        .map(f32::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                ),
                &mut out,
            );
        }
    }
    out.push_str(&format!(
        " pageWidth=\"{}\" pageHeight=\"{}\">\n      <root>\n",
        page.width, page.height
    ));
    let end = open_cell("0", None, page.data.as_deref(), &mut out);
    out.push_str(&format!("/>{end}\n"));
    for (i, l) in page.layers.iter().enumerate() {
        out.push_str(&format!(
            "<mxCell id=\"{}\" parent=\"0\" visible=\"{}\" style=\"locked={};\" value=\"",
            i + 1,
            u8::from(!l.hidden),
            u8::from(l.locked)
        ));
        escape_xml_attr(&l.name, &mut out);
        out.push_str("\"/>\n");
    }
    let by_id: std::collections::HashMap<_, _> = page.nodes.iter().map(|n| (n.id, n)).collect();
    let walls = crate::edit::Walls::of(page);
    for node in page.parent_first()? {
        ensure!(
            node.label.len() <= crate::edit::MAX_LABEL_BYTES,
            "node label exceeds reader 4,096-byte cap"
        );
        use std::fmt::Write as _;
        let mut style = String::with_capacity(node.source_style.len() + 160);
        if node.group && node.source_style.is_empty() {
            style.push_str("group;")
        } else if node.source_style.is_empty() {
            let filed = purpose == Purpose::Opened || saving && page.origin.contains_node(node.id);
            style.push_str(if filed {
                node.kind.filed_style()
            } else {
                node.kind.drawio_style()
            })
        } else {
            let key = crate::shapes::key(&node.source_style);
            if crate::network::builtin(key) {
                let portable = crate::network::stencil(key)?;
                style.push_str(
                    &node
                        .source_style
                        .replacen(&format!("shape={key};"), &portable, 1),
                );
            } else {
                style.push_str(&node.source_style)
            }
        }
        if node.headline && !node.source_style.contains("fontStyle=") {
            style.push_str("fontStyle=1;");
        }
        if let Some(radius) = node.radius {
            style = style
                .split(';')
                .filter(|s| {
                    !s.is_empty()
                        && !s.starts_with("arcSize=")
                        && !s.starts_with("absoluteArcSize=")
                })
                .collect::<Vec<_>>()
                .join(";");
            style.push(';');
            style.push_str(&format!("absoluteArcSize=1;arcSize={};", radius * 2.));
        }
        let whole = whole_opacity(node);
        let keep_factors = whole.is_some_and(|raw| {
            node.cloud_style.is_none()
                && node.picture.is_none()
                && crate::edit::matching_opacity(raw, node.fill, node.stroke)
        });
        let inherited = whole.is_some() && !keep_factors;
        if inherited {
            // Remove stale multipliers before emitting the effective alphas.
            for key in ["fillOpacity", "strokeOpacity"] {
                crate::edit::set_style(&mut style, key, None);
            }
        }
        // A color goes on being inherited until it is another one.
        let [fill_from, stroke_from, text_from] = {
            let keys = ["fillColor", "strokeColor", "fontColor"];
            let source: &str = &node.source_style;
            if source.contains("=inherit") {
                let inks = node.inks();
                for key in keys {
                    crate::edit::set_style(&mut style, key, None);
                }
                [0, 1, 2].map(|i| {
                    page.inherits(source, keys[i], node.group_id, inks[i], node.plain_ink())
                })
            } else {
                [false; 3]
            }
        };
        if let Some(fill) = node.fill {
            let (h, a) = hex_rgba(fill);
            let h = if fill_from { "inherit" } else { &h };
            write!(style, "fillColor={h};")?;
            if inherited || (!keep_factors && fill[3] < 255) {
                style.push_str(&format!("fillOpacity={};", (a * 100.0).round() as u32));
            }
        } else if fill_from {
            style.push_str("fillColor=inherit;");
        } else {
            style.push_str("fillColor=none;");
        }
        let (sh, sa) = hex_rgba(node.stroke);
        let sh = if stroke_from { "inherit" } else { &sh };
        write!(
            style,
            "strokeColor={sh};strokeWidth={};fontSize={};",
            node.stroke_width, node.font_size
        )?;
        // A new cell with a style of its own, such as a copy, shows the spacing
        // of that style. One that the file has keeps what is written there.
        let styled =
            !node.source_style.is_empty() || (node.picture.is_some() && node.cloud_style.is_none());
        let copied =
            saving && styled && node.frame.is_none() && !page.origin.contains_node(node.id);
        if !node.source_style.has_spacing() && !copied {
            style.push_str(if node.frame.is_some() {
                "spacing=12;"
            } else {
                "spacing=6;"
            });
        }
        if inherited || (!keep_factors && node.stroke[3] < 255) {
            style.push_str(&format!("strokeOpacity={};", (sa * 100.0).round() as u32));
        }
        let (th, ta) = hex_rgba(node.text_color);
        // Without a colour in the file it stays without one.
        if text_from || !node.plain_ink() {
            let th = if text_from { "inherit" } else { &th };
            style.push_str(&format!("fontColor={th};"));
        }
        if inherited || node.text_color[3] < 255 {
            style.push_str(&format!("textOpacity={};", (ta * 100.0).round() as u32));
        }
        if let Some(rtl) = node.rtl {
            style.push_str(if rtl {
                "textDirection=rtl;"
            } else {
                "textDirection=ltr;"
            });
        }
        let rotation = node.saved_rotation();
        if rotation.abs() > 0.01 {
            style.push_str(&format!("rotation={rotation};"));
        }
        if let Some(fold) = node.frame {
            let align = if crate::edit::label_rtl(node.rtl, &node.label) {
                "right"
            } else {
                "left"
            };
            style.push_str(&format!(
                "container=1;rosoomFrame={};verticalAlign=top;align={align};",
                u8::from(fold)
            ));
        }
        let mut escaped = String::new();
        let own = node.base();
        let mut b = own;
        // Source cells already retain the exact attribute. Newly pasted cells
        // have no such backing, even when the destination has its own Origin.
        if saving
            && node.cloud_style.is_none()
            && let Some(pic) = &node.picture
            && !page.origin.contains_node(node.id)
        {
            ensure!(
                out.len() + pic.style.len() <= PAGE_MOST,
                crate::FILE_TOO_LARGE
            );
            let mut own = std::borrow::Cow::Borrowed(&*pic.style);
            if crate::edit::CellState::locks(&own) {
                own = crate::edit::unlocked(&own).into();
            }
            if whole.is_some() {
                // The parts of it follow.
                crate::edit::set_style(own.to_mut(), "opacity", None);
            }
            escape_xml_attr(&own, &mut escaped);
            escaped.push(';');
        } else if node.cloud_style.is_none()
            && let Some(pic) = &node.picture
        {
            // What can be changed about a picture that the source has.
            if let Some(clip) = &pic.clip {
                style.push_str(&format!("clipPath={clip};"));
            }
            if pic.fixed {
                style.push_str("aspect=fixed;");
            }
            for key in ["flipH", "flipV", "legacyAnchorPoints"] {
                if let Some(v) = crate::edit::style_value(&pic.style, key) {
                    style.push_str(&format!("{key}={v};"));
                }
            }
        }
        if let Some(raw) = node.cloud_style.as_deref() {
            style = cloud_style(node, raw, &style)?;
            // draw.io Desktop can stretch the bitmap to its cell, even with
            // aspect=fixed. Fit the cell itself, retaining the editor's padding
            // for captions, port positions and subsequent resizes.
            let raster_ratio = node.picture.as_ref().and_then(|pic| match &pic.content {
                crate::embedded::Content::Raster { ratio, .. } => Some(*ratio),
                _ => None,
            });
            if (node.picture.is_none() || raster_ratio.is_some())
                && style.contains("shape=image;")
                && style.contains("image=data:image/")
            {
                let (w, h) = if let Some(ratio) = raster_ratio {
                    (ratio, 1.)
                } else if let Some(tree) = node.logo()? {
                    (tree.size().width(), tree.size().height())
                } else {
                    (1., 1.)
                };
                let scale = (b.w / w).min(b.h / h);
                let dx = ((b.w - w * scale) * 0.5).max(0.);
                let dy = ((b.h - h * scale) * 0.5).max(0.);
                style.push_str("imageAspect=1;");
                if dx > 0.001 || dy > 0.001 {
                    style.push_str(&format!("rosoomPadX={dx};rosoomPadY={dy};"));
                    b = crate::Box2::new(b.x + dx, b.y + dy, w * scale, h * scale);
                }
            }
        }
        if !node.font_family.is_empty() && !style.contains("fontFamily=") {
            style.push_str(&format!("fontFamily={};", node.font_family));
        }
        if let Some(fit) = &node.fit {
            let unsaid = fit.unsaid(&style);
            style.push_str(&unsaid);
        }
        style.push_str(node.state.style());
        if let Some(from) = whole.filter(|_| !keep_factors) {
            crate::edit::split_opacity(&mut style, from);
        }
        ensure!(
            out.len() + style.len() <= PAGE_MOST,
            "diagram exceeds expanded page limit"
        );
        escape_xml_attr(&style, &mut escaped);
        let mut style = escaped;
        let collapsed = if node.frame == Some(true) {
            r#" collapsed="1""#
        } else {
            ""
        };
        let state = node.state.attributes();
        let other = match node.state.fold.and_then(|f| f.other) {
            Some((w, h)) => format!(
                "><mxRectangle width=\"{w}\" height=\"{h}\" as=\"alternateBounds\"/></mxGeometry>"
            ),
            None => "/>".to_owned(),
        };
        let mut parent = (node.layer + 1).to_string();
        if let Some(container) = node.group_id.and_then(|id| by_id.get(&id).copied()) {
            parent = format!("n{}", container.id);
            // The stored position belongs to the logical node. The fitted
            // image inside it still needs the inset in parent coordinates.
            let (x, y) = node.relative_to(container.base());
            b.x = x + (b.x - own.x);
            b.y = y + (b.y - own.y);
        }
        // Both snapshots omit the value of an untouched HTML label. The
        // overlay retains the original attribute, including its exact escaping.
        // An explicit empty value still signals deletion of the label.
        if node.html_label.is_some() {
            style.push_str("html=1;");
        } else if node.lost_formatting {
            style.push_str("html=0;");
        }
        let mut value = None;
        if node.html_label.is_none()
            || node.html_edited
            || (saving && !page.origin.contains_node(node.id))
        {
            let mut text = node.html_label.as_deref().unwrap_or(&node.label).to_owned();
            if node.html_label.is_none()
                && style.contains("rosoomFallback=1;")
                && let Some(service) = node.service_name()
                && node.label.len() + 1 + service.len() <= crate::edit::MAX_LABEL_BYTES
            {
                style.push_str("rosoomServiceLabel=1;");
                text.push('\n');
                text.push_str(&service);
            }
            value = Some(text);
        }
        if value.as_deref() == Some("")
            && node.html_label.is_none()
            && node.source_style.is_dimension()
            && node.source_style.contains("rosoomDimAuto=1")
            && let Some(dim) = page.dimension_text(node.id)
        {
            value = Some(dim);
        }
        out.push_str("        ");
        let key = format!("n{}", node.id);
        let end = open_cell(&key, value.as_deref(), node.data.as_deref(), &mut out);
        write!(
            out,
            " style=\"{style}\" vertex=\"1\" parent=\"{parent}\"{collapsed}{state}>\n\
                 <mxGeometry x=\"{}\" y=\"{}\"",
            b.x, b.y
        )?;
        // The size of what is in it is no size of its own.
        if node.fit.is_none() {
            write!(out, " width=\"{}\" height=\"{}\"", b.w, b.h)?;
        }
        writeln!(out, " as=\"geometry\"{other}\n</mxCell>{end}")?;
    }
    let schematic_junctions = page.schematic_junctions();
    for edge in &page.edges {
        ensure!(
            edge.label.len() <= crate::edit::MAX_LABEL_BYTES,
            "edge label exceeds reader 4,096-byte cap"
        );
        let (sh, sa) = hex_rgba(edge.stroke.color);
        let marks = edge.extra.as_deref().unwrap_or_default();
        let inherits = |key, own| page.inherits(marks, key, None, Some(own), edge.plain_ink());
        let stroke_color = if edge.stroke.width == 0. {
            "none"
        } else if inherits("strokeColor", edge.stroke.color) {
            "inherit"
        } else {
            &sh
        };
        let font_size = edge
            .font_size
            .unwrap_or(if edge.sleek { 14.0 } else { 12.0 });
        let mut edge_style = if edge.orthogonal {
            let way = if edge.segment {
                "segment"
            } else {
                "orthogonal"
            };
            format!(
                "edgeStyle={way}EdgeStyle;html=0;strokeColor={stroke_color};strokeWidth={};fontSize={font_size};",
                edge.stroke.width
            )
        } else {
            let way = match edge.elbow_vertical {
                _ if edge.sequence => "edgeStyle=sequenceEdgeStyle;",
                _ if edge.entity => "edgeStyle=entityRelationEdgeStyle;",
                Some(true) => "edgeStyle=elbowEdgeStyle;elbow=vertical;",
                Some(false) => "edgeStyle=elbowEdgeStyle;",
                None => "",
            };
            format!(
                "{way}html=0;strokeColor={stroke_color};strokeWidth={};fontSize={font_size};",
                edge.stroke.width
            )
        };
        let keep_factors = marks.contains("opacity=")
            && edge.stroke.width > 0.
            && crate::edit::matching_opacity(marks, None, edge.stroke.color);
        if let Some(extra) = edge.extra.as_deref() {
            let mut extra = std::borrow::Cow::Borrowed(extra);
            if extra.contains("=inherit") {
                for key in ["strokeColor", "fontColor"] {
                    crate::edit::set_style(extra.to_mut(), key, None);
                }
            }
            // A name such as `blue;` would count more than a colour before it.
            let mut names = String::new();
            for part in extra.split(';').filter(|p| !p.is_empty()) {
                if !keep_factors
                    && (part.starts_with("opacity=") || part.starts_with("strokeOpacity="))
                {
                    continue;
                }
                let to = if part.contains('=') {
                    &mut edge_style
                } else {
                    &mut names
                };
                to.push_str(part);
                to.push(';');
            }
            edge_style.insert_str(0, &names);
        }
        if !edge.font_family.is_empty() {
            edge_style.push_str(&format!("fontFamily={};", edge.font_family));
        }
        if edge.font_style != 0 {
            edge_style.push_str(&format!("fontStyle={};", edge.font_style));
        }
        // draw.io writes an unnamed ink in black, so name the one shown here.
        let ink = edge
            .label_color
            .or(
                (!edge.label.trim().is_empty()).then_some(if edge.stroke.width == 0. {
                    edge.stroke.color
                } else {
                    crate::INK
                }),
            );
        if edge.label_color.is_some_and(|c| inherits("fontColor", c)) {
            edge_style.push_str("fontColor=inherit;");
        } else if let Some(lc) = ink.filter(|_| !edge.plain_ink()) {
            let (lh, _) = hex_rgba(lc);
            edge_style.push_str(&format!("fontColor={lh};"));
        }
        edge_style.push_str(&edge.hang);
        match edge.rounded {
            Some(true) => edge_style.push_str("rounded=1;"),
            Some(false) => edge_style.push_str("rounded=0;"),
            None => {}
        }
        for (key, size) in ["sourceJettySize", "targetJettySize"]
            .iter()
            .zip(edge.jetty)
        {
            if edge.orthogonal && size != crate::edit::JETTY {
                edge_style.push_str(&format!("{key}={size};"));
            }
        }
        if edge.auto_route {
            let mark = crate::edit::route_mark(&edge.waypoints);
            edge_style.push_str(&format!("rosoomRoute={mark};"));
        }
        match edge.stroke.line_shape {
            crate::LineShape::Connector => {}
            crate::LineShape::Link => edge_style.push_str("shape=link;"),
            crate::LineShape::FlexArrow => edge_style.push_str("shape=flexArrow;"),
        }
        if let Some(width) = edge.stroke.line_width {
            edge_style.push_str(&format!("width={width};"));
        }
        for (key, alias, distance) in [
            (
                "sourcePerimeterSpacing",
                "startSpacing",
                edge.stroke.start_space,
            ),
            (
                "targetPerimeterSpacing",
                "endSpacing",
                edge.stroke.end_space,
            ),
        ] {
            if distance != 0. {
                edge_style.push_str(&format!("{key}={distance};{alias}={distance};"));
            }
        }
        if edge.stroke.line_shape == crate::LineShape::FlexArrow
            && !edge_style.contains("fillColor=")
        {
            edge_style.push_str(&format!("fillColor={stroke_color};"));
        }
        if let Some(jump) = edge.stroke.jump {
            let kind = match jump.kind {
                crate::JumpKind::Arc => "arc",
                crate::JumpKind::Gap => "gap",
                crate::JumpKind::Sharp => "sharp",
                crate::JumpKind::Line => "line",
            };
            edge_style.push_str(&format!("jumpStyle={kind};jumpSize={};", jump.size));
        }
        let mut controls = edge.waypoints.clone();
        if edge.curved {
            edge_style.push_str("curved=1;");
            if edge.along_curve {
                edge_style.push_str("curveGeometry=1;");
            }
            if edge.sleek {
                edge_style.push_str("rosoomAutoCurve=1;");
                if !controls.is_empty() {
                    // Made by hand: a mark that no bends have. Without one the
                    // file would count as an old one, see `own_curve`.
                    let mark = crate::edit::route_mark(&[]);
                    edge_style.push_str(&format!("{}={mark};", crate::edit::CURVE_MARK));
                }
            }
            if controls.is_empty() || walls.is_some() {
                // diagrams.net needs explicit control points even for automatic
                // curves. The mark says that nobody made them by hand.
                let met = crate::edit::ends(edge, |id| by_id.get(&id).copied());
                let ways = crate::edit::ways(met, |id| by_id.get(&id).copied());
                let ends = (
                    met[0].map(|e| e.at).or(edge.from_point),
                    met[1].map(|e| e.at).or(edge.to_point),
                );
                let detour = walls.as_ref().and_then(|walls| {
                    walls.around(edge, [ends.0?, ends.1?], ways, &edge.waypoints)
                });
                if let Some(detour) = detour {
                    // The way around other shapes, and which of its points are
                    // bends that somebody made.
                    if controls.is_empty() {
                        let mark = crate::edit::route_mark(&[]);
                        edge_style.push_str(&format!("{}={mark};", crate::edit::CURVE_MARK));
                    }
                    let mark = crate::edit::route_mark(&detour.points);
                    edge_style.push_str(&format!("{}={mark};", crate::edit::DETOUR_MARK));
                    if !detour.pins.is_empty() {
                        let pins: Vec<_> = detour.pins.iter().map(usize::to_string).collect();
                        let pins = pins.join(",");
                        edge_style.push_str(&format!("{}={pins};", crate::edit::DETOUR_PINS));
                    }
                    controls = detour.points;
                } else if controls.is_empty()
                    && let (Some(a), Some(b)) = ends
                {
                    controls.extend(crate::edit::curve_controls(a, b, ways));
                    let mark = crate::edit::route_mark(&controls);
                    edge_style.push_str(&format!("{}={mark};", crate::edit::CURVE_MARK));
                }
            }
        }
        let marker = |enabled: bool, kind: crate::Arrow| {
            if !enabled {
                "none"
            } else {
                match kind {
                    crate::Arrow::Open => "open",
                    crate::Arrow::OpenThin => "openThin",
                    crate::Arrow::Diamond => "diamond",
                    crate::Arrow::DiamondThin => "diamondThin",
                    crate::Arrow::Oval => "oval",
                    crate::Arrow::Circle => "circle",
                    crate::Arrow::Stealth | crate::Arrow::Classic => "classic",
                    crate::Arrow::ClassicThin => "classicThin",
                    crate::Arrow::Triangle | crate::Arrow::Block => "block",
                    crate::Arrow::BlockThin => "blockThin",
                    crate::Arrow::Async => "async",
                    crate::Arrow::OpenAsync => "openAsync",
                    crate::Arrow::DoubleBlock => "doubleBlock",
                    crate::Arrow::ErOne => "ERone",
                    crate::Arrow::ErMandOne => "ERmandOne",
                    crate::Arrow::ErMany => "ERmany",
                    crate::Arrow::ErOneToMany => "ERoneToMany",
                    crate::Arrow::ErZeroToOne => "ERzeroToOne",
                    crate::Arrow::ErZeroToMany => "ERzeroToMany",
                    crate::Arrow::Cross => "cross",
                    crate::Arrow::Dash => "dash",
                    crate::Arrow::CirclePlus => "circlePlus",
                    crate::Arrow::HalfCircle => "halfCircle",
                    crate::Arrow::Box => "box",
                    crate::Arrow::BaseDash => "baseDash",
                }
            }
        };
        let near_junction = |pt: Option<(f32, f32)>| {
            pt.is_some_and(|(px, py)| {
                schematic_junctions
                    .iter()
                    .any(|&(jx, jy)| (px - jx).hypot(py - jy) <= 2.0)
            })
        };
        let auto_start_dot = !schematic_junctions.is_empty()
            && !edge.stroke.start_arrow
            && edge.from_node.is_none()
            && near_junction(edge.from_point);
        let auto_end_dot = !schematic_junctions.is_empty()
            && !edge.stroke.end_arrow
            && edge.to_node.is_none()
            && near_junction(edge.to_point);
        edge_style.push_str(&format!(
            "startArrow={};endArrow={};",
            if auto_start_dot {
                "oval"
            } else {
                marker(edge.stroke.start_arrow, edge.stroke.start_kind)
            },
            if auto_end_dot {
                "oval"
            } else {
                marker(edge.stroke.end_arrow, edge.stroke.end_kind)
            }
        ));
        if auto_start_dot {
            edge_style.push_str("startSize=5;");
        }
        if auto_end_dot {
            edge_style.push_str("endSize=5;");
        }
        match (auto_start_dot, auto_end_dot) {
            (true, true) => edge_style.push_str("rosoomAutoDot=both;"),
            (true, false) => edge_style.push_str("rosoomAutoDot=start;"),
            (false, true) => edge_style.push_str("rosoomAutoDot=end;"),
            (false, false) => {}
        }
        if !edge.stroke.start_fill {
            edge_style.push_str("startFill=0;");
        }
        if !edge.stroke.end_fill {
            edge_style.push_str("endFill=0;");
        }
        if let Some(sz) = edge.stroke.start_size {
            edge_style.push_str(&format!("startSize={sz};"));
        } else if edge.sleek
            && edge.stroke.line_shape == crate::LineShape::Connector
            && edge.stroke.start_arrow
        {
            let sz = crate::arrow::sleek_drawio_marker_size(&edge.stroke, edge.stroke.start_kind);
            edge_style.push_str(&format!("startSize={sz};"));
        }
        if let Some(sz) = edge.stroke.end_size {
            edge_style.push_str(&format!("endSize={sz};"));
        } else if edge.sleek
            && edge.stroke.line_shape == crate::LineShape::Connector
            && edge.stroke.end_arrow
        {
            let sz = crate::arrow::sleek_drawio_marker_size(&edge.stroke, edge.stroke.end_kind);
            edge_style.push_str(&format!("endSize={sz};"));
        }
        if edge.stroke.dash.is_empty() && !edge.stroke.fixed_dash {
            edge_style.push_str("fixDash=0;");
        }
        if !edge.stroke.dash.is_empty() {
            let fixed = edge.stroke.fixed_dash;
            let scale = if fixed { 1. } else { edge.stroke.width.max(1.) };
            edge_style.push_str(if fixed {
                "dashed=1;fixDash=1;dashPattern="
            } else {
                "dashed=1;fixDash=0;dashPattern="
            });
            edge_style.push_str(
                &edge
                    .stroke
                    .dash
                    .iter()
                    .map(|v| (v / scale).to_string())
                    .collect::<Vec<_>>()
                    .join(" "),
            );
            edge_style.push(';');
        }
        if !keep_factors && edge.stroke.color[3] < 255 {
            let opacity = (sa * 100.0).round() as u32;
            if edge.stroke.width == 0. {
                edge_style.push_str(&format!("textOpacity={opacity};"));
            } else {
                edge_style.push_str(&format!("strokeOpacity={opacity};"));
            }
        }
        if let Some([.., alpha @ 0..=254]) = edge.label_color.filter(|_| edge.stroke.width > 0.) {
            let opacity = (f32::from(alpha) / 2.55).round() as u32;
            edge_style.push_str(&format!("textOpacity={opacity};"));
        }
        for (role, terminal, fixing) in [
            ("exit", edge.from_node, edge.from_fixing),
            ("entry", edge.to_node, edge.to_fixing),
        ] {
            // draw.io places an end without a point wherever the line meets the border.
            let Some((_, port)) = terminal.filter(|(_, p)| *p != crate::edit::Port::Floating)
            else {
                continue;
            };
            let (x, y) = port.drawio_ratio();
            edge_style.push_str(&format!(
                "{role}X={x};{role}Y={y};{role}Dx={};{role}Dy={};",
                fixing.dx, fixing.dy
            ));
            if fixing.off_border {
                edge_style.push_str(&format!("{role}Perimeter=0;"));
            } else if fixing.explicit_perimeter {
                edge_style.push_str(&format!("{role}Perimeter=1;"));
            }
        }
        if let Some(rtl) = edge.rtl {
            edge_style.push_str(if rtl {
                "textDirection=rtl;"
            } else {
                "textDirection=ltr;"
            });
        }
        edge_style.push_str(edge.state.style());
        let state = edge.state.attributes();
        let mut parent = (edge.layer + 1).to_string();
        let mut origin = (0., 0.);
        if let Some(n) = edge.group_id.and_then(|id| by_id.get(&id).copied()) {
            parent = format!("n{}", n.id);
            let base = n.base();
            origin = (base.x, base.y);
        }
        let local = |(x, y): (f32, f32)| (x - origin.0, y - origin.1);
        let src_attr = edge
            .from_node
            .map(|(nid, _)| format!(" source=\"n{nid}\""))
            .unwrap_or_default();
        let tgt_attr = edge
            .to_node
            .map(|(nid, _)| format!(" target=\"n{nid}\""))
            .unwrap_or_default();
        if edge.html_label.is_some() {
            edge_style = edge_style.replace("html=0;", "html=1;");
        }
        out.push_str("        ");
        let key = format!("e{}", edge.id);
        let value = edge.html_label.as_deref().unwrap_or(&edge.label);
        let end = open_cell(&key, Some(value), edge.data.as_deref(), &mut out);
        out.push_str(" style=\"");
        escape_xml_attr(&edge_style, &mut out);
        out.push_str(&format!(
            "\" edge=\"1\" parent=\"{parent}\"{src_attr}{tgt_attr}{state}>\n\
                 <mxGeometry{} width=\"120\" height=\"28\" relative=\"1\" as=\"geometry\">\n",
            place_attrs(&edge.place)
        ));
        out.push_str(&offset_point(&edge.place));
        if let (None, Some((sx, sy))) = (
            edge.from_node,
            edge.local_from.or_else(|| edge.from_point.map(local)),
        ) {
            out.push_str(&format!(
                "          <mxPoint x=\"{sx}\" y=\"{sy}\" as=\"sourcePoint\"/>\n"
            ));
        }
        if let (None, Some((tx, ty))) = (
            edge.to_node,
            edge.local_to.or_else(|| edge.to_point.map(local)),
        ) {
            out.push_str(&format!(
                "          <mxPoint x=\"{tx}\" y=\"{ty}\" as=\"targetPoint\"/>\n"
            ));
        }
        if !controls.is_empty() {
            out.push_str("          <Array as=\"points\">\n");
            for (index, point) in controls.into_iter().enumerate() {
                let (wx, wy) = edge
                    .local_waypoints
                    .as_deref()
                    .and_then(|points| points.get(index))
                    .copied()
                    .unwrap_or_else(|| local(point));
                out.push_str(&format!("            <mxPoint x=\"{wx}\" y=\"{wy}\"/>\n"));
            }
            out.push_str("          </Array>\n");
        }
        out.push_str(&format!("        </mxGeometry>\n        </mxCell>{end}\n"));
        for label in &edge.labels {
            out.push_str("        ");
            let key = format!("l{}", label.id);
            let value = label.html.as_deref().unwrap_or(&label.text);
            let end = open_cell(&key, Some(value), label.data.as_deref(), &mut out);
            out.push_str(" style=\"");
            escape_xml_attr(&label.style, &mut out);
            let size = |name: &str, v: Option<f32>| {
                v.map_or_else(String::new, |v| format!(" {name}=\"{v}\""))
            };
            out.push_str(&format!(
                "\" vertex=\"1\" connectable=\"0\" parent=\"e{}\">\n\
                 <mxGeometry{}{}{} relative=\"1\" as=\"geometry\">\n{}</mxGeometry>\n</mxCell>{end}\n",
                edge.id,
                place_attrs(&label.place),
                size("width", label.size.0),
                size("height", label.size.1),
                offset_point(&label.place)
            ));
        }
    }
    out.push_str("      </root>\n    </mxGraphModel>\n  </diagram>\n");
    Ok(out)
}
/// Begin a cell with this name and label, up to its other attributes. Names and
/// values stand in an element around it. What is returned closes that one.
fn open_cell(
    key: &str,
    value: Option<&str>,
    data: Option<&crate::edit::CellData>,
    out: &mut String,
) -> &'static str {
    let set = |out: &mut String, name: &str, value: &str| {
        out.push(' ');
        out.push_str(name);
        out.push_str("=\"");
        escape_xml_attr(value, out);
        out.push('"');
    };
    let Some(data) = data else {
        out.push_str("<mxCell");
        set(out, "id", key);
        if let Some(value) = value {
            set(out, "value", value);
        }
        return "";
    };
    out.push_str("<object");
    if let Some(value) = value {
        set(out, "label", value);
    }
    if data.fills {
        set(out, "placeholders", "1");
    }
    for (name, value) in &data.entries {
        set(out, name, value);
    }
    set(out, "id", key);
    out.push_str("><mxCell");
    "</object>"
}

/// The place of a label along a connector, unless it is the middle.
fn place_attrs(place: &crate::edit::Place) -> String {
    let mut out = String::new();
    for (key, v) in [("x", place.along), ("y", place.away)] {
        if v != 0. {
            out.push_str(&format!(" {key}=\"{v}\""));
        }
    }
    out
}

/// The diagram as a PDF holds it: the `<mxfile>` of [`write_drawio`] in a zlib
/// stream, which is what `/FlateDecode` says.
pub fn drawio_for_pdf(session: &DiagramSession) -> Result<Vec<u8>> {
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write;
    let xml = write_drawio(session)?;
    let start = xml.find("<mxfile").context("missing diagram file")?;
    let mut stream = ZlibEncoder::new(Vec::new(), Compression::default());
    stream.write_all(xml[start..].trim_end().as_bytes())?;
    Ok(stream.finish()?)
}

fn offset_point(place: &crate::edit::Place) -> String {
    let (x, y) = place.offset;
    if (x, y) == (0., 0.) {
        return String::new();
    }
    format!("          <mxPoint x=\"{x}\" y=\"{y}\" as=\"offset\"/>\n")
}
/// draw.io stores encodeURIComponent(model) as raw DEFLATE and base64.
/// Preserve the page wrapper, including imported IDs and extension attributes.
pub(crate) fn compress_page(page: &mut String) -> Result<()> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use flate2::{Compression, write::DeflateEncoder};
    use std::io::Write;
    // A diagram attribute can use a prefix declared on mxfile. Only the
    // graph being compressed has to be a standalone XML document.
    let start = crate::preserve::opening_end(page)?;
    let end = page.rfind("</diagram>").context("missing diagram end")?;
    let body = &page[start..end];
    let doc = roxmltree::Document::parse(body)?;
    let model = doc.root_element().range();
    let encoded =
        percent_encoding::utf8_percent_encode(&body[model], percent_encoding::NON_ALPHANUMERIC)
            .to_string();
    ensure!(
        encoded.len() <= crate::MAX_DOCUMENT_BYTES,
        "encoded page exceeds expansion limit"
    );
    let deflate = |prefix: usize| -> Result<Vec<u8>> {
        // Non-final stored blocks precede the compressed remainder. This
        // keeps very repetitive pages within the same 150:1 reader limit.
        let mut bytes = Vec::new();
        for block in encoded.as_bytes()[..prefix].chunks(u16::MAX as usize) {
            let len = block.len() as u16;
            bytes.push(0);
            bytes.extend(len.to_le_bytes());
            bytes.extend((!len).to_le_bytes());
            bytes.extend(block);
        }
        let mut stream = DeflateEncoder::new(bytes, Compression::default());
        stream.write_all(&encoded.as_bytes()[prefix..])?;
        Ok(stream.finish()?)
    };
    let mut data = deflate(0)?;
    if encoded.len() > data.len() * 150 {
        data = deflate(encoded.len().div_ceil(150))?;
    }
    page.replace_range(start..end, &STANDARD.encode(data));
    Ok(())
}
/// Serialize all pages of `session` into a standards-compliant `.drawio` (`<mxfile>`) XML document.
/// Fails closed if the output would exceed Rosoom's reader limits for labels, XML or expanded scenes.
pub fn write_drawio(session: &DiagramSession) -> Result<String> {
    const MAX_DRAWIO_XML_BYTES: usize = crate::MAX_DOCUMENT_BYTES;
    ensure!(!session.pages().is_empty(), "diagram has no pages");
    let mut out = String::with_capacity(2048);
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let vars = session.vars.as_deref();
    session.around.open(session.pages().len(), vars, &mut out)?;
    for (p_idx, page) in session.pages().iter().enumerate() {
        let mut diagram = String::new();
        session.around.between(p_idx, &mut out);
        let generated = canonical_page(page, p_idx, Purpose::Saved)?;
        if let Some(original) = page.origin.unchanged_compressed(&generated) {
            out.push_str("  ");
            out.push_str(original);
            out.push('\n');
        } else {
            page.origin.write(&generated, &mut diagram)?;
            if page.origin.should_compress(diagram.len()) {
                compress_page(&mut diagram)?;
            }
            out.push_str(&diagram);
        }
        ensure!(out.len() <= MAX_DRAWIO_XML_BYTES, crate::FILE_TOO_LARGE);
    }
    session.around.close(session.pages().len(), &mut out);
    ensure!(out.len() <= MAX_DRAWIO_XML_BYTES, crate::FILE_TOO_LARGE);
    // Validate the complete output with the same scene limits. Exact matches
    // already have their decoded text, which is what the scene budget counts.
    let mut labels = std::collections::HashMap::new();
    for page in session.pages() {
        for n in &page.nodes {
            if let Some(html) = n.html_label.as_deref() {
                labels.insert(html, n.label.as_str());
            }
        }
        for e in &page.edges {
            if let Some(html) = e.html_label.as_deref() {
                labels.insert(html, e.label.as_str());
            }
        }
    }
    crate::formats::parse_cached(out.as_bytes(), None, &labels, &Default::default())
        .context("serialized .drawio exceeds reader compatibility limits")?;
    Ok(out)
}

/// The document for a recovery copy, larger than a save makes a file. `keep`
/// what its file has around the shapes, wherever that is possible. Also says
/// whether something of it had to go.
pub(crate) fn write_wide(session: &DiagramSession, keep: bool) -> Result<(String, bool)> {
    let mut lost = false;
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let bare = crate::preserve::Around::default();
    let (around, vars) = if keep {
        (&session.around, session.vars.as_deref())
    } else {
        (&bare, Some(session.vars()))
    };
    around.open(session.pages().len(), vars, &mut out)?;
    for (index, page) in session.pages().iter().enumerate() {
        around.between(index, &mut out);
        let mut generated = page_xml(page, index, Purpose::Saved, !keep)?;
        let mut diagram = String::new();
        if !keep || page.origin.write(&generated, &mut diagram).is_err() {
            if page.origin.is_some() {
                lost = true;
                // Written once more, now that the file has nothing of it.
                let mut page = page.clone();
                page.origin = Default::default();
                generated = page_xml(&page, index, Purpose::Saved, true)?;
            }
            diagram = generated;
        }
        out.push_str(&diagram);
        ensure!(
            out.len() <= crate::formats::WIDE.file,
            crate::FILE_TOO_LARGE
        );
    }
    around.close(session.pages().len(), &mut out);
    Ok((out, lost || !keep && session.around.is_some()))
}

#[cfg(not(target_arch = "wasm32"))]
/// Atomically publish a new .drawio file. Existing paths are never replaced.
pub fn save_drawio_atomic(
    session: &DiagramSession,
    target: &Path,
    protected_input: Option<&Path>,
) -> Result<()> {
    let xml = write_drawio(session)?;
    write_atomic(xml.as_bytes(), target, protected_input)
}

#[cfg(not(target_arch = "wasm32"))]
/// Atomically publish a new SVG file. Existing paths are never replaced.
pub fn save_svg_atomic(
    session: &DiagramSession,
    page_idx: usize,
    target: &Path,
    protected_input: Option<&Path>,
) -> Result<()> {
    let svg = write_svg(session, page_idx)?;
    write_atomic(svg.as_bytes(), target, protected_input)
}

#[cfg(not(target_arch = "wasm32"))]
/// Publish a new file without replacing any existing directory entry, even if
/// another process creates it while the temporary file is being written.
pub fn create_atomic(content: &[u8], target: &Path) -> Result<()> {
    write_atomic(content, target, None)
}

#[cfg(not(target_arch = "wasm32"))]
fn write_atomic(content: &[u8], target: &Path, protected_input: Option<&Path>) -> Result<()> {
    ensure!(
        !protected_input.is_some_and(|src| paths_alias(src, target)),
        "refusing to overwrite protected input diagram"
    );
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stem = target
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("diagram");
    let pid = std::process::id();
    let mut created: Option<(std::path::PathBuf, fs::File)> = None;
    for attempt in 0u32..64 {
        let candidate = parent.join(format!(".{stem}.tmp.{pid}.{attempt}"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&candidate) {
            Ok(file) => {
                created = Some((candidate, file));
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err).context("create temporary diagram"),
        }
    }
    let Some((temp, mut file)) = created else {
        anyhow::bail!("failed to allocate unique temporary diagram file");
    };
    let write_res = file.write_all(content).and_then(|_| file.sync_all());
    if let Err(err) = write_res {
        drop(file);
        let _ = fs::remove_file(&temp);
        return Err(err).context("write temporary diagram");
    }
    drop(file);
    if let Err(err) = crate::new_name::publish(&temp, target) {
        let _ = fs::remove_file(&temp);
        return Err(err).context("commit saved diagram");
    }
    #[cfg(unix)]
    {
        // The file is there, also on a drive that cannot flush a folder.
        let _ = fs::File::open(parent).and_then(|dir| dir.sync_all());
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn paths_alias(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(ca), Ok(cb)) if ca == cb) {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if matches!(
            (fs::metadata(a), fs::metadata(b)),
            (Ok(ma), Ok(mb)) if ma.dev() == mb.dev() && ma.ino() == mb.ino()
        ) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Box2;
    use crate::edit::{DiagramSession, NodeKind, Port};
    use crate::new_name::stick;

    #[test]
    fn compression_keeps_extension_attributes_on_the_page() {
        let mut page = String::from(
            r#"<diagram f:note="a > b" name="P"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/></root></mxGraphModel></diagram>"#,
        );
        compress_page(&mut page).unwrap();
        assert!(page.starts_with(r#"<diagram f:note="a > b" name="P">"#));
        let xml = format!(r#"<mxfile xmlns:f="urn:file">{page}</mxfile>"#);
        let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        assert_eq!(session.pages()[0].name, "P");
        assert!(write_drawio(&session).unwrap().contains(&page));
    }

    /// USB sticks with exFAT or FAT32 refuse every hard link.
    #[test]
    fn a_new_file_is_saved_without_hard_links() {
        let folder = std::env::temp_dir().join(format!("rosoom-stick-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir(&folder).unwrap();
        let count = || fs::read_dir(&folder).unwrap().count();
        let session = DiagramSession::new_blank(800., 600.).unwrap();
        let (drawing, picture) = (folder.join("مخطط.drawio"), folder.join("مخطط.svg"));
        stick::pretend(|| save_drawio_atomic(&session, &drawing, None)).unwrap();
        stick::pretend(|| save_svg_atomic(&session, 0, &picture, None)).unwrap();
        let saved = fs::read(&drawing).unwrap();
        DiagramSession::from_drawio(&saved).unwrap();
        assert!(fs::read_to_string(&picture).unwrap().contains("<svg"));
        // One that is there stays, and nothing is left beside it.
        assert!(stick::pretend(|| create_atomic(b"late", &drawing)).is_err());
        assert_eq!(fs::read(&drawing).unwrap(), saved);
        assert_eq!(count(), 2);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_new_file_is_saved_in_a_folder_with_a_long_path() {
        let root = std::env::temp_dir().join(format!("rosoom-long-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let folder = (0..6).fold(root.clone(), |path, _| {
            path.join("long name ".repeat(5) + "x")
        });
        assert!(folder.as_os_str().len() > 300);
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("new.drawio");
        create_atomic(b"whole", &file).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"whole");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn descriptions_round_trip_and_escape() -> anyhow::Result<()> {
        use crate::edit::{CellData, DataChange};
        let mut s = DiagramSession::new_blank(400., 300.)?;
        let id = s.add_node(
            0,
            NodeKind::Ellipse,
            Box2::new(20., 20., 100., 60.),
            "Start",
        )?;
        let data = |v: &str| CellData {
            entries: vec![
                ("description".into(), v.into()),
                ("private".into(), "never export".into()),
            ],
            ..Default::default()
        };
        s.set_data(
            0,
            DataChange {
                cell: Some((id, data("بداية <flow> & end"))),
                page: Some(data("Overview")),
                file: None,
            },
        )?;
        let reopened = DiagramSession::from_drawio(write_drawio(&s)?.as_bytes())?;
        let svg = write_svg(&reopened, 0)?;
        assert!(!svg.contains("never export"));
        let doc = roxmltree::Document::parse(&svg)?;
        let desc: Vec<_> = doc
            .descendants()
            .filter(|n| n.has_tag_name("desc"))
            .map(|n| n.text().unwrap())
            .collect();
        assert_eq!(desc, ["Overview", "بداية <flow> & end"]);
        Ok(())
    }

    #[test]
    fn svg_and_drawio_writers_escape_xml_and_round_trip_through_parser() {
        let mut s = DiagramSession::new_blank(800.0, 600.0).unwrap();
        let n1 = s
            .add_node(
                0,
                NodeKind::RoundedRect,
                Box2::new(60.0, 80.0, 180.0, 70.0),
                "بداية <script> & \"اختبار\"",
            )
            .unwrap();
        s.set_node_label(0, n1, "بداية <script> & \"اختبار\"", Some(true))
            .unwrap();
        let n2 = s
            .add_node(
                0,
                NodeKind::Ellipse,
                Box2::new(360.0, 80.0, 140.0, 70.0),
                "نهاية",
            )
            .unwrap();
        s.add_edge(0, (n1, Port::East), (n2, Port::West), true, "تدفق")
            .unwrap();

        let svg = write_svg(&s, 0).expect("write_svg succeeds");
        assert!(svg.contains("&lt;script&gt;"));
        assert!(!svg.contains("<script>"));
        assert!(svg.contains("direction=\"rtl\""));
        let parsed_svg = crate::parse(svg.as_bytes()).expect("reparse written svg");
        assert_eq!(parsed_svg.pages.len(), 1);

        let drawio = write_drawio(&s).expect("write_drawio succeeds");
        assert!(drawio.contains("&lt;script&gt;"));
        assert!(!drawio.contains("<script>"));
        let parsed_drawio = crate::parse(drawio.as_bytes()).expect("reparse written drawio");
        assert_eq!(parsed_drawio.pages.len(), 1);
        assert!(
            parsed_drawio.pages[0].items.len() >= 2,
            "reparsed drawio must contain emitted shapes/connectors"
        );
        // Verify html=0 preserves literal `<script>` verbatim when reparsed by Rosoom!
        let has_literal_script = parsed_drawio.pages[0].items.iter().any(|item| match item {
            crate::Item::Text(tb) => {
                tb.text == "بداية <script> & \"اختبار\"" && tb.rtl == Some(true)
            }
            _ => false,
        });
        assert!(
            has_literal_script,
            "drawio round-trip must preserve literal <script> text and RTL flag verbatim"
        );

        // Verify detached connector survives drawio round-trip via sourcePoint/targetPoint!
        s.delete_node(0, n1).unwrap();
        let detached_drawio = write_drawio(&s).expect("write detached drawio");
        assert!(detached_drawio.contains("as=\"sourcePoint\""));
        let reparsed_detached =
            crate::parse(detached_drawio.as_bytes()).expect("reparse detached drawio");
        assert!(
            reparsed_detached.pages[0]
                .items
                .iter()
                .any(|item| matches!(item, crate::Item::Connector { .. })),
            "detached connector must survive .drawio save and reopen"
        );

        // Verify branching dirty state (save rev 1 -> undo -> new edit stays dirty).
        let mut ds = DiagramSession::new_blank(800.0, 600.0).unwrap();
        let a = ds
            .add_node(
                0,
                NodeKind::Parallelogram,
                Box2::new(40.0, 40.0, 120.0, 60.0),
                "سطر ١\nسطر ٢",
            )
            .unwrap();
        ds.mark_saved();
        assert!(!ds.is_dirty());
        assert!(ds.undo());
        assert!(ds.is_dirty());
        ds.add_node(
            0,
            NodeKind::Rectangle,
            Box2::new(10.0, 10.0, 80.0, 40.0),
            "alt",
        )
        .unwrap();
        assert!(ds.is_dirty());
        let _ = a;

        // Atomic save protects source file from clobbering and round-trips both formats.
        #[cfg(not(target_arch = "wasm32"))]
        {
            let dir = std::env::temp_dir().join(format!("rosoom-save-test-{}", std::process::id()));
            let _ = fs::create_dir_all(&dir);
            let drawio_path = dir.join("flow.drawio");
            let svg_path = dir.join("flow.svg");
            save_drawio_atomic(&s, &drawio_path, None).unwrap();
            assert!(save_drawio_atomic(&s, &drawio_path, Some(&drawio_path)).is_err());
            save_svg_atomic(&s, 0, &svg_path, Some(&drawio_path)).unwrap();
            assert!(fs::read_to_string(&svg_path).unwrap().contains("<svg"));
            let _ = fs::remove_file(&drawio_path);
            let _ = fs::remove_file(&svg_path);
            let _ = fs::remove_dir(&dir);
        }
    }

    #[test]
    fn round3_regressions_geometry_opacity_stroke_and_budgets() {
        // 1. East-to-North perpendicular orthogonal elbow + rotated node ports round-trip exact points!
        let mut s = DiagramSession::new_blank(1000.0, 800.0).unwrap();
        let a = s
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(100.0, 100.0, 120.0, 60.0),
                "A",
            )
            .unwrap();
        let b = s
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(360.0, 260.0, 120.0, 60.0),
                "B",
            )
            .unwrap();
        let e1 = s
            .add_edge(0, (a, Port::East), (b, Port::North), true, "")
            .unwrap();
        let pts_en = s.resolve_edge_points(0, e1).unwrap();
        // East of A is (220, 130); North of B is (420, 260).
        // Must leave East horizontally and approach North vertically: [(220,130), (420,130), (420,260)].
        assert_eq!(pts_en.len(), 3);
        assert!((pts_en[0].0 - 220.0).abs() < 0.1 && (pts_en[0].1 - 130.0).abs() < 0.1);
        assert!((pts_en[1].0 - 420.0).abs() < 0.1 && (pts_en[1].1 - 130.0).abs() < 0.1);
        assert!((pts_en[2].0 - 420.0).abs() < 0.1 && (pts_en[2].1 - 260.0).abs() < 0.1);

        // Rotate A by 90 degrees so its East port now points South (vertical!) and moves to (160, 190).
        s.rotate_node(0, a, 90.0).unwrap();
        let pts_rot = s.resolve_edge_points(0, e1).unwrap();
        assert_eq!(
            pts_rot.len(),
            4,
            "rotated South-to-North should form V-H-V elbow"
        );
        assert!((pts_rot[0].0 - 160.0).abs() < 0.1 && (pts_rot[0].1 - 190.0).abs() < 0.1);
        assert!((pts_rot[1].0 - 160.0).abs() < 0.1); // vertical first segment

        // Save to .drawio and verify reloaded connector points match edited points within 0.1px!
        let drawio = write_drawio(&s).unwrap();
        let parsed = crate::parse(drawio.as_bytes()).unwrap();
        let reloaded_pts = parsed.pages[0]
            .items
            .iter()
            .find_map(|i| match i {
                crate::Item::Connector { points, .. } => Some(points.clone()),
                _ => None,
            })
            .expect("reloaded connector present");
        assert_eq!(reloaded_pts.len(), pts_rot.len());
        for (got, exp) in reloaded_pts.iter().zip(pts_rot.iter()) {
            assert!(
                (got.0 - exp.0).abs() < 0.1 && (got.1 - exp.1).abs() < 0.1,
                "connector point mismatch: got {got:?} vs expected {exp:?}"
            );
        }

        // 2. Semi-transparent fillOpacity & zero-width stroke round-trip faithfully!
        let mut st_s = DiagramSession::new_blank(600.0, 400.0).unwrap();
        let n = st_s
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(20.0, 20.0, 100.0, 60.0),
                "",
            )
            .unwrap();
        st_s.set_node_style(
            0,
            n,
            Some(Some([10, 20, 30, 128])),
            Some([40, 50, 60, 255]),
            Some(0.0),
        )
        .unwrap();
        let st_xml = write_drawio(&st_s).unwrap();
        let st_doc = crate::parse(st_xml.as_bytes()).unwrap();
        let sh = st_doc.pages[0]
            .items
            .iter()
            .find_map(|i| match i {
                crate::Item::Shape(sh) => Some(sh),
                _ => None,
            })
            .expect("reloaded shape");
        match &sh.fill {
            Some(crate::Fill::Solid([10, 20, 30, alpha])) => {
                assert!(
                    (*alpha as i16 - 128).abs() <= 2,
                    "expected ~50% alpha, got {alpha}"
                );
            }
            other => panic!("unexpected reloaded fill: {other:?}"),
        }
        assert!(
            sh.stroke.is_none(),
            "zero-width stroke must round-trip as no stroke"
        );

        // 3. Label > 4,096 bytes rejected and add_page enforces aggregate session text budget.
        let mut bs = DiagramSession::new_blank(600.0, 400.0).unwrap();
        assert!(
            bs.add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(0.0, 0.0, 50.0, 50.0),
                "a".repeat(4097)
            )
            .is_err()
        );
        // Fill nearly all of MAX_SESSION_TEXT_BYTES, then verify add_page cannot exceed it.
        let chunk = "x".repeat(4096);
        let chunks = crate::edit::MAX_SESSION_TEXT_BYTES / chunk.len() - 1;
        for i in 0..chunks {
            bs.add_node(
                0,
                NodeKind::Rectangle,
                Box2::new((i * 10) as f32, 0.0, 20.0, 20.0),
                chunk.clone(),
            )
            .unwrap();
        }
        // Remaining budget < 4096; add exact filler to leave < 20 bytes remaining.
        let used = 6 + chunks * 4096;
        let fill_len = crate::edit::MAX_SESSION_TEXT_BYTES - used - 5;
        bs.add_node(
            0,
            NodeKind::Rectangle,
            Box2::new(0.0, 40.0, 20.0, 20.0),
            "y".repeat(fill_len),
        )
        .unwrap();
        assert!(
            bs.add_page("PageNameExceedingBudget", 600.0, 400.0)
                .is_err(),
            "add_page must enforce aggregate session text budget"
        );
        // Verify full session still serializes cleanly and passes reader validation!
        assert!(write_drawio(&bs).is_ok());
    }

    #[test]
    fn round4_regressions_signed_port_normals_label_midpoint_and_zero_width_connector() {
        // 1. Same-facing East->East ports route outward past the target's right edge (never through interior).
        let mut s = DiagramSession::new_blank(800.0, 400.0).unwrap();
        let left = s
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(20.0, 20.0, 80.0, 60.0),
                "",
            )
            .unwrap();
        let right = s
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(300.0, 20.0, 100.0, 60.0),
                "",
            )
            .unwrap();
        let e = s
            .add_edge(0, (left, Port::East), (right, Port::East), true, "")
            .unwrap();
        let pts = s.resolve_edge_points(0, e).unwrap();
        // Starts at (100, 50) going East (+x), ends at (400, 50) arriving from right (>400)!
        assert!(
            pts.len() >= 4,
            "same-facing East->East must route around: {pts:?}"
        );
        assert!(pts[1].0 > pts[0].0, "first segment must exit East: {pts:?}");
        assert!(
            pts[pts.len() - 2].0 > pts[pts.len() - 1].0,
            "final segment must enter East port from right (>400), not through interior: {pts:?}"
        );
        // Reopened .drawio matches exact points!
        let xml = write_drawio(&s).unwrap();
        let doc = crate::parse(xml.as_bytes()).unwrap();
        let reloaded = doc.pages[0]
            .items
            .iter()
            .find_map(|i| match i {
                crate::Item::Connector { points, .. } => Some(points.clone()),
                _ => None,
            })
            .expect("connector reloaded");
        assert_eq!(reloaded.len(), pts.len());
        for (a, b) in reloaded.iter().zip(pts.iter()) {
            assert!((a.0 - b.0).abs() < 0.1 && (a.1 - b.1).abs() < 0.1);
        }

        // 2. Connector label center, box dimensions, and font size match across editor and .drawio round-trip.
        let mut ls = DiagramSession::new_blank(1000.0, 800.0).unwrap();
        let a = ls
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(100.0, 100.0, 120.0, 60.0),
                "",
            )
            .unwrap();
        let b = ls
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(360.0, 260.0, 120.0, 60.0),
                "",
            )
            .unwrap();
        ls.add_edge(0, (a, Port::East), (b, Port::North), true, "رابط")
            .unwrap();
        let ed_doc = ls.to_document().unwrap();
        let ed_tb = ed_doc.pages[0]
            .items
            .iter()
            .find_map(|i| match i {
                crate::Item::Text(tb) if tb.text == "رابط" => Some(tb),
                _ => None,
            })
            .expect("editor edge label");
        let rt_xml = write_drawio(&ls).unwrap();
        let rt_doc = crate::parse(rt_xml.as_bytes()).unwrap();
        let rt_tb = rt_doc.pages[0]
            .items
            .iter()
            .find_map(|i| match i {
                crate::Item::Text(tb) if tb.text == "رابط" => Some(tb),
                _ => None,
            })
            .expect("reloaded edge label");
        assert!((ed_tb.bounds.center().0 - rt_tb.bounds.center().0).abs() < 0.5);
        assert!((ed_tb.bounds.center().1 - rt_tb.bounds.center().1).abs() < 0.5);
        assert!((ed_tb.bounds.w - rt_tb.bounds.w).abs() < 0.5);
        assert!((ed_tb.bounds.h - rt_tb.bounds.h).abs() < 0.5);
        assert!((ed_tb.size - rt_tb.size).abs() < 0.1);

        // 3. Zero-width connector suppresses connector paint while preserving its label.
        let zero_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<mxfile><diagram id="p1" name="P1"><mxGraphModel pageWidth="400" pageHeight="300"><root>
<mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="e1" value="ZeroEdge" style="html=0;strokeColor=#000000;strokeWidth=0;" edge="1" parent="1">
<mxGeometry relative="1" as="geometry"><mxPoint x="20" y="20" as="sourcePoint"/><mxPoint x="200" y="100" as="targetPoint"/></mxGeometry>
</mxCell>
</root></mxGraphModel></diagram></mxfile>"#;
        let zdoc = crate::parse(zero_xml.as_bytes()).unwrap();
        assert!(
            !zdoc.pages[0]
                .items
                .iter()
                .any(|i| matches!(i, crate::Item::Connector { .. })),
            "zero-width connector must not emit a paintable Connector item"
        );
        assert!(
            zdoc.pages[0]
                .items
                .iter()
                .any(|i| matches!(i, crate::Item::Text(tb) if tb.text == "ZeroEdge")),
            "zero-width connector label must still be preserved"
        );

        // 4. Verify ZERO interior crossings and ZERO immediate reversals across same-facing,
        //    backward perpendicular, transposed, and rotated orthogonal routes + node spacing=6 parity.
        let assert_clean_ortho = |pts: &[(f32, f32)], boxes: &[Box2]| {
            // No immediate 180-degree segment reversals.
            for w in pts.windows(3) {
                let v1 = (w[1].0 - w[0].0, w[1].1 - w[0].1);
                let v2 = (w[2].0 - w[1].0, w[2].1 - w[1].1);
                let dot = v1.0 * v2.0 + v1.1 * v2.1;
                let cross = (v1.0 * v2.1 - v1.1 * v2.0).abs();
                assert!(
                    !(cross < 1e-2 && dot < -1e-2),
                    "immediate segment reversal in {pts:?} at {w:?}"
                );
            }
            // No segment intersects strict interior of any endpoint box.
            for seg in pts.windows(2) {
                let (x0, y0) = seg[0];
                let (x1, y1) = seg[1];
                let min_x = x0.min(x1);
                let max_x = x0.max(x1);
                let min_y = y0.min(y1);
                let max_y = y0.max(y1);
                for b in boxes {
                    let eps = 0.5;
                    let horiz = (y0 - y1).abs() < 1e-2;
                    let vert = (x0 - x1).abs() < 1e-2;
                    if horiz {
                        let y_in = y0 > b.y + eps && y0 < b.y + b.h - eps;
                        let x_overlap = max_x > b.x + eps && min_x < b.x + b.w - eps;
                        assert!(
                            !(y_in && x_overlap),
                            "horizontal segment {seg:?} crosses box interior {b:?} in {pts:?}"
                        );
                    }
                    if vert {
                        let x_in = x0 > b.x + eps && x0 < b.x + b.w - eps;
                        let y_overlap = max_y > b.y + eps && min_y < b.y + b.h - eps;
                        assert!(
                            !(x_in && y_overlap),
                            "vertical segment {seg:?} crosses box interior {b:?} in {pts:?}"
                        );
                    }
                }
            }
        };

        // 4a. Same-facing East->East clears target box interior completely!
        assert_clean_ortho(
            &pts,
            &[
                Box2::new(20.0, 20.0, 80.0, 60.0),
                Box2::new(300.0, 20.0, 100.0, 60.0),
            ],
        );

        // 4b. Backward perpendicular East (100,200) -> North (400,100) has zero reversals & crossings.
        let mut bp = DiagramSession::new_blank(800.0, 400.0).unwrap();
        let n_src = bp
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(20.0, 170.0, 80.0, 60.0),
                "S",
            )
            .unwrap();
        let n_dst = bp
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(340.0, 100.0, 120.0, 60.0),
                "T",
            )
            .unwrap();
        let e_bp = bp
            .add_edge(0, (n_src, Port::East), (n_dst, Port::North), true, "")
            .unwrap();
        let bp_pts = bp.resolve_edge_points(0, e_bp).unwrap();
        assert_clean_ortho(
            &bp_pts,
            &[
                Box2::new(20.0, 170.0, 80.0, 60.0),
                Box2::new(340.0, 100.0, 120.0, 60.0),
            ],
        );

        // 4c. Closely-spaced East->East (10px gap): (20,100,80,60) -> (110,100,100,60).
        let mut ce = DiagramSession::new_blank(800.0, 400.0).unwrap();
        let c1 = ce
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(20.0, 100.0, 80.0, 60.0),
                "",
            )
            .unwrap();
        let c2 = ce
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(110.0, 100.0, 100.0, 60.0),
                "",
            )
            .unwrap();
        let ec = ce
            .add_edge(0, (c1, Port::East), (c2, Port::East), true, "")
            .unwrap();
        let ce_pts = ce.resolve_edge_points(0, ec).unwrap();
        assert_clean_ortho(
            &ce_pts,
            &[
                Box2::new(20.0, 100.0, 80.0, 60.0),
                Box2::new(110.0, 100.0, 100.0, 60.0),
            ],
        );

        // 4d. East->North where e1.y coincides with s.y: (220,70,80,60) -> (60,124,80,60).
        let mut en2 = DiagramSession::new_blank(800.0, 400.0).unwrap();
        let s_en = en2
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(220.0, 70.0, 80.0, 60.0),
                "",
            )
            .unwrap();
        let t_en = en2
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(60.0, 124.0, 80.0, 60.0),
                "",
            )
            .unwrap();
        let e_en2 = en2
            .add_edge(0, (s_en, Port::East), (t_en, Port::North), true, "")
            .unwrap();
        let en2_pts = en2.resolve_edge_points(0, e_en2).unwrap();
        assert_clean_ortho(
            &en2_pts,
            &[
                Box2::new(220.0, 70.0, 80.0, 60.0),
                Box2::new(60.0, 124.0, 80.0, 60.0),
            ],
        );

        // 4e. 30-degree rotated tall rectangle (160,120,80,160) East -> North (60,100,80,60).
        let mut rr = DiagramSession::new_blank(800.0, 400.0).unwrap();
        let r_src = rr
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(160.0, 120.0, 80.0, 160.0),
                "",
            )
            .unwrap();
        rr.rotate_node(0, r_src, 30.0).unwrap();
        let r_dst = rr
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(60.0, 100.0, 80.0, 60.0),
                "",
            )
            .unwrap();
        let e_rr = rr
            .add_edge(0, (r_src, Port::East), (r_dst, Port::North), true, "")
            .unwrap();
        let rr_pts = rr.resolve_edge_points(0, e_rr).unwrap();
        let rot_box = crate::edit::rotated_aabb(Box2::new(160.0, 120.0, 80.0, 160.0), 30.0);
        // Every non-terminal segment clears BOTH rotated AABB and target box, and zero reversals!
        for w in rr_pts.windows(3) {
            let v1 = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let v2 = (w[2].0 - w[1].0, w[2].1 - w[1].1);
            assert!(
                !((v1.0 * v2.1 - v1.1 * v2.0).abs() < 1e-2 && v1.0 * v2.0 + v1.1 * v2.1 < -1e-2)
            );
        }
        assert_clean_ortho(&rr_pts[1..], &[rot_box, Box2::new(60.0, 100.0, 80.0, 60.0)]);

        // 4f. Rotated East->East where port sits inside its own rotated AABB:
        //     source (160,120,80,160) rotated 30°, target (285,190,100,60).
        let mut ree = DiagramSession::new_blank(800.0, 400.0).unwrap();
        let ree_src = ree
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(160.0, 120.0, 80.0, 160.0),
                "",
            )
            .unwrap();
        ree.rotate_node(0, ree_src, 30.0).unwrap();
        let ree_dst = ree
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(285.0, 190.0, 100.0, 60.0),
                "",
            )
            .unwrap();
        let e_ree = ree
            .add_edge(0, (ree_src, Port::East), (ree_dst, Port::East), true, "")
            .unwrap();
        let ree_pts = ree.resolve_edge_points(0, e_ree).unwrap();
        for w in ree_pts.windows(3) {
            let v1 = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let v2 = (w[2].0 - w[1].0, w[2].1 - w[1].1);
            assert!(
                !((v1.0 * v2.1 - v1.1 * v2.0).abs() < 1e-2 && v1.0 * v2.0 + v1.1 * v2.1 < -1e-2),
                "reversal in rotated East->East route: {ree_pts:?}"
            );
        }
        assert_clean_ortho(
            &ree_pts[1..],
            &[rot_box, Box2::new(285.0, 190.0, 100.0, 60.0)],
        );

        // 4g. Near-aligned East->East (0.125px grid separation):
        //     source (20,100,80,60), target (147.875,100,100,60) — must have zero reversal.
        let mut na = DiagramSession::new_blank(800.0, 400.0).unwrap();
        let na_src = na
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(20.0, 100.0, 80.0, 60.0),
                "",
            )
            .unwrap();
        let na_dst = na
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(147.875, 100.0, 100.0, 60.0),
                "",
            )
            .unwrap();
        let e_na = na
            .add_edge(0, (na_src, Port::East), (na_dst, Port::East), true, "")
            .unwrap();
        let na_pts = na.resolve_edge_points(0, e_na).unwrap();
        assert_clean_ortho(
            &na_pts,
            &[
                Box2::new(20.0, 100.0, 80.0, 60.0),
                Box2::new(147.875, 100.0, 100.0, 60.0),
            ],
        );

        // 4h. Port::Center -> Port::South:
        //     source (20,100,80,60), target (220,100,80,60) — zero reversal and zero target crossing.
        let mut cs = DiagramSession::new_blank(800.0, 400.0).unwrap();
        let cs_src = cs
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(20.0, 100.0, 80.0, 60.0),
                "",
            )
            .unwrap();
        let cs_dst = cs
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(220.0, 100.0, 80.0, 60.0),
                "",
            )
            .unwrap();
        let e_cs = cs
            .add_edge(0, (cs_src, Port::Center), (cs_dst, Port::South), true, "")
            .unwrap();
        let cs_pts = cs.resolve_edge_points(0, e_cs).unwrap();
        for w in cs_pts.windows(3) {
            let v1 = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let v2 = (w[2].0 - w[1].0, w[2].1 - w[1].1);
            assert!(
                !((v1.0 * v2.1 - v1.1 * v2.0).abs() < 1e-2 && v1.0 * v2.0 + v1.1 * v2.1 < -1e-2),
                "reversal in Center->South route: {cs_pts:?}"
            );
        }
        assert_clean_ortho(
            &cs_pts[1..],
            &[
                Box2::new(20.0, 100.0, 80.0, 60.0),
                Box2::new(220.0, 100.0, 80.0, 60.0),
            ],
        );
        // First segment (Center -> escape stub) must also clear target box.
        assert_clean_ortho(&cs_pts[..2], &[Box2::new(220.0, 100.0, 80.0, 60.0)]);

        // 4i. Narrow positive gap (0.109px): East->East, source (160,120,80,160) rotated 30°,
        //     target (274.75,190,100,60). draw.io leaves 10px before the first bend whatever
        //     stands there, so its line enters the target, and so does ours for its files.
        //     Rosoom's own router must clamp the stub inside the narrow positive gap.
        let mut ng = DiagramSession::new_blank(800.0, 400.0).unwrap();
        let ng_src = ng
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(160.0, 120.0, 80.0, 160.0),
                "",
            )
            .unwrap();
        ng.rotate_node(0, ng_src, 30.0).unwrap();
        let ng_dst = ng
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(274.75, 190.0, 100.0, 60.0),
                "",
            )
            .unwrap();
        let e_ng = ng
            .add_edge(0, (ng_src, Port::East), (ng_dst, Port::East), true, "")
            .unwrap();
        let ng_pts = ng.resolve_edge_points(0, e_ng).unwrap();
        for w in ng_pts.windows(3) {
            let v1 = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let v2 = (w[2].0 - w[1].0, w[2].1 - w[1].1);
            assert!(
                !((v1.0 * v2.1 - v1.1 * v2.0).abs() < 1e-2 && v1.0 * v2.0 + v1.1 * v2.1 < -1e-2),
                "reversal in narrow-gap rotated East->East route: {ng_pts:?}"
            );
        }
        let drawio = [
            (284.65, 220.0),
            (284.65, 180.0),
            (384.75, 180.0),
            (384.75, 220.0),
        ];
        assert_eq!(ng_pts.len(), 6, "{ng_pts:?}");
        for (at, (x, y)) in ng_pts[1..5].iter().zip(drawio) {
            assert!(
                (at.0 - x).abs() < 0.1 && (at.1 - y).abs() < 0.1,
                "{ng_pts:?}"
            );
        }
        let ng_box = Box2::new(274.75, 190.0, 100.0, 60.0);
        let east = Some(crate::edit::PortDir::East);
        let mut own = vec![ng_pts[0]];
        own.extend(crate::edit::orthogonal_elbows(
            ng_pts[0],
            ng_pts[5],
            east,
            east,
            Some(rot_box),
            Some(ng_box),
        ));
        own.push(ng_pts[5]);
        assert_clean_ortho(&own[1..], &[rot_box, ng_box]);

        // 4j. East -> Center across 30px gap (aligned AND unaligned): zero self-overlap, zero loop.
        let assert_no_self_overlap = |pts: &[(f32, f32)]| {
            let segs: Vec<((f32, f32), (f32, f32))> =
                pts.windows(2).map(|w| (w[0], w[1])).collect();
            for i in 0..segs.len() {
                for j in (i + 2)..segs.len() {
                    let (a0, a1) = segs[i];
                    let (b0, b1) = segs[j];
                    let a_h = (a0.1 - a1.1).abs() < 1e-2;
                    let b_h = (b0.1 - b1.1).abs() < 1e-2;
                    let a_v = (a0.0 - a1.0).abs() < 1e-2;
                    let b_v = (b0.0 - b1.0).abs() < 1e-2;
                    if a_h && b_h && (a0.1 - b0.1).abs() < 1e-2 {
                        let ov = a0.0.min(a1.0).max(b0.0.min(b1.0))
                            < a0.0.max(a1.0).min(b0.0.max(b1.0)) - 1e-2;
                        assert!(!ov, "collinear horizontal self-overlap in {pts:?}");
                    }
                    if a_v && b_v && (a0.0 - b0.0).abs() < 1e-2 {
                        let ov = a0.1.min(a1.1).max(b0.1.min(b1.1))
                            < a0.1.max(a1.1).min(b0.1.max(b1.1)) - 1e-2;
                        assert!(!ov, "collinear vertical self-overlap in {pts:?}");
                    }
                }
            }
        };
        let mut ec_a = DiagramSession::new_blank(800.0, 400.0).unwrap();
        let ec_s = ec_a
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(20.0, 100.0, 80.0, 60.0),
                "",
            )
            .unwrap();
        let ec_t = ec_a
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(130.0, 10.0, 80.0, 240.0),
                "",
            )
            .unwrap();
        let e_ec = ec_a
            .add_edge(0, (ec_s, Port::East), (ec_t, Port::Center), true, "")
            .unwrap();
        let ec_pts = ec_a.resolve_edge_points(0, e_ec).unwrap();
        assert_eq!(
            ec_pts.len(),
            2,
            "aligned East->Center should be a clean straight segment: {ec_pts:?}"
        );
        assert_no_self_overlap(&ec_pts);

        let mut ec_u = DiagramSession::new_blank(800.0, 400.0).unwrap();
        let ecu_s = ec_u
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(20.0, 100.0, 80.0, 60.0),
                "",
            )
            .unwrap();
        let ecu_t = ec_u
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(130.0, 0.0, 80.0, 240.0),
                "",
            )
            .unwrap();
        let e_ecu = ec_u
            .add_edge(0, (ecu_s, Port::East), (ecu_t, Port::Center), true, "")
            .unwrap();
        let ecu_pts = ec_u.resolve_edge_points(0, e_ecu).unwrap();
        assert_no_self_overlap(&ecu_pts);
        assert_clean_ortho(
            &ecu_pts[..ecu_pts.len() - 1],
            &[
                Box2::new(20.0, 100.0, 80.0, 60.0),
                Box2::new(130.0, 0.0, 80.0, 240.0),
            ],
        );

        // 4k. Rotated East -> Center where source port x nearly matches target center x:
        //     source (160,120,80,160) rotated 36.87°, target (192,20,80,60) — must exit East, not cut North!
        let mut rc = DiagramSession::new_blank(800.0, 400.0).unwrap();
        let rc_s = rc
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(160.0, 120.0, 80.0, 160.0),
                "",
            )
            .unwrap();
        rc.rotate_node(0, rc_s, 36.87).unwrap();
        let rc_t = rc
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(192.0, 20.0, 80.0, 60.0),
                "",
            )
            .unwrap();
        let e_rc = rc
            .add_edge(0, (rc_s, Port::East), (rc_t, Port::Center), true, "")
            .unwrap();
        let rc_pts = rc.resolve_edge_points(0, e_rc).unwrap();
        assert!(
            rc_pts.len() >= 3
                && (rc_pts[1].0 - rc_pts[0].0) > 1.0
                && (rc_pts[1].1 - rc_pts[0].1).abs() < 1e-2,
            "rotated East->Center must leave strictly East, got: {rc_pts:?}"
        );
        let rc_rot_box = crate::edit::rotated_aabb(Box2::new(160.0, 120.0, 80.0, 160.0), 36.87);
        assert_no_self_overlap(&rc_pts);
        assert_clean_ortho(
            &rc_pts[1..rc_pts.len() - 1],
            &[rc_rot_box, Box2::new(192.0, 20.0, 80.0, 60.0)],
        );

        // Verify node spacing=6 survives .drawio round-trip!
        let bp_xml = write_drawio(&bp).unwrap();
        let bp_doc = crate::parse(bp_xml.as_bytes()).unwrap();
        let s_tb = bp_doc.pages[0]
            .items
            .iter()
            .find_map(|i| match i {
                crate::Item::Text(tb) if tb.text == "S" => Some(tb),
                _ => None,
            })
            .expect("node S label");
        assert_eq!(
            s_tb.insets, [6.0; 4],
            "node spacing=6 must round-trip faithfully"
        );
    }
}
