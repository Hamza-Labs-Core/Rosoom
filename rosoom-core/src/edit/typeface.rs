// SPDX-License-Identifier: MPL-2.0
//! The letters of labels: one change for the label of a shape or a connector,
//! or for many in one step.
use super::caption::{set_style, style_value};
use super::*;
use crate::label::{self, Part};

/// Whose text it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lettering {
    Shape(u64),
    /// A label of a connector: its own one, or the one with that number.
    Line(u64, Option<u64>),
}

/// One change of the letters. It holds for the whole label.
#[derive(Clone, Debug, PartialEq)]
pub enum Retype {
    Font(String),
    Size(f32),
    Bold(bool),
    Italic(bool),
    Underline(bool),
    Color(Color),
    /// No colour of its own, as in a new shape of draw.io: black, or white where
    /// the page is dark. See `DiagramNode::plain_ink`.
    NoColor,
    /// For labels inside a shape. Others stay where they are.
    Align(Align),
    Anchor(Anchor),
}

/// How the letters of a label look.
#[derive(Clone, Debug, PartialEq)]
pub struct Typeface {
    pub font: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub color: Color,
    /// None for a label that has its own place: under an icon, in the head of
    /// a frame or on a connector.
    pub align: Option<(Align, Anchor)>,
}

pub(super) const BOLD: u8 = 1;
pub(super) const ITALIC: u8 = 2;
pub(super) const UNDERLINE: u8 = 4;

/// Letters without a colour, as clear as these.
fn plain([.., clear]: Color) -> Color {
    let [r, g, b, _] = crate::plain_ink::BLACK;
    [r, g, b, clear]
}

impl Typeface {
    pub(super) fn of(text: &TextBox, align: bool) -> Self {
        // Formatting inside the label counts when all of it has the same.
        let runs = &text.runs;
        let first = runs.first();
        let same = |get: &dyn Fn(&label::Run) -> bool| !runs.is_empty() && runs.iter().all(get);
        let font = first
            .and_then(|r| r.font.clone())
            .filter(|f| same(&|r| r.font.as_ref() == Some(f)));
        let size = first
            .and_then(|r| r.size)
            .filter(|s| same(&|r| r.size == Some(*s)));
        let color = first
            .and_then(|r| r.color)
            .filter(|c| same(&|r| r.color == Some(*c)));
        Self {
            font: font.unwrap_or_else(|| text.font.clone()),
            size: size.unwrap_or(text.size),
            bold: text.bold || same(&|r| r.bold),
            italic: text.italic || same(&|r| r.italic),
            underline: text.underline || same(&|r| r.underline),
            color: color.unwrap_or(text.color),
            align: align.then_some((text.align, text.anchor)),
        }
    }
}

impl Retype {
    pub(super) fn check(&self) -> Result<()> {
        match self {
            Self::Font(name) => ensure!(
                !name.trim().is_empty()
                    && name.len() <= 96
                    && !name.contains(|c: char| c.is_control() || ";=<>\"'&".contains(c)),
                "invalid font"
            ),
            Self::Size(size) => ensure!((1.0..=256.).contains(size), "invalid text size"),
            _ => {}
        }
        Ok(())
    }

    /// What this replaces inside a formatted label.
    pub(super) fn part(&self) -> Option<Part> {
        Some(match self {
            Self::Font(_) => Part::Font,
            Self::Size(_) => Part::Size,
            Self::Bold(_) => Part::Bold,
            Self::Italic(_) => Part::Italic,
            Self::Underline(_) => Part::Underline,
            Self::Color(_) | Self::NoColor => Part::Color,
            Self::Align(_) | Self::Anchor(_) => return None,
        })
    }

    pub(super) fn bits(&self, bits: u8) -> Option<u8> {
        let (bit, on) = match self {
            Self::Bold(on) => (BOLD, on),
            Self::Italic(on) => (ITALIC, on),
            Self::Underline(on) => (UNDERLINE, on),
            _ => return None,
        };
        Some(if *on { bits | bit } else { bits & !bit })
    }

