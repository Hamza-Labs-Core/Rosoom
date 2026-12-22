// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    cloud::{SIGNS, symbol},
    *,
};
use rosoom_render::{LocalText, render};
#[test]
fn symbol_sheet() -> anyhow::Result<()> {
    let mut page = Page::new("Signs", 1792., 1120.);
    for dark in [false, true] {
        let x = if dark { 896. } else { 0. };
        let mut bg = preset("rect", Box2::new(x, 0., 896., 1120.), &[])?;
        for shape in &mut bg {
            shape.recolor(if dark {
                [21, 34, 52, 255]
            } else {
                [250, 252, 255, 255]
            });
            shape.stroke = None;
        }
        page.items.extend(bg.into_iter().map(Item::Shape));
        for (i, (name, _)) in SIGNS.iter().enumerate() {
            let col = i % 8;
            let row = i / 8;
            for (size, top, step) in [(32., 8., 44.), (48., 228., 60.), (96., 528., 116.)] {
                let n = 8;
                let scale = size / 24.;
                let w = 896. / n as f32;
                let dx = x + col as f32 * w + (w - size) / 2.;
                let dy = top + row as f32 * step;
                page.items.push(Item::Group {
                    opacity: 1.,
                    clip: None,
                    transform: Transform::from_row(scale, 0., 0., scale, dx, dy),
                    items: vec![Item::Svg(symbol(name, dark)?)],
                });
            }
        }
    }
    let pix = render(&page, 1792, 1120, &LocalText)?;
    if let Ok(path) = std::env::var("ROSOOM_SHEET") {
        std::fs::write(path, pix.encode_png()?)?;
    }
    Ok(())
}
#[test]
fn cluster() -> anyhow::Result<()> {
    use rosoom_core::{
        cloud::resolve,
        edit::{DiagramSession, Port},
    };
    for rtl in [false, true] {
        let mut s = DiagramSession::new_blank(720., 260.)?;
        let f = s.add_frame(
            0,
            Box2::new(22., 22., 676., 216.),
            if rtl {
                "عنقود التطبيقات"
            } else {
                "Application cluster"
            },
        )?;
        let mut prev = None;
        for (i, code) in ["ing", "svc", "deploy", "pod"].iter().enumerate() {
            let x = if rtl {
                568. - 160. * i as f32
            } else {
                88. + 160. * i as f32
            };
            let id = s.drop_icon(
                0,
                resolve(&format!("mxgraph.kubernetes.{code}")).unwrap(),
                x,
                90.,
                rtl,
            )?;
            if let Some(last) = prev {
                s.add_edge(
                    0,
                    (last, if rtl { Port::West } else { Port::East }),
                    (id, if rtl { Port::East } else { Port::West }),
                    false,
                    "",
                )?;
            }
            prev = Some(id);
        }
        let doc = s.to_document()?;
        let pix = render(&doc.pages[0], 720, 260, &LocalText)?;
        if let Ok(path) = std::env::var("ROSOOM_SHEET") {
            let p = std::path::Path::new(&path);
            let name = if rtl { "kube-ar" } else { "kube-en" };
            std::fs::write(p.with_file_name(format!("{name}.png")), pix.encode_png()?)?;
            std::fs::write(
                p.with_file_name(format!("{name}.drawio")),
                write::write_drawio(&s)?,
            )?;
        }
        s.fold_frame(0, f, true)?;
        assert!(s.to_document()?.pages[0].items.len() < doc.pages[0].items.len());
    }
    Ok(())
}
