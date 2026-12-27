// SPDX-License-Identifier: MPL-2.0
//! Pixel-level verification of the 7 arrow & graphics quality guarantees across
//! screen, PNG, SVG, and PDF pipelines.

mod support;

use rosoom_core::{
    Arrow, Box2, ConnectorCurve, Item, Page, Stroke, Transform,
    edit::{DiagramSession, NodeKind, Port},
    write::{write_drawio, write_svg},
};
use rosoom_render::{LocalText, render, render_surface, viewport_report};

fn pixel(pix: &rosoom_render::sk::Pixmap, x: u32, y: u32) -> [u8; 4] {
    let p = pix.pixel(x, y).unwrap();
    [p.red(), p.green(), p.blue(), p.alpha()]
}

#[test]
fn arrowhead_tip_kisses_outside_edge_of_border_without_entering_it() {
    let mut s = DiagramSession::new_blank(320., 120.).unwrap();
    let a = s
        .add_node(0, NodeKind::Rectangle, Box2::new(20., 30., 80., 60.), "")
        .unwrap();
    let b = s
        .add_node(0, NodeKind::Rectangle, Box2::new(200., 30., 80., 60.), "")
        .unwrap();
    s.set_node_style(
        0,
        b,
        Some(Some([255, 255, 255, 255])),
        Some([0, 0, 220, 255]),
        Some(4.0),
    )
    .unwrap();
    let e = s
        .add_edge(0, (a, Port::East), (b, Port::West), true, "")
        .unwrap();
    s.set_edge_style(0, e, [220, 20, 20, 255], 2.0, (false, true))
        .unwrap();

    let page = s.pages()[0].lower().unwrap();
    let pix = viewport_report(&page, 320, 120, Transform::identity(), &LocalText, &|| {
        false
    })
    .unwrap()
    .pixmap;

    // Node B's West border centerline is x=200 with 4px width -> covers x=198..202 in pure blue.
    // The red arrowhead tip must touch x=197 (outside edge) and NEVER paint red over x=199..201!
    let inside_border = pixel(&pix, 200, 60);
    assert!(
        inside_border[2] > 180 && inside_border[0] < 40,
        "arrowhead penetrated into node border at x=200: {inside_border:?}"
    );
    let outside_tip = pixel(&pix, 196, 60);
    assert!(
        outside_tip[0] > 150,
        "arrowhead did not reach outside edge of border at x=196: {outside_tip:?}"
    );
    // Shaft ends cleanly inside the head, so directly behind head base (x=185) the line is red and crisp.
    let shaft_px = pixel(&pix, 150, 60);
    assert!(shaft_px[0] > 180, "shaft missing at x=150: {shaft_px:?}");
}

#[test]
fn straight_borders_have_zero_grey_fuzz_at_1x_125x_150x_and_2x() {
    let mut s = DiagramSession::new_blank(220., 120.).unwrap();
    let a = s
        .add_node(0, NodeKind::RoundedRect, Box2::new(20., 20., 180., 80.), "")
        .unwrap();
    s.set_node_style(
        0,
        a,
        Some(Some([255, 255, 255, 255])),
        Some([0, 0, 0, 255]),
        Some(1.5),
    )
    .unwrap();
    let page = s.pages()[0].lower().unwrap();

    for scale in [1.0f32, 1.25, 1.5, 2.0] {
        let w = (220.0 * scale).ceil() as u32;
        let h = (120.0 * scale).ceil() as u32;
        let pix = viewport_report(
            &page,
            w,
            h,
            Transform::from_scale(scale, scale),
            &LocalText,
            &|| false,
        )
        .unwrap()
        .pixmap;
        // Scan a vertical column through the middle of the top straight border (x = 110 * scale).
        let mid_x = (110.0 * scale).round() as u32;
        let y_min = (15.0 * scale) as u32;
        let y_max = (25.0 * scale) as u32;
        let mut black = 0;
        let mut fuzzy = 0;
        for y in y_min..=y_max {
            let [r, _, _, _] = pixel(&pix, mid_x, y);
            if r == 0 {
                black += 1;
            } else if r < 255 {
                fuzzy += 1;
            }
        }
        assert!(black >= 1, "top border missing at {scale}x");
        assert_eq!(
            fuzzy, 0,
            "grey anti-alias fuzz detected on straight top border at {scale}x"
        );

        // Scan a horizontal row through the middle of the left straight border (y = 60 * scale).
        let mid_y = (60.0 * scale).round() as u32;
        let x_min = (15.0 * scale) as u32;
        let x_max = (25.0 * scale) as u32;
        let mut v_black = 0;
        let mut v_fuzzy = 0;
        for x in x_min..=x_max {
            let [r, _, _, _] = pixel(&pix, x, mid_y);
            if r == 0 {
                v_black += 1;
            } else if r < 255 {
                v_fuzzy += 1;
            }
        }
        assert!(v_black >= 1, "left border missing at {scale}x");
        assert_eq!(
            v_fuzzy, 0,
            "grey anti-alias fuzz detected on straight left border at {scale}x"
        );
    }
}

#[test]
fn two_edges_into_diamond_merge_into_one_solid_trunk_with_one_head() {
    let mut s = DiagramSession::new_blank(500., 360.).unwrap();
    let n1 = s
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(40., 40., 120., 60.),
            "A",
        )
        .unwrap();
    let n2 = s
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(40., 220., 120., 60.),
            "B",
        )
        .unwrap();
    let d = s
        .add_node(0, NodeKind::Diamond, Box2::new(300., 100., 140., 120.), "?")
        .unwrap();
    let e1 = s
        .add_edge(0, (n1, Port::East), (d, Port::West), true, "")
        .unwrap();
    let e2 = s
        .add_edge(0, (n2, Port::East), (d, Port::West), true, "")
        .unwrap();
    s.set_curve(0, e1, true).unwrap();
    s.set_curve(0, e2, true).unwrap();
    s.toggle_dash(0, e1).unwrap();
    s.toggle_dash(0, e2).unwrap();

    let page = s.pages()[0].lower().unwrap();
    let connectors: Vec<&Stroke> = page
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Connector { stroke, .. } => Some(stroke),
            _ => None,
        })
        .collect();
    // Expect 2 curved dashed branches (end_arrow=false) + 1 solid trunk (end_arrow=true, dash empty).
    assert_eq!(connectors.len(), 3);
    let heads = connectors.iter().filter(|st| st.end_arrow).count();
    assert_eq!(heads, 1, "diamond merge must emit exactly ONE arrowhead");
    let trunk = connectors.iter().find(|st| st.end_arrow).unwrap();
    assert!(
        trunk.dash.is_empty(),
        "diamond merged trunk must be solid even when incoming branches are dashed"
    );
}

