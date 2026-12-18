// SPDX-License-Identifier: MPL-2.0
use rosoom_core::*;
use rosoom_render::*;
fn svg(s: &str) -> String {
    format!("<svg xmlns='http://www.w3.org/2000/svg' width='100' height='100'>{s}</svg>")
}
fn page(s: &str) -> Page {
    parse(s.as_bytes()).unwrap().pages.remove(0)
}
fn ink(s: &str) {
    let p = page(s);
    let pix = render(&p, 320, 320, &LocalText).unwrap();
    assert!(
        pix.pixels().iter().any(|c| c.red() < 245),
        "missing visible sibling"
    )
}
macro_rules! odd {
    ($name:ident,$before:literal,$odd:literal,$after:literal) => {
        #[test]
        fn $name() {
            ink(concat!($before, $odd, $after))
        }
    };
}
odd!(
    far_vertex,
    "<mxGraphModel><mxCell id='a' vertex='1'><mxGeometry/></mxCell>",
    "<mxCell vertex='1'><mxGeometry x='1e6'/></mxCell>",
    "</mxGraphModel>"
);
odd!(
    auto_width,
    "<mxGraphModel><mxCell id='a' vertex='1'><mxGeometry/></mxCell>",
    "<mxCell vertex='1'><mxGeometry width='auto'/></mxCell>",
    "</mxGraphModel>"
);
odd!(
    bad_edge_label,
    "<mxGraphModel><mxCell id='a' vertex='1'><mxGeometry/></mxCell>",
    "<mxCell edge='1' source='a' value='lbl'><mxGeometry x='NaN' relative='1'><mxPoint as='targetPoint' x='100' y='100'/></mxGeometry></mxCell>",
    "</mxGraphModel>"
);
odd!(
    odg_pct_rect,
    "<document-content><page><rect/>",
    "<rect width='100%'/>",
    "</page></document-content>"
);
odd!(
    odg_pct_frame,
    "<document-content><page><rect/>",
    "<frame width='100%'><text-box><p>t</p></text-box></frame>",
    "</page></document-content>"
);
odd!(
    odg_transform,
    "<document-content><page><rect/>",
    "<rect transform='scale(20000)'/>",
    "</page></document-content>"
);
odd!(
    odg_line,
    "<document-content><page><rect/>",
    "<line x2='1e6'/>",
    "</page></document-content>"
);
odd!(
    odg_aspect,
    "<document-content><page><rect/>",
    "<rect width='0.00001' height='40'/>",
    "</page></document-content>"
);
odd!(
    dml_rot,
    "<wsDr><sp><prstGeom prst='rect'/></sp><sp><spPr>",
    "<xfrm rot='1.5'/><prstGeom prst='rect'/>",
    "</spPr></sp></wsDr>"
);
odd!(
    dml_off,
    "<wsDr><sp><prstGeom prst='rect'/></sp><sp><spPr>",
    "<xfrm><off x='99999999999'/></xfrm><prstGeom prst='rect'/>",
    "</spPr></sp></wsDr>"
);
odd!(
    dml_adj,
    "<wsDr><sp><prstGeom prst='rect'/></sp><sp><spPr>",
    "<prstGeom prst='roundRect'><gd name='adj' fmla='val 5e'/></prstGeom>",
    "</spPr></sp></wsDr>"
);
odd!(
    dml_size,
    "<wsDr><sp><prstGeom prst='rect'/></sp><sp><spPr>",
    "<prstGeom prst='rect'/></spPr><txBody><p><r><rPr sz='99999999'/><t>x</t></r></p></txBody><spPr>",
    "</spPr></sp></wsDr>"
);
odd!(
    far_pin,
    "<PageContents><Shape/><Shape>",
    "<Cell N='PinX' V='1e9'/>",
    "</Shape></PageContents>"
);
odd!(
    formula,
    "<PageContents><Shape/><Shape>",
    "<Cell N='Width' V='=GUARD(1)'/>",
    "</Shape></PageContents>"
);
odd!(
    visio_aspect,
    "<PageContents><Shape/><Shape>",
    "<Cell N='Width' V='0.000001'/>",
    "</Shape></PageContents>"
);
odd!(
    percent_link,
    "<svg xmlns='http://www.w3.org/2000/svg' width='100' height='100'>",
    "<a href='https://example.test'><rect width='100%' height='50'/></a>",
    "</svg>"
);
odd!(
    opacity,
    "<svg xmlns='http://www.w3.org/2000/svg' width='100' height='100'>",
    "<g opacity='0.5'><rect width='50' height='50'/></g>",
    "</svg>"
);
odd!(
    id_number,
    "<svg xmlns='http://www.w3.org/2000/svg' width='100' height='100'>",
    "<defs><linearGradient id='grad100001'><stop stop-color='black'/></linearGradient></defs><rect width='80' height='40' style='fill:url(#grad100001)'/>",
    "</svg>"
);
odd!(
    effect_clippath,
    "<svg xmlns='http://www.w3.org/2000/svg' width='100' height='100'>",
    "<defs><clipPath id='m'><rect width='10' height='10'/></clipPath></defs><rect width='50' height='50' clip-path='url(#m)'/>",
    "</svg>"
);
odd!(
    effect_mask,
    "<svg xmlns='http://www.w3.org/2000/svg' width='100' height='100'>",
    "<defs><mask id='m'><rect width='10' height='10'/></mask></defs><rect width='50' height='50' mask='url(#m)'/>",
    "</svg>"
);
odd!(
    effect_pattern,
    "<svg xmlns='http://www.w3.org/2000/svg' width='100' height='100'>",
    "<defs><pattern id='m'><rect width='10' height='10'/></pattern></defs><rect width='50' height='50' fill='url(#m)'/>",
    "</svg>"
);
odd!(
    effect_marker,
    "<svg xmlns='http://www.w3.org/2000/svg' width='100' height='100'>",
    "<defs><marker id='m'><rect width='10' height='10'/></marker></defs><rect width='50' height='50' marker-start='url(#m)'/>",
    "</svg>"
);
#[test]
fn duplicate() {
    let s = svg("<g id='a'><rect width='10' height='10'/></g><g id='a'/><use href='#a'/>");
    assert!(parse(s.as_bytes()).is_err(), "duplicate SVG id accepted");
}
#[test]
fn urls() {
    let d=parse(svg("<rect width='10' height='10' style='fill:url(#g);cursor:url(https://example.test/c)'/>").as_bytes()).unwrap();
    assert!(
        d.external.iter().any(|u| u.contains("example.test")),
        "external cursor hidden"
    );
}
#[test]
fn svg_text_numbers() {
    for k in ["rotate", "baseline-shift"] {
        assert!(
            parse(svg(&format!("<text {k}='1e25'>T</text>")).as_bytes()).is_err(),
            "accepted {k}"
        )
    }
}
#[test]
fn gradient_scale() {
    for t in ["scale(10000) scale(10000)", "skewX(89.9999)"] {
        let s = svg(&format!(
            "<linearGradient id='g' gradientTransform='{t}'><stop stop-color='red'/><stop offset='1' stop-color='blue'/></linearGradient><rect width='10' height='10' fill='url(#g)'/>"
        ));
        assert!(parse(s.as_bytes()).is_err(), "accepted {t}")
    }
}
#[test]
fn no_line() {
    for k in ["line", "straightConnector1"] {
        let p = page(&format!(
            "<cxnSp><spPr><prstGeom prst='{k}'/><ln><noFill/></ln></spPr></cxnSp>"
        ));
        assert!(
            render(&p, 320, 180, &LocalText)
                .unwrap()
                .pixels()
                .iter()
                .all(|c| c.red() == 255),
            "painted invisible line"
        )
    }
}
#[test]
fn mapped_odg() {
    let p = page(
        "<document-content><page><rect/><rect transform='scale(10000)' width='100000'/></page></document-content>",
    );
    for i in p.items {
        if let Item::Shape(s) = i {
            assert!(
                s.path.bounds().right() <= 100000.,
                "transformed shape out of bounds"
            )
        }
    }
}
#[test]
fn adjusted_bounds() {
    if let Ok(v) = preset(
        "bentConnector3",
        Box2::new(0., 0., 100000., 100.),
        &[("adj1", 21600000.)],
    ) {
        assert!(v[0].path.bounds().right() <= 100000., "unbounded guide")
    }
}
#[test]
fn offscreen() {
    let mut s = String::from("<mxGraphModel pageWidth='1600' pageHeight='1000'>");
    for i in 0..700 {
        s += &format!(
            "<mxCell vertex='1'><mxGeometry x='{}' y='{}' width='40' height='30'/></mxCell>",
            i % 40 * 40,
            i / 40 * 30
        )
    }
    let p = page(&(s + "</mxGraphModel>"));
    viewport(&p, 2800, 1800, Transform::from_scale(18., 18.), &LocalText).unwrap();
}
#[test]
fn full_svg() {
    render(
        &page(&svg(&"<rect width='100' height='100'/>".repeat(33))),
        2800,
        2800,
        &LocalText,
    )
    .unwrap();
}
#[test]
fn hollow_svg() {
    render(
        &page(&svg(
            &"<rect width='100' height='100' stroke='red' fill='none'/>".repeat(40),
        )),
        2800,
        2800,
        &LocalText,
    )
    .unwrap();
}
#[test]
fn wide_stroke() {
    let mut zig = String::new();
    for i in 0..320 {
        zig += &format!(
            "<mxPoint x='{}' y='{}'/>",
            450 + i % 2 * 100,
            450 + i / 2 % 2 * 50
        )
    }
    let edge = format!(
        "<mxCell edge='1' style='strokeWidth=512;dashed=1;endArrow=none'><mxGeometry><mxPoint as='sourcePoint' x='450' y='450'/><Array>{zig}</Array><mxPoint as='targetPoint' x='550' y='550'/></mxGeometry></mxCell>"
    );
    let p = page(&format!(
        "<mxGraphModel pageWidth='1000' pageHeight='1000'>{edge}</mxGraphModel>"
    ));
    assert!(
        viewport_report(
            &p,
            2800,
            2800,
            Transform::from_scale(2.8, 2.8),
            &LocalText,
            &|| false
        )
        .unwrap()
        .partial,
        "wide zigzag work unbounded"
    );
}
#[test]
fn groups() {
    let mut p = page(
        "<mxGraphModel><mxCell vertex='1' value='WWWWWWWWWW'><mxGeometry width='60' height='40'/></mxCell></mxGraphModel>",
    );
    for _ in 0..3 {
        p.items = vec![Item::Group {
            items: p.items,
            opacity: 1.,
            transform: Transform::identity(),
            clip: None,
        }]
    }
    render(&p, 800, 800, &Overflow).unwrap();
}

