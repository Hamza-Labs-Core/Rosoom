// SPDX-License-Identifier: MPL-2.0
//! Shared shaping, wrapping and baseline placement for raster and SVG labels.
use crate::{Anchor, Box2, TextBox};
use anyhow::{Result, ensure};
use nosos_text::{Font, Line, Options, Span, Style};

thread_local! {
    /// Sizes of short texts: the same labels are measured for every frame.
    static SIZES: std::cell::RefCell<std::collections::HashMap<Key, (Font, Natural)>> =
        std::cell::RefCell::default();
}
type Key = (String, String, u32, bool, bool, Option<bool>);

/// The size of a text as it is drawn.
#[derive(Clone)]
pub(crate) struct Natural {
    /// The width of its longest line.
    pub width: f32,
    /// The largest letters of each line.
    sizes: Vec<f32>,
    /// How far its letters go above the first baseline and below the last.
    up: f32,
    down: f32,
}

fn face(font: &str, bold: bool, italic: bool) -> Font {
    if font == "Alexandria" {
        nosos_text::FontRegistry::default().resolve(font, if bold { 700 } else { 400 }, italic)
    } else {
        Font::resolve(font, bold, italic)
    }
}

impl Natural {
    fn of(text: &TextBox, lines: &[Line]) -> Option<Self> {
        // The highest and the lowest place of the letters of a line.
        let reach = |line: &Line| {
            let mut reach = (0f32, 0f32);
            for g in &line.glyphs {
                let Some(face) = g.font.try_face() else {
                    continue;
                };
                let id = nosos_text::ttf_parser::GlyphId(g.id);
                if let Some(b) = face.glyph_bounding_box(id) {
                    let scale = g.size / f32::from(face.units_per_em());
                    reach.0 = reach.0.max(f32::from(b.y_max) * scale - g.y);
                    reach.1 = reach.1.max(g.y - f32::from(b.y_min) * scale);
                }
            }
            reach
        };
        let width = lines.iter().map(|l| l.width).reduce(f32::max)?;
        (width.is_finite() && width > 0.).then_some(Self {
            width,
            sizes: text.line_sizes(lines),
            up: reach(lines.first()?).0,
            down: reach(lines.last()?).1,
        })
    }
}

impl TextBox {
    pub(crate) fn natural_width(&self) -> f32 {
        self.natural().width
    }

    /// Its size with the lines that it is broken into.
    pub(crate) fn drawn(&self) -> Natural {
        let natural = self.natural();
        if self.no_wrap || natural.width <= self.content_box().w {
            return natural;
        }
        let lines = self.shaped_lines().unwrap_or_default();
        Natural::of(self, &lines).unwrap_or(natural)
    }

    /// The height of all its lines.
    pub(crate) fn lines_height(&self) -> f32 {
        self.drawn().sizes.iter().sum::<f32>() * 1.3
    }

    /// The highest and the lowest place of its letters.
    pub(crate) fn letters_reach(&self) -> (f32, f32) {
        let drawn = self.drawn();
        let first = self.first_baseline(&drawn.sizes);
        let last = first + drawn.sizes.iter().skip(1).sum::<f32>() * 1.3;
        (first - drawn.up, last + drawn.down)
    }

    /// Its size without wrapping.
    fn natural(&self) -> Natural {
        let measure = || {
            let free = TextBox {
                bounds: Box2::new(0., 0., 100000., 100000.),
                insets: [0.; 4],
                no_wrap: true,
                ellipsize: false,
                ..self.clone()
            };
            free.shaped_lines()
                .ok()
                .and_then(|lines| Natural::of(self, &lines))
        };
        let guess = || Natural {
            width: crate::arrow::estimate_label_size(&self.text, self.size).0,
            sizes: vec![self.size],
            up: 0.,
            down: 0.,
        };
        if !self.runs.is_empty() || self.text.len() > 256 {
            return measure().unwrap_or_else(guess);
        }
        let key = (
            self.text.clone(),
            self.font.to_string(),
            self.size.to_bits(),
            self.bold,
            self.italic,
            self.rtl,
        );
        SIZES.with_borrow_mut(|sizes| {
            if sizes.len() > 4096 {
                sizes.clear();
            }
            // The same name is another font once that font is registered.
            let font = face(&self.font, self.bold, self.italic);
            if let Some((with, size)) = sizes.get(&key)
                && *with == font
            {
                return size.clone();
            }
            let Some(size) = measure() else {
                return guess();
            };
            sizes.insert(key, (font, size.clone()));
            size
        })
    }

