// SPDX-License-Identifier: MPL-2.0
//! Writing the label right on its shape. The drawing shows the label as it
//! will be, and a caret stands in it. What the panel says about letters is for
//! the selected words.
use super::*;
use maktab_kit::caret;
use rosoom_core::edit::{LabelRows, Spot, Typeface};
use std::borrow::Cow;
use std::ops::Range;

/// The label that is being written on its shape.
#[derive(Clone)]
pub(super) struct Writing {
    pub(super) id: u64,
    pub(super) picked: Range<usize>,
    /// The diagram after the last letter. Letters in a row are one step to undo.
    typed: Option<u64>,
    /// The label as the text field has it. None before it is open.
    text: Option<String>,
}

/// A shape and the selected words in its label.
pub(super) type Words = (u64, Range<usize>);

/// Where the letters of the label are, for the caret and the pointer.
pub(super) type Rows = Rc<RefCell<Drawn>>;

#[derive(Default)]
pub(super) struct Drawn {
    rows: LabelRows,
    /// The label, for a step by a word. In a list its marks are one word each.
    text: String,
    /// Where the last arrow left the caret, and whether the left one goes down
    /// from there.
    way: Option<(Spot, Option<bool>)>,
}

/// The rows for the rules of the kit. Places are bytes in the whole label.
struct Label<'a> {
    drawn: &'a Drawn,
    anchor: Option<usize>,
}

impl caret::Rows for Label<'_> {
    type Row = usize;

    fn below(&self, row: usize) -> Option<usize> {
        Some(row + 1).filter(|row| *row < self.drawn.rows.count())
    }

    fn above(&self, row: usize) -> Option<usize> {
        row.checked_sub(1)
    }

    fn same_paragraph(&self, a: usize, b: usize) -> bool {
        let (a, b) = (a.min(b), a.max(b));
        let between = self.range(a).start..self.range(b).start;
        let between = self.drawn.text.get(between);
        between.is_some_and(|text| !text.contains('\n'))
    }

    fn starts_right(&self, row: usize) -> bool {
        self.drawn.rows.starts_right(row)
    }

    fn range(&self, row: usize) -> Range<usize> {
        self.drawn.rows.range(row)
    }

    fn letters(&self, row: usize) -> usize {
        self.drawn.rows.letters(row)
    }

    fn letter(&self, row: usize, letter: usize) -> Option<(usize, usize)> {
        self.drawn.rows.letter(row, letter)
    }

    fn paragraph(&self, _: usize) -> Cow<'_, str> {
        Cow::Borrowed(&self.drawn.text)
    }

    fn anchor(&self, _: usize) -> Option<usize> {
        self.anchor
    }
}

/// The label with a digit for the dot in marks such as `2. `, so that a step by
/// a word does not stop inside them. No place in the text changes.
fn whole_marks(label: &str) -> String {
    let row = |row: &str| {
        let words = rosoom_core::label::mark(row).unwrap_or(0);
        row[..words].replace('.', "0") + &row[words..]
    };
    label.split('\n').map(row).collect::<Vec<_>>().join("\n")
}

impl Drawn {
    /// The way of the last arrow, if the caret is still there.
    fn way_at(&self, at: usize) -> Option<(Spot, Option<bool>)> {
        self.way.filter(|(spot, _)| spot.at == at)
    }

    fn caret(&self, at: usize) -> Option<(Box2, f32)> {
        match self.way_at(at) {
            Some((spot, _)) => self.rows.caret_at(spot),
            None => self.rows.caret(at),
        }
    }

    /// The left or the right arrow, by a letter or a word. By a letter it ends
    /// a selection, unless this is to be kept.
    fn arrow(
        &mut self,
        anchor: usize,
        at: usize,
        right: bool,
        by_word: bool,
        keep: bool,
    ) -> Option<usize> {
        let way = self.way_at(at);
        let (from, down) = way.or_else(|| Some((self.rows.spot(at)?, None)))?;
        self.way = if by_word {
            let Spot { row, at, left } = from;
            let label = Label {
                drawn: self,
                anchor: keep.then_some(anchor),
            };
            let from = caret::Spot { row, at, left };
            let (to, down) = caret::step_word(&label, from, right, down);
            let caret::Spot { row, at, left } = to;
            Some((Spot { row, at, left }, down))
        } else if keep || anchor == at {
            let anchor = keep.then_some(anchor);
            self.rows.arrow(from, right, down, anchor)
        } else {
            let other = self.rows.spot(anchor)?;
            Some((self.rows.toward(other, from, right), None))
        };
        self.way.map(|(spot, _)| spot.at)
    }