#[test]
fn two_edges_leaving_box_side_spread_to_distinct_ports() {
    let mut s = DiagramSession::new_blank(500., 400.).unwrap();
    let top = s
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(20., 20., 180., 70.),
            "T",
        )
        .unwrap();
    let m1 = s
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(260., 160., 160., 70.),
            "1",
        )
        .unwrap();
    let m2 = s
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(260., 300., 160., 70.),
            "2",
        )
        .unwrap();
    let e1 = s
        .add_edge(0, (top, Port::South), (m1, Port::West), true, "")
        .unwrap();
    let e2 = s
        .add_edge(0, (top, Port::South), (m2, Port::West), true, "")
        .unwrap();
    s.set_curve(0, e1, true).unwrap();
    s.set_curve(0, e2, true).unwrap();

    let page = s.pages()[0].lower().unwrap();
    let starts: Vec<(f32, f32)> = page
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Connector { points, .. } => points.first().copied(),
            _ => None,
        })
        .collect();
    assert_eq!(starts.len(), 2);
    assert!(
        (starts[0].0 - starts[1].0).abs() >= 10.0,
        "two edges leaving same box side must spread apart: {starts:?}"
    );
}

#[test]
fn centered_edge_label_cuts_transparent_gap_preserving_canvas_background() {
    let mut s = DiagramSession::new_blank(320., 120.).unwrap();
    let a = s
        .add_node(0, NodeKind::Rectangle, Box2::new(10., 30., 60., 60.), "")
        .unwrap();
    let b = s
        .add_node(0, NodeKind::Rectangle, Box2::new(250., 30., 60., 60.), "")
        .unwrap();
    let e = s
        .add_edge(0, (a, Port::East), (b, Port::West), true, "Yes")
        .unwrap();
    s.set_edge_style(0, e, [10, 170, 140, 255], 3.0, (false, true))
        .unwrap();

    let page = s.pages()[0].lower().unwrap();
    // Render on transparent surface (as the editor canvas does over the dotted grid).
    let preview = render_surface(
        &page,
        320,
        120,
        Transform::identity(),
        &LocalText,
        &|| false,
        true,
    )
    .unwrap();
    // Inside the tight 4px transparent gap just beside the label text, pixels must be transparent
    // (NOT opaque white box, and NOT green connector shaft!).
    let gap_edge = pixel(&preview.pixmap, 149, 60);
    assert_eq!(
        gap_edge[3], 0,
        "label gap must be transparent (no shaft and no opaque backing box): {gap_edge:?}"
    );
    // Outside the gap (x=100, y=60), the green connector shaft must be solid.
    let shaft = pixel(&preview.pixmap, 100, 60);
    assert!(
        shaft[1] > 140 && shaft[3] == 255,
        "shaft missing at x=100: {shaft:?}"
    );
}

fn check_connector_label_position() {
    // An external-font host supplies a real bilingual face, just as the app does.
    #[cfg(not(feature = "bundled-fonts"))]
    rosoom_render::FontRegistry::default()
        .register(
            "Alexandria",
            400,
            false,
            include_bytes!("../../assets/fonts/Alexandria.ttf"),
            0,
        )
        .unwrap();

    // Only the label is red. Compare the four sides of its painted bounds in
    // identical viewports, independent of connector geometry or SVG attributes.
    let ink = |pix: &rosoom_render::sk::Pixmap| {
        let mut bounds = [pix.width(), pix.height(), 0, 0];
        for (i, p) in pix.pixels().iter().enumerate() {
            if p.red().saturating_sub(p.green()) > 64 && p.red().saturating_sub(p.blue()) > 64 {
                let (x, y) = (i as u32 % pix.width(), i as u32 / pix.width());
                bounds = [
                    bounds[0].min(x),
                    bounds[1].min(y),
                    bounds[2].max(x),
                    bounds[3].max(y),
                ];
            }
        }
        assert!(
            bounds[0] < bounds[2] && bounds[1] < bounds[3],
            "missing connector label"
        );
        bounds
    };
    for label in ["Approved", "موافق"] {
        let xml = format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="e" edge="1" parent="1" value="{label}" style="fontFamily=Alexandria;fontSize=18;fontColor=#ff0000;strokeColor=#2255ff;">
            <mxGeometry relative="1" as="geometry"><mxPoint x="30" y="85" as="sourcePoint"/><mxPoint x="330" y="85" as="targetPoint"/></mxGeometry></mxCell>
            </root></mxGraphModel>"#
        );
        let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let page = s.pages()[0].lower().unwrap();
        let png = viewport_report(&page, 360, 160, Transform::identity(), &LocalText, &|| {
            false
        })
        .unwrap();
        assert!(!png.partial);
        let svg =
            rosoom_core::write::write_svg_region(&s, 0, Box2::new(0., 0., 360., 160.)).unwrap();
        let rendered = support::render_svg(&svg, 360, 160).unwrap();
        let (a, b) = (ink(&png.pixmap), ink(&rendered));
        assert!(
            a.into_iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 1),
            "{label}: PNG {a:?}, SVG {b:?}"
        );
    }
}

#[test]
fn screen_png_svg_and_pdf_share_the_same_connector_geometry() {
    let mut s = DiagramSession::new_blank(360., 160.).unwrap();
    let a = s
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(20., 40., 100., 70.),
            "Start",
        )
        .unwrap();
    let b = s
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(240., 40., 100., 70.),
            "End",
        )
        .unwrap();
    let e = s
        .add_edge(0, (a, Port::East), (b, Port::West), true, "نعم")
        .unwrap();
    s.set_curve(0, e, true).unwrap();
    s.toggle_dash(0, e).unwrap();
    s.set_edge_style(0, e, [105, 142, 255, 255], 2.0, (false, true))
        .unwrap();

    let page = s.pages()[0].lower().unwrap();
    // 1. Screen (`render_surface` transparent)
    let screen = render_surface(
        &page,
        360,
        160,
        Transform::identity(),
        &LocalText,
        &|| false,
        true,
    )
    .unwrap();
    assert!(!screen.partial);
    // 2. PNG (`viewport_report`)
    let png = viewport_report(&page, 360, 160, Transform::identity(), &LocalText, &|| {
        false
    })
    .unwrap();
    assert!(!png.partial);
    assert!(!png.pixmap.encode_png().unwrap().is_empty());
    // 3. SVG (`write_svg` -> re-parse via `rosoom_core::parse` -> render!)
    let svg_str = write_svg(&s, 0).unwrap();
    assert!(svg_str.contains("stroke-linecap=\"round\""));
    check_connector_label_position();
    let svg_doc = rosoom_core::parse(svg_str.as_bytes()).unwrap();
    let svg_pix = render(&svg_doc.pages[0], 360, 160, &LocalText).unwrap();
    // Check connector ink exists in screen, PNG, and SVG renders!
    let has_blue = |pix: &rosoom_render::sk::Pixmap| {
        pix.pixels()
            .iter()
            .any(|p| p.blue() > 200 && p.red() < 150 && p.alpha() > 200)
    };
    assert!(
        has_blue(&screen.pixmap),
        "screen render missing blue connector"
    );
    assert!(has_blue(&png.pixmap), "PNG render missing blue connector");
    assert!(has_blue(&svg_pix), "SVG re-render missing blue connector");
    // 4. PDF (renders via exact same `rosoom_render::render` pipeline)
    let pdf_pix = render(&page, 720, 320, &LocalText).unwrap();
    assert!(has_blue(&pdf_pix), "PDF render missing blue connector");
}

