// SPDX-License-Identifier: MPL-2.0
//! Bounded CPU renderer. Keeps page coordinates independent of device scale.
use anyhow::{Context, Result, ensure};
pub use resvg::tiny_skia as sk;
use rosoom_core::*;
use sk::{FillRule, Mask, Paint, Pixmap, Point, SpreadMode};
mod grid;
mod hatch;
mod ink;
mod links;
mod page;
mod patch;
mod pdf;
pub use ink::{drawio_bounds, ink_bounds};
pub use links::word_links;
mod picture;
mod sharp;
mod text;
mod words;
pub use nosos_text::{FontRegistry, Glyph, Line};
pub use page::{Drawn, Ink, Pen, Surface, draw_page};
pub use patch::{Parts, changed_places};
pub use pdf::{export_pdf, figure_start, pdf_uri};
pub use picture::{
    LONGEST_SIDE, editable_svg, picture, picture_encoded, picture_gif, picture_png, picture_region,
    png_with_diagram,
};
pub use text::LocalText;

#[cfg(not(target_arch = "wasm32"))]
pub fn interactive_html(
    session: &rosoom_core::edit::DiagramSession,
    rtl: bool,
) -> anyhow::Result<String> {
    rosoom_core::write::interactive_html(session, &LocalText, rtl)
}
pub use words::page_words;
const PIXELS: u64 = 8_388_608;
fn rgba([r, g, b, a]: Color) -> sk::Color {
    sk::Color::from_rgba8(r, g, b, a)
}
fn point((x, y): (f32, f32)) -> Point {
    Point::from_xy(x, y)
}
/// The complete or partial attachment preview. A partial raster omits the
/// items whose work exceeded the remaining preview allowance.
#[derive(Debug)]
pub struct Preview {
    pub pixmap: Pixmap,
    pub partial: bool,
}

#[derive(Debug)]
struct WorkLimit;
impl std::fmt::Display for WorkLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("preview work limit")
    }
}
impl std::error::Error for WorkLimit {}

/// Whether a page was not drawn because that would take too much work.
pub fn is_too_much_work(error: &anyhow::Error) -> bool {
    error.is::<WorkLimit>()
}

// Work is counted in nominal nanoseconds, measured on an optimized build:
// per-sample shader cost, per-scanline active edges and per-call path setup.
const WORK: f64 = 8.0e8;
// A page that has to be whole gets this many times as much. The work of short
// labels is counted well above what they take, and a page of many must not be
// refused for it.
const WHOLE: usize = 4;
// Largest amount of work between two cancellation polls.
const BAND: f32 = 6.0e6;
// Each band walks the whole path again.
const POINTS: usize = 150_000;
const POINT: f32 = 120.;
const SOLID: f32 = 2.;
const BLEND: f32 = 15.;
const PATTERN: f32 = 20.;
const IMAGE: f32 = 60.;
const COMPOSITE: f32 = 22.;
const HAIRLINE: f32 = 550.;
// Shaping and outlining one byte of label text.
const LAYOUT: f64 = 20000.;
const STOPS: usize = 256;
fn gradient_cost(stops: usize, conical: bool) -> f32 {
    28. + stops as f32 * if conical { 1.3 } else { 0.3 }
}
// Keep the end stops and an even selection of the others.
fn sample<T: Copy>(stops: &[T], limit: usize) -> Vec<T> {
    if stops.len() <= limit {
        return stops.to_vec();
    }
    (0..limit)
        .map(|i| stops[i * (stops.len() - 1) / (limit - 1)])
        .collect()
}
// Levels of gradient detail, tried in turn until one fits the allowance:
// all stops up to the cap, a coarse selection, then one flat colour.
const DETAIL: [usize; 3] = [STOPS, 16, 0];
fn svg_cost(p: &usvg::Paint, alpha: f32, detail: usize) -> f32 {
    let base = |g: &usvg::BaseGradient, conical| {
        if detail == 0 {
            BLEND
        } else {
            gradient_cost(g.stops().len().min(detail), conical)
        }
    };
    match p {
        usvg::Paint::LinearGradient(g) => base(g, false),
        usvg::Paint::RadialGradient(g) => base(
            g,
            g.fr().get() != 0. || g.fx() != g.cx() || g.fy() != g.cy(),
        ),
        usvg::Paint::Color(_) if alpha >= 1. => SOLID,
        usvg::Paint::Color(_) => BLEND,
        usvg::Paint::Pattern(_) => PATTERN,
    }
}
// Translate usvg's resolved user-space paints to tiny-skia, preserving the
// paint order, antialiasing, gradient coordinates and stop alpha used by resvg.
fn svg_paint(
    value: &usvg::Paint,
    alpha: usvg::Opacity,
    aa: bool,
    fold: f32,
    detail: usize,
) -> Option<Paint<'static>> {
    let mut paint = Paint {
        anti_alias: aa,
        ..Default::default()
    };
    let stop = |s: &usvg::Stop| {
        let c = s.color();
        rgba([c.red, c.green, c.blue, (s.opacity() * alpha).to_u8()])
    };
    let gradient = |g: &usvg::BaseGradient| {
        let spread = match g.spread_method() {
            usvg::SpreadMethod::Pad => SpreadMode::Pad,
            usvg::SpreadMethod::Repeat => SpreadMode::Repeat,
            usvg::SpreadMethod::Reflect => SpreadMode::Reflect,
        };
        let stops = sample(g.stops(), detail.max(2))
            .iter()
            .map(|s| sk::GradientStop::new(s.offset().get(), stop(s)))
            .collect::<Vec<_>>();
        (spread, stops)
    };
    match value {
        usvg::Paint::Color(c) => paint.set_color_rgba8(c.red, c.green, c.blue, alpha.to_u8()),
        usvg::Paint::LinearGradient(g) if detail == 0 => {
            paint.set_color(stop(g.stops().get(g.stops().len() / 2)?))
        }
        usvg::Paint::RadialGradient(g) if detail == 0 => {
            paint.set_color(stop(g.stops().get(g.stops().len() / 2)?))
        }
        usvg::Paint::LinearGradient(g) => {
            let (mode, stops) = gradient(g);
            paint.shader = sk::LinearGradient::new(
                point((g.x1(), g.y1())),
                point((g.x2(), g.y2())),
                stops,
                mode,
                g.transform(),
            )?;
        }
        usvg::Paint::RadialGradient(g) => {
            let (mode, stops) = gradient(g);
            paint.shader = sk::RadialGradient::new(
                point((g.fx(), g.fy())),
                g.fr().get(),
                point((g.cx(), g.cy())),
                g.r().get(),
                stops,
                mode,
                g.transform(),
            )?;
        }
        usvg::Paint::Pattern(_) => return None,
    }
    paint.shader.apply_opacity(fold);
    Some(paint)
}
// tiny-skia draws these strokes with its hairline rasterizer.
fn hairline(aa: bool, width: f32, mut t: Transform) -> bool {
    if width == 0. {
        return true;
    }
    if !aa {
        return false;
    }
    t.tx = 0.;
    t.ty = 0.;
    let mut p = [Point::from_xy(width, 0.), Point::from_xy(0., width)];
    t.map_points(&mut p);
    let len = |p: Point| {
        let (x, y) = (p.x.abs(), p.y.abs());
        x.max(y) + x.min(y) / 2.
    };
    len(p[0]) <= 1. && len(p[1]) <= 1.
}
/// The width of such a stroke in pixels, as tiny-skia takes it.
fn thin_width(width: f32, mut t: Transform) -> f32 {
    t.tx = 0.;
    t.ty = 0.;
    let mut p = [Point::from_xy(width, 0.), Point::from_xy(0., width)];
    t.map_points(&mut p);
    let len = |p: Point| {
        let (x, y) = (p.x.abs(), p.y.abs());
        x.max(y) + x.min(y) / 2.
    };
    ((len(p[0]) + len(p[1])) / 2.).min(1.)
}
// Visit each segment with its start point and control polygon.
fn walk(path: &Path, mut f: impl FnMut(&[Point])) {
    use usvg::tiny_skia_path::PathSegment::*;
    let mut start = Point::default();
    let mut prev = start;
    for seg in path.segments() {
        match seg {
            MoveTo(p) => {
                start = p;
                prev = p
            }
            LineTo(p) => {
                f(&[prev, p]);
                prev = p
            }
            QuadTo(a, b) => {
                f(&[prev, a, b]);
                prev = b
            }
            CubicTo(a, b, c) => {
                f(&[prev, a, b, c]);
                prev = c
            }
            Close => {
                f(&[prev, start]);
                prev = start
            }
        }
    }
}
// A source of per-scanline work.
enum Load<'a> {
    // Edges that stay active on every scanline they cross.
    Edges(&'a Path),
    // Ink along a path: cost per device pixel of length and per segment.
    Ink {
        path: &'a Path,
        length: f32,
        join: f32,
        pad: f32,
    },
}
fn box_rect(b: Box2) -> Option<sk::Rect> {
    sk::Rect::from_xywh(b.x, b.y, b.w, b.h)
}
fn group_bounds(items: &[Item], tr: Transform, depth: u8) -> Option<sk::Rect> {
    if depth > 64 {
        return None;
    }
    let mut out: Option<sk::Rect> = None;
    for i in items {
        let stroke_bounds = |r: sk::Rect, s: &Stroke| {
            let pad = s.width
                * s.miter.clamp(1., 32.).max(if s.start_arrow || s.end_arrow {
                    2. * s.arrow_size
                } else {
                    1.
                });
            sk::Rect::from_ltrb(
                r.left() - pad,
                r.top() - pad,
                r.right() + pad,
                r.bottom() + pad,
            )
        };
        let r = match i {
            Item::Text(t) => box_rect(t.clip_box()),
            Item::Placeholder { bounds, .. } => patch::placeholder_reach(*bounds),
            Item::Svg(t) => Some(t.root().stroke_bounding_box()),
            Item::Shadow(items) => group_bounds(items, Transform::identity(), depth + 1),
            Item::Group {
                items, transform, ..
            } => group_bounds(items, *transform, depth + 1),
            Item::Shape(s) => {
                let r = s.path.bounds();
                if let Some(st) = &s.stroke {
                    stroke_bounds(r, st)
                } else {
                    Some(r)
                }
            }
            Item::Connector { points, stroke } => {
                let mut l = f32::INFINITY;
                let mut top = l;
                let mut r = -l;
                let mut b = r;
                for &(x, y) in points {
                    l = l.min(x);
                    top = top.min(y);
                    r = r.max(x);
                    b = b.max(y)
                }
                sk::Rect::from_ltrb(l, top, r, b).and_then(|r| stroke_bounds(r, stroke))
            }
        };
        if let Some(b) = r.and_then(|b| b.transform(tr)) {
            out = Some(if let Some(a) = out {
                a.join(&b).unwrap_or(a)
            } else {
                b
            })
        }
    }
    out
}
/// Fit a page, centering it on an opaque white canvas.
pub fn render(p: &Page, w: u32, h: u32, text: &dyn TextEngine) -> Result<Pixmap> {
    let scale = (w as f32 / p.width).min(h as f32 / p.height);
    let tr = Transform::from_row(
        scale,
        0.,
        0.,
        scale,
        (w as f32 - p.width * scale) / 2.,
        (h as f32 - p.height * scale) / 2.,
    );
    viewport(p, w, h, tr, text)
}
/// Convert the viewer's Visio pages without painting paper behind each shape.
pub fn visio_copy<'a>(pages: impl Iterator<Item = &'a Page>) -> Result<edit::DiagramSession> {
    convert_visio(pages, false)
}
pub fn edit_visio<'a>(pages: impl Iterator<Item = &'a Page>) -> Result<edit::DiagramSession> {
    convert_visio(pages, true)
}
fn convert_visio<'a>(
    pages: impl Iterator<Item = &'a Page>,
    live: bool,
) -> Result<edit::DiagramSession> {
    let mut room = 32 * 1024 * 1024u64;
    edit::DiagramSession::convert_visio(pages, live, |part, fallback| {
        let Some(r) = ink_bounds(part, &LocalText) else {
            return Ok((fallback, vec![]));
        };
        let x = r.left().floor() - 1.;
        let y = r.top().floor() - 1.;
        let width = r.right().ceil() + 1. - x;
        let height = r.bottom().ceil() + 1. - y;
        let scale = (2048. / width.max(height)).min(1.);
        let w = (width * scale).ceil() as u32;
        let h = (height * scale).ceil() as u32;
        room = room
            .checked_sub(u64::from(w) * u64::from(h))
            .context("picture limit")?;
        let tr = Transform::from_row(scale, 0., 0., scale, -x * scale, -y * scale);
        let pixels = render_whole(part, w, h, tr, &LocalText, &|| false)?;
        Ok((
            Box2::new(x, y, w as f32 / scale, h as f32 / scale),
            pixels.encode_png()?,
        ))
    })
}

