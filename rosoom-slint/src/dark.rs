// SPDX-License-Identifier: MPL-2.0
//! The dark page: how a diagram without a background of its own is shown in
//! the dark appearance. Only the picture on screen changes. The session, saved
//! files, exports and copies keep the real colours. The page has the colour
//! chosen in Settings for all Maktab apps.
use anyhow::{Context, Result};
use maktab_kit::paper;
use rosoom_core::{
    Box2, Color, Fill, FillRule, INK, Item, Page, Path, PathBuilder, PresetPathFill, Shape, Stroke,
    SvgTree, TextBox, Transform,
    edit::{DiagramEdge, DiagramNode, DiagramPage},
};
use rosoom_render::sk::{PathSegment, Pixmap, Rect};
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
    time::{Duration, Instant},
};

#[cfg(test)]
#[path = "../../rosoom-core/tests/support/vsdx.rs"]
mod vsdx;

/// The colours of a dark page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Dark {
    /// The page itself.
    pub(crate) paper: Color,
    /// Stands in for a white fill, draw.io's default for a new shape.
    pub(crate) panel: Color,
    ink: Color,
    /// Ink for the lines below a title.
    quiet: Color,
    border: Color,
}

impl Dark {
    /// The dark page with this number in Settings. Graphite, the default,
    /// stands in for a number that is not known.
    pub(crate) fn of(number: i32) -> Self {
        let theme = paper::theme(number).unwrap_or(paper::THEMES[0]);
        let solid = |[r, g, b]: paper::Rgb| [r, g, b, 255];
        let page = solid(theme.page);
        let ink = solid(theme.text);
        Self {
            paper: page,
            panel: over([255, 255, 255, 10], page),
            ink,
            quiet: over([ink[0], ink[1], ink[2], 200], page),
            border: solid(theme.edge),
        }
    }

    /// The colour for text on an opaque shape with a colour of its own. That is
    /// the file's, unless light ink took its place and cannot be read there:
    /// where the text begins or ends says little about what lies under it.
    fn ink_on(&self, c: Color, shape: Color) -> Color {
        let black = [0, 0, 0, 255];
        let light = c == self.ink || c == self.quiet;
        if light && contrast(c, shape) < TEXT_RATIO.min(contrast(black, shape)) {
            black
        } else {
            c
        }
    }

    /// Whether a line or an edge of this colour is hard to see on the page.
    fn is_faint(&self, c: Color) -> bool {
        contrast(over(c, self.paper), self.paper) < LINE_RATIO
    }
}

const TEXT_RATIO: f32 = 4.5;
const LINE_RATIO: f32 = 3.;
/// A plain line that got light ink is clear enough on a shape from here on.
/// Where 3:1 on the page is needed too, a pale shape leaves little more.
const SHAPE_RATIO: f32 = 2.2;

fn neutral(c: Color) -> bool {
    c == INK || c == [0, 0, 0, 255]
}

/// How bright each step of a channel is. Large drawings ask for it very often.
static LINEAR: LazyLock<[f32; 256]> = LazyLock::new(|| {
    std::array::from_fn(|v| {
        let v = v as f32 / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    })
});

fn luminance([r, g, b, _]: Color) -> f32 {
    let linear = |v: u8| LINEAR[usize::from(v)];
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

pub(crate) fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// What `top` looks like when painted over the opaque `under`.
pub(crate) fn over(top: Color, under: Color) -> Color {
    let a = f32::from(top[3]) / 255.;
    // Never below zero, so this rounds. `round` is much slower.
    let mix = |i: usize| (f32::from(top[i]) * a + f32::from(under[i]) * (1. - a) + 0.5) as u8;
    [mix(0), mix(1), mix(2), 255]
}

/// The nearest lighter tone of `c` that can be read on `under`, or black where
/// not even white can. A colour that already can is returned as it is, and so
/// is one that is not drawn at all.
fn readable_color(c: Color, under: Color, ratio: f32, ink: Color) -> Color {
    let seen = over(c, under);
    if c[3] < 255 || contrast(seen, under) >= ratio {
        return c;
    }
    if neutral(c) && contrast(ink, under) >= ratio {
        return ink;
    }
    (1..=20u8)
        .map(|step| over([255, 255, 255, (u16::from(step) * 255 / 20) as u8], seen))
        .find(|lighter| contrast(*lighter, under) >= ratio)
        .unwrap_or([0, 0, 0, 255])
}

/// The fill of a shape that has a colour of its own.
fn own(fill: Option<Color>) -> Option<Color> {
    fill.filter(|f| *f != [255; 4] && f[3] > 127)
}

/// A light fill with a colour of its own. What lies on it was chosen for it.
fn is_light(f: Color, look: Dark) -> bool {
    own(Some(f)).is_some_and(|f| contrast(over(f, look.paper), INK) >= TEXT_RATIO)
}

/// The dark version of a page of the editor. White shapes, plain lines and
/// plain text follow the page; everything with a colour of its own stays.
pub(crate) fn dark_page(source: &DiagramPage, look: Dark) -> DiagramPage {
    let mut page = source.clone();
    let neutral_border =
        |c| neutral(c) || c == [0x78, 0x87, 0x9A, 255] || c == [0x94, 0xA3, 0xB8, 255];
    let light: Vec<(usize, u64, Box2)> = source
        .nodes
        .iter()
        .enumerate()
        .flat_map(|(i, n)| {
            let fills = n.fills().filter(|(_, c)| is_light(*c, look));
            fills.map(move |(b, _)| (i, n.id, b))
        })
        .collect();
    // The topmost shape under a place decides, so a dark one on a light one wins.
    let on_light = |(x, y): (f32, f32), before: usize, ends: [Option<u64>; 2]| {
        light.iter().rev().any(|(i, id, b)| {
            *i < before
                && b.contains(x, y)
                && !ends.contains(&Some(*id))
                && !source.nodes[i + 1..before].iter().any(|n| {
                    !ends.contains(&Some(n.id))
                        && n.bounds.contains(x, y)
                        && n.fill_at(x, y)
                            .is_some_and(|f| f[3] > 127 && !is_light(f, look))
                })
        })
    };
    rosoom_core::cloud::brighten_signs(&mut page);
    for (i, n) in page.nodes.iter_mut().enumerate() {
        // Cloud captions sit outside the artwork, directly on the canvas.
        let faint_frame = n.frame.is_some() && n.fill.is_some_and(|fill| fill[3] < 32);
        if n.fill == Some([255; 4]) {
            n.fill = Some(look.panel);
        }
        n.recolor_body(|c| if c == [255; 4] { look.panel } else { c });
        let clear = n.fill.is_none() || faint_frame;
        if !(clear || n.cloud_style.is_some() || n.fill == Some(look.panel)) {
            continue;
        }
        if n.fill != Some(look.panel) && on_light(n.bounds.center(), i, [None; 2]) {
            continue;
        }
        if (n.fill.is_none() || n.fill == Some(look.panel)) && neutral_border(n.stroke) {
            n.stroke = look.border;
        }
        if neutral(n.text_color) {
            n.text_color = look.ink;
            if n.fill == Some(look.panel) {
                n.subtitle_color = Some(look.quiet);
            }
        }
    }
    outline_faint_shapes(source, &mut page, look);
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
            e.stroke.color = look.ink;
        }
        if plain_label {
            e.label_color = Some(look.ink);
        }
    }
    page
}

/// The colour that a line or an edge is drawn in, or None where there is none.
fn line_of(n: &DiagramNode) -> Option<Color> {
    (n.stroke_width > 0. && n.stroke[3] > 0).then_some(n.stroke)
}

/// Too thin for an edge around it or for text in it. Such a shape is a line:
/// a divider, a wall or an accent beside a title.
fn is_thin(b: Box2) -> bool {
    b.w.min(b.h) <= 8.
}

/// The corner of a shape that tells what it lies on. It is just inside, since a
/// shape that only touches another one does not lie on it.
fn corner(b: Box2) -> (f32, f32) {
    (b.x + (b.w / 2.).min(1.), b.y + (b.h / 2.).min(1.))
}

/// A dark shape on the page keeps its colour and gets an edge that can be
/// seen. A thin one is drawn in a lighter tone, as a line is. One that lies on
/// another shape was made for that shape.
fn outline_faint_shapes(source: &DiagramPage, page: &mut DiagramPage, look: Dark) {
    // The fill that can't be seen: of a table or a lane it can be that of the
    // title or of the body.
    let faint_fill = |n: &DiagramNode, under: Color| {
        let faint = |c: &Color| contrast(over(*c, under), under) < LINE_RATIO;
        if n.is_artwork() || n.stroke[3] < 255 || line_of(n).is_some_and(|c| !faint(&c)) {
            return None;
        }
        n.fills().filter_map(|(_, c)| own(Some(c))).find(faint)
    };
    // A dark colour is harder to see on a panel than on the page.
    if !source
        .nodes
        .iter()
        .any(|n| faint_fill(n, look.panel).is_some())
    {
        return;
    }
    let mut painted = Painted::on(look);
    for (n, shown) in source.nodes.iter().zip(&mut page.nodes) {
        if let Some(under) = painted.under(corner(n.bounds))
            && let Some(fill) = faint_fill(n, under)
        {
            let lighter = |c| readable_color(c, under, LINE_RATIO, look.ink);
            if is_thin(n.bounds) {
                shown.fill = Some(lighter(fill));
                shown.stroke = lighter(n.stroke);
            } else {
                let line = line_of(n);
                if line.is_none() {
                    shown.stroke_width = 1.;
                }
                let tone = line.filter(|c| !neutral(*c)).unwrap_or(fill);
                shown.stroke = if neutral(tone) {
                    look.border
                } else {
                    lighter(tone)
                };
            }
        }
        // A wall that begins on another wall still lies on the floor.
        if is_thin(n.bounds) && !n.is_artwork() {
            continue;
        }
        if n.is_artwork() {
            painted.add(n.bounds, Seen::Unknown);
            continue;
        }
        for (place, fill) in n.fills() {
            if own(Some(fill)).is_some() {
                painted.add(place, Seen::Unknown);
            } else if fill == [255; 4] {
                painted.add(place, Seen::Page(look.panel));
            }
        }
    }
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

/// What is seen at a place of the drawing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Seen {
    /// The page, a panel or a tint. A panel can be filed with a see-through
    /// colour. What lies on it is on the page, whatever is below it.
    Page(Color),
    /// A shape with a colour of its own. It looks as it does in the file.
    Own(Color),
    /// A see-through one, mixed with what lies below it on the dark page.
    Mixed(Color),
    /// A gradient or a photo, with its average colour.
    Blend(Color),
    /// A logo or a picture.
    Unknown,
    /// Only for what is filed: a see-through colour, which is mixed with what
    /// lies below it at each place.
    Clear(Color),
}

impl Seen {
    /// What is seen when a see-through colour is painted over this.
    fn below(self, c: Color) -> Self {
        match self {
            // A tint of the page. What lies on it is still on the page.
            Self::Page(under) if c[3] < 128 => Self::Page(over(c, under)),
            Self::Page(under) | Self::Mixed(under) => Self::Mixed(over(c, under)),
            Self::Own(under) => Self::Own(over(c, under)),
            Self::Blend(under) => Self::Blend(over(c, under)),
            Self::Unknown | Self::Clear(_) => Self::Unknown,
        }
    }

    fn color(self) -> Option<Color> {
        match self {
            Self::Page(c) | Self::Own(c) | Self::Mixed(c) | Self::Blend(c) => Some(c),
            Self::Unknown | Self::Clear(_) => None,
        }
    }

    /// What is seen when `top`, as it is filed, is painted over this.
    fn under(self, top: Self, look: Dark) -> Self {
        match top {
            Self::Page(c) if c[3] < 255 => Self::Page(over(c, self.color().unwrap_or(look.paper))),
            Self::Clear(c) => self.below(c),
            top => top,
        }
    }

    /// How a fill is filed. None for one that is not there.
    fn of(fill: &Fill, look: Dark) -> Option<Self> {
        Some(match fill {
            Fill::Solid(c) if is_panel(*c, look) => Self::Page(*c),
            Fill::Solid(c) if c[3] == 255 => Self::Own(*c),
            Fill::Solid(c) if c[3] == 0 => return None,
            Fill::Solid(c) => Self::Clear(*c),
            Fill::Hatch { background, .. } if is_panel(*background, look) => {
                Self::Page(over(average(fill)?, look.paper))
            }
            Fill::Hatch { background, .. } if background[3] < 128 => Self::Clear(average(fill)?),
            fill => average(fill).map_or(Self::Unknown, |c| Self::Blend(over(c, look.paper))),
        })
    }
}

/// The colour of a gradient, a photo or a hatch from far away.
fn average(fill: &Fill) -> Option<Color> {
    // Clear parts do not count for the colour.
    let mut sum = [0f32; 4];
    let mut all = 0.;
    let mut add = |c: Color, much: f32| {
        let a = f32::from(c[3]) / 255. * much;
        for (sum, v) in sum.iter_mut().zip(&c[..3]) {
            *sum += f32::from(*v) * a;
        }
        sum[3] += a;
        all += much;
    };
    match fill {
        Fill::Solid(c) => add(*c, 1.),
        Fill::Hatch {
            foreground,
            background,
            tile,
        } => add(rosoom_core::hatch::mean(*foreground, *background, tile), 1.),
        Fill::Linear { stops, .. } | Fill::Radial { stops, .. } => {
            // Before the first stop and after the last one, its colour goes on.
            let (first, last) = (stops.first()?, stops.last()?);
            add(first.1, first.0.max(0.));
            for pair in stops.windows(2) {
                let half = (pair[1].0 - pair[0].0).max(0.) / 2.;
                add(pair[0].1, half);
                add(pair[1].1, half);
            }
            add(last.1, (1. - last.0).max(0.));
        }
        Fill::Photo(photo) => return photo.average(),
        Fill::Image { rgba, .. } => {
            let pixels = rgba.as_chunks::<4>().0;
            for p in pixels.iter().step_by((pixels.len() / 1024).max(1)) {
                if p[3] > 0 {
                    let plain = |v: u8| (u32::from(v) * 255 / u32::from(p[3])).min(255) as u8;
                    add([plain(p[0]), plain(p[1]), plain(p[2]), p[3]], 1.);
                } else {
                    add([0; 4], 1.);
                }
            }
        }
    }
    let [r, g, b, a] = sum;
    let part = |v: f32| (v / a).round() as u8;
    (a > 0. && all > 0.).then(|| [part(r), part(g), part(b), (a / all * 255.).round() as u8])
}

/// The shapes and pictures painted so far, found by place. Drawings can hold
/// tens of thousands, so each is filed under the squares it touches.
struct Painted {
    look: Dark,
    all: Vec<(Box2, Seen)>,
    /// The outlines of those that can have a hole, such as a frame. What lies in
    /// the hole is on what is below.
    holes: HashMap<usize, Outline>,
    /// Whether any of them is a tint.
    tinted: bool,
    /// Whether any of them can be so light that light ink is lost on it.
    pale: bool,
    squares: HashMap<(i32, i32), Vec<usize>>,
    large: Vec<usize>,
    /// The darker and lighter sides of white shapes. They are on the page.
    sides: HashSet<Side>,
    /// What `tones` gives for the colours of the lines so far.
    tones: HashMap<Color, Tones>,
}

/// An outline of several parts, as straight lines where it is on the page.
struct Outline {
    lines: Vec<[(f32, f32); 2]>,
    rule: FillRule,
}

