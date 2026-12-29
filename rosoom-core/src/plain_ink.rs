// SPDX-License-Identifier: MPL-2.0
//! Letters whose file names no colour. draw.io paints them black, which cannot
//! be read on a page, a shape or a picture that is dark. There they are white,
//! as draw.io's own are in its dark mode. Where a part of them lies on something
//! dark and another part on something light, they also get a line around them.
//! Only what is shown changes, never the file.
use crate::{
    Color, Fill, FillRule, Item, Page, Path, Shape, SvgTree, TextBox, Transform,
    picture::{contrast, over},
};
use std::collections::HashMap;
use usvg::tiny_skia_path::{PathSegment, Point, Rect};

pub(crate) const BLACK: Color = [0, 0, 0, 255];
const WHITE: Color = [255; 4];
/// What small letters need. White has it wherever black does not.
pub(crate) const TEXT_RATIO: f64 = 4.5;
/// Letters with less than this somewhere get a line around them. It is lower,
/// so that a tone in the middle does not give every label one.
const HALO_RATIO: f64 = 3.;

/// How letters without a colour are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlainInk {
    pub color: Color,
    /// The line around them, where one colour is not enough: see
    /// [`TextBox::halo`].
    pub halo: Option<Color>,
}

impl PlainInk {
    /// draw.io's own look.
    pub(crate) fn is_usual(&self) -> bool {
        self.color[..3] == BLACK[..3] && self.halo.is_none()
    }
}

/// What a page is painted on.
pub(crate) fn paper(background: Option<Color>) -> Color {
    background.map_or(WHITE, |color| over(color, WHITE))
}

/// Whether black letters cannot be read there.
pub(crate) fn is_dark(under: Color) -> bool {
    // This much green is light with any red and blue.
    under[1] < 140 && contrast(BLACK, under) < TEXT_RATIO
}

/// Black or white, whichever can be read there, as clear as the ink was.
pub(crate) fn ink_on(ink: Color, under: Color) -> Color {
    if is_dark(under) {
        [255, 255, 255, ink[3]]
    } else {
        ink
    }
}

/// The line around letters in black or white.
pub(crate) fn around(ink: Color) -> Color {
    let other = if ink[0] == 0 { 255 } else { 0 };
    [other, other, other, ink[3]]
}

/// Give these letters the look they are shown in.
pub(crate) fn settle(page: &mut Page) {
    let paper = paper(page.background);
    // On most pages all is light, and they stay black. This is done for each
    // frame, so it goes over such a page only once.
    if !is_dark(paper) && !needs_look(&mut page.items, true) {
        return;
    }
    let mut under = Some(Under::new(paper));
    for item in &mut page.items {
        walk(item, (Transform::identity(), 1.), &mut under, &mut |_| {});
    }
}

/// The same on another paper than its own. It says which look the first letters
/// of each item have, by the place of the item.
pub(crate) fn settle_on(page: &mut Page, paper: Color) -> Vec<(usize, PlainInk)> {
    let look = is_dark(paper) || needs_look(&mut page.items, false);
    let mut under = look.then(|| Under::new(paper));
    let mut found = Vec::new();
    for (i, item) in page.items.iter_mut().enumerate() {
        let mut first: Option<PlainInk> = None;
        let mut met = |text: &TextBox| {
            let look = first.get_or_insert(PlainInk {
                color: text.color,
                halo: None,
            });
            // A title and what is below it are looked at apart.
            look.halo = look.halo.or(text.halo);
        };
        walk(item, (Transform::identity(), 1.), &mut under, &mut met);
        found.extend(first.map(|look| (i, look)));
    }
    found
}

/// Whether there are letters without a colour, and something before them on
/// which black may not be read. With `settle`, those with nothing of that kind
/// before them are black for good.
fn needs_look(items: &mut [Item], settle: bool) -> bool {
    fn look(items: &mut [Item], settle: bool, risky: &mut bool) -> bool {
        items.iter_mut().any(|item| {
            match item {
                Item::Shape(shape) => {
                    *risky = *risky || shape.fill.as_ref().is_some_and(may_be_dark);
                }
                Item::Svg(_) => *risky = true,
                Item::Text(text) if *risky => return text.plain_ink,
                Item::Text(text) => text.plain_ink &= !settle,
                Item::Group { items, .. } => return look(items, settle, risky),
                Item::Connector { .. } | Item::Shadow(_) | Item::Placeholder { .. } => {}
            }
            false
        })
    }
    look(items, settle, &mut false)
}

