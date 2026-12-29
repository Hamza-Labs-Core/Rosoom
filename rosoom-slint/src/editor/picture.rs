// SPDX-License-Identifier: MPL-2.0
//! Pictures: put in from files, cropped on the drawing, resized evenly.
use super::*;
use rosoom_core::{
    FILE_TOO_LARGE,
    photo::{MAX_PICTURE_BYTES, PICTURE_TYPES, Photo, TOO_LARGE, UNREADABLE_SVG},
};
use std::io::Read;

/// The least that is left of a picture, in units of the page.
const SMALLEST: f32 = 8.;
/// How far apart pictures that come in together are.
const STEP: f32 = 24.;

/// A picture being cropped. Nothing is in the drawing until that is done.
#[derive(Clone, Copy)]
pub(super) struct Cropping {
    id: u64,
    /// Where all of the picture would be, upright.
    whole: Box2,
    part: Box2,
    held: Option<Drag>,
}

/// The part of `whole` that is left when the pointer is at `p`.
fn cropped(held: &Drag, whole: Box2, p: Point) -> Box2 {
    let b = held.bounds;
    let (dx, dy) = (p.0 - held.origin.0, p.1 - held.origin.1);
    let (hx, hy) = held.handle;
    if (hx, hy) == (0., 0.) {
        return Box2::new(
            (b.x + dx).min(whole.x + whole.w - b.w).max(whole.x),
            (b.y + dy).min(whole.y + whole.h - b.h).max(whole.y),
            b.w,
            b.h,
        );
    }
    // One axis: where it starts and how long it is.
    let axis = |h: f32, at: f32, len: f32, d: f32, from: f32, all: f32| {
        let end = at + len;
        let least = SMALLEST.min(len);
        if h < 0. {
            let at = (at + d).max(from).min(end - least);
            (at, end - at)
        } else if h > 0. {
            (at, (end + d).min(from + all).max(at + least) - at)
        } else {
            (at, len)
        }
    };
    let (mut x, mut w) = axis(hx, b.x, b.w, dx, whole.x, whole.w);
    let (mut y, mut h) = axis(hy, b.y, b.h, dy, whole.y, whole.h);
    if held.even && hx != 0. && hy != 0. && b.w > 0. && b.h > 0. {
        let room = |h: f32, at: f32, len: f32, from: f32, all: f32| {
            if h < 0. {
                at + len - from
            } else {
                from + all - at
            }
        };
        let scale = (w / b.w)
            .max(h / b.h)
            .min(room(hx, b.x, b.w, whole.x, whole.w) / b.w)
            .min(room(hy, b.y, b.h, whole.y, whole.h) / b.h);
        (w, h) = (b.w * scale, b.h * scale);
        if hx < 0. {
            x = b.x + b.w - w;
        }
        if hy < 0. {
            y = b.y + b.h - h;
        }
    }
    Box2::new(x, y, w, h)
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

pub(super) fn is_picture(path: &Path) -> bool {
    PICTURE_TYPES.contains(&extension(path).as_str())
}

pub(super) fn read_picture(path: &Path) -> Result<Photo> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_PICTURE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    Photo::read(&bytes, &paint)
}

/// An SVG file with parts that diagrams cannot hold becomes a sharp picture.
pub(super) fn paint(tree: &rosoom_core::usvg::Tree, w: u32, h: u32) -> Option<Vec<u8>> {
    use resvg::tiny_skia::{Pixmap, Transform};
    let mut map = Pixmap::new(w, h)?;
    let size = tree.size();
    let scale = Transform::from_scale(w as f32 / size.width(), h as f32 / size.height());
    resvg::render(tree, scale, &mut map.as_mut());
    Some(map.take_demultiplied())
}

