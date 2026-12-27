// SPDX-License-Identifier: MPL-2.0
//! Labels with lines between their parts, such as the boxes of a class
//! diagram: each paragraph has its own side and margins, as in draw.io.
use crate::{Align, Anchor, Box2, Color, Item, Path, PathBuilder, Shape, Stroke, TextBox};
use crate::{FillRule, PresetPathFill, Transform, label, label::Block};
use std::ops::Range;

/// What the style of a shape says about such a label.
#[derive(Clone, Copy, Default)]
pub(crate) struct Flow {
    /// The label is as large as the shape and begins at its top.
    pub fill: bool,
    /// What does not fit in the shape is cut.
    pub cut: bool,
    /// Long lines are broken between words.
    pub wrap: bool,
}

/// A label with lines between its parts, ready to be drawn.
pub(crate) struct Sections {
    pub texts: Vec<TextBox>,
    /// Where each of them starts in the text of the label.
    pub starts: Vec<usize>,
    pub rules: Vec<Rule>,
    pub clip: Option<Box2>,
}

/// A level line, one pixel thick.
pub(crate) struct Rule {
    pub from: (f32, f32),
    pub to: f32,
    pub color: Color,
}

/// draw.io's distance between two lines of text, and of the first baseline
/// from the top, in sizes of the letters.
const LINE: f32 = 1.2;
const BASELINE: f32 = 0.9465;
/// Room above a line for the marks of its letters.
const ABOVE: f32 = 0.5;
const MOST_ROWS: usize = 256;

impl Sections {
    /// None for a label without such a line.
    pub fn of(t: &TextBox, html: &str, flow: Flow) -> Option<Self> {
        if !label::has_rule(html) {
            return None;
        }
        let (text, parts) = label::parts(html, t.size);
        let area = t.content_box();
        // While its last row is typed, the text can end with a line break.
        if text != t.text.trim_end_matches('\n') || area.w <= 0. || area.h <= 0. {
            return None;
        }
        let base = TextBox {
            text: String::new(),
            runs: Vec::new(),
            paragraphs: Vec::new(),
            no_wrap: true,
            ellipsize: false,
            anchor: Anchor::Top,
            font: t.font.clone(),
            ..*t
        };
        let mut texts = Vec::new();
        let mut starts = Vec::new();
        let mut rules = Vec::new();
        let (mut y, mut margin) = (0f32, 0f32);
        for part in parts {
            match part {
                Block::Margin(m) => {
                    margin = margin.max(m);
                    continue;
                }
                Block::Space(h) => y += margin + h,
                Block::Rule {
                    height,
                    mut color,
                    left,
                    right,
                } => {
                    y += margin;
                    let (from, to) = (area.x + left, area.x + area.w - right);
                    if to > from {
                        color[3] = (u16::from(color[3]) * u16::from(t.color[3]) / 255) as u8;
                        rules.push(Rule {
                            from: (from, y + 0.5),
                            to,
                            color,
                        });
                    }
                    y += height;
                }
                Block::Text {
                    range,
                    align,
                    left,
                    right,
                } => {
                    y += margin;
                    // Margins never take all the room.
                    let left = left.min(area.w * 0.9);
                    let right = right.min((area.w - left) * 0.9);
                    let room = area.w - left - right;
                    for (range, rtl) in rows(t, &base, range, room, flow.wrap) {
                        if texts.len() >= MOST_ROWS {
                            break;
                        }
                        starts.push(range.start);
                        let mut row = part_of(t, &base, range);
                        let size = tallest(&row);
                        row.rtl = Some(rtl);
                        row.align = align.unwrap_or(t.align);
                        let step = if row.has_math() {
                            let mut probe = row.clone();
                            probe.bounds = Box2::new(0., 0., room.max(1.), 100000.);
                            probe.insets = [0.; 4];
                            probe.lines_height().max(size * LINE)
                        } else {
                            size * LINE
                        };
                        row.bounds =
                            Box2::new(area.x, y - size * ABOVE, area.w, step.max(size * 2.2));
                        row.insets = [left, size * (ABOVE + BASELINE - 1.), right, 0.];
                        if !flow.cut {
                            widen(&mut row, room);
                        }
                        texts.push(row);
                        y += step;
                    }
                }
            }
            margin = 0.;
        }
        let top = match t.anchor {
            _ if flow.fill => area.y,
            Anchor::Top => area.y,
            Anchor::Middle => area.y + (area.h - y) / 2.,
            Anchor::Bottom => area.y + area.h - y,
        };
        for row in &mut texts {
            row.bounds.y += top;
        }
        for rule in &mut rules {
            rule.from.1 += top;
        }
        Some(Self {
            texts,
            starts,
            rules,
            clip: (flow.cut && y > area.h).then_some(t.bounds),
        })
    }

