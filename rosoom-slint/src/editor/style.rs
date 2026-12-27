// SPDX-License-Identifier: MPL-2.0
//! The style of shapes and connectors by hand: copied and pasted, cleared, set
//! for new ones, edited as text, and given to what is clicked next.
use super::*;
use rosoom_core::edit::{BadStyle, Cell, CellStyle, RouteKind, Unworn, Worn};
use std::io::Read;
use std::time::{Duration, SystemTime};

/// Accept exactly six hexadecimal digits or three decimal bytes.
fn parse_rgb(input: &str) -> Option<Color> {
    let text = input.trim();
    let [r, g, b] = if let Some(hex) = text.strip_prefix('#') {
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
        [r, g, b]
    } else {
        let mut channels = text.split(',').map(str::trim);
        let mut next = || {
            let part = channels.next()?;
            if part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            part.parse::<u8>().ok()
        };
        let rgb = [next()?, next()?, next()?];
        if channels.next().is_some() {
            return None;
        }
        rgb
    };
    Some([r, g, b, 255])
}

pub(super) fn wire_colours(ui: &EditorWindow) {
    let tools = ui.global::<ColourTools>();
    tools.on_parse(|input| {
        let Some(c @ [r, g, b, _]) = parse_rgb(&input) else {
            return ColourSample::default();
        };
        ColourSample {
            valid: true,
            paint: color(c),
            hex: outline(c),
            r: r.into(),
            g: g.into(),
            b: b.into(),
        }
    });
    tools.on_hex(|c| outline(rgba(c)));
    tools.on_ratio(
        |ink, fill, paper, sample, part, label_percent, fill_percent| {
            let mut ink = rgba(ink);
            let mut fill = rgba(fill);
            let preview = |pct: f32| {
                let mut c = rgba(sample);
                c[3] = (pct / 100. * 255.).round() as u8;
                c
            };
            match part {
                1 => ink = preview(label_percent),
                2 | 3 => fill = preview(fill_percent),
                _ => {}
            }
            let under = dark::over(fill, rgba(paper));
            dark::contrast(dark::over(ink, under), under)
        },
    );
}

pub(super) fn remember_colour(ui: &EditorWindow, patch: &str) {
    let Some(("strokeColor" | "fillColor" | "fontColor" | "gradientColor", value)) =
        patch.trim_end_matches(';').split_once('=')
    else {
        return;
    };
    let Some(c) = parse_rgb(value) else { return };
    let tools = ui.global::<ColourTools>();
    let recent = tools.get_recent();
    let hex = outline(c);
    let rest = recent.iter().filter(|s| *s != hex).take(3);
    tools.set_recent(model(std::iter::once(hex.clone()).chain(rest)));
}

/// The name of the file for the other windows, each of which is a process.
const SHELF: &str = "copied-style.txt";
/// A style is never longer.
const SHELF_BYTES: u64 = 16 * 1024;
/// After this time a style is no longer offered to a window without one.
const KEEPS: Duration = Duration::from_secs(24 * 60 * 60);

/// Two files written so close together can have the same time.
const CLOSE: Duration = Duration::from_secs(5);

/// When a file was written, and its size. The same means the same file, once
/// it is not a new one.
type Stamp = (SystemTime, u64);

/// The copied style. It stays when another drawing opens in the window. The
/// clipboard keeps what is on it.
#[derive(Default)]
struct Copied {
    style: Option<CellStyle>,
    /// Where the other windows find it, and look for theirs. Absent in tests.
    shelf: Option<PathBuf>,
    /// The file that was there the last time, and the text in it. Another text
    /// is from another window.
    seen: Option<(Stamp, String)>,
}

thread_local! {static COPIED: RefCell<Copied> = RefCell::default();}

/// Share the copied style with the windows of other processes, in a file in
/// this folder.
pub fn share_styles(folder: &Path) {
    COPIED.with_borrow_mut(|c| c.shelf = Some(folder.join(SHELF)));
}