fn may_be_dark(fill: &Fill) -> bool {
    let dark = |c: &Color| c[3] > 0 && is_dark(*c);
    match fill {
        Fill::Solid(c) => dark(c),
        Fill::Linear { stops, .. } | Fill::Radial { stops, .. } => {
            stops.iter().any(|(_, c)| dark(c))
        }
        Fill::Hatch {
            foreground,
            background,
            ..
        } => dark(foreground) || dark(background),
        Fill::Image { .. } | Fill::Photo(_) => true,
    }
}

/// What something is painted with.
enum Paint<'a> {
    /// The same everywhere in the shape.
    Tone(&'a Shape, Color),
    /// Another colour at each place of the shape.
    Mixed(&'a Shape, &'a Fill),
    Drawing(&'a SvgTree),
    Blank,
}

/// Something that was painted, with the way from the page back to it.
struct Cover<'a> {
    bounds: Rect,
    /// The same on the page.
    seen: Rect,
    back: Transform,
    opacity: f32,
    paint: Paint<'a>,
}

/// What is painted at a place.
enum Part {
    /// Nothing, so what is below it shows.
    Hole,
    Color(Color),
    /// Something, but not in a colour that is known.
    Unknown(Option<Color>),
}

impl Cover<'_> {
    fn at(&self, mut at: Point, all: &mut Vec<Color>) -> Part {
        self.back.map_point(&mut at);
        let b = self.bounds;
        if !(b.left()..=b.right()).contains(&at.x) || !(b.top()..=b.bottom()).contains(&at.y) {
            return Part::Hole;
        }
        let part = match &self.paint {
            Paint::Tone(shape, color) => {
                if !inside(&shape.path, shape.rule, at) {
                    return Part::Hole;
                }
                Part::Color(*color)
            }
            Paint::Mixed(shape, fill) => {
                if !inside(&shape.path, shape.rule, at) {
                    return Part::Hole;
                }
                color_at(fill, b, at)
            }
            Paint::Drawing(tree) => return drawing_at(tree.root(), at, self.opacity, all),
            Paint::Blank => Part::Color(BLANK),
        };
        match part {
            Part::Color(color) => Part::Color(faded(color, self.opacity)),
            other => other,
        }
    }
}

/// About the colour of a picture that is not there.
const BLANK: Color = [232, 236, 241, 255];

fn faded([r, g, b, a]: Color, opacity: f32) -> Color {
    [r, g, b, (f32::from(a) * opacity).round() as u8]
}

/// The colour of a gradient there, from 0 at its start to 1 at its end.
fn blend(stops: &[(f32, Color)], at: f32) -> Part {
    let next = stops.iter().position(|(place, _)| *place > at);
    let (from, to) = match next {
        Some(0) => (stops.first(), stops.first()),
        Some(i) => (stops.get(i - 1), stops.get(i)),
        None => (stops.last(), stops.last()),
    };
    let (Some((a, from)), Some((b, to))) = (from, to) else {
        return Part::Hole;
    };
    let t = if b > a { (at - a) / (b - a) } else { 0. };
    Part::Color(std::array::from_fn(|i| {
        let (from, to) = (f32::from(from[i]), f32::from(to[i]));
        (from + (to - from) * t).round() as u8
    }))
}

/// The colour of a fill at a place of a shape with these bounds.
fn color_at(fill: &Fill, b: Rect, at: Point) -> Part {
    match fill {
        Fill::Linear { start, end, stops } => {
            let (dx, dy) = (end.0 - start.0, end.1 - start.1);
            let length = dx * dx + dy * dy;
            let along = (at.x - start.0) * dx + (at.y - start.1) * dy;
            blend(stops, if length > 0. { along / length } else { 1. })
        }
        Fill::Radial {
            center,
            radius,
            stops,
        } => {
            let far = (at.x - center.0).hypot(at.y - center.1);
            blend(stops, if *radius > 0. { far / radius } else { 1. })
        }
        Fill::Image {
            width,
            height,
            rgba,
            repeat,
        } => {
            let b = (!repeat).then_some(b);
            pixels_at(rgba, (*width, *height), b, at)
        }
        Fill::Photo(photo) => photo
            .with_pixels(|rgba, w, h| pixels_at(rgba, (w, h), Some(b), at))
            .unwrap_or(Part::Unknown(photo.average())),
        Fill::Solid(_) | Fill::Hatch { .. } => tone(fill).map_or(Part::Hole, Part::Color),
    }
}

