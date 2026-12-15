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
    };
    painter.draw(&p.items, tr, None, 0)?;
    Ok(pix)
}
struct Painter<'a> {
    pix: &'a mut Pixmap,
    text: &'a dyn TextEngine,
    budget: usize,
    coverage: usize,
}
impl Painter<'_> {
    fn draw(
        &mut self,
        items: &[Item],
        tr: Transform,
        mask: Option<&Mask>,
        depth: u8,
    ) -> Result<()> {
        ensure!(depth <= 16 && tr.is_valid(), "transform depth");
        for i in items {
            self.budget = self.budget.checked_sub(10).context("item limit")?;
            match i {
                Item::Svg(t) => {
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
                } => {
                    let t = tr.pre_concat(*transform);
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
                    ensure!(txt.text.len() <= 4096, "label limit");
                    self.draw(&self.text.layout(txt)?, tr, mask, depth + 1)?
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
                            tr,
                            mask,
                        )?
                    }
                }
                Item::Shape(s) => {
                    self.paint(&s.path, s.fill.as_ref(), s.stroke.as_ref(), tr, mask)?
                }
                Item::Connector { points, stroke } => {
                    ensure!(points.len() >= 2, "connector endpoints");
                    let mut p = PathBuilder::new();
                    p.move_to(points[0].0, points[0].1);
                    for &(x, y) in &points[1..] {
                        p.line_to(x, y)
                    }
                    if let Some(path) = p.finish() {
                        self.paint(&path, None, Some(stroke), tr, mask)?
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
        let w = b.width().min(self.pix.width() as f32);
        let h = b.height().min(self.pix.height() as f32);
        self.coverage = self
            .coverage
            .checked_sub((w * h) as usize)
            .context("render coverage limit")?;
        let mut paint = Paint::default();
        let tile;
        if let Some(f) = fill {
            match f {
                Fill::Solid(c) => paint.set_color(rgba(*c)),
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
            self.pix
                .fill_path(path, &paint, FillRule::Winding, tr, mask);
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
            if !s.dash.is_empty() {
                let length: f32 = pts
                    .windows(2)
                    .map(|a| (a[0].x - a[1].x).hypot(a[0].y - a[1].y))
                    .sum();
                ensure!(length < 100000., "dash budget");
                self.budget = self
                    .budget
                    .checked_sub(length as usize)
                    .context("dash cost")?;
            }
            let st = sk::Stroke {
                width: s.width,
                dash: sk::StrokeDash::new(s.dash.clone(), 0.),
                ..Default::default()
            };
            paint.set_color(rgba(s.color));
            self.pix.stroke_path(path, &paint, &st, tr, mask);
            if pts.len() >= 2 {
                let n = pts.len();
                for (draw, a, b) in [
                    (s.start_arrow, pts[1], pts[0]),
                    (s.end_arrow, pts[n - 2], pts[n - 1]),
                ] {
                    if !draw {
                        continue;
                    }
                    let angle = (b.y - a.y).atan2(b.x - a.x);
                    let mut arrow = PathBuilder::new();
                    arrow.move_to(b.x, b.y);
                    for r in [angle - 0.43, angle + 0.43] {
                        arrow.line_to(b.x - 7. * s.width * r.cos(), b.y - 7. * s.width * r.sin())
                    }
                    arrow.close();
                    if let Some(path) = arrow.finish() {
                        self.pix
                            .fill_path(&path, &paint, FillRule::Winding, tr, mask);
                    }
                }
            }
        }
        Ok(())
    }
}
