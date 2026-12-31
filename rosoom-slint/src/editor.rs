// SPDX-License-Identifier: MPL-2.0
//! Desktop editor. The UI owns view preferences, the session owns all saved data.
use anyhow::{Context, Result, bail, ensure};
use dark::{Dark, dark_page};
use rosoom_core::{
    Arrow, Box2, Color,
    edit::{
        AlignOp, DiagramNode, DiagramPage, DiagramSession, Motion, NodeKind, Order, Port, Spread,
        label_rtl,
    },
    refusal::Refusal,
    write,
};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedPixelBuffer, VecModel};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

// src/editor.slint, compiled by build.rs with the Maktab-Kit library.
slint::include_modules!();
maktab_kit::print_window!(EditorWindow);
mod bend;
mod carry;
mod clipboard;
#[path = "cloud_window.rs"]
mod cloud_window;
mod ink;
mod libraries;
pub(crate) use cloud_window::kept;
mod comments;
mod compare;
mod connect;
#[path = "dark.rs"]
mod dark;
mod data;
mod data_links;
pub use data_links::fetch_tables_with;
mod export;
mod find;
mod fonts;
pub mod formats;
mod guides;
mod label;
mod lane;
mod letters;
mod links;
mod live;
mod look;
mod mind;
mod org;
mod packs_ui;
pub use packs_ui::keep_stencil_packs_in;
mod paper;
mod picture;
#[path = "print.rs"]
pub mod print;
mod recent;
mod rules_ui;
mod saving;
pub(crate) use recent::persist_in;
#[path = "shape_window.rs"]
mod shape_window;
mod sheet_ui;
mod spelling;
mod stand_in;
mod state;
mod steps_ui;
mod style;
pub use style::share_styles;
mod table;
#[path = "templates.rs"]
mod templates;
mod unsaved;
mod unsaved_copy;
mod unshown;
mod writing;
pub use unsaved_copy::{keep_last_copy, keep_unsaved_work_in};

/// This app in the Maktab suite.
const APP: maktab_kit::App = maktab_kit::App::Rosoom;

const PRESETS: [NodeKind; 7] = [
    NodeKind::Rectangle,
    NodeKind::RoundedRect,
    NodeKind::Ellipse,
    NodeKind::Diamond,
    NodeKind::Cylinder,
    NodeKind::Parallelogram,
    NodeKind::TextBox,
];
type Point = (f32, f32);
type Drawn = (
    (u64, usize),
    Vec<rosoom_core::edit::Route>,
    Vec<rosoom_core::edit::LabelSpot>,
);

#[derive(Clone, Copy)]
struct Drag {
    origin: Point,
    bounds: Box2,
    angle: f32,
    handle: Point,
    /// Keep the proportions while resizing.
    even: bool,
}

fn rotate((x, y): Point, angle: f32) -> Point {
    let (s, c) = angle.to_radians().sin_cos();
    (x * c - y * s, x * s + y * c)
}

impl Drag {
    fn begin(n: &DiagramNode, origin: Point, tolerance: f32) -> Self {
        let angle = if n.is_official_logo() {
            0.
        } else {
            n.rotation_deg
        };
        Self::on(n.bounds, angle, origin, tolerance)
    }

    /// A press on a box: on one of its eight handles, or anywhere else.
    fn on(bounds: Box2, angle: f32, origin: Point, tolerance: f32) -> Self {
        let (cx, cy) = bounds.center();
        let (x, y) = rotate((origin.0 - cx, origin.1 - cy), -angle);
        let axis = |p: f32, size: f32| {
            if (p.abs() - size / 2.).abs() <= tolerance {
                p.signum()
            } else {
                0.
            }
        };
        let mut handle = (axis(x, bounds.w), axis(y, bounds.h));
        if (handle.0 == 0. && x.abs() > tolerance) || (handle.1 == 0. && y.abs() > tolerance) {
            handle = (0., 0.);
        }
        Self {
            origin,
            bounds,
            angle,
            handle,
            even: false,
        }
    }

    fn preview(self, p: Point, step: f32) -> Box2 {
        let b = self.bounds;
        if p == self.origin {
            return b;
        }
        let snap = |v: f32| {
            if step > 0. {
                (v / step).round() * step
            } else {
                v
            }
        };
        let delta = (p.0 - self.origin.0, p.1 - self.origin.1);
        if self.handle == (0., 0.) {
            return Box2::new(snap(b.x + delta.0), snap(b.y + delta.1), b.w, b.h);
        }
        let (hx, hy) = self.handle;
        let (cx, cy) = b.center();
        let (u, v) = rotate((b.w * hx / 2., b.h * hy / 2.), self.angle);
        let (x, y) = (cx + u, cy + v);
        let (w, h) = if hx == 0. || hy == 0. {
            // Project side-handle drag onto the outward resize axis, then snap along that
            // ray onto the nearest vertical or horizontal grid line so rotated handles stay on-grid.
            let (ux, uy) = rotate((hx, hy), self.angle);
            let raw_t = delta.0 * ux + delta.1 * uy;
            let best_t = if step > 0. {
                let raw_x = x + raw_t * ux;
                let raw_y = y + raw_t * uy;
                let mut candidates = Vec::with_capacity(2);
                if ux.abs() > 1e-4 {
                    candidates.push((snap(raw_x) - x) / ux);
                }
                if uy.abs() > 1e-4 {
                    candidates.push((snap(raw_y) - y) / uy);
                }
                candidates
                    .into_iter()
                    .min_by(|a, b| (a - raw_t).abs().total_cmp(&(b - raw_t).abs()))
                    .unwrap_or(raw_t)
            } else {
                raw_t
            };
            if hx != 0. {
                ((b.w + best_t).max(8.), b.h)
            } else {
                (b.w, (b.h + best_t).max(8.))
            }
        } else {
            let (dx, dy) = rotate((snap(x + delta.0) - x, snap(y + delta.1) - y), -self.angle);
            ((b.w + hx * dx).max(8.), (b.h + hy * dy).max(8.))
        };
        let (w, h) = if self.even && b.w > 0. && b.h > 0. {
            // The side that was pulled further decides.
            let scale = match (hx == 0., hy == 0.) {
                (false, true) => w / b.w,
                (true, false) => h / b.h,
                _ => (w / b.w).max(h / b.h),
            };
            let scale = scale.max((8. / b.w.min(b.h)).min(1.));
            (b.w * scale, b.h * scale)
        } else {
            (w, h)
        };
        let (sx, sy) = rotate(((w - b.w) * hx / 2., (h - b.h) * hy / 2.), self.angle);
        Box2::new(b.x + sx + (b.w - w) / 2., b.y + sy + (b.h - h) / 2., w, h)
    }
}

fn unsafe_label_edit(rtl: bool) -> &'static str {
    tracing::debug!(reason = "markup_preservation", "label edit refused");
    if rtl {
        "تعذّر الحفاظ على تنسيق التسمية. بقيت كما هي. عدّل الكلمات داخل كل خلية على حدة."
    } else {
        "This edit would remove formatting. The label is unchanged. In a table, edit one cell at a time."
    }
}

/// Why the system did not write a new file, and what to do. None for any other
/// failure.
fn unwritten(error: &anyhow::Error, rtl: bool) -> Option<&'static str> {
    use std::io::ErrorKind;
    let error = error.downcast_ref::<std::io::Error>()?;
    // ERROR_NOT_READY, ERROR_BAD_NETPATH, ERROR_DEV_NOT_EXIST,
    // ERROR_NETNAME_DELETED, ERROR_BAD_NET_NAME, ERROR_NO_SUCH_DEVICE,
    // ERROR_DEVICE_NOT_CONNECTED and ERROR_DEVICE_REMOVED. Elsewhere EIO, ENXIO
    // and ENODEV.
    let gone: &[i32] = if cfg!(windows) {
        &[21, 53, 55, 64, 67, 433, 1167, 1617]
    } else {
        &[5, 6, 19]
    };
    let (reason, en, ar) = match error.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => (
            "full",
            "The drive is full. Free some space or choose another drive.",
            "القرص ممتلئ. وفّر مساحة أو اختر قرصًا آخر.",
        ),
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => (
            "read_only",
            "This drive or folder is read-only. Choose another folder.",
            "هذا القرص أو المجلد للقراءة فقط. اختر مجلدًا آخر.",
        ),
        ErrorKind::NotFound
        | ErrorKind::NotADirectory
        | ErrorKind::HostUnreachable
        | ErrorKind::NetworkUnreachable
        | ErrorKind::NetworkDown
        | ErrorKind::StaleNetworkFileHandle => GONE,
        _ if error
            .raw_os_error()
            .is_some_and(|code| gone.contains(&code)) =>
        {
            GONE
        }
        _ => return None,
    };
    // The path is private. The number of the system says enough.
    tracing::debug!(reason, code = error.raw_os_error(), "new file not written");
    Some(if rtl { ar } else { en })
}
const GONE: (&str, &str, &str) = (
    "gone",
    "The drive or folder is gone. Connect the drive again or choose another folder.",
    "القرص أو المجلد لم يعد موجودًا. أعد توصيل القرص أو اختر مجلدًا آخر.",
);

fn too_long(rtl: bool) -> &'static str {
    if rtl {
        "هذه التسمية أطول من أن يعدّلها رسوم، فبقيت كما هي."
    } else {
        "This label is too long to edit in Rosoom. It stays as it was."
    }
}

/// One label and the field of the panel for it.
#[derive(Clone, Copy, PartialEq)]
struct Written {
    field: Field,
    page: usize,
    shape: Option<u64>,
    edge: Option<u64>,
    label: Option<u64>,
}

#[derive(Clone, Default)]
struct Cursor {
    ink: Option<Box<ink::Draft>>,
    nodes: Vec<u64>,
    edge: Option<u64>,
    /// Other selected connectors, or all selected connectors when shapes own the panel.
    more: Vec<u64>,
    /// Locked shapes and lines that were picked, to unlock them.
    fixed: Vec<u64>,
    /// The words that were found in a view-only drawing: their page and place.
    found: Option<(usize, Box2)>,
    /// The selected label of `edge`: its own, or the one with that number.
    label: Option<Option<u64>>,
    /// The label being dragged, and the one being written.
    held: Option<label::Held>,
    typing: Option<label::Typing>,
    /// The label that is written on its shape.
    writing: Option<writing::Writing>,
    /// A label was to be written that is too long for it.
    refused: bool,
    /// The label that the panel wrote last, and the diagram then.
    typed: Option<(Written, u64)>,
    connecting: bool,
    link: Option<connect::Link>,
    offer: Option<connect::Offer>,
    /// The connector whose line is being dragged.
    bend: Option<bend::Bending>,
    /// The bend or leg of the selected connector that keys work on.
    grip: Option<rosoom_core::edit::Grip>,
    /// The shape the keyboard points at while connecting.
    pick: Option<u64>,
    drag: Option<Drag>,
    /// The shapes that the dragged one can line up with. They stay where they
    /// are during a drag, so they are looked up once.
    others: std::cell::OnceCell<Vec<Box2>>,
    /// The picture of the dragged shapes, once it has been needed.
    stand_in: Option<stand_in::StandIn>,
    /// The picture being cropped.
    crop: Option<picture::Cropping>,
    marquee: Option<Point>,
    /// The part of a table that a click without a drag selects.
    deeper: Option<u64>,
    duplicate: bool,
}

#[derive(Clone)]
struct PendingEdit {
    origin: (usize, u64),
    field: Field,
    value: slint::SharedString,
    /// The words of the label that it is for.
    words: Option<writing::Words>,
}

// Split only unusually large visible areas. Each render stays within the
// renderer’s 8 Mi-pixel budget, regardless of the document size or zoom.
// All of them together take at most 192 MiB. An 8K screen needs 127 MiB, and
// the rest is for what lies just outside it, which a small move brings in.
// While the next ones are drawn the last ones stay on the stage, so that it
// never goes blank: then it is about 520 MiB for a moment.
const MAX_VIEW_PIXELS: i64 = 48 * 1024 * 1024;
struct Pixels {
    left: i32,
    top: i32,
    buffer: SharedPixelBuffer<slint::Rgba8Pixel>,
}

fn images(tiles: Vec<Pixels>) -> ModelRc<RasterTile> {
    model(tiles.into_iter().map(|tile| RasterTile {
        left: tile.left,
        top: tile.top,
        art: Image::from_rgba8_premultiplied(tile.buffer),
    }))
}

// One bounded thumbnail per lowered page. Panning, zooming and selection
// reuse the same Arc, even when a new set of viewport tiles is needed.
fn overview(ui: &EditorWindow, page: &rosoom_core::Page) {
    let scale = 320. / page.width.max(page.height).max(1.);
    let crop = Crop {
        left: 0,
        top: 0,
        w: (page.width * scale).ceil().max(1.) as i32,
        h: (page.height * scale).ceil().max(1.) as i32,
    };
    let image = raster_tiles(page, scale, &crop, true, &|| false)
        .ok()
        .and_then(|(mut tiles, _)| tiles.pop())
        .map(|tile| Image::from_rgba8_premultiplied(tile.buffer));
    tracing::debug!(ready = image.is_some(), "overview map");
    ui.set_overview_image(image.unwrap_or_default());
}