/// The colour of a picture around a place, in about the size of a letter. The
/// picture fills its bounds, or without any is repeated from the page's corner.
fn pixels_at(rgba: &[u8], (w, h): (u32, u32), b: Option<Rect>, at: Point) -> Part {
    let (left, top, each_x, each_y) = match b {
        Some(b) if b.width() > 0. && b.height() > 0. => {
            let (x, y) = (w as f32 / b.width(), h as f32 / b.height());
            (b.left(), b.top(), x, y)
        }
        Some(_) => return Part::Hole,
        None => (0., 0., 1., 1.),
    };
    let place = |v: f32, size: u32| {
        let v = v.floor() as i64;
        let size = i64::from(size);
        let v = if b.is_some() {
            v.clamp(0, size - 1)
        } else {
            v.rem_euclid(size)
        };
        v as usize
    };
    if w == 0 || h == 0 {
        return Part::Hole;
    }
    let mut sum = [0u32; 4];
    let mut count = 0;
    for dy in [-3., -1.5, 0., 1.5, 3.] {
        for dx in [-3., -1.5, 0., 1.5, 3.] {
            let x = place((at.x - left + dx) * each_x, w);
            let y = place((at.y - top + dy) * each_y, h);
            let start = (y * w as usize + x) * 4;
            let Some(pixel) = rgba.get(start..start + 4) else {
                continue;
            };
            count += 1;
            for (sum, part) in sum.iter_mut().zip(pixel) {
                *sum += u32::from(*part);
            }
        }
    }
    let [r, g, b, a] = sum;
    if a == 0 {
        return Part::Hole;
    }
    // The pixels have their opacity in them.
    let full = |v: u32| (v * 255 / a).min(255) as u8;
    Part::Color([full(r), full(g), full(b), (a / count) as u8])
}

/// What a drawing shows at a place of it, from the top one down. The colours
/// that can be seen through go to `all`.
fn drawing_at(group: &usvg::Group, at: Point, opacity: f32, all: &mut Vec<Color>) -> Part {
    let opacity = opacity * group.opacity().get();
    for node in group.children().iter().rev() {
        let b = node.abs_bounding_box();
        if !(b.left()..=b.right()).contains(&at.x) || !(b.top()..=b.bottom()).contains(&at.y) {
            continue;
        }
        let part = match node {
            usvg::Node::Group(inner) => drawing_at(inner, at, opacity, all),
            usvg::Node::Text(text) => drawing_at(text.flattened(), at, opacity, all),
            usvg::Node::Image(image) if image.is_visible() => Part::Unknown(None),
            usvg::Node::Image(_) => Part::Hole,
            usvg::Node::Path(path) => path_at(path, at, opacity),
        };
        match part {
            Part::Hole => {}
            Part::Color(color) if color[3] < 255 => all.push(color),
            part => return part,
        }
    }
    Part::Hole
}

fn path_at(path: &usvg::Path, at: Point, opacity: f32) -> Part {
    let Some(fill) = path.fill().filter(|_| path.is_visible()) else {
        return Part::Hole;
    };
    let rule = match fill.rule() {
        usvg::FillRule::NonZero => FillRule::Winding,
        usvg::FillRule::EvenOdd => FillRule::EvenOdd,
    };
    let Some(back) = path.abs_transform().invert() else {
        return Part::Hole;
    };
    let mut at = at;
    back.map_point(&mut at);
    if !inside(path.data(), rule, at) {
        return Part::Hole;
    }
    let mean = |stops: &[usvg::Stop]| {
        let count = stops.len().max(1) as f32;
        let part = |get: &dyn Fn(&usvg::Stop) -> f32| {
            (stops.iter().map(get).sum::<f32>() / count).round() as u8
        };
        [
            part(&|s| f32::from(s.color().red)),
            part(&|s| f32::from(s.color().green)),
            part(&|s| f32::from(s.color().blue)),
            part(&|s| s.opacity().get() * 255.),
        ]
    };
    let color = match fill.paint() {
        usvg::Paint::Color(c) => [c.red, c.green, c.blue, 255],
        usvg::Paint::LinearGradient(g) => mean(g.stops()),
        usvg::Paint::RadialGradient(g) => mean(g.stops()),
        usvg::Paint::Pattern(_) => return Part::Unknown(None),
    };
    Part::Color(faded(color, opacity * fill.opacity().get()))
}

