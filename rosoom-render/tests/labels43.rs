// SPDX-License-Identifier: MPL-2.0
#![cfg(feature = "bundled-fonts")]
use rosoom_core::{
    Align, Anchor, Box2, Item, Page, TextBox, TextEngine, edit::DiagramSession, label::rich, parse,
    picture::PictureOptions,
};
use rosoom_render::{LocalText, ink_bounds};
mod support;

#[test]
fn final_check_pr43() {
    {
        let p =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../docs/orders-en.drawio");
        let bytes = std::fs::read(&p).unwrap();
        let vdoc = parse(&bytes).unwrap();
        let edoc = DiagramSession::from_drawio(&bytes)
            .unwrap()
            .to_document()
            .unwrap();
        let find_txt = |page: &Page, needle: &str| {
            page.items.iter().find_map(|i| match i {
                Item::Text(t) if t.text == needle => Some((t.bounds, t.align, t.insets)),
                _ => None,
            })
        };
        let v_deploy = find_txt(&vdoc.pages[0], "Deployment");
        let e_deploy = find_txt(&edoc.pages[0], "Deployment");
        let e_region = find_txt(&edoc.pages[0], "North region");
        assert_eq!(v_deploy.unwrap().0, e_deploy.unwrap().0);
        assert_eq!(
            e_region.map(|(_, a, p)| (a, p)),
            Some((Align::Left, [41., 4., 12., 4.]))
        );
    }

    {
        let mut s = DiagramSession::new_blank(800., 600.).unwrap();
        s.add_frame(0, Box2::new(40., 40., 300., 200.), "North region")
            .unwrap();
        let doc = s.to_document().unwrap();
        let t = doc.pages[0].items.iter().find_map(|i| match i {
            Item::Text(t) if t.text == "North region" => Some((t.align, t.insets)),
            _ => None,
        });
        assert_eq!(t, Some((Align::Left, [41., 4., 12., 4.])));
    }

    {
        let xml = r##"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
        <mxCell id="v1" value="OpaqueText" style="rounded=1;opacity=50;textOpacity=100;spacing=6;fillColor=#ffffff;fontColor=#000000;" vertex="1" parent="1">
          <mxGeometry x="10" y="10" width="120" height="60" as="geometry"/>
        </mxCell></root></mxGraphModel>"##;
        let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let doc = s.to_document().unwrap();
        let got = doc.pages[0].items.iter().find_map(|i| match i {
            Item::Text(t) if t.text == "OpaqueText" => Some((t.color[3], t.insets)),
            _ => None,
        });
        assert_eq!(got, Some((255, [6.; 4])));
    }

    {
        let xml = r##"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
        <mxCell id="v1" value="&lt;font color=&quot;#000000&quot;&gt;BlackInline&lt;/font&gt;" style="text;html=1;fontColor=#000000;" vertex="1" parent="1">
          <mxGeometry x="20" y="20" width="160" height="40" as="geometry"/>
        </mxCell></root></mxGraphModel>"##;
        let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let prep = PictureOptions::default().prepare(&s.pages()[0]);
        let lowered = prep.lower().unwrap();
        let run_col = lowered.items.iter().find_map(|i| match i {
            Item::Text(t) => Some((t.color, t.runs.first().and_then(|r| r.color))),
            _ => None,
        });
        let (outer, inner) = run_col.unwrap();
        assert_eq!(inner, Some(outer));
        assert_ne!(outer, [0, 0, 0, 255]);
    }

    {
        for (name, txt, rtl, w, h) in [
            (
                "arabic",
                "موافقة المدير التنفيذي على العقد",
                true,
                140.,
                80.,
            ),
            (
                "mixed",
                "الطلب 123 — Review API v2.5 (مكتمل)",
                true,
                180.,
                80.,
            ),
            (
                "long_latin",
                "https://example.invalid/supercalifragilisticexpialidocious/0123456789abcdef",
                false,
                100.,
                120.,
            ),
            (
                "long_arabic",
                "استسقيناكموهااستسقيناكموهااستسقيناكموهااستسقيناكموها",
                true,
                100.,
                120.,
            ),
        ] {
            let tb = TextBox {
                bounds: Box2::new(10., 10., w, h),
                text: txt.into(),
                size: 14.,
                rtl: Some(rtl),
                align: Align::Center,
                anchor: Anchor::Middle,
                ..Default::default()
            };
            let items = LocalText.layout(&tb).unwrap();
            let mut p = Page::new(name, w + 40., h + 40.);
            p.items = items;
            let ib = ink_bounds(&p, &LocalText);
            assert!(ib.unwrap().width() <= w + 2., "{name}");
        }

        let mut t = TextBox::default();
        rich(&mut t, "<b/>Hello");
        assert!(!t.runs.iter().any(|r| r.bold));
        rich(&mut t, "<script/>Hello");
        assert_eq!(t.text, "Hello");

        let mut tb = TextBox {
            bounds: Box2::new(0., 0., 200., 80.),
            anchor: Anchor::Bottom,
            size: 12.,
            ..Default::default()
        };
        rich(
            &mut tb,
            "<span style='font-size:8px'>Small</span><br><span style='font-size:32px'>Big</span>",
        );
        let mut p = Page::new("b", 200., 80.);
        p.items = LocalText.layout(&tb).unwrap();
        let ib = ink_bounds(&p, &LocalText).unwrap();
        assert!(ib.bottom() <= 80.);
    }
}

#[test]
fn picture_caption_reserves_the_icon_only_once() {
    let doc = parse(include_bytes!(
        "../../tests/drawio-compare/fixtures/08-embedded-images.drawio"
    ))
    .unwrap();
    let label = doc.pages[0]
        .items
        .iter()
        .find_map(|item| match item {
            Item::Text(t) if t.text == "Icon + Label" => Some(t),
            _ => None,
        })
        .unwrap();
    assert_eq!(label.bounds.x, 474.);
    assert_eq!(label.bounds.w, 136.);
    assert_eq!(label.insets[0], 0.);
}

