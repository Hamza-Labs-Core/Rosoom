// SPDX-License-Identifier: MPL-2.0
//! The Rosoom window, [`EditorWindow`]. A host that shows drawings in a window
//! of its own imports RosoomViewer from src/viewer.slint and paints its pages
//! with [`frame`].
mod composing;
mod editor;
pub mod leaving;
pub mod log_file;
use maktab_kit::store;
mod shared;
pub mod update;
pub mod words;
use anyhow::Result;
pub use editor::{
    ColourSample, ColourTools, Command, CommentMark, CommentRow, CompareRow, DataLinks, DataRow,
    DiffBoxView, DragFrom, DragItem, EditorWindow, Field, FoundRow, Gesture, HelpWindow, Idea,
    KitText, LinkRow, MaktabHelp, MaktabSettings, MasterTile, Nav, PackRow, PaletteItem,
    PrintState, RecoveredAnswer, RuleCheckRow, SettingsWindow, SheetRuleRow, Spelling,
    SpellingState, StencilPacks, Tokens, TooltipState, UpdatePhase, editor, editor_with_updater,
    fetch_tables_with, finish_painting, formats, keep_last_copy, keep_stencil_packs_in,
    keep_unsaved_work_in, print, share_styles,
};
use rosoom_core::{Page, Transform};
use rosoom_render::{LocalText, viewport_report};
pub use shared::start_settings;
use slint::{Image, SharedPixelBuffer};
pub use words::{clear_dictionary_override, keep_dictionary_in};

/// Paint a whole page, 2800 pixels on its longer side, for a host's
/// RosoomViewer. It runs on the calling thread.
pub fn frame(page: &Page) -> Result<Image> {
    anyhow::ensure!(page.width >= 1. && page.height >= 1., "empty page");
    let fit = 2800. / page.width.max(page.height);
    let w = (page.width * fit).round().max(1.) as u32;
    let h = (page.height * fit).round().max(1.) as u32;
    let transform = Transform::from_scale(fit, fit);
    let preview = viewport_report(page, w, h, transform, &LocalText, &|| false)?;
    Ok(Image::from_rgba8_premultiplied(
        SharedPixelBuffer::clone_from_slice(preview.pixmap.data(), w, h),
    ))
}