/// The page is looked at in squares of this size.
const SQUARE: f32 = 128.;
/// What takes more squares than this is looked at everywhere.
const MOST_SQUARES: i64 = 64;

/// What was painted so far. A few places are asked for per label and frame, so
/// only what is near them is looked at.
struct Under<'a> {
    paper: Color,
    covers: Vec<Cover<'a>>,
    near: HashMap<(i64, i64), Vec<usize>, crate::edit::ById>,
    wide: Vec<usize>,
    /// How well the inks of the page can be read on its colours, so far.
    known: Vec<([Color; 2], f64)>,
    /// Only room to work in.
    met: Vec<usize>,
}

fn square(x: f32, y: f32) -> (i64, i64) {
    let part = |v: f32| (v / SQUARE).floor().clamp(-1e9, 1e9) as i64;
    (part(x), part(y))
}

impl<'a> Under<'a> {
    fn new(paper: Color) -> Self {
        Self {
            paper,
            covers: Vec::new(),
            near: HashMap::default(),
            wide: Vec::new(),
            known: Vec::new(),
            met: Vec::new(),
        }
    }

    fn add(&mut self, bounds: Rect, (at, opacity): (Transform, f32), paint: Paint<'a>) {
        let (Some(back), Some(seen)) = (at.invert(), bounds.transform(at)) else {
            return;
        };
        let index = self.covers.len();
        self.covers.push(Cover {
            bounds,
            seen,
            back,
            opacity,
            paint,
        });
        let (left, top) = square(seen.left(), seen.top());
        let (right, bottom) = square(seen.right(), seen.bottom());
        if (right - left + 1).saturating_mul(bottom - top + 1) > MOST_SQUARES {
            return self.wide.push(index);
        }
        for x in left..=right {
            for y in top..=bottom {
                self.near.entry((x, y)).or_default().push(index);
            }
        }
    }

    fn at(&self, at: Point) -> Ground {
        let near = self.near.get(&square(at.x, at.y));
        let mut near = near.map_or(&[][..], Vec::as_slice);
        let mut wide = self.wide.as_slice();
        let all = std::iter::from_fn(|| {
            let index = *near.last().max(wide.last())?;
            let list = if near.last() == Some(&index) {
                &mut near
            } else {
                &mut wide
            };
            let all = *list;
            *list = &all[..all.len() - 1];
            Some(index)
        });
        self.ground(all, at)
    }

    /// What is seen at a place of these, from the top one down.
    fn ground(&self, all: impl Iterator<Item = usize>, at: Point) -> Ground {
        let mut seen = Vec::new();
        let (mut known, mut varied) = (true, false);
        for index in all {
            let cover = &self.covers[index];
            let before = seen.len();
            let part = cover.at(at, &mut seen);
            let hole = matches!(part, Part::Hole) && seen.len() == before;
            varied |= !hole && matches!(cover.paint, Paint::Mixed(..) | Paint::Drawing(_));
            match part {
                Part::Hole => {}
                Part::Color(color) if color[3] == 255 && seen.is_empty() => {
                    return Ground {
                        color,
                        known,
                        varied,
                    };
                }
                Part::Color(color) => {
                    seen.push(color);
                    if color[3] == 255 {
                        break;
                    }
                }
                Part::Unknown(color) => {
                    known = false;
                    seen.extend(color);
                    break;
                }
            }
        }
        Ground {
            color: seen.iter().rev().fold(self.paper, |p, f| over(*f, p)),
            known,
            varied,
        }
    }

    /// Find what lies under this box, from the lowest up. False when the box is
    /// so large that looking at each place in it is quicker.
    fn meet(&self, area: Rect, met: &mut Vec<usize>) -> bool {
        met.clear();
        let (left, top) = square(area.left(), area.top());
        let (right, bottom) = square(area.right(), area.bottom());
        if right - left > 2 || bottom - top > 2 {
            return false;
        }
        let meets = |index: &usize| {
            let seen = self.covers[*index].seen;
            seen.left() < area.right()
                && seen.right() > area.left()
                && seen.top() < area.bottom()
                && seen.bottom() > area.top()
        };
        met.extend(self.wide.iter().copied().filter(meets));
        for x in left..=right {
            for y in top..=bottom {
                if let Some(near) = self.near.get(&(x, y)) {
                    met.extend(near.iter().copied().filter(meets));
                }
            }
        }
        if met.len() > 1 {
            met.sort_unstable();
            met.dedup();
        }
        true
    }