/// Render a transformed view without allocating the full zoomed document.
pub fn viewport(p: &Page, w: u32, h: u32, tr: Transform, text: &dyn TextEngine) -> Result<Pixmap> {
    viewport_cancellable(p, w, h, tr, text, &|| false)
}
/// Stop between display items when the host supersedes a viewport.
pub fn viewport_cancellable(
    p: &Page,
    w: u32,
    h: u32,
    tr: Transform,
    text: &dyn TextEngine,
    cancel: &dyn Fn() -> bool,
) -> Result<Pixmap> {
    Ok(viewport_report(p, w, h, tr, text, cancel)?.pixmap)
}
/// Render with a visible truncation signal. Cancellation remains an error.
pub fn viewport_report(
    p: &Page,
    w: u32,
    h: u32,
    tr: Transform,
    text: &dyn TextEngine,
    cancel: &dyn Fn() -> bool,
) -> Result<Preview> {
    let canvas = Canvas {
        background: Some([255; 4]),
        room: 1,
        beside: false,
    };
    paint_viewport(p, w, h, tr, text, cancel, canvas)
}
/// Render editor content over the workspace grid.
pub fn render_surface(
    p: &Page,
    w: u32,
    h: u32,
    tr: Transform,
    text: &dyn TextEngine,
    cancel: &dyn Fn() -> bool,
    transparent: bool,
) -> Result<Preview> {
    let canvas = Canvas {
        background: (!transparent).then_some([255; 4]),
        room: 1,
        beside: false,
    };
    paint_viewport(p, w, h, tr, text, cancel, canvas)
}
/// Render a page that is of no use with parts left out, such as one that is
/// being edited. It may take more work, and is an error when it takes too much.
pub fn render_whole(
    p: &Page,
    w: u32,
    h: u32,
    tr: Transform,
    text: &dyn TextEngine,
    cancel: &dyn Fn() -> bool,
) -> Result<Pixmap> {
    let canvas = Canvas {
        background: None,
        room: WHOLE,
        beside: false,
    };
    let output = paint_viewport(p, w, h, tr, text, cancel, canvas)?;
    ensure!(!output.partial, WorkLimit);
    Ok(output.pixmap)
}
/// Render one of several pictures that are shown side by side: each line goes
/// on from one into the next without a step. Their transforms may differ only
/// by whole pixels. Something may be left out only when it `may_be_partial`.
pub fn render_tile(
    p: &Page,
    w: u32,
    h: u32,
    tr: Transform,
    text: &dyn TextEngine,
    cancel: &dyn Fn() -> bool,
    may_be_partial: bool,
) -> Result<Preview> {
    let canvas = Canvas {
        background: None,
        room: if may_be_partial { 1 } else { WHOLE },
        beside: true,
    };
    let output = paint_viewport(p, w, h, tr, text, cancel, canvas)?;
    ensure!(may_be_partial || !output.partial, WorkLimit);
    Ok(output)
}
/// What a page is drawn on, and how many times the usual work it may take.
struct Canvas {
    background: Option<Color>,
    room: usize,
    /// Others are shown beside it: see [`grid`].
    beside: bool,
}
fn paint_viewport(
    p: &Page,
    w: u32,
    h: u32,
    tr: Transform,
    text: &dyn TextEngine,
    cancel: &dyn Fn() -> bool,
    canvas: Canvas,
) -> Result<Preview> {
    let paint = || {
        ensure!(
            w <= 8192 && h <= 8192 && u64::from(w) * u64::from(h) <= PIXELS && tr.is_valid(),
            "invalid viewport"
        );
        if canvas.beside {
            return paint_beside(p, w, h, tr, text, cancel, &canvas);
        }
        paint_canvas(p, w, h, tr, text, cancel, &canvas)
    };

    #[cfg(panic = "unwind")]
    {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(paint))
            .map_err(|_| anyhow::anyhow!("rasterizer rejected geometry"))?
    }
    // Abort builds (including default wasm32-unknown-unknown) cannot catch panics.
    #[cfg(not(panic = "unwind"))]
    paint()
}
/// Put `from` on `to` with its left and top there, as far as it fits. Skip so
/// many of its columns and rows.
fn put_pixels(from: &Pixmap, skip: u32, to: &mut Pixmap, (left, top): (u32, u32)) {
    let (stride, wide) = (4 * from.width() as usize, 4 * to.width() as usize);
    let skip = skip as usize;
    let w = (stride - 8 * skip).min(wide - 4 * left as usize);
    let rows = from.data().chunks_exact(stride).skip(skip);
    let height = from.height() as usize - 2 * skip;
    let into = to
        .data_mut()
        .chunks_exact_mut(wide)
        .skip(top as usize)
        .take(height);
    for (to, from) in into.zip(rows) {
        let left = 4 * left as usize;
        to[left..left + w].copy_from_slice(&from[4 * skip..4 * skip + w]);
    }
}
/// Paint with a margin that is then left out, and in two parts when the
/// rasterizer does not take one that large.
fn paint_beside(
    p: &Page,
    w: u32,
    h: u32,
    tr: Transform,
    text: &dyn TextEngine,
    cancel: &dyn Fn() -> bool,
    canvas: &Canvas,
) -> Result<Preview> {
    let mut pixmap = Pixmap::new(w, h).context("empty canvas")?;
    if w.max(h) > grid::SIDE {
        let (x, y) = if w > h { (w / 2, 0) } else { (0, h / 2) };
        let mut partial = false;
        let first = (0, 0, if x > 0 { x } else { w }, if y > 0 { y } else { h });
        for (left, top, w, h) in [first, (x, y, w - x, h - y)] {
            let there = tr.post_translate(-(left as f32), -(top as f32));
            let part = paint_beside(p, w, h, there, text, cancel, canvas)?;
            put_pixels(&part.pixmap, 0, &mut pixmap, (left, top));
            partial |= part.partial;
        }
        return Ok(Preview { pixmap, partial });
    }
    let more = grid::MARGIN;
    let there = tr.post_translate(more as f32, more as f32);
    let large = paint_canvas(p, w + 2 * more, h + 2 * more, there, text, cancel, canvas)?;
    put_pixels(&large.pixmap, more, &mut pixmap, (0, 0));
    Ok(Preview {
        pixmap,
        partial: large.partial,
    })
}
fn paint_canvas(
    p: &Page,
    w: u32,
    h: u32,
    tr: Transform,
    text: &dyn TextEngine,
    cancel: &dyn Fn() -> bool,
    canvas: &Canvas,
) -> Result<Preview> {
    let mut pix = Pixmap::new(w, h).context("empty canvas")?;
    if let Some(color) = canvas.background {
        pix.fill(rgba(color));
    }
    if let Some(bg) = p.background
        && let Some(rect) = sk::Rect::from_xywh(0., 0., p.width, p.height)
    {
        let mut paint = Paint::default();
        paint.set_color(rgba(bg));
        pix.fill_rect(rect, &paint, tr, None);
    }
    let mut painter = Painter {
        pix: &mut pix,
        text,
        budget: 2_000_000 * canvas.room,
        work: WORK * canvas.room as f64,
        spare: (200_000, WORK / 4.),
        partial: false,
        clip_depth: 0,
        layers: 0,
        alpha: 1.,
        cancel,
        // Halfway it is always the next pixel, whatever the sign, so that all
        // pictures of a page agree on it.
        grid: canvas.beside.then(|| {
            let whole = |v: f32| (v + 0.5).floor() as i32;
            (whole(tr.tx), whole(tr.ty))
        }),
        cuts: WORK * canvas.room as f64,
    };
    painter.draw(&p.items, tr, None, 0)?;
    let partial = painter.partial;
    ensure!(!cancel(), "cancelled");
    Ok(Preview {
        pixmap: pix,
        partial,
    })
}
struct Painter<'a> {
    pix: &'a mut Pixmap,
    text: &'a dyn TextEngine,
    budget: usize,
    work: f64,
    /// The same two for shadows, so that they never cost a page its shapes.
    spare: (usize, f64),
    partial: bool,
    clip_depth: u8,
    layers: u8,
    alpha: f32,
    cancel: &'a dyn Fn() -> bool,
    /// Where the page starts on the canvas, for a picture beside others.
    grid: Option<(i32, i32)>,
    /// The work that cutting edges on the grid may take. It is apart from the
    /// rest, so that a page is never refused for it.
    cuts: f64,
}
impl Painter<'_> {
    fn on_grid(&self) -> Option<grid::Grid> {
        let size = (self.pix.width(), self.pix.height());
        self.grid.map(|origin| grid::Grid { origin, size })
    }
    /// Cut a path of so many `points` that is then drawn at this cost. None when
    /// that takes too many places: then it is drawn as in a picture alone, and
    /// may be a little different on both sides of a border.
    fn cut<T>(
        &mut self,
        points: usize,
        cost: &[f32],
        cut: impl FnOnce(&grid::Grid, &mut grid::Count) -> Result<T>,
    ) -> Result<Option<T>> {
        let Some(grid) = self.on_grid() else {
            return Ok(None);
        };
        // Each band walks the cut path again.
        let total: f64 = cost.iter().map(|c| f64::from(*c)).sum();
        let each = f64::from(POINT) * (total / f64::from(BAND)).ceil().max(1.);
        // A cost that is not a number leaves nothing.
        let most = ((self.cuts / each) as usize).min(grid::MOST);
        if points > most {
            return Ok(None);
        }
        let mut count = grid::Count {
            left: most,
            cancel: self.cancel,
        };
        let made = cut(&grid, &mut count);
        self.cuts -= (most - count.left) as f64 * each;
        match made {
            Err(e) if e.is::<WorkLimit>() => Ok(None),
            made => made.map(Some),
        }
    }
    /// Where a transform puts something on the page, without the place of the
    /// canvas on it, and the way back.
    fn on_page(&self, tr: Transform) -> (Transform, Transform) {
        let (x, y) = self.grid.unwrap_or_default();
        let (x, y) = (x as f32, y as f32);
        (tr.post_translate(-x, -y), Transform::from_translate(x, y))
    }
    /// The way back for something at such a place on the page. The place is kept
    /// to 1/256 of a pixel: added to that of the canvas, a finer one would be
    /// rounded differently on each canvas, and its edges with it.
    fn to_canvas(&self, mut on_page: Transform) -> Transform {
        let Some((x, y)) = self.grid else {
            return on_page;
        };
        let fine = |v: f32| (v * 256.).round() / 256.;
        on_page.tx = fine(on_page.tx) + x as f32;
        on_page.ty = fine(on_page.ty) + y as f32;
        on_page
    }
    /// The transform of what lies in a group that has its own.
    fn inside(&self, tr: Transform, own: Transform) -> Transform {
        if own.is_identity() {
            return tr;
        }
        self.to_canvas(self.on_page(tr).0.pre_concat(own))
    }
    /// Paint on another canvas that starts at `x`, `y` of this one.
    fn move_grid(&mut self, x: f32, y: f32) {
        if let Some(origin) = &mut self.grid {
            origin.0 -= x as i32;
            origin.1 -= y as i32;
        }
    }
    fn charge(&mut self, work: f64) -> Result<()> {
        if work.is_nan() || work > self.work {
            return Err(WorkLimit.into());
        }
        self.work -= work;
        Ok(())
    }
    fn visible(&self, b: sk::Rect, r: f32) -> Option<sk::Rect> {
        sk::Rect::from_ltrb(
            (b.left() - r).max(0.),
            (b.top() - r).max(0.),
            (b.right() + r).min(self.pix.width() as f32),
            (b.bottom() + r).min(self.pix.height() as f32),
        )
        .filter(|r| r.width() > 0. && r.height() > 0.)
    }
    fn check(&self) -> Result<()> {
        ensure!(!(self.cancel)(), "cancelled");
        Ok(())
    }
    fn solid(&self, alpha: u8) -> f32 {
        if alpha == 255 && self.alpha >= 1. {
            SOLID
        } else {
            BLEND
        }
    }
    // Estimate the work of each device scanline inside `v`. An antialiased
    // scanline costs the square of its active edges, so a comb of vertical
    // edges is far more expensive than its area suggests.
    fn rows(
        &mut self,
        v: sk::Rect,
        tr: Transform,
        aa: bool,
        flat: f32,
        cap: f32,
        loads: &[Load],
    ) -> (usize, Vec<f32>) {
        let top = v.top().floor().max(0.) as usize;
        let bottom = (v.bottom().ceil() as usize)
            .min(self.pix.height() as usize)
            .max(top + 1);
        let n = bottom - top;
        let (first, last) = (top as f32, bottom as f32);
        let (cw, ch) = (self.pix.width() as f32, self.pix.height() as f32);
        let mut active = vec![0f32; n + 1];
        let mut ink = vec![0f32; n + 1];
        let mut points = 0;
        for load in loads {
            let (path, length, join, pad, edges) = match load {
                Load::Edges(path) => (*path, 0., 0., 0., true),
                Load::Ink {
                    path,
                    length,
                    join,
                    pad,
                } => (*path, *length, *join, *pad, false),
            };
            points += path.len();
            walk(path, |p| {
                let mut q = [Point::default(); 4];
                let q = &mut q[..p.len()];
                q.copy_from_slice(p);
                tr.map_points(q);
                let (mut y0, mut y1, mut x0) = (f32::INFINITY, -f32::INFINITY, f32::INFINITY);
                for p in q.iter() {
                    y0 = y0.min(p.y);
                    y1 = y1.max(p.y);
                    x0 = x0.min(p.x)
                }
                let (y0, y1) = (y0 - pad, y1 + pad);
                // The comparison also rejects non-finite coordinates.
                if !(y1 > first && y0 < last && x0 - pad < cw) {
                    return;
                }
                let i = (y0.max(first) as usize - top).min(n - 1);
                let j = (y1.min(last).ceil() as usize)
                    .saturating_sub(top)
                    .clamp(i + 1, n);
                if edges {
                    active[i] += 1.;
                    active[j] -= 1.
                } else {
                    let x = |x: f32| x.clamp(-pad, cw + pad);
                    let y = |y: f32| y.clamp(-pad, ch + pad);
                    let dist: f32 = q
                        .windows(2)
                        .map(|a| (x(a[0].x) - x(a[1].x)).hypot(y(a[0].y) - y(a[1].y)))
                        .sum();
                    let work = (dist * length + join) / (j - i) as f32;
                    ink[i] += work;
                    ink[j] -= work
                }
            })
        }
        // Estimating is work too, also when the item is then skipped.
        self.work -= n as f64 * 2. + points as f64 * 20.;
        let (mut a, mut k) = (0f32, 0f32);
        let cost = (0..n)
            .map(|r| {
                a += active[r];
                k += ink[r];
                let a = a.max(0.);
                let scan = if aa {
                    60. * a + 0.17 * a * a
                } else {
                    20. * a + 0.0005 * a * a
                };
                scan + flat + k.max(0.).min(cap)
            })
            .collect();
        (top, cost)
    }
    // Run `draw` over consecutive row bands of the destination, each within
    // the polling interval. A band borrows its rows without copying pixels;
    // `draw` receives the translation into the band.
    fn bands(
        &mut self,
        top: usize,
        cost: &[f32],
        points: usize,
        prepaid: bool,
        mask: Option<&Mask>,
        mut draw: impl FnMut(&mut sk::PixmapMut, Transform, Option<&Mask>),
    ) -> Result<()> {
        let setup = 2000. + points as f32 * POINT;
        let mut plan = vec![];
        let (mut start, mut sum, mut total) = (0, 0f32, 0f64);
        let grid = self.on_grid();
        for (r, c) in cost.iter().enumerate() {
            if c.is_nan() || *c > BAND {
                return Err(WorkLimit.into());
            }
            sum += c;
            total += f64::from(*c);
            // On a grid it ends where the edges are cut anyway.
            let ends = || grid.as_ref().is_none_or(|grid| grid.ends_at(top + r));
            if sum >= BAND && (ends() || sum >= 4. * BAND) {
                plan.push((start, r + 1));
                start = r + 1;
                sum = 0.
            }
        }
        if start < cost.len() {
            plan.push((start, cost.len()))
        }
        if !prepaid {
            self.charge(total + plan.len() as f64 * f64::from(setup))?
        }
        let width = self.pix.width();
        let stride = width as usize;
        for (a, b) in plan {
            self.check()?;
            let (y, h) = (top + a, b - a);
            let data = &mut self.pix.data_mut()[4 * stride * y..4 * stride * (y + h)];
            let mut band =
                sk::PixmapMut::from_bytes(data, width, h as u32).context("raster band")?;
            let clip = if let Some(mask) = mask {
                Some(
                    Mask::from_vec(
                        mask.data()[y * stride..(y + h) * stride].to_vec(),
                        sk::IntSize::from_wh(width, h as u32).context("clip size")?,
                    )
                    .context("clip band")?,
                )
            } else {
                None
            };
            draw(
                &mut band,
                Transform::from_translate(0., -(y as f32)),
                clip.as_ref(),
            )
        }
        self.check()
    }
    fn fill(
        &mut self,
        path: &Path,
        paint: &Paint,
        px: f32,
        rule: FillRule,
        tr: Transform,
        mask: Option<&Mask>,
    ) -> Result<()> {
        let Some(v) = path
            .bounds()
            .transform(tr)
            .and_then(|b| self.visible(b, 1.))
        else {
            return Ok(());
        };
        if path.len() > POINTS {
            return Err(WorkLimit.into());
        }
        let px = if mask.is_some() { px.max(BLEND) } else { px };
        let (top, cost) = self.rows(
            v,
            tr,
            paint.anti_alias,
            v.width().ceil() * px,
            0.,
            &[Load::Edges(path)],
        );
        self.fill_bands(top, &cost, path, paint, rule, tr, mask)
    }
    #[allow(clippy::too_many_arguments)]
    fn fill_bands(
        &mut self,
        top: usize,
        cost: &[f32],
        path: &Path,
        paint: &Paint,
        rule: FillRule,
        tr: Transform,
        mask: Option<&Mask>,
    ) -> Result<()> {
        let cut = self.cut(path.len(), cost, |grid, count| grid.filled(path, tr, count))?;
        let Some(cut) = cut else {
            return self.bands(top, cost, path.len(), false, mask, |pix, t, m| {
                pix.fill_path(path, paint, rule, tr.post_concat(t), m)
            });
        };
        // Without an area there is nothing to fill.
        let Some(cut) = cut else {
            return Ok(());
        };
        let mut paint = paint.clone();
        paint.shader.transform(tr);
        self.bands(top, cost, path.len(), false, mask, |pix, t, m| {
            pix.fill_path(&cut, &paint, rule, t, m)
        })
    }
    /// A thin line on the grid. It is never cut into bands, which would show.
    /// False when it has to be drawn in the usual way.
    fn thin(
        &mut self,
        cost: &[f32],
        (path, paint, stroke): (&Path, &Paint, &sk::Stroke),
        tr: Transform,
        mask: Option<&Mask>,
    ) -> Result<bool> {
        let mut total = 0.;
        for c in cost {
            if c.is_nan() || *c > BAND {
                return Err(WorkLimit.into());
            }
            total += f64::from(*c);
        }
        let parts = (total / f64::from(BAND)).ceil().max(1.);
        let most = ((path.len() as f64 / parts).ceil() as usize).max(4096);
        let pieces = self.cut(path.len(), &[], |grid, count| {
            grid.thin(path, tr, most, count)
        })?;
        let Some(pieces) = pieces else {
            return Ok(false);
        };
        self.charge(total + parts * f64::from(2000. + path.len() as f32 * POINT))?;
        let mut paint = paint.clone();
        paint.shader.transform(tr);
        // The path is in pixels now, and so is the line.
        let mut stroke = stroke.clone();
        stroke.width = thin_width(stroke.width, tr);
        let cap = stroke.line_cap;
        for (path, closed) in pieces {
            self.check()?;
            stroke.line_cap = if closed { LineCap::Butt } else { cap };
            self.pix
                .stroke_path(&path, &paint, &stroke, Transform::identity(), mask);
        }
        self.check()?;
        Ok(true)
    }
    // Stroke exactly as tiny-skia does, but dash and outline the path once
    // and fill the outline in bands.
    fn stroke(
        &mut self,
        path: &Path,
        paint: &Paint,
        px: f32,
        stroke: &sk::Stroke,
        tr: Transform,
        mask: Option<&Mask>,
    ) -> Result<()> {
        let device = stroke.width * max_scale(tr);
        if !(device.is_finite() && stroke.width >= 0.) {
            return Ok(());
        }
        let pad = device * stroke.miter_limit.clamp(1.5, 32.) / 2. + 2.;
        let Some(v) = path
            .bounds()
            .transform(tr)
            .and_then(|b| self.visible(b, pad))
        else {
            return Ok(());
        };
        if path.len() > POINTS {
            return Err(WorkLimit.into());
        }
        let res = usvg::tiny_skia_path::PathStroker::compute_resolution_scale(&tr);
        let mut plain = stroke.clone();
        let dashed;
        let path = if let Some(dash) = plain.dash.take() {
            self.charge(path.len() as f64 * 300.)?;
            let Some(p) = path.dash(&dash, res) else {
                return Ok(());
            };
            self.charge(p.len() as f64 * 200.)?;
            if p.len() > POINTS {
                return Err(WorkLimit.into());
            }
            dashed = p;
            &dashed
        } else {
            path
        };
        let px = if mask.is_some() { px.max(BLEND) } else { px };
        if hairline(paint.anti_alias, plain.width, tr) {
            let (top, cost) = self.rows(
                v,
                tr,
                true,
                0.,
                f32::INFINITY,
                &[Load::Ink {
                    path,
                    length: HAIRLINE,
                    join: 0.,
                    pad: 1.,
                }],
            );
            if self.grid.is_some() && self.thin(&cost, (path, paint, &plain), tr, mask)? {
                return Ok(());
            }
            return self.bands(top, &cost, path.len(), false, mask, |pix, t, m| {
                pix.stroke_path(path, paint, &plain, tr.post_concat(t), m)
            });
        }
        self.charge(path.len() as f64 * 400.)?;
        let Some(outline) = path.stroke(&plain, res) else {
            return Ok(());
        };
        if outline.len() > 4 * POINTS {
            return Err(WorkLimit.into());
        }
        let (top, cost) = self.rows(
            v,
            tr,
            paint.anti_alias,
            0.,
            v.width().ceil() * px,
            &[
                Load::Edges(&outline),
                Load::Ink {
                    path,
                    length: device * px,
                    join: device * device * px,
                    pad: pad - 2.,
                },
            ],
        );
        self.fill_bands(top, &cost, &outline, paint, FillRule::Winding, tr, mask)
    }
    // Composite a prepaid tile whose top-left device corner is (x, y).
    fn composite(
        &mut self,
        tile: &Pixmap,
        x: f32,
        y: f32,
        opacity: f32,
        mask: Option<&Mask>,
    ) -> Result<()> {
        let cost = vec![tile.width() as f32 * COMPOSITE; tile.height() as usize];
        self.bands(y as usize, &cost, 0, true, mask, |pix, t, m| {
            pix.draw_pixmap(
                x as i32,
                y as i32,
                tile.as_ref(),
                &sk::PixmapPaint {
                    opacity,
                    ..Default::default()
                },
                t,
                m,
            )
        })
    }
    // Isolate overlapping children in a surface the size of their visible
    // device bounds. Past the depth or work allowance, fold the opacity into
    // the leaf paints instead of failing.
    fn layer(
        &mut self,
        b: sk::Rect,
        tr: Transform,
        opacity: f32,
        mask: Option<&Mask>,
        draw: impl FnOnce(&mut Self, Transform, Option<&Mask>) -> Result<()>,
    ) -> Result<()> {
        let Some(b) = self.visible(b, 1.) else {
            return Ok(());
        };
        let x = b.left().floor();
        let y = b.top().floor();
        let w = (b.right().ceil() - x) as u32;
        let h = (b.bottom().ceil() - y) as u32;
        // Allocation, clearing and the final composite.
        let work = f64::from(w) * f64::from(h) * f64::from(COMPOSITE + 4.);
        if self.layers >= 4 || work > self.work / 2. {
            let old = self.alpha;
            self.alpha *= opacity;
            let result = draw(self, tr, mask);
            self.alpha = old;
            return result;
        }
        self.charge(work)?;
        self.check()?;
        let mut tile = Pixmap::new(w, h).context("opacity tile")?;
        self.check()?;
        let old = self.alpha;
        self.alpha = 1.;
        std::mem::swap(self.pix, &mut tile);
        self.move_grid(x, y);
        self.layers += 1;
        let result = draw(self, tr.post_translate(-x, -y), None);
        self.layers -= 1;
        self.move_grid(-x, -y);
        std::mem::swap(self.pix, &mut tile);
        self.alpha = old;
        result?;
        self.composite(&tile, x, y, opacity * self.alpha, mask)
    }
    fn svg(&mut self, g: &usvg::Group, parent: Transform, mask: Option<&Mask>) -> Result<()> {
        let tr = self.inside(parent, g.transform());
        let opacity = g.opacity().get();
        if opacity == 0. {
            return Ok(());
        }
        if opacity < 1. {
            let Some(bounds) = g.stroke_bounding_box().transform(tr) else {
                return Ok(());
            };
            return self.layer(bounds, tr, opacity, mask, |p, t, m| p.svg_children(g, t, m));
        }
        self.svg_children(g, tr, mask)
    }
    fn svg_children(&mut self, g: &usvg::Group, tr: Transform, mask: Option<&Mask>) -> Result<()> {
        for n in g.children() {
            self.check()?;
            if self.work <= 0. || self.budget < 10 {
                self.partial = true;
                return Ok(());
            }
            self.budget -= 10;
            match self.svg_node(n, tr, mask) {
                Err(e) if e.is::<WorkLimit>() => self.partial = true,
                r => r?,
            }
        }
        Ok(())
    }
    // Paint with less gradient detail when the full paint does not fit.
    fn graded(
        &mut self,
        gradient: bool,
        mut draw: impl FnMut(&mut Self, usize) -> Result<()>,
    ) -> Result<()> {
        for detail in DETAIL {
            match draw(self, detail) {
                Err(e) if gradient && detail > 0 && e.is::<WorkLimit>() => self.partial = true,
                r => return r,
            }
        }
        Ok(())
    }
    fn svg_node(&mut self, n: &usvg::Node, tr: Transform, mask: Option<&Mask>) -> Result<()> {
        match n {
            usvg::Node::Group(child) => self.svg(child, tr, mask),
            usvg::Node::Text(t) => self.svg(t.flattened(), tr, mask),
            usvg::Node::Path(p) => {
                if !p.is_visible() {
                    return Ok(());
                }
                self.budget = self.budget.checked_sub(p.data().len()).ok_or(WorkLimit)?;
                let aa = p.rendering_mode().use_shape_antialiasing();
                let gradient = |p: &usvg::Paint| {
                    matches!(
                        p,
                        usvg::Paint::LinearGradient(_) | usvg::Paint::RadialGradient(_)
                    )
                };
                for fill_first in [true, false] {
                    if fill_first == (p.paint_order() == usvg::PaintOrder::FillAndStroke) {
                        let Some(f) = p.fill() else { continue };
                        // A horizontal or vertical line has no area to fill.
                        let b = p.data().bounds();
                        if b.width() == 0. || b.height() == 0. {
                            continue;
                        }
                        let rule = if f.rule() == usvg::FillRule::NonZero {
                            FillRule::Winding
                        } else {
                            FillRule::EvenOdd
                        };
                        self.graded(gradient(f.paint()), |me, detail| {
                            let Some(paint) =
                                svg_paint(f.paint(), f.opacity(), aa, me.alpha, detail)
                            else {
                                return Ok(());
                            };
                            let px = svg_cost(f.paint(), f.opacity().get() * me.alpha, detail);
                            me.fill(p.data(), &paint, px, rule, tr, mask)
                        })?
                    } else if let Some(s) = p.stroke() {
                        let stroke = s.to_tiny_skia();
                        self.graded(gradient(s.paint()), |me, detail| {
                            let Some(paint) =
                                svg_paint(s.paint(), s.opacity(), aa, me.alpha, detail)
                            else {
                                return Ok(());
                            };
                            let px = svg_cost(s.paint(), s.opacity().get() * me.alpha, detail);
                            me.stroke(p.data(), &paint, px, &stroke, tr, mask)
                        })?
                    }
                }
                Ok(())
            }
            usvg::Node::Image(image) => {
                if !image.is_visible() {
                    return Ok(());
                }
                let usvg::ImageKind::PNG(data) = image.kind() else {
                    anyhow::bail!("SVG image")
                };
                let size = image.size();
                self.charge(f64::from(size.width()) * f64::from(size.height()))?;
                let raster = rosoom_core::cloud::Raster::decode(data)?;
                let item =
                    raster.item(rosoom_core::Box2::new(0., 0., size.width(), size.height()))?;
                self.draw(&[item], tr, mask, 0)
            }
        }
    }
    fn children(
        &mut self,
        items: &[Item],
        tr: Transform,
        clip: Option<&Path>,
        mask: Option<&Mask>,
        depth: u8,
    ) -> Result<()> {
        let Some(path) = clip else {
            return self.draw(items, tr, mask, depth + 1);
        };
        let (w, h) = (self.pix.width(), self.pix.height());
        let Some(all) = sk::Rect::from_xywh(0., 0., w as f32, h as f32) else {
            return Ok(());
        };
        if self.clip_depth >= 4 || path.len() > POINTS {
            return Err(WorkLimit.into());
        }
        // The mask is rasterized in one call.
        let (_, cost) = self.rows(all, tr, true, w as f32 * 3., 0., &[Load::Edges(path)]);
        let work: f64 = cost.iter().map(|c| f64::from(*c)).sum();
        if work.is_nan() || work > f64::from(BAND) * 4. {
            return Err(WorkLimit.into());
        }
        self.charge(work)?;
        self.check()?;
        let mut m = if let Some(m) = mask {
            m.clone()
        } else {
            let mut m = Mask::new(w, h).context("mask")?;
            m.data_mut().fill(255);
            m
        };
        self.check()?;
        let cut = self.cut(path.len(), &[], |grid, count| grid.filled(path, tr, count))?;
        match cut {
            None => m.intersect_path(path, FillRule::Winding, true, tr),
            Some(None) => m.clear(),
            Some(Some(cut)) => {
                m.intersect_path(&cut, FillRule::Winding, true, Transform::identity())
            }
        }
        self.clip_depth += 1;
        let result = self.draw(items, tr, Some(&m), depth + 1);
        self.clip_depth -= 1;
        result
    }
    fn draw(
        &mut self,
        items: &[Item],
        tr: Transform,
        mask: Option<&Mask>,
        depth: u8,
    ) -> Result<()> {
        ensure!(depth <= 64 && tr.is_valid(), "transform depth");
        for i in items {
            self.check()?;
            if self.work <= 0. || self.budget < 10 {
                self.partial = true;
                return Ok(());
            }
            self.budget -= 10;
            // Skip the item that does not fit and keep the rest of the page.
            match self.item(i, tr, mask, depth) {
                Err(e) if e.is::<WorkLimit>() => self.partial = true,
                r => r?,
            }
        }
        Ok(())
    }
    /// A page is whole without its shadows, so nothing is said when one of
    /// them does not fit.
    fn shadow(
        &mut self,
        items: &[Item],
        tr: Transform,
        mask: Option<&Mask>,
        depth: u8,
    ) -> Result<()> {
        // One outside of the view takes no room from the others.
        let place = group_bounds(items, tr, depth + 1);
        if place.is_none_or(|b| self.visible(b, 1.).is_none()) {
            return Ok(());
        }
        let partial = self.partial;
        let own = (self.budget, self.work);
        (self.budget, self.work) = self.spare;
        let result = self.draw(items, tr, mask, depth + 1);
        self.spare = (self.budget, self.work);
        (self.budget, self.work) = own;
        self.partial = partial;
        result
    }
    fn item(&mut self, i: &Item, tr: Transform, mask: Option<&Mask>, depth: u8) -> Result<()> {
        match i {
            Item::Shadow(items) => self.shadow(items, tr, mask, depth),
            Item::Svg(t) => {
                ensure!(
                    t.patterns().is_empty()
                        && t.filters().is_empty()
                        && t.masks().is_empty()
                        && t.clip_paths().is_empty(),
                    "unsupported SVG resources"
                );
                self.svg(t.root(), tr, mask)
            }
            Item::Group {
                items,
                transform,
                clip,
                opacity,
            } => {
                let t = self.inside(tr, *transform);
                if *opacity <= 0. {
                    return Ok(());
                }
                if *opacity < 1. {
                    // Cull before any layer is charged or allocated.
                    let Some(b) = group_bounds(items, t, depth) else {
                        return Ok(());
                    };
                    self.layer(b, t, *opacity, mask, |p, t, m| {
                        p.children(items, t, clip.as_ref(), m, depth)
                    })
                } else {
                    self.children(items, t, clip.as_ref(), mask, depth)
                }
            }
            Item::Text(txt) => {
                // Shape only the labels that reach the viewport.
                let b = txt.clip_box();
                let Some(rect) = box_rect(b) else {
                    return Ok(());
                };
                let Some(device) = rect.transform(tr).and_then(|r| self.visible(r, 0.)) else {
                    return Ok(());
                };
                self.charge(20000. + txt.text.len().min(4096) as f64 * LAYOUT)?;
                let Ok(outlines) = self.text.layout(txt) else {
                    return Ok(());
                };
                self.check()?;
                let exceeds = outlines.iter().any(|i| match i {
                    Item::Shape(s) => {
                        let r = s.path.bounds();
                        r.left() < b.x
                            || r.top() < b.y
                            || r.right() > b.x + b.w
                            || r.bottom() > b.y + b.h
                    }
                    _ => true,
                });
                if !exceeds {
                    return self.draw(&outlines, tr, mask, depth + 1);
                }
                let x = device.left().floor();
                let y = device.top().floor();
                let (w, h) = (
                    (device.right().ceil() - x) as u32,
                    (device.bottom().ceil() - y) as u32,
                );
                self.charge(f64::from(w) * f64::from(h) * f64::from(COMPOSITE + 6.))?;
                let local = tr.post_translate(-x, -y);
                let mut clip = Mask::new(w, h).context("text clip")?;
                let frame = PathBuilder::from_rect(rect);
                let mut tile = Pixmap::new(w, h).context("text tile")?;
                self.check()?;
                std::mem::swap(self.pix, &mut tile);
                self.move_grid(x, y);
                let cut = self.cut(frame.len(), &[], |grid, count| {
                    grid.filled(&frame, local, count)
                });
                let result = cut.and_then(|cut| {
                    match cut {
                        None => clip.fill_path(&frame, FillRule::Winding, true, local),
                        Some(None) => {}
                        Some(Some(cut)) => {
                            clip.fill_path(&cut, FillRule::Winding, true, Transform::identity())
                        }
                    }
                    self.draw(&outlines, local, Some(&clip), depth + 1)
                });
                self.move_grid(-x, -y);
                std::mem::swap(self.pix, &mut tile);
                result?;
                self.composite(&tile, x, y, 1., mask)
            }
            Item::Placeholder { bounds, .. } => {
                for s in preset("rect", *bounds, &[])? {
                    self.paint(
                        &s.path,
                        Some(&Fill::Hatch {
                            foreground: [176, 185, 196, 255],
                            background: [240, 243, 247, 255],
                            tile: rosoom_core::hatch::FALLING,
                        }),
                        s.stroke.as_ref(),
                        s.rule,
                        tr,
                        mask,
                    )?
                }
                Ok(())
            }
            Item::Shape(s) => self.paint(
                &s.path,
                s.fill.as_ref(),
                s.stroke.as_ref(),
                s.rule,
                tr,
                mask,
            ),
            Item::Connector { points, stroke } => self.paint_connector(points, stroke, tr, mask),
        }
    }
    fn paint_connector(
        &mut self,
        points: &[(f32, f32)],
        stroke: &Stroke,
        tr: Transform,
        mask: Option<&Mask>,
    ) -> Result<()> {
        ensure!(
            points.len() >= 2 && points.iter().all(|&(x, y)| x.is_finite() && y.is_finite()),
            "connector endpoints"
        );
        ensure!(
            stroke.width > 0.
                && stroke.width <= 512.
                && stroke.dash.len() <= 64
                && stroke.dash.iter().all(|v| *v >= 0.5 && v.is_finite()),
            "invalid stroke"
        );

        // Compute user-space visible viewport box for offscreen culling & clipping huge dashed lines.
        let mut clip_for_build: Option<Box2> = None;
        if let Some(inv) = tr.invert() {
            let w = self.pix.width() as f32;
            let h = self.pix.height() as f32;
            let mut corners = [
                Point::from_xy(0.0, 0.0),
                Point::from_xy(w, 0.0),
                Point::from_xy(w, h),
                Point::from_xy(0.0, h),
            ];
            inv.map_points(&mut corners);
            let mut vx0 = f32::INFINITY;
            let mut vy0 = f32::INFINITY;
            let mut vx1 = f32::NEG_INFINITY;
            let mut vy1 = f32::NEG_INFINITY;
            for c in corners {
                vx0 = vx0.min(c.x);
                vy0 = vy0.min(c.y);
                vx1 = vx1.max(c.x);
                vy1 = vy1.max(c.y);
            }
            if vx0.is_finite() && vy0.is_finite() && vx1.is_finite() && vy1.is_finite() {
                // A head can be larger than the line suggests.
                let size = |s: Option<f32>| s.unwrap_or(0.).clamp(0., 64.);
                let size = size(stroke.start_size).max(size(stroke.end_size));
                let head_pad =
                    (stroke.width * 8.0 + 32.0).max(48.0) + size + 2. * stroke.body_width();
                let vis = Box2::new(
                    vx0 - head_pad,
                    vy0 - head_pad,
                    (vx1 - vx0) + head_pad * 2.0,
                    (vy1 - vy0) + head_pad * 2.0,
                );
                let mut px0 = f32::INFINITY;
                let mut py0 = f32::INFINITY;
                let mut px1 = f32::NEG_INFINITY;
                let mut py1 = f32::NEG_INFINITY;
                for &(x, y) in points {
                    px0 = px0.min(x);
                    py0 = py0.min(y);
                    px1 = px1.max(x);
                    py1 = py1.max(y);
                }
                // Offscreen fast cull (accounting for curve bulge & stroke margin).
                let bulge = if matches!(
                    stroke.curve,
                    ConnectorCurve::SmoothCubic | ConnectorCurve::Curved
                ) {
                    (px1 - px0).max(py1 - py0) * 0.5 + head_pad
                } else {
                    head_pad
                };
                if px1 + bulge < vis.x
                    || px0 - bulge > vis.x + vis.w
                    || py1 + bulge < vis.y
                    || py0 - bulge > vis.y + vis.h
                {
                    return Ok(());
                }
                // Only pass clip when a dashed connector extends beyond the visible viewport
                // (so normal in-view connectors stay viewport-independent in the geometry cache).
                if !stroke.dash.is_empty()
                    && (px0 < vis.x || px1 > vis.x + vis.w || py0 < vis.y || py1 > vis.y + vis.h)
                {
                    clip_for_build = Some(vis);
                }
            }
        }

        let detail = arrow::curve_detail(max_scale(tr));
        let built = cached_build_connector(points, stroke, clip_for_build, detail)?;
        let mut paint = Paint::default();
        paint.set_color(rgba(stroke.color));
        paint.shader.apply_opacity(self.alpha);
        let px = self.solid(stroke.color[3]);
        let (page, back) = self.on_page(tr);

        for path in &built.shaft_paths {
            self.budget = self.budget.checked_sub(path.len()).ok_or(WorkLimit)?;
            ensure!(
                path.bounds().transform(tr).is_some(),
                "invalid device bounds"
            );
            if !built.is_curved
                && let Some((dev_path, dev_w)) =
                    sharp::snap_orthogonal_line_in_device(path, stroke.width, built.shaft_cap, page)
            {
                let st = sk::Stroke {
                    width: dev_w,
                    dash: None,
                    line_cap: built.shaft_cap,
                    line_join: built.shaft_join,
                    miter_limit: stroke.miter.clamp(1., 32.),
                };
                self.stroke(&dev_path, &paint, px, &st, back, mask)?;
            } else {
                let st = sk::Stroke {
                    width: stroke.width,
                    dash: None,
                    line_cap: built.shaft_cap,
                    line_join: built.shaft_join,
                    miter_limit: stroke.miter.clamp(1., 32.),
                };
                self.stroke(path, &paint, px, &st, tr, mask)?;
            }
        }
        for (path, [r, g, b]) in built.head_blanks.iter().zip(stroke.paper) {
            let Some(path) = path else { continue };
            let mut paper = Paint::default();
            paper.set_color(rgba([r, g, b, stroke.color[3]]));
            paper.shader.apply_opacity(self.alpha);
            self.budget = self.budget.checked_sub(path.len()).ok_or(WorkLimit)?;
            self.fill(path, &paper, px, FillRule::Winding, tr, mask)?;
        }
        for path in &built.head_fills {
            self.budget = self.budget.checked_sub(path.len()).ok_or(WorkLimit)?;
            self.fill(path, &paint, px, FillRule::Winding, tr, mask)?;
        }
        for path in &built.head_strokes {
            self.budget = self.budget.checked_sub(path.len()).ok_or(WorkLimit)?;
            let st = sk::Stroke {
                width: built.head_stroke_width,
                dash: None,
                line_cap: LineCap::Round,
                line_join: built.head_stroke_join,
                miter_limit: 4.0,
            };
            self.stroke(path, &paint, px, &st, tr, mask)?;
        }
        Ok(())
    }

    fn paint(
        &mut self,
        path: &Path,
        fill: Option<&Fill>,
        stroke: Option<&Stroke>,
        rule: rosoom_core::FillRule,
        tr: Transform,
        mask: Option<&Mask>,
    ) -> Result<()> {
        self.budget = self.budget.checked_sub(path.len()).ok_or(WorkLimit)?;
        ensure!(
            path.bounds().transform(tr).is_some(),
            "invalid device bounds"
        );
        // Whole-pixel sharpness for axis-aligned straight borders (rects & roundRects):
        // snap both fill and stroke together so straight edges have zero grey fuzz while
        // rounded corners remain smoothly anti-aliased.
        let (page, back) = self.on_page(tr);
        let snapped = stroke
            .filter(|s| !s.preserve_border && s.dash.is_empty() && !s.start_arrow && !s.end_arrow)
            .and_then(|s| sharp::snap_rect_transform(path, s.width, page));
        let draw_tr = snapped.map_or(tr, |(t, _)| self.to_canvas(t));
        if let Some(f) = fill {
            let place = path.bounds().transform(draw_tr);
            let tile = if let Fill::Hatch {
                foreground,
                background,
                tile,
            } = f
                && place.is_some_and(|b| self.visible(b, 1.).is_some())
            {
                let area = draw_tr.sx * draw_tr.sy - draw_tr.kx * draw_tr.ky;
                let look = hatch::look(*foreground, *background, tile, area.abs().sqrt());
                Some(look.context("tile")?)
            } else {
                None
            };
            let rule = match rule {
                rosoom_core::FillRule::EvenOdd => FillRule::EvenOdd,
                _ => FillRule::Winding,
            };
            let gradient = matches!(f, Fill::Linear { .. } | Fill::Radial { .. });
            let result = self.graded(gradient, |me, detail| {
                let mut paint = Paint::default();
                let stop = |stops: &[(f32, Color)]| {
                    sample(stops, detail.max(2))
                        .iter()
                        .map(|(x, c)| sk::GradientStop::new(*x, rgba(*c)))
                        .collect::<Vec<_>>()
                };
                let px = match f {
                    Fill::Solid(c) => {
                        paint.set_color(rgba(*c));
                        me.solid(c[3])
                    }
                    Fill::Linear { stops, .. } | Fill::Radial { stops, .. } if detail == 0 => {
                        let Some((_, c)) = stops.get(stops.len() / 2) else {
                            return Ok(());
                        };
                        paint.set_color(rgba(*c));
                        me.solid(c[3])
                    }
                    Fill::Radial {
                        center,
                        radius,
                        stops,
                    } => {
                        let Some(shader) = sk::RadialGradient::new(
                            point(*center),
                            0.,
                            point(*center),
                            *radius,
                            stop(stops),
                            SpreadMode::Pad,
                            Transform::identity(),
                        ) else {
                            return Ok(());
                        };
                        paint.shader = shader;
                        gradient_cost(stops.len().min(detail), false)
                    }
                    Fill::Linear { start, end, stops } => {
                        let Some(shader) = sk::LinearGradient::new(
                            point(*start),
                            point(*end),
                            stop(stops),
                            SpreadMode::Pad,
                            Transform::identity(),
                        ) else {
                            return Ok(());
                        };
                        paint.shader = shader;
                        gradient_cost(stops.len().min(detail), false)
                    }
                    Fill::Photo(photo) => {
                        if !place.is_some_and(|b| me.visible(b, 1.).is_some()) {
                            return Ok(());
                        }
                        return photo.with_pixels(|pixels, w, h| {
                            let img =
                                sk::PixmapRef::from_bytes(pixels, w, h).context("invalid photo")?;
                            let b = path.bounds();
                            let t = Transform::from_row(
                                b.width() / w as f32,
                                0.,
                                0.,
                                b.height() / h as f32,
                                b.x(),
                                b.y(),
                            );
                            let photo_paint = Paint {
                                shader: sk::Pattern::new(
                                    img,
                                    SpreadMode::Pad,
                                    sk::FilterQuality::Bilinear,
                                    me.alpha,
                                    t,
                                ),
                                ..Default::default()
                            };
                            me.fill(path, &photo_paint, IMAGE, rule, draw_tr, mask)
                        })?;
                    }
                    Fill::Image {
                        width,
                        height,
                        rgba,
                        repeat,
                    } => {
                        ensure!(
                            *width <= 4096
                                && *height <= 4096
                                && u64::from(*width) * u64::from(*height) <= 4194304,
                            "image limit"
                        );
                        let img = sk::PixmapRef::from_bytes(rgba, *width, *height)
                            .context("invalid image buffer")?;
                        let b = path.bounds();
                        let (spread, t) = if *repeat {
                            (SpreadMode::Repeat, Transform::identity())
                        } else {
                            (
                                SpreadMode::Pad,
                                Transform::from_row(
                                    b.width() / *width as f32,
                                    0.,
                                    0.,
                                    b.height() / *height as f32,
                                    b.x(),
                                    b.y(),
                                ),
                            )
                        };
                        paint.shader =
                            sk::Pattern::new(img, spread, sk::FilterQuality::Bilinear, 1., t);
                        IMAGE
                    }
                    Fill::Hatch { .. } => match &tile {
                        None => return Ok(()),
                        Some(hatch::Look::Mean(c)) => {
                            paint.set_color(rgba(*c));
                            me.solid(c[3])
                        }
                        Some(hatch::Look::Tile(pix, times, exact)) => {
                            let (quality, px) = if *exact {
                                (sk::FilterQuality::Nearest, PATTERN)
                            } else {
                                (sk::FilterQuality::Bilinear, IMAGE)
                            };
                            paint.shader = sk::Pattern::new(
                                Pixmap::as_ref(pix),
                                SpreadMode::Repeat,
                                quality,
                                1.,
                                Transform::from_scale(1. / *times, 1. / *times),
                            );
                            px
                        }
                    },
                };
                paint.shader.apply_opacity(me.alpha);
                me.fill(path, &paint, px, rule, draw_tr, mask)
            });
            // Keep the outline of a shape whose fill does not fit.
            match result {
                Err(e) if stroke.is_some() && e.is::<WorkLimit>() => self.partial = true,
                r => r?,
            }
        }
        let Some(s) = stroke else {
            return Ok(());
        };
        ensure!(
            s.width > 0.
                && s.width <= 512.
                && s.dash.len() <= 64
                && s.dash.iter().all(|v| *v >= 0.5 && v.is_finite()),
            "invalid stroke"
        );
        let pts = path.points();
        let mut dash = None;
        if !s.dash.is_empty() {
            // Fall back to a continuous line when dashing is too much work.
            let length: f32 = pts
                .windows(2)
                .map(|a| (a[0].x - a[1].x).hypot(a[0].y - a[1].y))
                .sum();
            let count = length / s.dash.iter().sum::<f32>() * s.dash.len() as f32;
            if length < 100000. && count <= 16384. && f64::from(count) * 1000. < self.work {
                dash = sk::StrokeDash::new(s.dash.clone(), s.dash_offset);
            }
        }
        let (stroke_width, stroke_tr, stroke_path_owned) = if let Some((s_tr, dev_w)) = snapped {
            if let Some(dev_path) = path.clone().transform(s_tr) {
                (dev_w, back, Some(dev_path))
            } else {
                (s.width, draw_tr, None)
            }
        } else {
            (s.width, draw_tr, None)
        };
        let st = sk::Stroke {
            width: stroke_width,
            dash,
            line_cap: s.cap,
            line_join: s.join,
            miter_limit: s.miter.clamp(1., 32.),
        };
        let mut paint = Paint::default();
        paint.set_color(rgba(s.color));
        paint.shader.apply_opacity(self.alpha);
        let px = self.solid(s.color[3]);
        self.stroke(
            stroke_path_owned.as_ref().unwrap_or(path),
            &paint,
            px,
            &st,
            stroke_tr,
            mask,
        )?;
        for (path, open) in arrowheads(path, s) {
            if open {
                let open = sk::Stroke {
                    width: s.width,
                    ..Default::default()
                };
                self.stroke(&path, &paint, px, &open, tr, mask)?
            } else {
                self.fill(&path, &paint, px, FillRule::Winding, tr, mask)?
            }
        }
        Ok(())
    }
}