fn stamp(file: &Path) -> std::io::Result<Stamp> {
    let about = std::fs::metadata(file)?;
    Ok((about.modified()?, about.len()))
}

fn read_shelf(file: &Path) -> Option<String> {
    let file = std::fs::File::open(file).ok()?;
    let mut text = String::new();
    file.take(SHELF_BYTES).read_to_string(&mut text).ok()?;
    Some(text)
}

impl Copied {
    /// Take over what another window has copied since. The file is read only
    /// when it is another one or a new one, as the folder can be a slow one.
    fn look(&mut self) {
        let Some(shelf) = &self.shelf else {
            return;
        };
        let Ok(now) = stamp(shelf) else {
            return;
        };
        let age = now.0.elapsed();
        // The clock of another computer can be a little ahead.
        let new = age.as_ref().map_or_else(|e| e.duration(), |age| *age) < CLOSE;
        if !new && self.seen.as_ref().is_some_and(|(then, _)| *then == now) {
            return;
        }
        if self.style.is_none() && age.is_ok_and(|age| age > KEEPS) {
            self.seen = Some((now, String::new()));
            return;
        }
        // Not there for a moment: the next look finds it.
        let Some(text) = read_shelf(shelf) else {
            return;
        };
        if self.seen.as_ref().is_none_or(|(_, seen)| *seen != text)
            && let Some(style) = CellStyle::from_text(&text)
        {
            self.style = Some(style);
        }
        self.seen = Some((now, text));
    }

    /// False when the other windows do not get it.
    fn put(&mut self, style: CellStyle) -> bool {
        let mut shared = true;
        if let Some(shelf) = &self.shelf {
            let written = style
                .to_text()
                .and_then(|text| Ok((write_whole(shelf, &text)?, text)));
            self.seen = match written {
                Ok(new) => Some(new),
                Err(error) => {
                    tracing::warn!(%error, "the copied style stays in this window");
                    shared = false;
                    // What is there is older than this one.
                    stamp(shelf).ok().zip(read_shelf(shelf))
                }
            };
        }
        self.style = Some(style);
        shared
    }
}

/// Others see the old file or the new one, never a part of it.
fn write_whole(file: &Path, text: &str) -> Result<Stamp> {
    std::fs::create_dir_all(file.parent().context("no folder")?)?;
    let new = file.with_extension(format!("{}.new", std::process::id()));
    let write = || -> std::io::Result<Stamp> {
        std::fs::write(&new, text)?;
        // Afterwards another window can have put its own there.
        let stamp = stamp(&new)?;
        std::fs::rename(&new, file)?;
        Ok(stamp)
    };
    let done = write();
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    Ok(done?)
}

/// Is there a style to paste, from this window or another one?
pub(super) fn look_for_style() -> bool {
    COPIED.with_borrow_mut(|c| {
        c.look();
        c.style.is_some()
    })
}

/// The format painter while it is on.
pub(super) struct Brush {
    style: CellStyle,
    /// Where the style is from.
    from: (usize, Cell),
    /// It goes on after the first shape, until Esc.
    stays: bool,
}

fn tell_skipped(ui: &EditorWindow, done: Worn) {
    let count = done.skipped;
    if count == 0 {
        return;
    }
    let text = if ui.get_rtl() {
        let why = match done.why {
            Unworn::LongStyle => " لأن نمطه سيصبح أطول من المسموح",
            Unworn::LongLabel => " لأن تسميته أطول من أن يعدّلها رسوم",
            Unworn::Locked => " لأنه مقفل",
            Unworn::Other => "",
        };
        format!("لم يتغير بعض ما حددته (العدد: {count}){why}.")
    } else {
        let why = match (done.why, count) {
            (Unworn::LongStyle, 1) => ": its style would be too long",
            (Unworn::LongStyle, _) => ": their styles would be too long",
            (Unworn::LongLabel, 1) => ": its label is too long to edit in Rosoom",
            (Unworn::LongLabel, _) => ": their labels are too long to edit in Rosoom",
            (Unworn::Locked, 1) => ": it is locked",
            (Unworn::Locked, _) => ": they are locked",
            (Unworn::Other, _) => "",
        };
        format!("Skipped {count} of the selected items{why}.")
    };
    ui.set_error(text.into());
}