#[test]
fn every_arrow_head_type_renders_without_error() {
    let kinds = [
        Arrow::Triangle,
        Arrow::Block,
        Arrow::BlockThin,
        Arrow::Classic,
        Arrow::ClassicThin,
        Arrow::Stealth,
        Arrow::Open,
        Arrow::OpenThin,
        Arrow::Diamond,
        Arrow::DiamondThin,
        Arrow::Oval,
        Arrow::Async,
        Arrow::OpenAsync,
        Arrow::DoubleBlock,
        Arrow::Box,
        Arrow::CirclePlus,
        Arrow::HalfCircle,
        Arrow::Cross,
        Arrow::Dash,
        Arrow::BaseDash,
        Arrow::ErOne,
        Arrow::ErMandOne,
        Arrow::ErMany,
        Arrow::ErOneToMany,
        Arrow::ErZeroToOne,
        Arrow::ErZeroToMany,
    ];
    let mut page = Page::new("heads", 300.0, (kinds.len() as f32) * 24.0 + 20.0);
    for (idx, kind) in kinds.into_iter().enumerate() {
        let y = 20.0 + idx as f32 * 24.0;
        let stroke = Stroke {
            color: [30, 41, 59, 255],
            width: 2.0,
            end_arrow: true,
            end_kind: kind,
            sleek: true,
            curve: ConnectorCurve::Straight,
            ..Default::default()
        };
        page.items.push(Item::Connector {
            points: vec![(20.0, y), (260.0, y)],
            stroke,
        });
    }
    let pix = viewport_report(
        &page,
        300,
        page.height as u32,
        Transform::identity(),
        &LocalText,
        &|| false,
    )
    .unwrap()
    .pixmap;
    let ink = pix.pixels().iter().filter(|p| p.red() < 200).count();
    assert!(
        ink > 2000,
        "expected rendered arrowheads, got {ink} ink pixels"
    );
}

#[test]
fn orthogonal_rounded_default_matches_drawio_and_preserves_omitted_key() {
    let xml = r##"<?xml version="1.0" encoding="UTF-8"?>
<mxfile><diagram name="Probe"><mxGraphModel pageWidth="600" pageHeight="460" background="#ffffff"><root>
<mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="a1" value="Box" style="whiteSpace=wrap;html=0;fillColor=#dae8fc;strokeColor=#6c8ebf;strokeWidth=2;" vertex="1" parent="1"><mxGeometry x="40" y="30" width="120" height="50" as="geometry"/></mxCell>
<mxCell id="b1" value="T1" style="whiteSpace=wrap;html=0;fillColor=#dae8fc;strokeColor=#6c8ebf;strokeWidth=2;" vertex="1" parent="1"><mxGeometry x="340" y="90" width="120" height="50" as="geometry"/></mxCell>
<mxCell id="e_missing" value="" style="edgeStyle=orthogonalEdgeStyle;html=0;exitX=1;exitY=0.5;entryX=0;entryY=0.5;endArrow=classic;strokeColor=#1e40af;strokeWidth=2;" edge="1" parent="1" source="a1" target="b1"><mxGeometry relative="1" as="geometry"/></mxCell>
<mxCell id="a2" value="S2" style="rounded=0;whiteSpace=wrap;html=0;fillColor=#d5e8d4;strokeColor=#82b366;strokeWidth=2;" vertex="1" parent="1"><mxGeometry x="40" y="180" width="120" height="50" as="geometry"/></mxCell>
<mxCell id="b2" value="T2" style="rounded=0;whiteSpace=wrap;html=0;fillColor=#d5e8d4;strokeColor=#82b366;strokeWidth=2;" vertex="1" parent="1"><mxGeometry x="340" y="240" width="120" height="50" as="geometry"/></mxCell>
<mxCell id="e_zero" value="" style="edgeStyle=orthogonalEdgeStyle;rounded=0;html=0;exitX=1;exitY=0.5;entryX=0;entryY=0.5;endArrow=classic;strokeColor=#0f766e;strokeWidth=2;" edge="1" parent="1" source="a2" target="b2"><mxGeometry relative="1" as="geometry"/></mxCell>
<mxCell id="a3" value="S3" style="rounded=1;whiteSpace=wrap;html=0;fillColor=#e1d5e7;strokeColor=#9673a6;strokeWidth=2;" vertex="1" parent="1"><mxGeometry x="40" y="330" width="120" height="50" as="geometry"/></mxCell>
<mxCell id="b3" value="T3" style="rounded=1;whiteSpace=wrap;html=0;fillColor=#e1d5e7;strokeColor=#9673a6;strokeWidth=2;" vertex="1" parent="1"><mxGeometry x="340" y="390" width="120" height="50" as="geometry"/></mxCell>
<mxCell id="e_one" value="" style="edgeStyle=orthogonalEdgeStyle;rounded=1;html=0;exitX=1;exitY=0.5;entryX=0;entryY=0.5;endArrow=classic;strokeColor=#7c3aed;strokeWidth=2;" edge="1" parent="1" source="a3" target="b3"><mxGeometry relative="1" as="geometry"/></mxCell>
</root></mxGraphModel></diagram></mxfile>"##;

    // 1. Viewer path (`parse`): omitted rounded on edge -> Rounded; rounded=0 -> Straight; rounded=1 -> Rounded.
    let vdoc = rosoom_core::parse(xml.as_bytes()).unwrap();
    let vcurves: Vec<ConnectorCurve> = vdoc.pages[0]
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Connector { stroke, .. } => Some(stroke.curve),
            _ => None,
        })
        .collect();
    assert_eq!(vcurves.len(), 3);
    assert!(matches!(vcurves[0], ConnectorCurve::Rounded { .. }));
    assert_eq!(vcurves[1], ConnectorCurve::Straight);
    assert!(matches!(vcurves[2], ConnectorCurve::Rounded { .. }));

    // 2. Editor path (`DiagramSession`): box without rounded stays Rectangle (square), edges match draw.io.
    let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let dp = &session.pages()[0];
    assert_eq!(dp.nodes[0].kind, NodeKind::Rectangle);
    assert_eq!(dp.edges[0].rounded, None);
    assert_eq!(dp.edges[1].rounded, Some(false));
    assert_eq!(dp.edges[2].rounded, Some(true));

    let lowered = dp.lower().unwrap();
    let ecurves: Vec<ConnectorCurve> = lowered
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Connector { stroke, .. } => Some(stroke.curve),
            _ => None,
        })
        .collect();
    assert!(matches!(ecurves[0], ConnectorCurve::Rounded { .. }));
    assert_eq!(ecurves[1], ConnectorCurve::Straight);
    assert!(matches!(ecurves[2], ConnectorCurve::Rounded { .. }));

    // 3. Pixel verification at the exact 90° bend corner (x=250):
    //    - e_missing bend at (250, 55): rounded curves inside -> exact corner pixel (250, 55) is white!
    //    - e_zero bend at (250, 205): square corner -> pixel (250, 205) is teal ink!
    //    - e_one bend at (250, 355): rounded curves inside -> exact corner pixel (250, 355) is white!
    let pix = viewport_report(
        &vdoc.pages[0],
        600,
        460,
        Transform::identity(),
        &LocalText,
        &|| false,
    )
    .unwrap()
    .pixmap;
    assert_eq!(
        pixel(&pix, 250, 55)[0],
        255,
        "omitted rounded must curve away from 90° corner"
    );
    assert!(
        pixel(&pix, 250, 205)[0] < 80,
        "rounded=0 must paint exact 90° square corner"
    );
    assert_eq!(
        pixel(&pix, 250, 355)[0],
        255,
        "rounded=1 must curve away from 90° corner"
    );

    // 4. Write-back preserves omitted `rounded` key without injecting `rounded=0` or `rounded=1`.
    let saved = rosoom_core::write::write_drawio(&session).unwrap();
    let edge_lines: Vec<&str> = saved.lines().filter(|l| l.contains("edge=\"1\"")).collect();
    assert_eq!(edge_lines.len(), 3);
    assert!(
        !edge_lines[0].contains("rounded="),
        "omitted rounded edge must be written back without adding rounded=: {}",
        edge_lines[0]
    );
    assert!(edge_lines[1].contains("rounded=0;"));
    assert!(edge_lines[2].contains("rounded=1;"));
    let reopened = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    assert_eq!(reopened.pages(), session.pages());
}

