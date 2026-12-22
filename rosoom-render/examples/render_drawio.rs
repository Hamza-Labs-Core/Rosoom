// SPDX-License-Identifier: MPL-2.0
//! Headless `.drawio` rasterizer for visual quality comparisons against draw.io Desktop.
//!
//! Usage:
//!   render_drawio <input.drawio> <output.png> [--border 16] [--scale 1.0] [--page 0]
//!   render_drawio --batch <input_dir> <output_dir> [--border 16] [--scale 1.0] [--page 0]

use anyhow::{Context, Result, bail, ensure};
use rosoom_core::{Box2, Item, Page, Stroke, Transform, parse};
use rosoom_render::{LocalText, sk, viewport};
use std::path::{Path, PathBuf};

const MAX_CANVAS_PIXELS: u64 = 8_000_000;
const MAX_CANVAS_DIM: u32 = 4096;

#[derive(Clone, Copy)]
struct Config {
    border: f32,
    scale: f32,
    page: usize,
    strict: bool,
}

fn expand_rect(acc: Option<sk::Rect>, r: sk::Rect) -> Option<sk::Rect> {
    if !(r.left().is_finite()
        && r.top().is_finite()
        && r.right().is_finite()
        && r.bottom().is_finite())
    {
        return acc;
    }
    Some(match acc {
        Some(a) => a.join(&r).unwrap_or(a),
        None => r,
    })
}

fn pad_rect(r: sk::Rect, pad: f32) -> Option<sk::Rect> {
    sk::Rect::from_ltrb(
        r.left() - pad,
        r.top() - pad,
        r.right() + pad,
        r.bottom() + pad,
    )
}

fn stroke_pad(s: &Stroke) -> f32 {
    let arrow = if s.start_arrow || s.end_arrow {
        s.arrow_size.clamp(1.0, 16.0)
    } else {
        1.0
    };
    (s.width * arrow).max(s.width * 0.5 + 1.0)
}

fn box_rect(b: Box2) -> Option<sk::Rect> {
    sk::Rect::from_xywh(b.x, b.y, b.w.max(0.01), b.h.max(0.01))
}

fn is_exact_page_rect(path: &rosoom_core::Path, page_w: f32, page_h: f32) -> bool {
    use rosoom_core::usvg::tiny_skia_path::PathSegment;
    let r = path.bounds();
    if r.left().abs() >= 0.5
        || r.top().abs() >= 0.5
        || (r.width() - page_w).abs() >= 0.5
        || (r.height() - page_h).abs() >= 0.5
    {
        return false;
    }
    let mut lines = 0usize;
    let mut closed = false;
    for seg in path.segments() {
        match seg {
            PathSegment::MoveTo(p) => {
                let on_x = p.x.abs() < 0.5 || (p.x - page_w).abs() < 0.5;
                let on_y = p.y.abs() < 0.5 || (p.y - page_h).abs() < 0.5;
                if !(on_x && on_y) {
                    return false;
                }
            }
            PathSegment::LineTo(p) => {
                let on_x = p.x.abs() < 0.5 || (p.x - page_w).abs() < 0.5;
                let on_y = p.y.abs() < 0.5 || (p.y - page_h).abs() < 0.5;
                if !(on_x && on_y) {
                    return false;
                }
                lines += 1;
            }
            PathSegment::Close => closed = true,
            PathSegment::QuadTo(_, _) | PathSegment::CubicTo(_, _, _) => return false,
        }
    }
    closed && (3..=4).contains(&lines)
}

fn is_page_background(item: &Item, idx: usize, total: usize, page: &Page) -> bool {
    if idx != 0 || total <= 1 {
        return false;
    }
    if let Item::Shape(s) = item
        && s.stroke.is_none()
        && matches!(s.fill, Some(rosoom_core::Fill::Solid(_)))
    {
        return is_exact_page_rect(&s.path, page.width, page.height);
    }
    false
}

fn items_bounds(items: &[Item], tr: Transform, depth: u8, page: Option<&Page>) -> Option<sk::Rect> {
    if depth > 64 {
        return None;
    }
    let mut out: Option<sk::Rect> = None;
    let total = items.len();
    for (idx, item) in items.iter().enumerate() {
        if let Some(p) = page
            && is_page_background(item, idx, total, p)
        {
            continue;
        }
        let local = match item {
            Item::Shape(s) => {
                let r = s.path.bounds();
                if let Some(st) = &s.stroke {
                    pad_rect(r, st.width * 0.5 + 1.0)
                } else {
                    Some(r)
                }
            }
            Item::Connector { points, stroke } => {
                let mut l = f32::INFINITY;
                let mut t = f32::INFINITY;
                let mut r = f32::NEG_INFINITY;
                let mut b = f32::NEG_INFINITY;
                for &(x, y) in points {
                    l = l.min(x);
                    t = t.min(y);
                    r = r.max(x);
                    b = b.max(y);
                }
                if l <= r && t <= b {
                    let pad = stroke_pad(stroke);
                    sk::Rect::from_ltrb(l - pad, t - pad, r + pad, b + pad)
                } else {
                    None
                }
            }
            Item::Text(t) => box_rect(t.bounds),
            Item::Placeholder { bounds, .. } => box_rect(*bounds),
            Item::Svg(tree) => Some(tree.root().stroke_bounding_box()),
            Item::Group {
                items, transform, ..
            } => {
                if let Some(gb) = items_bounds(items, tr.pre_concat(*transform), depth + 1, None) {
                    out = expand_rect(out, gb);
                }
                continue;
            }
        };
        if let Some(r) = local.and_then(|r| r.transform(tr)) {
            out = expand_rect(out, r);
        }
    }
    out
}