#[test]
fn svg_wraps_styled_words_at_the_same_offsets_as_local_text() -> anyhow::Result<()> {
    let xml = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
    <mxCell id="a" vertex="1" parent="1" style="html=1;align=left;whiteSpace=wrap;fontSize=15;" value="&lt;b&gt;First second third fourth fifth sixth&lt;/b&gt;"><mxGeometry width="90" height="220" as="geometry"/></mxCell>
    </root></mxGraphModel>"#;
    let s = DiagramSession::from_drawio(xml.as_bytes())?;
    let doc = s.to_document()?;
    fn label(items: &[Item]) -> Option<&TextBox> {
        items.iter().find_map(|item| match item {
            Item::Text(t) => Some(t),
            Item::Group { items, .. } => label(items),
            _ => None,
        })
    }
    let t = label(&doc.pages[0].items).unwrap();
    let lines = t.shaped_lines()?;
    assert!(lines.len() > 1 && !lines.last().unwrap().truncated);
    let svg = rosoom_core::write::write_svg(&s, 0)?;
    let parsed = roxmltree::Document::parse(&svg)?;
    let words: Vec<_> = parsed
        .descendants()
        .filter(|n| n.has_tag_name("tspan"))
        .map(|n| {
            assert_eq!(n.attribute("font-weight"), Some("700"));
            n.text().unwrap().trim()
        })
        .collect();
    assert_eq!(
        words,
        lines
            .iter()
            .map(|l| t.text[l.range.clone()].trim())
            .collect::<Vec<_>>()
    );
    Ok(())
}

#[test]
fn tight_svg_preserves_visible_lines_and_full_title() -> anyhow::Result<()> {
    use rosoom_core::{Transform, edit::NodeKind, write::write_svg_region};
    for (index, raw) in [
        "<b>First second third fourth fifth sixth seventh eighth ninth</b>",
        "<b>first</b><br>second<br>third<br>fourth",
        "<b>الطلب الأول والثاني والثالث والرابع والخامس</b>",
        "أول<br>ثاني<br>ثالث<br>رابع",
        "Heading\nLine two\nLine three",
        "العنوان\nالسطر الثاني\nالسطر الثالث",
    ]
    .iter()
    .enumerate()
    {
        let session = if index < 4 {
            let value = raw.replace('<', "&lt;").replace('>', "&gt;");
            let xml = format!(
                r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" vertex="1" parent="1" style="html=1;whiteSpace=wrap;fontSize=16;" value="{value}"><mxGeometry x="50" y="50" width="110" height="30" as="geometry"/></mxCell></root></mxGraphModel>"#
            );
            DiagramSession::from_drawio(xml.as_bytes())?
        } else {
            let mut s = DiagramSession::new_blank(800., 500.)?;
            s.add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(40., 40., 140., 160.),
                *raw,
            )?;
            s
        };
        let page = &session.pages()[0];
        let lowered = page.lower()?;
        let bounds = ink_bounds(&lowered, &LocalText).unwrap();
        let x = bounds.left().floor();
        let y = bounds.top().floor();
        let w = bounds.right().ceil() - x;
        let h = bounds.bottom().ceil() - y;
        let region = Box2::new(x, y, w, h);
        let svg = write_svg_region(&session, 0, region)?;
        let doc = roxmltree::Document::parse(&svg)?;
        assert_eq!(
            doc.descendants()
                .find(|n| n.has_tag_name("title"))
                .unwrap()
                .text(),
            Some(page.nodes[0].label.as_str())
        );
        let visible: Vec<_> = doc
            .descendants()
            .filter(|n| n.has_tag_name("text"))
            .collect();
        assert_eq!(visible.len(), if index < 4 { 2 } else { 3 }, "{svg}");
        for line in visible {
            assert!(
                line.attribute("textLength").unwrap().parse::<f32>()? <= w,
                "{svg}"
            );
            assert!((y..y + h).contains(&line.attribute("y").unwrap().parse::<f32>()?));
        }
        let png = rosoom_render::viewport(
            &lowered,
            w as u32,
            h as u32,
            Transform::from_translate(-x, -y),
            &LocalText,
        )?;
        let raster = support::render_svg(&svg, w as u32, h as u32)?;
        if let Ok(path) = std::env::var("ROSOOM_SHEET") {
            let file = |ext: &str| {
                std::path::Path::new(&path).with_file_name(format!("tight-{index}.{ext}"))
            };
            std::fs::write(file("svg"), &svg)?;
            png.save_png(file("png"))?;
            raster.save_png(file("svg.png"))?;
        }
        // Check the painted lines independently of the SVG markup.
        let ink_rows = |pix: &rosoom_render::sk::Pixmap| -> Vec<_> {
            pix.pixels()
                .chunks_exact(w as usize)
                .enumerate()
                .filter_map(|(y, row)| {
                    if y < 4 || y + 4 >= h as usize {
                        return None;
                    }
                    row[4..row.len() - 4]
                        .iter()
                        .any(|p| {
                            p.alpha() > 200 && p.red() < 96 && p.green() < 114 && p.blue() < 149
                        })
                        .then_some(y)
                })
                .collect()
        };
        let a = ink_rows(&png);
        let b = ink_rows(&raster);
        assert!(!a.is_empty() && !b.is_empty(), "{index}");
        for row in &a {
            assert!(
                b.iter().any(|other| other.abs_diff(*row) <= 3),
                "{index} {a:?} {b:?}"
            );
        }
    }
    Ok(())
}