    fn spot(&self, at: usize) -> Option<Spot> {
        let way = self.way_at(at).map(|(spot, _)| spot);
        way.or_else(|| self.rows.spot(at))
    }

    /// The row above or below, or the side of the last one.
    fn step(&mut self, at: usize, down: bool) -> usize {
        let Some(to) = self.spot(at).and_then(|spot| self.rows.step(spot, down)) else {
            return self.end(at, down);
        };
        self.way = None;
        to
    }

    /// The start or the end of the row.
    fn end(&mut self, at: usize, end: bool) -> usize {
        let to = self.spot(at).map(|spot| self.rows.end(spot, end));
        self.way = to.map(|spot| (spot, None));
        to.map_or(at, |spot| spot.at)
    }

    fn hit(&mut self, x: f32, y: f32) -> usize {
        self.way = None;
        self.rows.hit((x, y))
    }
}

/// Where a place in the old text is in the new one. A list may have got other
/// numbers, and those are at the start of a row.
fn follow(old: &str, new: &str, at: usize) -> usize {
    let head = old.get(..at).unwrap_or(old);
    if new.starts_with(head) {
        return head.len();
    }
    let row = head.matches('\n').count();
    let to_end = old[head.len()..]
        .find('\n')
        .unwrap_or(old.len() - head.len());
    let mut start = 0;
    for (i, line) in new.split('\n').enumerate() {
        if i == row {
            return new.floor_char_boundary(start + line.len().saturating_sub(to_end));
        }
        start += line.len() + 1;
    }
    new.len()
}

/// The address that someone wrote, as a link needs it.
fn address(text: &str) -> Option<String> {
    let text = text.trim();
    for scheme in ["https://", "http://"] {
        let typed = text.get(..scheme.len());
        if typed.is_some_and(|t| t.eq_ignore_ascii_case(scheme)) {
            // One in the own network needs no dot.
            let whole = format!("{scheme}{}", &text[scheme.len()..]);
            return web_link(&whole).map(str::to_owned);
        }
    }
    let host = text.split(['/', '?', '#']).next()?;
    // An IPv6 address has colons of its own, in brackets.
    let name = match host.find(']') {
        Some(end) => &host[..=end],
        None => host.split(':').next()?,
    };
    let rest = &host[name.len()..];
    let port = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    if !rest.is_empty() && !rest.strip_prefix(':').is_some_and(port) {
        return None;
    }
    let number = |label: &str| label.starts_with(|c: char| c.is_ascii_digit());
    let real = if name.contains(['[', ']']) {
        name == "[::1]"
    } else if name.rsplit('.').next().is_some_and(number) {
        // No name ends like this, so it is an IPv4 address or a slip.
        name.parse::<std::net::Ipv4Addr>().is_ok()
    } else {
        name.contains('.') || name.eq_ignore_ascii_case("localhost")
    };
    if !real {
        return None;
    }
    // A server on this computer rarely has a certificate.
    let own = ["localhost", "127.0.0.1", "[::1]"];
    let own = own.iter().any(|own| name.eq_ignore_ascii_case(own));
    let scheme = if own { "http" } else { "https" };
    web_link(&format!("{scheme}://{text}")).map(str::to_owned)
}

impl Editor {
    /// Write the label of a shape in its place. False when it cannot be.
    fn write_on(&mut self, id: u64) -> bool {
        let Some(n) = self
            .active()
            .nodes
            .iter()
            .find(|n| n.id == id && !n.is_mute())
        else {
            return false;
        };
        if n.locked || !self.active().layers[n.layer].editable() {
            return false;
        }
        let refused = n.label_is_cut();
        let writing = (!refused).then_some(Writing {
            id,
            picked: 0..n.label.len(),
            typed: None,
            text: None,
        });
        self.cursor = Cursor {
            nodes: vec![id],
            writing,
            refused,
            ..Default::default()
        };
        true
    }

    /// A double click on a shape. In a group it is for the shape there, or for
    /// the label of the group.
    pub(super) fn shape_double(&mut self, p: Point) -> bool {
        let Some(hit) = self.session.hit_test_node(self.page, p.0, p.1) else {
            return false;
        };
        let page = self.active();
        let group = page.nodes.iter().any(|n| n.id == hit && n.group);
        let part = || {
            let there = |n: &&DiagramNode| {
                !n.is_mute()
                    && n.contains_point(p.0, p.1)
                    && page.group_root(n.id) == page.group_root(hit)
                    && !page.is_hidden(n)
            };
            let found = || page.nodes.iter().rev().filter(there);
            found()
                .find(|n| !n.group)
                .or_else(|| found().next())
                .map(|n| n.id)
        };
        let id = if group { part() } else { Some(hit) };
        id.is_some_and(|id| self.write_on(id))
    }