impl Editor {
    /// The shape or the connector whose style is copied: the first one selected
    /// that has a style.
    pub(super) fn style_source(&self) -> Option<Cell> {
        let page = self.active();
        let shapes = self.cursor.nodes.iter().map(|id| Cell::Shape(*id));
        let line = self.cursor.edge.map(Cell::Line);
        shapes.chain(line).find(|cell| page.has_style(*cell))
    }

    fn style_targets(&self) -> Vec<Cell> {
        let shapes = self.cursor.nodes.iter().map(|id| Cell::Shape(*id));
        shapes
            .chain(self.chosen().into_iter().map(Cell::Line))
            .collect()
    }

    pub(super) fn style_selection(&self, ui: &EditorWindow, s: &mut Selection) {
        s.can_copy_style = self.style_source().is_some();
        s.can_edit_style = match self.style_targets()[..] {
            [cell] => self.active().has_style_text(cell),
            _ => false,
        };
        if s.can_edit_style
            && let Some(cell) = self.style_source()
        {
            let value = |key: &str| self.active().effect(cell, key);
            [
                s.canvas_percent,
                s.fill_percent,
                s.stroke_percent,
                s.label_percent,
            ] = self.active().paint_opacities(cell);
            s.paper = color(self.active().background_color().unwrap_or([255; 4]));
            let gradient = value("gradientColor");
            if let Some(end) = gradient.and_then(parse_rgb) {
                s.gradient_end = outline(end);
            }
            s.shaded = value("shadow") == Some("1");
            s.glossy = value("glass") == Some("1");
            s.drawn = value("sketch") == Some("1");
            s.hatched = value("fillStyle") == Some("hachure");
            s.gradient = gradient.is_some_and(|v| v != "none");
            if !s.edge {
                s.rounded = value("rounded") == Some("1");
            }
        }
        ui.set_style_copied(COPIED.with_borrow(|c| c.style.is_some()));
        ui.set_has_default_style(self.session.has_default_style());
        let brush = self.brush.as_ref();
        ui.set_painting(brush.map_or(0, |b| 1 + i32::from(b.stays)));
        ui.set_style_given(self.style_given);
    }

    fn take_brush(&mut self, stays: bool) -> Result<()> {
        let cell = self.style_source().context("nothing with a style")?;
        let style = self.active().style_of(cell).context("no style")?;
        // It is one tool or the other.
        self.cursor.connecting = false;
        self.cursor.link = None;
        self.cursor.offer = None;
        self.cursor.pick = None;
        self.brush = Some(Brush {
            style,
            from: (self.page, cell),
            stays,
        });
        Ok(())
    }

    /// Give shapes and connectors the style of the format painter. True when
    /// something has changed.
    fn brush_cells(&mut self, ui: &EditorWindow, cells: &[Cell]) -> Result<bool> {
        let Some(brush) = &self.brush else {
            return Ok(false);
        };
        // It has its own style already, so this is not the one that was meant.
        if cells.is_empty() || (self.page, cells) == (brush.from.0, &[brush.from.1][..]) {
            return Ok(false);
        }
        let done = self.session.paste_style(self.page, cells, &brush.style)?;
        tell_skipped(ui, done);
        if !brush.stays && (done.changed || done.skipped == 0) {
            self.brush = None;
        }
        Ok(done.changed)
    }

