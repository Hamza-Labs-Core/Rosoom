// SPDX-License-Identifier: MPL-2.0
//! Shapes with an outline of their own: custom shapes of other programs, and
//! shapes that lean. The style holds the outline as a draw.io stencil, so that
//! draw.io shows the same shape.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

/// The mark of a stencil that Rosoom wrote and can draw.
pub(crate) const KEY: &str = "rosoomOutline";
/// How far a leaning shape reaches from its top to its bottom, as a part of its
/// width. Below zero it leans the other way.
const LEAN: &str = "rosoomSkew";
/// The rest of the style has to fit too.
const LONGEST: usize = 3400;
const MOST_STEPS: usize = 2000;

type Point = (f32, f32);

/// A step of an outline, in parts of the width and the height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Step {
    Move(Point),
    Line(Point),
    Curve(Point, Point, Point),
    Close,
}

/// Outlines that are painted together.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Part {
    pub steps: Vec<Step>,
    pub no_fill: bool,
    pub no_stroke: bool,
}

/// How a shape leans, in the units of the page.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lean {
    /// The size of the shape before it leans.
    pub size: (f32, f32),
    /// How far the bottom is to the right of the top.
    pub shift: f32,
    /// It is upside down as well.
    pub mirror: bool,
}

/// Is this one plain box?
fn is_box(parts: &[Part]) -> bool {
    use Step::*;
    let [part] = parts else { return false };
    !part.no_fill
        && !part.no_stroke
        && part.steps.starts_with(&[
            Move((0., 0.)),
            Line((1., 0.)),
            Line((1., 1.)),
            Line((0., 1.)),
        ])
        && matches!(part.steps[4..], [Close] | [Line((0., 0.)), Close])
}

