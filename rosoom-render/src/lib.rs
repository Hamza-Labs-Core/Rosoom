// SPDX-License-Identifier: MPL-2.0
//! Bounded CPU renderer. Keeps page coordinates independent of device scale.
use anyhow::{Context, Result, ensure};
pub use resvg::tiny_skia as sk;
use rosoom_core::*;
use sk::{FillRule, Mask, Paint, Pixmap, Point, SpreadMode};
mod text;
pub use text::LocalText;
const PIXELS: u64 = 8_388_608;
fn rgba([r, g, b, a]: Color) -> sk::Color {
    sk::Color::from_rgba8(r, g, b, a)
}
fn point((x, y): (f32, f32)) -> Point {
    Point::from_xy(x, y)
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
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ensure!(
            w <= 8192 && h <= 8192 && u64::from(w) * u64::from(h) <= PIXELS && tr.is_valid(),
            "invalid viewport"
        );
        let mut pix = Pixmap::new(w, h).context("empty canvas")?;
        pix.fill(sk::Color::WHITE);
        let mut painter = Painter {
            pix: &mut pix,
            text,
            budget: 2_000_000,
            coverage: 256_000_000,
            mask_pixels: 256_000_000,
            cancel,
        };
        painter.draw(&p.items, tr, None, 0)?;
        Ok(pix)
    }))
    .map_err(|_| anyhow::anyhow!("rasterizer rejected geometry"))?
}
struct Painter<'a> {
    pix: &'a mut Pixmap,
    text: &'a dyn TextEngine,
    budget: usize,
    coverage: usize,
    mask_pixels: usize,
    cancel: &'a dyn Fn() -> bool,
}
impl Painter<'_> {
    fn charge(&mut self, area: f32) -> Result<()> {
        self.coverage = self
            .coverage
            .checked_sub(area.ceil() as usize)
            .context("render coverage limit")?;
        Ok(())
    }
    fn svg_work(&mut self, g: &usvg::Group, tr: Transform) -> Result<()> {
        ensure!(!g.should_isolate(), "isolated SVG layer");
        for n in g.children() {
            ensure!(!(self.cancel)(), "cancelled");
            self.budget = self.budget.checked_sub(10).context("node budget")?;
            match n {
                usvg::Node::Group(g) => self.svg_work(g, tr)?,
                usvg::Node::Text(t) => self.svg_work(t.flattened(), tr)?,
                usvg::Node::Path(p) => {
                    self.budget = self
                        .budget
                        .checked_sub(p.data().points().len())
                        .context("SVG path budget")?;
                    let b = n
                        .abs_stroke_bounding_box()
                        .transform(tr)
                        .context("device SVG bounds")?;
                    let scale = max_scale(tr.pre_concat(n.abs_transform()));
                    ensure!(
                        scale <= 100000.
                            && p.stroke().is_none_or(|s| s.width().get() * scale <= 8192.),
                        "device stroke scale"
                    );
                    self.charge(
                        b.width().ceil().max(1.).min(self.pix.width() as f32)
                            * b.height().ceil().max(1.).min(self.pix.height() as f32),
                    )?
                }
                usvg::Node::Image(_) => anyhow::bail!("external SVG image"),
            }
        }
        Ok(())
    }
    fn draw(
        &mut self,
        items: &[Item],
        tr: Transform,
        mask: Option<&Mask>,
        depth: u8,
    ) -> Result<()> {
        ensure!(depth <= 16 && tr.is_valid(), "transform depth");
        for i in items {
            ensure!(!(self.cancel)(), "cancelled");
            self.budget = self.budget.checked_sub(10).context("item limit")?;
            match i {
                Item::Svg(t) => {
                    self.svg_work(t.root(), tr)?;
                    ensure!(
                        t.patterns().is_empty()
                            && t.filters().is_empty()
                            && t.masks().is_empty()
                            && t.clip_paths().is_empty(),
                        "unsupported SVG resources"
                    );
                    if let Some(m) = mask {
                        let mut layer =
                            Pixmap::new(self.pix.width(), self.pix.height()).context("layer")?;
                        resvg::render(t, tr, &mut layer.as_mut());
                        self.pix.draw_pixmap(
                            0,
                            0,
                            layer.as_ref(),
                            &Default::default(),
                            Transform::identity(),
                            Some(m),
                        );
                    } else {
                        resvg::render(t, tr, &mut self.pix.as_mut())
                    }
                }
                Item::Group {
                    items,
                    transform,
                    clip,
                    opacity,
                } => {
                    let t = tr.pre_concat(*transform);
                    if *opacity < 1. {
                        if *opacity <= 0. {
                            continue;
                        }
                        ensure!(depth < 4, "layer limit");
                        self.charge(self.pix.width() as f32 * self.pix.height() as f32)?;
                        let mut layer = Pixmap::new(self.pix.width(), self.pix.height())
                            .context("opacity layer")?;
                        std::mem::swap(&mut layer, self.pix);
                        let group = Item::Group {
                            items: items.clone(),
                            transform: *transform,
                            clip: clip.clone(),
                            opacity: 1.,
                        };
                        let result = self.draw(&[group], tr, None, depth + 1);
                        std::mem::swap(&mut layer, self.pix);
                        result?;
                        self.pix.draw_pixmap(
                            0,
                            0,
                            layer.as_ref(),
                            &sk::PixmapPaint {
                                opacity: *opacity,
                                ..Default::default()
                            },
                            Transform::identity(),
                            mask,
                        );
                        continue;
                    }
                    if let Some(path) = clip {
                        ensure!(depth < 4, "clip memory budget");
                        let mut m = if let Some(m) = mask {
                            m.clone()
                        } else {
                            let mut m =
                                Mask::new(self.pix.width(), self.pix.height()).context("mask")?;
                            m.data_mut().fill(255);
                            m
                        };
                        m.intersect_path(path, FillRule::Winding, true, t);
                        self.draw(items, t, Some(&m), depth + 1)?
                    } else {
                        self.draw(items, t, mask, depth + 1)?
                    }
                }
                Item::Text(txt) => {
                    let Ok(outlines) = self.text.layout(txt) else {
                        continue;
                    };
                    let b = txt.bounds;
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
                    if exceeds {
                        // Account separately for the full-surface clip masks allocated by tiny-skia.
                        // Skip excess clipped labels without losing the rest of the diagram.
                        let mask_size = self.pix.width() as usize * self.pix.height() as usize;
                        let Some(left) = self.mask_pixels.checked_sub(mask_size) else {
                            continue;
                        };
                        self.mask_pixels = left;
                        if let Some(rect) = sk::Rect::from_xywh(b.x, b.y, b.w, b.h) {
                            let group = Item::Group {
                                items: outlines,
                                transform: Transform::identity(),
                                clip: Some(PathBuilder::from_rect(rect)),
                                opacity: 1.,
                            };
                            self.draw(&[group], tr, mask, depth + 1)?
                        }
                    } else {
                        self.draw(&outlines, tr, mask, depth + 1)?
                    }
                }
                Item::Placeholder { bounds, .. } => {
                    for s in preset("rect", *bounds, &[])? {
                        self.paint(
                            &s.path,
                            Some(&Fill::Hatch {
                                foreground: [176, 185, 196, 255],
                                background: [240, 243, 247, 255],
                            }),
                            s.stroke.as_ref(),
                            s.rule,
                            tr,
                            mask,
                        )?
                    }
                }
                Item::Shape(s) => self.paint(
                    &s.path,
                    s.fill.as_ref(),
                    s.stroke.as_ref(),
                    s.rule,
                    tr,
                    mask,
                )?,
                Item::Connector { points, stroke } => {
                    ensure!(points.len() >= 2, "connector endpoints");
                    let mut p = PathBuilder::new();
                    p.move_to(points[0].0, points[0].1);
                    for &(x, y) in &points[1..] {
                        p.line_to(x, y)
                    }
                    if let Some(path) = p.finish() {
                        self.paint(
                            &path,
                            None,
                            Some(stroke),
                            rosoom_core::FillRule::Winding,
                            tr,
                            mask,
                        )?
                    }
                }
            }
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
        self.budget = self
            .budget
            .checked_sub(path.points().len())
            .context("path budget")?;
        let b = path
            .bounds()
            .transform(tr)
            .context("invalid device bounds")?;
        let (cw, ch) = (self.pix.width() as f32, self.pix.height() as f32);
        let scale = max_scale(tr);
        let width = stroke.map_or(0., |s| (s.width * scale).max(1.));
        ensure!(width.is_finite() && width <= 65536., "device stroke width");
        let radius = stroke.map_or(0., |s| {
            if s.start_arrow || s.end_arrow {
                width * s.arrow_size.clamp(0.5, 32.)
            } else {
                width / 2.
            }
        });
        let (w, h) = (
            (b.width() + 2. * radius).ceil().min(cw),
            (b.height() + 2. * radius).ceil().min(ch),
        );
        // Hollow frames only touch a strip around the perimeter. A horizontal or
        // vertical stroke still covers its entire inflated box.
        let area = if fill.is_none()
            && path.points().len() == 4
            && path.verbs().last() == Some(&usvg::tiny_skia_path::PathVerb::Close)
        {
            (2. * (w + h) * width.max(1.)).min(w * h)
        } else {
            w * h
        };
        self.charge(area)?;
        let mut paint = Paint::default();
        let tile;
        if let Some(f) = fill {
            match f {
                Fill::Solid(c) => paint.set_color(rgba(*c)),
                Fill::Radial {
                    center,
                    radius,
                    stops,
                } => {
                    ensure!(stops.len() <= 256, "gradient limit");
                    paint.shader = sk::RadialGradient::new(
                        point(*center),
                        0.,
                        point(*center),
                        *radius,
                        stops
                            .iter()
                            .map(|(x, c)| sk::GradientStop::new(*x, rgba(*c)))
                            .collect(),
                        SpreadMode::Pad,
                        Transform::identity(),
                    )
                    .context("radial gradient")?
                }
                Fill::Linear { start, end, stops } => {
                    ensure!(stops.len() <= 256, "gradient limit");
                    paint.shader = sk::LinearGradient::new(
                        point(*start),
                        point(*end),
                        stops
                            .iter()
                            .map(|(t, c)| sk::GradientStop::new(*t, rgba(*c)))
                            .collect(),
                        SpreadMode::Pad,
                        Transform::identity(),
                    )
                    .context("gradient")?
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
                }
                Fill::Hatch {
                    foreground,
                    background,
                } => {
                    tile = {
                        let mut pix = Pixmap::new(8, 8).context("tile")?;
                        pix.fill(rgba(*background));
                        for a in 0..8 {
                            pix.pixels_mut()[a * 9] = rgba(*foreground).premultiply().to_color_u8();
                        }
                        pix
                    };
                    paint.shader = sk::Pattern::new(
                        tile.as_ref(),
                        SpreadMode::Repeat,
                        sk::FilterQuality::Nearest,
                        1.,
                        Transform::identity(),
                    )
                }
            }
            self.pix.fill_path(
                path,
                &paint,
                match rule {
                    rosoom_core::FillRule::EvenOdd => FillRule::EvenOdd,
                    _ => FillRule::Winding,
                },
                tr,
                mask,
            );
        }
        if let Some(s) = stroke {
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
                let length: f32 = pts
                    .windows(2)
                    .map(|a| (a[0].x - a[1].x).hypot(a[0].y - a[1].y))
                    .sum();
                if length < 100000. && length as usize <= self.budget {
                    self.budget -= length as usize;
                    dash = sk::StrokeDash::new(s.dash.clone(), s.dash_offset);
                }
            }
            let st = sk::Stroke {
                width: s.width,
                dash,
                line_cap: s.cap,
                line_join: s.join,
                miter_limit: s.miter.clamp(1., 32.),
            };
            paint.set_color(rgba(s.color));
            self.pix.stroke_path(path, &paint, &st, tr, mask);
            if pts.len() >= 2 {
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
                        if let Some(c) = PathBuilder::from_circle(x, y, size / 2.) {
                            self.pix.fill_path(&c, &paint, FillRule::Winding, tr, mask)
                        }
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
                    if let Some(path) = arrow.finish() {
                        if kind == Arrow::Open {
                            self.pix.stroke_path(
                                &path,
                                &paint,
                                &sk::Stroke {
                                    width: s.width,
                                    ..Default::default()
                                },
                                tr,
                                mask,
                            )
                        } else {
                            self.pix
                                .fill_path(&path, &paint, FillRule::Winding, tr, mask)
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
