// SPDX-License-Identifier: MPL-2.0
//! Draws a page as shapes and text instead of pixels, for printing and PDF
//! files. A host brings the paper, a [`Surface`], and gets the same drawing the
//! raster shows, in page pixels.
use super::*;
use std::sync::Arc;
use usvg::tiny_skia_path::PathStroker;

/// The colour of a shape. Gradients go on past their ends in the last colour.
#[derive(Clone, Debug, PartialEq)]
pub enum Ink {
    Solid(Color),
    Linear {
        start: (f32, f32),
        end: (f32, f32),
        stops: Vec<(f32, Color)>,
    },
    Radial {
        center: (f32, f32),
        radius: f32,
        stops: Vec<(f32, Color)>,
    },
}

/// How a line is drawn. An empty `dash` is a whole line.
#[derive(Clone, Debug, PartialEq)]
pub struct Pen {
    pub width: f32,
    pub cap: LineCap,
    pub join: LineJoin,
    pub miter: f32,
    pub dash: Vec<f32>,
    pub dash_offset: f32,
}

impl Pen {
    fn new(width: f32) -> Self {
        Self {
            width,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter: 4.,
            dash: vec![],
            dash_offset: 0.,
        }
    }
    fn dashed(mut self, dash: &[f32], offset: f32) -> Self {
        // What the raster cannot dash is a whole line there.
        if sk::StrokeDash::new(dash.to_vec(), offset).is_some() {
            self.dash = dash.to_vec();
            self.dash_offset = offset;
        }
        self
    }
}

/// What a page is drawn on. Every `push` is ended by one `pop`.
pub trait Surface {
    fn push_transform(&mut self, transform: Transform);
    fn push_clip(&mut self, path: &Path, even_odd: bool);
    /// What follows is drawn together and then as a whole this opaque.
    fn push_opacity(&mut self, opacity: f32);
    fn pop(&mut self);
    fn fill(&mut self, path: &Path, ink: &Ink, even_odd: bool);
    fn stroke(&mut self, path: &Path, ink: &Ink, pen: &Pen);
    /// One line of `text`. The glyphs lie from `x`, on the baseline `y`.
    /// `look` has the colour of a glyph and how far it leans, for its height.
    fn text(
        &mut self,
        text: &str,
        line: &Line,
        x: f32,
        y: f32,
        look: &dyn Fn(&Glyph) -> (Color, f32),
    );
    /// Rows of premultiplied red, green, blue and opacity over a rectangle.
    fn pixels(&mut self, rgba: &Arc<[u8]>, size: (u32, u32), bounds: Box2);
}

/// What a page on paper does not have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drawn {
    /// Something could not be drawn.
    pub partial: bool,
    /// There are so many hatches that some became one color.
    pub flat: bool,
}

/// Draw the page without its paper. What lies outside `view` may be left out.
pub fn draw_page(
    page: &Page,
    view: Option<Box2>,
    surface: &mut dyn Surface,
    cancel: &dyn Fn() -> bool,
) -> Result<Drawn> {
    let mut walker = Walker {
        on: surface,
        cancel,
        // Room for the arrowheads, which reach over the end of their line.
        view: view.and_then(|v| box_rect(v)?.outset(64., 64.)),
        hatches: HATCHES,
        drawn: Drawn::default(),
    };
    walker.items(&page.items, Transform::identity(), 0)?;
    ensure!(!cancel(), "cancelled");
    Ok(walker.drawn)
}

/// A line with more dashes than this is not worth its file size.
const PARTS: f32 = 16384.;
/// What all hatches of a page have together. A line is up to 70 bytes of a file
/// before it is packed, so these are 9 MB. A whole A0 sheet of bricks has 4,700
/// lines with 6 million dashes.
const HATCHES: hatch::Room = hatch::Room {
    lines: 131_072.,
    dashes: 8_000_000.,
};
/// The edge of the picture that a repeated picture is put together to.
const BLOCK: u32 = 1024;

