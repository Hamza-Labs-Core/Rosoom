// SPDX-License-Identifier: MPL-2.0
use super::*;
use rosoom_core::{
    VisioStencil,
    edit::{new_pool_size, new_table_size},
    panel::{Row, search},
    shapes::{Entry, LIBRARY},
};
use std::collections::HashMap;

pub(super) type SharedShapes = Rc<RefCell<Shelf>>;

struct LoadedStencil {
    stencil: VisioStencil,
    sessions: Vec<DiagramSession>,
    previews: HashMap<(usize, bool), Image>,
}

fn parse_stencil_key(key: &str) -> Option<(usize, usize)> {
    let rest = key.strip_prefix("stencil:")?;
    let (si, mi) = rest.split_once(':')?;
    Some((si.parse().ok()?, mi.parse().ok()?))
}

/// Whether this is a pool, and if its lanes lie one below the other.
fn pool(key: &str) -> Option<bool> {
    match key {
        "pool" => Some(true),
        "poolVertical" => Some(false),
        _ => None,
    }
}

/// The size of what is made of several shapes: a table or a pool.
fn whole_size(key: &str) -> Option<(f32, f32)> {
    match pool(key) {
        Some(down) => Some(new_pool_size(3, down)),
        None => (key == "table").then(|| new_table_size(3)),
    }
}

/// The lines between the lanes in the small picture of a pool.
fn draw_lanes(page: &mut rosoom_core::Page, down: bool) {
    let area = |s: &rosoom_core::Shape| s.path.bounds().width() * s.path.bounds().height();
    let outlines = page.items.iter().filter_map(|item| match item {
        rosoom_core::Item::Shape(s) if s.stroke.is_some() => Some(s),
        _ => None,
    });
    let Some(line) = outlines.max_by(|a, b| area(a).total_cmp(&area(b))).cloned() else {
        return;
    };
    let b = line.path.bounds();
    let mut path = rosoom_core::PathBuilder::new();
    for i in 1..3 {
        let k = i as f32 / 3.;
        if down {
            let y = b.top() + b.height() * k;
            path.move_to(b.left() + b.width() * 0.2, y);
            path.line_to(b.right(), y);
        } else {
            let x = b.left() + b.width() * k;
            path.move_to(x, b.top() + b.height() * 0.25);
            path.line_to(x, b.bottom());
        }
    }
    if let Some(path) = path.finish() {
        page.items
            .push(rosoom_core::Item::Shape(rosoom_core::Shape {
                path,
                fill: None,
                ..line
            }));
    }
}

#[derive(Default)]
pub(super) struct Shelf {
    recent: Vec<&'static Entry>,
    previews: HashMap<(&'static str, bool, bool), Image>,
    stencils: Vec<LoadedStencil>,
}

impl Shelf {
    pub(super) fn load_stencil(&mut self, stencil: VisioStencil, sessions: Vec<DiagramSession>) {
        let entry = LoadedStencil {
            stencil,
            sessions,
            previews: HashMap::new(),
        };
        if let Some(existing) = self
            .stencils
            .iter_mut()
            .find(|s| s.stencil.name == entry.stencil.name)
        {
            *existing = entry;
        } else {
            self.stencils.push(entry);
        }
    }

    fn stencil_preview(&mut self, si: usize, mi: usize, dark: bool) -> Result<Image> {
        let loaded = self.stencils.get_mut(si).context("missing stencil")?;
        if let Some(cached) = loaded.previews.get(&(mi, dark)) {
            return Ok(cached.clone());
        }
        let master = loaded.stencil.masters.get(mi).context("missing master")?;
        let src = &master.page;
        let w = src.width.max(1.);
        let h = src.height.max(1.);
        let scale = (104. / w).min(74. / h);
        let tx = (128. - w * scale) * 0.5;
        let ty = (96. - h * scale) * 0.5;

        let mut thumb = rosoom_core::Page::new(&master.name, 128., 96.);
        if dark {
            for mut plate in rosoom_core::preset("roundRect", Box2::new(6., 4., 116., 88.), &[])? {
                plate.fill = Some(rosoom_core::Fill::Solid([248, 250, 252, 255]));
                plate.stroke = None;
                thumb.items.push(rosoom_core::Item::Shape(plate));
            }
        }
        thumb.items.push(rosoom_core::Item::Group {
            opacity: 1.,
            transform: rosoom_core::Transform::from_row(scale, 0., 0., scale, tx, ty),
            clip: None,
            items: src.items.clone(),
        });

        let output = rosoom_render::render_surface(
            &thumb,
            128,
            96,
            rosoom_core::Transform::identity(),
            &rosoom_render::LocalText,
            &|| false,
            true,
        )?;
        let image = Image::from_rgba8_premultiplied(SharedPixelBuffer::clone_from_slice(
            output.pixmap.data(),
            128,
            96,
        ));
        loaded.previews.insert((mi, dark), image.clone());
        Ok(image)
    }