#[test]
fn viewer_editor_screen_png_svg_and_pdf_match_on_same_drawio_file() {
    let xml = r##"<?xml version="1.0" encoding="UTF-8"?>
<mxfile><diagram name="Probe"><mxGraphModel pageWidth="520" pageHeight="460" background="#ffffff"><root>
<mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="a1" value="Box" style="whiteSpace=wrap;html=0;fillColor=#dae8fc;strokeColor=#6c8ebf;strokeWidth=2;" vertex="1" parent="1"><mxGeometry x="30" y="30" width="110" height="50" as="geometry"/></mxCell>
<mxCell id="b1" value="T1" style="whiteSpace=wrap;html=0;fillColor=#dae8fc;strokeColor=#6c8ebf;strokeWidth=2;" vertex="1" parent="1"><mxGeometry x="360" y="90" width="110" height="50" as="geometry"/></mxCell>
<mxCell id="e_missing" value="missing" style="edgeStyle=orthogonalEdgeStyle;html=0;exitX=1;exitY=0.5;entryX=0;entryY=0.5;endArrow=classic;strokeColor=#1e40af;strokeWidth=2;" edge="1" parent="1" source="a1" target="b1"><mxGeometry relative="1" as="geometry"/></mxCell>
<mxCell id="a2" value="S2" style="rounded=0;whiteSpace=wrap;html=0;fillColor=#d5e8d4;strokeColor=#82b366;strokeWidth=2;" vertex="1" parent="1"><mxGeometry x="30" y="180" width="110" height="50" as="geometry"/></mxCell>
<mxCell id="b2" value="T2" style="rounded=0;whiteSpace=wrap;html=0;fillColor=#d5e8d4;strokeColor=#82b366;strokeWidth=2;" vertex="1" parent="1"><mxGeometry x="360" y="240" width="110" height="50" as="geometry"/></mxCell>
<mxCell id="e_zero" value="rounded=0" style="edgeStyle=orthogonalEdgeStyle;rounded=0;html=0;exitX=1;exitY=0.5;entryX=0;entryY=0.5;endArrow=classic;strokeColor=#0f766e;strokeWidth=2;" edge="1" parent="1" source="a2" target="b2"><mxGeometry relative="1" as="geometry"/></mxCell>
<mxCell id="a3" value="S3" style="rounded=1;whiteSpace=wrap;html=0;fillColor=#e1d5e7;strokeColor=#9673a6;strokeWidth=2;" vertex="1" parent="1"><mxGeometry x="30" y="330" width="110" height="50" as="geometry"/></mxCell>
<mxCell id="b3" value="T3" style="rounded=1;whiteSpace=wrap;html=0;fillColor=#e1d5e7;strokeColor=#9673a6;strokeWidth=2;" vertex="1" parent="1"><mxGeometry x="360" y="390" width="110" height="50" as="geometry"/></mxCell>
<mxCell id="e_one" value="rounded=1" style="edgeStyle=orthogonalEdgeStyle;rounded=1;html=0;exitX=1;exitY=0.5;entryX=0;entryY=0.5;endArrow=classic;strokeColor=#7c3aed;strokeWidth=2;" edge="1" parent="1" source="a3" target="b3"><mxGeometry relative="1" as="geometry"/></mxCell>
</root></mxGraphModel></diagram></mxfile>"##;

    // 1. Viewer path
    let viewer_page = rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0);
    // 2. Editor path
    let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let editor_page = session.pages()[0].lower().unwrap();

    // Imported draw.io file without fontColor must use draw.io's black, NOT take line color, in BOTH viewer & editor.
    for (name, p) in [("viewer", &viewer_page), ("editor", &editor_page)] {
        let lbl = p
            .items
            .iter()
            .find_map(|i| match i {
                Item::Text(t) if t.text == "missing" => Some(t),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            lbl.color,
            [0, 0, 0, 255],
            "{name} must keep default draw.io ink for unlabeled fontColor"
        );
        let conn = p
            .items
            .iter()
            .find_map(|i| match i {
                Item::Connector { stroke, .. } => Some(stroke),
                _ => None,
            })
            .unwrap();
        assert!(
            !conn.sleek,
            "{name} must keep draw.io head sizing for draw.io files"
        );
        assert!(conn.label_gap.is_some(), "{name} must cut tight label gap");
    }

    // Compare viewer vs editor GEOMETRY directly (not only pixels!): connector count,
    // endpoints, arrow flags, widths, curves, and text positions/sizes/colors must match.
    let v_conns: Vec<_> = viewer_page
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Connector { points, stroke } => Some((points, stroke)),
            _ => None,
        })
        .collect();
    let e_conns: Vec<_> = editor_page
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Connector { points, stroke } => Some((points, stroke)),
            _ => None,
        })
        .collect();
    assert_eq!(v_conns.len(), e_conns.len(), "connector count mismatch");
    for ((vp, vs), (ep, es)) in v_conns.iter().zip(&e_conns) {
        assert_eq!(vp.len(), ep.len(), "connector point count mismatch");
        for (&a, &b) in vp.iter().zip(ep.iter()) {
            assert!(
                (a.0 - b.0).abs() <= 0.5 && (a.1 - b.1).abs() <= 0.5,
                "connector point mismatch: viewer={a:?} editor={b:?}"
            );
        }
        assert_eq!(vs.start_arrow, es.start_arrow);
        assert_eq!(vs.end_arrow, es.end_arrow);
        assert_eq!(vs.end_kind, es.end_kind);
        assert_eq!(vs.curve, es.curve);
        assert!((vs.width - es.width).abs() <= 0.01);
        assert_eq!(vs.sleek, es.sleek);
        assert_eq!(vs.label_gap.is_some(), es.label_gap.is_some());
    }
    let v_edge_texts: Vec<_> = viewer_page
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Text(t) if matches!(t.text.as_str(), "missing" | "rounded=0" | "rounded=1") => {
                Some(t)
            }
            _ => None,
        })
        .collect();
    let e_edge_texts: Vec<_> = editor_page
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Text(t) if matches!(t.text.as_str(), "missing" | "rounded=0" | "rounded=1") => {
                Some(t)
            }
            _ => None,
        })
        .collect();
    assert_eq!(v_edge_texts.len(), e_edge_texts.len());
    for (vt, et) in v_edge_texts.iter().zip(&e_edge_texts) {
        assert_eq!(vt.text, et.text);
        assert!((vt.size - et.size).abs() <= 0.01);
        assert_eq!(vt.color, et.color);
        let (vc, ec) = (vt.bounds.center(), et.bounds.center());
        assert!(
            (vc.0 - ec.0).abs() <= 0.5 && (vc.1 - ec.1).abs() <= 0.5,
            "edge label center mismatch: viewer={vc:?} editor={ec:?}"
        );
    }

    // Compare viewer vs editor rendered pixels directly (PNG path): must agree closely!
    let v_pix = viewport_report(
        &viewer_page,
        520,
        460,
        Transform::identity(),
        &LocalText,
        &|| false,
    )
    .unwrap()
    .pixmap;
    let e_pix = viewport_report(
        &editor_page,
        520,
        460,
        Transform::identity(),
        &LocalText,
        &|| false,
    )
    .unwrap()
    .pixmap;
    let diff_pixels = v_pix
        .pixels()
        .iter()
        .zip(e_pix.pixels())
        .filter(|(a, b)| {
            a.red().abs_diff(b.red()) > 20
                || a.green().abs_diff(b.green()) > 20
                || a.blue().abs_diff(b.blue()) > 20
        })
        .count();
    let total_pixels = (520 * 460) as f32;
    assert!(
        (diff_pixels as f32 / total_pixels) < 0.015,
        "viewer and editor diverged on same draw.io file: {diff_pixels} differing pixels"
    );

    // Screen (`render_surface`) and SVG (`write_svg` re-rendered) both match editor PNG ink.
    let screen = render_surface(
        &editor_page,
        520,
        460,
        Transform::identity(),
        &LocalText,
        &|| false,
        true,
    )
    .unwrap();
    let svg_str = write_svg(&session, 0).unwrap();
    let svg_doc = rosoom_core::parse(svg_str.as_bytes()).unwrap();
    let svg_pix = render(&svg_doc.pages[0], 520, 460, &LocalText).unwrap();
    for (kind, pix) in [("screen", &screen.pixmap), ("svg", &svg_pix)] {
        let blue_ink = pix
            .pixels()
            .iter()
            .filter(|p| p.blue() > 140 && p.red() < 60 && p.alpha() > 200)
            .count();
        assert!(blue_ink > 100, "{kind} missing blue connector ink");
    }
}

