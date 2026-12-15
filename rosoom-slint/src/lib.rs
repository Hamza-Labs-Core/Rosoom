//! Import RosoomViewer from src/viewer.slint in the host or use ViewerWindow.
use anyhow::{Context, Result};
use rosoom_core::{Document, Page};
use rosoom_render::{LocalText, render};
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::rc::Rc;

slint::slint! {
 #[edition = "1.19"]
 import { RosoomViewer } from "src/viewer.slint";
 export component ViewerWindow inherits Window {
    title: "رسوم  •  Rosoom";
    preferred-width: 960px;
    preferred-height: 640px;
    in property <image> frame;
    in property <[string]> pages;
    in property <int> page;
    in property <string> status;
    in-out property <bool> dark;
    callback request-page(int);
    callback hit-link(float,float);
    callback link(string);
    RosoomViewer {
        frame: root.frame; pages: root.pages; page: root.page;
        dark <=> root.dark; status: root.status;
        request-page(i) => { root.request-page(i); }
        hit-link(x,y) => { root.hit-link(x,y); }
    }
 }
}
/// Rasterize at a bounded supersampled resolution. Slint pans the cached frame.
pub fn frame(page: &Page) -> Result<Image> {
    let scale = 2800. / page.width.max(page.height);
    let w = (scale * page.width).round().max(1.) as u32;
    let h = (scale * page.height).round().max(1.) as u32;
    let pix = render(page, w, h, &LocalText)?;
    let data = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(pix.data(), w, h);
    Ok(Image::from_rgba8_premultiplied(data))
}
/// Bind the document. Register on_link to handle untrusted URLs in the host.
pub fn viewer(doc: Document) -> Result<ViewerWindow> {
    let ui = ViewerWindow::new()?;
    ui.set_frame(frame(doc.pages.first().context("no pages")?)?);
    ui.set_pages(ModelRc::new(VecModel::from(
        doc.pages
            .iter()
            .rev()
            .map(|p| p.name.as_str().into())
            .collect::<Vec<_>>(),
    )));
    let pages = Rc::new(doc.pages);
    let link_pages = pages.clone();
    let weak = ui.as_weak();
    ui.on_hit_link(move |x, y| {
        if let Some(ui) = weak.upgrade() {
            let Some(p) = link_pages.get(ui.get_page() as usize) else {
                return;
            };
            if let Some(url) = p.hit(x * p.width, y * p.height) {
                ui.invoke_link(url.into())
            }
        }
    });
    let weak = ui.as_weak();
    ui.on_request_page(move |idx| {
        if let (Some(ui), Some(page)) = (weak.upgrade(), pages.get(idx as usize)) {
            match frame(page) {
                Ok(img) => {
                    ui.set_frame(img);
                    ui.set_page(idx);
                    ui.set_status("".into())
                }
                Err(e) => ui.set_status(e.to_string().into()),
            }
        }
    });
    Ok(ui)
}
