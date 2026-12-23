// SPDX-License-Identifier: MPL-2.0
//! Run with an output directory to render each editable gallery page.
use anyhow::{Result, ensure};
use rosoom_core::{Transform, edit::DiagramSession, parse};
use rosoom_render::{LocalText, viewport_report};
use std::{fs, path::PathBuf};

fn main() -> Result<()> {
    let dir = PathBuf::from(std::env::args_os().nth(1).expect("output directory"));
    fs::create_dir_all(&dir)?;
    let scale = std::env::args()
        .nth(2)
        .as_deref()
        .unwrap_or("1")
        .parse::<u32>()?;
    ensure!((1..=2).contains(&scale));
    let only = std::env::args().nth(3);
    for template in rosoom_core::templates::BUILTINS {
        if only.as_deref().is_some_and(|id| id != template.id) {
            continue;
        }
        let name = template.id;
        let bytes = template.source.as_bytes();
        let session = DiagramSession::from_drawio(bytes)?;
        let saved = rosoom_core::write::write_drawio(&session)?;
        let reopened = DiagramSession::from_drawio(saved.as_bytes())?;
        ensure!(reopened.pages().len() == 4);
        let doc = parse(bytes)?;
        ensure!(doc.pages.len() == 4);
        for (page, variant) in doc
            .pages
            .iter()
            .zip(["en-light", "ar-light", "en-dark", "ar-dark"])
        {
            ensure!(page.width == 1440. && page.height == 900.);
            let result = viewport_report(
                page,
                1440 * scale,
                900 * scale,
                Transform::from_scale(scale as f32, scale as f32),
                &LocalText,
                &|| false,
            )?;
            ensure!(!result.partial, "incomplete render for {name} {variant}");
            result
                .pixmap
                .save_png(dir.join(format!("{name}-{variant}.png")))?;
        }
    }
    Ok(())
}