    /// The colour under this whole box, if it surely has only one.
    fn even(&self, area: Rect, met: &[usize]) -> Option<Color> {
        let Some(&index) = met.last() else {
            return Some(self.paper);
        };
        let cover = &self.covers[index];
        let Paint::Tone(shape, color) = cover.paint else {
            return None;
        };
        if color[3] < 255 || cover.opacity < 1. {
            return None;
        }
        let area = area.transform(cover.back)?;
        let middle = Point::from_xy(
            (area.left() + area.right()) / 2.,
            (area.top() + area.bottom()) / 2.,
        );
        (!crosses(&shape.path, area) && inside(&shape.path, shape.rule, middle)).then_some(color)
    }

    /// How these letters are shown. This is asked for each label and frame, so
    /// they are only measured where a rough idea of their place does not do.
    fn look(&mut self, text: &TextBox, at: Transform) -> PlainInk {
        let mut met = std::mem::take(&mut self.met);
        let look = self.quick_look(text, at, &mut met);
        self.met = met;
        look.unwrap_or_else(|| self.close_look(text, at))
    }

    fn quick_look(
        &mut self,
        text: &TextBox,
        at: Transform,
        met: &mut Vec<usize>,
    ) -> Option<PlainInk> {
        let most = text.letters_most();
        let area = Rect::from_xywh(most.x, most.y, most.w, most.h)?.transform(at)?;
        // Most labels come right after their own shape, which covers all else.
        let own = self.covers.len().checked_sub(1);
        let own = own.filter(|index| holds(self.covers[*index].seen, area));
        let mut color = own.and_then(|index| self.even(area, &[index]));
        if color.is_none() {
            if !self.meet(area, met) {
                return None;
            }
            color = self.even(area, met);
        }
        if let Some(color) = color {
            return Some(PlainInk {
                color: self.ink_on(text.color, color),
                halo: None,
            });
        }
        // Where some letters surely are, there may be something else already.
        let least = text.letters_least()?;
        let seen = |under: &Self, across: f32, down: f32| {
            let mut place = Point::from_xy(least.x + least.w * across, least.y + least.h * down);
            at.map_point(&mut place);
            under.ground(met.iter().rev().copied(), place)
        };
        let middle = seen(self, 0.5, 0.5);
        let color = self.ink_on(text.color, middle.color);
        let halo = Some(PlainInk {
            color,
            halo: Some(around(color)),
        });
        if !self.reads(color, &middle) {
            return halo;
        }
        for down in [0.25, 0.75] {
            for across in [0.06, 0.94] {
                let ground = seen(self, across, down);
                if !self.reads(color, &ground) {
                    return halo;
                }
            }
        }
        None
    }

    fn close_look(&mut self, text: &TextBox, at: Transform) -> PlainInk {
        let ((x, y), area) = text.letters_place();
        let seen = |under: &Self, x: f32, y: f32| {
            let mut place = Point::from_xy(x, y);
            at.map_point(&mut place);
            under.at(place)
        };
        let middle = seen(self, x, y);
        let color = self.ink_on(text.color, middle.color);
        // Whether they can be read at each of these parts of their box, and
        // whether other parts can be another colour.
        let mut look = |across: &[f32], down: &[f32]| {
            let mut varied = false;
            let clear = down.iter().all(|y| {
                across.iter().all(|x| {
                    let ground = seen(self, area.x + area.w * x, area.y + area.h * y);
                    varied |= ground.varied;
                    self.reads(color, &ground)
                })
            });
            (clear, varied)
        };
        let mut clear = true;
        if area.w > 0. && area.h > 0. && !text.text.trim().is_empty() {
            // Most labels lie on one colour. A picture is looked at more closely.
            let varied;
            (clear, varied) = look(&[0.06, 0.5, 0.94], &[0.25, 0.75]);
            if clear && (varied || middle.varied) {
                let across = [0.06, 0.2, 0.35, 0.5, 0.65, 0.8, 0.94];
                (clear, _) = look(&across, &[0.2, 0.5, 0.8]);
            }
        }
        clear &= self.reads(color, &middle);
        PlainInk {
            color,
            halo: (!clear).then(|| around(color)),
        }
    }

