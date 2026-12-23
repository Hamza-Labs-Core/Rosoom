// SPDX-License-Identifier: MPL-2.0
//! The dark page: how a diagram without a background of its own is shown in
//! the dark appearance. Only the picture on screen changes. The session, saved
//! files, exports and copies keep the real colours.
use rosoom_core::{
    Box2, Color, Fill, INK, Item, Page, SvgTree, Transform,
    edit::{DiagramEdge, DiagramNode, DiagramPage},
};
use std::collections::HashMap;

/// The page itself, the same as the window's canvas.
pub(crate) const PAPER: Color = [25, 28, 34, 255];
/// Stands in for a white fill, draw.io's default for a new shape.
const PANEL: Color = [28, 31, 36, 255];
const LIGHT_INK: Color = [236, 241, 249, 255];
const BORDER: Color = [97, 109, 127, 255];
const TEXT_RATIO: f32 = 4.5;
const LINE_RATIO: f32 = 3.;

fn neutral(c: Color) -> bool {
    c == INK || c == [0, 0, 0, 255]
}

fn luminance([r, g, b, _]: Color) -> f32 {
    let linear = |v: u8| {
        let v = f32::from(v) / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

pub(crate) fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// What `top` looks like when painted over the opaque `under`.
fn over(top: Color, under: Color) -> Color {
    let a = f32::from(top[3]) / 255.;
    let mix = |i: usize| (f32::from(top[i]) * a + f32::from(under[i]) * (1. - a)).round() as u8;
    [mix(0), mix(1), mix(2), 255]
}

/// The nearest lighter tone of `c` that can be read on `under`. A colour that
/// already can is returned as it is, and so is one that is not drawn at all.
fn readable_color(c: Color, under: Color, ratio: f32) -> Color {
    let seen = over(c, under);
    if c[3] == 0 || contrast(seen, under) >= ratio {
        return c;
    }
    if neutral(c) && contrast(LIGHT_INK, under) >= ratio {
        return LIGHT_INK;
    }
    (1..=20u8)
        .map(|step| over([255, 255, 255, (u16::from(step) * 255 / 20) as u8], seen))
        .find(|lighter| contrast(*lighter, under) >= ratio)
        .unwrap_or([255; 4])
}

/// A light shape with a colour of its own. What lies on it was chosen for it.
fn is_light_shape(n: &DiagramNode) -> bool {
    n.fill
        .is_some_and(|f| f != [255; 4] && f[3] > 127 && contrast(over(f, PAPER), INK) >= TEXT_RATIO)
}

/// The dark version of a page of the editor. White shapes, plain lines and
/// plain text follow the page; everything with a colour of its own stays.
pub(crate) fn dark_page(source: &DiagramPage) -> DiagramPage {
    let mut page = source.clone();
    let neutral_border =
        |c| neutral(c) || c == [0x78, 0x87, 0x9A, 255] || c == [0x94, 0xA3, 0xB8, 255];
    let light: Vec<(usize, u64, Box2)> = source
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| is_light_shape(n))
        .map(|(i, n)| (i, n.id, n.bounds))
        .collect();
    // The topmost shape under a place decides, so a dark one on a light one wins.
    let on_light = |(x, y): (f32, f32), before: usize, ends: [Option<u64>; 2]| {
        light.iter().rev().any(|(i, id, b)| {
            *i < before
                && b.contains(x, y)
                && !ends.contains(&Some(*id))
                && !source.nodes[i + 1..before].iter().any(|n| {
                    n.fill.is_some_and(|f| f[3] > 127)
                        && !is_light_shape(n)
                        && !ends.contains(&Some(n.id))
                        && n.bounds.contains(x, y)
                })
        })
    };
    rosoom_core::cloud::brighten_signs(&mut page);
    for (i, n) in page.nodes.iter_mut().enumerate() {
        // Cloud captions sit outside the artwork, directly on the canvas.
        let faint_frame = n.frame.is_some() && n.fill.is_some_and(|fill| fill[3] < 32);
        if n.fill == Some([255; 4]) {
            n.fill = Some(PANEL);
        }
        let clear = n.fill.is_none() || faint_frame;
        if !(clear || n.cloud_style.is_some() || n.fill == Some(PANEL)) {
            continue;
        }
        if n.fill != Some(PANEL) && on_light(n.bounds.center(), i, [None; 2]) {
            continue;
        }
        if (n.fill.is_none() || n.fill == Some(PANEL)) && neutral_border(n.stroke) {
            n.stroke = BORDER;
        }
        if neutral(n.text_color) {
            n.text_color = LIGHT_INK;
        }
    }
    let centers: HashMap<u64, (f32, f32)> = if light.is_empty() {
        HashMap::new()
    } else {
        let nodes = source.nodes.iter();
        nodes.map(|n| (n.id, n.bounds.center())).collect()
    };
    let center = |id: u64| centers.get(&id).copied();
    for e in &mut page.edges {
        let plain_line = neutral(e.stroke.color);
        let plain_label = e.label_color.is_none_or(neutral);
        if !(plain_line || plain_label) {
            continue;
        }
        if !light.is_empty() && inside_light(e, &center, &on_light, source.nodes.len()) {
            continue;
        }
        if plain_line {
            e.stroke.color = LIGHT_INK;
        }
        if plain_label {
            e.label_color = Some(LIGHT_INK);
        }
    }
    page
}

/// Whether a connector runs wholly on a light shape, from end to end.
fn inside_light(
    e: &DiagramEdge,
    center: &dyn Fn(u64) -> Option<(f32, f32)>,
    on_light: &dyn Fn((f32, f32), usize, [Option<u64>; 2]) -> bool,
    nodes: usize,
) -> bool {
    let ends = [e.from_node.map(|n| n.0), e.to_node.map(|n| n.0)];
    let place = |node: Option<u64>, point| node.and_then(center).or(point);
    let (Some(a), Some(b)) = (place(ends[0], e.from_point), place(ends[1], e.to_point)) else {
        return false;
    };
    let middle = ((a.0 + b.0) / 2., (a.1 + b.1) / 2.);
    [a, b, middle]
        .into_iter()
        .chain(e.waypoints.iter().copied())
        .all(|p| on_light(p, nodes, ends))
}

/// The shapes and pictures painted so far, found by place. Drawings can hold
/// tens of thousands, so each is filed under the squares it touches.
#[derive(Default)]
struct Painted {
    /// None for artwork, whose colours are not known.
    all: Vec<(Box2, Option<Color>)>,
    squares: HashMap<(i32, i32), Vec<usize>>,
    large: Vec<usize>,
}

impl Painted {
    fn square((x, y): (f32, f32)) -> (i32, i32) {
        ((x / 200.).floor() as i32, (y / 200.).floor() as i32)
    }

    fn add(&mut self, place: Box2, color: Option<Color>) {
        let index = self.all.len();
        self.all.push((place, color));
        let (left, top) = Self::square((place.x, place.y));
        let (right, bottom) = Self::square((place.x + place.w, place.y + place.h));
        let count = |a: i32, b: i32| i64::from(b) - i64::from(a) + 1;
        if count(left, right).saturating_mul(count(top, bottom)) > 64 {
            self.large.push(index);
            return;
        }
        for x in left..=right {
            for y in top..=bottom {
                self.squares.entry((x, y)).or_default().push(index);
            }
        }
    }

    /// The colour under a place, or None when a shape or picture of the
    /// diagram's own lies there.
    fn under(&self, (x, y): (f32, f32)) -> Option<Color> {
        let top = |list: &[usize]| {
            let mut found = list.iter().rev().copied();
            found.find(|i| self.all[*i].0.contains(x, y))
        };
        let near = self.squares.get(&Self::square((x, y)));
        match top(&self.large).max(near.and_then(|list| top(list))) {
            None => Some(PAPER),
            Some(i) => self.all[i].1.filter(|c| *c == PANEL),
        }
    }
}

/// Lift the text and lines of a drawn page that cannot be read on the dark
/// page to 4.5:1 and 3:1. What lies on a shape or a picture with colours of
/// its own is left alone.
pub(crate) fn readable(page: &mut Page) {
    lift(
        &mut page.items,
        Transform::identity(),
        &mut Painted::default(),
    );
}

pub(crate) fn has_pictures(items: &[Item]) -> bool {
    items.iter().any(|item| match item {
        Item::Svg(_) | Item::Placeholder { .. } => true,
        Item::Group { items, .. } => has_pictures(items),
        Item::Shape(s) => matches!(s.fill, Some(Fill::Image { .. })),
        _ => false,
    })
}

fn placed(b: Box2, t: Transform) -> Box2 {
    let mut corners = [
        (b.x, b.y),
        (b.x + b.w, b.y),
        (b.x, b.y + b.h),
        (b.x + b.w, b.y + b.h),
    ]
    .map(|(x, y)| moved((x, y), t));
    corners.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (left, right) = (corners[0].0, corners[3].0);
    corners.sort_by(|a, b| a.1.total_cmp(&b.1));
    let (top, bottom) = (corners[0].1, corners[3].1);
    Box2::new(left, top, right - left, bottom - top)
}

fn moved((x, y): (f32, f32), t: Transform) -> (f32, f32) {
    (t.sx * x + t.kx * y + t.tx, t.ky * x + t.sy * y + t.ty)
}

fn lift(items: &mut [Item], t: Transform, painted: &mut Painted) {
    for item in items {
        match item {
            Item::Shape(s) => {
                let b = s.path.bounds();
                let place = placed(Box2::new(b.x(), b.y(), b.width(), b.height()), t);
                let fill = match &s.fill {
                    None => None,
                    // A tint of the page. What lies on it is still on the page.
                    Some(Fill::Solid(c)) if c[3] < 128 => None,
                    Some(Fill::Solid(c)) => Some(Some(*c)),
                    Some(_) => Some(None),
                };
                if let Some(stroke) = &mut s.stroke
                    && fill.is_none_or(|c| c == Some(PANEL))
                    && contrast(over(stroke.color, PAPER), PAPER) < LINE_RATIO
                    && let Some(under) = painted.under((place.x, place.y))
                {
                    stroke.color = readable_color(stroke.color, under, LINE_RATIO);
                }
                if let Some(color) = fill {
                    painted.add(place, color);
                }
            }
            Item::Connector { points, stroke } => {
                if contrast(over(stroke.color, PAPER), PAPER) < LINE_RATIO
                    && points.windows(2).any(|p| {
                        let middle = ((p[0].0 + p[1].0) / 2., (p[0].1 + p[1].1) / 2.);
                        painted.under(moved(middle, t)).is_some()
                    })
                {
                    stroke.color = readable_color(stroke.color, PAPER, LINE_RATIO);
                }
            }
            Item::Text(text) => {
                // The panel is a little lighter than the page, so ask for both.
                let dim = |c: Color| contrast(over(c, PANEL), PANEL) < TEXT_RATIO;
                if (dim(text.color) || text.runs.iter().any(|r| r.color.is_some_and(dim)))
                    && painted.under(moved(text.bounds.center(), t)).is_some()
                {
                    text.color = readable_color(text.color, PANEL, TEXT_RATIO);
                    for color in text.runs.iter_mut().filter_map(|r| r.color.as_mut()) {
                        *color = readable_color(*color, PANEL, TEXT_RATIO);
                    }
                }
            }
            Item::Group {
                transform, items, ..
            } => lift(items, t.pre_concat(*transform), painted),
            Item::Svg(SvgTree(tree)) => {
                let b = tree.root().abs_bounding_box();
                let place = Box2::new(b.x(), b.y(), b.width(), b.height());
                painted.add(placed(place, t), None);
            }
            Item::Placeholder { bounds, .. } => painted.add(placed(*bounds, t), None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rosoom_core::edit::DiagramSession;

    fn texts(items: &[Item], out: &mut Vec<(String, Color)>) {
        for item in items {
            match item {
                Item::Text(t) => out.push((t.text.clone(), t.color)),
                Item::Group { items, .. } => texts(items, out),
                _ => {}
            }
        }
    }

    fn shown(cells: &str) -> Page {
        let file = format!(
            r#"<mxGraphModel pageWidth="900" pageHeight="900"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"#
        );
        let session = DiagramSession::from_drawio(file.as_bytes()).unwrap();
        let mut page = dark_page(&session.pages()[0]).lower().unwrap();
        readable(&mut page);
        page
    }

    fn text_color(page: &Page, text: &str) -> Color {
        let mut all = vec![];
        texts(&page.items, &mut all);
        all.iter().find(|(t, _)| t == text).expect(text).1
    }

    fn cell(id: &str, style: &str, x: i32, y: i32, w: i32, h: i32) -> String {
        format!(
            r#"<mxCell id="{id}" value="{id}" style="{style}" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
        )
    }

    fn line(id: &str, style: &str, y: i32) -> String {
        format!(
            r#"<mxCell id="{id}" value="{id}" style="{style}" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="20" y="{y}" as="sourcePoint"/><mxPoint x="400" y="{y}" as="targetPoint"/></mxGeometry></mxCell>"#
        )
    }

    #[test]
    fn text_and_lines_of_any_colour_can_be_read_on_the_dark_page() {
        let mut cells = String::new();
        let colors = [
            "#000000", "#0000FF", "#990000", "#4D4D4D", "#1A237E", "#FFFFFF",
        ];
        for (i, c) in colors.iter().enumerate() {
            let y = i as i32 * 100;
            let label = format!("text;html=1;fontColor={c};");
            cells += &cell(&format!("t{i}"), &label, 500, y, 100, 30);
            let plain = format!("rounded=0;html=1;strokeColor={c};fontColor={c};");
            cells += &cell(&format!("s{i}"), &plain, 700, y, 100, 60);
            let empty = format!("rounded=0;html=1;fillColor=none;strokeColor={c};");
            cells += &cell(&format!("n{i}"), &empty, 820, y, 60, 60);
            let route = format!("html=1;endArrow=block;strokeColor={c};fontColor={c};");
            cells += &line(&format!("e{i}"), &route, y + 50);
        }
        let page = shown(&cells);
        let mut all = vec![];
        texts(&page.items, &mut all);
        assert_eq!(all.len(), 4 * colors.len());
        for (name, c) in all {
            assert!(contrast(over(c, PAPER), PAPER) >= 4.5, "{name} {c:?}");
        }
        let mut lines = 0;
        for item in &page.items {
            let stroke = match item {
                Item::Connector { stroke, .. } => stroke,
                Item::Shape(s) => match &s.stroke {
                    Some(stroke) => stroke,
                    None => continue,
                },
                _ => continue,
            };
            lines += 1;
            let seen = contrast(over(stroke.color, PAPER), PAPER);
            assert!(seen >= 3., "{:?} {seen}", stroke.color);
        }
        assert!(lines >= 3 * colors.len());
    }

    #[test]
    fn shapes_with_their_own_colour_keep_it_and_the_text_on_them() {
        let page = shown(
            &[
                cell(
                    "sand",
                    "rounded=0;html=1;fillColor=#FFF2CC;strokeColor=#D6B656;",
                    20,
                    20,
                    400,
                    200,
                ),
                cell("on sand", "text;html=1;", 60, 100, 100, 30),
                cell(
                    "navy",
                    "rounded=0;html=1;fillColor=#1A237E;strokeColor=#1A237E;fontColor=#FFFFFF;",
                    500,
                    20,
                    100,
                    60,
                ),
            ]
            .concat(),
        );
        for (name, expected) in [
            ("sand", [0xFF, 0xF2, 0xCC, 255]),
            ("navy", [0x1A, 0x23, 0x7E, 255]),
        ] {
            assert!(
                page.items
                    .iter()
                    .any(|i| matches!(i, Item::Shape(s) if s.fill == Some(Fill::Solid(expected)))),
                "{name}"
            );
        }
        let sand = [0xFF, 0xF2, 0xCC, 255];
        assert!(contrast(text_color(&page, "sand"), sand) >= 4.5);
        assert!(contrast(text_color(&page, "on sand"), sand) >= 4.5);
        assert_eq!(text_color(&page, "navy"), [255; 4]);
    }

    #[test]
    fn the_diagram_itself_is_not_changed() {
        let mut session = DiagramSession::new_blank(400., 300.).unwrap();
        session
            .drop_icon(0, 0, &rosoom_core::cloud::RESOURCES[0], 100., 100., false)
            .unwrap();
        let before = session.pages()[0].clone();
        dark_page(&session.pages()[0]);
        assert_eq!(before.nodes, session.pages()[0].nodes);
    }

    #[test]
    fn a_place_is_judged_by_what_was_painted_last() {
        let sand = [0xFF, 0xF2, 0xCC, 255];
        let mut painted = Painted::default();
        assert_eq!(painted.under((10., 10.)), Some(PAPER));
        painted.add(Box2::new(-50., -50., 9000., 9000.), Some(sand));
        assert_eq!(painted.under((10., 10.)), None);
        painted.add(Box2::new(0., 0., 300., 300.), Some(PANEL));
        assert_eq!(painted.under((250., 10.)), Some(PANEL));
        assert_eq!(painted.under((400., 10.)), None);
        assert_eq!(painted.under((-60., 10.)), Some(PAPER));
        painted.add(Box2::new(-50., -50., 9000., 9000.), None);
        assert_eq!(painted.under((250., 10.)), None);
    }

    #[test]
    fn every_colour_can_be_lifted() {
        for v in 0..64u8 {
            let c = [(v & 3) * 85, (v >> 2 & 3) * 85, (v >> 4) * 85, 255];
            for (under, ratio) in [(PAPER, LINE_RATIO), (PANEL, TEXT_RATIO)] {
                assert!(contrast(readable_color(c, under, ratio), under) >= ratio);
            }
        }
        assert!(contrast(BORDER, PANEL) >= LINE_RATIO);
    }
}
