// SPDX-License-Identifier: MPL-2.0
//! Shared shaping, wrapping and baseline placement for raster and SVG labels.
use crate::{Align, Anchor, Box2, Paragraph, TextBox};
use anyhow::{Context, Result, ensure};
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

pub(crate) fn face(font: &str, bold: bool, italic: bool) -> Font {
    if font == "Alexandria" {
        nosos_text::FontRegistry::default().resolve(font, if bold { 700 } else { 400 }, italic)
    } else {
        Font::resolve(font, bold, italic)
    }
}

impl Natural {
    fn from_math(layout: &crate::math::MathBoxLayout) -> Self {
        Self {
            width: layout.max_width.max(1.),
            sizes: layout
                .lines
                .iter()
                .map(|l| (l.ascent + l.descent) / 1.3)
                .collect(),
            up: layout.lines.first().map_or(0., |l| l.ascent),
            down: layout.lines.last().map_or(0., |l| l.descent),
        }
    }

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
        if self.has_math()
            && let Some(layout) = crate::math::layout_math_box(self)
        {
            return Natural::from_math(&layout);
        }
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

    /// Make room for all its lines, from where they are anchored: what its
    /// file shows outside the box is not left out. A line that was as wide as
    /// the box before it was rounded is not broken either.
    pub(crate) fn fit_lines(&mut self) {
        let over = self.natural().width - self.content_box().w;
        if !self.no_wrap && over > 0. && over <= 1. {
            self.bounds.x -= over / 2. + 0.01;
            self.bounds.w += over + 0.02;
        }
        let room = self.content_box().h;
        let mut tall = self.clone();
        tall.bounds.h = 100000.;
        let more = (tall.lines_height() - room).max(0.);
        self.bounds.h += more;
        self.bounds.y -= match self.anchor {
            Anchor::Top => 0.,
            Anchor::Middle => more / 2.,
            Anchor::Bottom => more,
        };
    }

    /// The highest and the lowest place of its letters.
    pub(crate) fn letters_reach(&self) -> (f32, f32) {
        if self.has_math()
            && let Some(layout) = crate::math::layout_math_box(self)
        {
            let top = layout.first_baseline(self) - layout.lines.first().map_or(0., |l| l.ascent);
            return (top, top + layout.total_height);
        }
        let drawn = self.drawn();
        let first = self.first_baseline(&drawn.sizes);
        let last = first + drawn.sizes.iter().skip(1).sum::<f32>() * 1.3;
        (first - drawn.up, last + drawn.down)
    }

    /// A box that its letters surely do not leave, and for one line in the
    /// middle also one that they surely fill. Nothing is measured for them.
    pub(crate) fn letters_about(&self) -> (Box2, Option<Box2>) {
        let seen = self.clip_box();
        let room = self.content_box();
        let centred = self.anchor == Anchor::Middle
            && self.paragraphs.is_empty()
            && self.align == Align::Center
            && !self.text.contains('\n')
            && !self.has_math();
        let sizes = || self.runs.iter().filter_map(|run| run.size);
        let largest = sizes().fold(self.size, f32::max);
        let wide = self.text.chars().count() as f32 * largest * 1.1;
        if !centred || wide > room.w {
            return (seen, None);
        }
        let (x, y) = room.center();
        let around = |w: f32, h: f32| Box2::new(x - w / 2., y - h / 2., w, h);
        // A line around the letters is outside of them.
        let most = around(
            (wide + largest * 0.2).min(seen.w),
            (largest * 1.8).min(seen.h),
        );
        let least = sizes().fold(self.size, f32::min);
        let filled = crate::arrow::estimate_label_size(&self.text, least).0 * 0.75;
        (most, Some(around(filled, (least * 1.3).min(seen.h))))
    }

