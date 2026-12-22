// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{Item, edit::DiagramSession, parse, write::write_svg};
#[cfg(feature = "bundled-fonts")]
use rosoom_render::{LocalText, picture, viewport};
const SAMPLE: &str = include_str!("../../tests/drawio-compare/fixtures/08-embedded-images.drawio");

#[cfg(feature = "bundled-fonts")]
#[test]
fn artwork_is_visible_in_the_viewer_editor_and_exports() -> anyhow::Result<()> {
    for xml in [
        SAMPLE.to_owned(),
        SAMPLE
            .replace("image/png,", "image/png;base64,")
            .replace("image/svg+xml,", "image/svg+xml;base64,"),
    ] {
        let doc = parse(xml.as_bytes())?;
        assert!(doc.external.is_empty());
        let mut s = DiagramSession::from_drawio(xml.as_bytes())?;
        for page in [&doc.pages[0], &s.pages()[0].lower()?] {
            let pix = viewport(
                page,
                680,
                320,
                rosoom_core::Transform::identity(),
                &LocalText,
            )?;
            assert!(
                pix.pixel(81, 72).unwrap().green() > 140 && pix.pixel(81, 72).unwrap().red() < 60
            );
            assert!(
                pix.pixel(275, 76).unwrap().blue() > 200 && pix.pixel(275, 76).unwrap().red() < 120
            );
            assert!(pix.pixel(443, 91).unwrap().red() < 65);
        }
        let pix = picture(&s.pages()[0], Default::default(), 680, 320, &LocalText)?;
        assert!(
            pix.pixels()
                .iter()
                .filter(|p| p.blue() > 200 && p.red() < 120)
                .count()
                > 1000
        );
        let svg = write_svg(&s, 0)?;
        assert_eq!(svg.matches("data:image/png;base64,").count(), 2);
        assert!(svg.contains("<path "));
        let id = s.pages()[0].nodes[0].id;
        s.move_node(0, id, 8., 0.)?;
        let saved = rosoom_core::write::write_drawio(&s)?;
        let r = DiagramSession::from_drawio(saved.as_bytes())?;
        assert_eq!(r.pages()[0].nodes[0].bounds.x, 68.);
        assert_eq!(
            write_svg(&r, 0)?.matches("data:image/png;base64,").count(),
            2
        );
    }
    Ok(())
}

