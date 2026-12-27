// SPDX-License-Identifier: MPL-2.0
use super::*;
use rosoom_core::libraries::Books;
use std::{fs, io::Write};

#[derive(Default)]
struct Shelf {
    books: Books,
    current: usize,
    rows: Vec<usize>,
    path: Option<PathBuf>,
    seen: Option<Vec<u8>>,
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    if !path.try_exists()? {
        return Ok(None);
    }
    Ok(Some(rosoom_core::read_document(path)?))
}

fn publish(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().context("missing parent")?)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

impl Shelf {
    fn reload(&mut self) -> Result<()> {
        if let Some(path) = &self.path {
            let bytes = read(path)?;
            if bytes != self.seen {
                self.books = bytes
                    .as_deref()
                    .map(Books::read)
                    .transpose()?
                    .unwrap_or_default();
                self.current = 0;
                self.seen = bytes;
            }
        }
        Ok(())
    }
    fn save(&mut self, books: Books, current: usize) -> Result<()> {
        let bytes = books.encode()?;
        if let Some(path) = &self.path {
            fs::create_dir_all(path.parent().context("missing folder")?)?;
            let lock = fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(path.with_extension("lock"))?;
            lock.try_lock()?;
            ensure!(read(path)? == self.seen, "libraries changed elsewhere");
            publish(path, &bytes)?;
            self.seen = Some(bytes);
        }
        self.books = books;
        self.current = current;
        Ok(())
    }
    fn refresh(&mut self, w: &EditorWindow) {
        let ar = w.get_rtl();
        let i = self.current;
        w.set_book_index(i as i32);
        w.set_book_count(self.books.count() as i32);
        w.set_book_name(
            if i == 0 {
                if ar { "المسودة" } else { "Scratch pad" }
            } else {
                self.books.name(i)
            }
            .into(),
        );
        self.rows = self.books.matches(i, &w.get_book_query());
        w.set_book_row(0);
        w.set_book_rows(model(self.rows.iter().map(|&j| {
            let title = self.books.title(i, j);
            if title.is_empty() {
                format!("{} {}", if ar { "شكل" } else { "Shape" }, j + 1).into()
            } else {
                title.into()
            }
        })));
    }
    fn act(&mut self, w: &EditorWindow, state: &RefCell<Editor>, action: BookAction) -> Result<()> {
        use BookAction::*;
        let i = self.current;
        let text = w.get_book_text();
        let title = text.trim();
        let row = || {
            self.rows
                .get(w.get_book_row() as usize)
                .copied()
                .context("no shape")
        };
        match action {
            Load => self.reload()?,
            Search => {}
            Previous => self.current = (i + self.books.count() - 1) % self.books.count(),
            Next => self.current = (i + 1) % self.books.count(),
            Insert => {
                let doc = self.books.document(i, row()?, &picture::paint)?;
                let mut editor = state.borrow_mut();
                editor.flush()?;
                editor.paste_document(w, &doc)?;
                return editor.sync(w);
            }
            ExportFile => {
                let bytes = self.books.export(i)?;
                if let Some(path) = rfd::FileDialog::new()
                    .set_parent(&w.window().window_handle())
                    .add_filter("draw.io", &["xml", "mxlibrary"])
                    .set_file_name("library.xml")
                    .save_file()
                {
                    publish(&path, &bytes)?;
                }
                return Ok(());
            }
            _ => {
                let mut books = self.books.clone();
                let mut current = i;
                match action {
                    Create => {
                        books.create(title)?;
                        current = books.count() - 1;
                    }
                    Rename => books.rename(i, title)?,
                    Earlier => {
                        current = i.saturating_sub(1);
                        books.reorder(i, current)?;
                    }
                    Later => {
                        current = i + 1;
                        books.reorder(i, current)?;
                    }
                    Delete => {
                        books.delete(i)?;
                        current = 0;
                    }
                    Remove => books.remove(i, row()?),
                    Add => {
                        let mut editor = state.borrow_mut();
                        editor.flush()?;
                        let xml = editor
                            .active()
                            .clipboard_xml(&editor.cursor.nodes, editor.chosen())?;
                        books.add(i, title, xml)?;
                        editor.sync(w)?;
                    }
                    ImportFile => {
                        let Some(path) = rfd::FileDialog::new()
                            .set_parent(&w.window().window_handle())
                            .add_filter("Libraries", &["xml", "mxlibrary", "vssx", "vssm"])
                            .pick_file()
                        else {
                            return Ok(());
                        };
                        let stem = path.file_stem().context("missing name")?.to_string_lossy();
                        let raw = rosoom_core::read_document(&path)?;
                        if matches!(output_extension(&path).as_str(), "vssx" | "vssm") {
                            let stencil = rosoom_core::read_visio_stencil(&stem, &raw)?;
                            ensure!(!stencil.masters.is_empty(), "empty stencil");
                            books.create(&stencil.name)?;
                            let lib_idx = books.count() - 1;
                            for master in &stencil.masters {
                                let doc = rosoom_render::edit_visio(std::iter::once(&master.page))?;
                                let p = &doc.pages()[0];
                                let nids: Vec<u64> = p.nodes.iter().map(|n| n.id).collect();
                                let eids: Vec<u64> = p.edges.iter().map(|e| e.id).collect();
                                let xml = p.clipboard_xml(&nids, eids)?;
                                books.add(lib_idx, &master.name, xml)?;
                            }
                            if stencil.has_macros {
                                w.set_book_status(
                                    if w.get_rtl() {
                                        "اُستوردت مكتبة الاستنسل. لم تُشغّل وحدات الماكرو."
                                    } else {
                                        "Imported stencil library. Macros were not run."
                                    }
                                    .into(),
                                );
                            }
                        } else {
                            books.import(&stem, &raw)?;
                        }
                        current = books.count() - 1;
                    }
                    _ => unreachable!(),
                }
                self.save(books, current)?;
                if action == Add {
                    w.set_book_status(
                        if w.get_rtl() {
                            "أُضيف التحديد إلى المكتبة"
                        } else {
                            "Selection added to library"
                        }
                        .into(),
                    );
                }
                w.set_book_text(Default::default());
            }
        }
        if action != Search {
            w.set_book_query(Default::default());
        }
        self.refresh(w);
        Ok(())
    }
}
pub(super) fn wire(ui: &EditorWindow, state: &Rc<RefCell<Editor>>, installing: &Arc<AtomicBool>) {
    let drag = state.clone();
    ui.on_dragging_selection(move || {
        drag.borrow()
            .cursor
            .drag
            .is_some_and(|d| d.handle == (0., 0.))
    });
    let weak = ui.as_weak();
    let state = state.clone();
    let installing = installing.clone();
    let shelf = RefCell::new(Shelf {
        path: if cfg!(test) {
            None
        } else {
            kept().map(|p| p.join("libraries.json"))
        },
        ..Default::default()
    });
    ui.on_book_action(move |action| {
        let Some(w) = weak.upgrade() else { return };
        if is_frozen(&installing, &w) {
            return;
        }
        let Ok(mut shelf) = shelf.try_borrow_mut() else {
            return;
        };
        w.set_book_confirm(false);
        w.set_book_status(Default::default());
        if shelf.act(&w, &state, action).is_err() {
            tracing::warn!(?action, "personal library operation failed");
            w.set_book_status(
                if w.get_rtl() {
                    "تعذّرت العملية. تحقق من التحديد والملف وأعد فتح المكتبات."
                } else {
                    "Could not finish. Check the selection or file and reopen My libraries."
                }
                .into(),
            );
        } else {
            tracing::debug!(?action, "personal library operation completed");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_window_cannot_overwrite_a_newer_library() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = Some(dir.path().join("libraries.json"));
        let mut first = Shelf {
            path: path.clone(),
            ..Default::default()
        };
        let mut second = Shelf {
            path,
            ..Default::default()
        };
        let mut books = Books::default();
        books.create("قوالب")?;
        first.save(books, 1)?;
        assert!(second.save(Books::default(), 0).is_err());
        second.reload()?;
        assert_eq!(second.books.name(1), "قوالب");
        Ok(())
    }

    #[test]
    fn order_and_rename_from_the_editor() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = editor(None).unwrap();
        ui.invoke_show_books();
        for title in ["one", "two"] {
            ui.set_book_text(title.into());
            ui.invoke_book_action(BookAction::Create);
        }
        ui.invoke_book_action(BookAction::Earlier);
        assert_eq!(ui.get_book_index(), 1);
        ui.set_book_text("أمثلة".into());
        ui.invoke_book_action(BookAction::Rename);
        ui.invoke_book_action(BookAction::Next);
        assert_eq!(ui.get_book_name().as_str(), "one");
        ui.invoke_book_action(BookAction::Previous);
        assert_eq!(ui.get_book_name().as_str(), "أمثلة");
        ui.invoke_book_action(BookAction::Delete);
        assert_eq!(ui.get_book_count(), 2);
        assert_eq!(ui.get_book_index(), 0);
    }
    #[test]
    fn drop_copies_without_moving_the_original() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = editor(None).unwrap();
        ui.invoke_insert(0);
        ui.invoke_show_books();
        let at = ui.get_selection();
        ui.invoke_pointer(
            Gesture::Down,
            at.left + at.w / 2.,
            at.top + at.h / 2.,
            false,
        );
        ui.invoke_pointer(Gesture::Drag, -40., 80., false);
        ui.invoke_drop_selection();
        assert_eq!(ui.get_book_rows().row_count(), 1);
        assert_eq!(ui.get_nodes(), 1);
        assert_eq!(ui.get_selection().left, at.left);
        assert_eq!(ui.get_selection().top, at.top);
        assert!(!ui.invoke_dragging_selection());
    }

    #[test]
    fn scratch_copy_search_insert_and_undo() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = editor(None).unwrap();
        ui.set_rtl(true);
        ui.invoke_insert(0);
        ui.invoke_insert(1);
        ui.invoke_command(Command::SelectAll);
        ui.invoke_show_books();
        ui.set_book_text("قسم المبيعات".into());
        ui.invoke_book_action(BookAction::Add);
        assert_eq!(ui.get_nodes(), 2);
        ui.set_book_query("غير موجود".into());
        ui.invoke_book_action(BookAction::Search);
        assert_eq!(ui.get_book_rows().row_count(), 0);
        ui.set_book_query("مبيعات".into());
        ui.invoke_book_action(BookAction::Search);
        assert_eq!(ui.get_book_rows().row_count(), 1);
        ui.invoke_book_action(BookAction::Insert);
        assert_eq!(ui.get_nodes(), 4);
        ui.invoke_command(Command::Undo);
        assert_eq!(ui.get_nodes(), 2);
    }
}