/// The arrowheads of a stroked path, and whether each is an open line.
fn arrowheads(path: &Path, s: &Stroke) -> Vec<(Path, bool)> {
    let pts = path.points();
    let mut heads = vec![];
    if pts.len() < 2 {
        return heads;
    }
    // At a Bezier endpoint the derivative is proportional to the
    // first non-zero difference in the control polygon.
    for (draw, kind, b, neighbor) in [
        (
            s.start_arrow,
            s.start_kind,
            pts[0],
            pts.iter().find(|&&p| p != pts[0]),
        ),
        (
            s.end_arrow,
            s.end_kind,
            pts[pts.len() - 1],
            pts.iter().rev().find(|&&p| p != pts[pts.len() - 1]),
        ),
    ] {
        if !draw {
            continue;
        }
        let Some(a) = neighbor else { continue };
        let angle = (b.y - a.y).atan2(b.x - a.x);
        let size = s.arrow_size.clamp(0.5, 32.) * s.width;
        let mut arrow = PathBuilder::new();
        let at = |x: f32, y: f32| {
            (
                b.x + size * (x * angle.cos() - y * angle.sin()),
                b.y + size * (x * angle.sin() + y * angle.cos()),
            )
        };
        if kind == Arrow::Oval {
            let (x, y) = at(-0.5, 0.);
            heads.extend(PathBuilder::from_circle(x, y, size / 2.).map(|c| (c, false)));
            continue;
        }
        let (x, y) = at(-0.43f32.cos(), 0.43f32.sin());
        arrow.move_to(x, y);
        arrow.line_to(b.x, b.y);
        let (x, y) = at(-0.43f32.cos(), -0.43f32.sin());
        arrow.line_to(x, y);
        if matches!(kind, Arrow::Diamond | Arrow::Stealth) {
            let (x, y) = at(if kind == Arrow::Diamond { -1.8 } else { -0.65 }, 0.);
            arrow.line_to(x, y)
        }
        if kind != Arrow::Open {
            arrow.close()
        }
        heads.extend(arrow.finish().map(|p| (p, kind == Arrow::Open)));
    }
    heads
}