    /// A page has few colours, and working this out takes long.
    fn contrast(&mut self, ink: Color, paper: Color) -> f64 {
        let known = self.known.iter().find(|(pair, _)| *pair == [ink, paper]);
        if let Some((_, contrast)) = known {
            return *contrast;
        }
        let found = contrast(ink, paper);
        if self.known.len() >= 16 {
            self.known.clear();
        }
        self.known.push(([ink, paper], found));
        found
    }

    /// [`ink_on`], without working it out again.
    fn ink_on(&mut self, ink: Color, under: Color) -> Color {
        if under[1] < 140 && self.contrast(BLACK, under) < TEXT_RATIO {
            [255, 255, 255, ink[3]]
        } else {
            ink
        }
    }

    /// Whether letters in this colour do without a line around them there.
    fn reads(&mut self, [r, g, b, _]: Color, ground: &Ground) -> bool {
        ground.known && self.contrast([r, g, b, 255], ground.color) >= HALO_RATIO
    }
}

/// Whether all of a box lies in another one.
fn holds(outer: Rect, inner: Rect) -> bool {
    outer.left() <= inner.left()
        && outer.right() >= inner.right()
        && outer.top() <= inner.top()
        && outer.bottom() >= inner.bottom()
}

/// Whether the outline of a shape may run through a box.
fn crosses(path: &Path, area: Rect) -> bool {
    let apart = |ends: &[Point]| {
        ends.iter().all(|p| p.x <= area.left())
            || ends.iter().all(|p| p.x >= area.right())
            || ends.iter().all(|p| p.y <= area.top())
            || ends.iter().all(|p| p.y >= area.bottom())
    };
    let (mut start, mut last) = (Point::zero(), Point::zero());
    for segment in path.segments() {
        // A curve is between its points.
        let clear = match segment {
            PathSegment::MoveTo(p) => {
                let clear = apart(&[last, start]);
                (start, last) = (p, p);
                clear
            }
            PathSegment::LineTo(p) => apart(&[std::mem::replace(&mut last, p), p]),
            PathSegment::QuadTo(b, p) => apart(&[std::mem::replace(&mut last, p), b, p]),
            PathSegment::CubicTo(b, c, p) => apart(&[std::mem::replace(&mut last, p), b, c, p]),
            PathSegment::Close => apart(&[std::mem::replace(&mut last, start), start]),
        };
        if !clear {
            return true;
        }
    }
    !apart(&[last, start])
}

/// What a place looks like.
#[derive(Debug, PartialEq)]
struct Ground {
    color: Color,
    /// False on a picture that cannot be read.
    known: bool,
    /// A gradient or a picture, which can be another colour close by.
    varied: bool,
}

/// Whether a place is in the outline of a shape, not only in its box.
fn inside(path: &Path, rule: FillRule, at: Point) -> bool {
    // How often a line to the right of the place meets the outline.
    let mut turns = 0;
    let mut leg = |a: Point, b: Point| {
        if (a.y <= at.y) != (b.y <= at.y) && a.x + (at.y - a.y) / (b.y - a.y) * (b.x - a.x) > at.x {
            turns += if b.y > a.y { 1 } else { -1 };
        }
    };
    let (mut start, mut last) = (Point::zero(), Point::zero());
    for segment in path.segments() {
        let ends = match segment {
            PathSegment::MoveTo(p) => {
                leg(last, start);
                (start, last) = (p, p);
                continue;
            }
            PathSegment::LineTo(p) => {
                leg(last, p);
                last = p;
                continue;
            }
            PathSegment::Close => {
                leg(last, start);
                last = start;
                continue;
            }
            // The same curve with four points.
            PathSegment::QuadTo(b, c) => {
                let near = |p: Point| {
                    Point::from_xy(p.x + (b.x - p.x) * 2. / 3., p.y + (b.y - p.y) * 2. / 3.)
                };
                [last, near(last), near(c), c]
            }
            PathSegment::CubicTo(b, c, d) => [last, b, c, d],
        };
        // A curve is between its points, so this one is above or below the place.
        if ends.iter().all(|p| p.y <= at.y) || ends.iter().all(|p| p.y > at.y) {
            last = ends[3];
            continue;
        }
        for step in 1..=8u8 {
            let t = f32::from(step) / 8.;
            let u = 1. - t;
            let parts = [u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t];
            let mut to = Point::zero();
            for (end, part) in ends.iter().zip(parts) {
                to.x += end.x * part;
                to.y += end.y * part;
            }
            leg(last, to);
            last = to;
        }
    }
    leg(last, start);
    match rule {
        FillRule::Winding => turns != 0,
        FillRule::EvenOdd => turns % 2 != 0,
    }
}