    /// F2 on a selected shape.
    pub(super) fn write_on_selected(&mut self) -> bool {
        match self.cursor.nodes[..] {
            [id] => self.write_on(id),
            _ => false,
        }
    }

    /// The shape whose label is written, and the selected words in it.
    pub(super) fn written_words(&self) -> Option<Words> {
        let w = self.cursor.writing.as_ref()?;
        (!w.picked.is_empty()).then(|| (w.id, w.picked.clone()))
    }

    /// How the selected words look.
    pub(super) fn words_face(&self) -> Option<Typeface> {
        let (id, range) = self.written_words()?;
        let node = self.active().nodes.iter().find(|n| n.id == id)?;
        node.typeface_at(&range)
    }

    /// The shape whose `%name%` placeholders or mathematical formulas are drawn
    /// as raw source while writing, so that the caret stands where the letters are.
    pub(super) fn raw_label(&self, page: usize) -> Option<u64> {
        let id = self.cursor.writing.as_ref()?.id;
        let there = page == self.page && self.cursor.nodes == [id];
        (there && (self.session.has_values(page, id) || self.shape_has_math(page, id)))
            .then_some(id)
    }

    /// Bullets or numbers for the rows with the caret or the selected words,
    /// or for all rows of the selected shape.
    pub(super) fn list_command(&mut self, ordered: bool) -> Result<()> {
        let node = self.node().context("select a shape")?;
        let range = match &self.cursor.writing {
            Some(w) => w.picked.clone(),
            None => 0..node.label.len(),
        };
        self.session
            .list_words(self.page, node.id, range, ordered)?;
        Ok(())
    }

    /// Bullets, numbers and links where the caret is.
    pub(super) fn words_selection(&self, s: &mut Selection) {
        let Some(n) = self.node().filter(|_| self.cursor.nodes.len() == 1) else {
            return;
        };
        let inside = n.label_inside();
        let other = inside.table || inside.rule || inside.picture;
        s.can_list = !n.is_mute() && !n.locked && !n.label_is_cut() && !other;
        let range = match &self.cursor.writing {
            Some(w) => {
                s.linked = n.link_at(w.picked.start).is_some();
                s.can_link = s.linked || !w.picked.is_empty();
                w.picked.clone()
            }
            None => 0..n.label.len(),
        };
        (s.bullets, s.numbers) = n.lists_at(&range);
    }

    /// The text field reports the caret and the start of the selection.
    fn pick_words(&mut self, ui: &EditorWindow, anchor: i32, cursor: i32) {
        let Some(w) = &mut self.cursor.writing else {
            return;
        };
        let (a, b) = (anchor.max(0) as usize, cursor.max(0) as usize);
        let picked = a.min(b)..a.max(b);
        if w.text.is_none() || w.picked == picked {
            return;
        }
        w.picked = picked;
        if self.spelling.typing {
            self.spelling.typing = false;
            self.sync_spelling(ui);
        }
        let mut selection = ui.get_selection();
        self.letter_selection(&mut selection);
        self.words_selection(&mut selection);
        ui.set_selection(selection);
    }

    /// The text field has new text. The label can become another one: the rows
    /// of a list are numbered anew.
    fn write_words(&mut self, ui: &EditorWindow, text: &str, caret: i32) -> Result<ListEdit> {
        let page = self.page;
        let Some(w) = self.cursor.writing.clone() else {
            return Ok(ListEdit::default());
        };
        let node = self.node().filter(|n| n.id == w.id);
        let rtl = node.context("no such shape")?.rtl;
        let before = self.session.revision();
        let done = self.session.set_node_label(page, w.id, text, rtl);
        if done.is_ok() && w.typed == Some(before) {
            self.session.join_undo();
        }
        let node = self.node().context("no such shape")?;
        let label = node.label.clone();
        let caret = follow(text, &label, caret.max(0) as usize);
        let after = self.session.revision();
        if let Some(w) = &mut self.cursor.writing {
            if done.is_ok() {
                w.typed = Some(after);
            }
            w.picked = caret..caret;
            w.text = Some(label.clone());
        }
        self.spelling.typing = !label[..caret.min(label.len())].ends_with(char::is_whitespace);
        self.sync(ui)?;
        done?;
        Ok(ListEdit {
            done: label != text,
            text: label.into(),
            caret: caret as i32,
        })
    }