/// Why a picture was not inserted, for the person who chose it.
fn picture_error(error: &anyhow::Error, path: &Path, rtl: bool) -> String {
    // Isolate the name so its own direction cannot reorder the sentence.
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if error.to_string() == UNREADABLE_SVG {
        return if rtl {
            format!(
                "لا يمكن قراءة بعض أجزاء «\u{2068}{name}\u{2069}»، مثل نص صفحات الويب أو الصور المحفوظة خارج الملف. احفظها بصيغة PNG ثم أدرجها."
            )
        } else {
            format!(
                "“\u{2068}{name}\u{2069}” has parts that cannot be read, such as text of a web page or pictures outside the file. Save it as PNG and insert that."
            )
        };
    }
    match (error.to_string() == TOO_LARGE, rtl) {
        (true, true) => format!("الصورة «\u{2068}{name}\u{2069}» كبيرة جدًا. اختر صورة أصغر."),
        (true, false) => {
            format!("“\u{2068}{name}\u{2069}” is too large. Choose a smaller picture.")
        }
        (false, true) => format!(
            "تعذّر إدراج «\u{2068}{name}\u{2069}». اختر صورة بصيغة PNG أو JPEG أو GIF أو WebP أو BMP أو SVG."
        ),
        (false, false) => format!(
            "Could not insert “\u{2068}{name}\u{2069}”. Choose a PNG, JPEG, GIF, WebP, BMP or SVG picture."
        ),
    }
}

impl Editor {
    /// Put these pictures around a point, as one step to undo.
    fn place_photos(&mut self, layer: usize, doc: &DiagramSession, at: Point) -> Result<()> {
        let source = &doc.pages()[0];
        let ids: Vec<_> = source.nodes.iter().map(|n| n.id).collect();
        let (x, y) = source
            .selection_bounds(&ids)
            .context("no picture")?
            .center();
        let nodes = self
            .session
            .paste_page(self.page, layer, source, at.0 - x, at.1 - y)?;
        self.cursor = Cursor {
            nodes,
            ..Default::default()
        };
        Ok(())
    }

    /// What the panel shows for a picture and for even resizing.
    pub(super) fn picture_selection(&self, s: &mut Selection) {
        let selected: std::collections::HashSet<_> = self.cursor.nodes.iter().copied().collect();
        let mut nodes = self
            .active()
            .nodes
            .iter()
            .filter(|n| selected.contains(&n.id) && !n.group)
            .peekable();
        s.keeps_ratio = nodes.peek().is_some() && nodes.all(DiagramNode::keeps_ratio);
        if let [id] = self.cursor.nodes[..]
            && let Some((whole, part)) = self.active().crop_boxes(id)
        {
            s.picture = true;
            s.cropped = (whole.w - part.w).abs() > 0.01 || (whole.h - part.h).abs() > 0.01;
        }
        if let Some(crop) = &self.cursor.crop {
            (s.left, s.top) = (crop.part.x, crop.part.y);
            (s.w, s.h) = (crop.part.w, crop.part.h);
        }
    }

    /// Commands for pictures and proportions.
    pub(super) fn picture_command(&mut self, ui: &EditorWindow, cmd: Command) -> Result<()> {
        if cmd == Command::KeepRatio {
            let mut s = Selection::default();
            self.picture_selection(&mut s);
            return self
                .session
                .keep_ratio(self.page, &self.cursor.nodes, !s.keeps_ratio)
                .map(|_| ());
        }
        let [id] = self.cursor.nodes[..] else {
            bail!("select one picture");
        };
        let (whole, part) = self.active().crop_boxes(id).context("select a picture")?;
        if cmd == Command::ResetCrop {
            return self.session.crop_picture(self.page, id, whole).map(|_| ());
        }
        let art = self.whole_art(ui, id, whole)?;
        ui.set_crop_art(art);
        // It is one tool or the other.
        self.brush = None;
        self.cursor = Cursor {
            nodes: vec![id],
            crop: Some(Cropping {
                id,
                whole,
                part,
                held: None,
            }),
            ..Default::default()
        };
        Ok(())
    }

