// SPDX-License-Identifier: MPL-2.0
//! The dark page: how a diagram without a background of its own is shown in
//! the dark appearance. Only the picture on screen changes. The session, saved
//! files, exports and copies keep the real colours. The page has the colour
//! chosen in Settings for all Maktab apps.
use anyhow::{Context, Result, ensure};
use maktab_kit::paper;
use rosoom_core::{
    Box2, Color, Fill, FillRule, INK, Item, Page, Path, PathBuilder, PresetPathFill, Shape, Stroke,
    SvgTree, Transform,
    edit::{DiagramEdge, DiagramNode, DiagramPage},
};
use rosoom_render::sk::{Pixmap, Rect};
use std::{
    collections::{HashMap, HashSet},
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

/// The nearest lighter tone of `c` that can be read on `under`, or black where
/// not even white can. A colour that already can is returned as it is, and so
/// is one that is not drawn at all.
fn readable_color(c: Color, under: Color, ratio: f32, ink: Color) -> Color {
    let seen = over(c, under);
    if c[3] == 0 || contrast(seen, under) >= ratio {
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
        if n.is_artwork() || line_of(n).is_some_and(|c| !faint(&c)) {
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
    /// The page, a panel or a tint. One that is filed with a see-through colour
    /// is mixed with what lies below it at each place.
    Page(Color),
    /// A shape with a colour of its own. It looks as it does in the file.
    Own(Color),
    /// A see-through one, mixed with what lies below it on the dark page.
    Mixed(Color),
    /// A picture or a gradient.
    Unknown,
}

impl Seen {
    /// What is seen when a see-through colour is painted over this.
    fn below(self, c: Color) -> Self {
        match self {
            // A tint of the page. What lies on it is still on the page.
            Self::Page(under) if c[3] < 128 => Self::Page(over(c, under)),
            Self::Page(under) | Self::Mixed(under) => Self::Mixed(over(c, under)),
            Self::Own(under) => Self::Own(over(c, under)),
            Self::Unknown => Self::Unknown,
        }
    }
}

/// The shapes and pictures painted so far, found by place. Drawings can hold
/// tens of thousands, so each is filed under the squares it touches.
struct Painted {
    look: Dark,
    all: Vec<(Box2, Seen)>,
    /// Whether any of them is a tint.
    tinted: bool,
    squares: HashMap<(i32, i32), Vec<usize>>,
    large: Vec<usize>,
    /// The darker and lighter sides of white shapes. They are on the page.
    sides: HashSet<Side>,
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
            tinted: false,
            squares: HashMap::new(),
            large: Vec::new(),
            sides: HashSet::new(),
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

    /// A shape of a drawn page. Text has no room in a thin one, so it is read on
    /// what is around.
    fn add_shape(&mut self, s: &Shape, place: Box2) {
        let look = self.look;
        let seen = match &s.fill {
            None => return,
            Some(Fill::Solid(c))
                if is_panel(*c, look) || self.sides.contains(&side_key(place, *c)) =>
            {
                Seen::Page(*c)
            }
            Some(Fill::Solid(c)) if c[3] == 255 => Seen::Own(*c),
            Some(Fill::Solid(c)) if c[3] == 0 => return,
            Some(Fill::Solid(c)) => self.seen(place.center()).below(*c),
            Some(_) => Seen::Unknown,
        };
        if !is_thin(place) {
            self.tinted |= matches!(seen, Seen::Page(c) if c != look.panel);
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
        let near = near.map_or(&[][..], Vec::as_slice);
        // The topmost one here among those painted before `end`.
        let top = |list: &[usize], end: usize| {
            let before = &list[..list.partition_point(|i| *i < end)];
            let mut found = before.iter().rev().copied();
            found.find(|i| self.all[*i].0.contains(x, y))
        };
        let mut end = self.all.len();
        let mut clear = vec![];
        // Each hides at least half of what lies below it, so that nothing is
        // left to see below so many.
        while clear.len() < 16 {
            let Some(i) = top(&self.large, end).max(top(near, end)) else {
                break;
            };
            match self.all[i].1 {
                Seen::Page(c) if c[3] < 255 => clear.push(c),
                seen => return through(&clear, seen, self.look),
            }
            end = i;
        }
        through(&clear, Seen::Page(self.look.paper), self.look)
    }
}

/// What is seen through these parts of the page, the topmost first.
fn through(clear: &[Color], below: Seen, look: Dark) -> Seen {
    if clear.is_empty() {
        return below;
    }
    let below = match below {
        Seen::Page(c) | Seen::Own(c) | Seen::Mixed(c) => c,
        Seen::Unknown => look.paper,
    };
    Seen::Page(clear.iter().rev().fold(below, |under, c| over(*c, under)))
}

/// Lift the text and lines of a drawn page that cannot be read on the dark
/// page to 4.5:1 and 3:1. What lies on a shape or a picture with colours of
/// its own is left alone.
pub(crate) fn readable(page: &mut Page, look: Dark) {
    lift(
        &mut page.items,
        Transform::identity(),
        &mut Painted::on(look),
    );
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
    let small = rosoom_render::render_surface(
        &drawn,
        w,
        h,
        Transform::from_row(scale, 0., 0., scale, left, top),
        &rosoom_render::LocalText,
        &|| false,
        true,
    )?;
    ensure!(!small.partial, "incomplete preview");
    Ok(small.pixmap)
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
                painted.add_shape(s, place);
            }
            Item::Group {
                transform, items, ..
            } => settle(items, t.pre_concat(*transform), painted),
            Item::Svg(_) | Item::Placeholder { .. } => painted.add_artwork(item, t),
            Item::Connector { .. } | Item::Text(_) => {}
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
            Item::Shape(s) if matches!(s.fill, Some(Fill::Image { .. })) => Some(s.path.clone()),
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

fn lift(items: &mut [Item], t: Transform, painted: &mut Painted) {
    let look = painted.look;
    for item in items {
        match item {
            Item::Shape(s) => {
                let place = shape_place(s, t);
                let faint = match &s.fill {
                    None => true,
                    Some(Fill::Solid(c)) => c[3] < 128 || is_panel(*c, look) || look.is_faint(*c),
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
                painted.add_shape(s, place);
            }
            Item::Connector { points, stroke } => {
                let dim = look.is_faint(stroke.color);
                // The panel is lighter than the page, so harder for a line.
                let on_panel = over(stroke.color, look.panel);
                let clear = !painted.tinted && contrast(on_panel, look.panel) >= LINE_RATIO;
                let seen = |under: Color| contrast(over(stroke.color, under), under);
                let hardest = points
                    .windows(2)
                    .filter(|_| !clear)
                    .filter_map(|p| {
                        let middle = ((p[0].0 + p[1].0) / 2., (p[0].1 + p[1].1) / 2.);
                        painted.under(moved(middle, t))
                    })
                    .min_by(|a, b| seen(*a).total_cmp(&seen(*b)));
                if let Some(under) = hardest {
                    let lifted = readable_color(stroke.color, under, LINE_RATIO, look.ink);
                    // It crosses the page as well, unless all of it lies
                    // where it can be seen.
                    let all_seen = |c: Color| {
                        points.windows(2).all(|p| {
                            (0..=8u8).all(|part| {
                                let part = f32::from(part) / 8.;
                                let at = |a: f32, b: f32| a + (b - a) * part;
                                let place = (at(p[0].0, p[1].0), at(p[0].1, p[1].1));
                                let under = painted.under(moved(place, t));
                                under.is_some_and(|u| contrast(over(c, u), u) >= LINE_RATIO)
                            })
                        })
                    };
                    stroke.color = if look.is_faint(lifted) && !all_seen(lifted) {
                        readable_color(stroke.color, look.paper, LINE_RATIO, look.ink)
                    } else {
                        lifted
                    };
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
                let place = moved(text.content_box().center(), t);
                let seen = painted.seen(place);
                let readable = |c: Color| match seen {
                    // The panel is a little lighter than the page, so ask for both.
                    Seen::Page(under) if under == look.paper => {
                        readable_color(c, look.panel, TEXT_RATIO, look.ink)
                    }
                    Seen::Page(under) | Seen::Mixed(under) => {
                        readable_color(c, under, TEXT_RATIO, look.ink)
                    }
                    Seen::Own(shape) => look.ink_on(c, shape),
                    Seen::Unknown => c,
                };
                text.color = readable(text.color);
                for color in text.runs.iter_mut().filter_map(|r| r.color.as_mut()) {
                    *color = readable(*color);
                }
            }
            Item::Group {
                transform, items, ..
            } => lift(items, t.pre_concat(*transform), painted),
            Item::Svg(_) | Item::Placeholder { .. } => painted.add_artwork(item, t),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rosoom_core::{TextBox, edit::DiagramSession};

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
        /// Ask it of every line on the colours that it lies on, and not on those
        /// of the page and a panel.
        strict: bool,
    }

    impl Judge {
        fn seen_at(&self, (x, y): (f32, f32), look: Dark) -> Seen {
            // From the bottom to the top, as it is painted.
            let here = self.under.iter().filter(|(b, _)| b.contains(x, y));
            here.fold(Seen::Page(look.paper), |below, (_, seen)| {
                match (*seen, below) {
                    (Seen::Page(c), Seen::Page(b) | Seen::Own(b) | Seen::Mixed(b)) => {
                        Seen::Page(over(c, b))
                    }
                    (Seen::Page(c), Seen::Unknown) => Seen::Page(over(c, look.paper)),
                    (seen, _) => seen,
                }
            })
        }

        fn read(&mut self, items: &[Item], t: Transform, look: Dark) {
            let ratio = |c: Color, under: Color| contrast(over(c, under), under);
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
                            Some(_) => {
                                self.under.push((place, Seen::Unknown));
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
                        let seen = if is_panel(fill, look) {
                            Seen::Page(fill)
                        } else if fill[3] == 255 {
                            Seen::Own(fill)
                        } else {
                            self.seen_at(place.center(), look).below(fill)
                        };
                        self.under.push((place, seen));
                    }
                    Item::Connector { points, stroke } => {
                        let seen: Vec<_> = points
                            .windows(2)
                            .map(|p| {
                                let middle = ((p[0].0 + p[1].0) / 2., (p[0].1 + p[1].1) / 2.);
                                self.seen_at(moved(middle, t), look)
                            })
                            .collect();
                        let on_page = seen.iter().any(|s| matches!(s, Seen::Page(_)));
                        let on_panel = seen.contains(&Seen::Page(look.panel));
                        self.lines += usize::from(on_page);
                        let strict = seen.iter().filter_map(|s| match s {
                            Seen::Page(under) if self.strict => Some((true, *under)),
                            _ => None,
                        });
                        let usual = !self.strict;
                        let usual = [
                            (on_page && usual, look.paper),
                            (on_panel && usual, look.panel),
                        ];
                        for (on, under) in usual.into_iter().chain(strict) {
                            if on && ratio(stroke.color, under) < 3. {
                                self.faults
                                    .push(format!("line {:?} on {under:?}", stroke.color));
                            }
                        }
                    }
                    Item::Text(text) if !text.text.trim().is_empty() => {
                        let place = moved(text.content_box().center(), t);
                        let (Seen::Page(under) | Seen::Own(under) | Seen::Mixed(under)) =
                            self.seen_at(place, look)
                        else {
                            continue;
                        };
                        self.texts += 1;
                        let runs = text.runs.iter().filter_map(|r| r.color);
                        let on_own = matches!(self.seen_at(place, look), Seen::Own(_));
                        for c in runs.chain([text.color]) {
                            if on_own && self.file.contains(&(text.text.clone(), c)) {
                                continue;
                            }
                            if ratio(c, under) < 4.5 {
                                self.faults
                                    .push(format!("text {:?} {c:?} on {under:?}", text.text));
                            }
                        }
                    }
                    Item::Text(_) => {}
                    Item::Group {
                        transform, items, ..
                    } => self.read(items, t.pre_concat(*transform), look),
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
                        judge.read(&on_page(source, look).items, Transform::identity(), look);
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
                        let blank = matches!(a, Some(Fill::Solid(c)) if is_blank(*c));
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
                    let mut judge = Judge {
                        strict: true,
                        ..Default::default()
                    };
                    texts(&page.items, &mut judge.file);
                    judge.read(&dark.items, Transform::identity(), look);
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
                let mut judge = Judge {
                    strict: true,
                    ..Default::default()
                };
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
                let mut judge = Judge {
                    strict: true,
                    ..Default::default()
                };
                judge.read(&dark.items, Transform::identity(), look);
                assert_eq!((judge.texts, judge.faults), (2, vec![]));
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
            let side = |by: u16| {
                let [r, g, b, _] = look.panel;
                let [r, g, b] = [r, g, b].map(|v| (u16::from(v) * by / 255) as u8);
                Fill::Solid([r, g, b, 255])
            };
            let white = cube("#FFFFFF");
            let gray = |v| Fill::Solid([v, v, v, 255]);
            assert_eq!(shown(&white), [gray(255), gray(242), gray(230)]);
            let dark = viewed(&white, look);
            assert_eq!(
                shown(&dark),
                [Fill::Solid(look.panel), side(242), side(230)]
            );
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