fn filter_items(items: &[Item], keep_text: bool, connectors_only: bool) -> Vec<Item> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Item::Text(_) => {
                if keep_text && !connectors_only {
                    out.push(item.clone());
                }
            }
            Item::Connector { .. } => {
                out.push(item.clone());
            }
            Item::Group {
                opacity,
                transform,
                clip,
                items: children,
            } => {
                let filtered = filter_items(children, keep_text, connectors_only);
                if !filtered.is_empty() {
                    out.push(Item::Group {
                        opacity: *opacity,
                        transform: *transform,
                        clip: clip.clone(),
                        items: filtered,
                    });
                }
            }
            _ => {
                if !connectors_only {
                    out.push(item.clone());
                }
            }
        }
    }
    out
}

fn has_connectors(items: &[Item]) -> bool {
    items.iter().any(|item| match item {
        Item::Connector { .. } => true,
        Item::Group { items, .. } => has_connectors(items),
        _ => false,
    })
}

fn compute_frame(page: &Page, border: f32, scale: f32) -> (u32, u32, Transform) {
    let bounds =
        items_bounds(&page.items, Transform::identity(), 0, Some(page)).unwrap_or_else(|| {
            sk::Rect::from_xywh(0.0, 0.0, page.width.min(400.0), page.height.min(300.0))
                .expect("valid fallback rect")
        });
    let content_w = bounds.width().max(1.0) + 2.0 * border;
    let content_h = bounds.height().max(1.0) + 2.0 * border;
    let mut eff_scale = scale;
    let max_by_dim = (MAX_CANVAS_DIM as f32 / content_w).min(MAX_CANVAS_DIM as f32 / content_h);
    if eff_scale > max_by_dim {
        eff_scale = max_by_dim;
    }
    let area_at_scale = f64::from(content_w * eff_scale) * f64::from(content_h * eff_scale);
    if area_at_scale > MAX_CANVAS_PIXELS as f64 {
        let shrink = (MAX_CANVAS_PIXELS as f64 / area_at_scale).sqrt() as f32;
        eff_scale *= shrink;
    }
    let w = (content_w * eff_scale)
        .ceil()
        .clamp(1.0, MAX_CANVAS_DIM as f32) as u32;
    let h = (content_h * eff_scale)
        .ceil()
        .clamp(1.0, MAX_CANVAS_DIM as f32) as u32;
    let tr = Transform::from_row(
        eff_scale,
        0.0,
        0.0,
        eff_scale,
        (border - bounds.left()) * eff_scale,
        (border - bounds.top()) * eff_scale,
    );
    (w, h, tr)
}

fn render_variants(input: &Path, out_root: &Path, cfg: Config) -> Result<()> {
    let bytes = std::fs::read(input).with_context(|| format!("read {}", input.display()))?;
    let doc = parse(&bytes).with_context(|| format!("parse {}", input.display()))?;
    let page = doc
        .pages
        .get(cfg.page)
        .with_context(|| format!("page {} missing in {}", cfg.page, input.display()))?;
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .context("invalid file stem")?;
    let (w, h, tr) = compute_frame(page, cfg.border, cfg.scale);

    let full_pix = viewport(page, w, h, tr, &LocalText)?;
    full_pix.save_png(out_root.join("full").join(format!("{stem}.png")))?;

    // Keep the frame and connector geometry of the original page. Sibling
    // documents can contain unrelated vertices, including embedded icons.
    let render_filtered = |lines| {
        let mut filtered = Page::new(&page.name, page.width, page.height);
        filtered.items = filter_items(&page.items, false, lines);
        viewport(&filtered, w, h, tr, &LocalText)
    };
    let notext_pix = render_filtered(false)?;
    notext_pix.save_png(out_root.join("notext").join(format!("{stem}.png")))?;

    if has_connectors(&page.items) {
        let lines_pix = render_filtered(true)?;
        lines_pix.save_png(out_root.join("lines").join(format!("{stem}.png")))?;
    }

    println!(
        "[rosoom] {stem}: {w}x{h} ({} items, connectors={})",
        page.items.len(),
        has_connectors(&page.items)
    );
    Ok(())
}

