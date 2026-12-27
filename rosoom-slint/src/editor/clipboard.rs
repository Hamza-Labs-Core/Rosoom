// SPDX-License-Identifier: MPL-2.0
use super::*;
use arboard::{Clipboard, ImageData};
use rosoom_core::{FILE_TOO_LARGE, MAX_DOCUMENT_BYTES, photo::Photo};

// Keep the native selection owner alive between copy and paste on Linux.
thread_local! {static CLIPBOARD: RefCell<Option<Clipboard>> = const {RefCell::new(None)};}
fn native<T>(op: impl FnOnce(&mut Clipboard) -> Result<T>) -> Result<T> {
    CLIPBOARD.with_borrow_mut(|slot| {
        if slot.is_none() {
            *slot = Some(Clipboard::new()?);
        }
        op(slot.as_mut().unwrap())
    })
}

#[cfg(test)]
thread_local! {static TEST_TEXT:RefCell<Option<String>>=const {RefCell::new(None)};}

pub(super) fn outline() -> Result<String> {
    #[cfg(test)]
    if let Some(text) = TEST_TEXT.with_borrow(|t| t.clone()) {
        return Ok(text);
    }
    native(|c| Ok(c.get_text()?))
}

pub(super) fn copy_text(xml: String) -> Result<()> {
    #[cfg(test)]
    if TEST_TEXT.with_borrow(Option::is_some) {
        TEST_TEXT.set(Some(xml));
        return Ok(());
    }
    native(|c| Ok(c.set_text(xml)?))
}

/// The app name and version, as a problem report needs them.
pub(super) fn copy_version() -> Result<()> {
    copy_text(concat!("Rosoom ", env!("CARGO_PKG_VERSION")).into())
}