    fn whole_art(&self, ui: &EditorWindow, id: u64, whole: Box2) -> Result<Image> {
        let page = self.active().whole_picture(id).context("not a picture")?;
        let scale = ui
            .get_raster_scale()
            .min(2048. / whole.w.max(whole.h).max(1.));
        let width = ((whole.w * scale).ceil() as u32).max(1);
        let height = ((whole.h * scale).ceil() as u32).max(1);
        let frame = rosoom_render::render_surface(
            &page,
            width,
            height,
            rosoom_core::Transform::from_row(
                width as f32 / whole.w,
                0.,
                0.,
                height as f32 / whole.h,
                0.,
                0.,
            ),
            &rosoom_render::LocalText,
            &|| false,
            true,
        )?;
        Ok(Image::from_rgba8_premultiplied(
            SharedPixelBuffer::clone_from_slice(frame.pixmap.data(), width, height),
        ))
    }

    /// Put the crop into the drawing.
    pub(super) fn finish_crop(&mut self) -> Result<()> {
        match self.cursor.crop.take() {
            Some(crop) => self
                .session
                .crop_picture(self.page, crop.id, crop.part)
                .map(|_| ()),
            None => Ok(()),
        }
    }

    /// The crop changes the picture when it is put into the drawing.
    pub(super) fn crop_is_new(&self) -> bool {
        self.cursor.crop.is_some_and(|crop| {
            self.active()
                .crop_boxes(crop.id)
                .is_some_and(|(_, part)| part != crop.part)
        })
    }

    /// The picture and its new part, for what tells one crop from another.
    pub(super) fn crop_state(&self) -> Option<(u64, [u32; 4])> {
        let crop = self.cursor.crop.filter(|_| self.crop_is_new())?;
        let part = crop.part;
        Some((crop.id, [part.x, part.y, part.w, part.h].map(f32::to_bits)))
    }

    /// Show the picture being cropped, or nothing.
    pub(super) fn show_crop(&mut self, ui: &EditorWindow) {
        if let Some(crop) = &self.cursor.crop
            && (self.cursor.nodes[..] != [crop.id] || self.active().crop_boxes(crop.id).is_none())
        {
            self.cursor.crop = None;
        }
        let Some(crop) = &self.cursor.crop else {
            if ui.get_crop_whole().w > 0. {
                ui.set_crop_whole(Default::default());
                ui.set_crop_part(Default::default());
                ui.set_crop_art(Default::default());
            }
            return;
        };
        ui.set_crop_whole(box_view(crop.whole, 0.));
        ui.set_crop_part(box_view(crop.part, 0.));
    }

    fn crop_moved(&mut self, ui: &EditorWindow) {
        self.show_crop(ui);
        let mut selection = ui.get_selection();
        self.picture_selection(&mut selection);
        ui.set_selection(selection);
        ui.set_selection_text(self.describe(ui.get_rtl()).into());
    }

    fn grab(crop: &Cropping, p: Point, tolerance: f32) -> Option<Drag> {
        let drag = Drag::on(crop.part, 0., p, tolerance);
        let inside = |b: Box2| b.contains(p.0, p.1);
        (drag.handle != (0., 0.) || inside(crop.part)).then_some(drag)
    }

    /// The pointer while a picture is cropped. False when it is not, or when a
    /// press beside the picture ends it.
    pub(super) fn crop_pointer(
        &mut self,
        ui: &EditorWindow,
        phase: Gesture,
        p: Point,
        shift: bool,
    ) -> bool {
        let tolerance = 8. / ui.get_scale().max(0.05);
        let Some(crop) = &mut self.cursor.crop else {
            return false;
        };
        match phase {
            Gesture::Down => {
                crop.held = Self::grab(crop, p, tolerance);
                if crop.held.is_none() {
                    // The hidden part belongs to the picture too.
                    return crop.whole.contains(p.0, p.1);
                }
                if let Some(held) = &mut crop.held {
                    held.even = shift;
                }
            }
            Gesture::Drag | Gesture::Up => {
                if let Some(held) = &crop.held {
                    crop.part = cropped(held, crop.whole, p);
                    if phase == Gesture::Up {
                        crop.held = None;
                    }
                    self.crop_moved(ui);
                }
            }
            Gesture::Cancel => {
                if let Some(held) = crop.held.take() {
                    crop.part = held.bounds;
                    self.crop_moved(ui);
                }
            }
            Gesture::Double | Gesture::Hover | Gesture::Leave => {}
        }
        true
    }