#[derive(Clone, PartialEq, Eq)]
struct ConnectorStrokeKey {
    width: u32,
    dash_offset: u32,
    start_inset: u32,
    end_inset: u32,
    start_size: Option<u32>,
    end_size: Option<u32>,
    label_gap: Option<[u32; 4]>,
    jumps: Vec<u32>,
    curve: (u8, u32),
    flags: u32,
    dash: Vec<u32>,
}

/// Where a connector passes over others, and how, and its open places.
fn jump_bits(s: &Stroke) -> impl Iterator<Item = u32> + '_ {
    let look = s
        .jump
        .filter(|_| !s.crossings.is_empty())
        .map(|j| [j.kind as u32, j.size.to_bits()]);
    look.into_iter()
        .flatten()
        .chain(
            (s.line_shape != rosoom_core::LineShape::Connector)
                .then(|| [u32::MAX - 1, s.line_shape as u32, s.body_width().to_bits()])
                .into_iter()
                .flatten(),
        )
        .chain(
            s.crossings
                .iter()
                .flat_map(|(x, y)| [x.to_bits(), y.to_bits()]),
        )
        .chain(s.gaps.iter().flat_map(|g| {
            [
                u32::MAX,
                g.x.to_bits(),
                g.y.to_bits(),
                g.w.to_bits(),
                g.h.to_bits(),
            ]
        }))
}