impl Outline {
    /// None for a shape without a hole, and for one with so many points that
    /// looking a place up would take long.
    fn of(s: &Shape, t: Transform) -> Option<Self> {
        let begins = |part: &PathSegment| matches!(part, PathSegment::MoveTo(_));
        if s.path.segments().filter(begins).nth(1).is_none() || s.path.len() > 2000 {
            return None;
        }
        let mut lines = Vec::new();
        let (mut start, mut last) = ((0., 0.), (0., 0.));
        for part in s.path.segments() {
            let from = last;
            // A curve is close enough to a few straight lines here.
            let mut curve = |to: (f32, f32), at: &dyn Fn(f32) -> (f32, f32)| {
                for step in 1..=8u8 {
                    let next = at(f32::from(step) / 8.);
                    lines.push([last, next]);
                    last = next;
                }
                last = to;
            };
            match part {
                PathSegment::MoveTo(p) => {
                    lines.push([last, start]);
                    (start, last) = ((p.x, p.y), (p.x, p.y));
                }
                PathSegment::LineTo(p) => {
                    lines.push([last, (p.x, p.y)]);
                    last = (p.x, p.y);
                }
                PathSegment::QuadTo(a, b) => curve((b.x, b.y), &|k| {
                    let mix = |p: f32, a: f32, b: f32| {
                        let n = 1. - k;
                        n * n * p + 2. * n * k * a + k * k * b
                    };
                    (mix(from.0, a.x, b.x), mix(from.1, a.y, b.y))
                }),
                PathSegment::CubicTo(a, b, c) => curve((c.x, c.y), &|k| {
                    let mix = |p: f32, a: f32, b: f32, c: f32| {
                        let n = 1. - k;
                        n * n * n * p + 3. * n * n * k * a + 3. * n * k * k * b + k * k * k * c
                    };
                    (mix(from.0, a.x, b.x, c.x), mix(from.1, a.y, b.y, c.y))
                }),
                PathSegment::Close => {
                    lines.push([last, start]);
                    last = start;
                }
            }
        }
        lines.push([last, start]);
        Some(Self {
            lines: lines.iter().map(|line| line.map(|p| moved(p, t))).collect(),
            rule: s.rule,
        })
    }

    /// Whether the shape is filled there.
    fn holds(&self, (x, y): (f32, f32)) -> bool {
        // How often the outline goes around the place.
        let mut around = 0i32;
        for [a, b] in &self.lines {
            if (a.1 <= y) != (b.1 <= y) && a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0) > x {
                around += if a.1 < b.1 { 1 } else { -1 };
            }
        }
        match self.rule {
            FillRule::EvenOdd => around % 2 != 0,
            FillRule::Winding => around != 0,
        }
    }
}

/// A shape at its place, in its colour.
type Side = ([u32; 4], Color);
fn side_key(b: Box2, c: Color) -> Side {
    ([b.x, b.y, b.w, b.h].map(f32::to_bits), c)
}

impl Painted {
    fn on(look: Dark) -> Self {
        Self {
            look,
            all: Vec::new(),
            holes: HashMap::new(),
            tinted: false,
            pale: false,
            squares: HashMap::new(),
            large: Vec::new(),
            sides: HashSet::new(),
            tones: HashMap::new(),
        }
    }

    fn square((x, y): (f32, f32)) -> (i32, i32) {
        ((x / 200.).floor() as i32, (y / 200.).floor() as i32)
    }

    fn add(&mut self, place: Box2, seen: Seen) {
        let index = self.all.len();
        self.all.push((place, seen));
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

    /// Whether one of them is seen at a place, if nothing covers it.
    fn is_at(&self, index: usize, (x, y): (f32, f32)) -> bool {
        let filled = |outline: &Outline| outline.holds((x, y));
        self.all[index].0.contains(x, y) && self.holes.get(&index).is_none_or(filled)
    }

    /// A shape of a drawn page. Text has no room in a thin one, so it is read on
    /// what is around.
    fn add_shape(&mut self, s: &Shape, place: Box2, t: Transform) {
        let look = self.look;
        let side =
            matches!(&s.fill, Some(Fill::Solid(c)) if self.sides.contains(&side_key(place, *c)));
        let seen = match &s.fill {
            Some(Fill::Solid(c)) if side => Seen::Page(*c),
            Some(fill) => match Seen::of(fill, look) {
                Some(seen) => seen,
                None => return,
            },
            None => return,
        };
        if !is_thin(place) {
            self.tinted |= match seen {
                Seen::Page(c) => c != look.panel,
                Seen::Clear(c) => c[3] < 128,
                _ => false,
            };
            // Quick, as it is asked for each shape: a darker color cannot be.
            self.pale |= match seen {
                Seen::Own(c) | Seen::Blend(c) | Seen::Clear(c) => c[..3].iter().any(|v| *v >= 150),
                _ => false,
            };
            if let Some(outline) = Outline::of(s, t) {
                self.holes.insert(self.all.len(), outline);
            }
            self.add(place, seen);
        }
    }

    /// A logo or a picture of a drawn page.
    fn add_artwork(&mut self, item: &Item, t: Transform) {
        let place = match item {
            Item::Svg(SvgTree(tree)) => {
                let b = tree.root().abs_bounding_box();
                Box2::new(b.x(), b.y(), b.width(), b.height())
            }
            Item::Placeholder { bounds, .. } => *bounds,
            _ => return,
        };
        self.add(placed(place, t), Seen::Unknown);
    }

    /// The colour under a place, or None when a shape or picture of the
    /// diagram's own lies there.
    fn under(&self, place: (f32, f32)) -> Option<Color> {
        match self.seen(place) {
            Seen::Page(color) => Some(color),
            _ => None,
        }
    }

    fn seen(&self, (x, y): (f32, f32)) -> Seen {
        let near = self.squares.get(&Self::square((x, y)));
        let mut near = near.into_iter().flatten().rev().peekable();
        let mut large = self.large.iter().rev().peekable();
        // The topmost ones of both lists first.
        let all = std::iter::from_fn(|| match (large.peek(), near.peek()) {
            (Some(a), Some(b)) if a < b => near.next(),
            (Some(_), _) => large.next(),
            _ => near.next(),
        });
        self.pile(all.filter(|i| self.is_at(**i, (x, y))), &mut vec![])
    }

    /// The same for nine places on a straight line.
    fn nine(&self, places: [(f32, f32); 9]) -> [Seen; 9] {
        let (a, b) = (places[0], places[8]);
        let (left, right) = (a.0.min(b.0), a.0.max(b.0));
        let (top, bottom) = (a.1.min(b.1), a.1.max(b.1));
        // Look once for what the line can meet.
        let mut met: Vec<usize> = vec![];
        let mut take = |list: &[usize]| {
            met.extend(list.iter().copied().filter(|i| {
                let b = self.all[*i].0;
                b.x <= right && b.x + b.w >= left && b.y <= bottom && b.y + b.h >= top
            }));
        };
        take(&self.large);
        let mut last = None;
        for square in places.map(Self::square) {
            if last.replace(square) != Some(square)
                && let Some(near) = self.squares.get(&square)
            {
                take(near);
            }
        }
        met.sort_unstable();
        met.dedup();
        // The places where the line comes into one of them or leaves it. Between
        // them, the same is seen.
        let mut changes = [false; 9];
        changes[0] = true;
        for i in &met {
            let area = self.all[*i].0;
            let whole = !self.holes.contains_key(i);
            if whole && area.contains(a.0, a.1) && area.contains(b.0, b.1) {
                continue;
            }
            let inside = places.map(|place| self.is_at(*i, place));
            for (change, pair) in changes[1..].iter_mut().zip(inside.windows(2)) {
                *change |= pair[0] != pair[1];
            }
        }
        let mut clear = vec![];
        let mut seen = Seen::Unknown;
        std::array::from_fn(|at| {
            if changes[at] {
                let here = met.iter().rev();
                seen = self.pile(here.filter(|i| self.is_at(**i, places[at])), &mut clear);
            }
            seen
        })
    }

    /// What is seen where these lie on each other, the topmost first. `clear`
    /// is only room to work in.
    fn pile<'i>(&self, all: impl Iterator<Item = &'i usize>, clear: &mut Vec<Seen>) -> Seen {
        clear.clear();
        // How much can still be seen of what lies below them.
        let mut left = 1.;
        for i in all {
            let seen = self.all[*i].1;
            match seen {
                Seen::Page(c) | Seen::Clear(c) if c[3] < 255 => {
                    left *= 1. - f32::from(c[3]) / 255.;
                    clear.push(seen);
                    if left < 1. / 512. {
                        break;
                    }
                }
                _ => return through(clear, seen, self.look),
            }
        }
        through(clear, Seen::Page(self.look.paper), self.look)
    }
}

/// What is seen through these colours, the topmost first.
fn through(clear: &[Seen], below: Seen, look: Dark) -> Seen {
    let clear = clear.iter().rev();
    clear.fold(below, |below, top| below.under(*top, look))
}

/// What a line runs over, and how much of its length: nine places of each part
/// count. An end that touches a shape with a colour of its own does not.
fn grounds(
    points: &[(f32, f32)],
    t: Transform,
    nine: impl Fn([(f32, f32); 9]) -> [Seen; 9],
) -> Vec<(Seen, f32)> {
    let mut all: Vec<(Seen, f32)> = vec![];
    let last = points.len().saturating_sub(2);
    for (i, p) in points.windows(2).enumerate() {
        let (a, b) = (moved(p[0], t), moved(p[1], t));
        let long = (b.0 - a.0).hypot(b.1 - a.1) / 9.;
        let places = [0., 1., 2., 3., 4., 5., 6., 7., 8.].map(|step: f32| {
            let part = step / 8.;
            (a.0 + (b.0 - a.0) * part, a.1 + (b.1 - a.1) * part)
        });
        for (step, seen) in nine(places).into_iter().enumerate() {
            let is_end = i == 0 && step == 0 || i == last && step == 8;
            if is_end && !matches!(seen, Seen::Page(_)) {
                continue;
            }
            match all.iter_mut().find(|(known, _)| *known == seen) {
                Some((_, sum)) => *sum += long,
                None => all.push((seen, long)),
            }
        }
    }
    all
}

/// The colours that a line can get, each with its luminance: the ones that change
/// it least come first. A plain line gets the light ink or a gray, any other one
/// a lighter tone of its own colour. The last part is the contrast on a shape
/// that the ones before it must miss for this one to be better: the more white it
/// has, the less is left of the colour.
type Tones = Vec<(Color, f32, f32)>;
fn tones(c: Color, look: Dark) -> Tones {
    let black = [0, 0, 0, 255];
    let mut all = vec![];
    let gray = c[0] == c[1] && c[1] == c[2];
    let mut is_colored = false;
    if neutral(c) || c == look.ink {
        all.push(look.ink);
        let grays = (0..=255u8).map(|v| [v, v, v, 255]);
        let mut clear = grays.filter(|c| contrast(*c, look.panel) >= LINE_RATIO);
        // The darkest one can be seen best on a pale shape.
        all.extend(clear.next().filter(|c| c[0] > look.panel[0]));
        all.extend(clear.step_by(4).filter(|c| c[0] > look.panel[0]));
        all.push([255; 4]);
    } else {
        let c = over(c, look.paper);
        let steps = (0..=51u8).map(|step| over([255, 255, 255, step * 5], c));
        all.extend(steps);
        is_colored = !gray;
    }
    all.push(black);
    let all = all.into_iter().enumerate();
    all.map(|(step, c)| {
        let [r, g, b, _] = c;
        let has_hue = r.max(g).max(b) - r.min(g).min(b) >= 16;
        let below = match step {
            _ if !is_colored => f32::MAX,
            // Up to 65% white, and up to 78%.
            0..=33 => f32::MAX,
            34..=40 if has_hue => 2.,
            // Only where the ones before it cannot be seen on the page.
            _ => 0.,
        };
        (c, luminance(c), below)
    })
    .collect()
}

/// The colour for a line over these grounds. It keeps its own one when that can
/// be seen wherever the line runs on the page, unless it is the light ink that a
/// plain line got here and cannot be seen on a shape. Or else it gets the tone
/// that can be seen on most of its way on the page, and of those the one that
/// is clearest on the shape where it is hardest to see.
fn line_color(
    c: Color,
    grounds: &[(Seen, f32)],
    look: Dark,
    known: &mut HashMap<Color, Tones>,
) -> Color {
    let ratio = |a: f32, b: f32| (a.max(b) + 0.05) / (a.min(b) + 0.05);
    let on = |under: Color| contrast(over(c, under), under);
    let is_page = |seen: &Seen| matches!(seen, Seen::Page(_));
    let mut all = grounds.iter();
    let is_fine = all.all(|(seen, _)| match seen {
        Seen::Page(under) => on(*under) >= LINE_RATIO,
        seen => c != look.ink || seen.color().is_none_or(|under| on(under) >= SHAPE_RATIO),
    });
    if c[3] < 255 || is_fine {
        return c;
    }
    let grounds: Vec<(f32, f32, bool)> = grounds
        .iter()
        .filter_map(|(seen, long)| Some((luminance(seen.color()?), *long, is_page(seen))))
        .collect();
    let whole: f32 = grounds.iter().filter(|g| g.2).map(|g| g.1).sum();
    let mut best = (c, -1f32, 0f32);
    for (tone, light, below) in known.entry(c).or_insert_with(|| tones(c, look)) {
        let (mut page, mut worst) = (0f32, LINE_RATIO);
        for (under, long, is_page) in &grounds {
            let ratio = ratio(*light, *under);
            if !is_page {
                worst = worst.min(ratio);
            } else if ratio >= LINE_RATIO {
                page += long;
            }
        }
        if page > best.1 + 0.01 || page > best.1 - 0.01 && worst > best.2 + 0.001 && best.2 < *below
        {
            best = (*tone, page, worst);
        }
        if page > whole - 0.01 && worst >= LINE_RATIO {
            // Clear everywhere, and the ones after it change the line more.
            break;
        }
    }
    best.0
}

/// Lift the text and lines of a drawn page that cannot be read on the dark
/// page to 4.5:1 and 3:1. What lies on a shape or a picture with colours of
/// its own is left alone.
pub(crate) fn readable(page: &mut Page, look: Dark) {
    readable_on(page, None, look);
}

/// The same for a part of a drawing that lies on `around`.
pub(crate) fn readable_on(page: &mut Page, around: Option<Page>, look: Dark) {
    let mut painted = Painted::on(look);
    if let Some(mut around) = around {
        lift(&mut around.items, Transform::identity(), &mut painted);
    }
    lift(&mut page.items, Transform::identity(), &mut painted);
}

/// A small picture of a page as it is shown on the dark page.
pub(crate) fn picture(page: &DiagramPage, look: Dark, w: u32, h: u32) -> Result<Pixmap> {
    let view = page.picture_bounds();
    let mut drawn = dark_page(page, look).lower()?;
    readable(&mut drawn, look);
    drawn.background = None;
    let scale = (w as f32 / view.w).min(h as f32 / view.h);
    let (left, top) = (
        (w as f32 - view.w * scale) / 2. - view.x * scale,
        (h as f32 - view.h * scale) / 2. - view.y * scale,
    );
    // Wider than the picture, so that its sides are not blended.
    let (x, y) = (-left / scale - 9., -top / scale - 9.);
    let all = Rect::from_xywh(x, y, w as f32 / scale + 18., h as f32 / scale + 18.)
        .context("invalid picture size")?;
    let paper = Shape {
        role: PresetPathFill::Normal,
        rule: FillRule::Winding,
        path: PathBuilder::from_rect(all),
        fill: Some(Fill::Solid(look.paper)),
        stroke: None,
    };
    drawn.items.insert(0, Item::Shape(paper));
    rosoom_render::render_whole(
        &drawn,
        w,
        h,
        Transform::from_row(scale, 0., 0., scale, left, top),
        &rosoom_render::LocalText,
        &|| false,
    )
}