/// The style of a shape with this outline. None when it is too long for one.
pub(crate) fn style(parts: &[Part], lean: f32) -> Option<String> {
    use flate2::{Compression, write::DeflateEncoder};
    use std::{fmt::Write as _, io::Write as _};
    if is_box(parts) {
        return Some("rounded=0;".into());
    }
    if parts.iter().map(|p| p.steps.len()).sum::<usize>() > MOST_STEPS {
        return None;
    }
    let at = |v: f32| (v * 100_000.).round() / 1000.;
    let mut xml = String::from(
        r#"<shape w="100" h="100" aspect="variable" strokewidth="inherit"><foreground>"#,
    );
    for part in parts {
        xml.push_str("<path>");
        for step in &part.steps {
            match step {
                Step::Move((x, y)) => write!(xml, r#"<move x="{}" y="{}"/>"#, at(*x), at(*y)),
                Step::Line((x, y)) => write!(xml, r#"<line x="{}" y="{}"/>"#, at(*x), at(*y)),
                Step::Curve(a, b, c) => write!(
                    xml,
                    r#"<curve x1="{}" y1="{}" x2="{}" y2="{}" x3="{}" y3="{}"/>"#,
                    at(a.0),
                    at(a.1),
                    at(b.0),
                    at(b.1),
                    at(c.0),
                    at(c.1)
                ),
                Step::Close => write!(xml, "<close/>"),
            }
            .ok()?;
        }
        xml.push_str(match (part.no_fill, part.no_stroke) {
            (false, false) => "</path><fillstroke/>",
            (true, false) => "</path><stroke/>",
            (false, true) => "</path><fill/>",
            // Nothing of it is seen.
            (true, true) => "</path>",
        });
    }
    xml.push_str("</foreground></shape>");
    let mut stream = DeflateEncoder::new(Vec::new(), Compression::best());
    write!(
        stream,
        "{}",
        percent_encoding::utf8_percent_encode(&xml, percent_encoding::NON_ALPHANUMERIC)
    )
    .ok()?;
    let mut out = format!(
        "shape=stencil({});{KEY}=1;",
        STANDARD.encode(stream.finish().ok()?)
    );
    if lean != 0. {
        write!(out, "{LEAN}={:.5};", lean).ok()?;
    }
    (out.len() <= LONGEST).then_some(out)
}

/// The outline in a style, if Rosoom wrote it.
pub(crate) fn parts(raw: &str) -> Option<Vec<Part>> {
    use std::io::Read as _;
    let shape = raw
        .rsplit(';')
        .find_map(|part| part.strip_prefix("shape=stencil("))?;
    let packed = STANDARD.decode(shape.strip_suffix(')')?).ok()?;
    let mut coded = String::new();
    flate2::read::DeflateDecoder::new(&packed[..])
        .take(1024 * 1024)
        .read_to_string(&mut coded)
        .ok()?;
    let xml = percent_encoding::percent_decode_str(&coded)
        .decode_utf8()
        .ok()?;
    let doc = roxmltree::Document::parse(&xml).ok()?;
    let all = doc
        .root_element()
        .children()
        .find(|n| n.has_tag_name("foreground"))?;
    let mut out: Vec<Part> = Vec::new();
    for n in all.children().filter(roxmltree::Node::is_element) {
        match n.tag_name().name() {
            "path" => out.push(Part {
                steps: n
                    .children()
                    .filter(roxmltree::Node::is_element)
                    .take(MOST_STEPS)
                    .map(step)
                    .collect::<Option<_>>()?,
                no_fill: true,
                no_stroke: true,
            }),
            paint => {
                let part = out.last_mut()?;
                part.no_fill &= !matches!(paint, "fillstroke" | "fill");
                part.no_stroke &= !matches!(paint, "fillstroke" | "stroke");
            }
        }
    }
    (!out.is_empty()).then_some(out)
}

fn step(n: roxmltree::Node) -> Option<Step> {
    let at = |name: &str| {
        let v = n.attribute(name)?.parse::<f32>().ok()?;
        (v.is_finite() && v.abs() <= 100_000.).then_some(v / 100.)
    };
    Some(match n.tag_name().name() {
        "move" => Step::Move((at("x")?, at("y")?)),
        "line" => Step::Line((at("x")?, at("y")?)),
        "curve" => Step::Curve(
            (at("x1")?, at("y1")?),
            (at("x2")?, at("y2")?),
            (at("x3")?, at("y3")?),
        ),
        "close" => Step::Close,
        _ => return None,
    })
}

/// The shape with its outline in a box. None when the outline cannot be read.
pub(super) fn draw(raw: &str, b: Box2) -> Option<PresetGeometry> {
    let mut layers = Vec::new();
    for part in parts(raw)? {
        let at = |(x, y): Point| (b.x + x * b.w, b.y + y * b.h);
        let mut path = PathBuilder::new();
        for step in part.steps {
            match step {
                Step::Move(p) => {
                    let (x, y) = at(p);
                    path.move_to(x, y);
                }
                Step::Line(p) => {
                    let (x, y) = at(p);
                    path.line_to(x, y);
                }
                Step::Curve(p, q, r) => {
                    let (p, q, r) = (at(p), at(q), at(r));
                    path.cubic_to(p.0, p.1, q.0, q.1, r.0, r.1);
                }
                Step::Close => path.close(),
            }
        }
        if let Some(path) = path.finish() {
            layers.push(Shape {
                role: PresetPathFill::Normal,
                rule: FillRule::EvenOdd,
                path,
                fill: (!part.no_fill).then_some(Fill::Solid([213, 232, 250, 255])),
                stroke: (!part.no_stroke).then(Stroke::default),
            });
        }
    }
    // The words stay where the shape is as wide as it was.
    let side = b.w * said_lean(raw).abs();
    (!layers.is_empty()).then(|| PresetGeometry {
        layers,
        text_rect: Box2::new(b.x + side / 2., b.y, b.w - side, b.h),
        sites: Vec::new(),
    })
}

fn said_lean(raw: &str) -> f32 {
    crate::formats::drawio::said(raw, LEAN)
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .map_or(0., |v| v.clamp(-0.99, 0.99))
}

/// How far a shape leans as it is seen now, as a part of its width. Zero when
/// it does not, or when it lies on its side.
pub(crate) fn lean(raw: &str) -> f32 {
    let said = |name| crate::formats::drawio::said(raw, name);
    if key(raw) != KEY || said("direction").is_some_and(|way| way != "east") {
        return 0.;
    }
    let flipped = |name| said(name) == Some("1");
    let v = said_lean(raw);
    if flipped("flipH") != flipped("flipV") {
        -v
    } else {
        v
    }
}

/// The outline of a drawn shape, with each point where `at` puts it.
fn traced(drawn: &PresetGeometry, at: impl Fn(usvg::tiny_skia_path::Point) -> Point) -> Vec<Part> {
    use usvg::tiny_skia_path::PathSegment;
    let mut parts = Vec::new();
    for layer in &drawn.layers {
        let mut steps = Vec::new();
        let mut last = usvg::tiny_skia_path::Point::zero();
        for segment in layer.path.segments() {
            steps.push(match segment {
                PathSegment::MoveTo(p) => {
                    last = p;
                    Step::Move(at(p))
                }
                PathSegment::LineTo(p) => {
                    last = p;
                    Step::Line(at(p))
                }
                PathSegment::QuadTo(c, p) => {
                    let part = |a: usvg::tiny_skia_path::Point| {
                        usvg::tiny_skia_path::Point::from_xy(
                            a.x + (c.x - a.x) * 2. / 3.,
                            a.y + (c.y - a.y) * 2. / 3.,
                        )
                    };
                    let curve = Step::Curve(at(part(last)), at(part(p)), at(p));
                    last = p;
                    curve
                }
                PathSegment::CubicTo(c, d, p) => {
                    last = p;
                    Step::Curve(at(c), at(d), at(p))
                }
                PathSegment::Close => Step::Close,
            });
        }
        parts.push(Part {
            steps,
            no_fill: layer.fill.is_none(),
            no_stroke: layer.stroke.is_none(),
        });
    }
    parts
}

/// The style of a shape that leans, from the one that it has when it is upright.
pub(crate) fn leaning(upright: &str, by: Lean) -> Option<String> {
    let (w, h) = by.size;
    let wide = w + by.shift.abs();
    let drawn = geometry(upright, Box2::new(0., 0., w, h)).ok()?;
    let parts = traced(&drawn, |p| {
        let y = if by.mirror { 1. - p.y / h } else { p.y / h };
        let x = p.x + by.shift.abs() / 2. + (y - 0.5) * by.shift;
        (x / wide, y)
    });
    style(&parts, by.shift / wide)
}

/// The outline that a style draws in a box of this size, turned around its
/// middle.
pub(crate) fn of_style(raw: &str, (w, h): Point, turn: f32) -> Option<Vec<Part>> {
    let drawn = geometry(raw, Box2::new(0., 0., w, h)).ok()?;
    Some(traced(&drawn, |p| {
        let (x, y) = crate::edit::rotate_point((p.x, p.y), (w / 2., h / 2.), turn);
        (x / w, y / h)
    }))
}

/// Do people see the same lines with the same paint? Where they start and which
/// way they go makes no difference.
pub(crate) fn same(a: &[Part], b: &[Part]) -> bool {
    // As a part of the size of the shape.
    const NEAR: f32 = 0.01;
    let steps = |parts: &[Part]| parts.iter().map(|p| p.steps.len()).sum::<usize>();
    let (few, many) = (steps(a).min(steps(b)), steps(a).max(steps(b)));
    if many > 4 * few + 32 {
        return false;
    }
    let on = |p: Point, lines: &[(Point, Point, usize)]| {
        lines.iter().any(|&(from, to, _)| {
            let (u, v) = (to.0 - from.0, to.1 - from.1);
            let t = ((p.0 - from.0) * u + (p.1 - from.1) * v) / (u * u + v * v).max(1e-12);
            let t = t.clamp(0., 1.);
            (from.0 + u * t - p.0).hypot(from.1 + v * t - p.1) <= NEAR
        })
    };
    let all_on = |some: &[(Point, Point, usize)], others: &[(Point, Point, usize)]| {
        some.iter().all(|&(from, to, count)| {
            (0..=count).all(|i| {
                let t = i as f32 / count as f32;
                let p = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
                on(p, others)
            })
        })
    };
    // A part without a fill and without a line is not seen.
    [(false, false), (true, false), (false, true)]
        .into_iter()
        .all(|paint| {
            let (a, b) = (lines(a, paint), lines(b, paint));
            a.is_empty() == b.is_empty() && all_on(&a, &b) && all_on(&b, &a)
        })
}

/// The straight lines of the parts without a fill or a line, as `paint` says,
/// and in how many pieces to look at each.
fn lines(parts: &[Part], paint: (bool, bool)) -> Vec<(Point, Point, usize)> {
    const CHORDS: usize = 8;
    let mut out = Vec::new();
    for part in parts.iter().filter(|p| (p.no_fill, p.no_stroke) == paint) {
        let (mut start, mut now) = ((0., 0.), (0., 0.));
        for step in &part.steps {
            match *step {
                Step::Move(p) => (start, now) = (p, p),
                Step::Line(p) => {
                    out.push((now, p, 16));
                    now = p;
                }
                Step::Curve(c, d, p) => {
                    let from = now;
                    for i in 1..=CHORDS {
                        let t = i as f32 / CHORDS as f32;
                        let s = 1. - t;
                        let mix = |a: f32, b: f32, c: f32, d: f32| {
                            s * s * s * a + 3. * s * s * t * b + 3. * s * t * t * c + t * t * t * d
                        };
                        let next = (mix(from.0, c.0, d.0, p.0), mix(from.1, c.1, d.1, p.1));
                        out.push((now, next, 2));
                        now = next;
                    }
                }
                Step::Close => {
                    out.push((now, start, 16));
                    now = start;
                }
            }
        }
    }
    out
}

/// The outline that a custom shape of an OpenDocument drawing says. None when
/// it is calculated, or has steps that are not known here.
pub(crate) fn enhanced(path: &str, view: Option<(f32, f32, f32, f32)>) -> Option<Vec<Part>> {
    let (left, top, w, h) = view.unwrap_or((0., 0., 21600., 21600.));
    let mut tokens = Vec::new();
    let mut word = String::new();
    for c in path.chars() {
        let sign = matches!(c, '-' | '+') && !word.ends_with(['e', 'E']);
        let exponent = matches!(c, 'e' | 'E') && !word.is_empty();
        let letter = c.is_ascii_alphabetic() && !exponent;
        if (letter || sign || c == ',' || c.is_whitespace()) && !word.is_empty() {
            tokens.push(std::mem::take(&mut word));
        }
        if letter {
            tokens.push(c.to_string());
        } else if c != ',' && !c.is_whitespace() {
            word.push(c);
        }
        if tokens.len() > 8 * MOST_STEPS {
            return None;
        }
    }
    if !word.is_empty() {
        tokens.push(word);
    }

    let mut out: Vec<Part> = Vec::new();
    let mut part = Part::default();
    let mut at = 0;
    let mut now: Point = (0., 0.);
    while let Some(command) = tokens.get(at) {
        at += 1;
        let mut numbers = Vec::new();
        while let Some(v) = tokens.get(at).filter(|t| !is_letter(t)) {
            numbers.push(v.parse::<f32>().ok().filter(|v| v.is_finite())?);
            at += 1;
        }
        let points: Vec<Point> = numbers
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| ((p[0] - left) / w, (p[1] - top) / h))
            .collect();
        let even = numbers.len().is_multiple_of(2);
        match command.as_str() {
            "M" | "L" if even && !points.is_empty() => {
                for (i, p) in points.into_iter().enumerate() {
                    part.steps.push(if command == "M" && i == 0 {
                        Step::Move(p)
                    } else {
                        Step::Line(p)
                    });
                    now = p;
                }
            }
            "C" if even && !points.is_empty() && points.len().is_multiple_of(3) => {
                for p in points.as_chunks::<3>().0 {
                    part.steps.push(Step::Curve(p[0], p[1], p[2]));
                    now = p[2];
                }
            }
            "Q" if even && !points.is_empty() && points.len().is_multiple_of(2) => {
                for p in points.as_chunks::<2>().0 {
                    let near = |a: Point| {
                        (
                            a.0 + (p[0].0 - a.0) * 2. / 3.,
                            a.1 + (p[0].1 - a.1) * 2. / 3.,
                        )
                    };
                    part.steps.push(Step::Curve(near(now), near(p[1]), p[1]));
                    now = p[1];
                }
            }
            // Quarters of an ellipse, which start level and upright in turns.
            "X" | "Y" if even && !points.is_empty() => {
                const K: f32 = 0.552_284_8;
                let mut level = command == "X";
                for p in points {
                    let c = if level { (p.0, now.1) } else { (now.0, p.1) };
                    let near = |a: Point| (a.0 + (c.0 - a.0) * K, a.1 + (c.1 - a.1) * K);
                    part.steps.push(Step::Curve(near(now), near(p), p));
                    now = p;
                    level = !level;
                }
            }
            // A whole ellipse: its middle, its radii, and from where to where.
            "U" if points.len() == 3 && even && numbers[4..] == [0., 360.] => {
                const K: f32 = 0.552_284_8;
                let ((x, y), rx, ry) = (points[0], numbers[2] / w, numbers[3] / h);
                part.steps.push(Step::Move((x + rx, y)));
                for (u, v) in [(1., 0.), (0., 1.), (-1., 0.), (0., -1.)] {
                    // From one end of an axis to the next one.
                    let at = |a: f32, b: f32| (x + (u * a - v * b) * rx, y + (v * a + u * b) * ry);
                    part.steps
                        .push(Step::Curve(at(1., K), at(K, 1.), at(0., 1.)));
                }
                now = (x + rx, y);
            }
            "Z" if numbers.is_empty() => part.steps.push(Step::Close),
            "F" if numbers.is_empty() => part.no_fill = true,
            "S" if numbers.is_empty() => part.no_stroke = true,
            "N" if numbers.is_empty() => out.push(std::mem::take(&mut part)),
            _ => return None,
        }
    }
    out.push(part);
    out.retain(|p| p.steps.len() > 1);
    let starts = |p: &Part| matches!(p.steps[0], Step::Move(_));
    (!out.is_empty() && out.iter().all(starts)).then_some(out)
}

fn is_letter(token: &str) -> bool {
    token.len() == 1 && token.as_bytes()[0].is_ascii_alphabetic()
}
