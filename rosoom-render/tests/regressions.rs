// SPDX-License-Identifier: MPL-2.0
use rosoom_core::*;
use rosoom_render::*;
fn preview(s: &str) -> anyhow::Result<Page> {
    let p = parse(s.as_bytes())?.pages.remove(0);
    render(&p, 320, 240, &LocalText)?;
    Ok(p)
}
fn svg(body: &str) -> String {
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' xmlns:xlink='http://www.w3.org/1999/xlink' width='100' height='100'>{body}</svg>"
    )
}
#[test]
fn svg_scale() {
    let x = svg(
        "<g transform='scale(10000)'><g transform='scale(10000)'><g transform='scale(10000)'><path d='M0 0 Q1e-10 0 1e-10 1e-10' stroke='red' stroke-linecap='round' stroke-width='1000'/></g></g></g>",
    );
    assert!(preview(&x).is_err(), "accepted extreme stroke transform")
}
#[test]
fn svg_numeric() {
    for body in [
        "<circle cx='1e23' r='1'/>",
        "<line x2='1e20'/>",
        "<text dx='1e30'>a</text>",
        "<linearGradient gradientTransform='scale(1e22)'/>",
        "<path style='stroke-width:1e20'/>",
        "<rect width='20' height='20' stroke='red' stroke-miterlimit='500'/>",
    ] {
        assert!(preview(&svg(body)).is_err(), "accepted {body}")
    }
    assert!(preview("<svg xmlns='http://www.w3.org/2000/svg' width='1000' height='1000' viewBox='0 0 1e-35 1e-35'/>").is_err());
}
#[test]
fn svg_local() {
    let x = svg(
        "<defs><linearGradient id='a'><stop stop-color='red'/><stop offset='1' stop-color='blue'/></linearGradient><linearGradient id='b' xlink:href='#a'/><path id='p' d='M10.5.5H90V90H0Z' fill='url(#b)'/></defs><use xlink:href='#p'/><text x='1.5em' y='10ex'>X</text>",
    );
    let p = preview(&x).unwrap();
    assert!(
        render(&p, 100, 100, &LocalText)
            .unwrap()
            .pixel(40, 40)
            .unwrap()
            .green()
            < 10
    );
    assert!(preview(&svg("<g id='p'><use href='#p'/></g>")).is_err());
}
#[test]
fn svg_work() {
    let s = svg(&"<rect width='100' height='100' fill-opacity='.5'/>".repeat(270));
    let p = parse(s.as_bytes()).unwrap();
    assert!(
        viewport_report(
            &p.pages[0],
            1000,
            1000,
            Transform::from_scale(10., 10.),
            &LocalText,
            &|| false
        )
        .unwrap()
        .partial,
        "uncharged SVG coverage"
    )
}
#[test]
fn thick_lines() {
    let body="<cxnSp><spPr><xfrm><off x='0' y='4762500'/><ext cx='9525000' cy='0'/></xfrm><prstGeom prst='line'/><ln w='4800600'/></spPr></cxnSp>".repeat(600);
    let p = parse(format!("<spTree>{body}</spTree>").as_bytes()).unwrap();
    assert!(
        viewport_report(
            &p.pages[0],
            2800,
            2800,
            Transform::from_scale(2.8, 2.8),
            &LocalText,
            &|| false
        )
        .unwrap()
        .partial,
        "uncharged horizontal strokes"
    )
}
#[test]
fn tiny_page() {
    assert!(
        parse(b"<mxGraphModel pageWidth='1e-40'/>").is_err(),
        "subpixel page accepted"
    )
}
#[test]
fn units() {
    let p=preview("<PageContents><Shape><Cell N='PinX' V='2in'/><Cell N='Width' V='1'/></Shape></PageContents>").unwrap();
    let Item::Shape(s) = &p.items[0] else {
        panic!()
    };
    assert_eq!(s.path.bounds().left(), 144.);
}
#[test]
fn coordinates() {
    let p = preview(
        "<cxnSp><xfrm><off x='-9000000000000000000'/><ext cx='9000000000000000000' cy='0'/></xfrm><prstGeom prst='line'/></cxnSp>",
    );
    if let Ok(p) = p
        && let Item::Connector { points, .. } = &p.items[0]
    {
        assert!(points[0].0.abs() <= 100000., "extreme EMU")
    }
    // The limit is for where a cell stands. What is in it can go further, as the
    // right side of this one does. draw.io's `text` stands at the left of its
    // cell, after a spacing of 2 px.
    for (style, spacing) in [("text", 2.), ("text;align=center", 0.)] {
        let cells=(1..=20).map(|i|format!("<mxCell id='{i}' parent='{}' vertex='1' style='{style}' value='x'><mxGeometry x='100000'/></mxCell>",i-1)).collect::<String>();
        if let Ok(p) = preview(&format!("<mxGraphModel>{cells}</mxGraphModel>")) {
            for i in p.items {
                if let Item::Text(t) = i {
                    assert!(t.bounds.x <= 100000. + spacing, "parent accumulation")
                }
            }
        }
    }
}
#[test]
fn hairline() {
    preview("<cxnSp><xfrm><ext cx='900000' cy='0'/></xfrm><prstGeom prst='line'/><ln w='0'/><t>line</t></cxnSp>").unwrap();
}
#[test]
fn ignored_odf() {
    let p=preview("<document-content><page><foo width='100%'/><a href='https://example.org'><rect x='200' width='20' height='30'><p>One</p><p>Two</p></rect></a></page></document-content>").unwrap();
    assert!(p.hit(205., 10.).is_some());
    assert!(
        p.items
            .iter()
            .any(|i| matches!(i,Item::Text(t) if t.text=="One\nTwo"))
    );
}
#[test]
fn edge_style() {
    let p=preview("<mxGraphModel><root><mxCell id='a' vertex='1'><mxGeometry width='80' height='40'/></mxCell><mxCell edge='1' source='a' style='strokeColor=#f00;strokeWidth=4;undashed=1;endArrow=none'><mxGeometry><mxPoint x='40' y='100'/><mxPoint as='targetPoint' x='200' y='100'/></mxGeometry></mxCell></root></mxGraphModel>").unwrap();
    let Item::Connector { points, stroke } = &p.items[1] else {
        panic!()
    };
    assert_eq!(points[0], (40., 40.));
    assert_eq!(stroke.color, [255, 0, 0, 255]);
    assert_eq!(stroke.width, 4.);
    assert!(stroke.dash.is_empty());
}
#[test]
fn xml_styles() {
    let p=preview("<cxnSp><prstGeom prst='line'/><ln><tailEnd/><headEnd/><prstDash/><solidFill><srgbClr val='FF0000'/></solidFill></ln></cxnSp>").unwrap();
    let Item::Connector { stroke, .. } = &p.items[0] else {
        panic!()
    };
    assert!(
        !stroke.start_arrow && !stroke.end_arrow && stroke.dash.is_empty(),
        "unexpected default markers"
    );
    assert_eq!(stroke.color, [255, 0, 0, 255]);
}
#[test]
fn gradient() {
    let p=preview("<sp><spPr><prstGeom prst='rect'/><gradFill><gsLst><gs pos='20000'><srgbClr val='FFFFFF'/></gs><gs pos='90000'><srgbClr val='000000'/></gs></gsLst><lin ang='5400000'/></gradFill></spPr></sp>").unwrap();
    let Item::Shape(s) = &p.items[0] else {
        panic!()
    };
    let Some(Fill::Linear { start, end, stops }) = &s.fill else {
        panic!()
    };
    assert!((end.0 - start.0).abs() < 0.01, "gradient angle ignored");
    assert_eq!(stops[0].0, 0.2);
}
#[test]
fn plain() {
    let p=preview("<mxGraphModel><root link='bad'><mxCell vertex='1' value='a &lt; b' style='fillColor=#fff'><mxGeometry/></mxCell></root></mxGraphModel>").unwrap();
    assert!(p.links.is_empty(), "root link leaked");
    assert!(matches!(&p.items[1],Item::Text(t) if t.text=="a < b"));
    assert!(
        matches!(&p.items[0],Item::Shape(s) if matches!(s.fill,Some(Fill::Solid([255,255,255,255]))))
    );
}
#[test]
fn flow() {
    let mut bad = vec![];
    for k in [
        "AlternateProcess",
        "PredefinedProcess",
        "InternalStorage",
        "Preparation",
        "MagneticTape",
        "MagneticDisk",
        "MagneticDrum",
        "Display",
    ] {
        let p = preview(&format!("<sp><prstGeom prst='flowChart{k}'/></sp>")).unwrap();
        if p.items.len() == 1 && matches!(&p.items[0],Item::Shape(s) if s.path.points().len()<=4) {
            bad.push(k)
        }
    }
    assert!(bad.is_empty(), "plain rectangles {bad:?}");
}
#[test]
fn adjusted() {
    let mut bad = vec![];
    for k in [
        "bentConnector3",
        "bentConnector4",
        "bentConnector5",
        "curvedConnector3",
        "curvedConnector4",
        "curvedConnector5",
        "leftRightArrow",
        "upDownArrow",
    ] {
        let run = |v| {
            let p=preview(&format!("<sp><prstGeom prst='{k}'><gd name='adj1' fmla='val {v}'/><gd name='adj2' fmla='val {v}'/><gd name='adj3' fmla='val {v}'/></prstGeom></sp>")).unwrap();
            render(&p, 128, 128, &LocalText).unwrap()
        };
        if run(25000).data() == run(40000).data() {
            bad.push(k)
        }
    }
    assert!(bad.is_empty(), "ignored adjustments {bad:?}");
}