#[test]
fn overflowing_labels_dropped() {
    // 64 small cells whose wrapped labels overflow the cell.
    let mut s = String::from(
        "<mxGraphModel pageWidth='800' pageHeight='800'><root><mxCell id='0'/><mxCell id='1' parent='0'/>",
    );
    for i in 0..64 {
        s += &format!(
            "<mxCell id='v{i}' vertex='1' parent='1' value='WWWWWWWWWW' style='fillColor=none;strokeColor=none'><mxGeometry x='{}' y='{}' width='60' height='40' as='geometry'/></mxCell>",
            (i % 8) * 100 + 10,
            (i / 8) * 100 + 10
        );
    }
    s += "</root></mxGraphModel>";
    let p = parse(s.as_bytes()).unwrap().pages.remove(0);
    let pix = render(&p, 2800, 2800, &Overflow).unwrap();
    let k = pix.width() as f32 / 800.;
    let mut empty = vec![];
    for i in 0..64 {
        let (x0, y0) = (
            ((i % 8) * 100 + 10) as f32 * k,
            ((i / 8) * 100 + 10) as f32 * k,
        );
        let mut ink = 0;
        for y in (y0 as u32)..((y0 + 40. * k) as u32) {
            for x in (x0 as u32)..((x0 + 60. * k) as u32) {
                if pix.pixel(x, y).unwrap().red() < 128 {
                    ink += 1
                }
            }
        }
        if ink == 0 {
            empty.push(i)
        }
    }
    println!(
        "labels with no ink at fit 2800: {} of 64: {:?}",
        empty.len(),
        empty
    );
    assert!(empty.is_empty(), "overflowing labels silently dropped");
}

