// SPDX-License-Identifier: MPL-2.0
// Review reproductions. Each test asserts the CORRECT behaviour, so a failure is a defect.
use rosoom_core::*;
use rosoom_render::*;
use std::time::Instant;

#[cfg(feature = "bundled-fonts")]
#[test]
fn r20_narrow_label_kills_whole_page() {
    let v = "word ".repeat(600);
    let x = format!(
        r#"<mxGraphModel><root><mxCell id="a" vertex="1"><mxGeometry x="10" y="10" width="200" height="100"/></mxCell><mxCell id="b" vertex="1" value="{v}"><mxGeometry x="300" y="10" width="2" height="20"/></mxCell></root></mxGraphModel>"#
    );
    let d = parse(x.as_bytes()).unwrap();
    render(&d.pages[0], 400, 400, &LocalText)
        .expect("one overflowing label should not blank the page");
}
#[test]
fn r21_long_dashed_edge_kills_whole_page() {
    let x = r#"<mxGraphModel pageWidth="90000" pageHeight="90000"><root><mxCell id="e" edge="1" style="dashed=1"><mxGeometry relative="1" as="geometry"><mxPoint x="0" y="0" as="sourcePoint"/><mxPoint x="80000" y="80000" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel>"#;
    let d = parse(x.as_bytes()).unwrap();
    render(&d.pages[0], 800, 800, &LocalText).expect("long dashed edge");
}
#[test]
fn r22_extreme_zoom_is_bounded() {
    let x = r#"<mxGraphModel><root><mxCell id="a" vertex="1" style="ellipse;" value="رسوم كثيرة"><mxGeometry x="0" y="0" width="99000" height="99000"/></mxCell></root></mxGraphModel>"#;
    let d = parse(x.as_bytes()).unwrap();
    // The renderer counts its work and asks the host whether to go on at
    // least once per band of it, so the number of times it asks measures the
    // work done. Unlike the time taken, it is the same on a busy machine.
    // The whole budget of a view is some 130 bands.
    let t = Instant::now();
    for view in [
        Transform::from_scale(5000., 5000.).pre_translate(-49500., -10.),
        Transform::from_scale(1e-6, 1e-6),
    ] {
        let asked = std::cell::Cell::new(0u32);
        let _ = viewport_cancellable(&d.pages[0], 2000, 2000, view, &LocalText, &|| {
            asked.set(asked.get() + 1);
            false
        });
        assert!(asked.get() < 5000, "{view:?}: asked {} times", asked.get());
    }
    // A last resort against a render that never ends, far above what a
    // loaded runner takes (2.2 s has been seen).
    assert!(t.elapsed().as_secs_f32() < 60., "{:?}", t.elapsed());
}
#[test]
fn r23_drawingml_huge_stroke_width_fails_render() {
    let x = r#"<sp><spPr><prstGeom prst="rect"/><ln w="9525000"/></spPr></sp>"#;
    let d = parse(x.as_bytes()).unwrap();
    render(&d.pages[0], 320, 180, &LocalText)
        .expect("clamp hostile line widths instead of failing the page");
}
#[cfg(feature = "bundled-fonts")]
#[test]
fn r24_many_labels_time() {
    let mut cells = String::new();
    for i in 0..1200 {
        let v = "بب ".repeat(270);
        cells += &format!(
            r#"<mxCell id="c{i}" vertex="1" style="text;" value="{v}"><mxGeometry x="{}" y="{}" width="2000" height="20"/></mxCell>"#,
            (i % 40) * 2000,
            (i / 40) * 2000
        );
    }
    let x = format!(
        "<mxGraphModel pageWidth='90000' pageHeight='90000'><root>{cells}</root></mxGraphModel>"
    );
    eprintln!("input bytes {}", x.len());
    let t = Instant::now();
    let r = parse(x.as_bytes());
    eprintln!("parse {:?} {}", t.elapsed(), r.is_ok());
    if let Ok(d) = r {
        let t = Instant::now();
        let r = render(&d.pages[0], 2800, 2800, &LocalText);
        eprintln!("render {:?} {:?}", t.elapsed(), r.err());
        assert!(t.elapsed().as_secs_f32() < 3.);
    }
}
#[test]
fn r25_arrowhead_on_degenerate_segment() {
    let mut p = Page::new("a", 100., 100.);
    p.items.push(Item::Connector {
        points: vec![(10., 50.), (90., 50.), (90., 50.)],
        stroke: Stroke {
            end_arrow: true,
            width: 2.,
            ..Default::default()
        },
    });
    let pix = render(&p, 100, 100, &LocalText).unwrap();
    // Arrow should point right (tip at 90,50, wings to the left). A zero-length last
    // segment gives angle 0 by accident here; reverse it to show the failure.
    let mut q = Page::new("b", 100., 100.);
    q.items.push(Item::Connector {
        points: vec![(90., 50.), (10., 50.), (10., 50.)],
        stroke: Stroke {
            end_arrow: true,
            width: 2.,
            ..Default::default()
        },
    });
    let pix2 = render(&q, 100, 100, &LocalText).unwrap();
    // Wings of a left-pointing arrow at x=10 lie at x>10, e.g. pixel (18,50+4).
    let _ = pix;
    assert!(
        pix2.pixel(5, 51).unwrap().red() > 250,
        "arrow drawn pointing the wrong way (wings beyond the tip)"
    );
}
#[test]
fn r28_forty_large_shapes_exhaust_coverage() {
    let mut cells = String::new();
    for i in 0..50 {
        cells += &format!(
            r#"<mxCell id="c{i}" vertex="1" style="fillColor=none;"><mxGeometry x="{i}" y="{i}" width="760" height="1000"/></mxCell>"#
        );
    }
    let x = format!("<mxGraphModel><root>{cells}</root></mxGraphModel>");
    let d = parse(x.as_bytes()).unwrap();
    let p = &d.pages[0];
    // Same size rosoom-slint::frame uses.
    let s = 2800. / p.width.max(p.height);
    render(p, (s * p.width) as u32, (s * p.height) as u32, &LocalText).expect("50 nested frames");
}
#[test]
fn r30_worst_case_frame_time() {
    let mut cells = String::new();
    for i in 0..2400 {
        let (w, h) = if i < 45 { (1090, 1090) } else { (8, 8) };
        cells += &format!(
            r#"<mxCell id="c{i}" vertex="1" style="shape=cloud;fillColor=#ff0000;gradientColor=#0000ff;"><mxGeometry x="{}" y="{}" width="{w}" height="{h}"/></mxCell>"#,
            (i % 60) * 18,
            (i / 60) * 16
        );
    }
    for i in 0..900 {
        cells += &format!(
            r#"<mxCell id="e{i}" edge="1" source="c{}" target="c{}" style="dashed=1;startArrow=classic"/>"#,
            i + 100,
            2399 - i
        );
    }
    let x = format!(
        "<mxGraphModel pageWidth='1100' pageHeight='1100'><root>{cells}</root></mxGraphModel>"
    );
    let t = Instant::now();
    let d = parse(x.as_bytes()).unwrap();
    eprintln!("bytes {} parse {:?}", x.len(), t.elapsed());
    let t = Instant::now();
    let r = render(&d.pages[0], 2800, 2800, &LocalText);
    eprintln!("frame render {:?} {:?}", t.elapsed(), r.err());
}