    pub(super) fn show_writing(&mut self, ui: &EditorWindow) {
        let one = self.cursor.nodes.len() == 1;
        let node = self.node().filter(|_| one);
        let node = node.map(|n| (n.id, n.label.clone()));
        let writing = self.cursor.writing.as_ref();
        let Some((id, label)) = node.filter(|(id, _)| writing.is_some_and(|w| w.id == *id)) else {
            self.cursor.writing = None;
            if ui.get_text_open() {
                ui.set_text_open(false);
                ui.set_address_open(false);
            }
            return;
        };
        let found = self.active().label_rows(id).unwrap_or_default();
        ui.set_text_area(box_view(found.area(), 0.));
        let listed = self.node().is_some_and(|n| n.label_inside().list);
        *self.rows.borrow_mut() = Drawn {
            rows: found,
            text: if listed {
                whole_marks(&label)
            } else {
                label.clone()
            },
            way: None,
        };
        ui.set_text_version(ui.get_text_version().wrapping_add(1));
        ui.set_text_listed(listed);
        let Some(w) = &mut self.cursor.writing else {
            return;
        };
        let old = w.text.replace(label.clone());
        if old.as_ref() == Some(&label) {
            return;
        }
        if let Some(old) = &old {
            // An undo, or a list that was made.
            let place = |at: usize| follow(old, &label, at).min(label.len());
            w.picked = place(w.picked.start)..place(w.picked.end);
            w.typed = None;
        }
        ui.set_shape_text(label.into());
        ui.set_text_from(w.picked.start as i32);
        ui.set_text_to(w.picked.end as i32);
        ui.set_text_again(ui.get_text_again().wrapping_add(1));
        ui.set_text_open(true);
    }

    /// Begin the label of the selected shape with this, in place of all it says.
    pub(super) fn write_first(&mut self, ui: &EditorWindow, first: &str) -> Result<bool> {
        if !self.write_on_selected() {
            return Ok(false);
        }
        self.write_words(ui, first, first.len() as i32)?;
        // The text field is not open yet, so it knows nothing of this.
        if let Some(w) = &mut self.cursor.writing {
            w.text = None;
        }
        self.sync(ui)?;
        Ok(true)
    }

    fn link_words(&mut self, url: Option<&str>) -> Result<()> {
        let w = self.cursor.writing.as_ref().context("no words")?;
        let (id, range) = (w.id, w.picked.clone());
        self.session.link_words(self.page, id, range, url)?;
        Ok(())
    }
}

