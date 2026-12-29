// SPDX-License-Identifier: MPL-2.0
//! How labels look: font, size, bold, italic, underline, side and colour, for
//! one label or for those of everything that is selected.
use super::writing::Words;
use super::*;
use rosoom_core::INK;
use rosoom_core::edit::{DiagramEdge, Lettering, Retype, Typeface};
use rosoom_core::{Align, Anchor};

/// How letters without a colour are shown on a page.
type Looks = Rc<std::collections::HashMap<Lettering, rosoom_core::edit::PlainInk>>;
/// The last ones, with the page and the state of the drawing they are for.
pub(super) type KnownLooks = RefCell<Option<((usize, u64), Looks)>>;

/// The fonts that Rosoom draws with, under the names other apps know.
const FONTS: [&str; 7] = [
    "Arial",
    "Calibri",
    "Cambria",
    "Times New Roman",
    "Courier New",
    "Alexandria",
    "Noto Naskh Arabic",
];
/// No list is longer, whatever a file uses.
const MOST_FONTS: usize = 64;

const SIDES: [Align; 3] = [Align::Left, Align::Center, Align::Right];
const HEIGHTS: [Anchor; 3] = [Anchor::Top, Anchor::Middle, Anchor::Bottom];

/// The name of a font, written in that font.
fn font_art(name: &str, rtl: bool, dark: bool) -> Result<Image> {
    type Key = (String, bool, bool);
    thread_local! {
        static ART: RefCell<std::collections::HashMap<Key, Image>> = RefCell::default();
    }
    let key = (name.to_owned(), rtl, dark);
    if let Some(art) = ART.with_borrow(|all| all.get(&key).cloned()) {
        return Ok(art);
    }
    let (w, h) = (200., 28.);
    let mut doc = DiagramSession::new_blank(w, h)?;
    let id = doc.add_node(0, NodeKind::TextBox, Box2::new(0., 0., w, h), name)?;
    let changes = [
        Retype::Font(name.to_owned()),
        Retype::Size(14.),
        Retype::Color(if dark { [236, 241, 249, 255] } else { INK }),
        Retype::Align(if rtl { Align::Right } else { Align::Left }),
    ];
    doc.retype(0, &[Lettering::Shape(id)], &changes)?;
    let frame = rosoom_render::render_surface(
        &doc.pages()[0].lower()?,
        400,
        56,
        rosoom_core::Transform::from_scale(2., 2.),
        &rosoom_render::LocalText,
        &|| false,
        true,
    )?;
    let art = Image::from_rgba8_premultiplied(SharedPixelBuffer::clone_from_slice(
        frame.pixmap.data(),
        400,
        56,
    ));
    ART.with_borrow_mut(|all| {
        // Files bring their own names.
        if all.len() >= 4 * MOST_FONTS {
            all.clear();
        }
        all.insert(key, art.clone());
    });
    Ok(art)
}

/// What all of them have in common.
fn shared<T: PartialEq>(mut all: impl Iterator<Item = T>) -> Option<T> {
    let first = all.next()?;
    all.all(|other| other == first).then_some(first)
}

fn place<T: PartialEq>(among: &[T], one: Option<T>) -> i32 {
    one.and_then(|one| among.iter().position(|other| *other == one))
        .map_or(-1, |at| at as i32)
}

/// What a field of the panel says about letters.
fn change_of(field: Field, value: &str) -> Result<Retype> {
    let value = value.trim();
    Ok(match field {
        Field::Font => Retype::Font(value.to_owned()),
        Field::TextSize => Retype::Size(value.parse()?),
        Field::TextAlign => {
            Retype::Align(*SIDES.get(value.parse::<usize>()?).context("unknown side")?)
        }
        Field::TextAnchor => Retype::Anchor(
            *HEIGHTS
                .get(value.parse::<usize>()?)
                .context("unknown side")?,
        ),
        _ => bail!("not a field for letters"),
    })
}