#[test]
fn zero_width_drawio_connector_renders_cleanly() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<mxfile><diagram id="p1" name="P1"><mxGraphModel pageWidth="400" pageHeight="300"><root>
<mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="e1" value="ZeroEdge" style="html=0;strokeColor=#000000;strokeWidth=0;" edge="1" parent="1">
<mxGeometry relative="1" as="geometry"><mxPoint x="20" y="20" as="sourcePoint"/><mxPoint x="200" y="100" as="targetPoint"/></mxGeometry>
</mxCell>
</root></mxGraphModel></diagram></mxfile>"#;
    let doc = parse(xml.as_bytes()).expect("parse zero-width connector drawio");
    render(&doc.pages[0], 256, 192, &LocalText)
        .expect("page with zero-width connector must render without invalid stroke error");
}
#[test]
fn a_page_that_must_be_whole_gets_more_room() {
    let cells: String = (0..2000)
        .map(|i| {
            let (x, y) = (i % 50 * 98 + 10, i / 50 * 98 + 10);
            format!("<mxCell id='c{i}' vertex='1' parent='1' value='Order&#10;Paid in full today' style='fillColor=#ffffff;'><mxGeometry x='{x}' y='{y}' width='70' height='50' as='geometry'/></mxCell>")
        })
        .collect();
    let mut page = parse(format!("<mxGraphModel pageWidth='5000' pageHeight='4000'><root><mxCell id='0'/><mxCell id='1' parent='0'/>{cells}</root></mxGraphModel>").as_bytes())
        .unwrap()
        .pages
        .remove(0);
    page.background = None;
    let there = Transform::from_scale(0.2, 0.2);
    let seen = viewport_report(&page, 1000, 800, there, &LocalText, &|| false).unwrap();
    assert!(seen.partial, "the usual room is enough for this page");
    let whole = render_whole(&page, 1000, 800, there, &LocalText, &|| false).unwrap();
    // The last shape is there too, and nothing lies under the page.
    assert_eq!(whole.pixel(970, 773).unwrap().alpha(), 255);
    assert_eq!(whole.pixel(999, 799).unwrap().alpha(), 0);
}