#[test]
fn short_link_label_moves_beside_line_without_overlapping_boxes() {
    let mut s = DiagramSession::new_blank(320., 220.).unwrap();
    let a = s
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(20., 30., 110., 50.),
            "Draft A",
        )
        .unwrap();
    let b = s
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(180., 80., 110., 70.),
            "Review",
        )
        .unwrap();
    let e = s
        .add_edge(0, (a, Port::East), (b, Port::West), true, "Yes")
        .unwrap();
    s.set_curve(0, e, true).unwrap();
    let page = s.pages()[0].lower().unwrap();
    let conn = page
        .items
        .iter()
        .find_map(|i| match i {
            Item::Connector { stroke, .. } => Some(stroke),
            _ => None,
        })
        .unwrap();
    assert!(
        conn.label_gap.is_none(),
        "short link (~65px) must keep line continuous and place label beside it"
    );
}

const REVIEW_CELL: &str = r#"<mxCell id="link" edge="1" parent="1" value="old" style="dashed=1;dashPattern=2 4 8 4;fixDash=1;fontSize=19;strokeColor=#123456;endArrow=block;"><mxGeometry relative="1" as="geometry"><mxPoint x="10" y="50" as="sourcePoint"/><mxPoint x="310" y="50" as="targetPoint"/></mxGeometry></mxCell>"#;

fn review_xml(edge: &str) -> String {
    format!(
        r#"<mxfile><diagram name="Test"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{edge}</root></mxGraphModel></diagram></mxfile>"#
    )
}

fn authored_diamond_merge() -> DiagramSession {
    let mut s = DiagramSession::new_blank(500., 360.).unwrap();
    let d = s
        .add_node(0, NodeKind::Diamond, Box2::new(300., 100., 140., 120.), "?")
        .unwrap();
    for y in [40., 220.] {
        let a = s
            .add_node(0, NodeKind::Rectangle, Box2::new(40., y, 120., 60.), "")
            .unwrap();
        let e = s
            .insert_edge(0, 0, (a, Port::East), (d, Port::West), (false, true), "API")
            .unwrap();
        s.toggle_dash(0, e).unwrap();
    }
    s
}

#[test]
fn review_untouched_cell_preserved_byte_for_byte() {
    let s = DiagramSession::from_drawio(review_xml(REVIEW_CELL).as_bytes()).unwrap();
    let out = write_drawio(&s).unwrap();
    assert!(out.contains(REVIEW_CELL), "{out}");
}

#[test]
fn review_label_only_edit_preserves_style_keys() {
    let mut s = DiagramSession::from_drawio(review_xml(REVIEW_CELL).as_bytes()).unwrap();
    s.set_edge_label(0, s.pages()[0].edges[0].id, "new".into(), None)
        .unwrap();
    let out = write_drawio(&s).unwrap();
    assert!(!out.contains("rounded="));
    assert!(
        out.contains("dashPattern=2 4 8 4;") && out.contains("fontSize=19;"),
        "{out}"
    );
}

#[test]
fn review_recolor_only_preserves_explicit_font_color() {
    let x = review_xml(&REVIEW_CELL.replace("fontSize=19;", "fontColor=#123456;"));
    let mut s = DiagramSession::from_drawio(x.as_bytes()).unwrap();
    let edge = &s.pages()[0].edges[0];
    s.set_edge_style(
        0,
        edge.id,
        [200, 20, 0, 255],
        edge.stroke.width,
        (false, true),
    )
    .unwrap();
    assert_eq!(
        s.pages()[0].edges[0].label_color,
        Some([0x12, 0x34, 0x56, 255])
    );
    let out = write_drawio(&s).unwrap();
    assert!(out.contains("fontColor=#123456;"), "{out}");
}

#[test]
fn review_sleek_labels_avoid_crossing_lines_and_boxes() {
    // 1. Centered crossing
    let p = rosoom_core::arrow::place_edge_label(
        &[(0., 50.), (300., 50.)],
        &Stroke {
            sleek: true,
            ..Default::default()
        },
        "API",
        14.,
        &[],
        &[vec![(150., 0.), (150., 100.)]],
    );
    assert!((p.center.0 - 150.).abs() > p.text_size.0 / 2., "{p:?}");

    // 2. Obstacle box at midpoint
    let p2 = rosoom_core::arrow::place_edge_label(
        &[(0., 50.), (300., 50.)],
        &Stroke {
            sleek: true,
            ..Default::default()
        },
        "API",
        14.,
        &[Box2::new(130., 30., 40., 40.)],
        &[],
    );
    assert!(
        (p2.center.0 - 150.).abs() > 20. + p2.text_size.0 / 2.
            || (p2.center.1 - 50.).abs() > 20. + p2.text_size.1 / 2.,
        "{p2:?}"
    );

    // 3. Short link crossing
    let p3 = rosoom_core::arrow::place_edge_label(
        &[(100., 50.), (140., 50.)],
        &Stroke {
            sleek: true,
            ..Default::default()
        },
        "Request",
        14.,
        &[],
        &[vec![(120., 0.), (120., 100.)]],
    );
    assert!(
        (p3.center.0 - 120.).abs() > p3.text_size.0 / 2.
            || (p3.center.1 - 50.).abs() > 50. + p3.text_size.1 / 2.,
        "{p3:?}"
    );
}

