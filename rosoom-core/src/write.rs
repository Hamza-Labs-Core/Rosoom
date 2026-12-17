// SPDX-License-Identifier: MPL-2.0
//! Deterministic, injection-safe `.svg` and multi-page `.drawio` (`<mxfile>`) serializers.

use crate::edit::{compute_edge_points, DiagramSession, NodeKind};
use crate::Color;
use anyhow::{Context, Result, bail, ensure};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

fn escape_xml(s: &str, out: &mut String) {
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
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

/// Serialize page `page_idx` of `session` into a sanitized standalone SVG 1.1 document
/// (zero scripts, zero external URLs, strictly escaped XML, explicit RTL direction on Arabic labels).
pub fn write_svg(session: &DiagramSession, page_idx: usize) -> Result<String> {
    let page = session
        .pages()
        .get(page_idx)
        .ok_or_else(|| anyhow::anyhow!("page index out of bounds"))?;
    let mut out = String::with_capacity(2048);
    out.push_str(&format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\">\n\
         <defs><marker id=\"arrow\" viewBox=\"0 0 10 10\" refX=\"9\" refY=\"5\" markerWidth=\"6\" markerHeight=\"6\" orient=\"auto-start-reverse\">\
         <path d=\"M 0 0 L 10 5 L 0 10 z\" fill=\"#233952\"/></marker></defs>\n",
        page.width, page.height, page.width, page.height
    ));

    for node in &page.nodes {
        let b = node.bounds;
        let (cx, cy) = b.center();
        let tf = if node.rotation_deg.abs() > 0.01 {
            format!(" transform=\"rotate({} {} {})\"", node.rotation_deg, cx, cy)
        } else {
            String::new()
        };
        out.push_str(&format!("<g{tf}>"));
        let fill_attr = match node.fill {
            Some(c) => {
                let (h, a) = hex_rgba(c);
                format!("fill=\"{h}\" fill-opacity=\"{a:.3}\"")
            }
            None => "fill=\"none\"".to_string(),
        };
        let (sh, sa) = hex_rgba(node.stroke);
        let stroke_attr = if node.stroke_width > 0.0 {
            format!(
                "stroke=\"{sh}\" stroke-opacity=\"{sa:.3}\" stroke-width=\"{}\"",
                node.stroke_width
            )
        } else {
            "stroke=\"none\"".to_string()
        };
        match node.kind {
            NodeKind::Rectangle => {
                out.push_str(&format!(
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" {fill_attr} {stroke_attr}/>",
                    b.x, b.y, b.w, b.h
                ));
            }
            NodeKind::RoundedRect => {
                let rx = (b.w.min(b.h) * 0.12).min(12.0);
                out.push_str(&format!(
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{rx}\" ry=\"{rx}\" {fill_attr} {stroke_attr}/>",
                    b.x, b.y, b.w, b.h
                ));
            }
            NodeKind::Ellipse => {
                out.push_str(&format!(
                    "<ellipse cx=\"{cx}\" cy=\"{cy}\" rx=\"{}\" ry=\"{}\" {fill_attr} {stroke_attr}/>",
                    b.w * 0.5,
                    b.h * 0.5
                ));
            }
            NodeKind::Diamond => {
                out.push_str(&format!(
                    "<polygon points=\"{},{} {},{} {},{} {},{}\" {fill_attr} {stroke_attr}/>",
                    cx,
                    b.y,
                    b.x + b.w,
                    cy,
                    cx,
                    b.y + b.h,
                    b.x,
                    cy
                ));
            }
            NodeKind::Parallelogram => {
                let skew = b.w * 0.18;
                out.push_str(&format!(
                    "<polygon points=\"{},{} {},{} {},{} {},{}\" {fill_attr} {stroke_attr}/>",
                    b.x + skew,
                    b.y,
                    b.x + b.w,
                    b.y,
                    b.x + b.w - skew,
                    b.y + b.h,
                    b.x,
                    b.y + b.h
                ));
            }
            NodeKind::Cylinder => {
                let ry = (b.h * 0.14).min(18.0);
                out.push_str(&format!(
                    "<path d=\"M {} {} A {} {} 0 0 1 {} {} L {} {} A {} {} 0 0 1 {} {} Z\" {fill_attr} {stroke_attr}/>",
                    b.x,
                    b.y + ry,
                    b.w * 0.5,
                    ry,
                    b.x + b.w,
                    b.y + ry,
                    b.x + b.w,
                    b.y + b.h - ry,
                    b.w * 0.5,
                    ry,
                    b.x,
                    b.y + b.h - ry
                ));
            }
            NodeKind::TextBox => {}
        }
        if !node.label.is_empty() {
            let (th, _) = hex_rgba(node.text_color);
            let dir = match node.rtl {
                Some(true) => " direction=\"rtl\"",
                Some(false) => " direction=\"ltr\"",
                None => "",
            };
            out.push_str(&format!(
                "<text x=\"{cx}\" y=\"{cy}\" text-anchor=\"middle\" dominant-baseline=\"central\" font-size=\"{}\" fill=\"{th}\"{dir}>",
                node.font_size
            ));
            escape_xml(&node.label, &mut out);
            out.push_str("</text>");
        }
        out.push_str("</g>\n");
    }

    for edge in &page.edges {
        let pts = compute_edge_points(page, edge);
        if pts.len() < 2 {
            continue;
        }
        let (sh, sa) = hex_rgba(edge.stroke.color);
        let mut pts_str = String::new();
        for (idx, (px, py)) in pts.iter().enumerate() {
            if idx > 0 {
                pts_str.push(' ');
            }
            pts_str.push_str(&format!("{px},{py}"));
        }
        let end_m = if edge.stroke.end_arrow {
            " marker-end=\"url(#arrow)\""
        } else {
            ""
        };
        out.push_str(&format!(
            "<polyline points=\"{pts_str}\" fill=\"none\" stroke=\"{sh}\" stroke-opacity=\"{sa:.3}\" stroke-width=\"{}\"{end_m}/>\n",
            edge.stroke.width
        ));
        if !edge.label.is_empty() {
            let mid = pts[pts.len() / 2];
            let prev = pts[(pts.len() / 2).saturating_sub(1)];
            let mx = (mid.0 + prev.0) * 0.5;
            let my = (mid.1 + prev.1) * 0.5 - 6.0;
            out.push_str(&format!(
                "<text x=\"{mx}\" y=\"{my}\" text-anchor=\"middle\" font-size=\"12\" fill=\"{sh}\">"
            ));
            escape_xml(&edge.label, &mut out);
            out.push_str("</text>\n");
        }
    }

    out.push_str("</svg>\n");
    Ok(out)
}

