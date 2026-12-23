// SPDX-License-Identifier: MPL-2.0
use base64::{Engine, engine::general_purpose::STANDARD};
use rosoom_core::*;
use rosoom_render::*;
use std::io::Write;

#[test]
fn preset_catalogue() {
    let mut count = 0;
    for name in include_str!("presets.txt").split_whitespace() {
        let xml = format!("<sp><prstGeom prst='{name}'/></sp>");
        let doc = parse(xml.as_bytes()).unwrap_or_else(|e| panic!("{name}: {e}"));
        let p = &doc.pages[0];
        let pix = render(p, 160, 90, &LocalText).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(pix.pixels().iter().any(|c| c.red() < 245), "blank {name}");
        let g = preset_geometry(name, Box2::new(0., 0., 200., 100.), &[]).unwrap();
        assert!(
            g.layers.iter().all(|l| l
                .path
                .points()
                .iter()
                .all(|p| p.x.is_finite() && p.y.is_finite())),
            "{name}"
        );
        assert!(
            g.text_rect.x.is_finite()
                && g.text_rect.y.is_finite()
                && g.sites.iter().all(|s| s.x.is_finite() && s.y.is_finite()),
            "{name}"
        );
        count += 1;
    }
    assert_eq!(count, 187);
}
#[test]
fn adjustment() {
    let b = Box2::new(0., 0., 100., 60.);
    let points = |adj| {
        preset("roundRect", b, &[("adj", adj)]).unwrap()[0]
            .path
            .points()
            .to_vec()
    };
    assert_ne!(points(16667.), points(40000.));
    assert!(
        points(40000.)
            .iter()
            .any(|p| p.x == 0. && (p.y - 24.).abs() < 0.001)
    );
}
const MODEL: &str = "<mxGraphModel pageWidth='320' pageHeight='120'><root><mxCell id='a' vertex='1' style='rounded=1;fillColor=#def2ff;gradientColor=#55aadd;strokeColor=#233952;strokeWidth=1.5'><mxGeometry x='10' y='30' width='100' height='60'/></mxCell><mxCell id='b' vertex='1' style='rhombus;fillColor=#d5e8fa;strokeColor=#233952;strokeWidth=1.5'><mxGeometry x='210' y='20' width='100' height='80'/></mxCell><mxCell edge='1' source='a' target='b' style='dashed=1;endArrow=classic;strokeColor=#233952;strokeWidth=1.5'/></root></mxGraphModel>";
fn compressed() -> String {
    let mut z = flate2::write::DeflateEncoder::new(Vec::new(), Default::default());
    z.write_all(MODEL.replace("<", "%3C").as_bytes()).unwrap();
    format!(
        "<mxfile><diagram name='One'>{}</diagram><diagram>{MODEL}</diagram></mxfile>",
        STANDARD
            .encode(z.finish().unwrap())
            .as_bytes()
            .chunks(40)
            .map(|s| std::str::from_utf8(s).unwrap())
            .collect::<Vec<_>>()
            .join("\n")
    )
}
#[test]
fn compressed_pages() {
    let doc = parse(compressed().as_bytes()).unwrap();
    assert_eq!(doc.pages.len(), 2);
    assert_eq!(doc.pages[0].items.len(), 3);
}
#[test]
fn embedded_svg() {
    let s = format!("<svg content=\"{}\"/>", compressed().replace('<', "&lt;"));
    assert_eq!(parse(s.as_bytes()).unwrap().pages.len(), 2);
}
#[test]
fn golden() {
    let page = &parse(MODEL.as_bytes()).unwrap().pages[0];
    let pix = render(page, 320, 120, &LocalText).unwrap();
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/diagram.png");
    if std::env::var_os("ROSOOM_BLESS").is_some() {
        pix.save_png(file).unwrap();
    }
    assert_eq!(
        pix.data(),
        resvg::tiny_skia::Pixmap::load_png(file).unwrap().data()
    );
}
#[cfg(feature = "bundled-fonts")]
#[test]
fn arabic() {
    let page = &parse("<sp><prstGeom prst='rect'/><t>مرحبا بالعالم 123</t></sp>".as_bytes())
        .unwrap()
        .pages[0];
    let pix = render(page, 320, 180, &LocalText).unwrap();
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/arabic.png");
    if std::env::var_os("ROSOOM_BLESS").is_some() {
        pix.save_png(file).unwrap();
    }
    let expected = sk::Pixmap::load_png(file).unwrap();
    assert_eq!(expected.width(), pix.width());
    let delta: usize = expected
        .data()
        .iter()
        .zip(pix.data())
        .map(|(a, b)| a.abs_diff(*b) as usize)
        .sum();
    assert!(delta < 1000, "Arabic glyph coverage changed by {delta}");
}
#[test]
fn hostile() {
    for s in [
        "<!DOCTYPE svg [<!ENTITY a 'a'>]><svg>&a;</svg>",
        "<svg><filter/></svg>",
        "<svg><pattern><script/></pattern></svg>",
        "<svg><use href='#x'/></svg>",
        "<svg width='9999999'/>",
        "<svg><script/></svg>",
        "<svg>",
        "<mxfile><diagram>!!!!</diagram></mxfile>",
    ] {
        assert!(parse(s.as_bytes()).is_err(), "{s}");
    }
    assert!(
        parse(format!("<svg>{}{}</svg>", "<g>".repeat(70), "</g>".repeat(70)).as_bytes()).is_err()
    );
}
#[test]
fn external() {
    let d=parse(br#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><image href="file:///secret" width="80" height="80"/></svg>"#).unwrap();
    assert_eq!(d.external[0], "file:///secret");
}
#[test]
fn canvas_cap() {
    assert!(render(&Page::new("x", 1., 1.), u32::MAX, u32::MAX, &LocalText).is_err());
}