/// What is on the clipboard.
enum Copied {
    Drawing(Box<DiagramSession>),
    Text(String),
    Files(Vec<PathBuf>),
    NativeImage,
    Image(ImageData<'static>),
}

pub(super) fn can_paste() -> bool {
    match read_clipboard() {
        Ok(Copied::Drawing(doc)) => doc
            .pages()
            .first()
            .is_some_and(|p| !p.nodes.is_empty() || !p.edges.is_empty()),
        // Reading a large picture takes time, so that waits for Paste.
        Ok(Copied::Files(_) | Copied::Image(_) | Copied::NativeImage | Copied::Text(_)) => true,
        // Paste says why it cannot take this drawing.
        Err(error) => Refusal::of(&error).is_some(),
    }
}

fn read_clipboard() -> Result<Copied> {
    #[cfg(test)]
    if let Some(source) = TEST_TEXT.with_borrow(|text| text.as_deref().map(text_source)) {
        return Ok(Copied::Drawing(Box::new(source?)));
    }
    match clipboard_source()? {
        Copied::Text(s) => Ok(Copied::Drawing(Box::new(text_source(&s)?))),
        item => Ok(item),
    }
}

fn clipboard_source() -> Result<Copied> {
    native(|c| {
        // A copied file may also come with its name as text.
        if let Ok(mut files) = c.get().file_list() {
            files.retain(|f| picture::is_picture(f));
            if !files.is_empty() {
                return Ok(Copied::Files(files));
            }
        }
        match c.get_text() {
            Ok(s) if !s.is_empty() => Ok(Copied::Text(s)),
            _ => Ok(Copied::NativeImage),
        }
    })
}

pub(super) fn picture_paste(
    ui: &EditorWindow,
    state: &Rc<RefCell<Editor>>,
    installing: &Arc<AtomicBool>,
) -> bool {
    // Keep native selection ownership on the window thread. Fetch the bitmap
    // only on the worker, never while constructing the context menu.
    #[cfg(test)]
    if TEST_TEXT.with_borrow(Option::is_some) {
        return false;
    }
    let files = match clipboard_source() {
        Ok(Copied::Files(files)) => files,
        Ok(Copied::NativeImage) => Vec::new(),
        _ => return false,
    };
    picture::start(ui, state, installing, files, None);
    true
}

pub(super) fn bitmap() -> Result<DiagramSession> {
    copied_drawing(Copied::Image(Clipboard::new()?.get_image()?))
}

fn copied_drawing(copied: Copied) -> Result<DiagramSession> {
    match copied {
        Copied::NativeImage | Copied::Files(_) | Copied::Text(_) => bail!("clipboard changed"),
        Copied::Drawing(doc) => Ok(*doc),
        Copied::Image(img) => {
            Photo::from_rgba(img.width as u32, img.height as u32, img.bytes.into_owned())?
                .document()
        }
    }
}

fn text_source(input: &str) -> Result<DiagramSession> {
    ensure!(input.len() <= MAX_DOCUMENT_BYTES, FILE_TOO_LARGE);
    let text = input.trim();
    let decoded;
    let xml = if text.starts_with("%3C") || text.starts_with("%3c") {
        decoded = percent_encoding::percent_decode_str(text).decode_utf8()?;
        decoded.as_ref()
    } else {
        text
    };
    if xml.starts_with("<mxGraphModel") || xml.starts_with("<mxfile") || xml.starts_with("<?xml") {
        return DiagramSession::from_drawio(xml.as_bytes());
    }
    ensure!(
        !text.is_empty() && input.len() <= rosoom_core::edit::MAX_LABEL_BYTES,
        "invalid clipboard text"
    );
    let mut doc = DiagramSession::new_blank(800., 600.)?;
    let lines = input.lines().count().clamp(1, 24);
    doc.add_node(
        0,
        NodeKind::TextBox,
        Box2::new(0., 0., 240., (lines * 24 + 16) as f32),
        input,
    )?;
    Ok(doc)
}

impl Editor {
    pub(super) fn paste_document(&mut self, ui: &EditorWindow, doc: &DiagramSession) -> Result<()> {
        let source = &doc.pages()[0];
        if self.paste_in_part(source)? || self.paste_in_pool(source)? {
            return Ok(());
        }
        let (x, y) = source
            .selection_bounds(&source.nodes.iter().map(|n| n.id).collect::<Vec<_>>())
            .map(|b| (b.x, b.y))
            .or_else(|| source.edges.first()?.from_point)
            .unwrap_or_default();
        let nodes = self.session.paste_page(
            self.page,
            ui.get_layer() as usize,
            source,
            ui.get_paste_x() - x,
            ui.get_paste_y() - y,
        )?;
        self.cursor = Cursor {
            nodes,
            ..Default::default()
        };
        Ok(())
    }