    /// The pointer's shape while cropping, as [`Marks::pointer`].
    pub(super) fn crop_shape(&self, scale: f32) -> Option<i32> {
        let crop = self.cursor.crop.as_ref()?;
        let held = crop
            .held
            .or_else(|| Self::grab(crop, self.at?, 8. / scale.max(0.05)));
        Some(match held.map(|d| d.handle) {
            None => 0,
            Some((0., 0.)) => 2,
            Some((_, 0.)) => 5,
            Some((0., _)) => 4,
            Some((x, y)) if x == y => 6,
            Some(_) => 7,
        })
    }

    /// A key while a picture is cropped: arrows move the part, with Shift they
    /// change its size. None when nothing is cropped.
    pub(super) fn crop_key(&mut self, ui: &EditorWindow, key: Nav, large: bool) -> Option<bool> {
        let crop = self.cursor.crop.as_mut()?;
        let (dx, dy) = match key {
            Nav::Left => (-1., 0.),
            Nav::Right => (1., 0.),
            Nav::Up => (0., -1.),
            Nav::Down => (0., 1.),
            _ => return Some(false),
        };
        let step = (crop.whole.w.max(crop.whole.h) / 100.).max(1.);
        let mut held = Drag::on(crop.part, 0., (0., 0.), 0.);
        held.origin = (0., 0.);
        // With Shift the right or the lower side moves.
        held.handle = if !large {
            (0., 0.)
        } else if dx != 0. {
            (1., 0.)
        } else {
            (0., 1.)
        };
        crop.part = cropped(&held, crop.whole, (dx * step, dy * step));
        self.crop_moved(ui);
        Some(true)
    }

    /// The crop for a screen reader.
    pub(super) fn describe_crop(&self, rtl: bool) -> Option<String> {
        let crop = self.cursor.crop.as_ref()?;
        let percent = |part: f32, all: f32| (part / all * 100.).round();
        let (w, h) = (
            percent(crop.part.w, crop.whole.w),
            percent(crop.part.h, crop.whole.h),
        );
        Some(if rtl {
            format!(
                "قص الصورة: يبقى {w}% من العرض و{h}% من الارتفاع. الأسهم تحرّك الجزء، ومع Shift تغيّر حجمه. Enter للتطبيق وEsc للإلغاء."
            )
        } else {
            format!(
                "Cropping: {w}% of the width and {h}% of the height stay. Arrows move the part, with Shift they change its size. Enter applies, Escape cancels."
            )
        })
    }
}

type Prepared = (Result<DiagramSession>, Option<String>);