impl ConnectorStrokeKey {
    fn from_stroke(s: &Stroke) -> Self {
        let curve = match s.curve {
            ConnectorCurve::Straight => (0, 0),
            ConnectorCurve::SmoothCubic => (1, 0),
            ConnectorCurve::Curved => (2, 0),
            ConnectorCurve::Rounded { radius } => (3, radius.to_bits()),
        };
        let cap = match s.cap {
            LineCap::Butt => 0u32,
            LineCap::Round => 1,
            LineCap::Square => 2,
        };
        let join = match s.join {
            LineJoin::Miter => 0u32,
            LineJoin::MiterClip => 1,
            LineJoin::Round => 2,
            LineJoin::Bevel => 3,
        };
        let flags = u32::from(s.start_arrow)
            | (u32::from(s.end_arrow) << 1)
            | (u32::from(s.start_fill) << 2)
            | (u32::from(s.end_fill) << 3)
            | (u32::from(s.sleek) << 4)
            | ((s.start_kind as u32) << 5)
            | ((s.end_kind as u32) << 12)
            | (cap << 19)
            | (join << 21);
        Self {
            width: s.width.to_bits(),
            dash_offset: s.dash_offset.to_bits(),
            start_inset: (s.start_inset + s.start_space).to_bits(),
            end_inset: (s.end_inset + s.end_space).to_bits(),
            start_size: s.start_size.map(f32::to_bits),
            end_size: s.end_size.map(f32::to_bits),
            label_gap: s
                .label_gap
                .map(|g| [g.x.to_bits(), g.y.to_bits(), g.w.to_bits(), g.h.to_bits()]),
            jumps: jump_bits(s).collect(),
            curve,
            flags,
            dash: s.dash.iter().map(|v| v.to_bits()).collect(),
        }
    }