    /// The middle of its letters, which can be far from the middle of its box,
    /// and the box around them. What is cut off at the box does not count.
    pub(crate) fn letters_place(&self) -> ((f32, f32), Box2) {
        let room = self.content_box();
        let (x, y) = room.center();
        let align = self.align_at(0);
        let centred =
            align == Align::Center && self.anchor == Anchor::Middle && self.paragraphs.is_empty();
        let drawn = if centred {
            // About the same is enough here, and breaking lines takes long.
            let mut natural = self.natural();
            let lines = (natural.width / room.w.max(1.)).ceil();
            if !self.no_wrap && lines > 1. {
                natural.width = room.w;
                natural.sizes.iter_mut().for_each(|size| *size *= lines);
            }
            natural
        } else {
            self.drawn()
        };
        let seen = self.clip_box();
        let cut = |from: f32, to: f32, least: f32, size: f32| {
            let most = least + size.max(0.);
            (from.max(least).min(most), to.max(least).min(most))
        };
        let sides = if centred { None } else { self.sides() };
        let (left, right) = sides.unwrap_or_else(|| {
            let left = match align {
                Align::Left => room.x,
                Align::Center => x - drawn.width / 2.,
                Align::Right => room.x + room.w - drawn.width,
            };
            (left, left + drawn.width)
        });
        let (left, right) = cut(left, right, seen.x, seen.w);
        let height = drawn.sizes.iter().sum::<f32>() * 1.3;
        let top = match self.anchor {
            Anchor::Top => room.y,
            Anchor::Middle => y - height / 2.,
            Anchor::Bottom => room.y + room.h - height,
        };
        let (top, bottom) = cut(top, top + height, seen.y, seen.h);
        let middle = if centred {
            (x, y)
        } else {
            ((left + right) / 2., (top + bottom) / 2.)
        };
        (middle, Box2::new(left, top, right - left, bottom - top))
    }

    /// How wide the line around its letters is that keeps them apart from what
    /// is beneath them. Half of it is inside the letters.
    pub fn halo_width(&self) -> f32 {
        self.size * 0.2
    }

    /// Its size without wrapping.
    fn natural(&self) -> Natural {
        if self.has_math() {
            let free = TextBox {
                bounds: Box2::new(0., 0., 100000., 100000.),
                insets: [0.; 4],
                no_wrap: true,
                ellipsize: false,
                ..self.clone()
            };
            if let Some(layout) = crate::math::layout_math_box(&free) {
                return Natural::from_math(&layout);
            }
        }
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
        if !self.runs.is_empty() || !self.paragraphs.is_empty() || self.text.len() > 256 {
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

    fn paragraph(&self, at: usize) -> Option<&Paragraph> {
        let next = self.paragraphs.partition_point(|p| p.start <= at);
        self.paragraphs.get(next.checked_sub(1)?)
    }

    /// How the line with this byte of the text stands.
    pub fn align_at(&self, at: usize) -> Align {
        self.paragraph(at).map_or(self.align, |p| p.align)
    }

    /// Which way the line with this byte of the text is read, where that is said.
    pub fn rtl_at(&self, at: usize) -> Option<bool> {
        self.paragraph(at).map_or(self.rtl, |p| p.rtl)
    }

    /// Where a line that begins at this byte starts from the left.
    pub fn left_at(&self, at: usize, width: f32) -> f32 {
        let room = self.content_box();
        match self.align_at(at) {
            Align::Left => room.x,
            Align::Center => room.center().0 - width / 2.,
            Align::Right => room.x + room.w - width,
        }
    }

    /// From where to where its lines go, when they do not all stand alike.
    pub(crate) fn sides(&self) -> Option<(f32, f32)> {
        if self.paragraphs.is_empty() {
            return None;
        }
        let lines = self.shaped_lines().ok()?;
        let sides = lines.iter().map(|line| {
            let left = self.left_at(line.range.start, line.width);
            (left, left + line.width)
        });
        sides.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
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
        let options = Options {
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
        };
        if self.paragraphs.is_empty() {
            return Ok(nosos_text::layout(source, &spans, options)?);
        }
        let mut lines: Vec<Line> = vec![];
        let mut from = 0;
        let ends = self.paragraphs.iter().map(|p| p.start);
        for to in ends.chain([source.len()]) {
            let to = to.min(source.len());
            if to <= from {
                continue;
            }
            let part = source.get(from..to).context("invalid paragraph")?;
            let room = options.max_lines - lines.len();
            if room == 0 {
                if let Some(last) = lines.last_mut() {
                    last.truncated = true;
                }
                break;
            }
            // Runs of other paragraphs stay as empty ones, so that the letters
            // still name theirs by its number.
            let spans: Vec<Span> = spans
                .iter()
                .map(|s| Span {
                    range: s.range.start.clamp(from, to) - from..s.range.end.clamp(from, to) - from,
                    style: s.style,
                })
                .collect();
            let options = Options {
                max_lines: room,
                rtl: self.rtl_at(from),
                ..options
            };
            for mut line in nosos_text::layout(part, &spans, options)? {
                line.range = line.range.start + from..line.range.end + from;
                line.glyphs.iter_mut().for_each(|g| g.byte += from);
                line.carets.iter_mut().for_each(|c| c.byte += from);
                lines.push(line);
            }
            from = to;
        }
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