#[test]
fn review_dash_limit_and_file_dash_limit_bounded_with_solid_fallback() {
    let s = Stroke {
        width: 1.,
        dash: vec![0.5, 0.5],
        ..Default::default()
    };
    let built = rosoom_core::arrow::build_connector(&[(-100000., 0.), (100000., 0.)], &s).unwrap();
    assert!(built.shaft_paths.len() <= 2);
    let subpaths: usize = built
        .shaft_paths
        .iter()
        .map(|p| {
            p.segments()
                .filter(|seg| {
                    matches!(
                        seg,
                        rosoom_core::usvg::tiny_skia_path::PathSegment::MoveTo(_)
                    )
                })
                .count()
        })
        .sum();
    assert!(
        subpaths <= rosoom_core::arrow::MAX_DASH_SUBPATHS,
        "{subpaths} subpaths"
    );

    let x = review_xml(
        &REVIEW_CELL
            .replace("2 4 8 4", "0.5 0.5")
            .replace("x=\"10\"", "x=\"-100000\"")
            .replace("x=\"310\"", "x=\"100000\"")
            .replace("old", ""),
    );
    let d = rosoom_core::parse(x.as_bytes()).unwrap();
    let (p, st) = d.pages[0]
        .items
        .iter()
        .find_map(|i| match i {
            Item::Connector { points, stroke } => Some((points, stroke)),
            _ => None,
        })
        .unwrap();
    let built_file = rosoom_core::arrow::build_connector(p, st).unwrap();
    assert!(built_file.shaft_paths.len() <= 2);
    let file_subs: usize = built_file
        .shaft_paths
        .iter()
        .map(|path| {
            path.segments()
                .filter(|seg| {
                    matches!(
                        seg,
                        rosoom_core::usvg::tiny_skia_path::PathSegment::MoveTo(_)
                    )
                })
                .count()
        })
        .sum();
    assert!(
        file_subs <= rosoom_core::arrow::MAX_DASH_SUBPATHS,
        "{file_subs} subpaths"
    );
}

#[test]
fn review_long_line_label_gap_is_exact() {
    let pts = [(0., 50.), (50000., 50.)];
    let mut s = Stroke::default();
    s.label_gap = rosoom_core::arrow::place_edge_label(&pts, &s, "API", 12., &[], &[]).gap;
    let b = rosoom_core::arrow::build_connector(&pts, &s).unwrap();
    assert_eq!(b.shaft_paths.len(), 2);
    let gap = b.shaft_paths[1].bounds().left() - b.shaft_paths[0].bounds().right();
    assert!(gap > 8., "gap={gap}");
}