    /// What a click there is for: the very shape, connector, cell or lane under
    /// the pointer, also in a group. It can be locked.
    fn brush_target(&mut self, p: Point, scale: f32) -> Option<Cell> {
        if let Some((edge, _)) = self.label_at(p, scale) {
            return Some(Cell::Line(edge));
        }
        let shape = self.active().shape_at(p.0, p.1);
        let near = self.line_at(p, 3. / scale).map(|(id, _)| id);
        let near = near.or_else(|| self.fixed_line(p, 3. / scale));
        // Where a line only meets its own shape, the shape is meant.
        let across = near.filter(|line| {
            let mut edges = self.active().edges.iter();
            edges.any(|e| {
                let mut ends = [e.from_node, e.to_node].into_iter().flatten();
                e.id == *line && !ends.any(|(id, _)| Some(id) == shape)
            })
        });
        if let Some(line) = across {
            return Some(Cell::Line(line));
        }
        let shape = shape.map(Cell::Shape);
        if shape.is_some_and(|cell| !self.is_locked(cell)) {
            return shape;
        }
        // A connector close by is meant rather than a locked shape.
        let line = self.line_at(p, 8. / scale).map(|(id, _)| Cell::Line(id));
        line.or(shape)
    }

    fn is_locked(&self, cell: Cell) -> bool {
        match cell {
            Cell::Shape(id) => self.shape(id).is_some_and(|n| n.locked),
            Cell::Line(id) => {
                let mut edges = self.active().edges.iter();
                edges.any(|e| e.id == id && e.locked)
            }
        }
    }

    /// The pointer while the format painter is on. False when it is not.
    pub(super) fn brush_pointer(
        &mut self,
        ui: &EditorWindow,
        phase: Gesture,
        p: Point,
    ) -> Result<bool> {
        if self.brush.is_none() {
            return Ok(false);
        }
        if phase != Gesture::Down {
            return Ok(true);
        }
        let target = self.brush_target(p, ui.get_scale().max(0.05));
        self.cursor = Cursor::default();
        let Some(cell) = target else {
            return Ok(true);
        };
        match cell {
            // It stays as it is, and the message says so.
            Cell::Shape(id) | Cell::Line(id) if self.is_locked(cell) => {
                self.cursor.fixed = self.active().lock_of(id).into_iter().collect();
            }
            Cell::Shape(id) => self.cursor.nodes = vec![id],
            Cell::Line(id) => self.cursor.edge = Some(id),
        }
        self.brush_cells(ui, &[cell])?;
        Ok(true)
    }

    /// Would a click there give the style to something?
    pub(super) fn brush_hits(&mut self, p: Point, scale: f32) -> bool {
        let target = self.brush_target(p, scale);
        target.is_some_and(|cell| !self.is_locked(cell))
    }

    pub(super) fn style_command(&mut self, ui: &EditorWindow, cmd: Command) -> Result<()> {
        let page = self.page;
        match cmd {
            Command::CopyStyle => {
                let cell = self.style_source().context("nothing with a style")?;
                let style = self.active().style_of(cell).context("no style")?;
                if !COPIED.with_borrow_mut(|c| c.put(style)) {
                    ui.set_error(
                        if ui.get_rtl() {
                            "يمكن لصق هذا النمط في هذه النافذة فقط."
                        } else {
                            "This style can be pasted in this window only."
                        }
                        .into(),
                    );
                }
            }
            Command::PasteStyle => {
                look_for_style();
                if let Some(style) = COPIED.with_borrow(|c| c.style.clone()) {
                    let cells = self.style_targets();
                    let done = self.session.paste_style(page, &cells, &style)?;
                    tell_skipped(ui, done);
                }
            }
            Command::PaintStyle => {
                if self.brush.take().is_none() {
                    self.take_brush(false)?;
                }
            }
            Command::KeepPainting => match &mut self.brush {
                Some(brush) => brush.stays = true,
                None => self.take_brush(true)?,
            },
            Command::GiveStyle => {
                let mut cells = self.style_targets();
                if cells.is_empty() {
                    // Something locked says that it is.
                    let page = self.active();
                    let line = |id: u64| page.edges.iter().any(|e| e.id == id);
                    let fixed = self.cursor.fixed.iter();
                    let cell = |id: &u64| {
                        if line(*id) {
                            Cell::Line(*id)
                        } else {
                            Cell::Shape(*id)
                        }
                    };
                    cells = fixed.map(cell).collect();
                }
                self.style_given = self.brush_cells(ui, &cells)?;
            }
            Command::ClearStyle => {
                let cells = self.style_targets();
                let done = self.session.clear_style(page, &cells)?;
                tell_skipped(ui, done);
            }
            Command::DefaultStyle => {
                let cell = self.style_source().context("nothing with a style")?;
                let style = self.active().style_of(cell).context("no style")?;
                self.session.set_default_style(style);
                // A new connector also runs like this one.
                if let Cell::Line(id) = cell
                    && let Some(edge) = self.active().edges.iter().find(|e| e.id == id)
                {
                    self.kind = edge.route_kind();
                }
            }
            Command::ResetDefault => {
                self.session.clear_default_styles();
                self.kind = RouteKind::default();
            }
            Command::EditStyle => {
                let cell = self.style_source().context("nothing with a style")?;
                let text = self.active().style_text(cell).context("no text")?;
                ui.set_diagram_mode(false);
                let choices = rosoom_core::shapes::style_choices(
                    &text,
                    matches!(cell, Cell::Line(_)),
                    ui.get_rtl(),
                );
                tracing::debug!(
                    edge = matches!(cell, Cell::Line(_)),
                    choices = choices.len(),
                    "opened style editor"
                );
                ui.set_bpmn_labels(model(
                    choices.iter().map(|(label, _)| label.as_str().into()),
                ));
                ui.set_bpmn_styles(model(choices.into_iter().map(|(_, style)| style.into())));
                ui.set_style_text(text.into());
                ui.set_style_problem(Default::default());
                ui.set_style_open(true);
            }
            _ => bail!("not a command for a style"),
        }
        Ok(())
    }