    /// Drop the formatting inside a label that would hide this change.
    fn clear(
        &self,
        html: &mut Option<std::sync::Arc<str>>,
        runs: &mut std::sync::Arc<Vec<label::Run>>,
    ) -> Result<bool> {
        let Some(part) = self.part() else {
            return Ok(false);
        };
        let Some(plain) = html.as_deref().and_then(|raw| label::without(raw, part)) else {
            return Ok(false);
        };
        if plain.len() > 16384 {
            return Err(label::TooLong.into());
        }
        let mut parsed = TextBox::default();
        label::rich(&mut parsed, &plain);
        *html = Some(plain.into());
        *runs = parsed.runs.into();
        Ok(true)
    }
}

impl DiagramNode {
    /// The style that its look is read from.
    pub(super) fn own_style(&self) -> &str {
        if let Some(raw) = self.cloud_style.as_deref() {
            raw
        } else if self.source_style.is_empty() {
            self.kind.drawio_style()
        } else {
            &self.source_style
        }
    }

    /// Bold, italic and underlined, as draw.io writes them.
    pub(super) fn font_bits(&self) -> u8 {
        crate::formats::drawio::font_bits(self.own_style()).unwrap_or(u8::from(self.headline))
    }

    /// Its label can be moved to a side of the shape.
    pub(super) fn aligns(&self) -> bool {
        self.frame.is_none() && self.cloud_style.is_none() && self.picture.is_none()
    }

    pub(super) fn retype(&mut self, change: &Retype) -> Result<()> {
        self.set_type(change)?;
        self.clear_inside(change)
    }

    /// Drop the formatting inside the label that would hide this change.
    pub(super) fn clear_inside(&mut self, change: &Retype) -> Result<()> {
        if change.clear(&mut self.html_label, &mut self.runs)? {
            self.html_edited = true;
        }
        Ok(())
    }

    /// The change for the label as a whole. Formatting inside it stays.
    pub(super) fn set_type(&mut self, change: &Retype) -> Result<()> {
        let cloud = self.cloud_style.is_some();
        let mut style = self.own_style().to_owned();
        let before = style.clone();
        let bits = self.font_bits();
        if let Some(bits) = change.bits(bits).filter(|new| *new != bits) {
            set_style(&mut style, "fontStyle", Some(&bits.to_string()));
            if !cloud {
                // Bold alone marks a title with a second line. Say so when the
                // two no longer go together.
                let title = match (self.headline, bits == BOLD) {
                    (true, false) => Some("1"),
                    (false, true) => Some("0"),
                    _ => None,
                };
                set_style(&mut style, "rosoomTitle", title);
            }
        }
        match change {
            Retype::Font(name) => {
                self.font_family = name.trim().to_owned();
                if style_value(&style, "fontFamily").is_some()
                    || style_value(&style, "fontSource").is_some()
                {
                    set_style(&mut style, "fontFamily", Some(name.trim()));
                }
            }
            Retype::Size(size) => self.font_size = *size,
            Retype::Color(color) => {
                self.text_color = *color;
                self.plain_ink = false;
            }
            Retype::NoColor => {
                self.text_color = plain(self.text_color);
                self.plain_ink = true;
            }
            _ => {}
        }
        let side = match change {
            Retype::Align(Align::Left) => Some(("align", "left", "center")),
            Retype::Align(Align::Center) => Some(("align", "center", "center")),
            Retype::Align(Align::Right) => Some(("align", "right", "center")),
            Retype::Anchor(Anchor::Top) => Some(("verticalAlign", "top", "middle")),
            Retype::Anchor(Anchor::Middle) => Some(("verticalAlign", "middle", "middle")),
            Retype::Anchor(Anchor::Bottom) => Some(("verticalAlign", "bottom", "middle")),
            _ => None,
        };
        if let Some((key, side, usual)) = side.filter(|_| self.aligns())
            && crate::formats::drawio::said(&style, key).unwrap_or(usual) != side
        {
            set_style(&mut style, key, Some(side));
        }
        if style != before {
            ensure!(style.len() <= crate::MAX_DOCUMENT_BYTES, "style limit");
            if cloud {
                self.cloud_style = Some(style.into());
            } else {
                self.put_style(style);
            }
        }
        Ok(())
    }

