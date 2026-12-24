// SPDX-License-Identifier: MPL-2.0
//! The font of the app, for labels that name it.
use std::sync::{Mutex, PoisonError};

/// Gives drawings the font of the app. Whatever lays out labels asks for it
/// first: a drawing on paper has the letters it has on screen, and nobody
/// finds the bold letters without the others.
pub fn use_fonts() -> anyhow::Result<()> {
    static READY: Mutex<bool> = Mutex::new(false);
    let mut ready = READY.lock().unwrap_or_else(PoisonError::into_inner);
    if *ready {
        return Ok(());
    }
    let fonts = rosoom_render::FontRegistry::default();
    let regular = include_bytes!(concat!(env!("KIT_FONTS"), "/Alexandria-UI.ttf"));
    let bold = include_bytes!("../../fonts/Alexandria-Bold.ttf");
    fonts.register("Alexandria", 400, false, regular, 0)?;
    fonts.register("Alexandria", 700, false, bold, 0)?;
    *ready = true;
    Ok(())
}