impl Editor {
    /// The labels that a change of the letters is for. Of one connector it is
    /// the selected label, of several it is all of them.
    fn lettering(&self) -> Vec<Lettering> {
        if let Some(id) = self.cursor.edge {
            if self.cursor.more.is_empty() {
                return vec![Lettering::Line(id, self.shown_label())];
            }
            let mut all = Vec::new();
            for edge in self.chosen_edges() {
                all.push(Lettering::Line(edge.id, None));
                let more = edge.labels.iter().map(|l| Some(l.id));
                all.extend(more.map(|label| Lettering::Line(edge.id, label)));
            }
            return all;
        }
        // Every shape of the page is looked up, and one or two are selected.
        let mut ids = self.cursor.nodes.clone();
        ids.sort_unstable();
        let nodes = self.active().nodes.iter();
        nodes
            .filter(|n| ids.binary_search(&n.id).is_ok() && !n.is_mute())
            .map(|n| Lettering::Shape(n.id))
            .collect()
    }

    fn typefaces(&self) -> Vec<Typeface> {
        match self.words_face() {
            Some(face) => vec![face],
            None => self.active().typefaces(&self.lettering()),
        }
    }

    pub(super) fn retype(&mut self, change: Retype) -> Result<()> {
        self.retype_in(self.written_words(), change)
    }

    /// Without words it is for all of the selected labels.
    fn retype_in(&mut self, words: Option<Words>, change: Retype) -> Result<()> {
        if let Some((id, range)) = words {
            self.session.retype_words(self.page, id, range, &change)?;
            return Ok(());
        }
        let labels = self.lettering();
        ensure!(!labels.is_empty(), "select a label");
        self.session.retype(self.page, &labels, &[change])?;
        Ok(())
    }

    /// Bold, italic or underline: off when all of them have it, else on.
    pub(super) fn letter_command(&mut self, cmd: Command) -> Result<()> {
        let faces = self.typefaces();
        if faces.is_empty() {
            return Ok(());
        }
        self.retype(match cmd {
            Command::Bold => Retype::Bold(!faces.iter().all(|f| f.bold)),
            Command::Italic => Retype::Italic(!faces.iter().all(|f| f.italic)),
            Command::Underline => Retype::Underline(!faces.iter().all(|f| f.underline)),
            _ => bail!("not a command for letters"),
        })
    }

    /// A field of the panel that belongs to the letters.
    pub(super) fn edit_letters(&mut self, field: Field, value: &str) -> Result<()> {
        self.retype(change_of(field, value)?)
    }

    /// The same for the words that were selected when it was typed.
    pub(super) fn edit_words(
        &mut self,
        words: Option<Words>,
        field: Field,
        value: &str,
    ) -> Result<()> {
        self.retype_in(words, change_of(field, value)?)
    }

    /// Open the list of fonts: those of the page that Rosoom does not have
    /// come last.
    pub(super) fn show_fonts(&self, ui: &EditorWindow) -> Result<()> {
        let faces = self.typefaces();
        let page = self.active();
        let used = faces.iter().map(|f| f.font.as_str());
        let used = used.chain(page.nodes.iter().map(|n| n.font_family.as_str()));
        let used = used.chain(page.edges.iter().map(|e| e.font_family.as_str()));
        let mut names: Vec<&str> = FONTS.to_vec();
        let mut known: std::collections::HashSet<String> =
            FONTS.iter().map(|f| f.to_lowercase()).collect();
        for name in used {
            let name = name.trim();
            if names.len() < MOST_FONTS && !name.is_empty() && known.insert(name.to_lowercase()) {
                names.push(name);
            }
        }
        let current = shared(faces.iter().map(|f| f.font.to_lowercase()));
        let row = current.and_then(|c| names.iter().position(|n| n.to_lowercase() == c));
        let (rtl, dark) = (ui.get_rtl(), ui.get_dark());
        let tiles: Vec<_> = names
            .iter()
            .map(|name| HeadTile {
                name: (*name).into(),
                art: font_art(name, rtl, dark).unwrap_or_default(),
            })
            .collect();
        ui.set_fonts(model(tiles.into_iter()));
        ui.set_font_row(row.unwrap_or(0) as i32);
        ui.set_fonts_open(true);
        Ok(())
    }