    /// Give it a style of its own. A shape without one has 6 px of room at its
    /// border when it is saved, and keeps that whatever is changed first.
    pub(super) fn put_style(&mut self, mut style: String) {
        let new = self.source_style.is_empty() && self.aligns();
        if new && crate::formats::drawio::said(&style, "spacing").is_none() {
            set_style(&mut style, "spacing", Some("6"));
        }
        self.source_style = style.into();
    }
}

impl DiagramPage {
    /// The style of a shape of this page that has none of its own.
    pub(super) fn unsaid_style(&self, node: &DiagramNode) -> &'static str {
        if self.origin.contains_node(node.id) {
            node.kind.filed_style()
        } else {
            node.kind.drawio_style()
        }
    }

    /// Change the style of a shape of this page. One that the file has without
    /// a style is no new shape: it keeps draw.io's room at the border, as a
    /// save writes none.
    pub(super) fn restyle<T>(
        &self,
        node: &mut DiagramNode,
        change: impl FnOnce(&mut DiagramNode) -> Result<T>,
    ) -> Result<T> {
        let filed =
            node.source_style.is_empty() && !node.group && self.origin.contains_node(node.id);
        if filed {
            node.source_style = node.kind.filed_style().to_owned().into();
        }
        let done = change(node)?;
        if filed && *node.source_style == *node.kind.filed_style() {
            node.source_style = Default::default();
        }
        Ok(done)
    }
}

impl DiagramEdge {
    pub(super) fn set_font(&mut self, name: &str) {
        if self.font_family != name {
            if let Some(extra) = self.extra.as_deref().filter(|s| s.contains("fontSource=")) {
                let mut style = extra.to_owned();
                set_style(&mut style, "fontSource", None);
                self.extra = (!style.trim_matches(';').is_empty()).then(|| style.into());
            }
            self.font_family = name.to_owned();
        }
    }

    /// Drop the formatting inside its own label that would hide this change.
    pub(super) fn clear_inside(&mut self, change: &Retype) -> Result<()> {
        change.clear(&mut self.html_label, &mut self.runs)?;
        Ok(())
    }

    /// The change for its own label as a whole. Formatting inside it stays.
    pub(super) fn set_type(&mut self, change: &Retype) {
        if let Some(bits) = change.bits(self.font_style) {
            self.font_style = bits;
        }
        match change {
            Retype::Font(name) => self.set_font(name.trim()),
            Retype::Size(size) => self.font_size = Some(*size),
            Retype::Color(color) => {
                self.label_color = Some(*color);
                self.label_color_explicit = true;
                self.plain_ink = false;
            }
            Retype::NoColor => {
                self.label_color = Some(plain(self.label_color.unwrap_or(INK)));
                self.label_color_explicit = true;
                self.plain_ink = true;
            }
            _ => {}
        }
    }

    pub(super) fn retype(&mut self, label: Option<u64>, change: &Retype) -> Result<()> {
        let Some(id) = label else {
            self.set_type(change);
            return self.clear_inside(change);
        };
        let l = self
            .labels
            .iter_mut()
            .find(|l| l.id == id)
            .context("label not found")?;
        let bits = crate::formats::drawio::font_bits(&l.style).unwrap_or(0);
        if let Some(bits) = change.bits(bits).filter(|new| *new != bits) {
            set_style(&mut l.style, "fontStyle", Some(&bits.to_string()));
        }
        match change {
            Retype::Font(name) => set_style(&mut l.style, "fontFamily", Some(name.trim())),
            Retype::Size(size) => set_style(&mut l.style, "fontSize", Some(&size.to_string())),
            Retype::Color([r, g, b, _]) => {
                let color = format!("#{r:02X}{g:02X}{b:02X}");
                set_style(&mut l.style, "fontColor", Some(&color));
            }
            Retype::NoColor => set_style(&mut l.style, "fontColor", None),
            _ => {}
        }
        change.clear(&mut l.html, &mut l.runs)?;
        Ok(())
    }
}

