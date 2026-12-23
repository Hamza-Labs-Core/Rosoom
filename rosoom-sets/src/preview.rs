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
    let archive = root.join("aws.zip");
    std::fs::create_dir(&archive)?;
    assert!(candidate.remember(&root).is_err());
    assert!(!root.join("aws.pin").exists());
    std::fs::remove_dir(&archive)?;
    std::fs::write(root.join("aws.pin"), "orphan")?;
    candidate.remember(&root)?;
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    w.start_file("rds.svg", zip::write::SimpleFileOptions::default())?;
    w.write_all(br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8"/></svg>"#)?;
    std::fs::write(&file, w.finish()?.into_inner())?;
    let other = prepare("aws", Action::UseDownloadedFile(&file), |_| true)?;
    assert!(other.remember(&root).is_err());
    assert!(other.replace(&root, "stale").is_err());
    assert!(prepare("aws", Action::UseDownloadedFile(&file), |_| false).is_err());
    assert!(
        reopen("aws", &root)?
            .lookup("shape=mxgraph.aws4.s3;")
            .is_some()
    );
    other.replace(&root, candidate.fingerprint())?;
    assert!(
        reopen("aws", &root)?
            .lookup("shape=mxgraph.aws4.rds;")
            .is_some()
    );
    candidate.replace(&root, other.fingerprint())?;
    let saved = SetPage::open("aws", &root)?;
    assert!(saved.saved_bytes.is_some());
    assert!(saved.size_label(true).contains("على القرص"));
    // A reader must not need to create or own the staging directory.
    let guard = Staging::begin(&root, "aws")?;
    reopen("aws", &root)?;
    drop(guard);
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

fn rect(p: &mut Page, b: Box2, c: Color) -> Result<()> {
    let mut shape = preset("roundRect", b, &[("adj", 3200.)])?.remove(0);
    shape.recolor(c);
    shape.stroke = None;
    p.items.push(Item::Shape(shape));
    Ok(())
}
#[test]
fn consent_page() -> Result<()> {
    let Some(path) = std::env::var_os("ROSOOM_SHEET") else {
        return Ok(());
    };
    let state = SetPage {
        source: &SOURCES[0],
        saved_bytes: None,
    };
    let src = state.source;
    for ar in [false, true] {
        for dark in [false, true] {
            let mut p = Page::new("Official sets", 1024., 576.);
            let tr = |en: &'static str, arabic: &'static str| if ar { arabic } else { en };
            let b = |x: f32, y: f32, w: f32, h: f32| {
                Box2::new(if ar { 1024. - x - w } else { x }, y, w, h)
            };
            let choose = |a: Color, z: Color| if dark { a } else { z };
            let ink = choose([235, 239, 246, 255], [29, 47, 70, 255]);
            let quiet = choose([183, 196, 209, 255], [74, 92, 113, 255]);
            let accent = choose([61, 211, 216, 255], [0, 105, 120, 255]);
            let label = |p: &mut Page,
                         bounds: Box2,
                         s: &str,
                         size: f32,
                         color: Color,
                         bold: bool,
                         center: bool| {
                let rtl = s.chars().any(|c| ('\u{0600}'..='\u{06ff}').contains(&c));
                let align = if center {
                    Align::Center
                } else if ar {
                    Align::Right
                } else {
                    Align::Left
                };
                p.items.push(Item::Text(TextBox {
                    bounds,
                    text: s.into(),
                    font: "Alexandria".into(),
                    size,
                    color,
                    bold,
                    align,
                    rtl: Some(rtl),
                    ..Default::default()
                }));
            };
            rect(
                &mut p,
                Box2::new(-100., -100., 1224., 776.),
                choose([25, 29, 36, 255], [242, 246, 250, 255]),
            )?;
            label(
                &mut p,
                b(40., 28., 900., 40.),
                tr("Get the official set", "تنزيل الأيقونات الرسمية"),
                27.,
                ink,
                true,
                false,
            );
            label(
                &mut p,
                b(40., 75., 940., 32.),
                tr(
                    "Add official logos to Rosoom on this computer. The files come directly from the maker.",
                    "أضف الشعارات الرسمية إلى رسوم على هذا الجهاز. تُنزّل الملفات مباشرة من موقع الشركة.",
                ),
                16.,
                quiet,
                false,
                false,
            );
            for (i, item) in SOURCES.iter().enumerate() {
                let y = 133. + i as f32 * 54.;
                if item.id == src.id {
                    rect(
                        &mut p,
                        b(36., y, 270., 44.),
                        choose([32, 61, 70, 255], [212, 238, 241, 255]),
                    )?;
                }
                label(
                    &mut p,
                    b(52., y, 244., 44.),
                    item.maker,
                    16.,
                    if i == 0 { accent } else { ink },
                    i == 0,
                    false,
                );
            }
            rect(
                &mut p,
                b(334., 126., 650., 410.),
                choose([36, 42, 52, 255], [255; 4]),
            )?;
            label(
                &mut p,
                b(366., 149., 580., 34.),
                src.maker,
                22.,
                ink,
                true,
                false,
            );
            let host = src
                .archive
                .unwrap_or(src.terms)
                .split('/')
                .nth(2)
                .unwrap_or_default();
            label(
                &mut p,
                b(366., 193., 575., 26.),
                host,
                15.,
                quiet,
                false,
                false,
            );
            label(
                &mut p,
                b(366., 222., 575., 26.),
                &state.size_label(ar),
                15.,
                quiet,
                false,
                false,
            );
            label(
                &mut p,
                b(366., 267., 580., 24.),
                &src.attribution(ar),
                15.,
                quiet,
                true,
                false,
            );
            label(
                &mut p,
                b(366., 295., 582., 61.),
                &format!("“{}”", src.sentence),
                17.,
                ink,
                false,
                false,
            );
            label(
                &mut p,
                b(366., 365., 585., 28.),
                src.terms,
                15.,
                accent,
                false,
                false,
            );
            label(
                &mut p,
                b(366., 404., 580., 28.),
                tr(
                    "Nothing downloads until you agree.",
                    "لن يبدأ التنزيل إلا بعد موافقتك.",
                ),
                14.,
                quiet,
                false,
                false,
            );
            let primary = b(366., 452., 209., 48.);
            rect(&mut p, primary, accent)?;
            label(
                &mut p,
                primary,
                tr("I agree, download", "أوافق، ابدأ التنزيل"),
                17.,
                choose([18, 36, 44, 255], [255; 4]),
                true,
                true,
            );
            let secondary = b(592., 452., 233., 48.);
            rect(
                &mut p,
                secondary,
                choose([54, 63, 76, 255], [229, 236, 243, 255]),
            )?;
            label(
                &mut p,
                secondary,
                tr("Use a downloaded file", "استخدم ملفًا سبق تنزيله"),
                17.,
                ink,
                true,
                true,
            );
            let pix = rosoom_render::render(&p, 1024, 576, &rosoom_render::LocalText)?;
            let name = format!(
                "sets-{}-{}.png",
                tr("en", "ar"),
                if dark { "dark" } else { "light" }
            );
            std::fs::write(
                std::path::Path::new(&path).with_file_name(name),
                pix.encode_png()?,
            )?;
        }
    }
    Ok(())
}