    fn matches_stroke(&self, s: &Stroke) -> bool {
        if self.width != s.width.to_bits()
            || self.dash_offset != s.dash_offset.to_bits()
            || self.start_inset != (s.start_inset + s.start_space).to_bits()
            || self.end_inset != (s.end_inset + s.end_space).to_bits()
            || self.start_size != s.start_size.map(f32::to_bits)
            || self.end_size != s.end_size.map(f32::to_bits)
            || self.dash.len() != s.dash.len()
        {
            return false;
        }
        let curve = match s.curve {
            ConnectorCurve::Straight => (0, 0),
            ConnectorCurve::SmoothCubic => (1, 0),
            ConnectorCurve::Curved => (2, 0),
            ConnectorCurve::Rounded { radius } => (3, radius.to_bits()),
        };
        if self.curve != curve {
            return false;
        }
        let gap = s
            .label_gap
            .map(|g| [g.x.to_bits(), g.y.to_bits(), g.w.to_bits(), g.h.to_bits()]);
        if self.label_gap != gap || !jump_bits(s).eq(self.jumps.iter().copied()) {
            return false;
        }
        let cap = match s.cap {
            LineCap::Butt => 0u32,
            LineCap::Round => 1,
            LineCap::Square => 2,
        };
        let join = match s.join {
            LineJoin::Miter => 0u32,
            LineJoin::MiterClip => 1,
            LineJoin::Round => 2,
            LineJoin::Bevel => 3,
        };
        let flags = u32::from(s.start_arrow)
            | (u32::from(s.end_arrow) << 1)
            | (u32::from(s.start_fill) << 2)
            | (u32::from(s.end_fill) << 3)
            | (u32::from(s.sleek) << 4)
            | ((s.start_kind as u32) << 5)
            | ((s.end_kind as u32) << 12)
            | (cap << 19)
            | (join << 21);
        self.flags == flags
            && self
                .dash
                .iter()
                .zip(&s.dash)
                .all(|(&a, &b)| a == b.to_bits())
    }
}