    /// Where its letters may show: its box, and more where negative spacing
    /// moves them out of it.
    pub fn clip_box(&self) -> Box2 {
        let (a, b) = (self.bounds, self.content_box());
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        Box2::new(
            x,
            y,
            (a.x + a.w).max(b.x + b.w) - x,
            (a.y + a.h).max(b.y + b.h) - y,
        )
    }

    pub fn content_box(&self) -> Box2 {
        let [l, top, r, bottom] = self.insets;
        Box2::new(
            self.bounds.x + l,
            self.bounds.y + top,
            self.bounds.w - l - r,
            self.bounds.h - top - bottom,
        )
    }

    pub fn shaped_lines(&self) -> Result<Vec<Line>> {
        ensure!(
            self.size.is_finite() && self.size >= 1.,
            "invalid text size"
        );
        let b = self.content_box();
        if b.w <= 0. || b.h <= 0. {
            return Ok(vec![]);
        }
        let source = &self.text[..self.text.floor_char_boundary(4096)];
        let mut spans = Vec::new();
        for r in self.runs.iter().take(132) {
            ensure!(source.get(r.range.clone()).is_some(), "invalid run");
            spans.push(Span {
                range: r.range.clone(),
                style: Style {
                    size: r.size.unwrap_or(self.size),
                    font: face(
                        r.font.as_deref().unwrap_or(&self.font),
                        self.bold || r.bold,
                        self.italic || r.italic,
                    ),
                    ..Default::default()
                },
            });
        }
        if spans.is_empty() {
            spans.push(Span {
                range: 0..source.len(),
                style: Style {
                    size: self.size,
                    font: face(&self.font, self.bold, self.italic),
                    ..Default::default()
                },
            })
        }
        // Measure a single word before wrapping it. Keep genuine long text
        // readable, but let a short caption fit without a one-letter line.
        if !self.no_wrap && !source.is_empty() && !source.contains(char::is_whitespace) {
            let natural = nosos_text::layout(
                source,
                &spans,
                Options {
                    max_lines: 1,
                    width: 100000.,
                    eastern_digits: self.eastern_digits,
                    rtl: self.rtl,
                    ..Default::default()
                },
            )?;
            if let Some(line) = natural.first()
                && line.width > b.w
                && line.width <= b.w * 1.35
            {
                for span in &mut spans {
                    span.style.size = (span.style.size * (b.w - 0.5).max(1.) / line.width).max(1.);
                }
            }
        }
        let smallest = spans
            .iter()
            .map(|s| s.style.size)
            .reduce(f32::min)
            .unwrap_or(self.size);
        let limit = (b.h / (smallest * 1.3)).ceil().clamp(1., 128.) as usize;
        let lines = nosos_text::layout(
            source,
            &spans,
            Options {
                max_lines: if self.ellipsize { 1 } else { limit },
                ellipsis: self.ellipsize,
                width: if self.no_wrap && !self.ellipsize {
                    100000.
                } else {
                    b.w
                },
                eastern_digits: self.eastern_digits,
                rtl: self.rtl,
                ..Default::default()
            },
        )?;
        Ok(lines)
    }

    pub fn line_sizes(&self, lines: &[Line]) -> Vec<f32> {
        lines
            .iter()
            .map(|line| {
                line.glyphs
                    .iter()
                    .map(|g| g.size)
                    .reduce(f32::max)
                    .unwrap_or(self.size)
            })
            .collect()
    }

    pub fn first_baseline(&self, sizes: &[f32]) -> f32 {
        let b = self.content_box();
        let cy = b.center().1;
        let first = sizes.first().copied().unwrap_or(self.size);
        let extra = sizes.iter().skip(1).sum::<f32>() * 1.3;
        match self.anchor {
            Anchor::Top => b.y + first,
            Anchor::Middle => cy + first * 0.30 - extra * 0.5,
            Anchor::Bottom => b.y + b.h - sizes.last().copied().unwrap_or(self.size) * 0.25 - extra,
        }
    }
}