fn image(url: &str) -> String {
    format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="v" vertex="1" parent="1" style="shape=image;image={url};"><mxGeometry width="180" height="90" as="geometry"/></mxCell></root></mxGraphModel>"#
    )
}
#[test]
fn linked_images_have_inert_named_placeholders() -> anyhow::Result<()> {
    let url = "https://example.invalid/a.png";
    let xml = image(url);
    let d = parse(xml.as_bytes())?;
    assert_eq!(d.external, [url]);
    assert!(
        d.pages[0]
            .items
            .iter()
            .any(|i| matches!(i,Item::Text(t) if t.text==url))
    );
    let svg = write_svg(&DiagramSession::from_drawio(xml.as_bytes())?, 0)?;
    assert!(svg.contains(url) && !svg.contains("href="));
    Ok(())
}
const JPEG: &str = "data:image/jpeg;base64,/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/2wBDAQkJCQwLDBgNDRgyIRwhMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjL/wAARCAACAAQDASIAAhEBAxEB/8QAFQABAQAAAAAAAAAAAAAAAAAAAAb/xAAUEAEAAAAAAAAAAAAAAAAAAAAA/8QAFAEBAAAAAAAAAAAAAAAAAAAABv/EABQRAQAAAAAAAAAAAAAAAAAAAAD/2gAMAwEAAhEDEQA/AI8A8Fn/2Q==";
fn mixed(url: &str) -> String {
    image(url).replace("</root>",&format!(r#"<mxCell id="good" vertex="1" parent="1" style="shape=image;image={JPEG};"><mxGeometry x="200" width="90" height="60" as="geometry"/></mxCell></root>"#))
}
fn raster_box(xml: &str) -> rosoom_core::Box2 {
    let doc = parse(xml.as_bytes()).unwrap();
    let b = doc.pages[0]
        .items
        .iter()
        .find_map(|v| match v {
            Item::Shape(s) if matches!(s.fill, Some(rosoom_core::Fill::Image { .. })) => {
                Some(s.path.bounds())
            }
            _ => None,
        })
        .unwrap();
    rosoom_core::Box2::new(b.x(), b.y(), b.width(), b.height())
}
#[test]
fn jpeg_aspect_alignment_and_original_bytes() {
    let xml = image(JPEG).replace("height=\"90\"", "height=\"180\"");
    assert_eq!(raster_box(&xml), rosoom_core::Box2::new(0., 45., 180., 90.));
    assert_eq!(
        raster_box(&xml.replace("shape=image;", "shape=image;imageAspect=0;")),
        rosoom_core::Box2::new(0., 0., 180., 180.)
    );
    assert_eq!(
        raster_box(&xml.replace(
            "shape=image;",
            "shape=label;imageAlign=right;imageVerticalAlign=bottom;textDirection=rtl;"
        )),
        rosoom_core::Box2::new(150., 150., 24., 24.)
    );
    let svg = write_svg(&DiagramSession::from_drawio(xml.as_bytes()).unwrap(), 0).unwrap();
    assert!(svg.contains(JPEG));
    let png = SAMPLE
        .split_once("image=data:image/png,")
        .unwrap()
        .1
        .split(';')
        .next()
        .unwrap();
    assert!(
        write_svg(&DiagramSession::from_drawio(SAMPLE.as_bytes()).unwrap(), 0)
            .unwrap()
            .contains(png)
    );
}
fn survives(url: &str) -> anyhow::Result<()> {
    let xml = mixed(url);
    let d = parse(xml.as_bytes())?;
    assert!(d.external.is_empty());
    assert!(d.pages[0].items.iter().any(|i|matches!(i,Item::Placeholder{reference,..} if reference.contains("can't be shown")&&reference.contains("تعذّر"))));
    assert_eq!(raster_box(&xml).w, 90.);
    let mut s = DiagramSession::from_drawio(xml.as_bytes())?;
    let id = s.pages()[0].nodes[1].id;
    s.move_node(0, id, 9., 0.)?;
    let saved = rosoom_core::write::write_drawio(&s)?;
    assert!(saved.contains(url));
    assert_eq!(
        DiagramSession::from_drawio(saved.as_bytes())?.pages()[0].nodes[1]
            .bounds
            .x,
        209.
    );
    Ok(())
}
#[test]
fn bad_pictures_are_local_to_one_cell() -> anyhow::Result<()> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let mut header = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    header.extend_from_slice(&32768u32.to_be_bytes().repeat(2));
    let svg=br#"<svg xmlns="http://www.w3.org/2000/svg"><image href="https://example.invalid/a.png"/></svg>"#;
    for url in [
        format!("data:image/png,{}", STANDARD.encode(header)),
        format!("data:image/svg+xml,{}", STANDARD.encode(svg)),
        format!("data:image/svg+xml,{}", "A".repeat(150000)),
        "data:image/gif,AAAA".into(),
        "data:image/webp,AAAA".into(),
        "data:image/jpeg,AAAA".into(),
        "data:image/png,AAAA".into(),
        "data:image/png,bad!".into(),
    ] {
        survives(&url)?;
    }
    Ok(())
}
#[test]
fn too_many_links_keep_their_placeholders() -> anyhow::Result<()> {
    let cells=(0..1025).map(|i|format!(r#"<mxCell id="p{i}" vertex="1" parent="1" style="shape=image;image=https://example.invalid/{i};"><mxGeometry width="90" height="40" as="geometry"/></mxCell>"#)).collect::<String>();
    let xml = image(JPEG).replace("</root>", &(cells + "</root>"));
    let d = parse(xml.as_bytes())?;
    assert_eq!(d.external.len(), 1024);
    assert_eq!(
        d.pages[0]
            .items
            .iter()
            .filter(|v| matches!(v, Item::Placeholder { .. }))
            .count(),
        1025
    );
    let mut s = DiagramSession::from_drawio(xml.as_bytes())?;
    let id = s.pages()[0].nodes[0].id;
    s.move_node(0, id, 2., 0.)?;
    assert!(rosoom_core::write::write_drawio(&s)?.contains("https://example.invalid/1024;"));
    Ok(())
}

#[test]
fn image_count_leaves_original_cells_editable() -> anyhow::Result<()> {
    let cells=(0..1024).map(|i|format!(r#"<mxCell id="p{i}" vertex="1" parent="1" style="shape=image;image={JPEG};"><mxGeometry y="100" width="90" height="40" as="geometry"/></mxCell>"#)).collect::<String>();
    let xml = image(JPEG).replace("</root>", &(cells + "</root>"));
    let d = parse(xml.as_bytes())?;
    assert_eq!(
        d.pages[0]
            .items
            .iter()
            .filter(|v| matches!(v, Item::Placeholder { .. }))
            .count(),
        1
    );
    let mut session = DiagramSession::from_drawio(xml.as_bytes())?;
    session.move_node(0, session.pages()[0].nodes[0].id, 5., 0.)?;
    let saved = rosoom_core::write::write_drawio(&session)?;
    assert_eq!(saved.matches(JPEG).count(), 1025);
    Ok(())
}

#[test]
#[ignore = "large encoded payload, run in release mode"]
fn individual_encoded_limit_preserves_bad_data() -> anyhow::Result<()> {
    survives(&format!(
        "data:image/png,{}",
        "A".repeat(16 * 1024 * 1024 + 1)
    ))
}