fn raster_tiles(
    page: &rosoom_core::Page,
    scale: f32,
    crop: &Crop,
    allow_partial: bool,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<(Vec<Pixels>, bool)> {
    ensure!(
        crop.w > 0 && crop.h > 0 && i64::from(crop.w) * i64::from(crop.h) <= MAX_VIEW_PIXELS,
        "viewport too large"
    );
    let mut places = Vec::new();
    let width = crop.w.min(8192);
    let height = (8 * 1024 * 1024 / width).min(8192);
    for y in (0..crop.h).step_by(height as usize) {
        for x in (0..crop.w).step_by(width as usize) {
            let w = width.min(crop.w - x) as u32;
            let h = height.min(crop.h - y) as u32;
            places.push((crop.left + x, crop.top + y, w, h));
        }
    }
    let draw = |(left, top, w, h): (i32, i32, u32, u32)| -> Result<(Pixels, bool)> {
        let mut partial = false;
        let there =
            rosoom_core::Transform::from_row(scale, 0., 0., scale, -(left as f32), -(top as f32));
        let text = &rosoom_render::LocalText;
        let pixmap = if w < crop.w as u32 || h < crop.h as u32 {
            // One of several, which have to go on in each other.
            let frame = rosoom_render::render_tile(page, w, h, there, text, cancel, allow_partial)?;
            partial |= frame.partial;
            frame.pixmap
        } else if allow_partial {
            let frame = rosoom_render::render_surface(page, w, h, there, text, cancel, true)?;
            partial |= frame.partial;
            frame.pixmap
        } else {
            rosoom_render::render_whole(page, w, h, there, text, cancel)?
        };
        let pixels = Pixels {
            left,
            top,
            buffer: SharedPixelBuffer::clone_from_slice(pixmap.data(), w, h),
        };
        Ok((pixels, partial))
    };
    let drawn: Vec<_> = if let [place] = places[..] {
        vec![draw(place)]
    } else {
        // Only a very large screen needs several. Four at a time, as each one
        // takes about 34 MiB more while it is drawn.
        let draw = &draw;
        let four = |places: &[_]| -> Vec<_> {
            std::thread::scope(|scope| {
                let tasks: Vec<_> = places
                    .iter()
                    .map(|&place| scope.spawn(move || draw(place)))
                    .collect();
                let failed = || Err(anyhow::anyhow!("a part of the page could not be drawn"));
                tasks
                    .into_iter()
                    .map(|task| task.join().unwrap_or_else(|_| failed()))
                    .collect()
            })
        };
        places.chunks(4).flat_map(four).collect()
    };
    let mut tiles = Vec::with_capacity(drawn.len());
    let mut partial = false;
    for tile in drawn {
        let (pixels, cut) = tile?;
        tiles.push(pixels);
        partial |= cut;
    }
    Ok((tiles, partial))
}

/// The revision, the page, the dark page it is on, whether it is in Arabic,
/// raw edited label, optional step-playback state, and flow-animation tick.
type PaintKey = (
    u64,
    usize,
    Option<Dark>,
    bool,
    Option<u64>,
    Option<(usize, bool)>,
    u32,
);

/// The dark page chosen in Settings, while pages are shown on one.
fn dark_look(ui: &EditorWindow) -> Option<Dark> {
    ui.get_page_dark().then(|| Dark::of(ui.get_dark_page()))
}

/// Show pages on the dark page with this number in Settings.
pub(crate) fn set_dark_page(ui: &EditorWindow, number: i32) {
    ui.set_dark_page(number);
    ui.set_dark_paper(color(Dark::of(number).paper));
}

#[derive(Clone)]
struct Rendered {
    key: PaintKey,
    page: Arc<rosoom_core::Page>,
    scale: f32,
    area: Crop,
}

impl Rendered {
    fn covers(&self, scale: f32, view: &Crop) -> bool {
        let area = &self.area;
        self.scale == scale
            && area.left <= view.left
            && area.top <= view.top
            && area.left + area.w >= view.left + view.w
            && area.top + area.h >= view.top + view.h
    }
}

type Painted = (Rendered, Result<(Vec<Pixels>, bool)>);

/// Draws away from the UI thread, one picture at a time per window.
struct Painter {
    ui: slint::Weak<EditorWindow>,
    send: std::sync::mpsc::SyncSender<Painted>,
    busy: RefCell<Option<(Arc<AtomicBool>, Rendered)>>,
}

impl Painter {
    /// False when no thread could be started. A picture that is under way is
    /// given up when another page or scale is wanted; `zoom_ready` then asks
    /// for the latest one.
    fn start(&self, paint: Rendered, allow_partial: bool) -> bool {
        if let Some((cancel, active)) = self.busy.borrow().as_ref() {
            if active.scale != paint.scale || !Arc::ptr_eq(&active.page, &paint.page) {
                cancel.store(true, Ordering::Release);
            }
            return true;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *self.busy.borrow_mut() = Some((cancel.clone(), paint.clone()));
        let (send, ui) = (self.send.clone(), self.ui.clone());
        let started = std::thread::Builder::new().spawn(move || {
            let stop = || cancel.load(Ordering::Acquire);
            let pixels = raster_tiles(&paint.page, paint.scale, &paint.area, allow_partial, &stop);
            if send.send((paint, pixels)).is_ok() {
                let _ = ui.upgrade_in_event_loop(|ui| ui.invoke_zoom_ready());
            }
        });
        if started.is_err() {
            self.busy.take();
        }
        started.is_ok()
    }
}

/// Wait for the picture of a view-only drawing, which is drawn in the
/// background, and for the next frame of a drag. For snapshots and tests,
/// where no event loop delivers them.
#[doc(hidden)]
pub fn finish_painting(ui: &EditorWindow) {
    ui.invoke_follow_ready();
    if !ui.get_view_only() {
        return;
    }
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    ui.invoke_refresh_view();
    while ui.get_zoom_preview() && std::time::Instant::now() < end {
        ui.invoke_zoom_ready();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn with_margin(view: Crop, (width, height): (f32, f32), scale: f32) -> Crop {
    // A very large screen gets a smaller margin, so that it still has one.
    for part in [4, 6, 8, 12, 16, 32] {
        let (dx, dy) = (view.w / part, view.h / part);
        let left = (view.left - dx).max(0);
        let top = (view.top - dy).max(0);
        let right = (view.left + view.w + dx).min((width * scale).round().max(1.) as i32);
        let bottom = (view.top + view.h + dy).min((height * scale).round().max(1.) as i32);
        let (w, h) = (right - left, bottom - top);
        if i64::from(w) * i64::from(h) <= MAX_VIEW_PIXELS {
            return Crop { left, top, w, h };
        }
    }
    view
}

struct Editor {
    session: DiagramSession,
    /// The pages of a drawing that can be shown but not edited. The session is
    /// then an empty stand-in, which nothing may change or write to a file.
    view: Option<Vec<Viewed>>,
    page: usize,
    cursor: Cursor,
    rendered: Option<Rendered>,
    /// Absent only in unit tests, which then draw at once, and for a recovery copy, which
    /// draws nothing.
    painter: Option<Rc<Painter>>,
    /// The letters of the label that is written on its shape.
    rows: writing::Rows,
    /// Uncommitted inspector drafts, at most one per field, oldest first.
    pending: Vec<PendingEdit>,
    /// The pointer on the page, while it is over the drawing.
    at: Option<Point>,
    shift: bool,
    /// The drawn connectors and their labels of one revision of one page, for
    /// picking.
    lines: Option<Drawn>,
    shown: Option<connect::Marks>,
    /// The kind of the next connector: the one chosen last.
    kind: rosoom_core::edit::RouteKind,
    /// The format painter, while it is on.
    brush: Option<style::Brush>,
    /// Enter has given a style, which a screen reader says. Until the user does
    /// something else.
    style_given: bool,
    /// Not before then are the lines of dragged shapes worked out again.
    next_follow: Option<std::time::Instant>,
    live: live::Live,
    install_dir: Option<PathBuf>,
    current_file: Option<PathBuf>,
    saving: saving::Saving,
    copies: unsaved_copy::Copies,
    spelling: spelling::Speller,
    /// What is dragged from a pane onto the drawing, and what has just landed.
    carried: Option<carry::Carried>,
    landed: Option<carry::Landed>,
    /// Loaded built-in and custom `.vssx` / `.vssm` stencil shelf.
    shapes: shape_window::SharedShapes,
    /// Per-page `[en, ar]` notices of parts omitted during editable import.
    import_unshown: Vec<[String; 2]>,
    /// Dash-offset tick for `flowAnimation=1` connectors when motion is enabled.
    flow_tick: u32,
    /// Last user-picked `.csv`/`.xlsx` sheet path in this session for explicit refresh.
    last_sheet_path: Option<PathBuf>,
    /// The live table of this diagram, with a sign-in that is never saved.
    data_link: data_links::DataLink,
    /// Bilingual notice listing unsupported vendor widgets from a third-party import.
    import_notice: Option<[String; 2]>,
    /// Non-destructive multi-page comparison state (Story #122).
    compare: compare::CompareState,
    /// How letters without a colour are shown, once that has been asked for.
    looks: letters::KnownLooks,
    /// The window reads from right to left.
    rtl: bool,
}

fn model<T: Clone + 'static>(items: impl Iterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items.collect::<Vec<_>>()))
}

fn color([r, g, b, a]: Color) -> slint::Color {
    slint::Color::from_argb_u8(a, r, g, b)
}
fn box_view(b: Box2, angle: f32) -> BoxView {
    BoxView {
        left: b.x,
        top: b.y,
        w: b.w,
        h: b.h,
        angle,
    }
}

/// No guide is shown: a place that no page has.
const NO_GUIDE: f32 = -1_000_000.;

fn grid_step(ui: &EditorWindow) -> f32 {
    if ui.get_grid() {
        ui.get_grid_spacing()
    } else {
        0.
    }
}

fn outline([r, g, b, _]: Color) -> slint::SharedString {
    format!("#{r:02X}{g:02X}{b:02X}").into()
}

/// A page of a drawing that can only be viewed.
struct Viewed {
    page: Arc<rosoom_core::Page>,
    /// It has a background of its own, so it stays as it is.
    own_look: bool,
    /// What it leaves out, in English and in Arabic.
    unshown: [String; 2],
    /// As it was last shown on a dark page, and on which.
    dark: std::cell::RefCell<Option<(Dark, Arc<rosoom_core::Page>)>>,
    /// Its words, once someone searches in it.
    words: std::cell::OnceCell<Vec<(Box2, String)>>,
}

impl Viewed {
    fn new(mut page: rosoom_core::Page) -> Self {
        let own_look = page.background.is_some();
        page.background.get_or_insert([255; 4]);
        Self {
            page: Arc::new(page),
            own_look,
            unshown: Default::default(),
            dark: Default::default(),
            words: Default::default(),
        }
    }
    fn words(&self) -> &[(Box2, String)] {
        self.words
            .get_or_init(|| rosoom_render::page_words(&self.page))
    }
    fn shown(&self, dark: Option<Dark>) -> Arc<rosoom_core::Page> {
        let Some(look) = dark.filter(|_| !self.own_look) else {
            return self.page.clone();
        };
        let mut kept = self.dark.borrow_mut();
        match &*kept {
            Some((of, page)) if *of == look => page.clone(),
            _ => {
                let page = Arc::new(dark::viewed(&self.page, look));
                *kept = Some((look, page.clone()));
                page
            }
        }
    }
}

/// The pixels of an exported picture: as many as the drawing has, or 4K or 8K
/// on the longest side.
fn picture_size(choice: i32, region: Box2) -> (u32, u32) {
    let longest = match choice {
        1 => 3840.,
        2 => 7680.,
        _ => return (region.w as u32, region.h as u32),
    };
    let scale = longest / region.w.max(region.h);
    let side = |v: f32| (v * scale).round().max(1.) as u32;
    (side(region.w), side(region.h))
}

/// The path for a PNG: its ending takes the place of another kind of file's.
/// Any other dot is a part of the name.
fn png_path(path: &str) -> String {
    let extension = output_extension(Path::new(path));
    if extension == "png" {
        return path.to_owned();
    }
    let folder = path.ends_with(['/', '\\']);
    let known = !folder
        && (OPEN_TYPES.contains(&extension.as_str())
            || matches!(extension.as_str(), "jpg" | "jpeg" | "webp" | "gif"));
    let name = if known {
        &path[..path.len() - extension.len() - 1]
    } else {
        path.trim_end_matches(['.', ' '])
    };
    let nameless = name.is_empty() || name.ends_with(['/', '\\']);
    format!("{name}{}.png", if nameless { "diagram" } else { "" })
}

/// The picture has more pixels on a side than a file may have.
#[derive(Debug)]
struct PictureTooLarge;

impl std::fmt::Display for PictureTooLarge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the picture is too large")
    }
}

impl std::error::Error for PictureTooLarge {}

fn output_extension(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

impl Editor {
    fn new(
        mut session: DiagramSession,
        view: Option<Vec<Viewed>>,
        install_dir: Option<PathBuf>,
        current_file: Option<PathBuf>,
    ) -> Self {
        session.show_as(data::shown(current_file.as_deref()));
        Self {
            session,
            view,
            page: 0,
            cursor: Cursor::default(),
            rendered: None,
            painter: None,
            rows: Default::default(),
            pending: Vec::new(),
            carried: None,
            landed: None,
            flow_tick: 0,
            last_sheet_path: None,
            data_link: Default::default(),
            at: None,
            shift: false,
            lines: None,
            shown: None,
            kind: Default::default(),
            brush: None,
            style_given: false,
            next_follow: None,
            live: Default::default(),
            install_dir,
            current_file,
            saving: Default::default(),
            copies: Default::default(),
            spelling: Default::default(),
            shapes: Default::default(),
            import_unshown: Vec::new(),
            import_notice: None,
            compare: Default::default(),
            looks: Default::default(),
            rtl: false,
        }
    }
    pub(super) fn has_import_unshown(&self) -> bool {
        self.saving.visio_missing > 0
            || self.import_unshown.iter().any(|[en, _]| !en.is_empty())
            || self.import_notice.is_some()
    }
    fn page_unshown(&self, page_at: usize) -> [String; 2] {
        let imported = self
            .import_unshown
            .get(page_at)
            .cloned()
            .unwrap_or_default();
        [0, 1].map(|i| {
            let mut parts = Vec::new();
            if !imported[i].is_empty() {
                parts.push(imported[i].as_str());
            }
            if let Some(notice) = self.import_notice.as_ref()
                && !notice[i].is_empty()
            {
                parts.push(notice[i].as_str());
            }
            parts.join(" · ")
        })
    }
    fn page_count(&self) -> usize {
        self.view
            .as_ref()
            .map_or(self.session.pages().len(), Vec::len)
    }
    /// The dark page that a page is shown on. One with a background of its own
    /// never is.
    fn dark_look(&self, ui: &EditorWindow, page: usize) -> Option<Dark> {
        dark_look(ui).filter(|_| !self.has_own_look(page))
    }
    fn has_own_look(&self, page: usize) -> bool {
        match &self.view {
            Some(pages) => pages[page].own_look,
            None => self.session.pages()[page].background_color().is_some(),
        }
    }
    /// What the painted pixels depend on. A viewed page does not depend on
    /// the language.
    fn paint_key(&self, ui: &EditorWindow, page: usize) -> PaintKey {
        let editable = self.view.is_none();
        let step = (editable && ui.get_steps_open())
            .then(|| (ui.get_step_index().max(0) as usize, ui.get_step_rtl()));
        let tick = if editable && !ui.global::<Tokens>().get_reduced_motion() {
            self.flow_tick
        } else {
            0
        };
        (
            self.session.revision(),
            page,
            self.dark_look(ui, page),
            editable && ui.get_rtl(),
            self.raw_label(page),
            step,
            tick,
        )
    }
    /// The layout of the window depends on these, so set them before drawing.
    fn show_mode(&self, ui: &EditorWindow) {
        ui.set_view_only(self.view.is_some());
        ui.set_visio_copy_available(self.view.as_ref().is_some_and(|pages| {
            !pages.is_empty() && pages.iter().all(|p| p.page.visio.is_some())
        }));
        ui.set_partial_preview(false);
        let names: Vec<_> = match &self.view {
            Some(pages) => pages.iter().map(|p| p.page.name.as_str().into()).collect(),
            None => {
                let pages = self.session.pages().iter();
                pages.map(|p| p.name.as_str().into()).collect()
            }
        };
        ui.set_pages(model(names.into_iter()));
    }
    fn active(&self) -> &DiagramPage {
        &self.session.pages()[self.page]
    }
    fn node(&self) -> Option<&DiagramNode> {
        let id = self.cursor.nodes.last()?;
        self.active().nodes.iter().find(|n| n.id == *id)
    }
    fn selection(&self) -> Selection {
        if let Some(n) = self.node() {
            let b = n.bounds;
            let rotatable = if n.group || n.is_official_logo() {
                let selected: std::collections::HashSet<_> =
                    self.cursor.nodes.iter().copied().collect();
                self.active().nodes.iter().find(|node| {
                    selected.contains(&node.id) && !node.group && !node.is_official_logo()
                })
            } else {
                Some(n)
            };
            let (first, sub) = n.label.split_once('\n').unwrap_or((&n.label, ""));
            Selection {
                subject: format!("shape {} {}", self.page, n.id).into(),
                headline: n.headline,
                first_line: first.into(),
                subtitle: sub.into(),
                node: true,
                kind: if n.group { 7 } else { n.kind as i32 },
                radius: n.corner_radius(),
                outline: outline(n.stroke),
                text_box: n.kind == NodeKind::TextBox,
                left: b.x,
                top: b.y,
                w: b.w,
                h: b.h,
                official_logo: rotatable.is_none(),
                resource_type: n
                    .cloud_style
                    .as_deref()
                    .and_then(rosoom_core::cloud::from_style)
                    .map(|icon| format!("Kubernetes · {}", icon.en).into())
                    .unwrap_or_default(),
                angle: rotatable.map_or(0., |node| node.rotation_deg),
                label: n.label.as_str().into(),
                long_label: n.label_is_cut(),
                listed: n.label_inside().list,
                label_holds: label::holds(n.label_inside()),
                rtl: label_rtl(n.rtl, &n.label),
                fill: color(n.fill.unwrap_or_default()),
                stroke: color(n.stroke),
                ink: color(n.text_color),
                weight: n.stroke_width,
                ..Default::default()
            }
        } else if let Some(edge) = self
            .active()
            .edges
            .iter()
            .find(|e| Some(e.id) == self.cursor.edge)
        {
            let label = edge.label_text(self.shown_label()).unwrap_or_default();
            Selection {
                subject: format!("line {} {} {:?}", self.page, edge.id, self.shown_label()).into(),
                edge: true,
                route: match edge.route_kind() {
                    rosoom_core::edit::RouteKind::Straight => 0,
                    rosoom_core::edit::RouteKind::RightAngled => 1,
                    rosoom_core::edit::RouteKind::Curved => 2,
                },
                rounded: edge.rounded.unwrap_or(true),
                jumps: edge.stroke.jump.is_some(),
                bent: edge.bent_by_hand(),
                outline: outline(edge.stroke.color),
                label: label.into(),
                long_label: edge.label_is_cut(self.shown_label()),
                listed: edge.label_inside(self.shown_label()).list,
                label_holds: label::holds(edge.label_inside(self.shown_label())),
                rtl: label_rtl(edge.label_rtl(self.shown_label()), label),
                stroke: color(edge.stroke.color),
                weight: edge.stroke.width,
                start_arrow: edge.stroke.start_arrow,
                end_arrow: edge.stroke.end_arrow,
                ..Default::default()
            }
        } else {
            Selection::default()
        }
    }

    fn sync(&mut self, ui: &EditorWindow) -> Result<()> {
        self.sync_with(ui, DiagramPage::lower)
    }

    fn sync_with(
        &mut self,
        ui: &EditorWindow,
        lower: impl FnOnce(&DiagramPage) -> Result<rosoom_core::Page>,
    ) -> Result<()> {
        self.check_ink(ui);
        if self.view.is_some() {
            return self.sync_view(ui);
        }
        self.tell_losses(ui);
        let was_live = self.end_live(ui);
        if self.cursor.drag.is_none() {
            // It can be large.
            self.cursor.stand_in = None;
            // Only a new size has no box, but it has guides.
            let shown = ui.get_drag_box().w > 0.
                || ui.get_guide_x() > NO_GUIDE
                || ui.get_guide_y() > NO_GUIDE
                || ui.get_measures().row_count() > 0;
            if shown && self.carried.is_none() {
                // It ended without letting go, as by an undo.
                clear_drag(ui);
            }
        }
        let target_page = self.page.min(self.session.pages().len() - 1);
        let page = &self.session.pages()[target_page];
        let has_flow = page.has_flow_animation();
        if !has_flow {
            self.flow_tick = 0;
        }
        ui.set_has_flow_animation(has_flow);
        // Compute fit with the candidate dimensions before committing a page switch.
        let raster_scale = ui.invoke_page_raster_scale(
            page.width,
            page.height,
            ui.get_page() != target_page as i32,
        );
        let crop = ui.invoke_page_crop(page.width, page.height, raster_scale);
        let key = self.paint_key(ui, target_page);
        let cached = self.rendered.as_ref().filter(|r| r.key == key);
        let changed_page = cached.is_none();
        let new_frame = if cached.is_some_and(|r| r.covers(raster_scale, &crop)) {
            None
        } else {
            // Keep the last successful frame until both lowering and painting succeed.
            let lowered = match cached {
                Some(r) => Arc::clone(&r.page),
                None => Arc::new(live::lowered(&self.session, target_page, &key, lower)?),
            };
            let area = with_margin(crop, (page.width, page.height), raster_scale);
            let (tiles, _) = raster_tiles(&lowered, raster_scale, &area, false, &|| false)?;
            let tiles = images(tiles);
            Some((
                tiles,
                Rendered {
                    key,
                    page: lowered,
                    scale: raster_scale,
                    area,
                },
            ))
        };
        if cached.is_none() && self.cursor.drag.is_none() {
            comments::badges(ui, page);
        }
        self.page = target_page;
        let page = &self.session.pages()[self.page];
        page.retain_open(&mut self.cursor.nodes);
        let open: std::collections::HashSet<_> = page.open_lines().into_iter().collect();
        self.cursor.more.retain(|id| open.contains(id));
        if !self.cursor.edge.is_some_and(|id| open.contains(&id)) {
            self.cursor.edge = if self.cursor.nodes.is_empty() {
                self.cursor.more.pop()
            } else {
                None
            };
        }
        self.check_grip();
        self.check_label();
        self.check_fixed();
        let fixed = self.fixed_boxes();
        let page = &self.session.pages()[self.page];
        if ui.get_page() != self.page as i32 || ui.get_layer() as usize >= page.layers.len() {
            ui.set_layer(0);
        }
        let rows = ui.get_layers();
        // Output choices are local to this page and reset when its layer list changes.
        if ui.get_page() != self.page as i32
            || rows.row_count() != page.layers.len()
            || !rows.iter().zip(&page.layers).all(|(row, l)| {
                row.name.as_str() == l.name && row.hidden == l.hidden && row.locked == l.locked
            })
        {
            ui.set_layers(model(page.layers.iter().map(|l| LayerView {
                name: l.name.as_str().into(),
                hidden: l.hidden,
                locked: l.locked,
                included: !l.hidden,
            })));
        }
        // Signs follow paint order, so each shape is visited at most once.
        let mut sign_nodes = page.nodes.iter();
        let signs: Vec<_> = page
            .fold_signs()
            .into_iter()
            .map(|sign| FoldView {
                left: sign.at.x,
                top: sign.at.y,
                size: sign.at.w,
                beside: sign.room.0,
                above: sign.room.1,
                name: sign_nodes
                    .find(|n| n.id == sign.id)
                    .map(|n| n.label.as_str().into())
                    .unwrap_or_default(),
                opens: sign.opens,
            })
            .collect();
        // A new list would take the sign from under the pointer.
        if !ui.get_fold_signs().iter().eq(signs.iter().cloned()) {
            ui.set_fold_signs(model(signs.into_iter()));
        }
        let [en, ar] = self.page_unshown(self.page);
        ui.set_unshown(en.into());
        ui.set_unshown_ar(ar.into());
        let title = if page.name.trim().is_empty() {
            (self.page + 1).to_string()
        } else {
            page.name.clone()
        };
        let context = if ui.get_rtl() {
            format!("الصفحة «\u{2068}{title}\u{2069}»")
        } else {
            format!("Page «\u{2068}{title}\u{2069}»")
        };
        let context = if page.description().is_empty() {
            context
        } else {
            format!("{context}. \u{2068}{}\u{2069}", page.description())
        };
        ui.set_page_context(context.into());
        ui.set_page(self.page as i32);
        ui.set_nodes(page.nodes.len() as i32);
        ui.set_edges(page.edges.len() as i32);
        paper::show(ui, &page.paper);
        ui.set_doc_width(page.width);
        ui.set_doc_height(page.height);
        ui.set_can_undo(self.session.can_undo());
        ui.set_can_redo(self.session.can_redo());
        ui.set_dirty(self.session.is_dirty());
        ui.set_connecting(self.cursor.connecting);
        ui.set_awaiting_target(self.cursor.link.is_some());
        let mut selection = self.selection();
        self.look_selection(ui, &mut selection);
        self.letter_selection(&mut selection);
        self.words_selection(&mut selection);
        self.picture_selection(&mut selection);
        if selection.picture {
            selection.resource_type = if ui.get_rtl() { "صورة" } else { "Picture" }.into();
        }
        if let Some(n) = self.node()
            && !n.source_style.is_empty()
            && selection.resource_type.is_empty()
        {
            let key = rosoom_core::shapes::key(&n.source_style);
            if let Some(entry) = rosoom_core::shapes::entry(&n.source_style)
                .filter(|_| key != "rectangle" || n.kind == NodeKind::Rectangle)
            {
                selection.resource_type = if ui.get_rtl() { entry.ar } else { entry.en }.into();
            }
        }
        ui.set_page_own_look(page.background_color().is_some());
        let look = dark_look(ui).filter(|_| page.background_color().is_none());
        selection.dark_preview =
            look.is_some() && self.node().is_some_and(|n| n.fill == Some([255; 4]));
        selection.dark_white = color(look.map_or([255; 4], |look| look.panel));
        let selected: std::collections::HashSet<_> = self.cursor.nodes.iter().copied().collect();
        let members: Vec<_> = page
            .nodes
            .iter()
            .filter(|n| selected.contains(&n.id))
            .collect();
        selection.has_group = members.iter().any(|n| n.group);
        let [loose, sized, flips, turns] = page.arrangeable(&self.cursor.nodes);
        selection.can_spread = loose > 2;
        selection.can_match = sized > 1;
        selection.can_flip = flips > 0;
        selection.can_turn = turns > 0;
        self.table_selection(&mut selection);
        self.pool_selection(&mut selection);
        self.state_selection(&mut selection);
        self.style_selection(ui, &mut selection);
        self.data_selection(ui, &mut selection);
        self.steps_selection(&mut selection);
        ui.set_has_hidden(page.hidden_cells() > 0);
        ui.set_has_locked(page.has_locked());
        selection.has_table = selection.table > 0 || page.has_table(&selected);
        if members.len() > 1 {
            let first = members[0];
            selection.multiple = true;
            selection.kind = 0;
            selection.can_group = members
                .iter()
                .all(|n| n.layer == first.layer && n.group_id == first.group_id);
            selection.text_box = members
                .iter()
                .any(|n| n.group || n.kind == NodeKind::TextBox || n.is_official_logo());
            if members.iter().any(|n| n.stroke != first.stroke) {
                selection.outline = Default::default();
            }
            selection.mixed_angle = members
                .iter()
                .any(|n| !n.group && !n.is_official_logo() && n.rotation_deg != selection.angle);
            selection.mixed_width = members.iter().any(|n| n.bounds.w != first.bounds.w);
            selection.mixed_height = members.iter().any(|n| n.bounds.h != first.bounds.h);
            if let Some(b) = page.selection_bounds(&self.cursor.nodes) {
                selection.left = b.x;
                selection.top = b.y;
            }
        }
        let adjustments = self
            .node()
            .filter(|n| {
                !selection.multiple
                    && !n.locked
                    && page.layers[n.layer].editable()
                    && !n.group
                    && !n.source_style.is_empty()
            })
            .map(|n| {
                model(
                    rosoom_core::shapes::adjustments(&n.source_style, n.bounds).map(|a| {
                        let [(x, y), (end_x, end_y)] = a.track(n.bounds, n.rotation_deg);
                        ShapeAdjustment {
                            x,
                            y,
                            dx: end_x - x,
                            dy: end_y - y,
                            key: a.name.into(),
                            en: a.en.into(),
                            ar: a.ar.into(),
                            current: a.value,
                            limit: a.maximum,
                        }
                    }),
                )
            })
            .unwrap_or_default();
        ui.set_adjustments(adjustments);
        ui.set_design_container(
            !selection.multiple && self.node().is_some_and(DiagramNode::layout_container),
        );
        ui.set_diagram_rtl(
            page.nodes
                .iter()
                .find(|n| n.rtl.is_some() || !n.label.trim().is_empty())
                .is_some_and(|n| rosoom_core::edit::label_rtl(n.rtl, &n.label)),
        );
        ui.set_selection(selection);
        ui.set_boxes(model(
            members
                .into_iter()
                .map(|n| {
                    box_view(
                        n.bounds,
                        if n.is_official_logo() {
                            0.
                        } else {
                            n.rotation_deg
                        },
                    )
                })
                .chain(fixed),
        ));
        self.show_crop(ui);
        self.show_marks(ui);
        self.show_offer(ui);
        self.show_typing(ui);
        self.show_writing(ui);
        self.sync_spelling(ui);
        self.sync_compare_overlay(ui);
        ui.set_selection_text(self.describe_idea(ui).into());
        if let Some((frame, rendered)) = new_frame {
            ui.set_pages(model(
                self.session.pages().iter().map(|p| p.name.as_str().into()),
            ));
            ui.set_zoom_preview(false);
            ui.set_painted_scale(raster_scale);
            ui.set_tiles(frame);
            if changed_page && ui.get_map_open() {
                overview(ui, &rendered.page);
            }
            self.rendered = Some(rendered);
        }
        if was_live {
            self.follow_now(ui);
        } else {
            self.follow_soon(ui);
        }
        self.drop_needless_copy();
        self.reconcile_links(ui);
        Ok(())
    }

    /// Show the current page of a view-only drawing. It is drawn in the
    /// background; until then its last picture stays, scaled to the new page.
    fn sync_view(&mut self, ui: &EditorWindow) -> Result<()> {
        self.end_live(ui);
        let pages = self.view.as_ref().context("nothing to view")?;
        let target = self.page.min(pages.len() - 1);
        let page = pages[target].shown(dark_look(ui));
        let size = (page.width, page.height);
        let scale = ui.invoke_page_raster_scale(size.0, size.1, ui.get_page() != target as i32);
        let crop = ui.invoke_page_crop(size.0, size.1, scale);
        let key = self.paint_key(ui, target);
        let shown = self.rendered.as_ref();
        if let Some(r) = shown.filter(|_| size.0 > 0. && size.1 > 0.) {
            // The picture on screen may be of another page: fit it in this one.
            let fit = (r.page.width / size.0).max(r.page.height / size.1);
            ui.set_painted_scale(r.scale * fit);
        }
        if shown.is_some_and(|r| r.key == key && r.covers(scale, &crop)) {
            ui.set_zoom_preview(false);
        } else {
            let paint = Rendered {
                key,
                page,
                scale,
                area: with_margin(crop, size, scale),
            };
            let drawable = size.0 > 0. && size.1 > 0.;
            if !drawable {
                self.show_painted(ui, paint, Err(anyhow::anyhow!("empty page")))?;
            } else if self
                .painter
                .as_ref()
                .is_some_and(|p| p.start(paint.clone(), true))
            {
                ui.set_zoom_preview(true);
                if shown.is_none() {
                    // Never show the last document under the name of this one.
                    ui.set_tiles(Default::default());
                }
            } else {
                let pixels = raster_tiles(&paint.page, scale, &paint.area, true, &|| false);
                self.show_painted(ui, paint, pixels)?;
            }
        }
        self.page = target;
        let [en, ar] = self
            .view
            .as_ref()
            .map(|pages| pages[target].unshown.clone())
            .unwrap_or_default();
        ui.set_unshown(en.into());
        ui.set_unshown_ar(ar.into());
        ui.set_page_own_look(self.has_own_look(target));
        ui.set_focus_hint(Default::default());
        ui.set_focus_link(Default::default());
        ui.set_page(target as i32);
        paper::show(ui, &Default::default());
        ui.set_doc_width(size.0.max(1.));
        ui.set_doc_height(size.1.max(1.));
        ui.set_layer(0);
        ui.set_layers(Default::default());
        ui.set_nodes(0);
        ui.set_edges(0);
        ui.set_label_formatting_lost(false);
        ui.set_parts_lost(false);
        ui.set_shapes_lost(false);
        ui.set_can_undo(false);
        ui.set_can_redo(false);
        ui.set_dirty(false);
        ui.set_connecting(false);
        ui.set_painting(0);
        ui.set_awaiting_target(false);
        ui.set_adjustments(Default::default());
        ui.set_selection(Selection::default());
        let found = self.cursor.found.filter(|(page, _)| *page == target);
        ui.set_boxes(model(found.iter().map(|(_, place)| box_view(*place, 0.))));
        ui.set_ports(Default::default());
        ui.set_route(Default::default());
        ui.set_label_boxes(Default::default());
        ui.set_comment_marks(Default::default());
        ui.set_fold_signs(Default::default());
        ui.set_has_flow_animation(false);
        Ok(())
    }

    /// Put a picture of a viewed page on screen. When it could not be drawn,
    /// what is shown stays; a drawing that shows nothing yet says so.
    fn show_painted(
        &mut self,
        ui: &EditorWindow,
        paint: Rendered,
        pixels: Result<(Vec<Pixels>, bool)>,
    ) -> Result<()> {
        match pixels {
            Ok((tiles, partial)) => {
                ui.set_partial_preview(partial);
                ui.set_painted_scale(paint.scale);
                ui.set_tiles(images(tiles));
                if ui.get_map_open()
                    && self
                        .rendered
                        .as_ref()
                        .is_none_or(|old| !Arc::ptr_eq(&old.page, &paint.page))
                {
                    overview(ui, &paint.page);
                }
                self.rendered = Some(paint);
            }
            Err(error) if self.rendered.is_some() => return Err(error),
            Err(error) => {
                tracing::warn!(%error, page = paint.key.1, "cannot draw this page");
                ui.set_tiles(Default::default());
                ui.set_error(page_error(ui.get_rtl()).into());
            }
        }
        ui.set_zoom_preview(false);
        Ok(())
    }

    /// Take a picture of a view-only drawing from the painter. True when
    /// another one is needed.
    fn view_painted(
        &mut self,
        ui: &EditorWindow,
        (paint, pixels): Painted,
        cancelled: bool,
    ) -> bool {
        let wanted = self
            .view
            .as_ref()
            .and_then(|pages| pages.get(self.page))
            .is_some_and(|page| Arc::ptr_eq(&page.shown(dark_look(ui)), &paint.page));
        if !wanted || (cancelled && pixels.is_err()) {
            return true;
        }
        let covers = paint.covers(ui.get_raster_scale(), &ui.get_crop());
        let before = self.rendered.as_ref().map(|r| (r.key.1, r.scale));
        if !covers && before.is_some_and(|(page, _)| page == self.page) {
            return true;
        }
        if self.show_painted(ui, paint, pixels).is_ok() {
            return !covers;
        }
        // Go back to the page that is on screen, and do not try again.
        if let Some((page, scale)) = before.filter(|(page, _)| *page != self.page) {
            self.page = page;
            let _ = self.sync_view(ui);
            ui.set_painted_scale(scale);
        } else {
            ui.set_zoom_preview(false);
        }
        ui.set_error(page_error(ui.get_rtl()).into());
        false
    }

    #[cfg(test)]
    fn insert(&mut self, index: i32, rtl: bool) -> Result<()> {
        self.place(index, rtl, 0)
    }
    fn next_bounds(&self) -> Box2 {
        let page = self.active();
        let w = 140f32.min(page.width * 0.3);
        let h = 80f32.min(page.height * 0.3);
        let cols = (page.width / (w + 48.)).floor().max(1.) as usize;
        let rows = (page.height / (h + 48.)).floor().max(1.) as usize;
        let slot = page.nodes.len() % (cols * rows);
        let x = (slot % cols) as f32;
        let y = (slot / cols) as f32;
        Box2::new(
            (x + 0.5) * page.width / cols as f32 - w / 2.,
            (y + 0.5) * page.height / rows as f32 - h / 2.,
            w,
            h,
        )
    }
    fn place(&mut self, index: i32, rtl: bool, layer: usize) -> Result<()> {
        self.place_at(index, rtl, layer, None)
    }
    /// A new shape with its middle here, or in the next free place.
    fn place_at(&mut self, index: i32, rtl: bool, layer: usize, at: Option<Point>) -> Result<()> {
        let kind = *PRESETS.get(index as usize).context("unknown preset")?;
        let mut b = self.next_bounds();
        if let Some((x, y)) = at {
            b.x = x - b.w / 2.;
            b.y = y - b.h / 2.;
        }
        let label = if kind == NodeKind::TextBox {
            if rtl { "نص" } else { "Text" }
        } else {
            ""
        };
        let id = self
            .session
            .insert_shape(self.page, layer, kind, b, label)?;
        self.select_new(id);
        Ok(())
    }
    fn select_new(&mut self, id: u64) {
        self.cursor = Cursor {
            nodes: vec![id],
            ..Default::default()
        };
    }

    // Render from a detached session. Cancelling a preview never advances
    // history or changes selection, current file, zoom or the saved revision.
    fn page_design(
        &mut self,
        ui: &EditorWindow,
        theme: bool,
        index: i32,
        dark: bool,
        apply: bool,
    ) -> Result<bool> {
        use rosoom_core::layout::{Direction, Layout, LayoutOptions, Theme};
        ensure!(!self.has_active_edit(), "unfinished edit");
        let mut candidate = self.session.clone();
        if theme {
            let palette = [Theme::Cyan, Theme::Indigo, Theme::Emerald]
                .get(index as usize)
                .copied()
                .context("invalid theme")?;
            candidate.apply_theme(self.page, palette, dark)?;
        } else {
            let layout = [
                Layout::LeftToRight,
                Layout::RightToLeft,
                Layout::TopDown,
                Layout::Tree,
                Layout::Organization,
                Layout::Circle,
                Layout::Rings,
                Layout::Organic,
                Layout::MindMap,
                Layout::Compact,
                Layout::Connectors,
                Layout::Layered,
            ]
            .get(index as usize)
            .copied()
            .context("invalid layout")?;
            let options = LayoutOptions {
                direction: match ui.get_layout_direction() {
                    0 => Direction::LeftToRight,
                    1 => Direction::RightToLeft,
                    3 => Direction::Up,
                    _ => Direction::Down,
                },
                spacing: ui.get_layout_spacing() as f32,
                balanced: ui.get_layout_balanced(),
                arrange_contents: ui.get_layout_contents(),
            };
            if !candidate.layout_with_options(
                self.page,
                layout,
                &self.cursor.nodes,
                self.cursor.edge,
                options,
            )? {
                return Ok(false);
            }
        }
        if apply {
            let previous = std::mem::replace(&mut self.session, candidate);
            if let Err(err) = self.sync(ui) {
                self.session = previous;
                self.sync(ui)?;
                return Err(err);
            }
        } else {
            let page = candidate.shown_page(self.page).into_owned();
            let page = &page;
            let fit = ui.invoke_fit_for(page.width, page.height);
            ui.set_design_small(
                !theme
                    && fit < ui.get_fit_scale()
                    && page
                        .nodes
                        .iter()
                        .any(|n| !n.label.is_empty() && n.font_size * fit < 10.),
            );
            let look = dark_look(ui).filter(|_| page.background_color().is_none());
            let picture = move |page: &DiagramPage, w, h| -> Result<Image> {
                let pix = match look {
                    Some(look) => dark::picture(page, look, w, h)?,
                    None => rosoom_render::picture(
                        page,
                        rosoom_core::picture::PictureOptions {
                            target: rosoom_core::picture::Background::White,
                        },
                        w,
                        h,
                        &rosoom_render::LocalText,
                    )?,
                };
                Ok(Image::from_rgba8_premultiplied(
                    SharedPixelBuffer::clone_from_slice(pix.data(), pix.width(), pix.height()),
                ))
            };
            let final_image = picture(page, 1536, 840)?;
            ui.set_design_preview(final_image.clone());
            // Animate a detached copy only. Keep expensive pages responsive and
            // never put a transient position in the document or its history.
            let animate = !theme && index != 10 && page.nodes.len() + page.edges.len() <= 80;
            ui.set_layout_motion(animate);
            if animate {
                let initial: std::collections::HashMap<_, _> = self
                    .active()
                    .nodes
                    .iter()
                    .map(|n| (n.id, n.bounds))
                    .collect();
                let target = page.clone();
                ui.on_layout_frame(move |step| {
                    let mut frame = target.clone();
                    let t = step as f32 / 10.;
                    let ease = t * t * (3. - 2. * t);
                    for n in &mut frame.nodes {
                        if let Some(from) = initial.get(&n.id) {
                            let b = &mut n.bounds;
                            b.x = from.x + (b.x - from.x) * ease;
                            b.y = from.y + (b.y - from.y) * ease;
                            b.w = from.w + (b.w - from.w) * ease;
                            b.h = from.h + (b.h - from.h) * ease;
                        }
                    }
                    picture(&frame, 768, 420).unwrap_or_else(|_| final_image.clone())
                });
            } else {
                ui.on_layout_frame(|_| Image::default());
            }
        }
        Ok(true)
    }

    fn execute_command_with(
        &mut self,
        ui: &EditorWindow,
        cmd: Command,
        lower: impl FnOnce(&DiagramPage) -> Result<rosoom_core::Page>,
    ) -> Result<()> {
        self.rtl = ui.get_rtl();
        let prev_session = self.session.clone();
        let prev_page = self.page;
        let prev_cursor = self.cursor.clone();
        let outcome = self
            .transfer(ui, cmd)
            .and_then(|()| self.sync_with(ui, lower));
        if outcome.is_err() {
            self.session = prev_session;
            self.page = prev_page;
            self.cursor = prev_cursor;
            ui.set_page(self.page as i32);
            ui.set_dirty(self.session.is_dirty());
            ui.set_can_undo(self.session.can_undo());
            ui.set_can_redo(self.session.can_redo());
        } else if cmd == Command::ToggleMath {
            let msg = match (self.session.page_math(self.page), ui.get_rtl()) {
                (true, false) => "Mathematical typesetting enabled",
                (true, true) => "تم تفعيل تنضيد المعادلات الرياضية",
                (false, false) => "Mathematical typesetting turned off",
                (false, true) => "تم إيقاف تنضيد المعادلات الرياضية",
            };
            ui.set_route_status(msg.into());
        }
        outcome
    }

    fn apply_source(&mut self, ui: &EditorWindow, text: &str) -> std::result::Result<(), String> {
        let rtl = ui.get_rtl();
        let error = if rtl {
            "راجع النص وحجم الرسم والأقفال. الحد الأقصى للنص ١٢ كيلوبايت."
        } else {
            "Check the syntax, diagram size and locks. Source limit is 12 KiB."
        };
        let before = self.session.clone();
        let page = self.page;
        let generated = if ui.get_input_mode() {
            let table = ui.get_input_table();
            DiagramSession::preview_input(text, table, rtl).map_err(|e| e.to_string())?;
            let direction = match ui.get_input_direction() {
                1 => Some(false),
                2 => Some(true),
                _ => None,
            };
            self.session.insert_input(text, table, direction, rtl)
        } else {
            self.session.generate_diagram(page, text, rtl)
        };
        let Ok(index) = generated else {
            tracing::debug!("text diagram refused");
            return Err(error.into());
        };
        let cursor = std::mem::take(&mut self.cursor);
        self.page = index;
        if self.sync(ui).is_err() {
            self.session = before;
            self.page = page;
            self.cursor = cursor;
            let _ = self.sync(ui);
            return Err(error.into());
        }
        tracing::debug!(replaced = index == page, "generated text diagram");
        Ok(())
    }

    fn command(&mut self, cmd: Command) -> Result<()> {
        use Command::*;
        let page = self.page;
        self.cursor.drag = None;
        match cmd {
            Undo | Redo => {
                let tag_selection = self.session.pending_tag_selection(cmd == Redo);
                let active_id = self.active().diagram_id().map(str::to_owned);
                let count = self.session.pages().len();
                let lane = self.chosen_lane().filter(|(_, part)| part.lane.is_some());
                let empty = lane.is_some_and(|(id, _)| self.empty_inner_pool(id));
                if cmd == Undo {
                    self.session.undo();
                } else {
                    self.session.redo();
                }
                self.page = active_id
                    .and_then(|id| {
                        self.session
                            .pages()
                            .iter()
                            .position(|p| p.diagram_id() == Some(id.as_str()))
                    })
                    .unwrap_or_else(|| self.page.min(self.session.pages().len() - 1));
                self.cursor.link = None;
                self.cursor.offer = None;
                self.cursor.bend = None;
                self.cursor.held = None;
                self.cursor.pick = None;
                if let Some((page, ids)) = tag_selection {
                    self.page = page;
                    self.select_these(ids);
                } else if count != self.session.pages().len() {
                    self.cursor = Cursor::default();
                } else if let Some((id, part)) = lane {
                    self.restore_lane_selection(id, part.pool, empty);
                }
            }
            Select | Connect => {
                self.brush = None;
                self.cursor = Cursor {
                    connecting: cmd == Connect,
                    ..Default::default()
                }
            }
            CreateSubpage => {
                let next = self.session.pages().len() + 1;
                let name = if self.rtl {
                    format!("صفحة فرعية {next}")
                } else {
                    format!("Sub-page {next}")
                };
                let back = if self.rtl {
                    "العودة إلى الصفحة الأم"
                } else {
                    "Back to parent page"
                };
                self.page = self.session.create_subpage(
                    page,
                    &self.cursor.nodes,
                    &self.chosen(),
                    &name,
                    back,
                )?;
                self.cursor = Cursor::default();
            }
            AddPage => {
                let p = self.active();
                let name = format!("Page {}", self.session.pages().len() + 1);
                self.page = self.session.add_page(&name, p.width, p.height)?;
                self.cursor = Cursor::default();
            }
            DeletePage => {
                self.session.delete_page(page)?;
                self.page = self.page.min(self.session.pages().len() - 1);
                self.cursor = Cursor::default();
            }
            Remove => {
                // What is locked stays.
                if !self.cursor.fixed.is_empty() || self.drop_grip()? || self.drop_label()? {
                    return Ok(());
                }
                if !self.cursor.more.is_empty() && !self.cursor.nodes.is_empty() {
                    self.session
                        .remove_cells(page, &self.cursor.nodes, &self.cursor.more)?;
                } else if self.cursor.edge.is_some() {
                    self.session.delete_edges(page, &self.chosen())?;
                } else {
                    self.session.remove_selection(page, &self.cursor.nodes)?;
                    // An empty cell is there to be written in.
                    if self.in_cell() {
                        return Ok(());
                    }
                }
                self.cursor = Cursor::default();
            }
            UmlAssociation => return self.apply_uml(rosoom_core::edit::UmlLine::Association),
            UmlDirected => return self.apply_uml(rosoom_core::edit::UmlLine::Directed),
            UmlAggregation => return self.apply_uml(rosoom_core::edit::UmlLine::Aggregation),
            UmlComposition => return self.apply_uml(rosoom_core::edit::UmlLine::Composition),
            UmlGeneralization => return self.apply_uml(rosoom_core::edit::UmlLine::Generalization),
            UmlRealization => return self.apply_uml(rosoom_core::edit::UmlLine::Realization),
            UmlDependency => return self.apply_uml(rosoom_core::edit::UmlLine::Dependency),
            UmlCall => return self.apply_uml(rosoom_core::edit::UmlLine::Call),
            UmlAsync => return self.apply_uml(rosoom_core::edit::UmlLine::Async),
            UmlReply => return self.apply_uml(rosoom_core::edit::UmlLine::Reply),
            UmlTransition => return self.apply_uml(rosoom_core::edit::UmlLine::Transition),
            UmlFlow => return self.apply_uml(rosoom_core::edit::UmlLine::Flow),
            UmlLink => return self.apply_uml(rosoom_core::edit::UmlLine::Link),
            UmlContainment => return self.apply_uml(rosoom_core::edit::UmlLine::Containment),
            ColumnAdd | ColumnRemove | ColumnLeft | ColumnRight | CellMerge | CellSplit
            | RowHeader | RowFill | ColumnFill => return self.grid_command(cmd),
            RowAdd | RowRemove | RowUp | RowDown | RowSort => return self.row_command(cmd),
            Front | Forward | Backward | Back => {
                let order = match cmd {
                    Front => Order::Front,
                    Forward => Order::Forward,
                    Backward => Order::Backward,
                    _ => Order::Back,
                };
                self.session.order_nodes(page, &self.cursor.nodes, order)?;
            }
            GapsAcross | GapsDown | CentresAcross | CentresDown => {
                let how = match cmd {
                    GapsAcross => Spread::GapsAcross,
                    GapsDown => Spread::GapsDown,
                    CentresAcross => Spread::CentresAcross,
                    _ => Spread::CentresDown,
                };
                self.session.spread_nodes(page, &self.cursor.nodes, how)?;
            }
            SameWidth | SameHeight | SameSize => {
                let sides = (cmd != SameHeight, cmd != SameWidth);
                self.session.match_size(page, &self.cursor.nodes, sides)?;
            }
            FlipAcross | FlipDown | TurnLeft | TurnRight => {
                let motion = match cmd {
                    FlipAcross => Motion::FlipAcross,
                    FlipDown => Motion::FlipDown,
                    TurnLeft => Motion::TurnLeft,
                    _ => Motion::TurnRight,
                };
                self.session.stir_nodes(page, &self.cursor.nodes, motion)?;
            }
            ToggleMath => {
                let next = !self.session.page_math(page);
                self.session.set_page_math(page, next)?;
                self.spelling.invalidate_wave();
                tracing::info!(page, math = next, "toggled mathematical typesetting");
            }
            _ => {
                let op = match cmd {
                    Left => AlignOp::Left,
                    Center => AlignOp::CenterH,
                    Right => AlignOp::Right,
                    Top => AlignOp::Top,
                    Middle => AlignOp::MiddleV,
                    Bottom => AlignOp::Bottom,
                    _ => bail!("unknown command"),
                };
                self.session.align_nodes(page, &self.cursor.nodes, op)?;
            }
        }
        Ok(())
    }

    fn origin(&self) -> Option<(usize, u64)> {
        self.cursor
            .edge
            .or_else(|| self.cursor.nodes.last().copied())
            .map(|id| (self.page, id))
    }

    /// Commits every pending draft. Drafts that fail validation stay pending so
    /// they keep the editor dirty; the first failure is returned.
    fn flush(&mut self) -> Result<()> {
        let mut result = self.finish_typing().and(self.finish_crop());
        for edit in std::mem::take(&mut self.pending) {
            if Some(edit.origin) != self.origin() {
                continue;
            }
            let done = if edit.field == Field::TextSize {
                self.edit_words(edit.words.clone(), edit.field, &edit.value)
            } else {
                self.edit(edit.field, &edit.value)
            };
            if let Err(error) = done {
                self.pending.push(edit);
                if result.is_ok() {
                    result = Err(error);
                }
            }
        }
        result
    }

    /// An edit from the panel. What is typed into a label is one step to undo.
    fn edit(&mut self, field: Field, value: &str) -> Result<()> {
        if matches!(field, Field::Label | Field::Title | Field::Subtitle) {
            // The label is written here now, and no longer on its shape.
            self.cursor.writing = None;
        }
        let before = self.session.revision();
        let written = Written {
            field,
            page: self.page,
            shape: self.node().map(|n| n.id),
            edge: self.cursor.edge,
            label: self.shown_label(),
        };
        self.edit_one(field, value)?;
        if matches!(field, Field::Label | Field::Title | Field::Subtitle) {
            if self.cursor.typed == Some((written, before)) {
                self.session.join_undo();
            }
            self.cursor.typed = Some((written, self.session.revision()));
        }
        Ok(())
    }

    fn edit_one(&mut self, field: Field, value: &str) -> Result<()> {
        let page = self.page;
        let s = self.selection();
        if field == Field::Outline {
            let digits = value.trim().trim_start_matches('#');
            ensure!(
                digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()),
                "outline color"
            );
            let [_, r, g, b] = u32::from_str_radix(digits, 16)?.to_be_bytes();
            return self.paint(Field::Stroke, [r, g, b, 255]);
        }
        if matches!(field, Field::Title | Field::Subtitle) {
            let node = self.node().context("select node")?;
            let (title, subtitle) = if field == Field::Title {
                (value, s.subtitle.as_str())
            } else {
                (s.first_line.as_str(), value)
            };
            let label = if subtitle.is_empty() {
                title.to_owned()
            } else {
                format!("{title}\n{subtitle}")
            };
            return self.session.set_node_label(page, node.id, label, node.rtl);
        }
        if matches!(field, Field::Label | Field::Direction) {
            let (label, rtl) = if field == Field::Label {
                let rtl = if let Some(n) = self.node() {
                    n.rtl
                } else {
                    self.drawn_edge()
                        .and_then(|e| e.label_rtl(self.shown_label()))
                };
                (value.to_owned(), rtl)
            } else {
                (s.label.to_string(), Some(value == "rtl"))
            };
            if let Some(id) = self.cursor.edge {
                ensure!(self.cursor.more.is_empty(), "several connectors");
                return self
                    .session
                    .set_label(page, id, self.shown_label(), label, rtl);
            }
            return self.session.set_node_label(
                page,
                self.node().context("select node")?.id,
                label,
                rtl,
            );
        }
        if matches!(
            field,
            Field::Font | Field::TextSize | Field::TextAlign | Field::TextAnchor
        ) {
            return self.edit_letters(field, value);
        }
        ensure!(!s.text_box || field != Field::Weight, "text has no stroke");
        if self.cursor.edge.is_some() {
            return self.edit_look(field, value);
        }
        let num = value.trim().parse::<f32>()?;
        ensure!(num.is_finite(), "finite number required");
        let n = self.node().context("select node")?;
        let id = n.id;
        let mut b = n.bounds;
        if matches!(field, Field::X | Field::Y) && self.is_placed() {
            return Ok(());
        }
        if self.cursor.nodes.len() > 1 && matches!(field, Field::X | Field::Y) {
            let b = self
                .active()
                .selection_bounds(&self.cursor.nodes)
                .context("selection")?;
            let (dx, dy) = if field == Field::X {
                (num - b.x, 0.)
            } else {
                (0., num - b.y)
            };
            return self
                .session
                .move_selection(page, &self.cursor.nodes, dx, dy);
        }
        match field {
            Field::Radius => return self.session.set_radius(page, id, num),
            Field::X => b.x = num,
            Field::Y => b.y = num,
            Field::Width => {
                if n.keeps_ratio() && b.w > 0. {
                    b.h *= num / b.w;
                }
                b.w = num;
            }
            Field::Height => {
                if n.keeps_ratio() && b.h > 0. {
                    b.w *= num / b.h;
                }
                b.h = num;
            }
            Field::Rotation => {
                ensure!(
                    !self
                        .active()
                        .nodes
                        .iter()
                        .any(|n| n.group && self.cursor.nodes.contains(&n.id)),
                    "ungroup before rotating"
                );
                return self.session.rotate_nodes(page, &self.cursor.nodes, num);
            }
            Field::Weight => return self.session.set_node_style(page, id, None, None, Some(num)),
            _ => bail!("unknown field"),
        }
        self.session.resize_node(page, id, b)
    }

    fn paint(&mut self, field: Field, c: Color) -> Result<()> {
        let page = self.page;
        if field == Field::Ink {
            return self.retype(rosoom_core::edit::Retype::Color(c));
        }
        if self.cursor.edge.is_some() {
            return self.wear(&[rosoom_core::edit::Restyle::Color(c)]);
        }
        if self.cursor.nodes.len() > 1 && field == Field::Stroke {
            return self
                .session
                .set_selection_stroke(page, &self.cursor.nodes, c);
        }
        let node = self.node().context("select node")?;
        ensure!(node.kind != NodeKind::TextBox, "text only supports ink");
        let id = node.id;
        match field {
            Field::Fill => {
                self.session
                    .set_node_style(page, id, Some((c[3] > 0).then_some(c)), None, None)
            }
            Field::Stroke => self.session.set_node_style(page, id, None, Some(c), None),
            _ => bail!("unknown swatch"),
        }
    }

    /// A press on the drawing that selects, moves or resizes.
    fn select_down(&mut self, ui: &EditorWindow, p: Point, shift: bool) -> Result<()> {
        let page = self.page;
        let scale = ui.get_scale().max(0.05);
        let tolerance = 6. / scale;
        self.cursor.marquee = None;
        self.cursor.fixed.clear();
        self.cursor.deeper = None;
        self.cursor.others.take();
        self.cursor.stand_in = None;
        self.cursor.duplicate = ui.get_duplicate_drag();
        let hit = self.session.hit_test_node(page, p.0, p.1);
        // A line drawn across a shape or inside a container can be picked there.
        // Where it only meets its own shape, the shape is meant.
        let across = |page: &DiagramPage, line: u64| {
            page.edges.iter().any(|e| {
                e.id == line
                    && ![e.from_node, e.to_node]
                        .iter()
                        .any(|t| t.is_some_and(|(id, _)| Some(id) == hit))
            })
        };
        let near = self.line_at(p, 3. / scale);
        let line = near
            .filter(|_| hit.is_some() && (!shift || self.cursor.nodes.is_empty()))
            .map(|(id, _)| id)
            .filter(|id| across(self.active(), *id));
        // The same for one that is locked, or its label: a click picks it.
        let fixed = !shift
            && near.is_none()
            && self
                .fixed_line(p, 3. / scale)
                .is_some_and(|id| across(self.active(), id));
        let hit = hit.filter(|_| !fixed);
        let picked = hit
            .filter(|_| line.is_none())
            .map(|id| self.table_pick(id, shift));
        let hit = picked.map(|(id, _)| id);
        if !self.cursor.duplicate
            && self.cursor.nodes.len() == 1
            && let Some(n) = self.node()
            && !n.group
        {
            let mut drag = Drag::begin(n, p, tolerance);
            if drag.handle != (0., 0.) {
                // Shift turns the lock around for once.
                drag.even = n.keeps_ratio() != shift;
                self.cursor.drag = Some(drag);
                return Ok(());
            }
        }
        if !shift && !hit.is_some_and(|id| self.cursor.nodes.contains(&id)) {
            self.cursor.nodes.clear();
        }
        self.cursor.label = None;
        self.cursor.grip = None;
        // Shift adds a line to other lines, but never lines to shapes.
        if shift && hit.is_none() && self.cursor.nodes.is_empty() {
            let line = line.or_else(|| self.line_at(p, 8. / scale).map(|(id, _)| id));
            if let Some(id) = line {
                self.toggle_line(id);
            } else {
                self.cursor.marquee = Some(p);
            }
            return Ok(());
        }
        self.cursor.edge = None;
        self.cursor.more.clear();
        if let Some(id) = hit {
            if shift && self.cursor.nodes.contains(&id) {
                self.cursor.nodes.retain(|v| *v != id);
            } else {
                if !self.cursor.nodes.contains(&id) {
                    self.cursor.nodes.push(id);
                }
                if !shift {
                    self.cursor.deeper = picked.and_then(|(_, deeper)| deeper);
                    let bounds = self
                        .active()
                        .visible_selection_bounds(&self.cursor.nodes)
                        .context("selection")?;
                    self.cursor.drag = Some(Drag {
                        origin: p,
                        bounds,
                        handle: (0., 0.),
                        angle: 0.,
                        even: false,
                    });
                }
            }
        } else if !shift && !fixed {
            self.cursor.edge = self.line_at(p, 8. / scale).map(|(id, _)| id);
        }
        if hit.is_none() && self.cursor.edge.is_none() {
            self.cursor.marquee = Some(p);
            if !shift {
                self.cursor.fixed = self.fixed_at(p, 3. / scale).into_iter().collect();
            }
        }
        Ok(())
    }

    fn pointer(&mut self, ui: &EditorWindow, phase: Gesture, p: Point, shift: bool) -> Result<()> {
        if self.brush_pointer(ui, phase, p)? {
            return Ok(());
        }
        let page = self.page;
        match phase {
            Gesture::Down => {
                if !self.link_down(ui, p, shift)? {
                    self.select_down(ui, p, shift)?;
                    // A line can be shaped with the press that selects it.
                    if !shift && !self.cursor.duplicate {
                        self.bend_down(ui, p);
                    }
                }
            }
            Gesture::Double => {
                self.cursor.held = None;
                if !self.bend_double(ui, p)? && !self.cursor.connecting && !self.label_double(ui, p)
                {
                    // A locked line there is not the shape behind it.
                    let _ = self.cursor.fixed.is_empty()
                        && (self.cell_double(p) || self.shape_double(p));
                }
            }
            // Answered before the drawing is synced.
            Gesture::Drag | Gesture::Hover | Gesture::Leave => {}
            Gesture::Cancel => {
                self.link_cancel(ui)?;
                self.cursor.drag = None;
                self.cursor.marquee = None;
            }
            Gesture::Up => {
                if self.link_up(ui, p, shift)? {
                    return Ok(());
                }
                if let Some((x, y)) = self.cursor.marquee.take() {
                    if (x, y) != p {
                        // Drawn across it, not a click on it.
                        self.cursor.fixed.clear();
                    }
                    let rect = Box2::new(x.min(p.0), y.min(p.1), (p.0 - x).abs(), (p.1 - y).abs());
                    let page = self.active();
                    let available: std::collections::HashSet<_> =
                        page.selectable().into_iter().collect();
                    let add: Vec<_> = page
                        .nodes
                        .iter()
                        .filter(|n| {
                            available.contains(&n.id)
                                && rect.contains(n.bounds.x, n.bounds.y)
                                && rect.contains(n.bounds.x + n.bounds.w, n.bounds.y + n.bounds.h)
                                && !self.cursor.nodes.contains(&n.id)
                        })
                        .map(|n| n.id)
                        .collect();
                    if add.is_empty() && self.cursor.nodes.is_empty() {
                        // No shapes in it: the lines that lie in it whole.
                        let open: std::collections::HashSet<_> =
                            self.open_edges().into_iter().collect();
                        let chosen = self.chosen();
                        let inside: Vec<_> = self
                            .routes()
                            .iter()
                            .filter(|r| {
                                open.contains(&r.id)
                                    && !chosen.contains(&r.id)
                                    && r.points.iter().all(|(x, y)| rect.contains(*x, *y))
                            })
                            .map(|r| r.id)
                            .collect();
                        // A click keeps what it picked, such as a locked shape.
                        if !inside.is_empty() {
                            self.choose(chosen.into_iter().chain(inside));
                        }
                        return Ok(());
                    }
                    if !add.is_empty() {
                        // Shapes and lines are not selected together.
                        self.cursor.edge = None;
                        self.cursor.more.clear();
                        self.cursor.label = None;
                        self.cursor.grip = None;
                    }
                    self.cursor.nodes.extend(add);
                }
                if let Some(drag) = self.cursor.drag.take()
                    && let Some(&id) = self.cursor.nodes.last()
                {
                    if p == drag.origin
                        && self.cursor.nodes.len() > 1
                        && let Some(hit) = self.session.hit_test_node(page, p.0, p.1)
                    {
                        self.cursor.nodes = vec![self.table_pick(hit, true).0];
                        return Ok(());
                    }
                    let b = self.guided(ui, drag, p);
                    if b == drag.bounds
                        && drag.handle == (0., 0.)
                        && let Some(part) = self.cursor.deeper.take()
                    {
                        self.cursor.nodes = vec![part];
                        return Ok(());
                    }
                    if b != drag.bounds {
                        if drag.handle == (0., 0.) {
                            let delta = (b.x - drag.bounds.x, b.y - drag.bounds.y);
                            if self.cursor.duplicate
                                && (self.drop_copy(delta.1)? || self.drop_lane_copy(delta)?)
                            {
                                return Ok(());
                            }
                            if self.cursor.duplicate {
                                self.cursor.nodes = self.session.duplicate_selection(
                                    page,
                                    ui.get_layer() as usize,
                                    &self.cursor.nodes,
                                    None,
                                    delta,
                                )?;
                            } else {
                                self.session.move_selection(
                                    page,
                                    &self.cursor.nodes,
                                    delta.0,
                                    delta.1,
                                )?;
                            }
                        } else {
                            self.session.resize_node(page, id, b)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn has_active_edit(&self) -> bool {
        !self.pending.is_empty()
            || self.cursor.drag.is_some()
            || self.cursor.link.is_some()
            || self.cursor.bend.is_some()
            || self.cursor.held.is_some()
            || self.cursor.typing.is_some()
            || self.cursor.crop.is_some()
    }

    fn output_copy(&self, ui: &EditorWindow) -> Option<DiagramSession> {
        let rows = ui.get_layers();
        if rows.iter().all(|l| l.included != l.hidden) {
            return None;
        }
        let included: Vec<_> = rows.iter().map(|l| l.included).collect();
        Some(self.session.output_layers(self.page, &included))
    }

    fn layer_action(&mut self, w: &EditorWindow, i: usize, action: i32, name: &str) -> Result<()> {
        let page = self.page;
        let mut active = i;
        let mut clear = true;
        let status = match action {
            3 | 4 => {
                active = if action == 3 {
                    i + 1
                } else {
                    i.checked_sub(1).context("first layer")?
                };
                self.session.reorder_layer(page, i, active)?;
                ("Layer reordered", "تغير ترتيب الطبقات")
            }
            5 => {
                active = self.session.duplicate_layer(page, i)?;
                ("Layer duplicated", "تم تكرار الطبقة")
            }
            6 => {
                let (nodes, lines) = self.active().layer_selection(i);
                if nodes.is_empty() {
                    self.choose(lines);
                } else {
                    self.cursor = Cursor {
                        nodes,
                        more: lines,
                        ..Default::default()
                    };
                }
                clear = false;
                ("Layer contents selected", "تم تحديد عناصر الطبقة")
            }
            7 => {
                let lines = self.chosen();
                self.session
                    .move_to_layer(page, i, &self.cursor.nodes, &lines)?;
                clear = false;
                ("Selection moved", "تم نقل التحديد")
            }
            8 => {
                self.session.delete_layer(page, i, None)?;
                active = i.min(self.active().layers.len() - 1);
                ("Layer and contents deleted", "تم حذف الطبقة ومحتواها")
            }
            9 => {
                let target = w.get_layer() as usize;
                self.session.delete_layer(page, i, Some(target))?;
                active = target - usize::from(target > i);
                ("Layers merged", "تم دمج الطبقتين")
            }
            10 => {
                let rows = w.get_layers();
                let mut row = rows.row_data(i).context("layer")?;
                row.included = !row.included;
                let status = if row.included {
                    ("Included in export and print", "ضمن التصدير والطباعة")
                } else {
                    (
                        "Excluded from export and print",
                        "مستبعدة من التصدير والطباعة",
                    )
                };
                rows.set_row_data(i, row);
                active = w.get_layer() as usize;
                clear = false;
                status
            }
            _ => {
                let mut layer =
                    self.active()
                        .layers
                        .get(i)
                        .cloned()
                        .unwrap_or(rosoom_core::edit::Layer {
                            name: String::new(),
                            locked: false,
                            hidden: false,
                        });
                match action {
                    1 => layer.hidden = !layer.hidden,
                    2 => layer.locked = !layer.locked,
                    _ => layer.name = name.to_owned(),
                }
                self.session.change_layer(page, i, layer)?;
                ("Layer updated", "تم تحديث الطبقة")
            }
        };
        if clear {
            self.cursor = Cursor::default();
        }
        w.set_layer(active as i32);
        w.set_route_status(if w.get_rtl() { status.1 } else { status.0 }.into());
        Ok(())
    }

    fn write(&mut self, ui: &EditorWindow, path: &Path, export: bool) -> Result<()> {
        // The session holds none of a viewed drawing, so no file may come from it.
        ensure!(self.view.is_none(), "view only");
        if self
            .install_dir
            .as_deref()
            .is_some_and(|dir| crate::update::path_is_inside_dir(path, dir))
        {
            bail!("refusing to write inside managed installation directory");
        }
        let extension = output_extension(path);
        let bytes = match extension.as_str() {
            "html" if export => {
                rosoom_render::interactive_html(&self.session, ui.get_rtl())?.into_bytes()
            }
            ext if rosoom_core::policy::is_visio_extension(ext) => self.pack_visio()?,
            "svg" | "png" | "gif" | "jpg" | "jpeg" | "webp" if export => {
                self.export_pictures(ui, path, &extension)?;
                ui.set_dialog_open(false);
                ui.set_route_status(
                    if ui.get_rtl() {
                        "تم تصدير الصور"
                    } else {
                        "Pictures exported"
                    }
                    .into(),
                );
                return Ok(());
            }
            ext => match formats::Format::of(ext) {
                Some(format) => formats::write(&self.session, format, self.page)?,
                None => bail!("unsupported extension"),
            },
        };
        // No portable compare-and-replace primitive guards an existing path.
        // Publish the exact bytes we validated once, always to a fresh name.
        write::create_atomic(&bytes, path)?;
        if !export {
            let resolved = crate::update::resolve_against_cwd(path);
            self.session.mark_saved();
            self.is_in_file(maktab_kit::recovery::stamp(&bytes));
            self.saving.saved(resolved.clone(), bytes, &self.session);
            self.import_unshown.clear();
            self.import_notice = None;
            ui.set_can_replace(true);
            // Draw the page again only if a label shows the name of the file.
            if self.session.show_as(data::shown(Some(&resolved))) {
                self.rendered = None;
            }
            self.current_file = Some(resolved.clone());
            ui.invoke_remember_saved(resolved.to_string_lossy().as_ref().into());
            ui.set_doc_name(file_name(path).into());
            set_default_paths(ui, self);
        }
        ui.set_dialog_open(false);
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn document_read_limit() {
    let path = std::env::temp_dir().join(format!(
        "rosoom-size-{}-{}.drawio",
        std::process::id(),
        line!()
    ));
    let f = std::fs::File::create_new(&path).unwrap();
    let size = rosoom_core::MAX_DOCUMENT_BYTES as u64;
    f.set_len(size - 1).unwrap();
    assert_eq!(read_file(&path).unwrap().len() as u64, size - 1);
    f.set_len(size + 1).unwrap();
    let err = read_file(&path).unwrap_err();
    assert_eq!(err.to_string(), rosoom_core::FILE_TOO_LARGE);
    assert_eq!(f.metadata().unwrap().len(), size + 1);
    drop(f);
    std::fs::remove_file(path).unwrap();
}

fn read_file(path: &Path) -> Result<Vec<u8>> {
    rosoom_core::read_document(path)
}
fn file_name(path: &Path) -> &str {
    path.file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
}
fn rgba(c: slint::Color) -> Color {
    [c.red(), c.green(), c.blue(), c.alpha()]
}
/// Wire the Maktab-Kit title bar: window actions, suite switcher, command
/// field and Windows 11 Snap Layouts on the maximize button.
fn install_chrome(ui: &EditorWindow) {
    use maktab_kit::{commands, snap, suite, window};
    ui.set_installed(suite::installed_model(APP));
    let weak = ui.as_weak();
    ui.on_chrome(move |action| {
        if let Some(ui) = weak.upgrade() {
            window::act(&ui, &action);
        }
    });
    ui.on_launch(|index| suite::launch(APP, index));
    let weak = ui.as_weak();
    ui.on_filter_commands(move |items, query| {
        let items = match weak.upgrade() {
            Some(ui) if ui.get_view_only() => {
                let (pages, locked) = (ui.get_pages().row_count(), ui.get_file_locked());
                let shown =
                    |c: &PaletteItem| view_command(c.id, pages) || (locked && c.id == EDIT_LOCKED);
                model(items.iter().filter(shown))
            }
            Some(_) => model(items.iter().filter(|c| c.id != EDIT_LOCKED)),
            _ => items,
        };
        commands::filter(&items, &query, |c: &PaletteItem| {
            [c.ar.clone(), c.en.clone(), c.keys.clone()]
        })
    });
    snap::install(
        ui,
        snap::Hooks {
            rect: |ui: &EditorWindow| snap::ButtonRect {
                x: ui.get_maximize_x(),
                y: ui.get_maximize_y(),
                width: ui.get_maximize_width(),
                height: ui.get_maximize_height(),
            },
            state: |ui: &EditorWindow, hovered, pressed| {
                ui.set_maximize_hovered(hovered);
                ui.set_maximize_pressed(pressed);
            },
            toggle: |ui: &EditorWindow| ui.invoke_chrome("maximize".into()),
            // The save, export and discard dialogs cover the whole window.
            covered: |ui: &EditorWindow| {
                ui.get_dialog_open()
                    || ui.get_confirm_close()
                    || ui.get_asking()
                    || !ui.get_save_warning().is_empty()
            },
        },
    );
}

/// The command that asks to edit a file marked for reading.
const EDIT_LOCKED: i32 = 102;

/// The entries of the command field that do something for a view-only drawing:
/// the pages panel, zoom, the search, appearance, language, updates, About and Open.
fn view_command(id: i32, pages: usize) -> bool {
    matches!(
        id,
        27..=29 | 32..=34 | 36 | 39 | 40 | 48 | 98..=99 | 173 | 200..=201
    ) || (id == 24 && pages > 1)
}

fn page_error(rtl: bool) -> &'static str {
    if rtl {
        "تعذّر عرض الصفحة المحددة."
    } else {
        "Could not display the selected page."
    }
}

/// Why a file was not opened, for the person who chose it.
fn open_error(said: &anyhow::Error, path: &Path, rtl: bool) -> String {
    let error = said.to_string();
    let limits = [rosoom_core::FILE_TOO_LARGE, rosoom_core::TOO_MANY_PARTS];
    if limits.contains(&error.as_str())
        && let Some((en, ar)) = error.split_once(" / ")
    {
        return if rtl { ar } else { en }.into();
    }
    // Isolate the name so its own direction cannot reorder the sentence.
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let why = Refusal::of(said).map_or(String::new(), |why| format!(" {}", why.reason(rtl)));
    if rtl {
        format!("تعذّر فتح «\u{2068}{name}\u{2069}».{why} بقي المخطط الحالي كما هو.")
    } else {
        format!("Could not open “\u{2068}{name}\u{2069}”.{why} The current diagram is unchanged.")
    }
}

/// A link of a drawing that a browser can open. Anything else, such as a
/// script, a local file or an address that hides its real host, is no link.
fn web_link(url: &str) -> Option<&str> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    let plain = |c: char| {
        c.is_alphanumeric()
            || (c.is_ascii_graphic() && !matches!(c, '"' | '<' | '>' | '\\' | '^' | '`'))
    };
    let web = scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http");
    (web && !host.is_empty() && !host.contains('@') && url.len() <= 2048 && url.chars().all(plain))
        .then_some(url)
}

/// Put another document in the window, or leave everything as it was when it
/// cannot be drawn. A viewed drawing passes its pages and an empty session.
fn replace_document(
    ui: &EditorWindow,
    editor: &mut Editor,
    session: DiagramSession,
    view: Option<Vec<Viewed>>,
    file: Option<&Path>,
) -> Result<()> {
    let (zoom, pan_x, pan_y) = (ui.get_zoom(), ui.get_pan_x(), ui.get_pan_y());
    let layer = ui.get_layer();
    let mut next = Editor::new(
        session,
        view,
        editor.install_dir.clone(),
        file.map(crate::update::resolve_against_cwd),
    );
    next.painter = editor.painter.clone();
    next.rows = editor.rows.clone();
    next.shapes = editor.shapes.clone();
    ui.set_error(Default::default());
    next.show_mode(ui);
    ui.set_layer(0);
    ui.invoke_fit();
    if let Err(err) = next.sync(ui) {
        editor.show_mode(ui);
        ui.set_layer(layer);
        ui.set_zoom(zoom);
        ui.invoke_pan_view(pan_x, pan_y);
        editor.sync(ui)?;
        if !editor.pending.is_empty() {
            ui.set_dirty(true);
            ui.set_can_undo(true);
        }
        return Err(err);
    }
    next.copies = std::mem::take(&mut editor.copies);
    *editor = next;
    data_links::forget(ui);
    editor.copies.other_document(None);
    ui.set_can_replace(false);
    ui.set_file_locked(false);
    ui.set_script_notice(Default::default());
    ui.set_script_notice_ar(Default::default());
    ui.set_compare_open(false);
    ui.set_compare_rows(Default::default());
    ui.set_compare_boxes(Default::default());
    ui.set_compare_header(Default::default());
    ui.set_compare_announcement(Default::default());
    clear_drag(ui);
    ui.set_carrying(false);
    ui.set_doc_name(file.map(file_name).unwrap_or_default().into());
    ui.set_simplified(editor.session.import_simplified());
    set_default_paths(ui, editor);
    Ok(())
}

/// Hide what is drawn over the page while a drag is under way.
fn clear_drag(ui: &EditorWindow) {
    ui.set_drag_box(Default::default());
    ui.set_drag_art(Default::default());
    ui.set_landing(Default::default());
    ui.set_marquee(Default::default());
    ui.set_guide_x(NO_GUIDE);
    ui.set_guide_y(NO_GUIDE);
    ui.set_measures(Default::default());
}

/// The names that Save as and Export begin with.
fn set_default_paths(ui: &EditorWindow, editor: &Editor) {
    let (file, dir) = (
        editor.current_file.as_deref(),
        editor.install_dir.as_deref(),
    );
    let beside = file.filter(|_| editor.saving.imported);
    let save = beside.and_then(|file| beside_import(file, dir));
    let save = save.unwrap_or_else(|| crate::update::default_document_path(false, file, dir));
    let save = formats::suggested(save, file);
    let export = crate::update::default_document_path(true, file, dir);
    ui.set_default_save_path(save.to_string_lossy().as_ref().into());
    ui.set_default_export_path(export.to_string_lossy().as_ref().into());
}

/// The diagram of another program is saved beside its file, with its name.
fn beside_import(file: &Path, install_dir: Option<&Path>) -> Option<PathBuf> {
    let stem = file.file_stem()?.to_str().filter(|stem| !stem.is_empty())?;
    let path = crate::update::resolve_against_cwd(&file.with_file_name(format!("{stem}.drawio")));
    let managed = install_dir.is_some_and(|dir| crate::update::path_is_inside_dir(&path, dir));
    (!managed && !path.exists()).then_some(path)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpenedKind {
    Document,
    NonReplaceableDocument,
    Template,
    Stencil,
}

fn build_unshown_by_page(page_count: usize, unshown: &[rosoom_core::Unshown]) -> Vec<[String; 2]> {
    (0..page_count)
        .map(|at| {
            let parts: Vec<_> = unshown.iter().filter(|part| part.page == at).collect();
            [false, true].map(|rtl| unshown::line(&parts, rtl))
        })
        .collect()
}

/// Ctrl+S writes into the file that `bytes` are from.
fn own_file(ui: &EditorWindow, editor: &mut Editor, file: &Path, bytes: Vec<u8>) {
    let stamp = maktab_kit::recovery::stamp(&bytes);
    editor.copies.other_document(Some(stamp));
    editor.saving = saving::Saving::opened(file, bytes, ui.get_rtl());
    ui.set_can_replace(saving::replaceable(file));
}

/// Open a file, for a start with a file and for the Open command. A drawing
/// the editor cannot take is shown view only.
///
/// A file marked as locked is shown view only too, until someone who was asked
/// wants to `edit` it.
fn show_file(
    ui: &EditorWindow,
    editor: &mut Editor,
    file: &Path,
    edit: bool,
) -> Result<OpenedKind> {
    let ext = output_extension(file);
    let bytes = read_file(file)?;
    let script_notice = rosoom_core::policy::ScriptNotice::detect(
        &bytes,
        (!ext.is_empty()).then_some(ext.as_str()),
    );
    let apply_policy = |ui: &EditorWindow, view_only: bool| {
        if !script_notice.is_empty() {
            tracing::info!(
                plugins = script_notice.plugins.len(),
                scripts = script_notice.scripts,
                vba_macros = script_notice.vba_macros,
                view_only,
                "detected inert plug-ins, scripts, or macros in opened file"
            );
            ui.set_script_notice(script_notice.message(false, view_only).into());
            ui.set_script_notice_ar(script_notice.message(true, view_only).into());
        }
    };
    if matches!(ext.as_str(), "vssx" | "vssm") {
        let stem = file
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Visio Stencil".into());
        let stencil = rosoom_core::read_visio_stencil(&stem, &bytes)?;
        ensure!(!stencil.masters.is_empty(), "empty Visio stencil");
        let switched_from_view = editor.view.is_some();
        if switched_from_view {
            replace_document(
                ui,
                editor,
                DiagramSession::new_blank(960., 640.)?,
                None,
                None,
            )?;
            ui.invoke_opened();
        }
        let count = stencil.masters.len();
        let has_macros = stencil.has_macros;
        let title = stencil.name.clone();
        let stencil_unshown = stencil.unshown.clone();
        editor.shapes.borrow_mut().load_stencil(stencil);
        if !stencil_unshown.is_empty() {
            let parts: Vec<_> = stencil_unshown.iter().collect();
            let lines = [false, true].map(|rtl| unshown::line(&parts, rtl));
            if editor.import_unshown.len() < editor.session.pages().len() {
                editor
                    .import_unshown
                    .resize(editor.session.pages().len(), Default::default());
            }
            if let Some(slot) = editor.import_unshown.get_mut(editor.page) {
                *slot = lines;
            }
            let [en, ar] = editor.page_unshown(editor.page);
            ui.set_unshown(en.into());
            ui.set_unshown_ar(ar.into());
        }
        apply_policy(ui, true);
        ui.set_shape_query(Default::default());
        ui.invoke_show_library(true);
        let status = match (ui.get_rtl(), has_macros) {
            (false, true) => format!(
                "Loaded stencil “\u{2068}{title}\u{2069}” ({count} shapes). Macros were not run."
            ),
            (true, true) => format!(
                "حُمّلت مكتبة الاستنسل «\u{2068}{title}\u{2069}» ({count} أشكال). لم تُشغّل وحدات الماكرو."
            ),
            (false, false) => {
                format!("Loaded stencil “\u{2068}{title}\u{2069}” ({count} shapes)")
            }
            (true, false) => {
                format!("حُمّلت مكتبة الاستنسل «\u{2068}{title}\u{2069}» ({count} أشكال)")
            }
        };
        ui.set_route_status(status.into());
        tracing::info!(
            masters = count,
            has_macros,
            switched_from_view,
            "loaded Visio stencil into Shapes panel"
        );
        return Ok(OpenedKind::Stencil);
    }

    // Those of the drawing that is open until now. Reading a file finds its own.
    rosoom_core::edit::forget_routes();

    if matches!(ext.as_str(), "vstx" | "vstm") {
        let doc = rosoom_core::parse_as(&bytes, &data::shown(None))?;
        ensure!(
            !doc.pages.is_empty() && doc.pages.iter().all(|p| p.visio.is_some()),
            "not a Visio template"
        );
        let has_macros = doc
            .unshown
            .iter()
            .any(|u| u.part == rosoom_core::Part::Macros)
            || rosoom_core::visio_has_macros(&bytes);
        let session = rosoom_render::edit_visio(doc.pages.iter())?;
        replace_document(ui, editor, session, None, None)?;
        apply_policy(ui, true);
        editor.import_unshown = build_unshown_by_page(doc.pages.len(), &doc.unshown);
        editor.saving.visio = bytes.starts_with(b"PK").then_some(bytes);
        editor.saving.visio_missing = doc.unshown.len();
        let [en, ar] = editor.page_unshown(editor.page);
        ui.set_unshown(en.into());
        ui.set_unshown_ar(ar.into());
        ui.set_can_replace(false);
        let status = match (ui.get_rtl(), has_macros) {
            (false, true) => "Template opened as a new diagram. Macros were not run.",
            (true, true) => "فُتح القالب كمخطط جديد. لم تُشغّل وحدات الماكرو.",
            (false, false) => "Template opened",
            (true, false) => "تم فتح القالب",
        };
        ui.set_route_status(status.into());
        tracing::info!(
            pages = doc.pages.len(),
            unshown = doc.unshown.len(),
            has_macros,
            "opened Visio template as untitled diagram"
        );
        return Ok(OpenedKind::Template);
    }

    let format = formats::Format::of(&ext);
    if format.is_some_and(formats::Format::is_open_document) {
        match DiagramSession::from_odg(&bytes) {
            // Everything in the file can be written back, but a template is for
            // new diagrams.
            Ok((session, unshown))
                if ext != "otg" && unshown.is_empty() && script_notice.is_empty() =>
            {
                let pages = session.pages().len();
                replace_document(ui, editor, session, None, Some(file))?;
                own_file(ui, editor, file, bytes);
                tracing::info!(pages, "opened OpenDocument drawing");
                return Ok(OpenedKind::Document);
            }
            Ok((session, unshown)) => {
                let page_count = session.pages().len();
                let template = ext == "otg";
                let named = (!template).then_some(file);
                replace_document(ui, editor, session, None, named)?;
                apply_policy(ui, true);
                editor.import_unshown = build_unshown_by_page(page_count, &unshown);
                editor.saving.visio_missing = unshown.len();
                let [en, ar] = editor.page_unshown(editor.page);
                ui.set_unshown(en.clone().into());
                ui.set_unshown_ar(ar.clone().into());
                ui.set_can_replace(false);
                let msg = match (template, ui.get_rtl()) {
                    (true, false) => "Template opened",
                    (true, true) => "تم فتح القالب",
                    (false, false) => en.as_str(),
                    (false, true) => ar.as_str(),
                };
                if !msg.is_empty() {
                    ui.set_route_status(msg.into());
                }
                tracing::info!(
                    pages = page_count,
                    unshown = unshown.len(),
                    template,
                    "opened editable OpenDocument drawing"
                );
                return Ok(if template {
                    OpenedKind::Template
                } else {
                    OpenedKind::NonReplaceableDocument
                });
            }
            Err(odg_err) => {
                // Fall back to view-only only if parse_as succeeds (e.g. coordinates > 50,000 px);
                // otherwise return the ODG error directly.
                if rosoom_core::parse_as(&bytes, &data::shown(Some(file))).is_err() {
                    return Err(odg_err);
                }
            }
        }
    }
    let mut locked = false;
    let edited = DiagramSession::from_drawio(&bytes).and_then(|session| {
        locked = session.locked() && !edit;
        ensure!(!locked, "locked for reading");
        replace_document(ui, editor, session, None, Some(file))
    });
    let Err(error) = edited else {
        apply_policy(ui, false);
        own_file(ui, editor, file, bytes);
        return Ok(OpenedKind::Document);
    };
    if !locked {
        match rosoom_core::import::import_diagram(&bytes, file.file_name().and_then(|s| s.to_str()))
        {
            Ok(Some(imported)) => {
                let notice_pair = imported.has_unsupported().then(|| {
                    [
                        imported.unsupported_notice(false),
                        imported.unsupported_notice(true),
                    ]
                });
                let status = imported.status_summary(ui.get_rtl());
                let source_name = imported.source.name_en();
                let pages_len = imported.session.pages().len();
                let omitted = imported.unsupported.len();
                let saved_back =
                    format.is_some_and(formats::Format::is_text) && imported.can_be_saved_back();
                replace_document(ui, editor, imported.session, None, Some(file))?;
                if let Some(pair) = notice_pair {
                    ui.set_unshown(pair[0].as_str().into());
                    ui.set_unshown_ar(pair[1].as_str().into());
                    editor.import_notice = Some(pair);
                }
                if saved_back {
                    own_file(ui, editor, file, bytes);
                }
                editor.saving.imported = true;
                set_default_paths(ui, editor);
                ui.set_route_status(status.into());
                apply_policy(ui, false);
                tracing::info!(
                    source = source_name,
                    pages = pages_len,
                    unsupported_categories = omitted,
                    saved_back,
                    "imported third-party diagram offline"
                );
                return Ok(if saved_back {
                    OpenedKind::Document
                } else {
                    OpenedKind::NonReplaceableDocument
                });
            }
            Ok(None) => {}
            Err(import_err)
                if matches!(
                    ext.as_str(),
                    "excalidraw"
                        | "graphml"
                        | "gliffy"
                        | "gon"
                        | "lucid"
                        | "rtb"
                        | "mmd"
                        | "mermaid"
                        | "dot"
                        | "gv"
                ) =>
            {
                return Err(import_err);
            }
            Err(_) => {}
        }
    }
    let (pages, unshown) = match rosoom_core::parse_as(&bytes, &data::shown(Some(file))) {
        Ok(doc) if !doc.pages.is_empty() => (doc.pages, doc.unshown),
        Err(parse_err) if matches!(ext.as_str(), "vsd" | "vsdx" | "vsdm") => {
            return Err(parse_err);
        }
        _ => return Err(error),
    };
    if (ext == "vsd" || rosoom_core::policy::is_visio_extension(&ext))
        && pages.iter().all(|p| p.visio.is_some())
        && let Ok(session) = rosoom_render::edit_visio(pages.iter())
        && replace_document(ui, editor, session, None, Some(file)).is_ok()
    {
        let replaceable_visio = matches!(ext.as_str(), "vsdx" | "vsdm");
        editor.trace_visio_connectors(if ext == "vsd" {
            "vsd"
        } else if ext == "vsdm" {
            "vsdm"
        } else {
            "vsdx"
        });
        editor.import_unshown = build_unshown_by_page(pages.len(), &unshown);
        let [en, ar] = editor.page_unshown(editor.page);
        ui.set_unshown(en.clone().into());
        ui.set_unshown_ar(ar.clone().into());
        if replaceable_visio {
            apply_policy(ui, false);
            own_file(ui, editor, file, bytes);
            editor.saving.visio_missing = unshown.len();
            tracing::info!(
                pages = pages.len(),
                unshown = unshown.len(),
                overlay = editor.saving.visio.is_some(),
                "opened editable Visio drawing"
            );
            return Ok(OpenedKind::Document);
        }
        apply_policy(ui, true);
        editor.saving.visio_missing = unshown.len();
        ui.set_can_replace(false);
        let msg = if ui.get_rtl() { &ar } else { &en };
        if !msg.is_empty() {
            ui.set_route_status(msg.as_str().into());
        }
        tracing::info!(
            pages = pages.len(),
            unshown = unshown.len(),
            "opened editable legacy binary Visio drawing"
        );
        return Ok(OpenedKind::NonReplaceableDocument);
    }
    // Parser errors can quote the document. Only record counts for view-only imports.
    tracing::debug!(
        pages = pages.len(),
        unshown = unshown.len(),
        locked,
        "opened view-only drawing"
    );
    let pages = pages.into_iter().enumerate().map(|(at, page)| {
        let parts: Vec<_> = unshown.iter().filter(|part| part.page == at).collect();
        Viewed {
            unshown: [false, true].map(|rtl| unshown::line(&parts, rtl)),
            ..Viewed::new(page)
        }
    });
    let stand_in = DiagramSession::new_blank(1., 1.)?;
    replace_document(ui, editor, stand_in, Some(pages.collect()), Some(file))?;
    apply_policy(ui, true);
    ui.set_file_locked(locked);
    let why = |rtl| Refusal::of(&error).map_or("", |why| why.reason(rtl));
    ui.set_refused(why(false).into());
    ui.set_refused_ar(why(true).into());
    let too_large = rosoom_render::is_too_much_work(&error);
    ui.set_too_large(too_large);
    tracing::debug!(too_large, "the editor did not take the drawing");
    Ok(OpenedKind::Document)
}

/// Open a blank editor or a file, with Ctrl+S saving in place.
pub fn editor(input: Option<&Path>) -> Result<EditorWindow> {
    editor_internal(input, None)
}

/// Open the production editor bound to an injected [`crate::update::UpdateBackend`]
/// for single-lifecycle integration testing.
pub fn editor_with_updater(
    input: Option<&Path>,
    config: maktab_kit::update::UpdateConfig,
    backend: Option<crate::update::UpdateBackend>,
) -> Result<EditorWindow> {
    editor_internal(input, Some((config, backend)))
}

type CustomUpdater = (
    maktab_kit::update::UpdateConfig,
    Option<crate::update::UpdateBackend>,
);

fn is_update_installing(flag: &AtomicBool, ui: &EditorWindow) -> bool {
    flag.load(Ordering::SeqCst) || ui.get_update_installing()
}

/// Nothing may change the document: an update is being installed, or the
/// drawing is view only. Every callback that edits or writes asks this first.
fn is_frozen(flag: &AtomicBool, ui: &EditorWindow) -> bool {
    ui.get_importing() || ui.get_view_only() || is_update_installing(flag, ui)
}

pub(crate) fn splice_preedit(base: &str, preedit: &str, anchor: i32, cursor: i32) -> String {
    with_composed(base, preedit, anchor, cursor).0
}

/// The text with `preedit` in place of what is selected, and the place after it.
fn with_composed(base: &str, preedit: &str, anchor: i32, cursor: i32) -> (String, usize) {
    fn clamp_char_boundary(s: &str, offset: i32) -> usize {
        if offset <= 0 {
            return 0;
        }
        let mut pos = (offset as usize).min(s.len());
        while pos > 0 && !s.is_char_boundary(pos) {
            pos -= 1;
        }
        pos
    }
    let a = clamp_char_boundary(base, anchor);
    let c = clamp_char_boundary(base, cursor);
    let (start, end) = if a <= c { (a, c) } else { (c, a) };
    let mut out = String::with_capacity(base.len() - (end - start) + preedit.len());
    out.push_str(&base[..start]);
    out.push_str(preedit);
    out.push_str(&base[end..]);
    (out, start + preedit.len())
}

/// The files the picker offers.
const OPEN_TYPES: &[&str] = &[
    "drawio",
    "dio",
    "xml",
    "svg",
    "png",
    "pdf",
    "vsdx",
    "vsdm",
    "vsd",
    "vstx",
    "vstm",
    "vssx",
    "vssm",
    "odg",
    "fodg",
    "otg",
    "html",
    "excalidraw",
    "graphml",
    "gliffy",
    "gon",
    "lucid",
    "rtb",
    "json",
    "mmd",
    "mermaid",
    "dot",
    "gv",
];

/// Open a file, optionally unlocking it or skipping backup recovery for a recent entry.
type OpenFile = Rc<dyn Fn(&Path, bool, bool)>;

/// The system's file picker and the file it returns.
fn wire_open(
    ui: &EditorWindow,
    state: &Rc<RefCell<Editor>>,
    installing: &Arc<AtomicBool>,
    catalog: &cloud_window::SharedCatalog,
    updates: &Rc<Option<crate::update::UpdateHandle>>,
) {
    let updates = updates.clone();
    let history = recent::install(ui, state.borrow().current_file.as_deref());
    let open: OpenFile = {
        let list = history.list.clone();
        let weak = ui.as_weak();
        let (state, installing, catalog) = (state.clone(), installing.clone(), catalog.clone());
        Rc::new(move |path, edit, from_recent| {
            let Some(w) = weak.upgrade() else { return };
            if is_update_installing(&installing, &w) {
                tracing::debug!("blocked open while update installation is in progress");
                return;
            }
            if !from_recent {
                crate::store::restore_missing(path);
            }
            let opened = show_file(&w, &mut state.borrow_mut(), path, edit);
            let kind = match opened {
                Ok(kind) => kind,
                Err(error) => {
                    tracing::warn!(
                        error = format!("{error:#}"),
                        "could not open the chosen file"
                    );
                    w.set_error(open_error(&error, path, w.get_rtl()).into());
                    return;
                }
            };
            if kind == OpenedKind::Stencil {
                return;
            }
            if kind == OpenedKind::Document
                && let Some(updates) = updates.as_ref()
            {
                updates.opened(path);
            }
            if matches!(
                kind,
                OpenedKind::Document | OpenedKind::NonReplaceableDocument
            ) {
                list.opened(path);
            }
            let has_sets = catalog.lock().unwrap().has_sets();
            if has_sets {
                w.invoke_apply_cloud_art();
            }
            let status = w.get_route_status();
            w.invoke_opened();
            if !status.is_empty() {
                w.set_route_status(status);
            }
            if kind == OpenedKind::Document {
                saving::offer(&w, &state);
                unsaved_copy::look_for_file(&w, &state);
            }
        })
    };
    let chosen = open.clone();
    ui.on_open_file(move |path| chosen(Path::new(path.as_str()), false, false));
    let copy_state = state.clone();
    let copy_window = ui.as_weak();
    let busy = installing.clone();
    ui.on_copy_visio(move || {
        let Some(w) = copy_window.upgrade() else {
            return;
        };
        if is_update_installing(&busy, &w) || !w.get_visio_copy_available() {
            return;
        }
        let mut editor = copy_state.borrow_mut();
        let Some(pages) = editor.view.as_ref() else {
            return;
        };
        let copy = rosoom_render::visio_copy(pages.iter().map(|v| v.page.as_ref()));
        let opened =
            copy.and_then(|session| replace_document(&w, &mut editor, session, None, None));
        drop(editor);
        if opened.is_ok() {
            w.invoke_opened();
            w.set_dirty(true);
        } else {
            let message = if w.get_rtl() {
                "تعذّر إنشاء نسخة ضمن حدود التحرير. بقي الرسم الأصلي مفتوحًا."
            } else {
                "The copy exceeds the editing limits. The original drawing is still open."
            };
            w.set_error(message.into());
        }
    });
    let (unlock, locked) = (open.clone(), state.clone());
    ui.on_edit_locked(move || {
        let file = locked.borrow().current_file.clone();
        if let Some(file) = file {
            unlock(&file, true, false);
        }
    });
    let state_import = state.clone();
    let open_import = open.clone();
    let weak = ui.as_weak();
    let state = state.clone();
    ui.on_pick_file(move || {
        let Some(w) = weak.upgrade() else { return };
        if w.get_from_recent() {
            w.set_from_recent(false);
            if let Some(path) = history.pending.take() {
                open(&path, false, true);
            }
            return;
        }
        let dropped = w.get_dropped_file();
        if !dropped.is_empty() {
            w.set_dropped_file(Default::default());
            open(Path::new(dropped.as_str()), false, false);
            return;
        }
        let folder = state.borrow().current_file.clone();
        let mut dialog = rfd::FileDialog::new()
            .set_parent(&w.window().window_handle())
            .add_filter(
                if w.get_rtl() {
                    "المخططات"
                } else {
                    "Diagrams"
                },
                OPEN_TYPES,
            );
        if let Some(folder) = folder.as_deref().and_then(Path::parent) {
            dialog = dialog.set_directory(folder);
        }
        w.set_picking(true);
        let picked = dialog.pick_file();
        w.set_picking(false);
        // An update may have asked about unsaved changes meanwhile. The user
        // answers that first.
        if let Some(path) = picked
            && !w.get_confirm_close()
        {
            open(&path, false, false);
        }
    });
    {
        let weak = ui.as_weak();
        ui.on_pick_import_file(move || {
            let Some(w) = weak.upgrade() else { return };
            let folder = state_import.borrow().current_file.clone();
            let mut dialog = rfd::FileDialog::new()
                .set_parent(&w.window().window_handle())
                .add_filter(
                    if w.get_rtl() {
                        "مخططات خارجية (Excalidraw, GraphML, Gliffy, Lucidchart, Miro, Mermaid, Graphviz)"
                    } else {
                        "Imported diagrams (Excalidraw, GraphML, Gliffy, Lucidchart, Miro, Mermaid, Graphviz)"
                    },
                    compare::IMPORT_PICKER_TYPES,
                );
            if let Some(folder) = folder.as_deref().and_then(Path::parent) {
                dialog = dialog.set_directory(folder);
            }
            w.set_picking(true);
            let picked = dialog.pick_file();
            w.set_picking(false);
            if let Some(path) = picked
                && !w.get_confirm_close()
            {
                open_import(&path, false, false);
            }
        });
    }
}

/// The print window, over the drawing as it is at that moment.
fn wire_print(ui: &EditorWindow, state: &Rc<RefCell<Editor>>, installing: &Arc<AtomicBool>) {
    let weak = ui.as_weak();
    let (state, installing) = (state.clone(), installing.clone());
    ui.on_print(move || {
        let Some(w) = weak.upgrade() else { return };
        if is_update_installing(&installing, &w) {
            return;
        }
        let (paper, suggested) = {
            let s = state.borrow();
            let file = s.current_file.as_deref();
            let title = match file.and_then(Path::file_stem) {
                Some(name) => name.to_string_lossy().into_owned(),
                None if w.get_rtl() => "مخطط".into(),
                None => "Diagram".into(),
            };
            let folder = crate::update::default_document_path(true, file, s.install_dir.as_deref());
            let suggested = folder.with_file_name(format!("{title}.pdf"));
            let paper = match &s.view {
                Some(pages) => {
                    // The colours of the file, also in the dark appearance.
                    let unshown = pages.iter().map(|p| p.unshown.clone()).collect();
                    let pages: Vec<_> = pages.iter().map(|p| p.page.clone()).collect();
                    let paper = print::Paper::viewed(&pages, s.page, title);
                    paper.map(|paper| paper.leaving_out(unshown))
                }
                None => {
                    let copy = s.output_copy(&w);
                    let shown = copy.as_ref().unwrap_or(&s.session);
                    let paper = print::Paper::new(shown, s.page, title);
                    paper.map(|paper| paper.with_diagram(&s.session))
                }
            };
            (paper, suggested)
        };
        match paper {
            Ok(paper) => print::open(&w, paper, suggested, Default::default()),
            Err(error) => {
                tracing::warn!(
                    error = format!("{error:#}"),
                    "the drawing could not be laid out for printing"
                );
                w.set_error(
                    if w.get_rtl() {
                        "تعذّرت طباعة هذا المخطط."
                    } else {
                        "Could not print this diagram."
                    }
                    .into(),
                );
            }
        }
    });
}

/// Show the whole address and ask, for a link that is not in the drawing. A
/// question the window already asks comes first. Either way it comes forward.
pub(crate) fn ask_to_open(ui: &EditorWindow, url: &str) {
    let busy = ui.global::<crate::PrintState>().get_open()
        || ui.get_dialog_open()
        || ui.get_confirm_close()
        || ui.get_asking()
        || ui.get_update_installing()
        || !ui.get_save_warning().is_empty();
    if let Some(url) = web_link(url).filter(|_| !busy) {
        ui.set_link_prompt(url.into());
    }
    bring_forward(ui);
}

/// The window has something to say, also when it is minimised or behind another one.
fn bring_forward(ui: &EditorWindow) {
    use slint::winit_030::WinitWindowAccessor;
    ui.window().with_winit_window(|window| {
        window.set_minimized(false);
        window.focus_window();
    });
}

fn editor_internal(
    input: Option<&Path>,
    custom_updater: Option<CustomUpdater>,
) -> Result<EditorWindow> {
    let ui = EditorWindow::new()?;
    fonts::use_fonts()?;
    install_chrome(&ui);
    crate::shared::install(&ui);
    ui.set_kubernetes_license(
        concat!(
            include_str!("../../packaging/KUBERNETES-LICENSE.txt"),
            "\n\n",
            include_str!("../../packaging/DICTIONARY-LICENSES.txt")
        )
        .into(),
    );
    ui.set_app_version(env!("CARGO_PKG_VERSION").into());
    style::wire_colours(&ui);
    ui.on_copy_version(|| clipboard::copy_version().is_ok());
    ui.global::<TextOps>()
        .on_splice_preedit(|base, preedit, anchor, cursor| {
            splice_preedit(base.as_str(), preedit.as_str(), anchor, cursor).into()
        });
    ui.global::<TextOps>()
        .on_with_composed(|base, preedit, anchor, cursor| {
            let (text, caret) = with_composed(&base, &preedit, anchor, cursor);
            ListEdit {
                done: true,
                text: text.into(),
                caret: caret as i32,
            }
        });
    ui.global::<TextOps>().on_list_key(label::list_key);
    let weak = ui.as_weak();
    ui.on_finish_composing(move || {
        if let Some(ui) = weak.upgrade() {
            crate::composing::finish(ui.window());
        }
    });
    maktab_kit::install_unsaved! { ui: ui, types: crate::editor }
    ui.global::<TextOps>().on_list_word(|text, at, on| {
        let to = label::list_word(&text, at.max(0) as usize, on);
        to.map_or(-1, |to| to as i32)
    });

    let install_dir = match &custom_updater {
        Some((cfg, _)) => Some(cfg.install_dir.clone()),
        None => crate::update::default_update_config()
            .ok()
            .map(|cfg| cfg.install_dir)
            .or_else(|| maktab_kit::update::default_install_dir("Rosoom").ok()),
    };
    let shapes = shape_window::wire(&ui);
    let mut first = Editor::new(
        DiagramSession::new_blank(960., 640.)?,
        None,
        install_dir,
        None,
    );
    first.shapes = shapes;
    let (send, painted) = std::sync::mpsc::sync_channel(1);
    let painter = Rc::new(Painter {
        ui: ui.as_weak(),
        send,
        busy: RefCell::new(None),
    });
    first.painter = Some(painter.clone());
    if let Some(file) = input {
        crate::store::restore_missing(file);
        set_default_paths(&ui, &first);
        first.sync(&ui)?;
        show_file(&ui, &mut first, file, false)?;
    } else {
        set_default_paths(&ui, &first);
        first.sync(&ui)?;
    }
    let state = Rc::new(RefCell::new(first));

    let installing = Arc::new(AtomicBool::new(false));
    let guards = {
        let (file, unsaved, dragging) = (state.clone(), state.clone(), state.clone());
        let window = ui.as_weak();
        crate::update::HostGuards {
            current_file: Box::new(move || file.borrow().current_file.clone()),
            has_unsaved_changes: Box::new(move || {
                let s = unsaved.borrow();
                s.session.is_dirty()
                    || !s.pending.is_empty()
                    || s.cursor.typing.is_some()
                    || s.crop_is_new()
            }),
            is_busy: Box::new(move || {
                let printing = window.upgrade().is_some_and(|ui| print_window::busy(&ui));
                printing || dragging.borrow().cursor.drag.is_some()
            }),
        }
    };
    let update_handle =
        crate::update::attach_editor(&ui, installing.clone(), guards, custom_updater);
    let update_handle = Rc::new(update_handle);

    {
        let handle = update_handle.clone();
        let weak = ui.as_weak();
        let state_lang = state.clone();
        let tell_packs = packs_ui::wire(&ui, &state, &installing);
        ui.on_refresh_language(move || {
            if let Some(h) = handle.as_ref() {
                h.refresh_language();
            }
            if let Some(w) = weak.upgrade() {
                if let Ok(mut s) = state_lang.try_borrow_mut() {
                    if w.get_rules_open() {
                        s.refresh_rules(&w, false);
                    }
                    if w.get_sheet_open() {
                        s.refresh_sheet_labels(&w);
                    }
                    if w.get_steps_open() {
                        let _ = s.refresh_steps(&w, false);
                    }
                    s.populate_compare_ui(&w);
                    if s.view.is_none() {
                        s.tell_link(&w);
                    }
                }
                tell_packs(&w);
                w.invoke_refresh_view();
            }
        });
    }

    {
        let weak = ui.as_weak();
        let state_close = state.clone();
        let installing_close = installing.clone();
        let handle_close = update_handle.clone();
        ui.window().on_close_requested(move || {
            if let Some(w) = weak.upgrade() {
                if handle_close
                    .as_ref()
                    .as_ref()
                    .is_some_and(|h| !h.may_close())
                {
                    tracing::debug!(
                        "blocking window close while update installation is in progress"
                    );
                    return slint::CloseRequestResponse::KeepWindowShown;
                }
                // A window that agreed to an update has nothing left to save.
                let agreed = is_update_installing(&installing_close, &w);
                // A job on its way to the printer: the print window asks first. So
                // does the window that asks where to save the PDF.
                if !agreed && (print_window::hold_close(&w) || print_window::busy(&w)) {
                    return slint::CloseRequestResponse::KeepWindowShown;
                }
                // What is changed in an open window belongs to the drawing. What cannot be
                // used stays there, with the reason.
                let brought = state_close.borrow_mut().take_brought();
                if !agreed && !w.invoke_settle_windows() {
                    state_close.borrow_mut().tell_refused(true);
                    bring_forward(&w);
                    return slint::CloseRequestResponse::KeepWindowShown;
                }
                // So does what is typed, composed or cropped.
                let saved = agreed || w.invoke_flush_composition();
                state_close.borrow_mut().tell_refused(!saved);
                if brought {
                    w.set_brought_in(true);
                }
                if !saved || w.get_dirty() || state_close.borrow().session.is_dirty() {
                    w.invoke_ask_unsaved(false);
                    bring_forward(&w);
                    return slint::CloseRequestResponse::KeepWindowShown;
                }
            }
            state_close.borrow_mut().close_copies();
            if let Some(h) = handle_close.as_ref() {
                h.shutdown();
            }
            rosoom_core::edit::forget_routes();
            slint::CloseRequestResponse::HideWindow
        });
    }
    {
        let weak = ui.as_weak();
        let installing_discard = installing.clone();
        let handle_discard = update_handle.clone();
        let state_discard = state.clone();
        ui.on_discard(move || {
            if let Some(w) = weak.upgrade() {
                if is_update_installing(&installing_discard, &w) {
                    tracing::debug!(
                        "blocking discard close while update installation is in progress"
                    );
                    return;
                }
                if w.get_asking_update() {
                    if let Some(h) = handle_discard.as_ref() {
                        h.discard_for_update();
                    }
                    return;
                }
                if w.get_opening() {
                    // The changes go only when another file has opened.
                    w.set_opening(false);
                    w.set_confirm_close(false);
                    w.invoke_focus_editor();
                    w.invoke_pick_file();
                    return;
                }
                state_discard.borrow_mut().close_copies();
                if let Some(h) = handle_discard.as_ref() {
                    h.shutdown();
                }
                rosoom_core::edit::forget_routes();
                let _ = w.hide();
            }
        });
    }

    // Capture the identity synchronously on input. A delayed focus callback
    // can only request a flush, never submit text against a new selection.
    let weak = ui.as_weak();
    let drafts = state.clone();
    let installing_stage = installing.clone();
    ui.on_stage_edit(move |field, value| {
        let Some(w) = weak.upgrade() else {
            return;
        };
        if is_frozen(&installing_stage, &w) {
            tracing::debug!("blocked stage_edit: installing an update or view only");
            return;
        }
        let mut s = drafts.borrow_mut();
        if let Some(origin) = s.origin() {
            // Replace this field's own draft; commit the others first. An invalid
            // draft in another field stays pending instead of being overwritten.
            s.pending.retain(|e| e.field != field);
            if s.flush().is_err() {
                w.set_error(
                    if w.get_rtl() {
                        "قيمة غير صالحة"
                    } else {
                        "Invalid value"
                    }
                    .into(),
                );
            }
            let words = s.written_words();
            s.pending.push(PendingEdit {
                origin,
                field,
                value,
                words,
            });
            w.set_dirty(true);
            w.set_can_undo(true);
        }
    });
    let weak = ui.as_weak();
    let drafts = state.clone();
    ui.on_drop_draft(move |field| {
        let mut s = drafts.borrow_mut();
        let before = s.pending.len();
        s.pending.retain(|e| e.field != field);
        let dropped = s.pending.len() < before;
        let Some(w) = weak.upgrade().filter(|_| dropped) else {
            return false;
        };
        w.set_error(Default::default());
        let _ = s.sync(&w);
        if !s.pending.is_empty() {
            w.set_dirty(true);
        }
        true
    });
    let weak = ui.as_weak();
    let drafts = state.clone();
    let installing_flush = installing.clone();
    ui.on_flush(move || {
        let Some(w) = weak.upgrade() else {
            return false;
        };
        if is_update_installing(&installing_flush, &w) {
            return false;
        }
        let mut s = drafts.borrow_mut();
        if s.pending.is_empty() && s.cursor.typing.is_none() {
            return true;
        }
        let waited = !s.pending.is_empty();
        // A label is seen as it is typed. The other fields wait for Enter.
        let has_values = s
            .pending
            .iter()
            .any(|edit| !matches!(edit.field, Field::Label | Field::Title | Field::Subtitle));
        let before = s.session.revision();
        let result = s.flush();
        if has_values && s.session.revision() != before {
            w.set_brought_in(true);
        }
        let synced = s.sync(&w);
        if synced.is_err() || result.is_err() {
            if !s.pending.is_empty() {
                w.set_dirty(true);
            }
            w.set_error(
                if w.get_rtl() {
                    "قيمة غير صالحة"
                } else {
                    "Invalid value"
                }
                .into(),
            );
            return false;
        }
        if waited {
            // What was said about them is over.
            w.set_error(Default::default());
        }
        true
    });

    let revised = state.clone();
    ui.on_revision(move || revised.borrow().session.revision() as i32);

    let weak = ui.as_weak();
    let cropped = state.clone();
    ui.on_finish_crop(move || {
        let Some(w) = weak.upgrade() else {
            return false;
        };
        let mut s = cropped.borrow_mut();
        if !s.crop_is_new() {
            return true;
        }
        let done = s.finish_crop();
        let is_shown = s.sync(&w).is_ok();
        if done.is_err() || !is_shown {
            w.set_error(
                if w.get_rtl() {
                    "تعذّر قصّ الصورة."
                } else {
                    "Could not crop the picture."
                }
                .into(),
            );
            return false;
        }
        true
    });

    macro_rules! bind {
        ($callback:ident,|$state:ident,$window:ident$(,$arg:ident)*| $body:expr)=>{
            {
                let weak=ui.as_weak();
                let state=state.clone();
                let installing=installing.clone();
                ui.$callback(move |$($arg),*|{
                    if let Some($window)=weak.upgrade(){
                        if is_frozen(&installing, &$window) {
                            tracing::debug!(callback = stringify!($callback), "blocked editor mutation: installing an update or view only");
                            return;
                        }
                        let $state=&mut *state.borrow_mut();
                        $window.set_error(Default::default());
                        $state.style_given = false;
                        $state.landed = None;
                        let result:Result<()>=match $state.flush() { Ok(()) => $body, Err(e) => Err(e) };
                        let long=result.as_ref().is_err_and(|e|e.is::<rosoom_core::label::TooLong>());
                        if $state.sync(&$window).is_err()||result.is_err(){
                            $window.set_error(if result.as_ref().is_err_and(|e| e.is::<rosoom_core::label::UnsafeEdit>()) {unsafe_label_edit($window.get_rtl())} else if long {too_long($window.get_rtl())} else if $window.get_rtl(){"تعذّر تنفيذ العملية. تحقّق من القيم أو اختر اسم ملف جديدًا."}else{"Could not complete the action. Check the values or choose a new filename."}.into());
                        }
                    }
                });
            }
        };
    }
    {
        // One worker and one completion per window. Coalesce wheel events and
        // discard obsolete pixels before touching the current page.
        let pending = painter.clone();
        let weak = ui.as_weak();
        let finish_state = state.clone();
        ui.on_zoom_ready(move || {
            let Ok((paint, result)) = painted.try_recv() else {
                return;
            };
            let cancelled = pending
                .busy
                .take()
                .is_some_and(|(c, _)| c.load(Ordering::Acquire));
            let Some(w) = weak.upgrade() else { return };
            let mut s = finish_state.borrow_mut();
            if s.view.is_some() {
                let again = s.view_painted(&w, (paint, result), cancelled);
                drop(s);
                if again {
                    w.invoke_refresh_view();
                }
                return;
            }
            if !w.get_zoom_preview() {
                return;
            }
            let current = s
                .rendered
                .as_ref()
                .is_some_and(|old| Arc::ptr_eq(&old.page, &paint.page))
                && paint.covers(w.get_raster_scale(), &w.get_crop());
            if current && let Ok((tiles, partial)) = result {
                w.set_partial_preview(partial);
                w.set_tiles(images(tiles));
                w.set_painted_scale(paint.scale);
                s.rendered = Some(paint);
                w.set_zoom_preview(false);
                // In the same step, or what is dragged would jump back to its
                // place for a moment.
                s.end_live(&w);
                s.follow_now(&w);
                return;
            }
            if !cancelled && current {
                // Do not retry a failed paint in an unbounded loop.
                w.set_zoom_preview(false);
                return;
            }
            drop(s);
            w.invoke_refresh_view();
        });

        let weak = ui.as_weak();
        let state = state.clone();
        ui.on_refresh_view(move || {
            if let Some(w) = weak.upgrade()
                && let Ok(mut s) = state.try_borrow_mut()
            {
                if s.view.is_some() {
                    let _ = s.sync(&w);
                    return;
                }
                let scale = w.get_raster_scale();
                let view = w.get_crop();
                if let Some(r) = s
                    .rendered
                    .as_ref()
                    .filter(|r| r.key == s.paint_key(&w, s.page))
                {
                    if r.covers(scale, &view) {
                        if w.get_zoom_preview() {
                            w.set_zoom_preview(false);
                            // Moving the page about comes here each time. What
                            // is dragged is shown already then.
                            if !s.live.is_on() {
                                s.follow_now(&w);
                            }
                        }
                        return;
                    }
                    if w.get_zoom_preview() {
                        let paint = Rendered {
                            key: r.key,
                            page: r.page.clone(),
                            scale,
                            area: with_margin(view, (r.page.width, r.page.height), scale),
                        };
                        if painter.start(paint, false) {
                            return;
                        }
                    }
                }
                let _ = s.sync(&w);
                if !s.pending.is_empty() {
                    w.set_dirty(true);
                    w.set_can_undo(true);
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = state.clone();
        let guard = installing.clone();
        ui.on_paper_action(move |action| {
            let Some(w) = weak.upgrade() else {
                return false;
            };
            if is_frozen(&guard, &w) || (action != 1 && !w.get_paper_open()) {
                return false;
            }
            let ok = state.borrow_mut().paper_action(&w, action).is_ok();
            if !ok {
                tracing::debug!(action, "page setup rejected");
            }
            w.set_paper_error(!ok);
            ok
        });
    }
    {
        let weak = ui.as_weak();
        let state = state.clone();
        let guard = installing.clone();
        ui.on_page_design(move |theme, index, dark, apply| {
            let Some(w) = weak.upgrade() else {return false;};
            if is_frozen(&guard,&w) {return false;}
            let mut editor = state.borrow_mut();
            w.set_design_message(Default::default());
            match editor.page_design(&w,theme,index,dark,apply) {
                Ok(true) => true,
                Ok(false) => {
                    w.set_design_message(if w.get_rtl() {"لا يوجد ما يمكن ترتيبه. اختر شكلين قابلين للتحرير أو أكثر، أو جرّب ترتيبًا آخر."} else {"Nothing to arrange. Select at least two editable shapes or try another layout."}.into());
                    false
                }
                Err(_) => {
                    w.set_design_message(if w.get_rtl() {"تعذّر تنفيذ التغيير. لم يتغيّر الرسم."} else {"Could not make this change. The diagram is unchanged."}.into());
                    false
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = state.clone();
        ui.on_refresh_theme(move || {
            if let Some(w) = weak.upgrade() {
                let s = &mut *state.borrow_mut();
                let _ = s.sync(&w);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = state.clone();
        let installing_adjust = installing.clone();
        ui.on_adjust_shape(move |name, value| {
            let Some(w) = weak.upgrade() else { return };
            if is_frozen(&installing_adjust, &w) {
                return;
            }
            let s = &mut *state.borrow_mut();
            let &[id] = s.cursor.nodes.as_slice() else {
                return;
            };
            let page = s.page;
            if !w
                .get_adjustments()
                .iter()
                .any(|a| a.key == name && a.current != value)
            {
                return;
            }
            let result = s
                .flush()
                .and_then(|()| s.session.set_shape_handle(page, id, name.as_str(), value))
                .and_then(|()| s.sync(&w));
            tracing::debug!(success = result.is_ok(), "shape adjustment");
            if result.is_err() {
                let _ = s.sync(&w);
                w.set_error(
                    if w.get_rtl() {
                        "تعذر تعديل الشكل."
                    } else {
                        "Could not adjust the shape."
                    }
                    .into(),
                );
            } else {
                w.set_error(Default::default());
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = state.clone();
        let installing_cmd = installing.clone();
        ui.on_command(move |cmd| {
            if let Some(w) = weak.upgrade() {
                if w.get_view_only() && !is_update_installing(&installing_cmd, &w) {
                    let s = &mut *state.borrow_mut();
                    match cmd {
                        Command::Comments => s.open_comments(&w),
                        Command::Find => s.open_find(&w),
                        // The box around what was found goes.
                        Command::Cancel if s.cursor.found.take().is_some() => {
                            let _ = s.sync(&w);
                        }
                        _ => {}
                    }
                    return;
                }
                if is_frozen(&installing_cmd, &w) {
                    tracing::debug!(?cmd, "blocked editor command: installing an update or view only");
                    return;
                }
                if cmd == Command::Paste && clipboard::picture_paste(&w, &state, &installing_cmd) {
                    return;
                }
                let s = &mut *state.borrow_mut();
                w.set_error(Default::default());
                s.style_given = false;
                s.landed = None;
                s.cursor.ink = None;
                let cropping = s.cursor.crop.is_some();
                let result = if cropping && cmd == Command::Cancel {
                    // Leave the picture as it was.
                    s.cursor.crop = None;
                    s.sync(&w)
                } else if cropping && cmd == Command::Crop {
                    s.flush().and_then(|()| s.sync(&w))
                } else {
                    s.flush()
                        .and_then(|()| s.execute_command_with(&w, cmd, DiagramPage::lower))
                };
                if result.is_err() {
                    let _ = s.sync(&w);
                    w.set_dirty(s.session.is_dirty());
                    w.set_can_undo(s.session.can_undo());
                    w.set_can_redo(s.session.can_redo());
                    let rtl = w.get_rtl();
                    let refused = result.as_ref().err().and_then(Refusal::of);
                    w.set_error(match refused.filter(|_| cmd == Command::Paste) {
                        Some(why) if rtl => format!("تعذّر اللصق. {}", why.reason(rtl)).into(),
                        Some(why) => format!("Could not paste. {}", why.reason(rtl)).into(),
                        None if rtl => {
                            "تعذّر تنفيذ العملية. تحقّق من القيم أو اختر اسم ملف جديدًا.".into()
                        }
                        None => {
                            "Could not complete the action. Check the values or choose a new filename."
                                .into()
                        }
                    });
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = state.clone();
        let installing = installing.clone();
        ui.on_open_source(move || {
            let Some(w) = weak.upgrade() else { return };
            if is_frozen(&installing, &w) {
                return;
            }
            let mut editor = state.borrow_mut();
            if editor.flush().and_then(|()| editor.sync(&w)).is_err() {
                w.set_error(page_error(w.get_rtl()).into());
                return;
            }
            let source = editor.session.diagram_source(editor.page);
            w.set_input_mode(false);
            w.set_diagram_mode(true);
            w.set_replacing_page(source.is_some());
            w.set_style_text(source.unwrap_or_default().into());
            w.set_style_problem("".into());
            w.set_style_open(true);
        });
    }
    {
        let weak = ui.as_weak();
        let state = state.clone();
        let installing = installing.clone();
        ui.on_visual_style(move |patch, name| {
            let Some(w) = weak.upgrade() else { return };
            if is_frozen(&installing, &w) || !w.get_selection().can_edit_style {
                return;
            }
            let mut editor = state.borrow_mut();
            let Some(cell) = editor.style_source() else {
                return;
            };
            let Some(raw) = editor.active().style_text(cell) else {
                return;
            };
            let next = format!("{raw};{patch}");
            match editor.apply_style(&w, &next) {
                Ok(()) => {
                    style::remember_colour(&w, &patch);
                    w.set_visual_notice(
                        if w.get_rtl() {
                            format!("طُبّق النمط {name}")
                        } else {
                            format!("Applied {name}")
                        }
                        .into(),
                    );
                }
                Err(problem) => w.set_error(problem.into()),
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = state.clone();
        let installing = installing.clone();
        ui.on_apply_style(move |text| {
            let Some(w) = weak.upgrade() else {
                return false;
            };
            if is_frozen(&installing, &w) {
                return false;
            }
            let done = if w.get_diagram_mode() {
                state.borrow_mut().apply_source(&w, &text)
            } else {
                state.borrow_mut().apply_style(&w, &text)
            };
            w.set_style_problem(done.as_ref().err().cloned().unwrap_or_default().into());
            done.is_ok()
        });
    }
    ui.on_input_summary(|text, table, ar| {
        match DiagramSession::preview_input(&text, table, ar) {
            Ok((n, e)) if ar => format!("{n} أشكال · {e} وصلات"),
            Ok((n, e)) => format!(
                "{n} {} · {e} {}",
                if n == 1 { "node" } else { "nodes" },
                if e == 1 { "edge" } else { "edges" }
            ),
            Err(e) => e.to_string(),
        }
        .into()
    });
    data::wire(&ui);
    bind!(on_tag_action, |s, w, op, tag| s.tag_action(
        &w,
        op,
        tag.trim()
    ));
    {
        let weak = ui.as_weak();
        let state = state.clone();
        ui.on_load_overview(move || {
            if let Some(w) = weak.upgrade()
                && let Some(frame) = state.borrow().rendered.as_ref()
            {
                overview(&w, &frame.page);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = state.clone();
        ui.on_find(move |query| {
            if let Some(w) = weak.upgrade() {
                state.borrow().show_found(&w, &query);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = state.clone();
        let installing = installing.clone();
        // A view-only drawing can be searched too.
        ui.on_go_to(move |key| {
            let Some(w) = weak.upgrade() else { return };
            if is_update_installing(&installing, &w) {
                return;
            }
            let s = &mut *state.borrow_mut();
            w.set_error(Default::default());
            s.style_given = false;
            // Nothing waits to be written in a view-only drawing.
            let ready = if s.view.is_some() { Ok(()) } else { s.flush() };
            if ready.and_then(|()| s.go_to(&w, &key)).is_err() {
                let _ = s.sync(&w);
                let text = if w.get_rtl() {
                    "تعذّر الانتقال إلى هذه النتيجة."
                } else {
                    "Could not go to this result."
                };
                w.set_error(text.into());
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = state.clone();
        let installing = installing.clone();
        ui.on_comment_action(move |op, i, j| {
            let Some(w) = weak.upgrade() else { return };
            if is_update_installing(&installing, &w) {
                return;
            }
            state.borrow_mut().comment_action(&w, op, i, j);
        });
    }
    {
        let weak = ui.as_weak();
        let state = state.clone();
        let installing = installing.clone();
        ui.on_apply_data(move || {
            let Some(w) = weak.upgrade() else {
                return false;
            };
            if is_frozen(&installing, &w) {
                return false;
            }
            let done = state.borrow_mut().apply_data(&w);
            w.set_data_problem(done.as_ref().err().cloned().unwrap_or_default().into());
            done.is_ok()
        });
    }
    templates::wire(&ui, state.clone());
    bind!(on_replace_shape, |s, w, key| s
        .session
        .change_shape(s.page, &s.cursor.nodes, &key)
        .map(|count| {
            w.set_route_status(
                match (w.get_rtl(), count) {
                    (false, 0) => "No shapes changed",
                    (false, 1) => "Shape changed",
                    (false, _) => "Shapes changed",
                    (true, 0) => "لم يتغير أي شكل",
                    (true, 1) => "تم تغيير الشكل",
                    (true, _) => "تم تغيير الأشكال",
                }
                .into(),
            );
        }));
    bind!(on_place_shape, |s, w, key, drag, x, y| s.place_shape(
        &w,
        &key,
        drag.then_some((x, y))
    ));
    bind!(on_unfold, |s, _w, index| s.open_sign(index));
    let catalog = cloud_window::wire(&ui);
    {
        let catalog = catalog.clone();
        bind!(on_apply_cloud_art, |s, _w| {
            catalog.lock().unwrap().apply(&mut s.session);
            s.rendered = None;
            Ok(())
        });
    }
    wire_open(&ui, &state, &installing, &catalog, &update_handle);
    org::wire(&ui, &state, &installing);
    steps_ui::wire(&ui, &state, &installing);
    sheet_ui::wire(&ui, &state, &installing);
    data_links::wire(&ui, &state, &installing);
    rules_ui::wire(&ui, &state, &installing);
    picture::wire(&ui, &state, &installing);
    unsaved::wire(&ui, &state);
    links::wire(&ui, &state);
    let shared_catalog = catalog.clone();
    wire_print(&ui, &state, &installing);
    libraries::wire(&ui, &state, &installing);
    let carry_catalog = catalog.clone();
    bind!(on_place_cloud, |s, w, index| (|| -> Result<()> {
        ensure!(
            s.active()
                .layers
                .get(w.get_layer() as usize)
                .is_some_and(|layer| layer.editable()),
            "layer is locked"
        );
        let id =
            catalog
                .lock()
                .unwrap()
                .place(&mut s.session, s.page, w.get_layer() as usize, index)?;
        s.select_new(id);
        Ok(())
    })());
    carry::wire(&ui, &state, &installing);
    bind!(on_lift, |s, w, what| s.lift(&w, &what, &carry_catalog));
    let carry_catalog = shared_catalog.clone();
    bind!(on_put_down, |s, w, x, y| s.put_down(
        &w,
        (x, y),
        &carry_catalog
    ));
    bind!(on_insert, |s, w, index| s.place(
        index,
        w.get_rtl(),
        w.get_layer() as usize
    ));
    bind!(on_layer_action, |s, w, index, action, name| s.layer_action(
        &w,
        index as usize,
        action,
        &name
    ));
    bind!(on_edit, |s, w, field, value| s.edit(field, &value));
    bind!(on_paint, |s, w, field, c| s.paint(field, rgba(c)));
    {
        let weak = ui.as_weak();
        let state = state.clone();
        let installing_page = installing.clone();
        ui.on_switch_page(move |index| {
            if let Some(w) = weak.upgrade() {
                if w.get_importing() || is_update_installing(&installing_page, &w) {
                    tracing::debug!("blocked switch_page while update installation is in progress");
                    return;
                }
                let s = &mut *state.borrow_mut();
                w.set_error(Default::default());
                s.style_given = false;
                let prev_page = s.page;
                let prev_cursor = s.cursor.clone();
                let target = index as usize;
                let result = s.flush().and_then(|()| {
                    if target < s.page_count() {
                        s.page = target;
                        s.cursor = Cursor::default();
                        if w.get_steps_open() {
                            w.set_steps_open(false);
                            w.set_step_status(Default::default());
                        }
                    }
                    s.sync(&w)
                });
                if result.is_err() {
                    s.page = prev_page;
                    s.cursor = prev_cursor;
                    let _ = s.sync(&w);
                    w.set_dirty(s.session.is_dirty());
                    w.set_can_undo(s.session.can_undo());
                    w.set_can_redo(s.session.can_redo());
                    w.set_error(page_error(w.get_rtl()).into());
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = state.clone();
        let installing_write = installing.clone();
        ui.on_writes_drawio(|path| {
            formats::Format::of(&output_extension(Path::new(path.as_str())))
                .is_some_and(formats::Format::is_whole)
        });
        let (choice, window) = (state.clone(), ui.as_weak());
        ui.on_default_format_changed(move || {
            if let Some(w) = window.upgrade() {
                set_default_paths(&w, &choice.borrow());
            }
        });
        ui.on_writes_png(|path| output_extension(Path::new(path.as_str())) == "png");
        ui.on_picture_path(|path, ext| {
            Path::new(&png_path(&path))
                .with_extension(ext.as_str())
                .to_string_lossy()
                .as_ref()
                .into()
        });
        ui.on_picture_format(|path| output_extension(Path::new(path.as_str())).into());
        ui.on_png_path(|path| png_path(&path).into());
        ui.on_write_file(move |path, export| {
            if let Some(w) = weak.upgrade() {
                if is_frozen(&installing_write, &w) {
                    tracing::debug!("blocked write_file: installing an update or view only");
                    return;
                }
                let s = &mut *state.borrow_mut();
                s.landed = None;
                w.set_error(Default::default());
                let target = Path::new(path.as_str());
                if s.install_dir
                    .as_deref()
                    .is_some_and(|dir| crate::update::path_is_inside_dir(target, dir))
                {
                    let _ = s.sync(&w);
                    w.set_error(crate::update::install_dir_save_error(w.get_rtl()).into());
                    return;
                }
                let result = s.flush().and_then(|()| {
                    if rosoom_core::policy::is_visio_extension(&output_extension(target))
                        && !w.get_visio_approved()
                    {
                        let report=s.visio_report(w.get_rtl());
                        if !report.is_empty(){
                            w.invoke_ask_visio(path.clone(),export,report.into());
                            return Ok(());
                        }
                    }
                    s.write(&w, target, export)
                });
                let large = result
                    .as_ref()
                    .is_err_and(|e| e.is::<PictureTooLarge>());
                let known = result.as_ref().err();
                let known = known.and_then(|error| unwritten(error, w.get_rtl()));
                if s.sync(&w).is_err() || result.is_err() {
                    w.set_error(
                        if let Some(reason) = known {
                            reason
                        } else if large && w.get_rtl() {
                            "الصورة كبيرة جدًا: أكثر من 8192 بكسل في أحد أضلاعها. اختر PNG بدقة 4K أو PNG بدقة 8K."
                        } else if large {
                            "The picture is too large: more than 8192 pixels on a side. Choose PNG in 4K or PNG in 8K."
                        } else if w.get_rtl() {
                            "تعذّر تنفيذ العملية. تحقّق من القيم أو اختر اسم ملف جديدًا."
                        } else {
                            "Could not complete the action. Check the values or choose a new filename."
                        }
                        .into(),
                    );
                }
            }
        });
    }
    bind!(on_choose_offer, |s, w, choice| s.take_offer(&w, choice));
    bind!(on_choose_head, |s, _w, start, index| s
        .choose_head(start, index));
    {
        // Every letter, so that whatever comes next puts the text on the line.
        let typed = state.clone();
        let typed_ui = ui.as_weak();
        ui.on_typed(move |text| {
            if let Ok(mut s) = typed.try_borrow_mut()
                && let Some(typing) = &mut s.cursor.typing
            {
                typing.text = text.into();
                s.spelling.typing = !typing.text.ends_with(char::is_whitespace);
                if let Some(w) = typed_ui.upgrade() {
                    s.sync_typing_wave(&w);
                }
            }
        });
        let state = state.clone();
        let weak = ui.as_weak();
        ui.on_stop_typing(move || {
            if let Some(w) = weak.upgrade() {
                let s = &mut *state.borrow_mut();
                s.cursor.typing = None;
                let _ = s.sync(&w);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = state.clone();
        let installing = installing.clone();
        ui.on_start_typing(move |first| {
            let Some(w) = weak.upgrade() else {
                return false;
            };
            if is_frozen(&installing, &w) {
                return false;
            }
            let s = &mut *state.borrow_mut();
            s.style_given = false;
            let begun = s.flush().is_ok() && s.start_typing(&first);
            if begun {
                let _ = s.sync(&w);
                if std::mem::take(&mut s.cursor.refused) {
                    w.set_error(too_long(w.get_rtl()).into());
                }
            }
            begun
        });
    }
    {
        let weak = ui.as_weak();
        let state = state.clone();
        let installing = installing.clone();
        ui.on_mind(move |action| {
            let Some(w) = weak.upgrade() else { return };
            if is_frozen(&installing, &w) {
                return;
            }
            let mut s = state.borrow_mut();
            w.set_error(Default::default());
            let ok = s.idea(&w, action).is_ok();
            tracing::debug!(?action, ok, "mind map command");
            if !ok {
                let _ = s.sync(&w);
                w.set_error(mind::message(action, w.get_rtl()).into());
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = state.clone();
        let installing = installing.clone();
        let keys = move |key: Nav, large: bool, repeats: bool, grow: bool| {
            let Some(w) = weak.upgrade() else {
                return false;
            };
            if is_frozen(&installing, &w) {
                return false;
            }
            let s = &mut *state.borrow_mut();
            s.style_given = false;
            let before = s.cursor.clone();
            if key != Nav::Accept
                && !grow
                && let Some(done) = s.crop_key(&w, key, large)
            {
                return done;
            }
            let cropping = s.cursor.crop.is_some();
            let result = s.flush().and_then(|()| {
                if grow {
                    return s.grow_key(&w, key, large);
                }
                Ok(cropping || s.navigate(&w, key, large, repeats)?)
            });
            if let Ok(false) = result {
                return false;
            }
            w.set_error(Default::default());
            if s.sync(&w).is_err() || result.is_err() {
                s.cursor = before;
                let _ = s.sync(&w);
                w.set_error(
                    if w.get_rtl() {
                        "تعذّر تعديل الرسم"
                    } else {
                        "Unable to edit diagram"
                    }
                    .into(),
                );
            }
            true
        };
        let keys = Rc::new(keys);
        let grow = keys.clone();
        ui.on_navigate(move |key, large, repeats| keys(key, large, repeats, false));
        ui.on_grow(move |key, choose| grow(key, choose, false, true));
    }
    let rows = state.borrow().rows.clone();
    writing::wire(&ui, &state, &rows, &installing);
    spelling::install(&ui, &state, &installing);
    compare::install(&ui, &state, &installing);
    saving::install(&ui, &state, &installing);
    saving::offer(&ui, &state);
    // After it: what an interrupted save left is asked about first.
    unsaved_copy::install(&ui, &state, &shared_catalog, &update_handle);
    {
        let (weak, state) = (ui.as_weak(), state.clone());
        ui.on_follow_ready(move || {
            if let Some(w) = weak.upgrade()
                && let Ok(mut s) = state.try_borrow_mut()
            {
                s.follow_now(&w);
            }
        });
    }
    stand_in::wire(&ui, &state);
    let weak = ui.as_weak();
    let installing_ptr = installing.clone();
    let (can_paste_ui, can_paste_installing) = (ui.as_weak(), installing.clone());
    // Focus can move while the editor is at work, so this leaves it alone.
    let looking = ui.as_weak();
    ui.on_look_for_style(move || {
        if let Some(w) = looking.upgrade() {
            w.set_style_copied(style::look_for_style());
        }
    });
    // The clipboard is read only where something can be pasted.
    ui.on_can_paste(move || {
        can_paste_ui
            .upgrade()
            .is_some_and(|w| !is_frozen(&can_paste_installing, &w) && clipboard::can_paste())
    });
    {
        let weak = ui.as_weak();
        let state = state.clone();
        let installing = installing_ptr.clone();
        ui.on_ink(move |action, large| {
            if let Some(w) = weak.upgrade()
                && !is_frozen(&installing, &w)
            {
                let mut s = state.borrow_mut();
                s.ink_action(&w, action, large);
            }
        });
    }
    ui.on_pointer(move |phase, x, y, shift| {
        if let Some(w) = weak.upgrade() {
            if is_frozen(&installing_ptr, &w) {
                tracing::debug!(
                    ?phase,
                    "blocked pointer edit: installing an update or view only"
                );
                return;
            }
            let mut s = state.borrow_mut();
            if s.cursor.ink.is_some() {
                s.ink_pointer(&w, phase, (x, y));
                return;
            }
            s.at = (phase != Gesture::Leave).then_some((x, y));
            s.shift = shift;
            if matches!(phase, Gesture::Hover | Gesture::Leave) {
                s.show_marks(&w);
                s.follow_soon(&w);
                return;
            }
            // Another selection, or the same one again: a held key starts anew.
            s.session.let_go();
            if s.crop_pointer(&w, phase, (x, y), shift) {
                s.show_marks(&w);
                return;
            }
            if phase == Gesture::Drag {
                if s.link_drag(&w, (x, y)) {
                    s.follow_soon(&w);
                    return;
                }
                if let Some(d) = s.cursor.drag {
                    let b = s.guided(&w, d, (x, y));
                    let mut selection = w.get_selection();
                    if d.handle == (0., 0.) {
                        if let Some(bounds) = s.active().selection_bounds(&s.cursor.nodes) {
                            selection.left = bounds.x + (b.x - d.bounds.x);
                            selection.top = bounds.y + (b.y - d.bounds.y);
                        }
                    } else {
                        selection.left = b.x;
                        selection.top = b.y;
                    }
                    w.set_selection(selection);
                    if d.handle == (0., 0.) {
                        w.set_drag_box(box_view(b, 0.));
                        s.show_landing(&w, (b.x - d.bounds.x, b.y - d.bounds.y));
                        w.set_boxes(model(
                            s.active()
                                .nodes
                                .iter()
                                .filter(|n| s.cursor.nodes.contains(&n.id))
                                .map(|n| {
                                    let mut moved = n.bounds;
                                    moved.x += b.x - d.bounds.x;
                                    moved.y += b.y - d.bounds.y;
                                    box_view(moved, n.rotation_deg)
                                }),
                        ));
                    } else {
                        w.set_boxes(model(std::iter::once(box_view(b, d.angle))));
                    }
                    s.follow(&w, &d, b);
                    s.follow_soon(&w);
                } else if let Some((ax, ay)) = s.cursor.marquee {
                    w.set_marquee(box_view(
                        Box2::new(ax.min(x), ay.min(y), (x - ax).abs(), (y - ay).abs()),
                        0.,
                    ));
                }
                return;
            }
            // What the format painter says about a click stays after it.
            if s.brush.is_none() || !matches!(phase, Gesture::Up | Gesture::Double) {
                w.set_error(Default::default());
            }
            s.style_given = false;
            if phase == Gesture::Down {
                s.landed = None;
                s.cursor.writing = None;
            }
            // The double click that opened a label ends with this.
            let typing = (phase == Gesture::Up)
                .then(|| s.cursor.typing.take())
                .flatten();
            let result = s.flush().and_then(|()| s.pointer(&w, phase, (x, y), shift));
            let refused = phase == Gesture::Up && std::mem::take(&mut s.cursor.refused);
            let long = refused
                || result
                    .as_ref()
                    .is_err_and(|e| e.is::<rosoom_core::label::TooLong>());
            if typing.is_some() {
                s.cursor.typing = typing;
            }
            clear_drag(&w);
            if s.sync(&w).is_err() || result.is_err() || refused {
                w.set_error(
                    if result
                        .as_ref()
                        .is_err_and(|e| e.is::<rosoom_core::label::UnsafeEdit>())
                    {
                        unsafe_label_edit(w.get_rtl())
                    } else if long {
                        too_long(w.get_rtl())
                    } else if w.get_rtl() {
                        "تعذّر تعديل الرسم"
                    } else {
                        "Unable to edit diagram"
                    }
                    .into(),
                );
            }
        }
    });
    Ok(ui)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_was_not_written_has_a_reason() {
        use anyhow::Context;
        use std::io::{Error, ErrorKind};
        let told = |error: Error| {
            let failed: std::result::Result<(), Error> = Err(error);
            let error = failed.context("write temporary diagram").unwrap_err();
            [false, true].map(|rtl| unwritten(&error, rtl))
        };
        let full = [
            "The drive is full. Free some space or choose another drive.",
            "القرص ممتلئ. وفّر مساحة أو اختر قرصًا آخر.",
        ];
        let read_only = [
            "This drive or folder is read-only. Choose another folder.",
            "هذا القرص أو المجلد للقراءة فقط. اختر مجلدًا آخر.",
        ];
        let gone = [GONE.1, GONE.2];
        for (kind, want) in [
            (ErrorKind::StorageFull, full),
            (ErrorKind::QuotaExceeded, full),
            (ErrorKind::PermissionDenied, read_only),
            (ErrorKind::ReadOnlyFilesystem, read_only),
            (ErrorKind::NotFound, gone),
            (ErrorKind::NetworkUnreachable, gone),
        ] {
            assert_eq!(told(kind.into()), want.map(Some), "{kind:?}");
        }
        // As the system itself says it.
        let codes = if cfg!(windows) {
            [(112, full), (19, read_only), (21, gone)]
        } else {
            [(28, full), (30, read_only), (19, gone)]
        };
        for (code, want) in codes {
            assert_eq!(
                told(Error::from_raw_os_error(code)),
                want.map(Some),
                "{code}"
            );
        }
        // Anything else gets the general answer.
        assert_eq!(told(ErrorKind::AlreadyExists.into()), [None; 2]);
        assert_eq!(
            unwritten(&anyhow::anyhow!("no such extension"), false),
            None
        );
    }

    #[test]
    fn keyboard_map_in_editor() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = editor(None).unwrap();
        ui.set_rtl(false);
        ui.invoke_mind(Idea::Toggle);
        assert!(ui.get_mind_mode());
        ui.invoke_mind(Idea::Child);
        assert!(ui.get_dirty() && ui.get_can_undo());
        assert!(ui.get_selection_text().contains("2"));
        ui.invoke_mind(Idea::Parent);
        ui.invoke_mind(Idea::Fold);
        assert!(ui.get_selection_text().contains("folded"));
        ui.invoke_mind(Idea::Toggle);
        assert!(!ui.get_mind_mode());
    }

    #[test]
    fn a_path_becomes_that_of_a_png() {
        for (path, png) in [
            ("C:/x/orders.svg", "C:/x/orders.png"),
            ("orders.DrawIO", "orders.png"),
            ("orders.PNG", "orders.PNG"),
            ("orders", "orders.png"),
            ("orders.", "orders.png"),
            ("v1.2", "v1.2.png"),
            ("الطلبات.svg", "الطلبات.png"),
            ("C:/x/", "C:/x/diagram.png"),
            ("C:/x.svg/", "C:/x.svg/diagram.png"),
            ("", "diagram.png"),
        ] {
            assert_eq!(png_path(path), png, "{path}");
        }
    }

    #[test]
    fn an_8k_screen_is_drawn_with_a_margin() {
        let page = (20_000., 12_000.);
        let view = |w, h| Crop {
            left: 4000,
            top: 3000,
            w,
            h,
        };
        let pixels = |c: &Crop| i64::from(c.w) * i64::from(c.h);
        let area = with_margin(view(7680, 4320), page, 1.);
        assert!(area.w > 7680 + 800 && area.h > 4320 + 400, "{area:?}");
        assert!(pixels(&area) <= MAX_VIEW_PIXELS);
        // A smaller screen has the same margin as ever.
        assert_eq!(with_margin(view(1600, 800), page, 1.).w, 2400);
        // Beyond the bound a view is refused.
        let blank = rosoom_core::Page::new("p", page.0, page.1);
        let over = view(9000, 6000);
        assert!(pixels(&over) > MAX_VIEW_PIXELS);
        assert!(raster_tiles(&blank, 1., &over, false, &|| false).is_err());
        assert!(raster_tiles(&blank, 1., &view(7680, 4320), false, &|| true).is_err());
    }

    #[test]
    fn the_pictures_of_a_very_large_view_go_on_in_each_other() {
        use rosoom_core::{ConnectorCurve, Item, Page, Stroke, Transform};
        let mut page = Page::new("p", 20_000., 12_000.);
        for (i, width) in [0.5, 1., 3., 9.].into_iter().enumerate() {
            for (k, curve) in [ConnectorCurve::Straight, ConnectorCurve::Curved]
                .into_iter()
                .enumerate()
            {
                let by = 100. * (2 * i + k) as f32;
                page.items.push(Item::Connector {
                    points: vec![
                        (4100. + by, 3100.),
                        (9000. + by, 3500. + by),
                        (10_500. + by, 7200.),
                    ],
                    stroke: Stroke {
                        width,
                        color: [20, 60, 200, 255],
                        curve,
                        end_arrow: true,
                        ..Default::default()
                    },
                });
            }
        }
        let area = Crop {
            left: 4000,
            top: 3000,
            w: 7680,
            h: 4320,
        };
        let (tiles, _) = raster_tiles(&page, 1., &area, false, &|| false).unwrap();
        assert!(tiles.len() > 1);
        assert_eq!(tiles.iter().map(|t| t.buffer.height()).sum::<u32>(), 4320);
        for pair in tiles.windows(2) {
            // The same rows in one piece, over the border of both.
            let there = Transform::from_translate(-4000., 8. - pair[1].top as f32);
            let text = &rosoom_render::LocalText;
            let whole =
                rosoom_render::render_tile(&page, 7680, 16, there, text, &|| false, false).unwrap();
            let above = pair[0].buffer.as_bytes();
            let row = 4 * 7680;
            let apart = [
                &above[above.len() - 8 * row..],
                &pair[1].buffer.as_bytes()[..8 * row],
            ]
            .concat();
            let ink = apart.iter().filter(|v| **v > 0).count();
            assert!(ink > 1000, "the lines cross the border");
            let whole = whole.pixmap.data();
            let differs = whole.iter().zip(&apart).position(|(a, b)| a != b);
            assert_eq!(differs.map(|i| (i % row / 4, i / row)), None);
        }
    }

    #[test]
    fn the_picker_offers_only_files_that_open() {
        let samples = [
            (
                "drawio",
                "<mxfile><diagram><mxGraphModel><root/></mxGraphModel></diagram></mxfile>",
            ),
            (
                "svg",
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"/>"#,
            ),
            ("excalidraw", r#"{"type":"excalidraw","elements":[]}"#),
            (
                "graphml",
                r#"<graphml xmlns="http://graphml.graphdrawing.org/xmlns"><graph id="G"/></graphml>"#,
            ),
            (
                "gliffy",
                r#"{"contentType":"application/gliffy+json","stage":{"objects":[]}}"#,
            ),
            (
                "gon",
                r#"{"contentType":"application/gliffy+json","stage":{"objects":[]}}"#,
            ),
            ("json", r#"{"type":"miro","items":[]}"#),
            (
                "fodg",
                r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"><office:body><office:drawing/></office:body></office:document>"#,
            ),
        ];
        for (extension, sample) in samples {
            let opens = rosoom_core::parse(sample.as_bytes()).is_ok();
            assert_eq!(OPEN_TYPES.contains(&extension), opens, "{extension}");
        }
    }

    #[test]
    fn a_viewed_page_goes_dark_unless_it_has_its_own_look() {
        use rosoom_core::{Item, Page, TextBox};
        let mut page = Page::new("p", 200., 100.);
        page.items.push(Item::Text(TextBox {
            text: "a".into(),
            color: [0, 0, 0, 255],
            ..Default::default()
        }));
        let ink = |page: &Page| match &page.items[0] {
            Item::Text(text) => text.color,
            _ => unreachable!(),
        };
        let plain = Viewed::new(page.clone());
        assert_eq!(plain.shown(None).background, Some([255; 4]));
        assert_eq!(ink(&plain.shown(None)), [0, 0, 0, 255]);
        for look in [1, 2, 3].map(Dark::of) {
            let dark = plain.shown(Some(look));
            assert_eq!(dark.background, None);
            assert!(dark::contrast(ink(&dark), look.paper) >= 4.5);
            assert!(Arc::ptr_eq(&dark, &plain.shown(Some(look))), "kept");
        }
        page.background = Some([255, 248, 225, 255]);
        let own = Viewed::new(page);
        let look = Some(Dark::of(1));
        assert!(own.own_look && Arc::ptr_eq(&own.shown(look), &own.shown(None)));
    }

    #[test]
    fn a_viewed_page_that_cannot_be_drawn_keeps_the_last_one() {
        use rosoom_core::Page;
        i_slint_backend_testing::init_no_event_loop();
        let ui = EditorWindow::new().unwrap();
        ui.set_rtl(false);
        let blank = || DiagramSession::new_blank(10., 10.).unwrap();
        let page = |name: &str, side: f32| {
            let mut page = Page::new(name, side, side);
            page.background = Some([255; 4]);
            Viewed::new(page)
        };
        let mut s = Editor::new(blank(), None, None, None);
        s.sync(&ui).unwrap();
        let pages = vec![page("good", 200.), page("broken", 0.), page("last", 300.)];
        replace_document(&ui, &mut s, blank(), Some(pages), None).unwrap();
        assert!(ui.get_view_only());
        let shown = ui.get_tiles();
        assert!(shown.row_count() > 0);
        s.page = 1;
        assert!(s.sync(&ui).is_err());
        assert_eq!((ui.get_page(), ui.get_doc_width()), (0, 200.));
        assert!(shown == ui.get_tiles());
        s.page = 2;
        s.sync(&ui).unwrap();
        assert_eq!((ui.get_page(), ui.get_doc_width()), (2, 300.));

        // When the first page is the broken one, the others can be reached.
        let pages = vec![page("broken", 0.), page("good", 200.)];
        replace_document(&ui, &mut s, blank(), Some(pages), None).unwrap();
        assert_eq!(ui.get_tiles().row_count(), 0);
        assert_eq!(ui.get_error(), "Could not display the selected page.");
        s.page = 1;
        s.sync(&ui).unwrap();
        assert!(ui.get_tiles().row_count() > 0);

        // Nothing is written from a drawing that is only shown.
        let file = std::env::temp_dir().join(format!("rosoom-view-{}.png", std::process::id()));
        assert!(s.write(&ui, &file, true).is_err() && !file.exists());
    }

    #[test]
    fn dark_cloud_captions_follow_the_canvas_after_reopening() {
        let mut doc = DiagramSession::new_blank(640., 480.).unwrap();
        doc.drop_icon(0, 0, &rosoom_core::cloud::RESOURCES[0], 100., 100., false)
            .unwrap();
        let bytes = write::write_drawio(&doc).unwrap();
        let reopened = DiagramSession::from_drawio(bytes.as_bytes()).unwrap();
        let page = &reopened.pages()[0];
        let preview = dark_page(page, Dark::of(1));
        assert_eq!(preview.nodes[0].text_color, [233, 230, 223, 255]);
        assert_eq!(page.nodes[0].text_color, rosoom_core::INK);
    }

    #[test]
    fn active_preview_survives_failed_revision_and_undo() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = EditorWindow::new().unwrap();
        let mut session = DiagramSession::new_blank(800., 600.).unwrap();
        session.add_page("active", 200., 150.).unwrap();
        let mut editor = Editor {
            painter: None,
            rows: Default::default(),
            session,
            view: None,
            page: 1,
            cursor: Cursor::default(),
            pending: Vec::new(),
            carried: None,
            landed: None,
            flow_tick: 0,
            last_sheet_path: None,
            data_link: Default::default(),
            at: None,
            shift: false,
            lines: None,
            shown: None,
            kind: rosoom_core::edit::RouteKind::Curved,
            brush: None,
            style_given: false,
            next_follow: None,
            live: Default::default(),
            rendered: None,
            install_dir: None,
            current_file: None,
            saving: Default::default(),
            copies: Default::default(),
            spelling: Default::default(),
            shapes: Default::default(),
            import_unshown: Vec::new(),
            import_notice: None,
            compare: Default::default(),
            looks: Default::default(),
            rtl: false,
        };
        editor
            .sync_with(&ui, |p| {
                assert_eq!(p.name, "active");
                p.lower()
            })
            .unwrap();
        let before = ui.get_frame().size();
        assert!(before.width > 0);
        editor.insert(0, false).unwrap();
        assert!(editor.sync_with(&ui, |_| bail!("preview failed")).is_err());
        assert_eq!(ui.get_frame().size(), before);
        editor.command(Command::Undo).unwrap();
        editor
            .sync_with(&ui, |_| panic!("previous frame should still be cached"))
            .unwrap();
        assert_eq!(ui.get_frame().size(), before);
    }

    #[test]
    fn failed_page_switch_preserves_displayed_page_and_controls() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = EditorWindow::new().unwrap();
        let mut session = DiagramSession::new_blank(800., 600.).unwrap();
        session.add_page("broken", 300., 200.).unwrap();
        let mut editor = Editor {
            painter: None,
            rows: Default::default(),
            session,
            view: None,
            page: 0,
            cursor: Cursor::default(),
            pending: Vec::new(),
            carried: None,
            landed: None,
            flow_tick: 0,
            last_sheet_path: None,
            data_link: Default::default(),
            at: None,
            shift: false,
            lines: None,
            shown: None,
            kind: rosoom_core::edit::RouteKind::Curved,
            brush: None,
            style_given: false,
            next_follow: None,
            live: Default::default(),
            rendered: None,
            install_dir: None,
            current_file: None,
            saving: Default::default(),
            copies: Default::default(),
            spelling: Default::default(),
            shapes: Default::default(),
            import_unshown: Vec::new(),
            import_notice: None,
            compare: Default::default(),
            looks: Default::default(),
            rtl: false,
        };
        editor.sync(&ui).unwrap();
        let before_frame = ui.get_frame().size();
        assert_eq!(ui.get_page(), 0);
        assert_eq!(ui.get_doc_width(), 800.);

        let prev_page = editor.page;
        let prev_cursor = editor.cursor.clone();
        editor.page = 1;
        editor.cursor = Cursor::default();
        assert!(editor.sync_with(&ui, |_| bail!("render failed")).is_err());
        editor.page = prev_page;
        editor.cursor = prev_cursor;

        assert_eq!(ui.get_page(), 0);
        assert_eq!(ui.get_doc_width(), 800.);
        assert_eq!(ui.get_frame().size(), before_frame);
    }

    #[test]
    fn rotated_side_handle_snaps_onto_grid_lines() {
        // 45° rotated box whose East side handle starts at (100, 100).
        // Dragging toward (160, 140) with a 20-unit grid must snap onto (160, 160), not (150, 150).
        let angle = 45.0_f32;
        let rad = angle.to_radians();
        let half_w = 40.0_f32;
        let cx = 100.0 - half_w * rad.cos();
        let cy = 100.0 - half_w * rad.sin();
        let b = Box2::new(cx - half_w, cy - 20.0, half_w * 2.0, 40.0);
        let drag = Drag {
            bounds: b,
            angle,
            origin: (100.0, 100.0),
            handle: (1.0, 0.0),
            even: false,
        };
        let next = drag.preview((160.0, 140.0), 20.0);
        let (ncx, ncy) = next.center();
        let (hx, hy) = rotate((next.w / 2.0, 0.0), angle);
        let (ex, ey) = (ncx + hx, ncy + hy);
        assert!((ex - 160.0).abs() < 1e-3, "expected x=160, got {ex}");
        assert!((ey - 160.0).abs() < 1e-3, "expected y=160, got {ey}");
    }

    #[test]
    fn round2_core_drawio_import_and_whitespace_scene_accounting() {
        // P1-2: parent offset pushing waypoint beyond 100000 must fail editable import.
        let overflow_xml = r#"<mxfile><diagram name="P1"><mxGraphModel dx="800" dy="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="g" value="" style="group" vertex="1" parent="1"><mxGeometry x="50000" y="0" width="100" height="100" as="geometry"/></mxCell><mxCell id="e" value="" edge="1" parent="g"><mxGeometry relative="1" as="geometry"><mxPoint x="0" y="0" as="sourcePoint"/><mxPoint x="10" y="10" as="targetPoint"/><Array as="points"><mxPoint x="50001" y="10"/></Array></mxGeometry></mxCell></root></mxGraphModel></diagram></mxfile>"#;
        assert!(DiagramSession::from_drawio(overflow_xml.as_bytes()).is_err());

        // P1-2: custom edge label positioning/styling marks import simplified.
        let styled_edge_xml = r#"<mxfile><diagram name="P1"><mxGraphModel dx="800" dy="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="e" value="Flow" style="labelPosition=left;fontSize=22;" edge="1" parent="1"><mxGeometry x="0.3" relative="1" as="geometry"><mxPoint x="10" y="10" as="sourcePoint"/><mxPoint x="100" y="10" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel></diagram></mxfile>"#;
        let styled_session = DiagramSession::from_drawio(styled_edge_xml.as_bytes()).unwrap();
        assert!(styled_session.import_simplified());

        // P2-5: strokeColor=none + strokeOpacity=0 must not erase visible fontColor on edge label.
        let hidden_edge_xml = r#"<mxfile><diagram name="P1"><mxGraphModel dx="800" dy="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="e" value="Caption" style="strokeColor=none;strokeOpacity=0;fontColor=#112233;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="10" y="10" as="sourcePoint"/><mxPoint x="100" y="10" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel></diagram></mxfile>"#;
        let hidden_session = DiagramSession::from_drawio(hidden_edge_xml.as_bytes()).unwrap();
        assert_eq!(hidden_session.pages()[0].edges[0].stroke.width, 0.0);
        assert_eq!(
            hidden_session.pages()[0].edges[0].stroke.color,
            [0x11, 0x22, 0x33, 255]
        );

        // P1-3: whitespace-only labels (even rotated) emit no Item::Text or empty rotation group.
        let mut ws_session = DiagramSession::new_blank(800., 600.).unwrap();
        let nid = ws_session
            .add_node(0, NodeKind::TextBox, Box2::new(10., 10., 80., 30.), "   ")
            .unwrap();
        ws_session.rotate_node(0, nid, 45.0).unwrap();
        let lowered = ws_session.pages()[0].lower().unwrap();
        assert!(
            lowered.items.is_empty(),
            "rotated whitespace-only label must not emit Item::Text or empty Group"
        );

        // P2 (r3): hidden-edge textOpacity survives save + reopen without false simplification warning.
        let hidden_op_xml = r#"<mxfile><diagram name="P1"><mxGraphModel dx="800" dy="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="e" value="Label" style="strokeColor=none;strokeOpacity=0;fontColor=#112233;textOpacity=50;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="10" y="10" as="sourcePoint"/><mxPoint x="100" y="10" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel></diagram></mxfile>"#;
        let hidden_op = DiagramSession::from_drawio(hidden_op_xml.as_bytes()).unwrap();
        assert_eq!(hidden_op.pages()[0].edges[0].stroke.color[3], 128);
        let saved_hidden = rosoom_core::write::write_drawio(&hidden_op).unwrap();
        let reopened_hidden = DiagramSession::from_drawio(saved_hidden.as_bytes()).unwrap();
        assert_eq!(
            reopened_hidden.pages()[0].edges[0].stroke.color[3],
            128,
            "hidden-edge label opacity must survive save and reopen"
        );
        assert!(
            !reopened_hidden.import_simplified(),
            "Rosoom's own saved labeled edge must reopen without false simplification warning"
        );
        // Viewer parse() must also preserve hidden-edge label textOpacity (alpha 128).
        let viewer_doc = rosoom_core::parse(saved_hidden.as_bytes()).unwrap();
        let viewer_text = viewer_doc.pages[0]
            .items
            .iter()
            .find_map(|item| match item {
                rosoom_core::Item::Text(t) => Some(t),
                _ => None,
            })
            .expect("viewer must emit labeled edge text");
        assert_eq!(
            viewer_text.color[3], 128,
            "viewer parse() must preserve hidden-edge textOpacity"
        );

        // P2 (r4): conflicting strokeOpacity=0 and textOpacity=100 on visible labeled edge warns simplified.
        let conflict_op_xml = r#"<mxfile><diagram name="P1"><mxGraphModel dx="800" dy="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="e" value="Visible" style="strokeColor=#112233;fontColor=#112233;strokeOpacity=0;textOpacity=100;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="10" y="10" as="sourcePoint"/><mxPoint x="100" y="10" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel></diagram></mxfile>"#;
        let conflict_session = DiagramSession::from_drawio(conflict_op_xml.as_bytes()).unwrap();
        assert!(
            conflict_session.import_simplified(),
            "conflicting strokeOpacity and textOpacity must trigger simplification warning"
        );

        // P2 (r5): vertex textOpacity round-trips across viewer -> editor -> save -> viewer.
        for (pct, expected_alpha) in [(0, 0u8), (50, 128u8)] {
            let node_op_xml = format!(
                r#"<mxfile><diagram name="P1"><mxGraphModel dx="800" dy="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n2" value="Ghost" style="rounded=0;html=0;fontColor=#112233;textOpacity={pct};" vertex="1" parent="1"><mxGeometry x="20" y="20" width="120" height="60" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#
            );
            let before_viewer = rosoom_core::parse(node_op_xml.as_bytes()).unwrap();
            let before_alpha = before_viewer.pages[0]
                .items
                .iter()
                .find_map(|item| match item {
                    rosoom_core::Item::Text(t) => Some(t.color[3]),
                    _ => None,
                })
                .unwrap();
            assert_eq!(before_alpha, expected_alpha);
            let node_session = DiagramSession::from_drawio(node_op_xml.as_bytes()).unwrap();
            assert_eq!(
                node_session.pages()[0].nodes[0].text_color[3],
                expected_alpha
            );
            let saved_node = rosoom_core::write::write_drawio(&node_session).unwrap();
            let after_viewer = rosoom_core::parse(saved_node.as_bytes()).unwrap();
            let after_alpha = after_viewer.pages[0]
                .items
                .iter()
                .find_map(|item| match item {
                    rosoom_core::Item::Text(t) => Some(t.color[3]),
                    _ => None,
                })
                .unwrap();
            assert_eq!(after_alpha, expected_alpha);
        }

        // P2 (r3): custom edge-label spacing and geometry dimensions trigger simplification warning.
        let spaced_edge_xml = r#"<mxfile><diagram name="P1"><mxGraphModel dx="800" dy="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="e" value="Spaced" style="spacing=12;" edge="1" parent="1"><mxGeometry width="240" height="70" relative="1" as="geometry"><mxPoint x="10" y="10" as="sourcePoint"/><mxPoint x="100" y="10" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel></diagram></mxfile>"#;
        let spaced_session = DiagramSession::from_drawio(spaced_edge_xml.as_bytes()).unwrap();
        assert!(
            spaced_session.import_simplified(),
            "custom edge-label spacing/geometry must trigger simplification warning"
        );
    }

    #[test]
    fn failed_render_after_page_delete_rolls_back_session_and_active_page() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = EditorWindow::new().unwrap();
        let mut session = DiagramSession::new_blank(800., 600.).unwrap();
        session.add_page("Page 2", 800., 600.).unwrap();
        session.add_page("Page 3", 800., 600.).unwrap();
        session.mark_saved();
        let mut editor = Editor {
            session,
            view: None,
            page: 2,
            cursor: Cursor::default(),
            rendered: None,
            painter: None,
            rows: Default::default(),
            pending: Vec::new(),
            carried: None,
            landed: None,
            flow_tick: 0,
            last_sheet_path: None,
            data_link: Default::default(),
            at: None,
            shift: false,
            lines: None,
            shown: None,
            kind: rosoom_core::edit::RouteKind::Curved,
            brush: None,
            style_given: false,
            next_follow: None,
            live: Default::default(),
            install_dir: None,
            current_file: None,
            saving: Default::default(),
            copies: Default::default(),
            spelling: Default::default(),
            shapes: Default::default(),
            import_unshown: Vec::new(),
            import_notice: None,
            compare: Default::default(),
            looks: Default::default(),
            rtl: false,
        };
        editor.sync(&ui).unwrap();
        assert_eq!(editor.page, 2);
        assert!(!ui.get_dirty());

        // Deleting page 2 fails when rendering page 1 fails: session, active page, and dirty roll back.
        assert!(
            editor
                .execute_command_with(&ui, Command::DeletePage, |_| bail!("render budget"))
                .is_err()
        );
        assert_eq!(editor.session.pages().len(), 3);
        assert_eq!(editor.page, 2);
        assert!(!editor.session.is_dirty());
        assert!(!ui.get_dirty());
        // Subsequent insert into active page 2 must succeed without out-of-bounds panic.
        editor.insert(0, false).unwrap();
        assert_eq!(editor.session.pages()[2].nodes.len(), 1);
    }

    #[test]
    fn failed_draft_flush_on_command_resets_dirty_and_undo_controls() {
        i_slint_backend_testing::init_no_event_loop();
        let xml = r#"<mxfile><diagram name="P1"><mxGraphModel dx="800" dy="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n2" value="Box" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="100" y="100" width="120" height="60" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#;
        let path = std::env::temp_dir().join(format!(
            "rosoom-r4-draft-{}-{}.drawio",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&path, xml).unwrap();
        let ui = editor(Some(&path)).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(!ui.get_dirty());
        assert!(!ui.get_can_undo());
        // Select the imported node, stage an invalid width, then invoke Command::Select.
        ui.invoke_pointer(Gesture::Down, 150., 130., false);
        ui.invoke_pointer(Gesture::Up, 150., 130., false);
        assert!(ui.get_selection().node);
        ui.invoke_stage_edit(Field::Width, "-1".into());
        assert!(ui.get_dirty());
        ui.invoke_command(Command::Select);
        assert!(
            !ui.get_dirty(),
            "failed draft flush during command must reset stale dirty state"
        );
        assert!(
            !ui.get_can_undo(),
            "failed draft flush during command must reset stale undo state"
        );
    }

    #[test]
    fn splice_preedit_inserts_at_caret_replaces_selection_and_handles_utf8_boundaries() {
        assert_eq!(splice_preedit("Box", "漢", 2, 2), "Bo漢x");
        assert_eq!(splice_preedit("Box", "漢", 0, 0), "漢Box");
        assert_eq!(splice_preedit("Box", "漢", 3, 3), "Box漢");
        assert_eq!(splice_preedit("Box", "漢", 1, 2), "B漢x");
        assert_eq!(splice_preedit("Box", "漢", 2, 1), "B漢x");
        assert_eq!(splice_preedit("Box", "漢", -5, 99), "漢");
        // Multi-byte Arabic UTF-8: byte offset 3 falls inside the 2nd 2-byte char and clamps safely to 2.
        assert_eq!(splice_preedit("مرحبا", "!", 3, 3), "م!رحبا");
        assert_eq!(splice_preedit("مرحبا", "!", 4, 4), "مر!حبا");
    }
}
