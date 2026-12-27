// SPDX-License-Identifier: MPL-2.0
//! Paint only geometry. Captions, anchors and hit testing use the original paths.
use crate::{
    Box2, Fill, Path, PathBuilder, Shape, Transform,
    formats::drawio::{dash_of, said},
};
use usvg::tiny_skia_path::PathSegment::*;

fn number(raw: &str, key: &str, default: f32) -> f32 {
    said(raw, key)
        .and_then(|s| s.parse::<f32>().ok())
        .filter(|n| n.is_finite())
        .unwrap_or(default)
}

pub(crate) fn sketch(raw: &str) -> f32 {
    if said(raw, "sketch") != Some("1") {
        return 0.;
    }
    number(raw, "jiggle", 1.).clamp(0., 8.)
        * (1.5 - number(raw, "curveFitting", 0.95).clamp(0., 1.))
}

pub(crate) fn rough(path: &Path, amount: f32) -> Path {
    if amount == 0. || path.points().len() > 4096 {
        return path.clone();
    }
    let mut b = PathBuilder::new();
    let mut seed = 173u32;
    let mut noise = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed as f32 / u32::MAX as f32 - 0.5) * amount * 2.
    };
    let mut last = (0., 0.);
    let mut first = last;
    for seg in path.segments() {
        match seg {
            MoveTo(p) => {
                b.move_to(p.x, p.y);
                last = (p.x, p.y);
                first = last;
            }
            LineTo(_) | Close => {
                let (x, y) = if let LineTo(p) = seg {
                    (p.x, p.y)
                } else {
                    first
                };
                let (dx, dy) = (x - last.0, y - last.1);
                let len = dx.hypot(dy);
                let n = (len / 24.).ceil().clamp(1., 16.) as usize;
                for i in 0..n {
                    let t = (i as f32 + 0.5) / n as f32;
                    let k = noise() / len.max(10.);
                    let end = (i + 1) as f32 / n as f32;
                    b.quad_to(
                        last.0 + t * dx - k * dy,
                        last.1 + t * dy + k * dx,
                        last.0 + end * dx,
                        last.1 + end * dy,
                    );
                }
                if matches!(seg, Close) {
                    b.close();
                }
                last = (x, y);
            }
            QuadTo(p, q) => {
                b.quad_to(p.x + noise(), p.y + noise(), q.x, q.y);
                last = (q.x, q.y);
            }
            CubicTo(p, q, r) => {
                b.cubic_to(
                    p.x + noise(),
                    p.y + noise(),
                    q.x + noise(),
                    q.y + noise(),
                    r.x,
                    r.y,
                );
                last = (r.x, r.y);
            }
        }
    }
    b.finish().unwrap_or_else(|| path.clone())
}

pub(crate) fn paint(s: &mut Shape, raw: &str, b: Box2) {
    if let Some(border) = &mut s.stroke
        && said(raw, "dashed") == Some("1")
    {
        border.dash = dash_of(raw, border.width);
        if !border.dash.len().is_multiple_of(2) {
            border.dash.extend_from_within(..);
        }
    }
    if let Some(Fill::Solid(start)) = s.fill
        && let Some(mut end) = said(raw, "gradientColor").and_then(crate::formats::color)
    {
        end[3] = start[3];
        let origin = (b.x, b.y);
        let right = (b.x + b.w, b.y);
        let bottom = (b.x, b.y + b.h);
        let (from, to) = match said(raw, "gradientDirection") {
            Some("north") => (bottom, origin),
            Some("east") => (origin, right),
            Some("west") => (right, origin),
            _ => (origin, bottom),
        };
        s.fill = Some(Fill::Linear {
            start: from,
            end: to,
            stops: vec![(0., start), (1., end)],
        });
    }
}

pub(crate) fn finish(mut s: Shape, raw: &str, b: Box2) -> impl Iterator<Item = Shape> {
    let amount = sketch(raw);
    if amount > 0. {
        s.path = rough(&s.path, amount);
    }
    let overlay = |fill| Shape {
        path: s.path.clone(),
        role: s.role,
        rule: s.rule,
        fill: Some(fill),
        stroke: None,
    };
    // Decoration shares the paint underneath it, including transparent stops.
    let tint = |alpha: u8| {
        let coverage = match &s.fill {
            Some(Fill::Solid(c)) => c[3],
            Some(Fill::Linear { stops, .. }) => stops.first().map_or(255, |(_, c)| c[3]),
            _ => 255,
        };
        if coverage == 255 {
            alpha
        } else {
            ((u16::from(alpha) * u16::from(coverage) + 127) / 255) as u8
        }
    };
    let hatch = (s.fill.is_some()
        && said(raw, "sketch") == Some("1")
        && said(raw, "fillStyle") == Some("hachure"))
    .then(|| {
        let mut tile = crate::hatch::FALLING;
        if number(raw, "hachureAngle", -41.) < 0. {
            tile.reverse();
        }
        if number(raw, "hachureGap", 8.) <= 4. {
            for row in &mut tile {
                *row |= row.rotate_left(4);
            }
        }
        overlay(Fill::Hatch {
            foreground: [0, 0, 0, tint(64)],
            background: [0; 4],
            tile,
        })
    });
    let glass = (s.fill.is_some() && said(raw, "glass") == Some("1")).then(|| {
        overlay(Fill::Linear {
            start: (b.x, b.y),
            end: (b.x, b.y + b.h),
            stops: vec![
                (0., [255, 255, 255, tint(150)]),
                (0.44, [255, 255, 255, tint(55)]),
                (0.45, [255, 255, 255, 0]),
            ],
        })
    });
    [Some(s), hatch, glass].into_iter().flatten()
}

pub(crate) fn connector_shadow(
    items: &mut Vec<crate::Item>,
    points: &[(f32, f32)],
    stroke: &crate::Stroke,
) {
    use crate::Item;
    let mut shade = stroke.clone();
    shade.shadow = false;
    shade.color = [0, 0, 0, stroke.color[3] / 5];
    items.push(Item::Shadow(vec![Item::Group {
        opacity: 1.,
        transform: Transform::from_translate(2., 3.),
        clip: None,
        items: vec![Item::Connector {
            points: points.to_vec(),
            stroke: shade,
        }],
    }]));
}
pub(crate) fn shadow(s: &Shape, raw: &str) -> Option<Shape> {
    if (s.stroke.is_some() || matches!(s.fill, Some(Fill::Solid(_))))
        && said(raw, "shadow") == Some("1")
    {
        s.path
            .clone()
            .transform(Transform::from_translate(2., 3.))
            .map(|path| {
                let mut shade = s.clone();
                shade.path = path;
                if let Some(fill) = &shade.fill {
                    let alpha = match fill {
                        Fill::Solid(c) => c[3],
                        Fill::Linear { stops, .. } => stops.first().map_or(255, |(_, c)| c[3]),
                        _ => 255,
                    };
                    shade.fill = Some(Fill::Solid([0, 0, 0, alpha / 5]));
                }
                if let Some(st) = &mut shade.stroke {
                    st.color = [0, 0, 0, st.color[3] / 5];
                }
                shade
            })
    } else {
        None
    }
}
pub(crate) fn items(s: Shape, raw: &str) -> impl Iterator<Item = crate::Item> {
    use crate::Item;
    shadow(&s, raw)
        .map(|shade| Item::Shadow(vec![Item::Shape(shade)]))
        .into_iter()
        .chain(std::iter::once(Item::Shape(s)))
}