    pub fn into_items(self) -> Vec<Item> {
        let line = |rule: &Rule| -> Option<Path> {
            let mut pb = PathBuilder::new();
            pb.move_to(rule.from.0, rule.from.1);
            pb.line_to(rule.to, rule.from.1);
            pb.finish()
        };
        let mut items: Vec<Item> = self
            .rules
            .into_iter()
            .filter_map(|rule| {
                Some(Item::Shape(Shape {
                    role: PresetPathFill::Normal,
                    rule: FillRule::Winding,
                    path: line(&rule)?,
                    fill: None,
                    stroke: Some(Stroke {
                        width: 1.,
                        color: rule.color,
                        ..Stroke::default()
                    }),
                }))
            })
            .collect();
        items.extend(self.texts.into_iter().map(Item::Text));
        let Some(b) = self.clip else {
            return items;
        };
        let clip = crate::usvg::tiny_skia_path::Rect::from_xywh(b.x, b.y, b.w, b.h)
            .map(PathBuilder::from_rect);
        vec![Item::Group {
            opacity: 1.,
            transform: Transform::identity(),
            clip,
            items,
        }]
    }
}

/// The lines of a paragraph, and whether each is read from the right.
fn rows(
    t: &TextBox,
    base: &TextBox,
    range: Range<usize>,
    room: f32,
    wrap: bool,
) -> Vec<(Range<usize>, bool)> {
    let mut out = Vec::new();
    let mut at = range.start;
    for line in t.text[range].split('\n') {
        let whole = at..at + line.len();
        at = whole.end + 1;
        let rtl = crate::edit::label_rtl(t.rtl, line);
        let wide = line.chars().count() as f32 * t.size * 0.3 > room || !t.runs.is_empty();
        let mut parts = Vec::new();
        if wrap && wide && !line.is_empty() {
            let free = TextBox {
                bounds: Box2::new(0., 0., room, 100000.),
                insets: [0.; 4],
                no_wrap: false,
                rtl: Some(rtl),
                ..part_of(t, base, whole.clone())
            };
            for l in free.shaped_lines().unwrap_or_default() {
                parts.push(whole.start + l.range.start..whole.start + l.range.end);
            }
        }
        if parts.is_empty() {
            parts.push(whole);
        }
        for part in parts {
            // A space at the end must not move a centered line.
            let kept = t.text[part.clone()].trim_end().len();
            out.push((part.start..part.start + kept, rtl));
            if out.len() >= MOST_ROWS {
                return out;
            }
        }
    }
    out
}

/// A piece of the label with the formatting that it has there.
fn part_of(t: &TextBox, base: &TextBox, range: Range<usize>) -> TextBox {
    let runs = t
        .runs
        .iter()
        .filter(|r| r.range.start < range.end && r.range.end > range.start)
        .map(|r| label::Run {
            range: r.range.start.max(range.start) - range.start
                ..r.range.end.min(range.end) - range.start,
            ..r.clone()
        })
        .collect();
    TextBox {
        text: t.text[range].into(),
        runs,
        ..base.clone()
    }
}

fn tallest(row: &TextBox) -> f32 {
    row.runs
        .iter()
        .map(|r| r.size.unwrap_or(row.size))
        .reduce(f32::max)
        .unwrap_or(row.size)
}

/// Make the box of a line as wide as the line, since text is cut there.
fn widen(row: &mut TextBox, room: f32) {
    if !row.has_math() && row.text.chars().count() as f32 * tallest(row) * 1.1 <= room {
        return;
    }
    let more = row.natural_width() + 0.5 - room;
    if more > 0. {
        row.bounds.w += more;
        row.bounds.x -= match row.align {
            Align::Left => 0.,
            Align::Center => more / 2.,
            Align::Right => more,
        };
    }
}