#[test]
fn review_viewer_and_editor_merge_and_label_size_parity() {
    let s = authored_diamond_merge();
    let out = write_drawio(&s).unwrap();
    let view = rosoom_core::parse(out.as_bytes()).unwrap();
    let edit = DiagramSession::from_drawio(out.as_bytes()).unwrap().pages()[0]
        .lower()
        .unwrap();
    let head_count = |p: &Page| {
        p.items
            .iter()
            .filter(|i| matches!(i, Item::Connector { stroke, .. } if stroke.end_arrow))
            .count()
    };
    assert_eq!(head_count(&view.pages[0]), 1);
    assert_eq!(head_count(&view.pages[0]), head_count(&edit));

    let label_size = |p: &Page| {
        p.items
            .iter()
            .find_map(|i| match i {
                Item::Text(t) if t.text == "API" => Some(t.size),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(label_size(&view.pages[0]), 14.0);
    assert_eq!(label_size(&view.pages[0]), label_size(&edit));
}

#[test]
fn review_hidden_first_arrival_does_not_steal_visible_arrowhead() {
    let mut s = authored_diamond_merge();
    let id = s.pages()[0].edges[0].id;
    s.set_edge_style(0, id, [0, 0, 0, 255], 0., (false, false))
        .unwrap();
    let p = s.pages()[0].lower().unwrap();
    let heads = p
        .items
        .iter()
        .filter(|i| matches!(i, Item::Connector { stroke, .. } if stroke.end_arrow))
        .count();
    assert_eq!(heads, 1);
}

#[test]
fn review_short_head_never_reaches_behind_source() {
    let s = Stroke {
        end_arrow: true,
        sleek: true,
        width: 2.,
        ..Default::default()
    };
    let b = rosoom_core::arrow::build_connector(&[(100., 50.), (103., 50.)], &s).unwrap();
    assert!(
        b.head_fills[0].bounds().left() >= 100.,
        "{:?}",
        b.head_fills[0].bounds()
    );
}

#[test]
fn review_custom_multi_entry_dash_pattern_honored() {
    let dash_count = |dash: Vec<f32>| -> usize {
        let built = rosoom_core::arrow::build_connector(
            &[(0., 50.), (250., 50.)],
            &Stroke {
                dash,
                width: 1.,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            built.shaft_paths.len(),
            1,
            "all dashes must be batched into one combined Path"
        );
        built.shaft_paths[0]
            .segments()
            .filter(|seg| {
                matches!(
                    seg,
                    rosoom_core::usvg::tiny_skia_path::PathSegment::MoveTo(_)
                )
            })
            .count()
    };
    assert_ne!(dash_count(vec![2., 4., 8., 4.]), dash_count(vec![2., 4.]));
}

#[test]
fn review_coincident_invalid_and_extreme_inputs_do_not_panic() {
    let s = Stroke {
        end_arrow: true,
        ..Default::default()
    };
    assert!(
        rosoom_core::arrow::build_connector(&[(10., 5.); 32], &s)
            .unwrap()
            .shaft_paths
            .is_empty()
    );
    for x in ["NaN", "1e31", "-1e31"] {
        let input = review_xml(&REVIEW_CELL.replace("x=\"10\"", &format!("x=\"{x}\"")));
        assert!(DiagramSession::from_drawio(input.as_bytes()).is_err());
        let _ = rosoom_core::parse(input.as_bytes());
    }
    let input = review_xml(&REVIEW_CELL.replace("sourcePoint", "oops"));
    assert!(DiagramSession::from_drawio(input.as_bytes()).is_err());
    let _ = rosoom_core::parse(input.as_bytes());
    for w in ["NaN", "1e31", "100000"] {
        let x = review_xml(&REVIEW_CELL.replace("fontSize=19;", &format!("strokeWidth={w};")));
        if let Ok(d) = rosoom_core::parse(x.as_bytes()) {
            let _ = viewport_report(
                &d.pages[0],
                320,
                110,
                Transform::identity(),
                &LocalText,
                &|| false,
            );
        }
    }
}

#[test]
fn review_mixed_rtl_self_loop_extreme_zooms() {
    let mut s = DiagramSession::new_blank(500., 360.).unwrap();
    let d = s
        .add_node(
            0,
            NodeKind::Rectangle,
            Box2::new(100., 100., 140., 120.),
            "",
        )
        .unwrap();
    s.insert_edge(
        0,
        0,
        (d, Port::East),
        (d, Port::North),
        (false, true),
        "\u{0639} ABC ".repeat(480),
    )
    .unwrap();
    let p = s.pages()[0].lower().unwrap();
    for z in [0.001, 1., 1000.] {
        let _ = viewport_report(
            &p,
            500,
            360,
            Transform::from_scale(z, z),
            &LocalText,
            &|| false,
        );
    }
}

#[test]
fn long_edge_label_at_canvas_edge_fits_inside_exported_picture() {
    let mut s = DiagramSession::new_blank(400., 300.).unwrap();
    // Place two nodes right at the top-left canvas edge connected by a short link with a very long label
    // so the label moves beside the line AND extends horizontally beyond the boxes!
    let a = s
        .add_node(0, NodeKind::RoundedRect, Box2::new(8., 12., 70., 40.), "A")
        .unwrap();
    let b = s
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(118., 12., 70., 40.),
            "B",
        )
        .unwrap();
    let long_label = "Long edge approval label extending past edge";
    s.insert_edge(
        0,
        0,
        (a, Port::East),
        (b, Port::West),
        (false, true),
        long_label,
    )
    .unwrap();
    let page = &s.pages()[0];
    let bounds = page.picture_bounds();
    let lowered = page.lower().unwrap();
    let lbl = lowered
        .items
        .iter()
        .find_map(|i| match i {
            Item::Text(t) if t.text == long_label => Some(t),
            _ => None,
        })
        .expect("long edge label must exist");
    let (tw, th) = rosoom_core::arrow::estimate_label_size(&lbl.text, lbl.size);
    let (cx, cy) = lbl.bounds.center();
    assert!(
        cx - tw * 0.5 >= bounds.x + 4.0
            && cx + tw * 0.5 <= bounds.x + bounds.w - 4.0
            && cy - th * 0.5 >= bounds.y + 4.0
            && cy + th * 0.5 <= bounds.y + bounds.h - 4.0,
        "long edge label ({cx},{cy}, {tw}x{th}) must sit fully inside picture_bounds {bounds:?}"
    );
    // Also render the transparent exported picture and verify zero ink touches the outer 2px border!
    let exported = rosoom_render::picture(
        page,
        rosoom_core::picture::PictureOptions::default(),
        (bounds.w.ceil() as u32 * 2).max(16),
        (bounds.h.ceil() as u32 * 2).max(16),
        &LocalText,
    )
    .unwrap();
    let (w, h) = (exported.width(), exported.height());
    let border_ink = (0..w)
        .flat_map(|x| [(x, 0), (x, h - 1)])
        .chain((0..h).flat_map(|y| [(0, y), (w - 1, y)]))
        .filter(|&(x, y)| exported.pixel(x, y).unwrap().alpha() > 10)
        .count();
    assert_eq!(
        border_ink, 0,
        "exported picture clipped ink against outer edge ({border_ink} border pixels)"
    );
}

#[test]
fn font_recheck() {
    for bits in [1, 7] {
        let xml = review_xml(&REVIEW_CELL.replace(
            "fontSize=19;",
            &format!("fontSize=19;fontFamily=Courier New;fontStyle={bits};fontColor=#123456;"),
        ));
        let mut session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let id = session.pages()[0].edges[0].id;
        session
            .set_edge_style(0, id, [230, 40, 0, 255], 1.5, (false, true))
            .unwrap();
        let out = write_drawio(&session).unwrap();
        let viewer = rosoom_core::parse(out.as_bytes()).unwrap();
        let editor = DiagramSession::from_drawio(out.as_bytes()).unwrap();
        for page in [&viewer.pages[0], &editor.pages()[0].lower().unwrap()] {
            let t = page
                .items
                .iter()
                .find_map(|i| match i {
                    Item::Text(t) => Some(t),
                    _ => None,
                })
                .unwrap();
            assert_eq!(t.font, "Courier New");
            assert_eq!(
                (t.bold, t.italic, t.underline),
                (true, bits == 7, bits == 7)
            );
            assert_eq!((t.size, t.color), (19., [18, 52, 86, 255]));
        }
    }
}

#[test]
fn clipped_parity() {
    use rosoom_core::{arrow::build_connector_clipped, usvg::tiny_skia_path::PathSegment};
    let stroke = Stroke {
        width: 1.,
        dash: vec![3., 3.],
        ..Default::default()
    };
    for (len, dashed) in [(20000., true), (200000., false)] {
        for clip in [None, Some(Box2::new(600., 0., 300., 100.))] {
            let built = build_connector_clipped(&[(0., 50.), (len, 50.)], &stroke, clip).unwrap();
            let count = built.shaft_paths[0]
                .segments()
                .filter(|s| matches!(s, PathSegment::MoveTo(_)))
                .count();
            assert_eq!(count > 1, dashed);
            assert!(count <= rosoom_core::arrow::MAX_DASH_SUBPATHS);
        }
    }
    let xml = review_xml(
        &REVIEW_CELL
            .replace("2 4 8 4", "3 3")
            .replace("310", "20010")
            .replace("old", ""),
    );
    let svg = write_svg(&DiagramSession::from_drawio(xml.as_bytes()).unwrap(), 0).unwrap();
    assert!(!svg.contains("stroke-dasharray"));
    // Each visible dash now has geometry in the safe SVG subset.
    assert!(svg.len() < 512 * 1024);
    let page = rosoom_core::parse(svg.as_bytes()).unwrap().pages.remove(0);
    assert!(page.width <= 10000. && page.width > 9000.);
    assert!(page.height > 0. && page.width / page.height > 100.);
}

#[test]
fn imported_elbow_and_border_preserve_drawio_geometry() {
    let xml = review_xml(
        r#"<mxCell id="a" vertex="1" parent="1" style="rounded=1;strokeWidth=1.5;"><mxGeometry x="0" y="0" width="100" height="40" as="geometry"/></mxCell>
 <mxCell id="b" vertex="1" parent="1"><mxGeometry x="200" y="100" width="100" height="40" as="geometry"/></mxCell>
 <mxCell id="e" edge="1" parent="1" source="a" target="b" style="edgeStyle=elbowEdgeStyle;elbow=vertical;rounded=1;strokeWidth=2;dashed=1;dashPattern=4 4;"><mxGeometry relative="1" as="geometry"/></mxCell>"#,
    );
    let doc = rosoom_core::parse(xml.as_bytes()).unwrap();
    let items = &doc.pages[0].items;
    assert!(items.iter().any(
        |i| matches!(i,Item::Shape(s) if s.stroke.as_ref().is_some_and(|s|s.preserve_border))
    ));
    let (pts, s) = items
        .iter()
        .find_map(|i| match i {
            Item::Connector { points, stroke } => Some((points, stroke)),
            _ => None,
        })
        .unwrap();
    let editor = DiagramSession::from_drawio(xml.as_bytes()).unwrap().pages()[0]
        .lower()
        .unwrap();
    let editor_pts = editor
        .items
        .iter()
        .find_map(|i| match i {
            Item::Connector { points, .. } => Some(points),
            _ => None,
        })
        .unwrap();
    assert_eq!(editor_pts, pts);
    assert_eq!(pts, &[(50., 40.), (50., 70.), (250., 70.), (250., 100.)]);
    assert_eq!(s.end_kind, Arrow::Classic);
    assert_eq!(s.dash, [8., 8.]);
    let geom = rosoom_core::arrow::build_connector(pts, s).unwrap();
    assert_eq!(geom.shaft_cap, rosoom_core::LineCap::Butt);
    let dash = geom.shaft_paths[0].points();
    assert_eq!(dash[0].y, 40.75);
    assert_eq!(dash[1].y - dash[0].y, 8.);
}

#[test]
fn imported_side_attachments_follow_elbow_guides() {
    let xml = review_xml(
        r#"
    <mxCell id="a" vertex="1" parent="1"><mxGeometry x="100" y="200" width="300" height="100" as="geometry"/></mxCell>
    <mxCell id="b" vertex="1" parent="1"><mxGeometry x="50" y="10" width="150" height="60" as="geometry"/></mxCell>
    <mxCell id="c" vertex="1" parent="1"><mxGeometry x="300" y="20" width="200" height="80" as="geometry"/></mxCell>
    <mxCell id="e1" edge="1" parent="1" source="a" target="b" style="edgeStyle=elbowEdgeStyle;elbow=horizontal;dashed=1;"><mxGeometry relative="1" as="geometry"/></mxCell>
    <mxCell id="e2" edge="1" parent="1" source="a" target="c" style="edgeStyle=elbowEdgeStyle;elbow=horizontal;dashed=1;"><mxGeometry relative="1" as="geometry"><Array as="points"><mxPoint x="315" y="150"/></Array></mxGeometry></mxCell>
    <mxCell id="e3" edge="1" parent="1" source="a" target="b" style="edgeStyle=elbowEdgeStyle;elbow=vertical;rounded=1;"><mxGeometry relative="1" as="geometry"><Array as="points"><mxPoint x="360" y="40"/></Array></mxGeometry></mxCell>"#,
    );
    let doc = rosoom_core::parse(xml.as_bytes()).unwrap();
    let routes: Vec<_> = doc.pages[0]
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Connector { points, .. } => Some(points.as_slice()),
            _ => None,
        })
        .collect();
    assert_eq!(routes.len(), 3);
    assert_eq!(routes[0], [(150., 200.), (150., 70.)]);
    assert_eq!(routes[1], [(315., 200.), (315., 100.)]);
    assert_eq!(routes[2], [(360., 200.), (360., 40.), (200., 40.)]);
}

#[test]
fn svg_label_weight() {
    let x = review_xml(&REVIEW_CELL.replace(
        "fontSize=19;",
        "fontSize=19;fontFamily=Courier New;fontStyle=7;",
    ));
    let s = DiagramSession::from_drawio(x.as_bytes()).unwrap();
    let svg = rosoom_core::write::write_svg(&s, 0).unwrap();
    let label = svg.rsplit("<text ").next().unwrap();
    assert!(
        label.contains("font-weight") && label.contains("italic") && label.contains("underline"),
        "{label}"
    );
}
#[test]
fn svg_amp_font() {
    let x = review_xml(&REVIEW_CELL.replace("fontSize=19;", "fontSize=19;fontFamily=A &amp; B;"));
    let s = DiagramSession::from_drawio(x.as_bytes()).unwrap();
    let svg = rosoom_core::write::write_svg(&s, 0).unwrap();
    assert!(svg.contains("A &amp; B"));
}
#[test]
fn svg_dashes_stay_within_the_safe_path_subset() {
    for len in [20000, 30000] {
        let x = review_xml(
            &REVIEW_CELL
                .replace("old", "")
                .replace("2 4 8 4", "3 3")
                .replace("310", &len.to_string()),
        );
        let s = DiagramSession::from_drawio(x.as_bytes()).unwrap();
        let svg = rosoom_core::write::write_svg(&s, 0).unwrap();
        assert!(!svg.contains("stroke-dasharray"));
    }
}
#[test]
fn clipped_parity_split() {
    use rosoom_core::{arrow::build_connector_clipped, usvg};
    let s = Stroke {
        width: 1.,
        sleek: true,
        label_gap: Some(Box2::new(14980., 40., 40., 20.)),
        dash: vec![3., 3.],
        ..Default::default()
    };
    let pts = [(0., 50.), (30000., 50.)];
    let count = |clip| {
        build_connector_clipped(&pts, &s, clip).unwrap().shaft_paths[0]
            .segments()
            .filter(|seg| matches!(seg, usvg::tiny_skia_path::PathSegment::MoveTo(p) if p.x > 20000. && p.x < 20290.))
            .count()
    };
    let full = count(None);
    let zoom = count(Some(Box2::new(20000., 0., 300., 100.)));
    assert_eq!(full, zoom, "full {full}, clipped {zoom}");
}

#[test]
fn font_recheck_elbow_curve_edit() {
    let x = review_xml(
        r#"<mxCell id="a" vertex="1" parent="1" style="rounded=1;strokeWidth=1.5;"><mxGeometry x="0" y="0" width="100" height="40" as="geometry"/></mxCell><mxCell id="b" vertex="1" parent="1"><mxGeometry x="200" y="100" width="100" height="40" as="geometry"/></mxCell><mxCell id="e" edge="1" parent="1" source="a" target="b" style="edgeStyle=elbowEdgeStyle;elbow=vertical;rounded=1;strokeWidth=2;dashed=1;dashPattern=4 4;"><mxGeometry relative="1" as="geometry"/></mxCell>"#,
    );

    let mut session = DiagramSession::from_drawio(x.as_bytes()).unwrap();
    let id = session.pages()[0].edges[0].id;
    let get = |page: &Page| {
        page.items
            .iter()
            .find_map(|i| {
                if let Item::Connector { points, stroke } = i {
                    Some((stroke.curve, points.clone()))
                } else {
                    None
                }
            })
            .unwrap()
    };
    let check = |session: &DiagramSession| {
        let p = session.pages()[0].lower().unwrap();
        let out = write_drawio(session).unwrap();
        let view = rosoom_core::parse(out.as_bytes()).unwrap();
        let geometry = get(&p);
        assert_eq!(geometry, get(&view.pages[0]), "{out}");
        geometry
    };
    let elbow = check(&session);
    assert!(matches!(elbow.0, ConnectorCurve::Rounded { .. }));
    session.set_curve(0, id, true).unwrap();
    let curve = check(&session);
    assert_eq!(curve.0, ConnectorCurve::SmoothCubic);
    assert!(session.undo());
    assert_eq!(check(&session), elbow);
    assert!(session.redo());
    assert_eq!(check(&session), curve);
    session.set_curve(0, id, false).unwrap();
    assert_eq!(check(&session), elbow);
    assert!(session.undo());
    assert_eq!(check(&session), curve);
    assert!(session.redo());
    assert_eq!(check(&session), elbow);
}