/// A page that can only be viewed, on the dark page. Its shapes follow the same
/// rules as those of the editor. Its pictures and logos keep their real colours;
/// one with dark ink on see-through parts gets a light backing.
pub(crate) fn viewed(page: &Page, look: Dark) -> Page {
    let mut page = page.clone();
    page.background = None;
    let mut painted = Painted::on(look);
    settle(&mut page.items, Transform::identity(), &mut painted);
    // Looking at the pictures must not hold up the window. One that was not
    // looked at in time is backed, which can always be read.
    let end = Instant::now() + Duration::from_millis(150);
    back_pictures(&mut page.items, look, end);
    let mut painted = Painted {
        sides: painted.sides,
        ..Painted::on(look)
    };
    lift(&mut page.items, Transform::identity(), &mut painted);
    page
}

/// White, or so near to it that it is not a colour of its own.
fn is_blank(c: Color) -> bool {
    c[3] > 127 && c[..3].iter().all(|v| *v >= 0xF7)
}

/// The colour that stands in for white, also when it can be seen through.
fn is_panel(c: Color, look: Dark) -> bool {
    c[3] > 127 && c[..3] == look.panel[..3]
}

/// Whether a line of this colour and width is drawn.
fn is_drawn(s: &Stroke) -> bool {
    s.width > 0. && s.color[3] > 0
}

/// What `dark_page` does for the editor, for shapes that are already paths:
/// white ones on the page take the colour of a panel, plain lines that of its
/// border, and a shape that is hard to see gets an edge. White on a shape with a
/// colour of its own belongs to that shape. A logo is not such a path.
fn settle(items: &mut [Item], t: Transform, painted: &mut Painted) {
    let look = painted.look;
    // Whether the body of the shape that is drawn now took the panel's colour.
    // Its other sides are darker or lighter tones of the same colour.
    let mut body = false;
    for i in 0..items.len() {
        let (item, after) = items[i..].split_first_mut().expect("in the list");
        match item {
            Item::Shape(s) => {
                let place = shape_place(s, t);
                let blank = match &s.fill {
                    Some(Fill::Solid(c)) => is_blank(*c),
                    Some(Fill::Linear { stops, .. } | Fill::Radial { stops, .. }) => {
                        stops.iter().all(|(_, c)| is_blank(*c))
                    }
                    Some(Fill::Hatch {
                        foreground,
                        background,
                        ..
                    }) => is_blank(*foreground) && is_blank(*background),
                    _ => false,
                };
                let under = painted.under(corner(place)).or_else(|| {
                    // It begins on another shape and lies on the page.
                    let middle = blank.then(|| painted.under(place.center()));
                    middle.flatten()
                });
                if s.role == PresetPathFill::Normal && s.fill.is_some() {
                    body = blank && under.is_some();
                }
                let side = if body { side_of_panel(s, look) } else { None };
                if side.is_none() && s.role != PresetPathFill::Normal && s.fill.is_some() {
                    body = false;
                }
                let mut own = None;
                match &mut s.fill {
                    Some(Fill::Solid(c)) if side.is_some() => *c = side.unwrap_or(*c),
                    Some(Fill::Solid(c)) if blank => {
                        if under.is_some() {
                            *c = [look.panel[0], look.panel[1], look.panel[2], c[3]];
                        }
                    }
                    Some(Fill::Solid(c)) if c[3] > 127 => own = Some(*c),
                    Some(_) if blank && under.is_some() => {
                        s.fill = Some(Fill::Solid(look.panel));
                    }
                    // White paper with lines on it: the paper is the panel, and
                    // the lines are as clear as its border.
                    Some(Fill::Hatch {
                        foreground,
                        background,
                        ..
                    }) if under.is_some() && (is_blank(*background) || background[3] < 128) => {
                        let mut paper = under.unwrap_or(look.paper);
                        if is_blank(*background) {
                            let [r, g, b, _] = look.panel;
                            *background = [r, g, b, background[3]];
                            paper = over(*background, paper);
                        }
                        let tone = if neutral(*foreground) {
                            let [r, g, b, _] = look.border;
                            [r, g, b, foreground[3]]
                        } else {
                            *foreground
                        };
                        *foreground = readable_color(tone, paper, LINE_RATIO, look.border);
                    }
                    Some(fill @ Fill::Hatch { .. }) => {
                        own = average(fill).filter(|c| c[3] > 127);
                    }
                    _ => {}
                }
                if let Some(under) = under {
                    match own {
                        Some(fill) => show_faint(s, fill, after, (place, t), under, look),
                        None => {
                            if let Some(stroke) = &mut s.stroke
                                && neutral(stroke.color)
                            {
                                stroke.color = look.border;
                            }
                        }
                    }
                }
                painted.sides.extend(side.map(|c| side_key(place, c)));
                painted.add_shape(s, place, t);
            }
            Item::Group {
                transform, items, ..
            } => settle(items, t.pre_concat(*transform), painted),
            Item::Shadow(items) => {
                if let Some(place) = shadow_place(items, t)
                    && painted.under(place).is_some()
                {
                    deepen(items);
                }
            }
            Item::Svg(_) | Item::Placeholder { .. } => painted.add_artwork(item, t),
            Item::Connector { .. } | Item::Text(_) => {}
        }
    }
}

/// The middle of a shadow.
fn shadow_place(items: &[Item], t: Transform) -> Option<(f32, f32)> {
    items.iter().find_map(|item| match item {
        Item::Shape(s) => Some(shape_place(s, t).center()),
        Item::Connector { points, .. } => points.first().map(|p| moved(*p, t)),
        Item::Group {
            transform, items, ..
        } => shadow_place(items, t.pre_concat(*transform)),
        _ => None,
    })
}

/// A shadow on the dark page is darker than the page, whatever color it has on
/// white paper. Its hue stays.
fn deepen(items: &mut [Item]) {
    let deep = |[r, g, b, a]: Color| [r / 8, g / 8, b / 8, a];
    for item in items {
        match item {
            Item::Shape(s) => {
                if let Some(Fill::Solid(c)) = &mut s.fill {
                    *c = deep(*c);
                }
                if let Some(stroke) = &mut s.stroke {
                    stroke.color = deep(stroke.color);
                }
            }
            Item::Connector { stroke, .. } => {
                stroke.color = deep(stroke.color);
                let [r, g, b, _] = stroke.color;
                stroke.paper = [[r, g, b]; 2];
            }
            Item::Group { items, .. } => deepen(items),
            _ => {}
        }
    }
}

/// The colour of a darker or lighter side of a white shape, once its body has the
/// panel's colour. None for a side in a colour of its own.
fn side_of_panel(s: &Shape, look: Dark) -> Option<Color> {
    let Some(Fill::Solid(old)) = s.fill else {
        return None;
    };
    let [r, g, b, _] = old;
    if r.max(g).max(b) - r.min(g).min(b) > 8 {
        return None;
    }
    let [r, g, b, _] = look.panel;
    let light = |by: u8| over([255, 255, 255, by], look.panel);
    let [r, g, b] = match s.role {
        // White became this tone, so the panel does as well.
        PresetPathFill::Darken | PresetPathFill::DarkenLess => {
            let part = |at: usize, v: u8| (u16::from(v) * u16::from(old[at]) / 255) as u8;
            [part(0, r), part(1, g), part(2, b)]
        }
        PresetPathFill::Lighten => [light(102)[0], light(102)[1], light(102)[2]],
        PresetPathFill::LightenLess => [light(51)[0], light(51)[1], light(51)[2]],
        _ => return None,
    };
    Some([r, g, b, old[3]])
}

/// Give a shape an edge that can be seen when its fill and its line cannot, or
/// a lighter tone when it is thin. Its line can be one of the next items.
fn show_faint(
    s: &mut Shape,
    fill: Color,
    after: &mut [Item],
    (place, t): (Box2, Transform),
    under: Color,
    look: Dark,
) {
    let faint = |c: Color| contrast(over(c, under), under) < LINE_RATIO;
    if !faint(fill) {
        return;
    }
    let has_line = s.stroke.as_ref().is_some_and(is_drawn);
    let outline = after.iter_mut().take(2).filter(|_| !has_line);
    let outline = outline
        .filter_map(|item| match item {
            Item::Shape(next) if next.fill.is_none() && same_place(shape_place(next, t), place) => {
                next.stroke.as_mut()
            }
            _ => None,
        })
        .find(|stroke| is_drawn(stroke));
    let line = outline
        .as_deref()
        .or(s.stroke.as_ref().filter(|_| has_line))
        .map(|stroke| stroke.color);
    if line.is_some_and(|c| !faint(c)) {
        return;
    }
    let lighter = |c| readable_color(c, under, LINE_RATIO, look.ink);
    if is_thin(place) {
        s.fill = Some(Fill::Solid(lighter(fill)));
    }
    let tone = line.filter(|c| !neutral(*c)).unwrap_or(fill);
    let edge = if neutral(tone) {
        look.border
    } else {
        lighter(tone)
    };
    if let Some(stroke) = outline {
        stroke.color = edge;
    } else if let Some(stroke) = s.stroke.as_mut().filter(|_| has_line) {
        stroke.color = edge;
    } else if !is_thin(place) {
        s.stroke = Some(Stroke {
            color: edge,
            width: 1.,
            ..Default::default()
        });
    }
}

fn same_place(a: Box2, b: Box2) -> bool {
    let near = |a: f32, b: f32| (a - b).abs() < 0.5;
    near(a.x, b.x) && near(a.y, b.y) && near(a.w, b.w) && near(a.h, b.h)
}

fn back_pictures(items: &mut [Item], look: Dark, end: Instant) {
    for item in items {
        let path = match item {
            Item::Group { items, .. } => {
                back_pictures(items, look, end);
                continue;
            }
            Item::Svg(tree) => {
                let size = tree.size();
                let area = Rect::from_xywh(0., 0., size.width(), size.height());
                area.map(PathBuilder::from_rect)
            }
            Item::Shape(s) if matches!(s.fill, Some(Fill::Image { .. } | Fill::Photo(_))) => {
                Some(s.path.clone())
            }
            _ => continue,
        };
        let Some(path) = path.filter(|path| has_dark_ink(item, path, look, end)) else {
            continue;
        };
        let backing = Item::Shape(Shape {
            role: PresetPathFill::Normal,
            rule: FillRule::Winding,
            path,
            fill: Some(Fill::Solid([255; 4])),
            stroke: None,
        });
        let picture = std::mem::replace(item, backing.clone());
        *item = Item::Group {
            opacity: 1.,
            transform: Transform::identity(),
            clip: None,
            items: vec![backing, picture],
        };
    }
}