fn render_single(input: &Path, output: &Path, cfg: Config) -> Result<()> {
    let bytes = std::fs::read(input).with_context(|| format!("read {}", input.display()))?;
    let doc = parse(&bytes).with_context(|| format!("parse {}", input.display()))?;
    let page = doc
        .pages
        .get(cfg.page)
        .with_context(|| format!("page {} missing in {}", cfg.page, input.display()))?;
    let (w, h, tr) = compute_frame(page, cfg.border, cfg.scale);
    let pix = viewport(page, w, h, tr, &LocalText)?;
    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    pix.save_png(output)?;
    println!(
        "[rosoom] {} -> {} ({w}x{h})",
        input.display(),
        output.display()
    );
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut cfg = Config {
        border: 16.0,
        scale: 1.0,
        page: 0,
        strict: false,
    };
    let mut batch = false;
    let mut positional: Vec<PathBuf> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--batch" => batch = true,
            "--strict" => cfg.strict = true,
            "--border" => {
                i += 1;
                cfg.border = args
                    .get(i)
                    .context("missing --border value")?
                    .parse::<f32>()?;
                ensure!(
                    cfg.border.is_finite() && cfg.border >= 0.0,
                    "invalid border"
                );
            }
            "--scale" => {
                i += 1;
                cfg.scale = args
                    .get(i)
                    .context("missing --scale value")?
                    .parse::<f32>()?;
                ensure!(
                    cfg.scale.is_finite() && cfg.scale > 0.0 && cfg.scale <= 8.0,
                    "invalid scale"
                );
            }
            "--page" => {
                i += 1;
                cfg.page = args
                    .get(i)
                    .context("missing --page value")?
                    .parse::<usize>()?;
            }
            other if other.starts_with('-') => bail!("unknown flag {other}"),
            path => positional.push(PathBuf::from(path)),
        }
        i += 1;
    }

    ensure!(
        positional.len() == 2,
        "usage: render_drawio [--batch] <input> <output> [--border N] [--scale F] [--page N]"
    );

    if batch {
        let in_dir = &positional[0];
        let out_dir = &positional[1];
        for sub in ["full", "notext", "lines"] {
            std::fs::create_dir_all(out_dir.join(sub))?;
        }
        let mut files: Vec<PathBuf> = std::fs::read_dir(in_dir)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("drawio"))
            .collect();
        files.sort();
        let mut failures = 0usize;
        for file in files {
            if let Err(err) = render_variants(&file, out_dir, cfg) {
                eprintln!("[rosoom] ERROR {}: {err:#}", file.display());
                failures += 1;
            }
        }
        if cfg.strict && failures > 0 {
            bail!("{failures} diagram(s) failed to render");
        }
    } else {
        render_single(&positional[0], &positional[1], cfg)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_filters_keep_geometry() {
        let mut page = Page::new("t", 400.0, 200.0);
        let gap = Box2::new(150.0, 88.0, 60.0, 24.0);
        page.items.push(Item::Connector {
            points: vec![(20.0, 100.0), (380.0, 100.0)],
            stroke: Stroke {
                width: 2.0,
                label_gap: Some(gap),
                ..Default::default()
            },
        });
        page.items.push(Item::Text(Default::default()));
        for connectors_only in [false, true] {
            let filtered = filter_items(&page.items, false, connectors_only);
            assert_eq!(filtered.len(), 1);
            let Item::Connector { stroke, .. } = &filtered[0] else {
                panic!("expected connector");
            };
            assert_eq!(
                stroke.label_gap,
                Some(gap),
                "text-free filter must preserve real connector label_gap"
            );
        }
    }

    #[test]
    fn sibling_variants_cannot_replace_filtered_page() -> Result<()> {
        let root = std::env::temp_dir().join(format!("rosoom-variants-{}", std::process::id()));
        std::fs::create_dir(&root)?;
        for kind in ["full", "lines", "notext"] {
            std::fs::create_dir(root.join(kind))?;
        }
        let input = root.join("full/test.drawio");
        std::fs::write(
            &input,
            r#"<mxfile><diagram name="Test"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="e" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="10" y="10" as="sourcePoint"/><mxPoint x="100" y="50" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel></diagram></mxfile>"#,
        )?;
        for kind in ["lines", "notext"] {
            std::fs::write(root.join(kind).join("test.drawio"), "invalid sibling")?;
        }
        render_variants(
            &input,
            &root,
            Config {
                border: 16.,
                scale: 1.,
                page: 0,
                strict: true,
            },
        )?;
        assert_eq!(
            std::fs::read(root.join("full/test.png"))?,
            std::fs::read(root.join("lines/test.png"))?
        );
        std::fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn review_full_size_vertex() {
        let xml = r#"<mxfile><diagram name="Full"><mxGraphModel pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="e" vertex="1" parent="1" style="ellipse;strokeColor=none;fillColor=#dae8fc;"><mxGeometry x="0" y="0" width="800" height="600" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#;
        let doc = rosoom_core::parse(xml.as_bytes()).unwrap();
        let (w, h, _) = compute_frame(&doc.pages[0], 16.0, 1.0);
        assert!(
            w >= 830 && h >= 630,
            "full-page stroke-free ellipse must not be mistaken for background: {w}x{h}"
        );
    }
}