fn prepare(files: Vec<PathBuf>, rtl: bool, cancel: &AtomicBool) -> Prepared {
    let _span = tracing::info_span!("picture_import", count = files.len()).entered();
    if files.is_empty() {
        return (clipboard::bitmap(), None);
    }
    let mut batch: Option<DiagramSession> = None;
    let mut count = 0;
    let mut failed = None;
    for path in files {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        match read_picture(&path) {
            Ok(photo) => {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let next = match photo.document() {
                    Ok(next) => next,
                    Err(error) => return (Err(error), None),
                };
                if let Some(doc) = &mut batch {
                    let by = STEP * count as f32;
                    if let Err(error) = doc.paste_page(0, 0, &next.pages()[0], by, by) {
                        return (Err(error), None);
                    }
                } else {
                    batch = Some(next);
                }
                count += 1;
            }
            Err(error) => {
                tracing::warn!(%error,"picture refused");
                failed.get_or_insert_with(|| picture_error(&error, &path, rtl));
            }
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return (Err(anyhow::anyhow!("cancelled")), None);
    }
    tracing::debug!(count, refused = failed.is_some(), "picture batch prepared");
    (batch.context("no picture"), failed)
}

pub(super) fn start(
    ui: &EditorWindow,
    state: &Rc<RefCell<Editor>>,
    installing: &Arc<AtomicBool>,
    files: Vec<PathBuf>,
    at: Option<Point>,
) {
    let rtl = ui.get_rtl();
    let page = state.borrow().page;
    let revision = state.borrow().session.revision();
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = std::sync::mpsc::channel();
    let stop = cancel.clone();
    let worker = std::thread::Builder::new()
        .name("picture-import".into())
        .spawn(move || {
            let result = prepare(files, rtl, &stop);
            if !stop.load(Ordering::Relaxed) {
                let _ = tx.send(result);
            }
        });
    if let Err(error) = worker {
        tracing::warn!(%error,"picture worker unavailable");
        ui.set_error(
            if rtl {
                "تعذّر إدراج الصور."
            } else {
                "Could not import pictures."
            }
            .into(),
        );
        return;
    }
    ui.set_error(Default::default());
    ui.set_importing(true);
    ui.invoke_focus_editor();
    let weak = ui.as_weak();
    let stop = cancel.clone();
    let timer = Rc::new(slint::Timer::default());
    let active = timer.clone();
    ui.on_cancel_import(move || {
        active.stop();
        stop.store(true, Ordering::Relaxed);
        if let Some(w) = weak.upgrade() {
            w.set_importing(false);
        }
        tracing::debug!("picture import cancelled");
    });
    let weak = ui.as_weak();
    let editor = Rc::downgrade(state);
    let guard = installing.clone();
    let tick = Rc::downgrade(&timer);
    timer.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_millis(16),
        move || {
            let Some(tick) = tick.upgrade() else {
                return;
            };
            if cancel.load(Ordering::Relaxed) || weak.upgrade().is_none() {
                cancel.store(true, Ordering::Relaxed);
                tick.stop();
                return;
            }
            let ready = match rx.try_recv() {
                Ok(done) => done,
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(error) => (Err(error.into()), None),
            };
            tick.stop();
            let Some(w) = weak.upgrade() else {
                return;
            };
            w.set_importing(false);
            if let Some(state) = editor.upgrade()
                && !is_frozen(&guard, &w)
                && !w.get_confirm_close()
                && state.borrow().page == page
                && state.borrow().session.revision() == revision
            {
                commit(&w, &state, ready, at);
            }
        },
    );
}

fn commit(
    ui: &EditorWindow,
    state: &RefCell<Editor>,
    (doc, mut failed): Prepared,
    at: Option<Point>,
) {
    let rtl = ui.get_rtl();
    let mut s = state.borrow_mut();
    let s = &mut *s;
    ui.set_error(Default::default());
    if doc.is_ok() || failed.is_none() {
        let layer = ui.get_layer() as usize;
        let before = (s.session.clone(), s.cursor.clone());
        let placed = doc
            .and_then(|doc| {
                s.flush()?;
                if let Some(at) = at {
                    s.place_photos(layer, &doc, at)
                } else {
                    s.paste_document(ui, &doc)
                }
            })
            .and_then(|()| s.sync(ui));
        if let Err(error) = placed {
            tracing::warn!(error = format!("{error:#}"), "could not insert a picture");
            (s.session, s.cursor) = before;
            let _ = s.sync(ui);
            failed.get_or_insert_with(|| {
                (if error.to_string() == FILE_TOO_LARGE {
                    if rtl {
                        "سيتجاوز حجم الرسم 80 MB مع هذه الصورة. اختر صورة أصغر."
                    } else {
                        "With this picture the drawing would be larger than 80 MB. Choose a smaller picture."
                    }
                } else if rtl {
                    "تعذّر إدراج الصورة. تأكد من أن الطبقة ظاهرة وغير مقفلة."
                } else {
                    "Could not insert the picture. Check that the layer is shown and unlocked."
                })
                .into()
            });
        }
    }
    if let Some(message) = failed {
        ui.set_error(message.into());
    }
}