/// Whether a picture has ink that is lost on the dark page: dark, and next to
/// a part that shows the page. Judged on a small copy.
fn has_dark_ink(picture: &Item, area: &Path, look: Dark, end: Instant) -> bool {
    let b = area.bounds();
    if b.width() <= 0. || b.height() <= 0. {
        return false;
    }
    let scale = 96. / b.width().max(b.height());
    let width = (b.width() * scale).ceil().max(1.) as usize;
    let height = (b.height() * scale).ceil().max(1.) as usize;
    let mut page = Page::new("", b.width(), b.height());
    page.items.push(picture.clone());
    let small = rosoom_render::render_surface(
        &page,
        width as u32,
        height as u32,
        Transform::from_row(scale, 0., 0., scale, -b.x() * scale, -b.y() * scale),
        &rosoom_render::LocalText,
        &|| Instant::now() >= end,
        true,
    );
    let Ok(small) = small else { return true };
    let pixels = small.pixmap.pixels();
    let open = |x: usize, y: usize| pixels[y * width + x].alpha() < 200;
    let mut lost = 0;
    for y in 0..height {
        for x in 0..width {
            let c = pixels[y * width + x].demultiply();
            // Thin lines are faint in the small copy, but keep their colour.
            lost += usize::from(
                c.alpha() >= 24
                    && look.is_faint([c.red(), c.green(), c.blue(), 255])
                    && (open(x, y)
                        || (x > 0 && open(x - 1, y))
                        || (x + 1 < width && open(x + 1, y))
                        || (y > 0 && open(x, y - 1))
                        || (y + 1 < height && open(x, y + 1))),
            );
        }
    }
    lost > 2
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

fn shape_place(s: &Shape, t: Transform) -> Box2 {
    let b = s.path.bounds();
    placed(Box2::new(b.x(), b.y(), b.width(), b.height()), t)
}

fn moved((x, y): (f32, f32), t: Transform) -> (f32, f32) {
    (t.sx * x + t.kx * y + t.tx, t.ky * x + t.sy * y + t.ty)
}

/// The middle of each line of a text.
fn line_places(text: &TextBox, t: Transform) -> Vec<(f32, f32)> {
    let lines = text.shaped_lines().unwrap_or_default();
    let sizes = text.line_sizes(&lines);
    let mut baseline = text.first_baseline(&sizes);
    let place = |(at, line): (usize, &rosoom_render::Line)| {
        if at > 0 {
            baseline += sizes[at] * 1.3;
        }
        let left = text.left_at(line.range.start, line.width);
        moved((left + line.width / 2., baseline - sizes[at] * 0.3), t)
    };
    lines.iter().enumerate().map(place).collect()
}

/// Whether letters need the same there: the page, and the white shapes on it
/// that are shown dark, both ask for light ones. A light tint on the page does
/// not, as black can be read on it.
fn is_like(a: Seen, b: Seen) -> bool {
    let light_only = |under| contrast([0, 0, 0, 255], under) < TEXT_RATIO;
    match (a, b) {
        (Seen::Page(a), Seen::Page(b)) => a == b || light_only(a) && light_only(b),
        _ => a == b,
    }
}

/// What most lines of a text lie on. Its box can reach over other shapes, or
/// out of the shape that the text is in.
fn ground(text: &TextBox, t: Transform, painted: &Painted) -> Seen {
    let look = painted.look;
    let room = text.content_box();
    let (x, y) = room.center();
    let middle = painted.seen(moved((x, y), t));
    // Most labels are one line there. Letters are not measured for them.
    if text.is_short_line() {
        return middle;
    }
    // Quick, as most boxes lie on one color.
    let mut ends = [room.y + 1., room.y + room.h - 1.].into_iter();
    if ends.all(|y| painted.seen(moved((x, y), t)) == middle) {
        return middle;
    }
    let mut all: Vec<(Seen, usize)> = vec![(middle, 0)];
    for place in line_places(text, t) {
        let seen = painted.seen(place);
        match all.iter_mut().find(|(known, _)| is_like(*known, seen)) {
            Some((known, count)) => {
                // The lightest of them is the hardest for light letters. The
                // middle alone is no line.
                if let (Seen::Page(a), Seen::Page(b)) = (*known, seen)
                    && (*count == 0 || contrast(look.ink, b) < contrast(look.ink, a))
                {
                    *known = seen;
                }
                *count += 1;
            }
            None => all.push((seen, 1)),
        }
    }
    // The first of those with as many lines.
    let most = all.iter().rev().max_by_key(|(_, count)| *count);
    most.map_or(middle, |(seen, _)| *seen)
}

fn lift(items: &mut [Item], t: Transform, painted: &mut Painted) {
    let look = painted.look;
    for item in items {
        match item {
            Item::Shape(s) => {
                let place = shape_place(s, t);
                let faint = match &s.fill {
                    None => true,
                    Some(Fill::Solid(c)) => c[3] < 128 || is_panel(*c, look) || look.is_faint(*c),
                    Some(Fill::Hatch { background, .. }) => {
                        background[3] < 128 || is_panel(*background, look)
                    }
                    Some(_) => false,
                };
                // A dark shape is seen by its edge, so that is lifted too.
                if let Some(stroke) = &mut s.stroke
                    && faint
                    && let Some(under) = painted
                        .under(corner(place))
                        // The title of a lane has a color, the rest is the page.
                        // So is what a white shape lies on that begins on another.
                        .or_else(|| match s.fill {
                            None => painted.under((place.x + place.w - 1., place.y + place.h - 1.)),
                            Some(Fill::Solid(c)) if is_panel(c, look) => {
                                painted.under(place.center())
                            }
                            _ => None,
                        })
                {
                    stroke.color = readable_color(stroke.color, under, LINE_RATIO, look.ink);
                }
                painted.add_shape(s, place, t);
            }
            Item::Connector { points, stroke } => {
                let dim = look.is_faint(stroke.color);
                // The panel is lighter than the page, so harder for a line.
                let on_panel = over(stroke.color, look.panel);
                let clear = !painted.tinted
                    && !(painted.pale && stroke.color == look.ink)
                    && contrast(on_panel, look.panel) >= LINE_RATIO;
                if !clear {
                    let grounds = grounds(points, t, |places| painted.nine(places));
                    stroke.color = line_color(stroke.color, &grounds, look, &mut painted.tones);
                }
                // A ring is filled like a white shape: dark where it lies on
                // the page, and white on a shape while its outline shows there.
                if rosoom_core::arrow::has_blank(stroke)
                    && let Ok(built) = rosoom_core::arrow::build_connector(points, stroke)
                {
                    let seen = |on| contrast(over(stroke.color, on), on) >= LINE_RATIO;
                    let (on_white, on_page) = (seen([255; 4]), seen(look.paper));
                    for (ring, paper) in built.head_blanks.iter().zip(&mut stroke.paper) {
                        let Some(b) = ring.as_ref().map(|r| r.bounds()) else {
                            continue;
                        };
                        let middle = ((b.left() + b.right()) / 2., (b.top() + b.bottom()) / 2.);
                        let page = painted.under(moved(middle, t)).is_some();
                        if (page && (on_page || !on_white)) || (dim && !on_white && on_page) {
                            let [r, g, b, _] = look.panel;
                            *paper = [r, g, b];
                        }
                    }
                }
            }
            Item::Text(text) => {
                let seen = ground(text, t, painted);
                let readable = |c: Color| match seen {
                    // The panel is a little lighter than the page, so ask for both.
                    Seen::Page(under) if under == look.paper => {
                        readable_color(c, look.panel, TEXT_RATIO, look.ink)
                    }
                    Seen::Page(under) | Seen::Mixed(under) => {
                        readable_color(c, under, TEXT_RATIO, look.ink)
                    }
                    Seen::Own(shape) => look.ink_on(c, shape),
                    Seen::Blend(_) | Seen::Unknown | Seen::Clear(_) => c,
                };
                text.color = readable(text.color);
                for color in text.runs.iter_mut().filter_map(|r| r.color.as_mut()) {
                    *color = readable(*color);
                }
                if let Some(halo) = &mut text.halo {
                    // The letters may be light now, so their line is dark.
                    let on = |c: u8| contrast(text.color, [c, c, c, 255]);
                    let other = if on(0) > on(255) { 0 } else { 255 };
                    *halo = [other, other, other, halo[3]];
                }
            }
            Item::Group {
                transform, items, ..
            } => lift(items, t.pre_concat(*transform), painted),
            Item::Shadow(_) => {}
            Item::Svg(_) | Item::Placeholder { .. } => painted.add_artwork(item, t),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rosoom_core::{Anchor, edit::DiagramSession};

    fn texts(items: &[Item], out: &mut Vec<(String, Color)>) {
        for item in items {
            match item {
                Item::Text(t) => out.push((t.text.clone(), t.color)),
                Item::Group { items, .. } => texts(items, out),
                _ => {}
            }
        }
    }

    fn looks() -> [Dark; 3] {
        [1, 2, 3].map(Dark::of)
    }

    fn shown(cells: &str, look: Dark) -> Page {
        let file = format!(
            r#"<mxGraphModel pageWidth="900" pageHeight="900"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"#
        );
        let session = DiagramSession::from_drawio(file.as_bytes()).unwrap();
        on_page(&session.pages()[0], look)
    }

    fn on_page(page: &DiagramPage, look: Dark) -> Page {
        let mut page = dark_page(page, look).lower().unwrap();
        readable(&mut page, look);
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
    fn a_shape_drawn_alone_has_letters_for_what_it_lies_on() {
        let text = "text;html=1;";
        let cells = cell("sheet", "fillColor=#DAE8FC;", 0, 0, 300, 200)
            + &cell("on it", text, 40, 40, 100, 30)
            + &cell("beside", text, 400, 40, 100, 30);
        let file = format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"#
        );
        let session = DiagramSession::from_drawio(file.as_bytes()).unwrap();
        let source = &session.pages()[0];
        for look in looks() {
            let whole = on_page(source, look);
            for name in ["on it", "beside"] {
                let id = source.nodes.iter().find(|n| n.label == name).unwrap().id;
                let part = dark_page(source, look).fragment(&[id], None).unwrap();
                let mut part = part.lower().unwrap();
                readable_on(&mut part, Some(whole.clone()), look);
                assert_eq!(text_color(&part, name), text_color(&whole, name), "{name}");
            }
            assert_ne!(text_color(&whole, "on it"), text_color(&whole, "beside"));
        }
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
            let plain =
                format!("rounded=0;html=1;fillColor=#FFFFFF;strokeColor={c};fontColor={c};");
            cells += &cell(&format!("s{i}"), &plain, 700, y, 100, 60);
            let empty = format!("rounded=0;html=1;fillColor=none;strokeColor={c};");
            cells += &cell(&format!("n{i}"), &empty, 820, y, 60, 60);
            let route = format!("html=1;endArrow=block;strokeColor={c};fontColor={c};");
            cells += &line(&format!("e{i}"), &route, y + 50);
        }
        for look in looks() {
            let page = shown(&cells, look);
            let mut all = vec![];
            texts(&page.items, &mut all);
            assert_eq!(all.len(), 4 * colors.len());
            for (name, c) in all {
                let seen = contrast(over(c, look.paper), look.paper);
                assert!(seen >= 4.5, "{name} {c:?}");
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
                assert!(!look.is_faint(stroke.color), "{:?} {look:?}", stroke.color);
            }
            assert!(lines >= 3 * colors.len());
        }
    }

    #[test]
    fn a_name_below_a_colored_head_can_be_read_on_the_dark_page() {
        let look = Dark::of(1);
        let cells = cell(
            "Order entity",
            "shape=umlLifeline;participant=umlEntity;perimeter=lifelinePerimeter;whiteSpace=wrap;html=1;verticalAlign=top;spacingTop=40;fillColor=#FFF2CC;strokeColor=#D6B656;fontColor=#000000;",
            100,
            40,
            40,
            300,
        );
        let c = text_color(&shown(&cells, look), "Order entity");
        assert!(contrast(over(c, look.paper), look.paper) >= 4.5, "{c:?}");
    }

    #[test]
    fn a_class_box_can_be_read_on_the_dark_page() {
        let label = "&lt;p style=&quot;text-align:center&quot;&gt;Order&lt;/p&gt;&lt;hr&gt;&lt;p&gt;+ id&lt;/p&gt;";
        let page = Dark::of(1);
        let look = |fill: &str| {
            let id = "class";
            let cell = cell(
                id,
                &format!(
                    "verticalAlign=top;align=left;overflow=fill;html=1;whiteSpace=wrap;fontColor=#000000;{fill}"
                ),
                100,
                40,
                160,
                90,
            );
            let cell = cell.replace(r#"value="class""#, &format!(r#"value="{label}""#));
            shown(&cell, page)
        };
        let plain = look("");
        for name in ["Order", "+ id"] {
            let c = text_color(&plain, name);
            let seen = contrast(over(c, page.paper), page.paper);
            assert!(seen >= 4.5, "{name} {c:?}");
        }
        let sand = [0xFF, 0xF2, 0xCC, 255];
        let colored = look("fillColor=#FFF2CC;strokeColor=#D6B656;");
        for name in ["Order", "+ id"] {
            assert!(contrast(text_color(&colored, name), sand) >= 4.5, "{name}");
        }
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
            Dark::of(1),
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
        dark_page(&session.pages()[0], Dark::of(1));
        assert_eq!(before.nodes, session.pages()[0].nodes);
    }

    #[test]
    fn a_place_is_judged_by_what_was_painted_last() {
        let look = Dark::of(1);
        let mut painted = Painted::on(look);
        assert_eq!(painted.under((10., 10.)), Some(look.paper));
        painted.add(Box2::new(-50., -50., 9000., 9000.), Seen::Unknown);
        assert_eq!(painted.under((10., 10.)), None);
        painted.add(Box2::new(0., 0., 300., 300.), Seen::Page(look.panel));
        assert_eq!(painted.under((250., 10.)), Some(look.panel));
        assert_eq!(painted.under((400., 10.)), None);
        assert_eq!(painted.under((-60., 10.)), Some(look.paper));
        painted.add(Box2::new(-50., -50., 9000., 9000.), Seen::Own([9; 4]));
        assert_eq!(painted.under((250., 10.)), None);
        assert_eq!(painted.seen((250., 10.)), Seen::Own([9; 4]));
    }

    #[test]
    fn a_viewed_picture_keeps_its_colours_and_is_backed_only_for_dark_ink() {
        let svg = |body: &str| {
            let text = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">{body}</svg>"#
            );
            let tree = rosoom_core::usvg::Tree::from_str(&text, &Default::default()).unwrap();
            Item::Svg(SvgTree(std::sync::Arc::new(tree)))
        };
        let image = |rgba: [u8; 4]| {
            let mut all = vec![0; 40 * 20 * 4];
            for i in 0..40 * 5 {
                all[i * 4..][..4].copy_from_slice(&rgba);
            }
            Item::Shape(Shape {
                role: PresetPathFill::Normal,
                rule: FillRule::Winding,
                path: PathBuilder::from_rect(Rect::from_xywh(10., 10., 40., 20.).unwrap()),
                fill: Some(Fill::Image {
                    width: 40,
                    height: 20,
                    rgba: all.into(),
                    repeat: false,
                }),
                stroke: None,
            })
        };
        for (name, picture, backed) in [
            (
                "thin black line",
                svg(r##"<path d="M10 50H190" stroke="#000" fill="none"/>"##),
                true,
            ),
            (
                "bright line",
                svg(r##"<path d="M10 50H190" stroke="#22d3ee" fill="none"/>"##),
                false,
            ),
            (
                "black on its own white",
                svg(
                    r##"<path d="M0 0H200V100H0Z" fill="#fff"/><path d="M10 50H190" stroke="#000"/>"##,
                ),
                false,
            ),
            (
                "dark photo",
                svg(r##"<path d="M0 0H200V100H0Z" fill="#101010"/>"##),
                false,
            ),
            ("dark pixels", image([0, 0, 0, 255]), true),
            ("bright pixels", image([255, 200, 0, 255]), false),
        ] {
            let mut page = Page::new("p", 200., 100.);
            page.background = Some([255; 4]);
            page.items.push(picture.clone());
            let dark = viewed(&page, Dark::of(1));
            assert_eq!(dark.background, None);
            match &dark.items[0] {
                Item::Group { items, .. } => {
                    assert!(backed, "{name} needs no backing");
                    assert!(
                        matches!(&items[0], Item::Shape(s) if s.fill == Some(Fill::Solid([255; 4])))
                    );
                    assert!(items[1] == picture, "{name} keeps its colours");
                }
                kept => {
                    assert!(!backed, "{name} needs a backing");
                    assert!(*kept == picture, "{name} keeps its colours");
                }
            }
        }
    }

    /// The color of the largest outline on the page.
    fn outline(items: &[Item], best: &mut (f32, Option<Color>)) {
        for item in items {
            match item {
                Item::Shape(s) => {
                    let b = s.path.bounds();
                    let size = b.width() * b.height();
                    if let Some(stroke) = &s.stroke
                        && size > best.0
                    {
                        *best = (size, Some(stroke.color));
                    }
                }
                Item::Group { items, .. } => outline(items, best),
                _ => {}
            }
        }
    }

    #[test]
    fn a_dark_table_or_lane_has_an_edge_that_can_be_seen() {
        for look in looks() {
            for shape in ["swimlane", "shape=table"] {
                for colors in [
                    "fillColor=#222831;swimlaneFillColor=#222831;",
                    "fillColor=#DAE8FC;swimlaneFillColor=#222831;",
                    "fillColor=#222831;swimlaneFillColor=#DAE8FC;",
                    "fillColor=#222831;",
                ] {
                    for line in ["#30363D", "#4B596C", "none"] {
                        let style = format!("{shape};startSize=30;{colors}strokeColor={line};");
                        let page = shown(&cell("t", &style, 0, 0, 300, 200), look);
                        let mut found = (0., None);
                        outline(&page.items, &mut found);
                        let line = found.1.expect(&style);
                        assert!(
                            contrast(over(line, look.paper), look.paper) >= LINE_RATIO,
                            "{style} {line:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn text_in_the_body_of_a_lane_is_on_the_page() {
        for look in looks() {
            for (body, lit) in [("", true), ("swimlaneFillColor=#FFF2CC;", false)] {
                let lane = format!("swimlane;startSize=30;fillColor=#FFF2CC;{body}");
                let cells = cell("lane", &lane, 0, 0, 300, 200)
                    + &cell("in", "text;fontColor=#000000;", 50, 100, 80, 30);
                let page = shown(&cells, look);
                let read = |text: &str, on: Color| contrast(text_color(&page, text), on);
                assert!(read("lane", [255, 242, 204, 255]) >= TEXT_RATIO);
                let under = if lit {
                    look.paper
                } else {
                    [255, 242, 204, 255]
                };
                assert!(read("in", under) >= TEXT_RATIO, "{body}");
            }
        }
    }

    #[test]
    fn the_ring_of_a_line_is_filled_like_a_white_shape() {
        let ring = "endArrow=ERzeroToMany;strokeColor=#0000FF;";
        let light = "html=1;fillColor=#FFF2CC;strokeColor=none;";
        let cells = cell("box", light, 0, 200, 600, 100) + &line("on", ring, 250);
        // One line ends on the shape, and begins on the page.
        let both = format!(
            r#"<mxCell id="both" style="startArrow=ERzeroToOne;{ring}" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="300" y="100" as="sourcePoint"/><mxPoint x="300" y="260" as="targetPoint"/></mxGeometry></mxCell>"#
        );
        let cells = cells + &line("off", ring, 50) + &both;
        for look in looks() {
            let page = shown(&cells, look);
            let rings: Vec<[[u8; 3]; 2]> = page
                .items
                .iter()
                .filter_map(|i| match i {
                    Item::Connector { stroke, .. } => Some(stroke.paper),
                    _ => None,
                })
                .collect();
            let (white, dark) = ([255; 3], [look.panel[0], look.panel[1], look.panel[2]]);
            assert_eq!(rings, [[white, white], [white, dark], [dark, white]]);
        }
    }

    #[test]
    fn preview_keeps_deliberately_translucent_ink() {
        for look in looks() {
            let c = [0, 0, 0, 64];
            assert_eq!(readable_color(c, look.paper, TEXT_RATIO, look.ink), c);
            assert_eq!(
                line_color(
                    c,
                    &[(Seen::Page(look.paper), 1.)],
                    look,
                    &mut HashMap::new()
                ),
                c
            );
        }
    }

    #[test]
    fn every_colour_can_be_lifted() {
        for v in 0..64u8 {
            let c = [(v & 3) * 85, (v >> 2 & 3) * 85, (v >> 4) * 85, 255];
            for look in looks() {
                // The last one is a white tint, on which only dark ink can be read.
                let tint = over([255, 255, 255, 127], look.paper);
                for (under, ratio) in [
                    (look.paper, LINE_RATIO),
                    (look.panel, TEXT_RATIO),
                    (tint, TEXT_RATIO),
                ] {
                    let lifted = readable_color(c, under, ratio, look.ink);
                    assert!(contrast(lifted, under) >= ratio, "{c:?} on {under:?}");
                }
            }
        }
        for look in looks() {
            assert!(contrast(look.border, look.panel) >= LINE_RATIO);
            assert!(contrast(look.quiet, look.panel) >= TEXT_RATIO);
            assert!(contrast(rosoom_core::cloud::DARK_SIGN_INK, look.paper) >= LINE_RATIO);
        }
    }

    #[test]
    fn the_page_has_the_color_chosen_in_settings() {
        for (number, look) in (1..).zip(looks()) {
            let theme = paper::theme(number).unwrap();
            assert_eq!(look.paper[..3], theme.page);
            assert_eq!(look.ink[..3], theme.text);
        }
        assert_eq!(Dark::of(0), Dark::of(1));
    }

    #[test]
    fn a_dark_shape_keeps_its_color_and_gets_an_edge_that_can_be_seen() {
        let navy = |id: &str, line: &str, x| {
            let style = format!("rounded=0;html=1;fillColor=#1A237E;strokeColor={line};");
            cell(id, &style, x, 20, 100, 60)
        };
        let cells = [
            navy("same", "#1A237E", 20),
            navy("none", "none", 140),
            navy("black", "#000000", 260),
            cell(
                "sand",
                "rounded=0;html=1;fillColor=#FFF2CC;",
                400,
                0,
                200,
                100,
            ),
            navy("on sand", "#1A237E", 420),
        ]
        .concat();
        // Boxes that touch lie beside each other, not on each other.
        let stack = [0, 60, 120].map(|y| {
            let style = "rounded=0;html=1;fillColor=#1A237E;strokeColor=none;";
            cell(&format!("stack {y}"), style, 20, 300 + y, 100, 60)
        });
        let cells = cells + &stack.concat();
        for look in looks() {
            let page = shown(&cells, look);
            let own = [0x1A, 0x23, 0x7E, 255];
            let edges: Vec<_> = page
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Shape(s) if s.fill == Some(Fill::Solid(own)) => Some(&s.stroke),
                    _ => None,
                })
                .collect();
            assert_eq!(edges.len(), 7);
            for edge in edges[..3].iter().chain(&edges[4..]) {
                let edge = edge.as_ref().expect("an edge");
                assert!(edge.width > 0. && !look.is_faint(edge.color), "{edge:?}");
            }
            assert_eq!(edges[3].as_ref().unwrap().color, own);
        }
    }

    #[test]
    fn a_thin_shape_is_drawn_in_a_lighter_tone() {
        let bar = |id: &str, x, y, w, h| {
            let style = "rounded=0;html=1;fillColor=#1A237E;strokeColor=none;fontColor=#1A237E;";
            cell(id, style, x, y, w, h)
        };
        let white = cell("white", "rounded=0;html=1;", 0, 200, 300, 100);
        let sand = cell(
            "sand",
            "rounded=0;html=1;fillColor=#FFF2CC;",
            400,
            200,
            300,
            100,
        );
        let cells = [
            bar("divider", 0, 20, 600, 6),
            bar("begins on it", 0, 20, 6, 30),
            bar("accent", 0, 60, 6, 64),
            white,
            bar("on white", 0, 200, 300, 6),
            sand,
            bar("on sand", 400, 200, 300, 6),
        ]
        .concat();
        let formatted = "&lt;font color=&quot;#1A237E&quot;&gt;accent&lt;/font&gt;";
        let cells = cells.replace(r#"value="accent""#, &format!(r#"value="{formatted}""#));
        let own = [0x1A, 0x23, 0x7E, 255];
        for look in looks() {
            let page = shown(&cells, look);
            let bars: Vec<_> = page
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Shape(s)
                        if s.path.bounds().width().min(s.path.bounds().height()) < 8. =>
                    {
                        assert!(s.stroke.is_none(), "a thin shape has no edge");
                        match s.fill {
                            Some(Fill::Solid(c)) => Some(c),
                            _ => None,
                        }
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(bars.len(), 5);
            let under = [look.paper, look.paper, look.paper, look.panel];
            for (bar, under) in bars.iter().zip(under) {
                assert!(contrast(*bar, under) >= LINE_RATIO, "{bar:?}");
                assert!(bar[2] > bar[1] && bar[1] > bar[0], "still blue: {bar:?}");
            }
            assert_eq!(bars[4], own, "it was made for the sand");
            let text = page.items.iter().find_map(|item| match item {
                Item::Text(t) if t.text == "accent" => Some(t),
                _ => None,
            });
            let text = text.expect("the label");
            let runs = text.runs.iter().filter_map(|r| r.color);
            for c in runs.chain([text.color]) {
                assert!(contrast(c, look.paper) >= TEXT_RATIO, "{c:?}");
            }
        }
    }

    #[test]
    fn a_label_on_a_light_container_can_be_read_when_its_line_leaves_it() {
        let sand = [0xFF, 0xF2, 0xCC, 255];
        let cells = [
            cell("box", "rounded=0;html=1;fillColor=#FFF2CC;", 0, 0, 300, 200),
            line("order", "html=1;endArrow=block;", 100),
        ]
        .concat();
        for look in looks() {
            let c = text_color(&shown(&cells, look), "order");
            assert!(contrast(over(c, sand), sand) >= 4.5, "{c:?}");
        }
    }

    #[test]
    fn a_colored_line_can_be_seen_on_a_white_shape() {
        for look in looks() {
            // The first gray that is clear on the page, but not on the panel.
            let gray = (0..=255u8)
                .map(|v| [v, v, v, 255])
                .find(|c| contrast(*c, look.paper) >= LINE_RATIO && c[0] > look.paper[0])
                .unwrap();
            assert!(contrast(gray, look.panel) < LINE_RATIO);
            let hex = format!("#{:02X}{:02X}{:02X}", gray[0], gray[1], gray[2]);
            let cells = [
                cell("box", "rounded=0;html=1;", 0, 0, 500, 200),
                line("way", &format!("html=1;strokeColor={hex};"), 100),
            ]
            .concat();
            let page = shown(&cells, look);
            let seen = page.items.iter().find_map(|item| match item {
                Item::Connector { stroke, .. } => Some(stroke.color),
                _ => None,
            });
            let seen = seen.expect("the line");
            assert!(contrast(seen, look.panel) >= LINE_RATIO, "{seen:?}");
        }
    }

    #[test]
    fn text_in_a_see_through_shape_is_read_on_the_mixed_color() {
        for (fill, color) in [
            ("#1A237E", [0x1A, 0x23, 0x7E]),
            ("#FFF2CC", [0xFF, 0xF2, 0xCC]),
        ] {
            for ink in ["#000000", "#FFFFFF", "#1A237E"] {
                let style = format!(
                    "rounded=0;html=1;fillColor={fill};fillOpacity=60;strokeColor=none;fontColor={ink};"
                );
                let cells = cell("mixed", &style, 20, 20, 200, 100);
                for look in looks() {
                    let under = over([color[0], color[1], color[2], 153], look.paper);
                    let c = text_color(&shown(&cells, look), "mixed");
                    assert!(contrast(c, under) >= 4.5, "{ink} on {fill}: {c:?}");
                }
            }
        }
    }

    #[test]
    fn a_small_picture_has_the_colors_of_the_page() {
        let file = format!(
            r#"<mxGraphModel pageWidth="900" pageHeight="900"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{}</root></mxGraphModel>"#,
            cell(
                "divider",
                "rounded=0;html=1;fillColor=#1A237E;strokeColor=none;",
                100,
                100,
                300,
                4,
            )
        );
        let session = DiagramSession::from_drawio(file.as_bytes()).unwrap();
        for look in looks() {
            let small = picture(&session.pages()[0], look, 320, 180).unwrap();
            let has = |c: Color| {
                let mut all = small.pixels().iter();
                all.any(|p| [p.red(), p.green(), p.blue(), p.alpha()] == c)
            };
            let corner = small.pixels()[0];
            assert_eq!(
                [corner.red(), corner.green(), corner.blue()],
                look.paper[..3]
            );
            let lighter = readable_color([0x1A, 0x23, 0x7E, 255], look.paper, LINE_RATIO, look.ink);
            assert!(has(lighter), "the divider is lighter here too");
        }
    }

    /// What cannot be seen well enough on a page. Text on a shape with a colour
    /// of its own counts, text on a picture or a gradient does not.
    #[derive(Default)]
    struct Judge {
        under: Vec<(Box2, Seen)>,
        texts: usize,
        lines: usize,
        faults: Vec<String>,
        /// Texts as the file has them. On a shape with a colour of its own,
        /// both stay as they were chosen.
        file: Vec<(String, Color)>,
        /// The colours of the lines in the file, in their order, and how many
        /// of them were read. Lines are black where there is no file.
        file_lines: Vec<Color>,
        read_lines: usize,
    }

    /// What the judge sees through a color. It does not use the code it judges.
    fn mix(top: Color, under: Color) -> Color {
        let a = f64::from(top[3]) / 255.;
        let one = |i: usize| f64::from(top[i]) * a + f64::from(under[i]) * (1. - a);
        [0, 1, 2, 3].map(|i| if i < 3 { one(i).round() as u8 } else { 255 })
    }

    impl Judge {
        fn seen_at(&self, (x, y): (f32, f32), look: Dark) -> Seen {
            let mut seen = Seen::Page(look.paper);
            for (b, top) in &self.under {
                let inside = x >= b.x && x <= b.x + b.w && y >= b.y && y <= b.y + b.h;
                if !inside {
                    continue;
                }
                let Seen::Clear(c) = *top else {
                    seen = *top;
                    continue;
                };
                let white = c[..3] == look.panel[..3] && c[3] > 127;
                seen = match seen {
                    Seen::Page(u) | Seen::Own(u) | Seen::Mixed(u) | Seen::Blend(u) if white => {
                        Seen::Page(mix(c, u))
                    }
                    _ if white => Seen::Page(mix(c, look.paper)),
                    Seen::Page(u) if c[3] < 128 => Seen::Page(mix(c, u)),
                    Seen::Page(u) | Seen::Mixed(u) => Seen::Mixed(mix(c, u)),
                    Seen::Own(u) => Seen::Own(mix(c, u)),
                    Seen::Blend(u) => Seen::Blend(mix(c, u)),
                    other => other,
                };
            }
            seen
        }

        /// What most lines of a text lie on, how many these are, and the color
        /// under every line that has one.
        fn under_text(
            &self,
            text: &TextBox,
            t: Transform,
            look: Dark,
        ) -> (Seen, usize, Vec<Color>) {
            let mut places = line_places(text, t);
            places.insert(0, moved(text.content_box().center(), t));
            let seen: Vec<_> = places.iter().map(|p| self.seen_at(*p, look)).collect();
            let lines = |at: &usize| seen[1..].iter().filter(|s| **s == seen[*at]).count();
            let most = (0..places.len()).rev().max_by_key(lines).unwrap_or(0);
            let colors = seen[1..].iter().filter_map(|s| match s {
                Seen::Page(c) | Seen::Own(c) | Seen::Mixed(c) => Some(*c),
                _ => None,
            });
            (seen[most], lines(&most), colors.collect())
        }

        fn file_fill(&mut self, place: Box2, fill: &Fill, look: Dark) {
            let seen = match fill {
                Fill::Solid([.., 0]) => return,
                Fill::Solid(c) if *c == look.panel => Seen::Page(*c),
                Fill::Solid(c) if c[3] == 255 => Seen::Own(*c),
                Fill::Solid(c) => Seen::Clear(*c),
                // A white paper with lines on it.
                Fill::Hatch { background, .. } if background[..3] == look.panel[..3] => {
                    average(fill).map_or(Seen::Unknown, |c| Seen::Page(mix(c, look.paper)))
                }
                fill => average(fill).map_or(Seen::Unknown, |c| Seen::Blend(mix(c, look.paper))),
            };
            self.under.push((place, seen));
        }

        /// A line that is hard to see somewhere, although it could be seen.
        fn read_line(&mut self, points: &[(f32, f32)], c: Color, file: Color, look: Dark) {
            let ratio = |c: Color, under: Color| contrast(mix(c, under), under);
            let (mut pages, mut shapes) = (vec![], vec![]);
            for (i, p) in points.windows(2).enumerate() {
                for eighth in 0..=8u8 {
                    let k = f32::from(eighth) / 8.;
                    let x = p[0].0 * (1. - k) + p[1].0 * k;
                    let y = p[0].1 * (1. - k) + p[1].1 * k;
                    let end = i == 0 && eighth == 0 || i + 2 == points.len() && eighth == 8;
                    match self.seen_at((x, y), look) {
                        Seen::Page(under) => pages.push(under),
                        Seen::Own(under) if !end => shapes.push(under),
                        _ => {}
                    }
                }
            }
            self.lines += usize::from(!pages.is_empty());
            for under in &pages {
                if ratio(c, *under) < 3. {
                    self.faults.push(format!("line {c:?} on {under:?}"));
                }
            }
            if c == file {
                return;
            }
            // Some shapes leave no colour that is clear on all of them. A line in
            // a colour of its own gets at most 65% white, or 78% where enough of
            // the colour is left, so grays up to these are as light.
            let hue = |[r, g, b, _]: Color| r.max(g).max(b) - r.min(g).min(b);
            let brightest = match hue(file) {
                _ if neutral(file) => 255,
                0 => 255,
                1..80 => 165u8,
                _ => 200,
            };
            let mut possible = (0..=brightest).map(|v| [v, v, v, 255]).filter(|gray| {
                let mut pages = pages.iter().chain([&look.panel]);
                pages.all(|under| ratio(*gray, *under) >= 3.)
            });
            if brightest == 200 && hue(c) < 16 && possible.clone().next().is_some() {
                self.faults
                    .push(format!("line {c:?} lost the hue of {file:?}"));
            }
            let possible =
                possible.any(|gray| shapes.iter().all(|under| ratio(gray, *under) >= 2.2));
            for under in shapes.iter().filter(|_| possible) {
                if ratio(c, *under) < 2. {
                    self.faults.push(format!("line {c:?} on a shape {under:?}"));
                }
            }
        }

        fn read(&mut self, items: &[Item], t: Transform, look: Dark) {
            let ratio = |c: Color, under: Color| contrast(mix(c, under), under);
            let place_of = |s: &Shape| {
                let b = s.path.bounds();
                placed(Box2::new(b.x(), b.y(), b.width(), b.height()), t)
            };
            for (i, item) in items.iter().enumerate() {
                match item {
                    Item::Shape(s) => {
                        let place = place_of(s);
                        let fill = match s.fill {
                            Some(Fill::Solid(c)) => Some(c),
                            Some(ref fill) => {
                                self.file_fill(place, fill, look);
                                continue;
                            }
                            None => None,
                        };
                        let own = fill.filter(|c| c[3] > 127 && !is_panel(*c, look));
                        // The body and the title of a table or a lane come first,
                        // and then one outline around both.
                        let around = |s: &Shape| {
                            let (a, b) = (place_of(s), place);
                            s.fill.is_none()
                                && a.x <= b.x + 0.1
                                && a.y <= b.y + 0.1
                                && a.x + a.w >= b.x + b.w - 0.1
                                && a.y + a.h >= b.y + b.h - 0.1
                        };
                        let outline = items[i + 1..].iter().take(2).find_map(|item| match item {
                            Item::Shape(s) if around(s) => s.stroke.as_ref(),
                            _ => None,
                        });
                        let line = s.stroke.as_ref().or(outline).map(|s| s.color);
                        let line = line.filter(|c| c[3] > 0);
                        if let Seen::Page(under) = self.seen_at(corner(place), look)
                            && (own.is_some() || line.is_some())
                        {
                            self.lines += 1;
                            let best = own.into_iter().chain(line).map(|c| ratio(c, under));
                            if best.fold(0., f32::max) < 3. {
                                self.faults
                                    .push(format!("shape {own:?} {line:?} {place:?}"));
                            }
                        }
                        let Some(fill) = fill.filter(|c| c[3] > 0) else {
                            continue;
                        };
                        // Text has no room in a thin shape.
                        if is_thin(place) {
                            continue;
                        }
                        self.file_fill(place, &Fill::Solid(fill), look);
                    }
                    Item::Connector { points, stroke } => {
                        let file = self.file_lines.get(self.read_lines).copied();
                        self.read_lines += 1;
                        if stroke.color[3] == 0 {
                            continue;
                        }
                        let points: Vec<_> = points.iter().map(|p| moved(*p, t)).collect();
                        self.read_line(&points, stroke.color, file.unwrap_or([0, 0, 0, 255]), look);
                    }
                    Item::Text(text) if !text.text.trim().is_empty() => {
                        let (seen, lines, all) = self.under_text(text, t, look);
                        let (Seen::Page(under) | Seen::Own(under) | Seen::Mixed(under)) = seen
                        else {
                            continue;
                        };
                        self.texts += 1;
                        let runs = text.runs.iter().filter_map(|r| r.color);
                        let on_own = matches!(seen, Seen::Own(_));
                        for c in runs.chain([text.color]) {
                            if on_own && self.file.contains(&(text.text.clone(), c)) {
                                continue;
                            }
                            // Or it can be read in at least as many other lines.
                            let good = |under: &&Color| ratio(c, **under) >= 4.5;
                            if ratio(c, under) < 4.5
                                && all.iter().filter(good).count() < lines.max(1)
                            {
                                self.faults
                                    .push(format!("text {:?} {c:?} on {under:?}", text.text));
                            }
                        }
                    }
                    Item::Text(_) => {}
                    Item::Group {
                        transform, items, ..
                    } => self.read(items, t.pre_concat(*transform), look),
                    Item::Shadow(_) => {}
                    Item::Svg(SvgTree(tree)) => {
                        let b = tree.root().abs_bounding_box();
                        let place = Box2::new(b.x(), b.y(), b.width(), b.height());
                        self.under.push((placed(place, t), Seen::Unknown));
                    }
                    Item::Placeholder { bounds, .. } => {
                        self.under.push((placed(*bounds, t), Seen::Unknown));
                    }
                }
            }
        }
    }

    /// Every sample of `docs`, on each dark page. The pages of the gallery have
    /// a background; without it they are drawings made for light and for dark.
    #[test]
    fn the_sample_diagrams_can_be_read_on_every_dark_page() {
        let docs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs");
        let (mut samples, mut faults) = (0, vec![]);
        for folder in [docs.clone(), docs.join("gallery"), docs.join("light")] {
            for file in std::fs::read_dir(folder).unwrap() {
                let file = file.unwrap().path();
                if file.extension().is_none_or(|e| e != "drawio") {
                    continue;
                }
                samples += 1;
                let mut text = std::fs::read_to_string(&file).unwrap();
                for own in ["#191D23", "#F3F6FA"] {
                    text = text.replace(&format!(r#"background="{own}""#), "");
                }
                let name = file.file_name().unwrap().to_string_lossy();
                let session = DiagramSession::from_drawio(text.as_bytes()).unwrap();
                for (i, source) in session.pages().iter().enumerate() {
                    assert_eq!(source.background_color(), None, "{name}");
                    for look in looks() {
                        let dark = dark_page(source, look);
                        for (a, b) in source.nodes.iter().zip(&dark.nodes) {
                            assert!(a.art == b.art, "{name}: a logo changed");
                            if a.fill != Some([255; 4]) && !is_thin(a.bounds) {
                                assert_eq!(a.fill, b.fill, "{name}: {}", a.label);
                            }
                        }
                        let mut judge = Judge::default();
                        strokes(&source.lower().unwrap().items, &mut judge.file_lines);
                        judge.read(&on_page(source, look).items, Transform::identity(), look);
                        assert_eq!(judge.read_lines, judge.file_lines.len(), "{name} {i}");
                        assert!(judge.texts + judge.lines > 0, "{name} {i} is empty");
                        for fault in judge.faults {
                            faults.push(format!("{name} {i} {:?}: {fault}", look.paper));
                        }
                    }
                }
            }
        }
        assert!(samples >= 21, "{samples} samples");
        assert!(
            faults.is_empty(),
            "{}:\n{}",
            faults.len(),
            faults.join("\n")
        );
    }

    fn strokes(items: &[Item], out: &mut Vec<Color>) {
        for item in items {
            match item {
                Item::Connector { stroke, .. } => out.push(stroke.color),
                Item::Group { items, .. } => strokes(items, out),
                _ => {}
            }
        }
    }
    fn fills(items: &[Item], out: &mut Vec<Option<Fill>>) {
        for item in items {
            match item {
                Item::Shape(s) => out.push(s.fill.clone()),
                Item::Group { items, .. } => fills(items, out),
                _ => {}
            }
        }
    }

    /// Every Visio sample of the tests, on each dark page.
    #[test]
    fn the_visio_samples_can_be_read_on_every_dark_page() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../rosoom-core/tests/data/visio");
        let files = std::fs::read_dir(folder)
            .unwrap()
            .map(|f| f.unwrap().path());
        let files = files.filter(|f| f.extension().is_some_and(|e| e == "vsdx"));
        let mut samples: Vec<(String, Vec<u8>)> = files
            .map(|f| (f.display().to_string(), std::fs::read(&f).unwrap()))
            .collect();
        assert!(samples.len() >= 8, "{} samples", samples.len());
        for arabic in [false, true] {
            let name = format!("the orders, arabic {arabic}");
            samples.push((name, vsdx::sample(arabic, b"")));
            let name = format!("the network, arabic {arabic}");
            samples.push((name, vsdx::network(arabic)));
        }
        let mut faults = vec![];
        for (name, bytes) in &samples {
            for (i, page) in rosoom_core::parse(bytes).unwrap().pages.iter().enumerate() {
                for look in looks() {
                    let dark = viewed(page, look);
                    let (mut before, mut after) = (vec![], vec![]);
                    fills(&page.items, &mut before);
                    fills(&dark.items, &mut after);
                    assert_eq!(before.len(), after.len(), "{name} {i}");
                    let here = format!("{name} {i} {:?}", look.paper);
                    for (a, b) in before.iter().zip(&after) {
                        let blank = matches!(a, Some(Fill::Solid(c)) if is_blank(*c))
                            || matches!(a, Some(Fill::Hatch { background, .. }) if is_blank(*background));
                        if blank && a == b {
                            faults.push(format!("{here}: still white"));
                        }
                        // Only a thin shape in a dark colour gets another tone.
                        let faint = matches!(a, Some(Fill::Solid(c))
                            if contrast(over(*c, look.panel), look.panel) < LINE_RATIO);
                        if !(blank || faint) && a != b {
                            faults.push(format!("{here}: {a:?} became {b:?}"));
                        }
                    }
                    let mut judge = Judge::default();
                    texts(&page.items, &mut judge.file);
                    strokes(&page.items, &mut judge.file_lines);
                    judge.read(&dark.items, Transform::identity(), look);
                    assert_eq!(judge.read_lines, judge.file_lines.len(), "{here}");
                    faults.extend(judge.faults.iter().map(|f| format!("{here}: {f}")));
                }
            }
        }
        assert!(
            faults.is_empty(),
            "{}:\n{}",
            faults.len(),
            faults.join("\n")
        );
    }

    /// A box that is already a path, as a view-only drawing has it.
    fn path_box(b: [f32; 4], fill: Option<Fill>, line: Option<Color>) -> Item {
        let area = Rect::from_xywh(b[0], b[1], b[2], b[3]).unwrap();
        Item::Shape(Shape {
            role: PresetPathFill::Normal,
            rule: FillRule::EvenOdd,
            path: PathBuilder::from_rect(area),
            fill,
            stroke: line.map(|color| Stroke {
                color,
                ..Default::default()
            }),
        })
    }
    fn viewed_boxes(items: Vec<Item>, look: Dark) -> Vec<(Option<Fill>, Option<Color>)> {
        let mut page = Page::new("p", 900., 900.);
        page.items = items;
        let real = page.clone();
        let dark = viewed(&page, look);
        assert_eq!(page, real, "the drawing itself does not change");
        let shape = |item: &Item| match item {
            Item::Shape(s) => (s.fill.clone(), s.stroke.as_ref().map(|s| s.color)),
            other => panic!("no shape: {other:?}"),
        };
        dark.items.iter().map(shape).collect()
    }

    #[test]
    fn white_shapes_of_a_view_only_drawing_take_the_color_of_the_page() {
        let solid = |c: Color| Some(Fill::Solid(c));
        let (white, black) = ([255; 4], [0, 0, 0, 255]);
        let (red, sand) = ([0xC6, 0x28, 0x28, 255], [0xFF, 0xF2, 0xCC, 255]);
        for look in looks() {
            let shown = viewed_boxes(
                vec![
                    path_box([0., 0., 200., 100.], solid(white), Some(black)),
                    path_box([300., 0., 200., 100.], solid([0xFE, 255, 255, 255]), None),
                    path_box([0., 200., 200., 100.], solid(red), None),
                    // A window in the red one, and a card larger than that.
                    path_box([50., 230., 40., 40.], solid(white), Some(black)),
                    path_box([300., 200., 200., 100.], solid(sand), Some(black)),
                    path_box([0., 400., 40., 40.], solid(red), None),
                    path_box([-50., 380., 300., 200.], solid(white), None),
                ],
                look,
            );
            let panel = solid(look.panel);
            assert_eq!(shown[0], (panel.clone(), Some(look.border)));
            assert_eq!(shown[1], (panel.clone(), None));
            assert_eq!(shown[2].0, solid(red));
            assert_eq!(shown[3], (solid(white), Some(black)));
            assert_eq!(shown[4], (solid(sand), Some(black)));
            assert_eq!(shown[6].0, panel);
        }
    }

    #[test]
    fn a_see_through_white_shape_is_a_part_of_the_dark_page() {
        let solid = |c: Color| Some(Fill::Solid(c));
        let (white, black) = ([255; 4], [0, 0, 0, 255]);
        for alpha in [128, 178, 252] {
            for look in looks() {
                let mut page = Page::new("p", 900., 900.);
                page.items = vec![
                    path_box([0., 0., 400., 300.], solid([255, 255, 255, alpha]), None),
                    path_box([20., 20., 100., 60.], None, Some(black)),
                    path_box([150., 20., 100., 60.], solid(white), Some(black)),
                    Item::Connector {
                        points: vec![(20., 200.), (380., 200.)],
                        stroke: Stroke {
                            color: black,
                            ..Default::default()
                        },
                    },
                ];
                let dark = viewed(&page, look);
                let mut all = vec![];
                fills(&dark.items, &mut all);
                let [r, g, b, _] = look.panel;
                // What lies below it can still be seen.
                assert_eq!(all, [solid([r, g, b, alpha]), None, solid(look.panel)]);
                let below = over([r, g, b, alpha], look.paper);
                let lines = dark.items.iter().filter_map(|item| match item {
                    Item::Shape(s) => s.stroke.as_ref(),
                    Item::Connector { stroke, .. } => Some(stroke),
                    _ => None,
                });
                let lines: Vec<_> = lines.map(|s| contrast(s.color, below)).collect();
                assert_eq!(lines.len(), 3);
                assert!(lines.iter().all(|v| *v >= LINE_RATIO), "{alpha}: {lines:?}");
                let mut judge = Judge::default();
                judge.read(&dark.items, Transform::identity(), look);
                assert_eq!((judge.lines, judge.faults), (3, vec![]));
            }
        }
    }

    #[test]
    fn what_lies_on_a_see_through_shape_is_read_at_its_own_place() {
        let (white, black) = ([255, 255, 255, 153], [0, 0, 0, 255]);
        let sand = [0xFF, 0xF2, 0xCC, 255];
        let solid = |c: Color| Some(Fill::Solid(c));
        // Under the middle of the white area, and away from it.
        for (x, y) in [(150., 100.), (20., 200.)] {
            let text = |name: &str, x: f32, y: f32| {
                Item::Text(TextBox {
                    text: name.into(),
                    bounds: Box2::new(x, y, 60., 20.),
                    color: black,
                    ..Default::default()
                })
            };
            let line = |x: f32, y: f32| Item::Connector {
                points: vec![(x, y), (x + 60., y)],
                stroke: Stroke {
                    color: black,
                    ..Default::default()
                },
            };
            for look in looks() {
                let mut page = Page::new("p", 900., 900.);
                page.items = vec![
                    path_box([x, y, 100., 100.], solid(sand), None),
                    path_box([0., 0., 400., 300.], solid(white), None),
                    text("page", 10., 10.),
                    text("sand", x + 20., y + 20.),
                    line(10., 50.),
                    line(x + 20., y + 60.),
                    path_box([300., 20., 60., 40.], None, Some(black)),
                    path_box([x + 20., y + 70., 60., 20.], None, Some(black)),
                ];
                let dark = viewed(&page, look);
                let [r, g, b, _] = look.panel;
                let area = [r, g, b, 153];
                let (on_page, on_sand) = (over(area, look.paper), over(area, sand));
                let mut read = vec![];
                let mut lines = vec![];
                for item in &dark.items {
                    match item {
                        Item::Text(t) => read.push(t.color),
                        Item::Connector { stroke, .. } => lines.push(stroke.color),
                        Item::Shape(s) => lines.extend(s.stroke.as_ref().map(|s| s.color)),
                        _ => {}
                    }
                }
                assert_eq!((read.len(), lines.len()), (2, 4));
                for (colors, least) in [(&read, 4.5), (&lines, 3.)] {
                    for (i, c) in colors.iter().enumerate() {
                        let under = [on_page, on_sand][i % 2];
                        let seen = contrast(*c, under);
                        assert!(seen >= least, "{x} {i}: {c:?} on {under:?}, {seen}");
                    }
                }
                let mut judge = Judge::default();
                judge.read(&dark.items, Transform::identity(), look);
                assert_eq!((judge.texts, judge.faults), (2, vec![]));
            }
        }
    }

    #[test]
    fn a_text_that_reaches_out_of_its_shape_is_read_where_its_lines_are() {
        let sand = [0xFF, 0xF2, 0xCC, 255];
        let text = |words: &str, anchor| TextBox {
            text: words.into(),
            bounds: Box2::new(100., 100., 200., 200.),
            anchor,
            size: 16.,
            color: [0, 0, 0, 255],
            ..Default::default()
        };
        let color = |shape: [f32; 4], text: TextBox, look: Dark| {
            let shape = path_box(shape, Some(Fill::Solid(sand)), None);
            let page = viewed_items(vec![shape, Item::Text(text)], look);
            match &page.items[1] {
                Item::Text(t) => t.color,
                other => panic!("{other:?}"),
            }
        };
        let (top, bottom) = ([100., 100., 200., 45.], [100., 255., 200., 45.]);
        for look in looks() {
            // Both lines are on the shape, and the middle of the box is not.
            for (shape, anchor) in [(top, Anchor::Top), (bottom, Anchor::Bottom)] {
                let c = color(shape, text("Check\nthe stock", anchor), look);
                assert!(contrast(c, sand) >= 4.5, "{c:?}");
            }
            // Two of six lines are.
            let c = color(top, text("1\n2\n3\n4\n5\n6", Anchor::Top), look);
            assert!(contrast(c, look.paper) >= 4.5, "{c:?}");
        }
    }

    fn black_line(points: Vec<(f32, f32)>) -> Item {
        Item::Connector {
            points,
            stroke: Stroke {
                color: [0, 0, 0, 255],
                ..Default::default()
            },
        }
    }
    fn black_text(name: &str, x: f32, y: f32) -> Item {
        Item::Text(TextBox {
            text: name.into(),
            bounds: Box2::new(x, y, 60., 20.),
            color: [0, 0, 0, 255],
            ..Default::default()
        })
    }
    fn viewed_items(items: Vec<Item>, look: Dark) -> Page {
        let mut page = Page::new("p", 900., 900.);
        page.items = items;
        viewed(&page, look)
    }
    fn line_colors(page: &Page) -> Vec<Color> {
        let items = page.items.iter();
        let lines = items.filter_map(|item| match item {
            Item::Connector { stroke, .. } => Some(stroke.color),
            _ => None,
        });
        lines.collect()
    }

    #[test]
    fn text_on_a_tint_is_read_at_its_own_place() {
        let sand = [0xFF, 0xF2, 0xCC, 255];
        let tint = [0xDB, 0xEA, 0xFE, 51];
        // Under the middle of the tint, and away from it.
        for (x, y) in [(150, 100), (20, 200)] {
            let cells = [
                cell(
                    "box",
                    "html=1;fillColor=#FFF2CC;strokeColor=none;",
                    x,
                    y,
                    100,
                    100,
                ),
                cell(
                    "tint",
                    "html=1;fillColor=#DBEAFE;fillOpacity=20;strokeColor=none;",
                    0,
                    0,
                    400,
                    300,
                ),
                cell("on sand", "text;html=1;", x + 20, y + 20, 60, 20),
                cell("on page", "text;html=1;", 10, 10, 60, 20),
            ]
            .concat();
            for look in looks() {
                let (x, y) = (x as f32, y as f32);
                let drawn = viewed_items(
                    vec![
                        path_box([x, y, 100., 100.], Some(Fill::Solid(sand)), None),
                        path_box([0., 0., 400., 300.], Some(Fill::Solid(tint)), None),
                        black_text("on sand", x + 20., y + 20.),
                        black_text("on page", 10., 10.),
                    ],
                    look,
                );
                for page in [shown(&cells, look), drawn] {
                    for (name, under) in [("on sand", sand), ("on page", look.paper)] {
                        let under = over(tint, under);
                        let c = text_color(&page, name);
                        let seen = contrast(over(c, under), under);
                        assert!(seen >= 4.5, "{name} {c:?} on {under:?}: {seen}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_line_can_be_seen_wherever_it_runs_on_the_page() {
        // The middle of each line is on a shape with a colour of its own.
        let cells = [
            cell(
                "sand",
                "html=1;fillColor=#FFF2CC;strokeColor=none;",
                100,
                0,
                200,
                300,
            ),
            line("plain", "html=1;strokeColor=#000000;", 50),
            line("blue", "html=1;strokeColor=#1A237E;", 150),
            line("white", "html=1;strokeColor=#FFFFFF;", 250),
        ]
        .concat();
        let sand = Some(Fill::Solid([0xFF, 0xF2, 0xCC, 255]));
        for look in looks() {
            let editable = line_colors(&shown(&cells, look));
            let drawn = viewed_items(
                vec![
                    path_box([100., 0., 200., 300.], sand.clone(), None),
                    black_line(vec![(20., 50.), (400., 50.)]),
                    black_line(vec![(20., 150.), (400., 150.), (400., 200.)]),
                    // All of it lies on the sand.
                    black_line(vec![(120., 250.), (280., 250.)]),
                ],
                look,
            );
            let drawn = line_colors(&drawn);
            assert_eq!((editable.len(), drawn.len()), (3, 3));
            for c in editable.iter().chain(&drawn[..2]) {
                assert!(contrast(*c, look.paper) >= LINE_RATIO, "{c:?}");
            }
            // The white one is white in the file.
            for c in editable[..2].iter().chain(&drawn) {
                assert!(contrast(*c, [0xFF, 0xF2, 0xCC, 255]) >= 2.2, "{c:?}");
            }
            assert!(editable[1][2] > editable[1][0], "still blue");
            assert_eq!(editable[2], [255; 4]);
            assert_eq!(drawn[2], [0, 0, 0, 255]);
        }
    }

    #[test]
    fn a_line_between_two_shapes_is_read_on_what_is_between_them() {
        let solid = |c: Color| Some(Fill::Solid(c));
        let (sand, red) = ([0xFF, 0xF2, 0xCC, 255], [0xC6, 0x28, 0x28, 255]);
        for look in looks() {
            let page = viewed_items(
                vec![
                    path_box([0., 0., 600., 300.], solid(sand), None),
                    // Half clear, so that the ground stays light.
                    path_box([-10., -10., 620., 320.], solid([255, 255, 255, 128]), None),
                    path_box([50., 100., 100., 60.], solid(red), None),
                    path_box([400., 100., 100., 60.], solid(red), None),
                    black_line(vec![(150., 130.), (400., 130.)]),
                ],
                look,
            );
            assert_eq!(line_colors(&page), [[0, 0, 0, 255]]);
        }
    }

    #[test]
    fn a_line_in_a_color_keeps_its_hue_over_a_strong_shape() {
        // The lowest contrast of the blue and of the red line on each shape.
        for (shape, fill, least) in [
            ("#FF9900", [0xFF, 0x99, 0x00, 255], [1.65, 1.65]),
            ("#82B366", [0x82, 0xB3, 0x66, 255], [1.55, 1.8]),
            ("#808080", [0x80, 0x80, 0x80, 255], [2., 2.4]),
            ("#6C8EBF", [0x6C, 0x8E, 0xBF, 255], [2., 2.]),
            ("#9673A6", [0x96, 0x73, 0xA6, 255], [2., 2.4]),
        ] {
            let style = format!("html=1;strokeColor=none;fillColor={shape};");
            let cells = [
                cell("shape", &style, 100, 0, 200, 300),
                line("blue", "html=1;strokeColor=#1A237E;", 100),
                line("red", "html=1;strokeColor=#B85450;", 200),
            ]
            .concat();
            for look in looks() {
                let lines = line_colors(&shown(&cells, look));
                assert_eq!(lines.len(), 2);
                for ((c, strong), least) in lines.into_iter().zip([2, 0]).zip(least) {
                    assert!(contrast(c, look.paper) >= LINE_RATIO, "{c:?} over {shape}");
                    let seen = contrast(c, fill);
                    assert!(seen >= least, "{c:?} over {shape}: {seen}");
                    for other in (0..3).filter(|i| *i != strong) {
                        assert!(c[strong] >= c[other] + 16, "{c:?} over {shape}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_judge_knows_a_line_that_lost_its_hue() {
        let green = [0x82, 0xB3, 0x66, 255];
        let (dark_gray, blue) = ([0x33, 0x33, 0x33, 255], [0x1A, 0x23, 0x7E, 255]);
        let look = looks()[0];
        let faults = |file: Color, color: Color| {
            let mut judge = Judge::default();
            judge.file_lines.push(file);
            let items = [
                path_box([100., 0., 200., 300.], Some(Fill::Solid(green)), None),
                Item::Connector {
                    points: vec![(20., 100.), (400., 100.)],
                    stroke: Stroke {
                        color,
                        ..Default::default()
                    },
                },
            ];
            judge.read(&items, Transform::identity(), look);
            judge.faults
        };
        // White is fine for a gray line, and a darker gray is not enough.
        assert_eq!(faults(dark_gray, [255; 4]), [""; 0]);
        assert!(!faults(dark_gray, [200, 200, 200, 255]).is_empty());
        // A blue one stays blue, although white can be seen better.
        assert_eq!(faults(blue, [206, 208, 227, 255]), [""; 0]);
        let lost = faults(blue, [255; 4]);
        assert!(
            lost.len() == 1 && lost[0].contains("lost the hue"),
            "{lost:?}"
        );
    }

    /// A box with a hole, by the even-odd rule or by an inner outline that runs
    /// the other way around.
    fn frame(outer: Box2, hole: Box2, fill: Fill, even_odd: bool) -> Shape {
        let mut path = PathBuilder::new();
        let mut part = |b: Box2, back: bool| {
            let mut corners = [
                (b.x, b.y),
                (b.x + b.w, b.y),
                (b.x + b.w, b.y + b.h),
                (b.x, b.y + b.h),
            ];
            if back {
                corners.reverse();
            }
            path.move_to(corners[0].0, corners[0].1);
            for (x, y) in &corners[1..] {
                path.line_to(*x, *y);
            }
            path.close();
        };
        part(outer, false);
        part(hole, !even_odd);
        Shape {
            role: PresetPathFill::Normal,
            rule: if even_odd {
                FillRule::EvenOdd
            } else {
                FillRule::Winding
            },
            path: path.finish().unwrap(),
            fill: Some(fill),
            stroke: None,
        }
    }

    #[test]
    fn what_lies_in_the_hole_of_a_frame_is_on_the_page() {
        let (outer, hole) = (
            Box2::new(100., 100., 400., 400.),
            Box2::new(140., 140., 320., 320.),
        );
        let red = [200, 20, 20, 255];
        let white = Some(Fill::Solid([255; 4]));
        for look in looks() {
            for even_odd in [true, false] {
                let around = frame(outer, hole, Fill::Solid(red), even_odd);
                let page = viewed_items(
                    vec![
                        Item::Shape(around),
                        black_line(vec![(160., 200.), (440., 200.)]),
                        path_box([200., 260., 100., 80.], white.clone(), None),
                        // On the red itself.
                        black_line(vec![(160., 120.), (440., 120.)]),
                    ],
                    look,
                );
                let lines = line_colors(&page);
                assert!(contrast(lines[0], look.paper) >= LINE_RATIO, "{lines:?}");
                let on_red = viewed_items(
                    vec![
                        path_box([100., 100., 400., 400.], Some(Fill::Solid(red)), None),
                        black_line(vec![(160., 120.), (440., 120.)]),
                    ],
                    look,
                );
                assert_eq!(lines[1], line_colors(&on_red)[0]);
                let Item::Shape(inner) = &page.items[2] else {
                    panic!("no box");
                };
                assert_eq!(inner.fill, Some(Fill::Solid(look.panel)));
            }
        }
    }

    #[test]
    fn a_frame_around_a_colored_shape_leaves_it_as_it_is() {
        let (outer, hole) = (
            Box2::new(100., 100., 400., 400.),
            Box2::new(140., 140., 320., 320.),
        );
        let blue = Some(Fill::Solid([30, 60, 200, 255]));
        let line = || black_line(vec![(160., 300.), (440., 300.)]);
        let box_ = || path_box([140., 140., 320., 320.], blue.clone(), None);
        for look in looks() {
            let around = frame(outer, hole, Fill::Solid([255; 4]), true);
            let framed = viewed_items(vec![box_(), Item::Shape(around), line()], look);
            let alone = viewed_items(vec![box_(), line()], look);
            assert_eq!(line_colors(&framed), line_colors(&alone));
        }
    }

    #[test]
    fn nine_places_of_a_line_show_what_each_of_them_shows() {
        for look in looks() {
            let mut painted = Painted::on(look);
            for i in 0..60u8 {
                let at = f32::from(i);
                let color = [i * 4, 255 - i * 3, 90, if i % 3 == 0 { 255 } else { 50 }];
                let (w, h) = if i % 7 == 0 {
                    (2100., 2100.)
                } else {
                    (60. + at * 3., 40. + at)
                };
                let place = Box2::new(at * 37. % 900. - 50., at * 91. % 700., w, h);
                if i % 5 == 0 {
                    let hole = Box2::new(place.x + 15., place.y + 9., w - 30., h - 18.);
                    let frame = frame(place, hole, Fill::Solid(color), i % 2 == 0);
                    painted.add_shape(&frame, place, Transform::identity());
                } else {
                    painted.add(place, Seen::of(&Fill::Solid(color), look).unwrap());
                }
            }
            assert!(!painted.holes.is_empty());
            assert!(!painted.large.is_empty() && !painted.squares.is_empty());
            for i in 0..200u8 {
                let at = f32::from(i);
                let from = (at * 53. % 1000. - 80., at * 29. % 800. - 20.);
                // Short, long, level, upright and backward ones.
                let by = [(30., 0.), (1500., 0.), (0., -700.), (-900., 400.), (0., 0.)];
                let by: (f32, f32) = by[usize::from(i) % 5];
                let places = [0f32, 1., 2., 3., 4., 5., 6., 7., 8.]
                    .map(|k| (from.0 + by.0 * k / 8., from.1 + by.1 * k / 8.));
                let each = places.map(|place| painted.seen(place));
                assert_eq!(painted.nine(places), each, "{from:?} {by:?}");
            }
        }
    }

    #[test]
    fn a_plain_line_over_pale_shapes_and_the_page_can_be_seen_on_both() {
        // Worked out here, and not with the code of the page.
        fn seen(a: Color, b: Color) -> f64 {
            let light = |c: Color| {
                let part = |v: u8| {
                    let v = f64::from(v) / 255.;
                    if v <= 0.04045 {
                        v / 12.92
                    } else {
                        ((v + 0.055) / 1.055).powf(2.4)
                    }
                };
                0.2126 * part(c[0]) + 0.7152 * part(c[1]) + 0.0722 * part(c[2]) + 0.05
            };
            light(a).max(light(b)) / light(a).min(light(b))
        }
        let black = [0, 0, 0, 255];
        for pale in [
            [0xFF, 0xF2, 0xCC, 255],
            [0xDB, 0xEA, 0xFE, 255],
            [0xDC, 0xFC, 0xE7, 255],
        ] {
            let fill = Some(Fill::Solid(pale));
            let style = format!(
                "html=1;strokeColor=none;fillColor=#{:02X}{:02X}{:02X};",
                pale[0], pale[1], pale[2]
            );
            let plain = "html=1;strokeColor=#000000;";
            let lanes = [
                cell("one", &style, 0, 0, 180, 300),
                cell("two", &style, 210, 0, 290, 300),
                line("over the gap", plain, 100).replace(r#"x="400""#, r#"x="480""#),
            ]
            .concat();
            // This one begins on the page.
            let box_ = cell("box", &style, 60, 0, 440, 300) + &line("into it", plain, 100);
            for look in looks() {
                let page = viewed_items(
                    vec![
                        path_box([0., 0., 400., 300.], fill.clone(), None),
                        black_line(vec![(40., 150.), (480., 150.)]),
                        black_line(vec![(40., 200.), (360., 200.)]),
                    ],
                    look,
                );
                let drawn = line_colors(&page);
                assert_eq!(drawn[1], black, "wholly on the shape");
                let lanes = line_colors(&shown(&lanes, look));
                let into = line_colors(&shown(&box_, look));
                assert_eq!((lanes.len(), into.len()), (1, 1));
                for c in [drawn[0], lanes[0], into[0]] {
                    let (page, shape) = (seen(c, look.paper), seen(c, pale));
                    assert!(page >= 3. && shape >= 2.2, "{c:?}: {page} {shape} {pale:?}");
                }
                // The judge of the samples finds what was wrong before.
                let faults = |line: Color| {
                    let mut items = page.items.clone();
                    if let Item::Connector { stroke, .. } = &mut items[1] {
                        stroke.color = line;
                    }
                    let mut judge = Judge::default();
                    judge.read(&items, Transform::identity(), look);
                    judge.faults
                };
                assert_eq!(faults(drawn[0]), [""; 0]);
                assert!(!faults(black).is_empty(), "lost on the page");
                assert!(!faults(look.ink).is_empty(), "lost on the shape");
            }
        }
    }

    #[test]
    fn the_color_of_a_line_is_seen_on_most_of_its_way_on_the_page() {
        let line_color = |c, grounds: &[_], look| line_color(c, grounds, look, &mut HashMap::new());
        for look in looks() {
            let blue = [0x1A, 0x23, 0x7E, 255];
            let (page, panel) = (Seen::Page(look.paper), Seen::Page(look.panel));
            let c = line_color(blue, &[(page, 100.), (panel, 1.)], look);
            for under in [look.paper, look.panel] {
                assert!(contrast(c, under) >= LINE_RATIO);
            }
            assert!(c[2] > c[0], "still blue");
            // No color can be seen on both of these.
            let gray = Seen::Page([150, 150, 150, 255]);
            let c = line_color(blue, &[(page, 10.), (gray, 90.)], look);
            assert!(contrast(c, [150, 150, 150, 255]) >= LINE_RATIO, "{c:?}");
            let c = line_color(blue, &[(page, 90.), (gray, 10.)], look);
            assert!(contrast(c, look.paper) >= LINE_RATIO, "{c:?}");
            // What it does not need to be seen on does not change it.
            assert_eq!(line_color(blue, &[(Seen::Own(blue), 9.)], look), blue);
        }
    }

    #[test]
    fn a_white_area_over_a_gradient_or_a_photo_has_the_mixed_color() {
        let average = [220, 60, 60, 255];
        let blend = Fill::Linear {
            start: (50., 50.),
            end: (250., 50.),
            stops: vec![(0., [200, 40, 40, 255]), (1., [240, 80, 80, 255])],
        };
        let photo = Fill::Image {
            width: 2,
            height: 1,
            rgba: vec![200, 40, 40, 255, 240, 80, 80, 255].into(),
            repeat: false,
        };
        let area = [255, 255, 255, 140];
        for look in looks() {
            for fill in [blend.clone(), photo.clone()] {
                assert_eq!(super::average(&fill), Some(average));
                let page = viewed_items(
                    vec![
                        path_box([50., 50., 200., 100.], Some(fill), None),
                        path_box([0., 0., 400., 300.], Some(Fill::Solid(area)), None),
                        black_text("text", 100., 80.),
                        black_line(vec![(60., 120.), (240., 120.)]),
                    ],
                    look,
                );
                let [r, g, b, _] = look.panel;
                let under = over([r, g, b, 140], average);
                assert!(contrast(text_color(&page, "text"), under) >= TEXT_RATIO);
                assert!(contrast(line_colors(&page)[0], under) >= LINE_RATIO);
            }
        }
    }

    #[test]
    fn what_lies_on_the_side_of_a_white_shape_can_be_read() {
        let black = [0, 0, 0, 255];
        let side = |role, fill: Color| {
            let mut item = path_box([0., 0., 60., 200.], Some(Fill::Solid(fill)), None);
            if let Item::Shape(s) = &mut item {
                s.role = role;
            }
            item
        };
        let (gray, red) = ([204, 204, 204, 255], [0xC6, 0x28, 0x28, 255]);
        for look in looks() {
            let shown = |sides: Vec<Item>| {
                let mut page = Page::new("p", 900., 900.);
                page.items = vec![path_box(
                    [0., 0., 200., 200.],
                    Some(Fill::Solid([255; 4])),
                    None,
                )];
                page.items.extend(sides);
                page.items.push(Item::Text(TextBox {
                    text: "side".into(),
                    bounds: Box2::new(5., 20., 50., 20.),
                    color: black,
                    ..Default::default()
                }));
                page.items.push(Item::Connector {
                    points: vec![(5., 100.), (55., 100.)],
                    stroke: Stroke {
                        color: black,
                        ..Default::default()
                    },
                });
                viewed(&page, look).items
            };
            let items = shown(vec![side(PresetPathFill::DarkenLess, gray)]);
            let mut all = vec![];
            fills(&items, &mut all);
            let Some(Some(Fill::Solid(under))) = all.pop() else {
                panic!("no side")
            };
            assert!(under[0] < look.panel[0], "darker than the panel");
            for item in &items {
                match item {
                    Item::Text(t) => assert!(contrast(t.color, under) >= TEXT_RATIO),
                    Item::Connector { stroke, .. } => {
                        assert!(contrast(stroke.color, under) >= LINE_RATIO);
                    }
                    _ => {}
                }
            }
            // A side in a colour of its own ends the white shape.
            let sides = [red, gray].map(|c| side(PresetPathFill::DarkenLess, c));
            let mut all = vec![];
            fills(&shown(sides.into()), &mut all);
            let own = [red, gray].map(|c| Some(Fill::Solid(c)));
            assert_eq!(all[1..], own);
        }
    }

    #[test]
    fn the_page_and_a_white_shape_on_it_count_together() {
        let sand = Some(Fill::Solid([0xFF, 0xF2, 0xCC, 255]));
        let text = TextBox {
            text: "1\n2\n3\n4\n5".into(),
            bounds: Box2::new(100., 100., 200., 200.),
            anchor: Anchor::Top,
            size: 16.,
            color: [0, 0, 0, 255],
            ..Default::default()
        };
        // The second line is on white, and the last two and the middle of the
        // box are on a color. The others are on the page.
        let items = vec![
            path_box([100., 122., 200., 20.], Some(Fill::Solid([255; 4])), None),
            path_box([100., 163., 200., 47.], sand, None),
            Item::Text(text),
        ];
        for look in looks() {
            let page = viewed_items(items.clone(), look);
            let Item::Text(text) = &page.items[2] else {
                panic!("no text")
            };
            for under in [look.paper, look.panel] {
                assert!(contrast(text.color, under) >= 4.5, "{:?}", text.color);
            }
        }
    }

    #[test]
    fn a_light_tint_under_one_line_does_not_decide_for_the_others() {
        let text = TextBox {
            text: "1\n2\n3\n4\n5".into(),
            bounds: Box2::new(100., 100., 200., 300.),
            anchor: Anchor::Top,
            size: 16.,
            color: [0, 0, 0, 255],
            ..Default::default()
        };
        // White that is seen through, under the first line or under none of
        // them but the middle of the box. The other lines are on the page.
        for (top, alpha) in [(98., 102), (240., 102), (98., 127), (240., 60)] {
            let tint = Some(Fill::Solid([255, 255, 255, alpha]));
            let items = vec![
                path_box([100., top, 200., 21.], tint, None),
                Item::Text(text.clone()),
            ];
            for look in looks() {
                let page = viewed_items(items.clone(), look);
                let Item::Text(text) = &page.items[1] else {
                    panic!("no text")
                };
                let seen = contrast(text.color, look.paper);
                assert!(seen >= 4.5, "{top} {alpha}: {:?}", text.color);
            }
        }
    }

    #[test]
    fn a_hatch_on_white_paper_lies_on_the_dark_page() {
        let (white, black, red) = ([255; 4], [0, 0, 0, 255], [0xC6, 0x28, 0x28, 255]);
        let hatch = |foreground, background| {
            Some(Fill::Hatch {
                foreground,
                background,
                tile: rosoom_core::hatch::FALLING,
            })
        };
        let text = TextBox {
            text: "Order".into(),
            bounds: Box2::new(0., 0., 200., 100.),
            color: black,
            ..Default::default()
        };
        for look in looks() {
            let page = viewed_items(
                vec![
                    path_box([0., 0., 200., 100.], hatch(black, white), Some(black)),
                    path_box([0., 200., 200., 100.], hatch(black, [255; 4]), None),
                    path_box(
                        [0., 400., 200., 100.],
                        hatch(red, [0xFF, 0xF2, 0xCC, 255]),
                        None,
                    ),
                    path_box([0., 600., 200., 100.], hatch(white, white), None),
                    path_box([0., 800., 200., 90.], hatch(black, [0; 4]), None),
                    Item::Text(text.clone()),
                ],
                look,
            );
            let fill = |at: usize| match &page.items[at] {
                Item::Shape(s) => s.fill.clone(),
                other => panic!("no shape: {other:?}"),
            };
            for at in [0, 1] {
                let Some(Fill::Hatch {
                    foreground,
                    background,
                    ..
                }) = fill(at)
                else {
                    panic!("no hatch")
                };
                assert_eq!(background, look.panel);
                assert!(contrast(foreground, background) >= LINE_RATIO);
            }
            // One with colors of its own stays, and one in white only is white.
            assert_eq!(fill(2), hatch(red, [0xFF, 0xF2, 0xCC, 255]));
            assert_eq!(fill(3), Some(Fill::Solid(look.panel)));
            let Some(Fill::Hatch { foreground, .. }) = fill(4) else {
                panic!("no hatch")
            };
            assert!(contrast(foreground, look.paper) >= LINE_RATIO);
            let Item::Text(text) = &page.items[5] else {
                panic!("no text")
            };
            let Some(mean) = average(&fill(0).unwrap()) else {
                panic!("no color")
            };
            assert!(contrast(text.color, mean) >= 4.5, "{:?}", text.color);
        }
    }

    #[test]
    fn a_shadow_is_darker_than_the_dark_page() {
        let blue = [0x5B, 0x9B, 0xD5, 64];
        let shadow = |x: f32| {
            let shape = path_box([x, 5., 200., 100.], Some(Fill::Solid(blue)), None);
            let group = Item::Group {
                opacity: 0.5,
                transform: Transform::identity(),
                clip: None,
                items: vec![shape.clone()],
            };
            Item::Shadow(vec![shape, group])
        };
        let red = Some(Fill::Solid([0xC6, 0x28, 0x28, 255]));
        for look in looks() {
            let page = viewed_items(
                vec![
                    shadow(5.),
                    path_box([0., 0., 200., 100.], Some(Fill::Solid([255; 4])), None),
                    path_box([300., 0., 500., 300.], red.clone(), None),
                    shadow(400.),
                ],
                look,
            );
            let colors = |at: usize| {
                let Item::Shadow(items) = &page.items[at] else {
                    panic!("no shadow")
                };
                let mut all = vec![];
                fills(items, &mut all);
                all
            };
            let deep = Some(Fill::Solid([0x5B / 8, 0x9B / 8, 0xD5 / 8, 64]));
            assert_eq!(colors(0), [deep.clone(), deep]);
            assert!(luminance([0x5B / 8, 0x9B / 8, 0xD5 / 8, 255]) < luminance(look.paper));
            // On a shape with a color of its own it is as in the file.
            assert_eq!(
                colors(3),
                [Some(Fill::Solid(blue)), Some(Fill::Solid(blue))]
            );
        }
    }

    #[test]
    fn a_white_shape_that_begins_on_another_one_can_lie_on_the_page() {
        let solid = |c: Color| Some(Fill::Solid(c));
        let (white, black, red) = ([255; 4], [0, 0, 0, 255], [0xC6, 0x28, 0x28, 255]);
        for look in looks() {
            let shown = viewed_boxes(
                vec![
                    path_box([0., 0., 100., 100.], solid(red), None),
                    path_box([50., 50., 200., 200.], solid(white), Some(black)),
                ],
                look,
            );
            assert_eq!(shown[1], (solid(look.panel), Some(look.border)));
        }
    }

    #[test]
    fn the_sides_of_a_white_cube_are_tones_of_the_panel() {
        let cube = |fill: &str| {
            let style = format!(
                "shape=cube;darkOpacity=0.05;darkOpacity2=0.1;html=1;strokeColor=#000000;fillColor={fill};"
            );
            let file = format!(
                r#"<mxGraphModel pageWidth="900" pageHeight="900"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{}</root></mxGraphModel>"#,
                cell("c", &style, 100, 100, 200, 120)
            );
            rosoom_core::parse(file.as_bytes()).unwrap().pages.remove(0)
        };
        let shown = |page: &Page| {
            let mut all = vec![];
            fills(&page.items, &mut all);
            all.into_iter().flatten().collect::<Vec<_>>()
        };
        for look in looks() {
            let white = cube("#FFFFFF");
            let faces = |body| {
                [
                    Fill::Solid(body),
                    Fill::Solid([0, 0, 0, 13]),
                    Fill::Solid([0, 0, 0, 26]),
                ]
            };
            assert_eq!(shown(&white), faces([255; 4]));
            let dark = viewed(&white, look);
            assert_eq!(shown(&dark), faces(look.panel));
            // One with a colour of its own keeps all of them.
            let red = cube("#C62828");
            assert_eq!(shown(&viewed(&red, look)), shown(&red));
        }
    }

    #[test]
    fn dark_shapes_of_a_view_only_drawing_get_an_edge() {
        let solid = |c: Color| Some(Fill::Solid(c));
        let (white, black, navy) = ([255; 4], [0, 0, 0, 255], [0x1A, 0x23, 0x7E, 255]);
        for look in looks() {
            let shown = viewed_boxes(
                vec![
                    path_box([0., 0., 200., 100.], solid(navy), None),
                    path_box([300., 0., 200., 100.], solid(black), Some(black)),
                    // The fill and the line can be two paths.
                    path_box([0., 200., 200., 100.], solid(navy), None),
                    path_box([0., 200., 200., 100.], None, Some(navy)),
                    path_box([0., 400., 200., 4.], solid(navy), None),
                    // A door in a white house.
                    path_box([300., 200., 200., 200.], solid(white), Some(black)),
                    path_box([350., 300., 40., 100.], solid(black), None),
                ],
                look,
            );
            let clear = |c: Option<Color>, under| contrast(c.unwrap(), under) >= LINE_RATIO;
            assert_eq!(shown[0].0, solid(navy));
            assert!(clear(shown[0].1, look.paper));
            assert_eq!(shown[1], (solid(black), Some(look.border)));
            assert_eq!(shown[2], (solid(navy), None));
            assert!(clear(shown[3].1, look.paper));
            let Some(Fill::Solid(divider)) = shown[4].0 else {
                panic!("no divider")
            };
            assert!(clear(Some(divider), look.paper) && shown[4].1.is_none());
            assert_eq!(shown[6], (solid(black), Some(look.border)));
        }
    }

    #[test]
    fn gradients_of_a_view_only_drawing_keep_their_look() {
        let blend = |from: Color, to: Color| {
            Some(Fill::Linear {
                start: (0., 0.),
                end: (200., 0.),
                stops: vec![(0., from), (1., to)],
            })
        };
        let (white, blue) = ([255; 4], [0x5B, 0x9B, 0xD5, 255]);
        let picture = Some(Fill::Image {
            width: 1,
            height: 1,
            rgba: vec![255; 4].into(),
            repeat: false,
        });
        for look in looks() {
            let shown = viewed_boxes(
                vec![
                    path_box([0., 0., 200., 100.], blend(white, blue), None),
                    path_box([0., 200., 200., 100.], blend(white, white), None),
                ],
                look,
            );
            assert_eq!(shown[0].0, blend(white, blue));
            assert_eq!(shown[1].0, Some(Fill::Solid(look.panel)));
            let mut items = vec![path_box([0., 0., 200., 100.], picture.clone(), None)];
            settle(&mut items, Transform::identity(), &mut Painted::on(look));
            assert_eq!(
                items,
                [path_box([0., 0., 200., 100.], picture.clone(), None)]
            );
        }
    }
}