struct CachedConnector {
    hash: u64,
    detail: usize,
    points: Vec<(u32, u32)>,
    stroke: ConnectorStrokeKey,
    clip: Option<[u32; 4]>,
    built: std::sync::Arc<rosoom_core::arrow::BuiltConnector>,
}

const CONNECTOR_CACHE_BUCKETS: usize = 2048;

struct ConnectorCache {
    buckets: Vec<[Option<CachedConnector>; 2]>,
    toggle: u64,
}

impl ConnectorCache {
    fn new() -> Self {
        let mut buckets = Vec::with_capacity(CONNECTOR_CACHE_BUCKETS);
        for _ in 0..CONNECTOR_CACHE_BUCKETS {
            buckets.push([None, None]);
        }
        Self { buckets, toggle: 0 }
    }
}

thread_local! {
    static CONNECTOR_CACHE: std::cell::RefCell<ConnectorCache> =
        std::cell::RefCell::new(ConnectorCache::new());
}

#[inline]
fn fnv_u32(mut h: u64, v: u32) -> u64 {
    h ^= u64::from(v);
    h.wrapping_mul(0x100000001b3)
}

fn hash_connector(points: &[(f32, f32)], s: &Stroke, clip: Option<[u32; 4]>) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    h = fnv_u32(h, points.len() as u32);
    for &(x, y) in points {
        h = fnv_u32(h, x.to_bits());
        h = fnv_u32(h, y.to_bits());
    }
    h = fnv_u32(h, s.width.to_bits());
    h = fnv_u32(h, s.dash_offset.to_bits());
    h = fnv_u32(h, s.sketch.to_bits());
    h = fnv_u32(h, (s.start_inset + s.start_space).to_bits());
    h = fnv_u32(h, (s.end_inset + s.end_space).to_bits());
    h = fnv_u32(h, s.start_size.map_or(0, f32::to_bits));
    h = fnv_u32(h, s.end_size.map_or(0, f32::to_bits));
    h = fnv_u32(
        h,
        u32::from(s.start_arrow)
            | (u32::from(s.end_arrow) << 1)
            | (u32::from(s.start_fill) << 2)
            | (u32::from(s.end_fill) << 3)
            | (u32::from(s.sleek) << 4)
            | ((s.start_kind as u32) << 5)
            | ((s.end_kind as u32) << 12),
    );
    match s.curve {
        ConnectorCurve::Straight => h = fnv_u32(h, 0),
        ConnectorCurve::SmoothCubic => h = fnv_u32(h, 1),
        ConnectorCurve::Curved => h = fnv_u32(h, 2),
        ConnectorCurve::Rounded { radius } => {
            h = fnv_u32(h, 3);
            h = fnv_u32(h, radius.to_bits());
        }
    }
    if let Some(g) = s.label_gap {
        h = fnv_u32(h, g.x.to_bits());
        h = fnv_u32(h, g.y.to_bits());
        h = fnv_u32(h, g.w.to_bits());
        h = fnv_u32(h, g.h.to_bits());
    }
    for v in jump_bits(s) {
        h = fnv_u32(h, v);
    }
    for &d in &s.dash {
        h = fnv_u32(h, d.to_bits());
    }
    if let Some(c) = clip {
        for v in c {
            h = fnv_u32(h, v);
        }
    }
    h
}