struct Overflow;
impl TextEngine for Overflow {
    fn layout(&self, t: &TextBox) -> anyhow::Result<Vec<Item>> {
        let mut b = t.bounds;
        b.w += 20.;
        Ok(preset("rect", b, &[])?
            .into_iter()
            .map(Item::Shape)
            .collect())
    }
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn caret_and_span() {
    let lines = nosos_text::layout(
        "abc\nxyz",
        &[],
        nosos_text::Options {
            width: 200.,
            max_lines: 2,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(lines.len(), 2);
    let caret: nosos_text::Caret = lines[0].hit(0.);
    assert_eq!(caret.byte, 0);
    let span: Option<usize> = lines[0].glyphs[0].span;
    assert_eq!(span, None);
}

#[test]
fn composed_svg() {
    let s = svg(
        "<g transform='translate(20 10)' opacity='.5'><rect width='40' height='50'/><rect width='30' height='50' x='10'/></g>",
    );
    let pix = render(&page(&s), 100, 100, &LocalText).unwrap();
    assert_eq!(pix.pixel(0, 0).unwrap().red(), 255);
    assert!((126..=129).contains(&pix.pixel(25, 15).unwrap().red()));
    assert_eq!(pix.pixel(25, 15), pix.pixel(35, 15));
}
#[test]
fn inline_effect() {
    ink(&svg(
        "<defs><mask id='m'><rect width='10' height='10'/></mask></defs><rect width='40' height='20' style='mask:url(#m);fill:black'/>",
    ))
}
#[test]
fn svg_cancels_during_paint() {
    let p = page(&svg(&"<rect width='50' height='50'/>".repeat(20)));
    let calls = std::cell::Cell::new(0);
    let r = viewport_cancellable(&p, 100, 100, Transform::identity(), &LocalText, &|| {
        calls.set(calls.get() + 1);
        calls.get() > 25
    });
    assert_eq!(r.unwrap_err().to_string(), "cancelled");
}

#[test]
fn large_gradient_is_interruptible() {
    let p = page(&svg(
        "<radialGradient id='a'><stop stop-color='red'/><stop offset='1' stop-color='blue'/></radialGradient><rect width='100' height='100' fill='url(#a)'/>",
    ));
    let calls = std::cell::Cell::new(0);
    let r = viewport_cancellable(
        &p,
        2048,
        2048,
        Transform::from_scale(20.48, 20.48),
        &LocalText,
        &|| {
            calls.set(calls.get() + 1);
            calls.get() > 4
        },
    );
    assert!(r.is_err(), "no cancellation inside large gradient");
}
#[test]
fn invisible_opacity_groups() {
    let p = page(&svg(
        &"<g opacity='.5'><rect x='55' width='30' height='30'/></g>".repeat(45),
    ));
    viewport(&p, 2800, 2800, Transform::from_scale(70., 70.), &LocalText).unwrap();
}
