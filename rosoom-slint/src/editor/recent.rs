// SPDX-License-Identifier: MPL-2.0
//! History belongs to the editor. Only the open panel requests first-page previews.
use super::{EditorWindow, Image, Model, RecentRow, SharedPixelBuffer, VecModel, read_file};
use maktab_kit::recent::{Shown, Store};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

thread_local! {
    static FOLDER: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

pub(crate) fn persist_in(folder: PathBuf) {
    FOLDER.set(Some(folder));
}

fn isolate(text: &str) -> String {
    let clean = text.replace(
        [
            '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}', '\u{2066}', '\u{2067}',
            '\u{2068}', '\u{2069}', '\n', '\r',
        ],
        "",
    );
    format!("\u{2068}{clean}\u{2069}")
}

fn thumbnail(path: &Path) -> Option<SharedPixelBuffer<slint::Rgba8Pixel>> {
    if !path.is_file() {
        return None;
    }
    let bytes = read_file(path).ok()?;
    let doc = rosoom_core::parse(&bytes).ok()?;
    let page = doc.pages.first()?;
    let pix = rosoom_render::render(page, 144, 88, &rosoom_render::LocalText).ok()?;
    Some(SharedPixelBuffer::clone_from_slice(pix.data(), 144, 88))
}

#[derive(Clone)]
pub(super) struct History {
    pub list: Shown,
    pub pending: Rc<RefCell<Option<PathBuf>>>,
    generation: Arc<AtomicUsize>,
}

impl History {
    fn draw(&self, ui: &EditorWindow) {
        let rows = self
            .list
            .rows()
            .into_iter()
            .map(|entry| RecentRow {
                name: isolate(&entry.name).into(),
                folder: isolate(&entry.folder).into(),
                pinned: entry.pinned,
                preview: Image::default(),
            })
            .collect::<Vec<_>>();
        let paths: Vec<_> = (0..rows.len())
            .filter_map(|i| self.list.path(i as i32))
            .collect();
        ui.set_recent_rows(Rc::new(VecModel::from(rows)).into());
        let generation = self.generation.clone();
        let turn = generation.fetch_add(1, Ordering::Relaxed) + 1;
        if paths.is_empty() {
            return;
        }
        let weak = ui.as_weak();
        let _ = std::thread::Builder::new()
            .name("recent previews".into())
            .spawn(move || {
                for (index, path) in paths.into_iter().enumerate() {
                    if generation.load(Ordering::Relaxed) != turn {
                        break;
                    }
                    let Some(pixels) = thumbnail(&path) else {
                        continue;
                    };
                    let current = generation.clone();
                    if weak
                        .upgrade_in_event_loop(move |w| {
                            if current.load(Ordering::Relaxed) != turn || !w.get_recent_open() {
                                return;
                            }
                            let rows = w.get_recent_rows();
                            if let Some(mut item) = rows.row_data(index) {
                                item.preview = Image::from_rgba8_premultiplied(pixels);
                                rows.set_row_data(index, item);
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });
    }
}

pub(super) fn install(ui: &EditorWindow, input: Option<&Path>) -> History {
    let history = History {
        list: Shown::new(FOLDER.with_borrow(|f| f.clone().map(Store::at))),
        pending: Rc::default(),
        generation: Arc::default(),
    };
    if let Some(file) = input {
        history.list.opened(file);
    }
    let list = history.list.clone();
    ui.on_remember_saved(move |path| list.saved(Path::new(path.as_str())));
    let (weak, h) = (ui.as_weak(), history.clone());
    ui.on_refresh_recent(move || {
        if let Some(w) = weak.upgrade() {
            h.list.refresh();
            h.draw(&w);
        }
    });
    let h = history.clone();
    ui.on_stop_recent(move || {
        h.list.stop();
        h.generation.fetch_add(1, Ordering::Relaxed);
    });
    let (weak, h) = (ui.as_weak(), history.clone());
    ui.on_choose_recent(move |index| {
        let (weak, pending) = (weak.clone(), h.pending.clone());
        h.list.open(index, move |path, found| {
            let Some(w) = weak.upgrade() else { return };
            if !w.get_recent_open() {
                return;
            }
            if found {
                pending.replace(Some(path));
                w.invoke_accept_recent();
            } else {
                w.invoke_missing_recent(index);
            }
        });
    });
    let (weak, h) = (ui.as_weak(), history.clone());
    ui.on_change_recent(move |index, action| {
        let Some(w) = weak.upgrade() else { return };
        h.list.stop();
        let path = h.list.path(index);
        match action {
            0 => h.list.pin(index),
            1 => h.list.remove(index),
            2 => h.list.clear(),
            _ => return,
        }
        h.draw(&w);
        let count = w.get_recent_rows().row_count() as i32;
        let selected = (0..count)
            .find(|&i| h.list.path(i) == path)
            .unwrap_or(index.min(count - 1).max(0));
        w.set_recent_index(selected);
    });
    history
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pins_survive_restart_and_previews_are_read_only() {
        let dir = tempfile::tempdir().unwrap();
        maktab_kit::recent::stand_in_temporary(dir.path().join("temporary"));
        let store = Store::at(dir.path().join("state"));
        let a = dir.path().join("A مخطط.drawio");
        let b = dir.path().join("B.drawio");
        let bytes = br#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" vertex="1" parent="1" style="fillColor=#ff0000;"><mxGeometry x="20" y="20" width="120" height="80" as="geometry"/></mxCell></root></mxGraphModel>"#;
        std::fs::write(&a, bytes).unwrap();
        std::fs::write(&b, bytes).unwrap();
        let list = Shown::new(Some(store.clone()));
        list.opened(&a);
        list.pin(0);
        list.opened(&b);
        list.opened(&b);
        let again = Shown::new(Some(store.clone()));
        assert_eq!(again.rows().len(), 2);
        assert_eq!(again.path(0).as_deref(), Some(a.as_path()));
        assert!(again.rows()[0].pinned);
        assert_eq!(
            isolate(&again.rows()[0].name),
            "\u{2068}A مخطط.drawio\u{2069}"
        );
        let preview = thumbnail(&a).unwrap();
        assert_eq!((preview.width(), preview.height()), (144, 88));
        assert!(preview.as_slice().iter().any(|p| p.r > p.g));
        again.clear();
        assert_eq!(store.read().files.len(), 1);
        again.pin(0);
        assert!(!store.read().files[0].pinned);
        again.clear();
        assert!(store.read().files.is_empty());
        for path in [a, b] {
            assert_eq!(std::fs::read(path).unwrap(), bytes);
        }
        assert!(thumbnail(&dir.path().join("missing")).is_none());
    }
}