/// Serialize all pages of `session` into a standards-compliant `.drawio` (`<mxfile>`) XML document.
pub fn write_drawio(session: &DiagramSession) -> Result<String> {
    ensure!(!session.pages().is_empty(), "diagram has no pages");
    let mut out = String::with_capacity(2048);
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<mxfile host=\"Rosoom\">\n");
    for (p_idx, page) in session.pages().iter().enumerate() {
        out.push_str(&format!("  <diagram id=\"page-{}\" name=\"", p_idx + 1));
        escape_xml(&page.name, &mut out);
        out.push_str(&format!(
            "\">\n    <mxGraphModel pageWidth=\"{}\" pageHeight=\"{}\">\n      <root>\n\
             <mxCell id=\"0\"/>\n\
             <mxCell id=\"1\" parent=\"0\"/>\n",
            page.width, page.height
        ));
        for node in &page.nodes {
            let mut style = node.kind.drawio_style().to_string();
            if let Some(fill) = node.fill {
                let (h, _) = hex_rgba(fill);
                style.push_str(&format!("fillColor={h};"));
            } else {
                style.push_str("fillColor=none;");
            }
            let (sh, _) = hex_rgba(node.stroke);
            style.push_str(&format!(
                "strokeColor={sh};strokeWidth={};fontSize={};",
                node.stroke_width, node.font_size
            ));
            if node.rotation_deg.abs() > 0.01 {
                style.push_str(&format!("rotation={};", node.rotation_deg));
            }
            out.push_str(&format!("        <mxCell id=\"n{}\" value=\"", node.id));
            escape_xml(&node.label, &mut out);
            out.push_str(&format!(
                "\" style=\"{style}\" vertex=\"1\" parent=\"1\">\n\
                 <mxGeometry x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" as=\"geometry\"/>\n\
                 </mxCell>\n",
                node.bounds.x, node.bounds.y, node.bounds.w, node.bounds.h
            ));
        }
        for edge in &page.edges {
            let (sh, _) = hex_rgba(edge.stroke.color);
            let edge_style = if edge.orthogonal {
                format!(
                    "edgeStyle=orthogonalEdgeStyle;rounded=0;strokeColor={sh};strokeWidth={};",
                    edge.stroke.width
                )
            } else {
                format!("strokeColor={sh};strokeWidth={};", edge.stroke.width)
            };
            let src_attr = edge
                .from_node
                .map(|(nid, _)| format!(" source=\"n{nid}\""))
                .unwrap_or_default();
            let tgt_attr = edge
                .to_node
                .map(|(nid, _)| format!(" target=\"n{nid}\""))
                .unwrap_or_default();
            out.push_str(&format!("        <mxCell id=\"e{}\" value=\"", edge.id));
            escape_xml(&edge.label, &mut out);
            out.push_str(&format!(
                "\" style=\"{edge_style}\" edge=\"1\" parent=\"1\"{src_attr}{tgt_attr}>\n\
                 <mxGeometry relative=\"1\" as=\"geometry\"/>\n\
                 </mxCell>\n"
            ));
        }
        out.push_str("      </root>\n    </mxGraphModel>\n  </diagram>\n");
    }
    out.push_str("</mxfile>\n");
    Ok(out)
}