    pub(super) fn transfer(&mut self, ui: &EditorWindow, cmd: Command) -> Result<()> {
        ensure!(self.view.is_none(), "view only");
        let page = self.page;
        let layer = ui.get_layer() as usize;
        let ids = &self.cursor.nodes;
        let edges = self.chosen();
        let nodes = match cmd {
            Command::Copy => return copy_text(self.active().clipboard_xml(ids, edges)?),
            Command::Cut => {
                // The next row is where a cut one can be pasted again.
                let next = if self.in_cell() {
                    ids.first().copied()
                } else if self.is_placed() {
                    self.next_row().or_else(|| self.next_lane())
                } else {
                    None
                };
                self.session.cut_selection(page, ids, edges, copy_text)?;
                self.cursor = Cursor {
                    nodes: next.into_iter().collect(),
                    ..Default::default()
                };
                return Ok(());
            }
            Command::Paste => {
                let doc = copied_drawing(read_clipboard()?)?;
                return self.paste_document(ui, &doc);
            }
            Command::Duplicate => {
                let part = match self.duplicate_row()? {
                    None => self.duplicate_lane()?,
                    row => row,
                };
                if let Some(row) = part {
                    self.cursor = Cursor {
                        nodes: vec![row],
                        ..Default::default()
                    };
                    return Ok(());
                }
                let ids = &self.cursor.nodes;
                let old: std::collections::HashSet<_> =
                    self.active().edges.iter().map(|e| e.id).collect();
                let nodes =
                    self.session
                        .duplicate_selection(page, layer, ids, edges, (20., 20.))?;
                if nodes.is_empty() {
                    // The copies are what comes next, such as moving them.
                    let new: Vec<_> = self.active().edges.iter().map(|e| e.id).collect();
                    self.choose(new.into_iter().filter(|id| !old.contains(id)));
                    return Ok(());
                }
                nodes
            }
            Command::Group => vec![self.session.group_selection(page, ids)?],
            Command::Ungroup => self.session.ungroup_selection(page, ids)?,
            Command::SelectAll
            | Command::SelectLines
            | Command::SelectKind
            | Command::SelectConnected => {
                let (nodes, lines) = match cmd {
                    Command::SelectAll => (self.active().selectable(), Vec::new()),
                    Command::SelectConnected => self.active().connected(ids, &edges),
                    Command::SelectKind if !ids.is_empty() => {
                        (self.active().same_kind(ids[ids.len() - 1]), Vec::new())
                    }
                    Command::SelectKind if edges.is_empty() => return Ok(()),
                    _ => (Vec::new(), self.open_edges()),
                };
                tracing::debug!(
                    ?cmd,
                    shapes = nodes.len(),
                    connectors = lines.len(),
                    "selected diagram items"
                );
                if nodes.is_empty() {
                    self.choose(lines);
                } else {
                    self.cursor = Cursor {
                        nodes,
                        more: lines,
                        ..Default::default()
                    };
                }
                return Ok(());
            }
            Command::StartArrow | Command::EndArrow => {
                return self.show_heads(ui, cmd == Command::StartArrow);
            }
            Command::Cancel => {
                clear_drag(ui);
                // The selection stays when the format painter goes off.
                if self.brush.take().is_some() {
                    return Ok(());
                }
                if !self.give_up() && !self.leave_part() && !self.leave_lane() {
                    self.cursor = Cursor::default();
                }
                return Ok(());
            }
            Command::Fonts => return self.show_fonts(ui),
            Command::Bold | Command::Italic | Command::Underline => {
                return self.letter_command(cmd);
            }
            Command::Bullets | Command::Numbers => {
                return self.list_command(cmd == Command::Numbers);
            }
            Command::Reroute => {
                let count = self.session.reroute_connectors(page)?;
                let text = if ui.get_rtl() {
                    format!("عدد الموصلات التي تغير مسارها {count}")
                } else {
                    format!("Connectors rerouted: {count}")
                };
                ui.set_route_status(text.into());
                return Ok(());
            }
            Command::NextStart | Command::NextEnd => {
                return self.next_attachment(ui, cmd == Command::NextStart);
            }
            Command::Link => return self.link_selection(ui),
            Command::Reverse => return self.session.reverse_edges(page, &edges),
            Command::RouteStraight
            | Command::RouteAngled
            | Command::RouteCurved
            | Command::RouteRounded
            | Command::RouteJumps
            | Command::RouteReset => return self.route_command(cmd),
            Command::Crop | Command::ResetCrop | Command::KeepRatio => {
                return self.picture_command(ui, cmd);
            }
            Command::Lock
            | Command::UnlockAll
            | Command::Hide
            | Command::ShowHidden
            | Command::Fold => return self.state_command(cmd),
            Command::CopyStyle
            | Command::PasteStyle
            | Command::PaintStyle
            | Command::KeepPainting
            | Command::GiveStyle
            | Command::DefaultStyle
            | Command::ResetDefault
            | Command::ClearStyle
            | Command::EditStyle => return self.style_command(ui, cmd),
            Command::Comments => {
                self.open_comments(ui);
                return Ok(());
            }
            Command::EditData => {
                self.open_data(ui);
                return Ok(());
            }
            Command::CopyData => {
                self.copy_data();
                return Ok(());
            }
            Command::PasteData => return self.paste_data(ui),
            Command::RenamePage => return self.session.rename_page(page, &ui.get_page_draft()),
            Command::CopyPage => {
                let suffix = if self.rtl { " (نسخة)" } else { " (copy)" };
                let mut name = self.active().name.clone();
                while name.len() + suffix.len() > 128 {
                    name.pop();
                }
                name.push_str(suffix);
                self.page = self.session.copy_page(page, &name)?;
                self.cursor = Cursor::default();
                return Ok(());
            }
            Command::PageUp | Command::PageDown => {
                let to = if cmd == Command::PageUp {
                    page.checked_sub(1).context("first page")?
                } else {
                    page + 1
                };
                self.session.move_page(page, to)?;
                self.page = to;
                return Ok(());
            }
            Command::ReplaceOne | Command::ReplaceAll => {
                return self.replace_found(ui, cmd == Command::ReplaceAll);
            }
            Command::Find => {
                self.open_find(ui);
                return Ok(());
            }
            _ => return self.command(cmd),
        };
        self.cursor = Cursor {
            nodes,
            ..Default::default()
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arabic_outline_copies_folded_ideas() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = editor(None).unwrap();
        ui.set_rtl(true);
        TEST_TEXT.set(Some("كتاب\n  فصل\n    صفحة".into()));
        ui.invoke_mind(Idea::Paste);
        assert_eq!(ui.get_nodes(), 3);
        ui.invoke_mind(Idea::Fold);
        assert!(ui.get_selection_text().contains("مطوي"));
        ui.invoke_mind(Idea::Copy);
        assert_eq!(TEST_TEXT.take().unwrap(), "كتاب\n\tفصل\n\t\tصفحة");
    }

    #[test]
    fn paste_back_into_an_emptied_pool_three_levels_deep() {
        i_slint_backend_testing::init_no_event_loop();
        TEST_TEXT.set(Some(String::new()));
        let ui = editor(None).unwrap();
        let stack = "childLayout=stackLayout;horizontalStack=0;container=1;";
        let mut xml =
            String::from(r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>"#);
        for (id, parent, style, h) in [
            ("outer", "1", stack, 216),
            ("middle", "outer", stack, 184),
            ("inner", "middle", stack, 152),
            ("lane", "inner", "horizontal=0;flipH=1;", 120),
        ] {
            xml.push_str(&format!(r#"<mxCell id="{id}" value="{id}" parent="{parent}" vertex="1" style="swimlane;startSize=32;{style}"><mxGeometry y="32" width="640" height="{h}" as="geometry"/></mxCell>"#));
        }
        xml.push_str("</root></mxGraphModel>");
        let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let mut e = Editor::new(session, None, None, None);
        e.rtl = true;
        let lane = e
            .active()
            .nodes
            .iter()
            .find(|n| n.label == "lane")
            .unwrap()
            .id;
        let inner = e.shape(lane).unwrap().group_id.unwrap();
        e.cursor.nodes = vec![lane];
        e.transfer(&ui, Command::Copy).unwrap();
        assert!(e.lane_command(Command::RowRemove).unwrap());
        assert_eq!(e.cursor.nodes, [inner]);
        let empty = e.active().clone();
        e.transfer(&ui, Command::Paste).unwrap();
        let made = e.cursor.nodes[0];
        assert_eq!(e.active().pool_lanes(inner), [made]);
        assert_eq!(e.shape(made).unwrap().label, "lane");
        let filled = e.active().clone();
        e.command(Command::Undo).unwrap();
        assert_eq!(e.cursor.nodes, [inner]);
        assert_eq!(*e.active(), empty);
        e.command(Command::Redo).unwrap();
        assert_eq!(e.cursor.nodes, [made]);
        assert_eq!(*e.active(), filled);
    }

    #[test]
    fn cut_paste_and_undo_between_windows_offline() {
        i_slint_backend_testing::init_no_event_loop();
        TEST_TEXT.set(Some(String::new()));
        let a = editor(None).unwrap();
        let b = editor(None).unwrap();
        a.invoke_insert(0);
        a.invoke_insert(1);
        a.invoke_command(Command::SelectAll);
        a.invoke_command(Command::Cut);
        assert_eq!(a.get_nodes(), 0);
        a.invoke_command(Command::Undo);
        assert_eq!(a.get_nodes(), 2);
        b.set_paste_x(37.);
        b.set_paste_y(68.);
        b.invoke_command(Command::Paste);
        assert_eq!(b.get_nodes(), 2);
        use slint::Model;
        assert_eq!(
            b.get_boxes().iter().map(|v| v.left).reduce(f32::min),
            Some(37.)
        );
        b.invoke_command(Command::Undo);
        assert_eq!(b.get_nodes(), 0);
    }
    fn cell(style: &str, more: &str) -> String {
        format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="g" value="Team" style="{style}" vertex="1" parent="1"><mxGeometry x="50" y="60" width="200" height="90" as="geometry"/></mxCell><mxCell id="a" value="A" style="html=0;" vertex="1" parent="g"><mxGeometry x="20" y="40" width="60" height="30" as="geometry"/></mxCell>{more}</root></mxGraphModel>"#
        )
    }
    #[test]
    fn a_group_with_a_label_is_pasted_from_draw_io() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = editor(None).unwrap();
        for (style, text) in [("group;", false), ("group;rotation=90;", true)] {
            let xml = cell(style, "");
            // draw.io writes it with percent signs.
            let xml = if text {
                percent_encoding::utf8_percent_encode(&xml, percent_encoding::NON_ALPHANUMERIC)
                    .to_string()
            } else {
                xml
            };
            TEST_TEXT.set(Some(xml));
            assert!(ui.invoke_can_paste());
            ui.invoke_command(Command::Paste);
            assert_eq!(ui.get_error(), "");
            assert_eq!(ui.get_nodes(), 2);
            let group = ui.get_selection();
            assert_eq!((group.kind, group.label.as_str()), (7, "Team"));
            assert!(group.letters);
            ui.invoke_command(Command::Undo);
            assert_eq!(ui.get_nodes(), 0);
        }
    }
    #[test]
    fn a_drawing_that_cannot_be_pasted_says_why() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = editor(None).unwrap();
        let far = r#"<mxCell id="far" vertex="1" parent="1"><mxGeometry x="900000" y="0" width="60" height="30" as="geometry"/></mxCell>"#;
        TEST_TEXT.set(Some(cell("group;", far)));
        for (rtl, start) in [(false, "Could not paste. "), (true, "تعذّر اللصق. ")] {
            ui.set_rtl(rtl);
            assert!(ui.invoke_can_paste());
            ui.invoke_command(Command::Paste);
            let why = Refusal::Far.reason(rtl);
            assert_eq!(ui.get_error(), format!("{start}{why}"));
            assert_eq!(ui.get_nodes(), 0);
        }
    }
    #[test]
    fn a_style_leaves_the_clipboard_alone() {
        i_slint_backend_testing::init_no_event_loop();
        TEST_TEXT.set(Some("Clipboard text".into()));
        let ui = editor(None).unwrap();
        ui.invoke_insert(0);
        for cmd in [
            Command::CopyStyle,
            Command::PasteStyle,
            Command::PaintStyle,
            Command::KeepPainting,
            Command::GiveStyle,
            Command::Cancel,
        ] {
            ui.invoke_command(cmd);
            assert_eq!(ui.get_error(), "", "{cmd:?}");
        }
        let text = TEST_TEXT.with_borrow(Clone::clone);
        assert_eq!(text.as_deref(), Some("Clipboard text"));
    }
    #[test]
    fn a_cut_row_is_pasted_in_its_table() {
        i_slint_backend_testing::init_no_event_loop();
        TEST_TEXT.set(Some(String::new()));
        let ui = editor(None).unwrap();
        ui.invoke_place_shape("table".into(), false, 0., 0.);
        let shapes = ui.get_nodes();
        // Into the table: its first row.
        ui.invoke_navigate(Nav::Accept, false, false);
        assert_eq!(ui.get_selection().table, 2);
        ui.invoke_command(Command::Cut);
        assert_eq!((ui.get_nodes(), ui.get_selection().table), (shapes - 4, 2));
        for _ in 0..2 {
            ui.invoke_command(Command::Paste);
            assert_eq!(ui.get_error(), "");
            assert_eq!(ui.get_selection().table, 2);
        }
        assert_eq!(ui.get_nodes(), shapes + 4);
        assert!(ui.get_selection_text().contains("PK"));
        for _ in 0..3 {
            ui.invoke_command(Command::Undo);
        }
        assert_eq!(ui.get_nodes(), shapes);
    }
    #[test]
    fn about_copies_the_name_and_version() {
        i_slint_backend_testing::init_no_event_loop();
        TEST_TEXT.set(Some(String::new()));
        let ui = editor(None).unwrap();
        assert_eq!(ui.get_app_version(), env!("CARGO_PKG_VERSION"));
        assert!(ui.invoke_copy_version());
        assert_eq!(
            TEST_TEXT.with_borrow(Clone::clone),
            Some(format!("Rosoom {}", ui.get_app_version()))
        );
        assert!(!ui.get_dirty() && ui.get_error().is_empty());
    }
    #[test]
    fn a_view_only_drawing_leaves_the_clipboard_alone() {
        i_slint_backend_testing::init_no_event_loop();
        let text = "Clipboard text";
        TEST_TEXT.set(Some(text.into()));
        assert!(editor(None).unwrap().invoke_can_paste());
        let path = std::env::temp_dir().join(format!("rosoom-clip-{}.svg", std::process::id()));
        std::fs::write(
            &path,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="90" height="60"><rect width="40" height="30" fill="#123456"/></svg>"##,
        )
        .unwrap();
        let ui = editor(Some(&path)).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(ui.get_view_only());
        assert!(!ui.invoke_can_paste());
        for cmd in [
            Command::SelectAll,
            Command::Copy,
            Command::Cut,
            Command::Paste,
            Command::Duplicate,
            Command::Group,
            Command::Ungroup,
        ] {
            ui.invoke_command(cmd);
        }
        assert_eq!(TEST_TEXT.with_borrow(Clone::clone).as_deref(), Some(text));
        assert!(!ui.get_dirty() && ui.get_error().is_empty());
        assert_eq!(ui.get_nodes(), 0);
    }
    #[test]
    fn paste_raw_uri_text_and_picture_offline() {
        let raw = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" parent="1" vertex="1" value="طلب"><mxGeometry width="100" height="40" as="geometry"/></mxCell></root></mxGraphModel>"#;
        let uri = percent_encoding::utf8_percent_encode(raw, percent_encoding::NON_ALPHANUMERIC)
            .to_string();
        for s in [raw, &uri] {
            assert_eq!(text_source(s).unwrap().pages()[0].nodes[0].label, "طلب");
        }
        assert_eq!(
            text_source("الطلب").unwrap().pages()[0].nodes[0].kind,
            NodeKind::TextBox
        );
        let image = copied_drawing(Copied::Image(ImageData {
            width: 8,
            height: 8,
            bytes: vec![255; 256].into(),
        }))
        .unwrap();
        let saved = write::write_drawio(&image).unwrap();
        assert!(saved.contains("data:image/png,"));
        assert_eq!(
            DiagramSession::from_drawio(saved.as_bytes())
                .unwrap()
                .pages()[0]
                .nodes
                .len(),
            1
        );
    }
}