impl DiagramPage {
    /// How these labels look. Those that [`Self::typeface`] has nothing for
    /// are left out.
    pub fn typefaces(&self, labels: &[Lettering]) -> Vec<Typeface> {
        if let [one] = labels {
            return self.typeface(*one).into_iter().collect();
        }
        // Look each one up only once, as there may be thousands.
        let nodes: std::collections::HashMap<_, _> = self.nodes.iter().map(|n| (n.id, n)).collect();
        let edges: std::collections::HashMap<_, _> = self.edges.iter().map(|e| (e.id, e)).collect();
        let faces = labels.iter().filter_map(|whose| match whose {
            Lettering::Shape(id) => nodes.get(id).and_then(|n| n.typeface()),
            Lettering::Line(id, label) => edges.get(id).and_then(|e| e.typeface(*label)),
        });
        faces.collect()
    }

    /// How a label looks. None when there is no such label, or it cannot have
    /// one: a group without a label.
    pub fn typeface(&self, whose: Lettering) -> Option<Typeface> {
        match whose {
            Lettering::Shape(id) => self.nodes.iter().find(|n| n.id == id)?.typeface(),
            Lettering::Line(id, label) => self.edges.iter().find(|e| e.id == id)?.typeface(label),
        }
    }
}

impl DiagramNode {
    fn typeface(&self) -> Option<Typeface> {
        if self.is_mute() {
            return None;
        }
        let (text, ..) = self.caption_text(self.bounds, &self.label);
        Some(Typeface::of(&text, self.aligns()))
    }
}

impl DiagramEdge {
    fn typeface(&self, label: Option<u64>) -> Option<Typeface> {
        let text = match label {
            None => TextBox {
                runs: self.runs.to_vec(),
                size: self.label_size(),
                font: self.label_font(),
                bold: self.font_style & BOLD != 0,
                italic: self.font_style & ITALIC != 0,
                underline: self.font_style & UNDERLINE != 0,
                color: self.label_color.unwrap_or(INK),
                ..TextBox::default()
            },
            Some(id) => {
                let l = self.labels.iter().find(|l| l.id == id)?;
                l.text_box(self, (0., 0.)).0
            }
        };
        Some(Typeface::of(&text, false))
    }
}

impl DiagramSession {
    /// Change the letters of labels, all in one step to undo. False when that
    /// changes nothing. Groups without a label are left out.
    pub fn retype(
        &mut self,
        page: usize,
        labels: &[Lettering],
        changes: &[Retype],
    ) -> Result<bool> {
        for change in changes {
            change.check()?;
        }
        let sheet = self.pages.get(page).context("page index out of bounds")?;
        let mut nodes = Vec::new();
        let mut edges: Vec<(usize, DiagramEdge)> = Vec::new();
        for whose in labels {
            match *whose {
                Lettering::Shape(id) => {
                    let at = sheet
                        .nodes
                        .iter()
                        .position(|n| n.id == id && !n.locked && sheet.layers[n.layer].editable())
                        .context("node not found")?;
                    if sheet.nodes[at].is_mute() {
                        continue;
                    }
                    let mut node = sheet.nodes[at].clone();
                    sheet.restyle(&mut node, |n| changes.iter().try_for_each(|c| n.retype(c)))?;
                    if node != sheet.nodes[at] {
                        nodes.push((at, node));
                    }
                }
                Lettering::Line(id, label) => {
                    let at = self.edge_index(page, id)?;
                    let known = edges.iter().position(|(i, _)| *i == at);
                    let known = known.unwrap_or_else(|| {
                        edges.push((at, sheet.edges[at].clone()));
                        edges.len() - 1
                    });
                    for change in changes {
                        edges[known].1.retype(label, change)?;
                    }
                }
            }
        }
        edges.retain(|(at, e)| *e != sheet.edges[*at]);
        if nodes.is_empty() && edges.is_empty() {
            return Ok(false);
        }
        self.checkpoint();
        for (at, node) in nodes {
            self.pages[page].nodes[at] = node;
        }
        for (at, edge) in edges {
            self.pages[page].edges[at] = edge;
        }
        Ok(true)
    }
}
