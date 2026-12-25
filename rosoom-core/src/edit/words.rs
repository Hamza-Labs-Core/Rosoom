// SPDX-License-Identifier: MPL-2.0
//! A look of its own for a part of the label of a shape: bold words, another
//! color, a link, or a list.
use super::typeface::{BOLD, ITALIC, UNDERLINE};
use super::*;
use crate::label::{self, Part};
use std::{ops::Range, sync::Arc};

/// The longest address that a link in a label can have.
const LONGEST_LINK: usize = 512;

fn hex([r, g, b, _]: Color) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

impl Retype {
    /// The tag that gives words this look. None when they go back to the look
    /// of the whole label.
    fn tag(&self, node: &DiagramNode) -> Option<String> {
        match self {
            Self::Bold(on) => on.then(|| "<b>".into()),
            Self::Italic(on) => on.then(|| "<i>".into()),
            Self::Underline(on) => on.then(|| "<u>".into()),
            Self::Font(name) => {
                let name = name.trim();
                (!name.eq_ignore_ascii_case(&node.font_family))
                    .then(|| format!("<font face=\"{name}\">"))
            }
            Self::Size(size) => {
                (*size != node.font_size).then(|| format!("<font style=\"font-size: {size}px;\">"))
            }
            // The black of a label without a colour is white on a dark page.
            Self::Color(color) => (*color != node.text_color || node.plain_ink())
                .then(|| format!("<font color=\"{}\">", hex(*color))),
            Self::NoColor | Self::Align(_) | Self::Anchor(_) => None,
        }
    }

    /// The whole label has what the words are to lose.
    fn takes_from(&self, bits: u8) -> Option<Self> {
        match self {
            Self::Bold(false) if bits & BOLD != 0 => Some(Self::Bold(true)),
            Self::Italic(false) if bits & ITALIC != 0 => Some(Self::Italic(true)),
            Self::Underline(false) if bits & UNDERLINE != 0 => Some(Self::Underline(true)),
            _ => None,
        }
    }
}

impl DiagramNode {
    /// The nearest range that does not break a letter.
    fn letters_in(&self, range: &Range<usize>) -> Range<usize> {
        let start = self.label.floor_char_boundary(range.start);
        let end = self.label.floor_char_boundary(range.end);
        start..end.max(start)
    }

    fn set_markup(&mut self, html: Arc<str>) {
        let mut parsed = TextBox::default();
        label::rich(&mut parsed, &html);
        self.runs = parsed.runs.into();
        self.html_label = Some(html);
        self.html_edited = true;
    }

    /// Write the label as markup, so that its parts can look different.
    fn mark_up(&mut self) -> Result<()> {
        if self.html_label.is_some() {
            return Ok(());
        }
        let lines = self.label.split_once('\n').filter(|_| self.headline);
        let lines = lines.map(|(a, b)| (label::markup(a), label::markup(b)));
        let Some((mut title, rest)) = lines else {
            self.set_markup(label::markup(&self.label).into());
            return Ok(());
        };
        // The smaller second line of a title is now said in the label itself.
        let (text, _, second) = self.caption_text(self.bounds, &self.label);
        let second = second.context("missing second line")?;
        if text.bold {
            self.retype(&Retype::Bold(false))?;
            title = format!("<b>{title}</b>");
        }
        let size = (second.size * 100.).round() / 100.;
        let color = hex(second.color);
        self.set_markup(
            format!(
                "{title}<br><font style=\"font-size: {size}px;\" color=\"{color}\">{rest}</font>"
            )
            .into(),
        );
        Ok(())
    }

    fn put_look(&mut self, range: &Range<usize>, part: Part, tag: Option<&str>) -> Result<()> {
        let html = self.html_label.clone().context("missing markup")?;
        let changed = label::put_look(&html, &self.label, range, part, tag);
        let changed = changed.context("this label cannot take that")?;
        if changed.html != html {
            self.set_markup(changed.html);
        }
        Ok(())
    }

    fn retype_words(&mut self, range: &Range<usize>, change: &Retype) -> Result<()> {
        change.check()?;
        let range = self.letters_in(range);
        let blank = |s: &str| s.trim().is_empty();
        let whole = blank(&self.label[..range.start]) && blank(&self.label[range.end..]);
        let Some(part) = change.part().filter(|_| !range.is_empty() && !whole) else {
            return self.retype(change);
        };
        let before = self.clone();
        self.mark_up()?;
        if let Some(back) = change.takes_from(self.font_bits()) {
            // Only the other words have it from now on.
            self.retype(change)?;
            for other in [0..range.start, range.end..self.label.len()] {
                self.put_look(&other, part, back.tag(self).as_deref())?;
            }
        } else {
            let has = change
                .bits(0)
                .is_some_and(|bit| bit & self.font_bits() != 0);
            let tag = change.tag(self).filter(|_| !has);
            self.put_look(&range, part, tag.as_deref())?;
        }
        if self.runs == before.runs && self.font_bits() == before.font_bits() {
            // They looked like that before.
            *self = before;
        }
        Ok(())
    }