struct Walker<'a> {
    on: &'a mut dyn Surface,
    cancel: &'a dyn Fn() -> bool,
    view: Option<sk::Rect>,
    /// What is left of [`HATCHES`].
    hatches: hatch::Room,
    drawn: Drawn,
}

impl Walker<'_> {
    fn unseen(&self, item: &Item, tr: Transform, depth: u8) -> bool {
        let Some(view) = self.view else { return false };
        group_bounds(std::slice::from_ref(item), tr, depth).is_some_and(|b| {
            b.right() < view.left()
                || b.left() > view.right()
                || b.bottom() < view.top()
                || b.top() > view.bottom()
        })
    }

    fn items(&mut self, items: &[Item], tr: Transform, depth: u8) -> Result<()> {
        ensure!(depth <= 64, "transform depth");
        for item in items {
            ensure!(!(self.cancel)(), "cancelled");
            if !self.unseen(item, tr, depth) {
                self.item(item, tr, depth)?;
            }
        }
        Ok(())
    }

    fn item(&mut self, item: &Item, tr: Transform, depth: u8) -> Result<()> {
        match item {
            Item::Shape(s) => {
                self.shape(&s.path, s.fill.as_ref(), s.stroke.as_ref(), s.rule, tr);
            }
            Item::Connector { points, stroke } => self.connector(points, stroke)?,
            Item::Text(t) => self.text(t),
            Item::Shadow(items) => {
                // The page is whole without it.
                let drawn = self.drawn;
                self.items(items, tr, depth + 1)?;
                self.drawn = drawn;
            }
            Item::Svg(t) => {
                if !(t.patterns().is_empty()
                    && t.filters().is_empty()
                    && t.masks().is_empty()
                    && t.clip_paths().is_empty())
                {
                    self.drawn.partial = true;
                    return Ok(());
                }
                self.svg(t.root(), depth)?;
            }
            Item::Placeholder { bounds, .. } => {
                let hatch = Fill::Hatch {
                    foreground: [176, 185, 196, 255],
                    background: [240, 243, 247, 255],
                    tile: rosoom_core::hatch::FALLING,
                };
                for s in preset("rect", *bounds, &[])? {
                    self.shape(&s.path, Some(&hatch), s.stroke.as_ref(), s.rule, tr);
                }
            }
            Item::Group {
                opacity,
                transform,
                clip,
                items,
            } => {
                if *opacity <= 0. || items.is_empty() {
                    return Ok(());
                }
                self.on.push_transform(*transform);
                if *opacity < 1. {
                    self.on.push_opacity(*opacity);
                }
                if let Some(clip) = clip {
                    self.on.push_clip(clip, false);
                }
                let result = self.items(items, tr.pre_concat(*transform), depth + 1);
                if clip.is_some() {
                    self.on.pop();
                }
                if *opacity < 1. {
                    self.on.pop();
                }
                self.on.pop();
                result?;
            }
        }
        Ok(())
    }

    fn text(&mut self, t: &TextBox) {
        if t.halo.is_some() {
            let plain = TextBox {
                halo: None,
                ..t.clone()
            };
            if let (Some(bounds), Ok(letters)) = (box_rect(t.clip_box()), LocalText.layout(&plain))
            {
                self.on.push_clip(&PathBuilder::from_rect(bounds), false);
                for shape in text::halos(t, &letters) {
                    let Some(line) = &shape.stroke else { continue };
                    let pen = Pen {
                        cap: line.cap,
                        join: line.join,
                        ..Pen::new(line.width)
                    };
                    self.on.stroke(&shape.path, &Ink::Solid(line.color), &pen);
                }
                self.on.pop();
            }
            return self.text(&plain);
        }
        if t.has_math()
            && let Some(layout) = rosoom_core::math::layout_math_box(t)
        {
            let Some(bounds) = box_rect(t.clip_box()) else {
                self.drawn.partial |= !t.text.trim().is_empty();
                return;
            };
            self.on.push_clip(&PathBuilder::from_rect(bounds), false);
            let look = |g: &Glyph| (text::ink(t, g), text::slant(t, g));
            let mut baseline = layout.first_baseline(t);
            for (li, mline) in layout.lines.iter().enumerate() {
                if li > 0 {
                    baseline += layout.lines[li - 1].descent + mline.ascent;
                }
                let left = t.left_at(mline.source_start, mline.width);
                if !mline.text_line.glyphs.is_empty() {
                    self.on
                        .text(&mline.synth_text, &mline.text_line, left, baseline, &look);
                    for (from, to, size, ink) in text::underlines(t, &mline.text_line) {
                        let y = baseline + size * 0.1;
                        if let Some(rect) =
                            sk::Rect::from_ltrb(left + from, y, left + to, y + size * 0.06)
                        {
                            let path = PathBuilder::from_rect(rect);
                            self.on.fill(&path, &Ink::Solid(ink), false);
                        }
                    }
                }
                for pe in &mline.equations {
                    let eq = &pe.equation;
                    let k = pe.scale;
                    let ex = left + pe.x;
                    let eq_top = baseline - eq.em * rosoom_core::math::AXIS_OFFSET_EM - eq.axis * k;
                    if !eq.glyphs.is_empty() && !eq.pdf_text.is_empty() {
                        let pdf_line = eq.to_pdf_line(0.0, eq_top - baseline, k);
                        let eq_look = |g: &Glyph| {
                            let mg = g.span.and_then(|i| eq.glyphs.get(i));
                            let color = mg.and_then(|m| m.color).unwrap_or(pe.color);
                            let lean = if mg.is_some_and(|m| m.italic)
                                && g.font.try_face().is_none_or(|f| !f.is_italic())
                            {
                                0.2
                            } else {
                                0.0
                            };
                            (color, lean)
                        };
                        self.on
                            .text(&eq.pdf_text, &pdf_line, ex, baseline, &eq_look);
                    }
                    let ink = Ink::Solid(pe.color);
                    for mp in &eq.paths {
                        let Some((path, stroke_w)) = mp.to_path(ex, eq_top, k) else {
                            continue;
                        };
                        match stroke_w {
                            None => self.on.fill(&path, &ink, false),
                            Some(w) => {
                                let pen = Pen {
                                    cap: LineCap::Round,
                                    join: LineJoin::Round,
                                    ..Pen::new(w)
                                };
                                self.on.stroke(&path, &ink, &pen);
                            }
                        }
                    }
                }
            }
            self.on.pop();
            return;
        }
        let place = |lines| Some((lines, box_rect(t.clip_box())?));
        let Some((lines, bounds)) = t.shaped_lines().ok().and_then(place) else {
            self.drawn.partial |= !t.text.trim().is_empty();
            return;
        };
        let sizes = t.line_sizes(&lines);
        let mut baseline = t.first_baseline(&sizes);
        // Text that does not fit ends at its box, as on the screen.
        self.on.push_clip(&PathBuilder::from_rect(bounds), false);
        let look = |g: &Glyph| (text::ink(t, g), text::slant(t, g));
        for (i, line) in lines.iter().enumerate() {
            let left = t.left_at(line.range.start, line.width);
            self.on.text(&t.text, line, left, baseline, &look);
            for (from, to, size, ink) in text::underlines(t, line) {
                let y = baseline + size * 0.1;
                if let Some(rect) = sk::Rect::from_ltrb(left + from, y, left + to, y + size * 0.06)
                {
                    let path = PathBuilder::from_rect(rect);
                    self.on.fill(&path, &Ink::Solid(ink), false);
                }
            }
            baseline += sizes.get(i + 1).copied().unwrap_or(t.size) * 1.3;
        }
        self.on.pop();
    }

    fn connector(&mut self, points: &[(f32, f32)], stroke: &Stroke) -> Result<()> {
        ensure!(
            points.len() >= 2 && points.iter().all(|&(x, y)| x.is_finite() && y.is_finite()),
            "connector endpoints"
        );
        ensure!(valid(stroke), "invalid stroke");
        let built = rosoom_core::arrow::build_connector(points, stroke)?;
        let ink = Ink::Solid(stroke.color);
        let shaft = Pen {
            cap: built.shaft_cap,
            join: built.shaft_join,
            miter: stroke.miter.clamp(1., 32.),
            ..Pen::new(stroke.width)
        };
        let head = Pen {
            cap: LineCap::Round,
            join: built.head_stroke_join,
            ..Pen::new(built.head_stroke_width)
        };
        // The parts lie over each other: a see-through line is one shape.
        let alpha = stroke.color[3];
        let blanks = built.head_blanks.iter().flatten().count();
        let parts =
            blanks + built.shaft_paths.len() + built.head_fills.len() + built.head_strokes.len();
        let together = alpha < 255 && parts > 1;
        let ink = if together {
            self.on.push_opacity(f32::from(alpha) / 255.);
            let [r, g, b, _] = stroke.color;
            Ink::Solid([r, g, b, 255])
        } else {
            ink
        };
        for path in &built.shaft_paths {
            self.on.stroke(path, &ink, &shaft);
        }
        for (path, [r, g, b]) in built.head_blanks.iter().zip(stroke.paper) {
            if let Some(path) = path {
                let alpha = if together { 255 } else { alpha };
                self.on.fill(path, &Ink::Solid([r, g, b, alpha]), false);
            }
        }
        for path in &built.head_fills {
            self.on.fill(path, &ink, false);
        }
        for path in &built.head_strokes {
            self.on.stroke(path, &ink, &head);
        }
        if together {
            self.on.pop();
        }
        Ok(())
    }

    fn shape(
        &mut self,
        path: &Path,
        fill: Option<&Fill>,
        stroke: Option<&Stroke>,
        rule: rosoom_core::FillRule,
        tr: Transform,
    ) {
        if let Some(fill) = fill {
            self.fill(path, fill, rule == rosoom_core::FillRule::EvenOdd, tr);
        }
        let Some(s) = stroke else { return };
        if !valid(s) {
            self.drawn.partial = true;
            return;
        }
        let points = path.points();
        // Too many dashes become one line, as on the screen.
        let length: f32 = points.windows(2).map(|p| p[0].distance(p[1])).sum();
        let count = length / s.dash.iter().sum::<f32>() * s.dash.len() as f32;
        let ink = Ink::Solid(s.color);
        let mut pen = Pen {
            cap: s.cap,
            join: s.join,
            miter: s.miter.clamp(1., 32.),
            ..Pen::new(s.width)
        };
        if length < 100000. && count <= PARTS {
            pen = pen.dashed(&s.dash, s.dash_offset);
        }
        self.on.stroke(path, &ink, &pen);
        for (path, open) in arrowheads(path, s) {
            if open {
                self.on.stroke(&path, &ink, &Pen::new(s.width));
            } else {
                self.on.fill(&path, &ink, false);
            }
        }
    }

    /// The part of an area that can be seen on the sheet.
    fn on_sheet(&self, area: sk::Rect, tr: Transform) -> Option<sk::Rect> {
        let Some(view) = self.view else {
            return Some(area);
        };
        area.intersect(&view.transform(tr.invert()?)?)
    }

    fn fill(&mut self, path: &Path, fill: &Fill, even_odd: bool, tr: Transform) {
        let b = path.bounds();
        // A straight line has no inside.
        if b.width() == 0. || b.height() == 0. {
            return;
        }
        match fill {
            Fill::Solid(c) => self.on.fill(path, &Ink::Solid(*c), even_odd),
            Fill::Linear { start, end, stops } => {
                let ink = Ink::Linear {
                    start: *start,
                    end: *end,
                    stops: stops.clone(),
                };
                self.on.fill(path, &ink, even_odd);
            }
            Fill::Radial {
                center,
                radius,
                stops,
            } => {
                let ink = Ink::Radial {
                    center: *center,
                    radius: *radius,
                    stops: stops.clone(),
                };
                self.on.fill(path, &ink, even_odd);
            }
            Fill::Hatch {
                foreground,
                background,
                tile,
            } => {
                let Some(area) = self.on_sheet(b, tr) else {
                    return;
                };
                let Some((lines, left)) = hatch::lines(tile, area, self.hatches) else {
                    self.drawn.flat = true;
                    let mean = rosoom_core::hatch::mean(*foreground, *background, tile);
                    self.on.fill(path, &Ink::Solid(mean), even_odd);
                    return;
                };
                self.hatches = left;
                self.on.fill(path, &Ink::Solid(*background), even_odd);
                let ink = Ink::Solid(*foreground);
                self.on.push_clip(path, even_odd);
                match lines {
                    hatch::Lines::Bars(bars) => self.on.fill(&bars, &ink, false),
                    hatch::Lines::Dashes(list) => {
                        for hatch::Dashes { path, width, dash } in list {
                            // The page ends with an error then.
                            if (self.cancel)() {
                                break;
                            }
                            self.on
                                .stroke(&path, &ink, &Pen::new(width).dashed(&dash, 0.));
                        }
                    }
                }
                self.on.pop();
            }
            Fill::Photo(photo) => {
                self.on.push_clip(path, even_odd);
                let area = Box2::new(b.x(), b.y(), b.width(), b.height());
                if photo
                    .with_pixels(|pixels, w, h| self.on.pixels(pixels, (w, h), area))
                    .is_err()
                {
                    self.drawn.partial = true;
                }
                self.on.pop();
            }
            Fill::Image {
                width,
                height,
                rgba,
                repeat,
            } => {
                let size = (*width, *height);
                let bytes = u64::from(*width) * u64::from(*height) * 4;
                if bytes == 0 || bytes > 4 * 4194304 || rgba.len() as u64 != bytes {
                    self.drawn.partial = true;
                    return;
                }
                self.on.push_clip(path, even_odd);
                if *repeat {
                    self.repeat(rgba, size, b);
                } else {
                    let area = Box2::new(b.x(), b.y(), b.width(), b.height());
                    self.on.pixels(rgba, size, area);
                }
                self.on.pop();
            }
        }
    }

    /// Cover an area with a picture at its own size, laid from the origin.
    /// Small pictures are put together first, so that few are drawn.
    fn repeat(&mut self, rgba: &Arc<[u8]>, (w, h): (u32, u32), area: sk::Rect) {
        let (across, down) = ((BLOCK / w).max(1), (BLOCK / h).max(1));
        let (bw, bh) = (w * across, h * down);
        let block: Arc<[u8]> = if across * down == 1 {
            rgba.clone()
        } else {
            let row = w as usize * 4;
            let mut out = Vec::with_capacity(bw as usize * bh as usize * 4);
            for y in 0..bh as usize {
                let from = y % h as usize * row;
                for _ in 0..across {
                    out.extend_from_slice(&rgba[from..from + row]);
                }
            }
            out.into()
        };
        let (fw, fh) = (bw as f32, bh as f32);
        let (x0, x1) = ((area.left() / fw).floor(), (area.right() / fw).ceil());
        let (y0, y1) = ((area.top() / fh).floor(), (area.bottom() / fh).ceil());
        if (x1 - x0) * (y1 - y0) > 1024. {
            self.drawn.partial = true;
            return;
        }
        for y in y0 as i32..y1 as i32 {
            for x in x0 as i32..x1 as i32 {
                let at = Box2::new(x as f32 * fw, y as f32 * fh, fw, fh);
                self.on.pixels(&block, (bw, bh), at);
            }
        }
    }

    fn svg(&mut self, g: &usvg::Group, depth: u8) -> Result<()> {
        ensure!(depth <= 64, "transform depth");
        let opacity = g.opacity().get();
        if opacity == 0. || g.children().is_empty() {
            return Ok(());
        }
        let moved = !g.transform().is_identity();
        if moved {
            self.on.push_transform(g.transform());
        }
        if opacity < 1. {
            self.on.push_opacity(opacity);
        }
        let mut result = Ok(());
        for node in g.children() {
            result = match node {
                _ if (self.cancel)() => Err(anyhow::anyhow!("cancelled")),
                usvg::Node::Group(g) => self.svg(g, depth + 1),
                usvg::Node::Text(t) => self.svg(t.flattened(), depth + 1),
                usvg::Node::Path(p) => {
                    self.svg_path(p);
                    Ok(())
                }
                usvg::Node::Image(i) => {
                    self.svg_image(i);
                    Ok(())
                }
            };
            if result.is_err() {
                break;
            }
        }
        if opacity < 1. {
            self.on.pop();
        }
        if moved {
            self.on.pop();
        }
        result
    }

    fn svg_image(&mut self, image: &usvg::Image) {
        if !image.is_visible() {
            return;
        }
        let size = image.size();
        let area = Box2::new(0., 0., size.width(), size.height());
        let item = match image.kind() {
            usvg::ImageKind::PNG(data) => {
                rosoom_core::cloud::Raster::decode(data).and_then(|r| r.item(area))
            }
            _ => Err(anyhow::anyhow!("SVG image")),
        };
        if item
            .and_then(|i| self.item(&i, Transform::identity(), 0))
            .is_err()
        {
            self.drawn.partial = true;
        }
    }

    fn svg_path(&mut self, p: &usvg::Path) {
        if !p.is_visible() {
            return;
        }
        let path = p.data();
        let b = path.bounds();
        for fill in [true, false] {
            if fill == (p.paint_order() == usvg::PaintOrder::FillAndStroke) {
                let Some(f) = p.fill() else { continue };
                if b.width() == 0. || b.height() == 0. {
                    continue;
                }
                let even_odd = f.rule() == usvg::FillRule::EvenOdd;
                self.painted(path, f.paint(), f.opacity(), even_odd);
            } else if let Some(s) = p.stroke() {
                let stroke = s.to_tiny_skia();
                if let usvg::Paint::Color(c) = s.paint() {
                    let ink = Ink::Solid([c.red, c.green, c.blue, s.opacity().to_u8()]);
                    let pen = Pen {
                        cap: stroke.line_cap,
                        join: stroke.line_join,
                        miter: stroke.miter_limit,
                        ..Pen::new(stroke.width)
                    };
                    let dash = s.dasharray().unwrap_or_default();
                    let pen = pen.dashed(dash, s.dashoffset());
                    self.on.stroke(path, &ink, &pen);
                    continue;
                }
                // The colours of a gradient lie in the line, so fill its outline.
                let exact = PathStroker::compute_resolution_scale(&Transform::from_scale(8., 8.));
                let mut plain = stroke.clone();
                let dashed = match plain.dash.take() {
                    Some(dash) => path.dash(&dash, exact),
                    None => Some(path.clone()),
                };
                if let Some(outline) = dashed.and_then(|d| d.stroke(&plain, exact)) {
                    self.painted(&outline, s.paint(), s.opacity(), false);
                }
            }
        }
    }

    fn painted(&mut self, path: &Path, paint: &usvg::Paint, alpha: usvg::Opacity, even_odd: bool) {
        let (gradient, transform) = match paint {
            usvg::Paint::Color(c) => {
                let ink = Ink::Solid([c.red, c.green, c.blue, alpha.to_u8()]);
                return self.on.fill(path, &ink, even_odd);
            }
            usvg::Paint::LinearGradient(g) => (&***g as &usvg::BaseGradient, g.transform()),
            usvg::Paint::RadialGradient(g) => (&***g as &usvg::BaseGradient, g.transform()),
            usvg::Paint::Pattern(_) => {
                self.drawn.partial = true;
                return;
            }
        };
        let mut stops: Vec<(f32, Color)> = gradient
            .stops()
            .iter()
            .map(|s| {
                let c = s.color();
                let color = [c.red, c.green, c.blue, (s.opacity() * alpha).to_u8()];
                (s.offset().get(), color)
            })
            .collect();
        let Some(&(_, last)) = stops.last() else {
            return;
        };
        // The gradient lies in a space of its own: draw the path there.
        let there = transform
            .invert()
            .and_then(|back| path.clone().transform(back));
        let Some(there) = there else {
            return self.on.fill(path, &Ink::Solid(last), even_odd);
        };
        let b = there.bounds();
        let corners = [
            (b.left(), b.top()),
            (b.right(), b.top()),
            (b.right(), b.bottom()),
            (b.left(), b.bottom()),
        ];
        let ink = match paint {
            usvg::Paint::LinearGradient(g) => {
                let (x1, y1) = (g.x1(), g.y1());
                let (dx, dy) = (g.x2() - x1, g.y2() - y1);
                let square = dx * dx + dy * dy;
                if square <= 0. {
                    Ink::Solid(last)
                } else {
                    let at = corners.map(|(x, y)| ((x - x1) * dx + (y - y1) * dy) / square);
                    let from = at.into_iter().fold(f32::INFINITY, f32::min);
                    let to = at.into_iter().fold(f32::NEG_INFINITY, f32::max);
                    let (from, to) = repeated(&mut stops, g.spread_method(), from, to);
                    Ink::Linear {
                        start: (x1 + dx * from, y1 + dy * from),
                        end: (x1 + dx * to, y1 + dy * to),
                        stops,
                    }
                }
            }
            usvg::Paint::RadialGradient(g) => {
                // The focus is drawn in the middle.
                let (cx, cy, r) = (g.cx(), g.cy(), g.r().get());
                let far = corners.map(|(x, y)| (x - cx).hypot(y - cy) / r);
                let to = far.into_iter().fold(0., f32::max);
                let (_, to) = repeated(&mut stops, g.spread_method(), 0., to);
                Ink::Radial {
                    center: (cx, cy),
                    radius: r * to,
                    stops,
                }
            }
            _ => return,
        };
        self.on.push_transform(transform);
        self.on.fill(&there, &ink, even_odd);
        self.on.pop();
    }
}

fn valid(s: &Stroke) -> bool {
    s.width > 0.
        && s.width <= 512.
        && s.dash.len() <= 64
        && s.dash.iter().all(|v| *v >= 0.5 && v.is_finite())
}

/// Write the repetitions of a gradient between two places out as stops.
/// Returns where the new gradient starts and ends, in lengths of the old one.
fn repeated(
    stops: &mut Vec<(f32, Color)>,
    spread: usvg::SpreadMethod,
    from: f32,
    to: f32,
) -> (f32, f32) {
    let (from, to) = (from.floor(), to.ceil());
    // A fine repetition cannot be told from its middle colour.
    if spread == usvg::SpreadMethod::Pad || !(1. ..=64.).contains(&(to - from)) {
        return (0., 1.);
    }
    let once = std::mem::take(stops);
    for i in from as i32..to as i32 {
        let back = spread == usvg::SpreadMethod::Reflect && i.rem_euclid(2) == 1;
        let mut place = |at: f32, color| {
            stops.push(((i as f32 + at - from) / (to - from), color));
        };
        if back {
            once.iter().rev().for_each(|&(at, c)| place(1. - at, c));
        } else {
            once.iter().for_each(|&(at, c)| place(at, c));
        }
    }
    (from, to)
}
