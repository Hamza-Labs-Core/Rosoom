// SPDX-License-Identifier: MPL-2.0
//! Headless presentation of the same consent state used by desktop actions.
use super::*;
use rosoom_core::{Align, Box2, Color, Item, Page, TextBox, preset};
use std::io::{Cursor, Write};

#[test]
fn offline_lifecycle() -> Result<()> {
    let root = std::env::temp_dir().join(format!(
        "rosoom-set-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir(&root)?;
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    w.start_file(
        "icons/Arch_Amazon-S3_64.svg",
        zip::write::SimpleFileOptions::default(),
    )?;
    w.write_all(br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16"/></svg>"#)?;
    let file = root.join("selected.zip");
    std::fs::write(&file, w.finish()?.into_inner())?;
    let page = SetPage::open("aws", &root)?;
    assert_eq!(page.saved_bytes, None);
    let candidate = prepare("aws", Action::UseDownloadedFile(&file), |_| true)?;
    candidate.remember(&root)?;
    assert!(SetPage::open("aws", &root)?.saved_bytes.is_some());
    assert!(
        reopen("aws", &root)?
            .lookup("shape=mxgraph.aws4.s3;")
            .is_some()
    );
    std::fs::write(root.join("aws.pin"), "different")?;
    assert!(candidate.remember(&root).is_err() && reopen("aws", &root).is_err());
    page.remove(&root)?;
    assert!(file.exists());
    std::fs::remove_file(file)?;
    std::fs::remove_dir(root)?;
    Ok(())
}

const INK: Color = [235, 239, 246, 255];
const QUIET: Color = [173, 185, 200, 255];
const ACCENT: Color = [61, 211, 216, 255];
fn rect(p: &mut Page, b: Box2, c: Color) -> Result<()> {
    let mut shape = preset("roundRect", b, &[("adj", 6500.)])?.remove(0);
    shape.recolor(c);
    shape.stroke = None;
    p.items.push(Item::Shape(shape));
    Ok(())
}
fn label(p: &mut Page, b: Box2, s: &str, size: f32, color: Color, bold: bool) {
    p.items.push(Item::Text(TextBox {
        bounds: b,
        text: s.into(),
        size,
        color,
        bold,
        align: Align::Left,
        ..Default::default()
    }));
}
#[test]
fn consent_page() -> Result<()> {
    let Some(path) = std::env::var_os("ROSOOM_SHEET") else {
        return Ok(());
    };
    let mut p = Page::new("Official sets", 1024., 576.);
    rect(
        &mut p,
        Box2::new(-100., -100., 1224., 776.),
        [25, 29, 36, 255],
    )?;
    label(
        &mut p,
        Box2::new(40., 28., 800., 40.),
        "Get the official set",
        27.,
        INK,
        true,
    );
    label(
        &mut p,
        Box2::new(40., 75., 900., 26.),
        "Only diagrams you open on this device can use your installed sets.",
        15.,
        QUIET,
        false,
    );
    let state = SetPage {
        source: &SOURCES[0],
        saved_bytes: None,
    };
    for (i, src) in SOURCES.iter().enumerate() {
        let y = 133. + i as f32 * 54.;
        if src.id == state.source.id {
            rect(&mut p, Box2::new(36., y, 270., 44.), [32, 61, 70, 255])?;
        }
        label(
            &mut p,
            Box2::new(52., y, 256., 44.),
            src.maker,
            16.,
            if i == 0 { ACCENT } else { INK },
            i == 0,
        );
    }
    rect(&mut p, Box2::new(334., 126., 650., 410.), [36, 42, 52, 255])?;
    let src = state.source;
    label(
        &mut p,
        Box2::new(366., 152., 580., 34.),
        src.maker,
        22.,
        INK,
        true,
    );
    let host = src
        .archive
        .unwrap_or(src.terms)
        .split('/')
        .nth(2)
        .unwrap_or_default();
    label(
        &mut p,
        Box2::new(366., 201., 575., 26.),
        &format!("{host}    ·    {}", state.size_label()),
        15.,
        QUIET,
        false,
    );
    label(
        &mut p,
        Box2::new(366., 253., 570., 72.),
        src.sentence,
        17.,
        INK,
        false,
    );
    label(
        &mut p,
        Box2::new(366., 332., 585., 28.),
        src.terms,
        15.,
        ACCENT,
        false,
    );
    label(
        &mut p,
        Box2::new(366., 388., 580., 28.),
        "Nothing downloads until you agree.",
        14.,
        QUIET,
        false,
    );
    rect(&mut p, Box2::new(366., 452., 209., 48.), ACCENT)?;
    label(
        &mut p,
        Box2::new(386., 452., 185., 48.),
        "I agree, download",
        17.,
        [18, 36, 44, 255],
        true,
    );
    rect(&mut p, Box2::new(592., 452., 233., 48.), [54, 63, 76, 255])?;
    label(
        &mut p,
        Box2::new(612., 452., 215., 48.),
        "Use a downloaded file",
        17.,
        INK,
        true,
    );
    let pix = rosoom_render::render(&p, 1024, 576, &rosoom_render::LocalText)?;
    std::fs::write(
        std::path::Path::new(&path).with_file_name("sets.png"),
        pix.encode_png()?,
    )?;
    Ok(())
}