    fn preview(&mut self, entry: &'static Entry, dark: bool, rtl: bool) -> Result<Image> {
        let rtl = rtl && entry.group == "Mockups";
        let slot = self.previews.entry((entry.key, dark, rtl));
        if let std::collections::hash_map::Entry::Occupied(v) = slot {
            return Ok(v.get().clone());
        }
        let mut page = Row::Shape(entry)
            .preview_for_locale(dark, rtl)?
            .context("missing preview")?;
        if let Some(down) = pool(entry.key) {
            draw_lanes(&mut page, down);
        }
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
        let dark = ui.get_dark();
        let replacing = ui.get_replacing_shape();
        let mut groups = Vec::new();
        let mut tiles = Vec::new();
        let mut y = 0;
        let mut col = 0;

        // 1. Loaded custom Visio stencils (.vssx / .vssm), most recent first, when not replacing an outline.
        if !replacing && !self.stencils.is_empty() {
            let indices: Vec<(usize, String, Vec<usize>)> = self
                .stencils
                .iter()
                .enumerate()
                .rev()
                .filter_map(|(si, loaded)| {
                    let matched = loaded.stencil.matches(query);
                    (!matched.is_empty()).then(|| (si, loaded.stencil.name.clone(), matched))
                })
                .collect();
            for (si, group_title, matched) in indices {
                if col != 0 {
                    y += 86;
                    col = 0;
                }
                groups.push(CloudGroup {
                    label: group_title.into(),
                    top: y,
                    provider: -1,
                    loaded: true,
                });
                y += 34;
                for mi in matched {
                    let art = self.stencil_preview(si, mi, dark)?;
                    let label = self.stencils[si].stencil.masters[mi].name.clone();
                    tiles.push(ShapeTile {
                        key: format!("stencil:{si}:{mi}").into(),
                        label: label.into(),
                        art,
                        top: y,
                        col,
                    });
                    col += 1;
                    if col == 3 {
                        col = 0;
                        y += 86;
                    }
                }
            }
        }

        // 2. Recent + built-in shape library.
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
        for (section, e) in rows {
            if replacing && !rosoom_core::panel::replacement(e) {
                continue;
            }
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
                art: self.preview(e, dark, rtl)?,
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

pub(super) fn wire(ui: &EditorWindow) -> SharedShapes {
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
    let remember_shelf = shelf.clone();
    ui.on_remember_shape(move |key| {
        if let Some(ui) = weak.upgrade()
            && let Some(e) = LIBRARY.iter().find(|e| e.key == key.as_str())
        {
            let mut shelf = remember_shelf.borrow_mut();
            shelf.recent.retain(|r| r.key != e.key);
            shelf.recent.insert(0, e);
            shelf.recent.truncate(6);
            drop(shelf);
            if ui.get_shape_query().trim().is_empty() {
                ui.invoke_search_shapes(Default::default());
            }
        }
    });
    shelf
}

impl Editor {
    pub(super) fn is_1d_stencil_shape(&self, key: &str) -> bool {
        let Some((si, mi)) = parse_stencil_key(key) else {
            return false;
        };
        let shelf = self.shapes.borrow();
        shelf
            .stencils
            .get(si)
            .and_then(|s| s.sessions.get(mi))
            .and_then(|doc| doc.pages().first())
            .is_some_and(|p| p.nodes.is_empty() && !p.edges.is_empty())
    }

    pub(super) fn place_shape(
        &mut self,
        ui: &EditorWindow,
        key: &str,
        at: Option<Point>,
    ) -> Result<()> {
        self.add_shape(ui, key, at)?;
        ui.invoke_remember_shape(key.into());
        Ok(())
    }

    /// The same without a place among the recent ones, which are shown anew.
    pub(super) fn add_shape(
        &mut self,
        ui: &EditorWindow,
        key: &str,
        at: Option<Point>,
    ) -> Result<()> {
        if let Some((si, mi)) = parse_stencil_key(key) {
            let source_page = {
                let shelf = self.shapes.borrow();
                let loaded = shelf.stencils.get(si).context("unknown stencil")?;
                let doc = loaded.sessions.get(mi).context("unknown stencil master")?;
                doc.pages()
                    .first()
                    .cloned()
                    .context("empty stencil master")?
            };
            let target_center = at.unwrap_or_else(|| self.next_bounds().center());
            let source_center = if !source_page.nodes.is_empty() {
                let ids: Vec<u64> = source_page.nodes.iter().map(|n| n.id).collect();
                source_page
                    .selection_bounds(&ids)
                    .map(|b| b.center())
                    .unwrap_or((source_page.width * 0.5, source_page.height * 0.5))
            } else if let Some(edge) = source_page.edges.first() {
                match (edge.from_point, edge.to_point) {
                    (Some((x1, y1)), Some((x2, y2))) => ((x1 + x2) * 0.5, (y1 + y2) * 0.5),
                    _ => (source_page.width * 0.5, source_page.height * 0.5),
                }
            } else {
                (source_page.width * 0.5, source_page.height * 0.5)
            };
            let (dx, dy) = (
                target_center.0 - source_center.0,
                target_center.1 - source_center.1,
            );
            let pasted = self.session.paste_page(
                self.page,
                ui.get_layer() as usize,
                &source_page,
                dx,
                dy,
            )?;
            if !pasted.is_empty() {
                self.cursor = Cursor {
                    nodes: pasted,
                    ..Default::default()
                };
            } else if let Some(last_edge) = self.active().edges.last() {
                self.cursor = Cursor {
                    edge: Some(last_edge.id),
                    ..Default::default()
                };
            }
            tracing::debug!(
                stencil_index = si,
                master_index = mi,
                rtl = ui.get_rtl(),
                "inserted Visio stencil master"
            );
            return Ok(());
        }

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
        } else if let Some((w, h)) = whole_size(key) {
            // It is larger than the place of a shape: keep all of it on the page.
            let page = self.active();
            let fit = |middle: f32, len: f32, page: f32| {
                let half = len / 2. + 20.;
                middle.min(page - half).max(half) - middle
            };
            let (x, y) = b.center();
            b.x += fit(x, w, page.width);
            b.y += fit(y, h, page.height);
        }
        if matches!(
            entry.group,
            "C4" | "Data flow" | "Threat model" | "Integration patterns"
        ) {
            use rosoom_core::edit::Cell;
            let rtl = ui.get_rtl();
            match self.session.insert_architecture(
                self.page,
                ui.get_layer() as usize,
                key,
                b,
                rtl,
            )? {
                Cell::Shape(id) => self.select_new(id),
                Cell::Line(id) => {
                    self.cursor = Cursor {
                        edge: Some(id),
                        ..Default::default()
                    }
                }
            }
            tracing::debug!(shape = entry.key, rtl, "inserted architecture template");
            return Ok(());
        }
        let id = if entry.group == "UML" {
            let rtl = ui.get_rtl();
            let id = self
                .session
                .insert_uml(self.page, ui.get_layer() as usize, key, b, rtl)?;
            tracing::debug!(shape = entry.key, rtl, "inserted UML shape");
            id
        } else if entry.group == "Mockups" {
            let rtl = ui.get_rtl();
            let id = self
                .session
                .insert_mockup(self.page, ui.get_layer() as usize, key, b, rtl)?;
            tracing::debug!(shape = entry.key, rtl, "inserted mockup");
            id
        } else if key == "table" {
            self.place_table(ui, b)?
        } else if let Some(down) = pool(key) {
            self.place_pool(ui, b, down)?
        } else {
            self.session.insert_panel_node(
                self.page,
                ui.get_layer() as usize,
                &Row::Shape(entry),
                b,
                "",
            )?
        };
        if entry.group == "Network" {
            tracing::debug!(
                shape = entry.key,
                rtl = ui.get_rtl(),
                mounted = self.active().rack_unit(id).is_some(),
                "inserted network shape"
            );
        }
        if key == "table" || entry.group == "Chen" {
            tracing::debug!(
                shape = entry.key,
                rtl = ui.get_rtl(),
                "inserted database shape"
            );
        }
        if matches!(
            entry.group,
            "ArchiMate"
                | "SysML"
                | "Value stream"
                | "Floor plan"
                | "Electrical"
                | "Pipes and P&ID"
                | "Fluid power"
        ) {
            tracing::debug!(
                group = entry.group,
                shape = entry.key,
                rtl = ui.get_rtl(),
                on_wall = self.active().wall_host(id).is_some(),
                "inserted specialist shape"
            );
        }
        self.select_new(id);
        Ok(())
    }
}
