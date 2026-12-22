// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{Item, edit::DiagramSession, parse, write::write_svg};
#[cfg(feature = "bundled-fonts")]
use rosoom_render::{LocalText, picture, viewport};
#[cfg(feature = "bundled-fonts")]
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
#[test]
fn oversized_and_active_payloads_are_rejected() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let mut header = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    header.extend_from_slice(&8192u32.to_be_bytes().repeat(2));
    let svg=br#"<svg xmlns="http://www.w3.org/2000/svg"><image href="https://example.invalid/a.png"/></svg>"#;
    for url in [
        format!("data:image/png,{}", STANDARD.encode(header)),
        format!("data:image/svg+xml,{}", STANDARD.encode(svg)),
        format!("data:image/png,{}", "A".repeat(150000)),
    ] {
        let xml = image(&url);
        assert!(parse(xml.as_bytes()).is_err());
        assert!(DiagramSession::from_drawio(xml.as_bytes()).is_err());
    }
}