/// Atomically save a [`DiagramSession`] as `.drawio`, refusing to silently clobber
/// `protected_input` when provided.
pub fn save_drawio_atomic(
    session: &DiagramSession,
    target: &Path,
    protected_input: Option<&Path>,
) -> Result<()> {
    let xml = write_drawio(session)?;
    write_atomic_text(&xml, target, protected_input)
}

/// Atomically save one page of a [`DiagramSession`] as sanitized SVG 1.1, refusing to silently
/// clobber `protected_input` when provided.
pub fn save_svg_atomic(
    session: &DiagramSession,
    page_idx: usize,
    target: &Path,
    protected_input: Option<&Path>,
) -> Result<()> {
    let svg = write_svg(session, page_idx)?;
    write_atomic_text(&svg, target, protected_input)
}

fn write_atomic_text(content: &str, target: &Path, protected_input: Option<&Path>) -> Result<()> {
    ensure!(
        !protected_input.is_some_and(|src| paths_alias(src, target)),
        "refusing to overwrite protected input diagram"
    );
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let stem = target
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("diagram");
    let pid = std::process::id();
    let mut created: Option<(std::path::PathBuf, fs::File)> = None;
    for attempt in 0u32..64 {
        let candidate = parent.join(format!(".{stem}.tmp.{pid}.{attempt}"));
        match OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(file) => {
                created = Some((candidate, file));
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err).context("create temporary diagram"),
        }
    }
    let Some((temp, mut file)) = created else {
        bail!("failed to allocate unique temporary diagram file");
    };
    if let Err(err) = file.write_all(content.as_bytes()).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&temp);
        return Err(err).context("write temporary diagram");
    }
    drop(file);
    if let Err(err) = fs::rename(&temp, target) {
        let _ = fs::remove_file(&temp);
        return Err(err).context("commit saved diagram");
    }
    Ok(())
}

fn paths_alias(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if let (Ok(ca), Ok(cb)) = (fs::canonicalize(a), fs::canonicalize(b))
        && ca == cb
    {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(ma), Ok(mb)) = (fs::metadata(a), fs::metadata(b))
            && ma.dev() == mb.dev()
            && ma.ino() == mb.ino()
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{DiagramSession, NodeKind, Port};
    use crate::Box2;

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
            .add_node(0, NodeKind::Ellipse, Box2::new(360.0, 80.0, 140.0, 70.0), "نهاية")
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

        // Atomic save protects source file from clobbering and round-trips both formats.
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