pub(super) fn wire(
    ui: &EditorWindow,
    state: &Rc<RefCell<Editor>>,
    rows: &Rows,
    installing: &Arc<AtomicBool>,
) {
    let words = ui.global::<LabelText>();
    let view = |(b, angle): (Box2, f32)| box_view(b, angle);
    let at = |n: i32| n.max(0) as usize;
    let all = rows.clone();
    words.on_caret(move |place, _| all.borrow().caret(at(place)).map(view).unwrap_or_default());
    let all = rows.clone();
    words.on_picked(move |from, to, _| {
        let range = at(from.min(to))..at(from.max(to));
        model(all.borrow().rows.selection(range).into_iter().map(view))
    });
    let all = rows.clone();
    words.on_hit(move |x, y| all.borrow_mut().hit(x, y) as i32);
    let all = rows.clone();
    words.on_step(move |place, down| all.borrow_mut().step(at(place), down) as i32);
    let all = rows.clone();
    words.on_arrow(move |anchor, place, right, by_word, keep| {
        let mut all = all.borrow_mut();
        let to = all.arrow(at(anchor), at(place), right, by_word, keep);
        to.map_or(-1, |to| to as i32)
    });
    let all = rows.clone();
    words.on_row_end(move |place, end| all.borrow_mut().end(at(place), end) as i32);
    words.on_word(move |text, place| {
        let place = text.floor_char_boundary(at(place));
        let part = |c: char| c.is_alphanumeric() || c == '_';
        let from = text[..place].rfind(|c| !part(c)).map_or(0, |i| {
            i + text[i..].chars().next().map_or(1, char::len_utf8)
        });
        let to = text[place..].find(|c| !part(c));
        Stretch {
            from: from as i32,
            to: to.map_or(text.len(), |i| place + i) as i32,
        }
    });

    let (weak, s) = (ui.as_weak(), state.clone());
    ui.on_words_picked(move |anchor, cursor| {
        if let Some(w) = weak.upgrade()
            && let Ok(mut s) = s.try_borrow_mut()
        {
            s.pick_words(&w, anchor, cursor);
        }
    });
    let (weak, s, busy) = (ui.as_weak(), state.clone(), installing.clone());
    ui.on_words_written(move |text, caret| {
        let Some(w) = weak.upgrade().filter(|w| !is_frozen(&busy, w)) else {
            return ListEdit::default();
        };
        let s = &mut *s.borrow_mut();
        w.set_error(Default::default());
        match s.write_words(&w, &text, caret) {
            Ok(edit) => edit,
            Err(error) => {
                let message = if error.is::<rosoom_core::label::UnsafeEdit>() {
                    unsafe_label_edit(w.get_rtl())
                } else {
                    too_long(w.get_rtl())
                };
                w.set_error(message.into());
                // The field shows what the label is.
                let label = s.node().map(|n| n.label.clone()).unwrap_or_default();
                ListEdit {
                    done: true,
                    caret: follow(&text, &label, at(caret)).min(label.len()) as i32,
                    text: label.into(),
                }
            }
        }
    });
    let (weak, s) = (ui.as_weak(), state.clone());
    ui.on_stop_writing(move || {
        if let Some(w) = weak.upgrade() {
            let s = &mut *s.borrow_mut();
            s.cursor.writing = None;
            let _ = s.sync(&w);
        }
    });
    let s = state.clone();
    ui.on_words_link(move || {
        let s = s.borrow();
        let link = s.cursor.writing.as_ref().and_then(|w| {
            let (_, url) = s.node()?.link_at(w.picked.start)?;
            Some(url.into())
        });
        link.unwrap_or_default()
    });
    let (weak, s, busy) = (ui.as_weak(), state.clone(), installing.clone());
    ui.on_set_words_link(move |text| {
        let Some(w) = weak.upgrade().filter(|w| !is_frozen(&busy, w)) else {
            return false;
        };
        let s = &mut *s.borrow_mut();
        w.set_error(Default::default());
        let url = address(&text);
        let done = if text.trim().is_empty() {
            s.link_words(None)
        } else {
            url.as_deref()
                .context("no address")
                .and_then(|url| s.link_words(Some(url)))
        };
        let shown = s.sync(&w);
        if done.is_err() || shown.is_err() {
            w.set_error(
                if w.get_rtl() {
                    "اكتب عنوان صفحة ويب، مثل example.com."
                } else {
                    "Enter a web address, such as example.com."
                }
                .into(),
            );
            return false;
        }
        true
    });
}

#[cfg(test)]
mod tests {
    use super::address;

    #[test]
    fn only_web_addresses_become_links() {
        for (typed, link) in [
            ("example.com", "https://example.com"),
            ("example.com:8080/a", "https://example.com:8080/a"),
            ("example.com/?u=http://x", "https://example.com/?u=http://x"),
            ("http://localhost:3000", "http://localhost:3000"),
            ("localhost:3000", "http://localhost:3000"),
            ("Localhost/a?b#c", "http://Localhost/a?b#c"),
            ("127.0.0.1:8080/a", "http://127.0.0.1:8080/a"),
            ("[::1]", "http://[::1]"),
            ("[::1]/a", "http://[::1]/a"),
            ("[::1]?b", "http://[::1]?b"),
            ("[::1]#c", "http://[::1]#c"),
            ("192.168.1.20:8080", "https://192.168.1.20:8080"),
            ("[::1]:3000/a", "http://[::1]:3000/a"),
            ("https://localhost:3000", "https://localhost:3000"),
            ("localhost.example.com", "https://localhost.example.com"),
            (" HTTP://intranet/page ", "http://intranet/page"),
            ("https://مثال.example/صفحة", "https://مثال.example/صفحة"),
        ] {
            assert_eq!(address(typed).as_deref(), Some(link), "{typed}");
        }
        for typed in [
            "",
            "plan",
            "localhost:",
            "localhost:port",
            "[::1]3000",
            "[::1]x",
            "[::1]:",
            "[::1]:x",
            "[example.com]",
            "x[::1]",
            "localhost3000",
            "localhostx",
            "127.0.0.1x",
            "127.0.0.13000",
            "127.0.0.1:x",
            "https://",
            "example.com and more",
            "http://a b",
            "javascript:alert(1.2)",
            "file:///etc/hosts.txt",
            "ftp://example.com",
            "mailto:someone@example.com",
            "https://example.com@other.example",
        ] {
            assert_eq!(address(typed), None, "{typed}");
        }
    }
}