    /// The colour that all of these letters are seen in. Those without one in
    /// the file have the one of the page. `of_words` is for selected words only.
    fn shown_ink(
        &self,
        faces: &[Typeface],
        labels: &[Lettering],
        of_words: bool,
    ) -> Option<rosoom_core::Color> {
        let page = self.active();
        let (mut shapes, mut lines) = (Vec::new(), Vec::new());
        for whose in labels {
            match whose {
                Lettering::Shape(id) => shapes.push(*id),
                Lettering::Line(id, _) => lines.push(*id),
            }
        }
        shapes.sort_unstable();
        lines.sort_unstable();
        let shape = |n: &DiagramNode| {
            let words = n.html_label.as_deref().filter(|_| of_words);
            // Words may have a black of their own.
            n.plain_ink()
                && shapes.binary_search(&n.id).is_ok()
                && words.is_none_or(|html| !html.contains("color"))
        };
        let line = |e: &DiagramEdge| {
            (e.plain_ink() || !e.labels.is_empty()) && lines.binary_search(&e.id).is_ok()
        };
        let plain = !shapes.is_empty() && page.nodes.iter().any(shape)
            || !lines.is_empty() && page.edges.iter().any(line);
        let looks = if plain {
            self.plain_looks()
        } else {
            Default::default()
        };
        if looks.is_empty() {
            return shared(faces.iter().map(|f| f.color));
        }
        let (seen, named): (Vec<_>, Vec<_>) = labels
            .iter()
            .copied()
            .partition(|whose| looks.contains_key(whose));
        let seen = seen
            .iter()
            .filter_map(|whose| Some(looks.get(whose)?.color));
        let named = page.typefaces(&named);
        shared(seen.chain(named.iter().map(|f| f.color)))
    }

    /// The looks of the letters without a colour. Asked for with each click, so
    /// they are kept until the drawing changes.
    fn plain_looks(&self) -> Looks {
        let now = (self.page, self.session.revision());
        let known = self.looks.borrow().clone();
        if let Some((_, looks)) = known.filter(|(then, _)| *then == now) {
            return looks;
        }
        let looks = Rc::new(self.active().plain_looks());
        tracing::debug!(labels = looks.len(), "looked up the colours of letters");
        *self.looks.borrow_mut() = Some((now, looks.clone()));
        looks
    }

    /// What the panel shows about the letters. What differs stays blank.
    pub(super) fn letter_selection(&self, s: &mut Selection) {
        // Looked up once, as this is asked for with each change.
        let (words, labels) = (self.words_face(), self.lettering());
        let of_words = words.is_some();
        let faces = match words {
            Some(face) => vec![face],
            None => self.active().typefaces(&labels),
        };
        s.letters = !faces.is_empty();
        if !s.letters {
            return;
        }
        s.font = shared(faces.iter().map(|f| f.font.as_str()))
            .unwrap_or_default()
            .into();
        s.text_size = shared(faces.iter().map(|f| f.size))
            .map(|size| format!("{}", (size * 100.).round() / 100.))
            .unwrap_or_default()
            .into();
        s.bold = faces.iter().all(|f| f.bold);
        s.italic = faces.iter().all(|f| f.italic);
        s.underline = faces.iter().all(|f| f.underline);
        s.ink = color(
            self.shown_ink(&faces, &labels, of_words)
                .unwrap_or_default(),
        );
        let sides = || faces.iter().filter_map(|f| f.align);
        s.aligns = sides().next().is_some();
        s.text_align = place(&SIDES, shared(sides().map(|(side, _)| side)));
        s.text_anchor = place(&HEIGHTS, shared(sides().map(|(_, height)| height)));
    }
}