fn cached_build_connector(
    points: &[(f32, f32)],
    stroke: &Stroke,
    clip: Option<Box2>,
    detail: usize,
) -> Result<std::sync::Arc<rosoom_core::arrow::BuiltConnector>> {
    if points.len() > 64 {
        return Ok(std::sync::Arc::new(
            rosoom_core::arrow::build_connector_detailed(points, stroke, clip, detail)?,
        ));
    }
    let clip_bits = clip.map(|c| [c.x.to_bits(), c.y.to_bits(), c.w.to_bits(), c.h.to_bits()]);
    let hash = fnv_u32(hash_connector(points, stroke, clip_bits), detail as u32);
    let bucket_idx = (hash as usize) & (CONNECTOR_CACHE_BUCKETS - 1);

    let hit = CONNECTOR_CACHE.with(|cell| {
        let cache = cell.borrow();
        for entry in cache.buckets[bucket_idx].iter().flatten() {
            if entry.hash == hash
                && entry.detail == detail
                && entry.clip == clip_bits
                && entry.points.len() == points.len()
                && entry
                    .points
                    .iter()
                    .zip(points)
                    .all(|(&(ax, ay), &(bx, by))| ax == bx.to_bits() && ay == by.to_bits())
                && entry.stroke.matches_stroke(stroke)
            {
                return Some(std::sync::Arc::clone(&entry.built));
            }
        }
        None
    });
    if let Some(built) = hit {
        return Ok(built);
    }

    let built = std::sync::Arc::new(rosoom_core::arrow::build_connector_detailed(
        points, stroke, clip, detail,
    )?);
    CONNECTOR_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        cache.toggle = cache.toggle.wrapping_add(1);
        let slot = if cache.buckets[bucket_idx][0].is_none() {
            0
        } else if cache.buckets[bucket_idx][1].is_none() {
            1
        } else {
            (cache.toggle as usize) & 1
        };
        cache.buckets[bucket_idx][slot] = Some(CachedConnector {
            hash,
            detail,
            points: points
                .iter()
                .map(|&(x, y)| (x.to_bits(), y.to_bits()))
                .collect(),
            stroke: ConnectorStrokeKey::from_stroke(stroke),
            clip: clip_bits,
            built: std::sync::Arc::clone(&built),
        });
    });
    Ok(built)
}
