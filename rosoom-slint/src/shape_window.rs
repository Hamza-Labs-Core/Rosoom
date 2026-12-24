// SPDX-License-Identifier: MPL-2.0
use super::*;
use rosoom_core::{
    panel::{Row, search},
    shapes::{Entry, LIBRARY},
};
use std::collections::HashMap;

#[derive(Default)]
struct Shelf {
    recent: Vec<&'static Entry>,
    previews: HashMap<(&'static str, bool), Image>,
}

impl Shelf {
    fn preview(&mut self, entry: &'static Entry, dark: bool) -> Result<Image> {
        let slot = self.previews.entry((entry.key, dark));
        if let std::collections::hash_map::Entry::Occupied(v) = slot {
            return Ok(v.get().clone());
        }
        let page = Row::Shape(entry)
            .preview(dark)?
            .context("missing preview")?;
        let output = rosoom_render::render_surface(
            &page,
            128,
            96,
            rosoom_core::Transform::from_scale(2., 2.),
            &rosoom_render::LocalText,
            &|| false,
            true,
        )?;
        ensure!(!output.partial, "partial preview");
        let image = Image::from_rgba8_premultiplied(SharedPixelBuffer::clone_from_slice(
            output.pixmap.data(),
            128,
            96,
        ));
        Ok(slot.or_insert(image).clone())
    }

    fn show(&mut self, ui: &EditorWindow, query: &str) -> Result<()> {
        let rtl = ui.get_rtl();
        let mut groups = Vec::new();
        let mut tiles = Vec::new();
        let mut rows: Vec<_> = if query.trim().is_empty() {
            self.recent.iter().map(|e| ("Recent", *e)).collect()
        } else {
            vec![]
        };
        rows.extend(
            search(query, None, &[], &[])
                .into_iter()
                .filter_map(|row| match row {
                    Row::Shape(e) => Some((e.group, e)),
                    _ => None,
                }),
        );
        let mut group = "";
        let mut y = 0;
        let mut col = 0;
        for (section, e) in rows {
            if section != group {
                if col != 0 {
                    y += 86;
                    col = 0;
                }
                group = section;
                groups.push(CloudGroup {
                    label: if rtl && group == "Recent" {
                        "المستخدمة مؤخرًا"
                    } else {
                        rosoom_core::panel::group_name(group, rtl)
                    }
                    .into(),
                    top: y,
                    provider: -1,
                    loaded: false,
                });
                y += 34;
            }
            tiles.push(ShapeTile {
                key: e.key.into(),
                label: if rtl { e.ar } else { e.en }.into(),
                art: self.preview(e, ui.get_dark())?,
                top: y,
                col,
            });
            col += 1;
            if col == 3 {
                col = 0;
                y += 86;
            }
        }
        ui.set_shape_height(y + if col == 0 { 0 } else { 86 });
        ui.set_shape_groups(model(groups.into_iter()));
        ui.set_shape_tiles(model(tiles.into_iter()));
        Ok(())
    }
}

pub(super) fn wire(ui: &EditorWindow) {
    let shelf = Rc::new(RefCell::new(Shelf::default()));
    let weak = ui.as_weak();
    let search_shelf = shelf.clone();
    ui.on_search_shapes(move |query| {
        if let Some(ui) = weak.upgrade()
            && search_shelf.borrow_mut().show(&ui, &query).is_err()
        {
            ui.set_error(
                if ui.get_rtl() {
                    "تعذّر عرض الأشكال"
                } else {
                    "Could not load shapes"
                }
                .into(),
            );
        }
    });
    let weak = ui.as_weak();
    ui.on_remember_shape(move |key| {
        if let Some(ui) = weak.upgrade()
            && let Some(e) = LIBRARY.iter().find(|e| e.key == key.as_str())
        {
            let mut shelf = shelf.borrow_mut();
            shelf.recent.retain(|r| r.key != e.key);
            shelf.recent.insert(0, e);
            shelf.recent.truncate(6);
            drop(shelf);
            if ui.get_shape_query().trim().is_empty() {
                ui.invoke_search_shapes(Default::default());
            }
        }
    });
}

impl Editor {
    pub(super) fn place_shape(
        &mut self,
        ui: &EditorWindow,
        key: &str,
        at: Option<Point>,
    ) -> Result<()> {
        let entry = LIBRARY
            .iter()
            .find(|e| e.key == key)
            .context("unknown shape")?;
        let mut b = self.next_bounds();
        if let Some((w, h)) = rosoom_core::panel::size(key) {
            // Keep its proportions on a page too small for it.
            let page = self.active();
            let k = (page.width * 0.3 / w).min(page.height * 0.3 / h).min(1.);
            let (x, y) = b.center();
            b = Box2::new(x - w * k / 2., y - h * k / 2., w * k, h * k);
        }
        if let Some((x, y)) = at {
            b.x = x - b.w / 2.;
            b.y = y - b.h / 2.;
        }
        let id = if key == "table" {
            self.place_table(ui, b)?
        } else {
            self.session.insert_panel_node(
                self.page,
                ui.get_layer() as usize,
                &Row::Shape(entry),
                b,
                "",
            )?
        };
        self.cursor = Cursor {
            nodes: vec![id],
            ..Default::default()
        };
        ui.invoke_remember_shape(key.into());
        Ok(())
    }
}