    /// Use the edited text. The message says what is wrong with it.
    pub(super) fn apply_style(
        &mut self,
        ui: &EditorWindow,
        text: &str,
    ) -> std::result::Result<(), String> {
        let Some(cell) = self.style_source() else {
            return Ok(());
        };
        let before = self.session.clone();
        let done = self.session.set_style_text(self.page, cell, text);
        let Err(error) = done.and_then(|_| self.sync(ui)) else {
            return Ok(());
        };
        self.session = before;
        let _ = self.sync(ui);
        let rtl = ui.get_rtl();
        Err(match error.downcast_ref::<BadStyle>() {
            Some(BadStyle(part)) => {
                // The part is from the left to the right in Arabic too.
                let part: String = part.chars().take(60).collect();
                if rtl {
                    format!("راجع هذا الجزء: \u{2066}{part}\u{2069}")
                } else {
                    format!("Check this part: {part}")
                }
            }
            None if rtl => "تعذّر استخدام هذا النمط. لم يتغيّر شيء.".into(),
            None => "Could not use this style. Nothing was changed.".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_colour_input() {
        for v in ["#09aBff", " 9, 171, 255 "] {
            assert_eq!(parse_rgb(v), Some([9, 171, 255, 255]));
        }
        for v in [
            "",
            "#abc",
            "#ffffff00",
            "#⚫⚫",
            "#12345g",
            "0,0",
            "0,0,256",
            "0,0,-1",
            "0,0,0,1",
            "#000000;opacity=0",
        ] {
            assert_eq!(parse_rgb(v), None, "{v}");
        }
    }

    fn styles() -> [CellStyle; 2] {
        let mut s = DiagramSession::new_blank(400., 300.).unwrap();
        let b = Box2::new(10., 10., 80., 40.);
        [NodeKind::Rectangle, NodeKind::TextBox].map(|kind| {
            let id = s.insert_shape(0, 0, kind, b, "Secret").unwrap();
            s.pages()[0].style_of(Cell::Shape(id)).unwrap()
        })
    }

    fn text(c: &Copied) -> String {
        c.style.as_ref().unwrap().to_text().unwrap()
    }

    /// The style as another window has it, which can say the same in more words.
    fn read(text: &str) -> String {
        CellStyle::from_text(text).unwrap().to_text().unwrap()
    }

    fn shared(folder: &Path) -> Copied {
        Copied {
            shelf: Some(folder.join("Rosoom").join(SHELF)),
            ..Default::default()
        }
    }

    #[test]
    fn the_style_copied_last_counts_in_every_window() {
        let dir = tempfile::tempdir().unwrap();
        let [first, second] = styles();
        let (mut a, mut b) = (shared(dir.path()), shared(dir.path()));
        a.look();
        assert!(a.style.is_none(), "there is none yet");
        assert!(a.put(first.clone()));
        b.look();
        assert_eq!(text(&b), read(&first.to_text().unwrap()));
        assert!(!text(&b).contains("Secret"));
        assert!(b.put(second.clone()));
        a.look();
        assert_eq!(text(&a), read(&second.to_text().unwrap()));
        // Nothing else is left in the folder.
        let left = std::fs::read_dir(dir.path().join("Rosoom")).unwrap();
        assert_eq!(left.count(), 1);
    }

    #[test]
    fn an_own_copy_is_not_taken_for_one_of_another_window() {
        let dir = tempfile::tempdir().unwrap();
        let [first, second] = styles();
        let mut a = shared(dir.path());
        assert!(a.put(first));
        // The file is new, so it is read, but nobody else wrote it.
        let own = second.to_text().unwrap();
        a.style = Some(second);
        a.look();
        assert_eq!(text(&a), own);
    }

    #[test]
    fn a_style_that_cannot_be_shared_still_works_here() {
        let dir = tempfile::tempdir().unwrap();
        let [first, _] = styles();
        // A file is where the folder should be.
        std::fs::write(dir.path().join("Rosoom"), "x").unwrap();
        let mut a = shared(dir.path());
        assert!(!a.put(first.clone()), "it is said");
        a.look();
        assert!(a.style.is_some());
        // Something else in the file does not take the style away.
        let other = tempfile::tempdir().unwrap();
        let mut b = shared(other.path());
        assert!(b.put(first));
        std::fs::write(b.shelf.as_ref().unwrap(), "not a style").unwrap();
        b.look();
        assert!(b.style.is_some());
    }

    #[test]
    fn a_file_with_the_same_time_and_size_is_read_while_it_is_new() {
        let dir = tempfile::tempdir().unwrap();
        let [first, _] = styles();
        let (mut a, mut b) = (shared(dir.path()), shared(dir.path()));
        assert!(a.put(first.clone()));
        b.look();
        let one = first.to_text().unwrap();
        let other = one.replace("shape 80 40", "shape 90 40");
        assert!(read(&one) != read(&other) && one.len() == other.len());
        let shelf = a.shelf.clone().unwrap();
        let write = |text: &str, time: SystemTime| {
            std::fs::write(&shelf, text).unwrap();
            let file = std::fs::File::options().write(true).open(&shelf);
            file.unwrap().set_modified(time).unwrap();
        };
        let now = SystemTime::now();
        write(&one, now);
        b.look();
        write(&other, now);
        b.look();
        assert_eq!(text(&b), read(&other));
        // Later it is the same file.
        let before = now - Duration::from_secs(60);
        write(&other, before);
        b.look();
        write(&one, before);
        b.look();
        assert_eq!(text(&b), read(&other));
    }

    #[test]
    fn a_style_of_another_day_is_not_offered_to_a_new_window() {
        let dir = tempfile::tempdir().unwrap();
        let [first, second] = styles();
        let (mut a, mut b) = (shared(dir.path()), shared(dir.path()));
        assert!(a.put(first));
        let shelf = std::fs::File::options()
            .write(true)
            .open(a.shelf.as_ref().unwrap())
            .unwrap();
        let hour = Duration::from_secs(60 * 60);
        shelf.set_modified(SystemTime::now() - 25 * hour).unwrap();
        drop(shelf);
        b.look();
        assert!(b.style.is_none());
        assert!(a.style.is_some(), "its own window keeps it");
        // The next one counts again.
        assert!(a.put(second));
        b.look();
        assert!(b.style.is_some());
    }
}