/// Nothing is in front of the drawing, and no update closes it.
fn takes_files(ui: &EditorWindow, installing: &AtomicBool) -> bool {
    !is_update_installing(installing, ui) && ui.invoke_takes_files()
}

pub(super) fn wire(ui: &EditorWindow, state: &Rc<RefCell<Editor>>, installing: &Arc<AtomicBool>) {
    let weak = ui.as_weak();
    let (editor, frozen) = (state.clone(), installing.clone());
    ui.on_pick_picture(move || {
        let Some(w) = weak.upgrade() else { return };
        if is_frozen(&frozen, &w) {
            return;
        }
        let folder = editor.borrow().current_file.clone();
        let mut dialog = rfd::FileDialog::new()
            .set_parent(&w.window().window_handle())
            .add_filter(
                if w.get_rtl() {
                    "الصور"
                } else {
                    "Pictures"
                },
                PICTURE_TYPES,
            );
        if let Some(folder) = folder.as_deref().and_then(Path::parent) {
            dialog = dialog.set_directory(folder);
        }
        w.set_picking(true);
        if w.get_paper_open() {
            let file = dialog.pick_file();
            w.set_picking(false);
            if let Some(file) = file
                && w.get_paper_open()
                && !is_frozen(&frozen, &w)
            {
                let mut draft = w.get_paper_draft();
                draft.path = file.to_string_lossy().as_ref().into();
                w.set_paper_draft(draft);
            }
            return;
        }
        let picked = dialog.pick_files();
        w.set_picking(false);
        // The answer may come after an update asked its question or took over.
        if let Some(files) = picked
            && takes_files(&w, &frozen)
            && !w.get_view_only()
        {
            let at = w.invoke_view_centre();
            start(&w, &editor, &frozen, files, Some((at.x, at.y)));
        }
    });
    let weak = ui.as_weak();
    let (editor, frozen) = (state.clone(), installing.clone());
    ui.on_drop_files(move |files, x, y| {
        let Some(w) = weak.upgrade() else { return };
        if !takes_files(&w, &frozen) {
            return;
        }
        let files: Vec<PathBuf> = files.iter().map(|f| f.as_str().into()).collect();
        let pictures: Vec<_> = files.iter().filter(|f| is_picture(f)).cloned().collect();
        if !w.get_view_only() && !pictures.is_empty() {
            let at = w.invoke_page_place(x, y);
            start(&w, &editor, &frozen, pictures, Some((at.x, at.y)));
            w.invoke_focus_editor();
        } else if let Some(file) = files
            .iter()
            .find(|f| OPEN_TYPES.contains(&extension(f).as_str()))
        {
            w.invoke_open_dropped(file.to_string_lossy().as_ref().into());
        } else if let Some(file) = files.first() {
            let error = anyhow::anyhow!("not a picture");
            w.set_error(
                if w.get_view_only() {
                    open_error(&error, file, w.get_rtl())
                } else {
                    picture_error(&error, file, w.get_rtl())
                }
                .into(),
            );
        }
    });
    hear_window(ui);
}