    /// How a part of the label looks. An empty part stands for all of it.
    pub fn typeface_at(&self, range: &Range<usize>) -> Option<Typeface> {
        if self.is_mute() {
            return None;
        }
        let range = self.letters_in(range);
        let (mut text, ..) = self.caption_text(self.bounds, &self.label);
        if !range.is_empty() {
            let there = |r: &label::Run| {
                let (start, end) = (r.range.start.max(range.start), r.range.end.min(range.end));
                start < end && !self.label[start..end].trim().is_empty()
            };
            text.runs.retain(there);
        }
        Some(Typeface::of(&text, self.aligns()))
    }

    /// The link that a place in the label belongs to, and its words.
    pub fn link_at(&self, at: usize) -> Option<(Range<usize>, &str)> {
        let holds = |r: &&label::Run| r.range.start <= at && at <= r.range.end;
        let runs = || self.runs.iter().filter(|r| r.link.is_some());
        let url = runs().find(holds)?.link.as_deref()?;
        let mut range = at..at;
        for run in runs().filter(|r| r.link.as_deref() == Some(url)) {
            if run.range.start <= range.end && run.range.end >= range.start {
                range = run.range.start.min(range.start)..run.range.end.max(range.end);
            }
        }
        Some((range, url))
    }

    /// Whether the rows at this place of the label have bullets and numbers.
    pub fn lists_at(&self, range: &Range<usize>) -> (bool, bool) {
        let range = self.letters_in(range);
        let marks = self.html_label.as_deref().map(label::marks);
        let marks = marks.unwrap_or_default();
        let mut at = 0;
        let (mut bullets, mut numbers, mut some) = (true, true, false);
        for row in self.label.split('\n') {
            let start = at;
            at += row.len() + 1;
            if start > range.end || at <= range.start || row.trim().is_empty() {
                continue;
            }
            let mark = marks.contains(&start);
            let number = row.starts_with(|c: char| c.is_ascii_digit());
            some = true;
            bullets &= mark && !number;
            numbers &= mark && number;
        }
        (some && bullets, some && numbers)
    }
}

impl DiagramSession {
    /// One step to undo. False when nothing changes.
    fn change_words(
        &mut self,
        page: usize,
        id: u64,
        change: impl FnOnce(&mut DiagramNode) -> Result<()>,
    ) -> Result<bool> {
        let sheet = self.pages.get(page).context("page index out of bounds")?;
        let at = sheet
            .nodes
            .iter()
            .position(|n| {
                n.id == id && !n.is_mute() && !n.locked && sheet.layers[n.layer].editable()
            })
            .context("node not found")?;
        let old = &sheet.nodes[at];
        ensure_whole(old.html_label.as_deref(), true)?;
        let mut node = old.clone();
        sheet.restyle(&mut node, change)?;
        if node == *old {
            return Ok(false);
        }
        ensure!(node.label.len() <= MAX_LABEL_BYTES, "text limit");
        self.checkpoint_node(page, at);
        self.pages[page].nodes[at] = node;
        Ok(true)
    }

    /// Another look for a part of the label of a shape. An empty part and all
    /// of its words stand for the whole label.
    pub fn retype_words(
        &mut self,
        page: usize,
        id: u64,
        range: Range<usize>,
        change: &Retype,
    ) -> Result<bool> {
        self.change_words(page, id, |node| node.retype_words(&range, change))
    }

    /// Make words of a label a link, or no link any more. An empty part stands
    /// for the link that is there.
    pub fn link_words(
        &mut self,
        page: usize,
        id: u64,
        range: Range<usize>,
        url: Option<&str>,
    ) -> Result<bool> {
        if let Some(url) = url {
            let web = url.starts_with("https://") || url.starts_with("http://");
            let odd = |c: char| c.is_control() || c.is_whitespace();
            ensure!(
                web && url.len() <= LONGEST_LINK && !url.contains(odd),
                "link"
            );
        }
        self.change_words(page, id, |node| {
            let mut range = node.letters_in(&range);
            if range.is_empty() {
                range = node.link_at(range.start).context("no words")?.0;
            }
            node.mark_up()?;
            let tag = url.map(|url| {
                let url = html_escape::encode_double_quoted_attribute(url);
                format!("<a href=\"{url}\">")
            });
            node.put_look(&range, Part::Link, tag.as_deref())
        })
    }

    /// Bullets or numbers for the rows at a part of the label, or none when all
    /// of them have these.
    pub fn list_words(
        &mut self,
        page: usize,
        id: u64,
        range: Range<usize>,
        ordered: bool,
    ) -> Result<bool> {
        self.change_words(page, id, |node| {
            let range = node.letters_in(&range);
            node.mark_up()?;
            let html = node.html_label.clone().context("missing markup")?;
            // The rows are made anew, and nothing else may go for that.
            let inside = label::inside(&html);
            let whole = !(inside.table || inside.rule || inside.picture);
            ensure!(whole, "no list can be here");
            let changed = label::toggle_list(&html, &node.label, &range, ordered);
            let (changed, lost) = changed.context("no list can be here")?;
            node.label = changed.text;
            node.set_markup(changed.html);
            node.lost_formatting |= lost;
            Ok(())
        })
    }
}
