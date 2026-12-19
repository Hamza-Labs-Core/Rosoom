// SPDX-License-Identifier: MPL-2.0
//! Import RosoomViewer from src/viewer.slint in the host or use ViewerWindow.
pub mod chrome;
mod editor;
use anyhow::{Context, Result};
pub use editor::{Command, EditorWindow, Field, Gesture, PaletteItem, editor};
use rosoom_core::{Document, Page};
use rosoom_render::{LocalText, viewport_report};
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
    mpsc,
};

slint::slint! {
 #[edition = "1.19"]
 import { RosoomViewer } from "src/viewer.slint";
 import { AboutSlint,Button } from "std-widgets.slint";
 export component ViewerWindow inherits Window {
    title: "رسوم  •  Rosoom";
    icon: @image-url("../assets/logo.png");
    default-font-family: "Alexandria";
    preferred-width: 960px;
    preferred-height: 640px;
    in property <image> frame;
    in property <[string]> pages;
    in property <int> page;
    in property <string> status;
    in property <bool> page-partial;
    in-out property <bool> dark;
    callback request-page(int);
    callback hit-link(float,float);
    callback link(string);
    in property <float> detail-x;
    in property <float> detail-y;
    in property <float> detail-width;
    in property <float> detail-height;
    in property <image> detail;
    out property <float> zoom: view.zoom;
    out property <float> pan-x: view.pan-x;
    out property <float> sheet-height: view.sheet-height;
    public function scroll(d:float,x:float,y:float){ view.scroll(d,x,y); }
    public function fit() { view.fit(); }
    callback request-detail(float,float,float,float,float,float);
    view := RosoomViewer {
        about => { dialog.show(); }
        detail:root.detail;
detail-x:root.detail-x;
detail-y:root.detail-y;
detail-width:root.detail-width;
detail-height:root.detail-height;
        request-detail(x,y,w,h,cw,ch) => {root.request-detail(x,y,w,h,cw,ch);}
        frame: root.frame; pages: root.pages; page: root.page;
        dark <=> root.dark; status: root.status;
        request-page(i) => { root.request-page(i); }
        hit-link(x,y) => { root.hit-link(x,y); }
    }
    dialog := PopupWindow {
        x: (root.width - self.width)/2; y: (root.height - self.height)/2;
        width: min(460px,root.width); height: min(400px,root.height);
        Rectangle { background: #ffffff; }
        VerticalLayout {
            padding: 16px;
            Text { text: "حول رسوم"; font-size: 20px; horizontal-alignment: right; }
            AboutSlint {}
            Button { text: "إغلاق"; clicked => { dialog.close(); } }
        }
    }
 }
}
fn preview_status(partial: bool) -> slint::SharedString {
    if partial {
        "معاينة جزئية بسبب تعقيد الرسم".into()
    } else {
        Default::default()
    }
}
type Buffer = SharedPixelBuffer<Rgba8Pixel>;
#[derive(Clone, Copy)]
struct View {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    cw: f32,
    ch: f32,
}
struct Request {
    index: usize,
    serial: usize,
    detail: Option<View>,
}
fn raster(page: &Page, detail: Option<View>, cancel: &dyn Fn() -> bool) -> Result<(Buffer, bool)> {
    anyhow::ensure!(page.width >= 1. && page.height >= 1., "empty page");
    let fit = 2800. / page.width.max(page.height);
    let (w, h, tr) = if let Some(View { x, y, w, h, cw, ch }) = detail {
        let density = 2f32.min(2800. / cw.max(ch));
        (
            (cw * density).round(),
            (ch * density).round(),
            rosoom_core::Transform::from_row(
                w * density / page.width,
                0.,
                0.,
                h * density / page.height,
                x * density,
                y * density,
            ),
        )
    } else {
        (
            (page.width * fit).round(),
            (page.height * fit).round(),
            rosoom_core::Transform::from_scale(fit, fit),
        )
    };
    let (w, h) = (w.max(1.) as u32, h.max(1.) as u32);
    let preview = viewport_report(page, w, h, tr, &LocalText, cancel)?;
    Ok((
        Buffer::clone_from_slice(preview.pixmap.data(), w, h),
        preview.partial,
    ))
}
/// Synchronous helper for callers who already manage a raster worker.
pub fn frame(page: &Page) -> Result<Image> {
    Ok(Image::from_rgba8_premultiplied(
        raster(page, None, &|| false)?.0,
    ))
}
/// Build a [`ViewerWindow`] directly from a live [`rosoom_core::edit::DiagramSession`].
pub fn viewer_from_session(session: &rosoom_core::edit::DiagramSession) -> Result<ViewerWindow> {
    viewer(session.to_document()?)
}

/// Attach one serial raster worker. A newer generation cancels old work and
/// supersedes queued output, including results already posted to the event loop.
pub fn viewer(doc: Document) -> Result<ViewerWindow> {
    doc.pages.first().context("no pages")?;
    let ui = ViewerWindow::new()?;
    ui.set_pages(ModelRc::new(VecModel::from(
        doc.pages
            .iter()
            .map(|p| p.name.as_str().into())
            .collect::<Vec<_>>(),
    )));
    let doc_count = doc.pages.len();
    let pages = Arc::new(doc.pages);
    let links = pages.clone();
    let weak = ui.as_weak();
    ui.on_hit_link(move |x, y| {
        if let Some(ui) = weak.upgrade()
            && let Some(p) = links.get(ui.get_page() as usize)
            && let Some(url) = p.hit(x * p.width, y * p.height)
        {
            ui.invoke_link(url.into())
        }
    });
    let (tx, rx) = mpsc::channel::<Request>();
    let serial = Arc::new(AtomicUsize::new(0));
    let loading = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let generation = serial.clone();
    let active = loading.clone();
    let weak = ui.as_weak();
    std::thread::Builder::new()
        .name("rosoom-render".into())
        .spawn(move || {
            while let Ok(first) = rx.recv() {
                let Request {
                    index,
                    serial,
                    detail,
                } = rx.try_iter().last().unwrap_or(first);
                let cancelled = || {
                    generation.load(Ordering::Acquire) != serial
                        || Arc::strong_count(&generation) == 1
                };
                let Some(page) = pages.get(index) else {
                    continue;
                };
                let result = raster(page, detail, &cancelled);
                if cancelled() {
                    continue;
                }
                let current = generation.clone();
                let busy = active.clone();
                if weak
                    .upgrade_in_event_loop(move |ui| {
                        if current.load(Ordering::Acquire) != serial {
                            return;
                        }
                        busy.store(false, Ordering::Release);
                        match result {
                            Ok((pixels, partial)) => {
                                let image = Image::from_rgba8_premultiplied(pixels);
                                ui.set_status(preview_status(partial));
                                if let Some(v) = detail {
                                    // Keep the last sharp tile attached to the same page coordinates during motion.
                                    ui.set_detail_x(-v.x / v.w);
                                    ui.set_detail_y(-v.y / v.h);
                                    ui.set_detail_width(v.cw / v.w);
                                    ui.set_detail_height(v.ch / v.h);
                                    ui.set_detail(image)
                                } else {
                                    ui.set_detail(Image::default());
                                    ui.set_page_partial(partial);
                                    ui.set_frame(image);
                                    ui.set_page(index as i32);
                                    ui.invoke_fit()
                                }
                            }
                            Err(e) => ui.set_status(e.to_string().into()),
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })?;
    let invalidate = serial.clone();
    let send = move |index: usize, detail: Option<View>| {
        let token = serial.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = tx.send(Request {
            index,
            serial: token,
            detail,
        });
    };
    let request = send.clone();
    let busy = loading.clone();
    let count = doc_count;
    ui.on_request_page(move |index| {
        if (index as usize) < count {
            busy.store(true, Ordering::Release);
            request(index as usize, None)
        }
    });
    let weak = ui.as_weak();
    ui.on_request_detail(move |x, y, w, h, cw, ch| {
        if let Some(ui) = weak.upgrade() {
            if loading.load(Ordering::Acquire) {
                return;
            }
            if ui.get_zoom() > 1. && cw > 0. && ch > 0. && w > 0. && h > 0. {
                send(ui.get_page() as usize, Some(View { x, y, w, h, cw, ch }))
            } else {
                invalidate.fetch_add(1, Ordering::AcqRel);
                if ui.get_zoom() <= 1. {
                    ui.set_detail(Image::default());
                    ui.set_status(preview_status(ui.get_page_partial()));
                }
            }
        }
    });
    ui.invoke_request_page(0);
    Ok(ui)
}