/// Whether the window has the keyboard, which key is pressed, and files dropped
/// on it. They arrive one by one and are taken together.
fn hear_window(ui: &EditorWindow) {
    use slint::winit_030::winit::event::WindowEvent;
    use slint::winit_030::winit::keyboard::{KeyCode, PhysicalKey};
    use slint::winit_030::{EventResult, WinitWindowAccessor};
    let weak = ui.as_weak();
    let waiting: Rc<RefCell<Vec<slint::SharedString>>> = Rc::default();
    ui.window().on_winit_window_event(move |window, event| {
        if let WindowEvent::Focused(active) = event
            && let Some(w) = weak.upgrade()
        {
            w.set_window_active(*active);
        }
        if let WindowEvent::KeyboardInput { event, .. } = event
            && event.state.is_pressed()
            && let Some(w) = weak.upgrade()
        {
            // The window hears of the key after this.
            let place = match event.physical_key {
                PhysicalKey::Code(KeyCode::KeyC) => "c",
                PhysicalKey::Code(KeyCode::KeyV) => "v",
                PhysicalKey::Code(KeyCode::KeyD) => "d",
                PhysicalKey::Code(KeyCode::KeyF) => "f",
                _ => "",
            };
            w.set_key_place(place.into());
        }
        if let WindowEvent::DroppedFile(path) = event {
            let mut files = waiting.borrow_mut();
            files.push(path.to_string_lossy().as_ref().into());
            if files.len() == 1 {
                let (x, y) = pointer_in(window).unwrap_or((-1., -1.));
                let (weak, waiting) = (weak.clone(), waiting.clone());
                slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                    let files = waiting.take();
                    if let Some(w) = weak.upgrade() {
                        w.invoke_drop_files(model(files.into_iter()), x, y);
                    }
                });
            }
        }
        EventResult::Propagate
    });
}

/// Where the pointer is in the window. A dropped file does not say.
#[cfg(windows)]
fn pointer_in(window: &slint::Window) -> Option<Point> {
    use slint::winit_030::WinitWindowAccessor;
    #[link(name = "user32")]
    unsafe extern "system" {
        /// Writes a POINT: two 32-bit integers.
        fn GetCursorPos(point: *mut [i32; 2]) -> i32;
    }
    let mut at = [0; 2];
    // SAFETY: `at` has the size and layout of a POINT and outlives the call.
    if unsafe { GetCursorPos(&raw mut at) } == 0 {
        return None;
    }
    let from = window.with_winit_window(|w| w.inner_position().ok())??;
    let scale = window.scale_factor();
    Some((
        (at[0] - from.x) as f32 / scale,
        (at[1] - from.y) as f32 / scale,
    ))
}

#[cfg(not(windows))]
fn pointer_in(_: &slint::Window) -> Option<Point> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drag(handle: Point, even: bool) -> Drag {
        Drag {
            origin: (0., 0.),
            bounds: Box2::new(100., 100., 200., 100.),
            angle: 0.,
            handle,
            even,
        }
    }

    #[test]
    fn a_crop_never_leaves_the_picture() {
        let whole = Box2::new(50., 80., 300., 200.);
        let at = |handle, p| cropped(&drag(handle, false), whole, p);
        assert_eq!(
            at((0., 0.), (-500., 500.)),
            Box2::new(50., 180., 200., 100.)
        );
        assert_eq!(
            at((1., 1.), (500., 500.)),
            Box2::new(100., 100., 250., 180.)
        );
        assert_eq!(
            at((-1., -1.), (-500., -500.)),
            Box2::new(50., 80., 250., 120.)
        );
        // Nor does it vanish.
        assert_eq!(at((-1., 0.), (900., 0.)), Box2::new(292., 100., 8., 100.));
        assert_eq!(at((0., 1.), (0., -900.)), Box2::new(100., 100., 200., 8.));
    }

    #[test]
    fn an_even_crop_keeps_its_shape_at_the_border() {
        let whole = Box2::new(50., 80., 300., 200.);
        for (handle, p) in [
            ((1., 1.), (500., 20.)),
            ((-1., -1.), (-90., 0.)),
            ((1., -1.), (30., -10.)),
        ] {
            let b = cropped(&drag(handle, true), whole, p);
            assert!((b.w / b.h - 2.).abs() < 1e-4, "{b:?}");
            assert!(b.x >= 49.99 && b.y >= 79.99 && b.x + b.w <= 350.01 && b.y + b.h <= 280.01);
        }
    }
}
