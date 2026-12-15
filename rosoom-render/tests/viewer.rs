use base64::{Engine, engine::general_purpose::STANDARD};
use rosoom_core::*;
use rosoom_render::*;
use std::io::Write;

#[test]
fn preset_catalogue() {
    let mut count = 0;
    for name in include_str!("presets.txt").split_whitespace() {
        let xml = format!("<sp><prstGeom prst='{name}'/></sp>");
        assert!(parse(xml.as_bytes()).is_ok(), "{name}");
        count += 1;
    }
    assert_eq!(count, 187);
}
#[test]
fn adjustment() {
    let b = Box2::new(0., 0., 100., 60.);
    assert_ne!(
        format!("{:?}", preset("roundRect", b, &[]).unwrap()),
        format!("{:?}", preset("roundRect", b, &[("adj", 40000.)]).unwrap())
    );
}
const MODEL: &str = "<mxGraphModel pageWidth='320' pageHeight='120'><root><mxCell id='a' vertex='1' style='rounded=1;fillColor=#def2ff;gradientColor=#55aadd'><mxGeometry x='10' y='30' width='100' height='60'/></mxCell><mxCell id='b' vertex='1' style='rhombus'><mxGeometry x='210' y='20' width='100' height='80'/></mxCell><mxCell edge='1' source='a' target='b' style='dashed=1;endArrow=classic'/></root></mxGraphModel>";
fn compressed() -> String {
    let mut z = flate2::write::DeflateEncoder::new(Vec::new(), Default::default());
    z.write_all(MODEL.replace("<", "%3C").as_bytes()).unwrap();
    format!(
        "<mxfile><diagram name='One'>{}</diagram><diagram>{MODEL}</diagram></mxfile>",
        STANDARD.encode(z.finish().unwrap())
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
#[test]
fn arabic() {
    let page = &parse("<sp><prstGeom prst='rect'/><t>مرحبا بالعالم 123</t></sp>".as_bytes())
        .unwrap()
        .pages[0];
    let mut plain = page.clone();
    plain.items.retain(|i| !matches!(i, Item::Text(_)));
    assert_ne!(
        render(page, 320, 180, &LocalText).unwrap().data(),
        render(&plain, 320, 180, &LocalText).unwrap().data()
    );
}
#[test]
fn hostile() {
    for s in [
        "<!DOCTYPE svg [<!ENTITY a 'a'>]><svg>&a;</svg>",
        "<svg><filter/></svg>",
        "<svg><pattern/></svg>",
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