/// The colour of a fill that has one everywhere.
fn tone(fill: &Fill) -> Option<Color> {
    match fill {
        Fill::Solid(c) => Some(*c),
        // Its lines are thinner than letters.
        Fill::Hatch {
            foreground,
            background,
            tile,
        } => Some(crate::hatch::mean(*foreground, *background, tile)),
        _ => None,
    }
}

/// `met` gets the letters that have a look now.
fn walk<'a>(
    item: &'a mut Item,
    (at, opacity): (Transform, f32),
    under: &mut Option<Under<'a>>,
    met: &mut impl FnMut(&TextBox),
) {
    match item {
        Item::Shape(shape) => {
            let shape: &Shape = shape;
            if let (Some(under), Some(fill)) = (under, &shape.fill) {
                let paint = match tone(fill) {
                    Some([.., 0]) => return,
                    Some(color) => Paint::Tone(shape, color),
                    None => Paint::Mixed(shape, fill),
                };
                under.add(shape.path.bounds(), (at, opacity), paint);
            }
        }
        Item::Text(text) if text.plain_ink => {
            text.plain_ink = false;
            if let Some(under) = under {
                let look = under.look(text, at);
                (text.color, text.halo) = (look.color, look.halo);
            }
            met(text);
        }
        Item::Group {
            transform,
            items,
            opacity: own,
            ..
        } => {
            let inner = (at.pre_concat(*transform), opacity * *own);
            for item in items {
                walk(item, inner, under, met);
            }
        }
        Item::Svg(tree) => {
            let size = tree.size();
            let bounds = Rect::from_xywh(0., 0., size.width(), size.height());
            if let (Some(under), Some(bounds)) = (under, bounds) {
                under.add(bounds, (at, opacity), Paint::Drawing(tree));
            }
        }
        Item::Placeholder { bounds: b, .. } => {
            let bounds = Rect::from_xywh(b.x, b.y, b.w, b.h);
            if let (Some(under), Some(bounds)) = (under, bounds) {
                under.add(bounds, (at, opacity), Paint::Blank);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PathBuilder, PresetPathFill};

    /// Every frame of a drag asks for every label. Each looks at what is near
    /// it, however much there is on the page.
    #[test]
    fn a_label_looks_only_at_what_is_near_it() {
        let shapes: Vec<_> = (0..5000u16)
            .map(|i| {
                let (x, y) = (f32::from(i % 50) * 75., f32::from(i / 50) * 50.);
                Shape {
                    role: PresetPathFill::Normal,
                    rule: FillRule::Winding,
                    path: PathBuilder::from_rect(Rect::from_xywh(x, y, 64., 36.).unwrap()),
                    fill: Some(Fill::Solid([255; 4])),
                    stroke: None,
                }
            })
            .collect();
        let mut under = Under::new(BLACK);
        for shape in &shapes {
            let at = (Transform::identity(), 1.);
            under.add(shape.path.bounds(), at, Paint::Tone(shape, WHITE));
        }
        assert!(under.wide.is_empty());
        let most = under.near.values().map(Vec::len).max();
        assert!(most.is_some_and(|most| most <= 20), "{most:?}");
        assert_eq!(under.at(Point::from_xy(80., 60.)).color, WHITE);
        assert_eq!(under.at(Point::from_xy(70., 60.)).color, BLACK);
    }

    /// Most labels are settled without measuring them, and all of them as if
    /// they had been measured.
    #[test]
    fn a_quick_look_says_what_a_close_one_says() {
        let round = |x: f32, y: f32| {
            let (r, b) = (x + 90., y + 40.);
            let mut path = PathBuilder::new();
            path.move_to(x + 8., y);
            path.line_to(r - 8., y);
            path.quad_to(r, y, r, y + 8.);
            path.line_to(r, b - 8.);
            path.quad_to(r, b, r - 8., b);
            path.line_to(x + 8., b);
            path.quad_to(x, b, x, b - 8.);
            path.line_to(x, y + 8.);
            path.quad_to(x, y, x + 8., y);
            path.close();
            path.finish().unwrap()
        };
        let shapes: Vec<_> = (0..60u16)
            .map(|i| Shape {
                role: PresetPathFill::Normal,
                rule: FillRule::Winding,
                path: round(f32::from(i % 10) * 120., f32::from(i / 10) * 70.),
                fill: Some(Fill::Solid([255; 4])),
                stroke: None,
            })
            .collect();
        for paper in [BLACK, [240, 240, 240, 255]] {
            let mut under = Under::new(paper);
            for (i, shape) in shapes.iter().enumerate() {
                let color = if i % 3 == 0 { [20, 40, 60, 255] } else { WHITE };
                let at = (Transform::identity(), 1.);
                under.add(shape.path.bounds(), at, Paint::Tone(shape, color));
            }
            let (mut quick, mut lines) = (0, 0);
            for i in 0..400u16 {
                // One in two is the label of a shape, the others lie anywhere.
                let bounds = if i % 2 == 0 {
                    let i = i / 2 % 60;
                    let (x, y) = (f32::from(i % 10) * 120., f32::from(i / 10) * 70.);
                    crate::Box2::new(x, y, 90., 40.)
                } else {
                    crate::Box2::new(f32::from(i * 37 % 1100), f32::from(i * 13 % 400), 80., 30.)
                };
                let text = TextBox {
                    bounds,
                    text: ["Plan", "الخطة", "Yes"][usize::from(i) % 3].into(),
                    size: 12.,
                    align: crate::Align::Center,
                    anchor: crate::Anchor::Middle,
                    plain_ink: true,
                    ..Default::default()
                };
                let at = Transform::identity();
                let close = under.close_look(&text, at);
                let Some(look) = under.quick_look(&text, at, &mut Vec::new()) else {
                    continue;
                };
                quick += 1;
                lines += usize::from(look.halo.is_some());
                assert_eq!(look.color, close.color, "{text:?}");
                if look.halo.is_none() || i % 2 == 0 {
                    assert_eq!(look, close, "{text:?}");
                }
            }
            assert!(quick > 200 && lines > 5, "{quick} {lines}");
        }
    }

    fn at(fill: &Fill, x: f32, y: f32) -> Option<Color> {
        let bounds = Rect::from_xywh(10., 20., 100., 40.).unwrap();
        match color_at(fill, bounds, Point::from_xy(x, y)) {
            Part::Color(color) => Some(color),
            _ => None,
        }
    }

    #[test]
    fn a_gradient_has_its_own_colour_at_each_place() {
        let stops = vec![(0., WHITE), (0.5, [100, 0, 0, 255]), (1., BLACK)];
        let line = Fill::Linear {
            start: (10., 0.),
            end: (110., 0.),
            stops: stops.clone(),
        };
        assert_eq!(at(&line, 0., 30.), Some(WHITE));
        assert_eq!(at(&line, 60., 30.), Some([100, 0, 0, 255]));
        assert_eq!(at(&line, 85., 50.), Some([50, 0, 0, 255]));
        assert_eq!(at(&line, 300., 30.), Some(BLACK));
        let round = Fill::Radial {
            center: (60., 40.),
            radius: 50.,
            stops,
        };
        assert_eq!(at(&round, 60., 40.), Some(WHITE));
        assert_eq!(at(&round, 60., 65.), Some([100, 0, 0, 255]));
        assert_eq!(at(&round, 60., 95.), Some(BLACK));
        let none = Fill::Linear {
            start: (0., 0.),
            end: (0., 0.),
            stops: vec![],
        };
        assert_eq!(at(&none, 60., 40.), None);
    }

    #[test]
    fn a_picture_has_the_colour_of_its_pixels() {
        // Black on the left, and red that is half seen through on the right.
        let rgba: Vec<u8> = [[0, 0, 0, 255], [128, 0, 0, 128]].concat();
        let picture = |repeat| Fill::Image {
            width: 2,
            height: 1,
            rgba: rgba.clone().into(),
            repeat,
        };
        assert_eq!(at(&picture(false), 30., 40.), Some(BLACK));
        assert_eq!(at(&picture(false), 90., 40.), Some([255, 0, 0, 128]));
        // Repeated it is a mix of both.
        assert!(at(&picture(true), 90., 40.).unwrap()[3] > 128);
        let clear = Fill::Image {
            width: 1,
            height: 1,
            rgba: vec![0; 4].into(),
            repeat: false,
        };
        assert_eq!(at(&clear, 30., 40.), None);
        // One whose pixels are missing is no reason to stop.
        let broken = Fill::Image {
            width: 9,
            height: 9,
            rgba: vec![].into(),
            repeat: false,
        };
        assert_eq!(at(&broken, 30., 40.), None);
    }
}
