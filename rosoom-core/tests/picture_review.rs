// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    Box2, Color,
    cloud::{DARK_SIGN_INK, RESOURCES, SIGN_INK},
    edit::{DiagramSession, NodeKind, Port},
    picture::{Background, PictureOptions, balanced_ink},
    write::{write_drawio, write_svg_with_options},
};

const WHITE: Color = [255, 255, 255, 255];
const GRAPHITE: Color = [27, 30, 37, 255];

fn lum([r, g, b, _]: Color) -> f64 {
    let lin = |v: u8| {
        let n = f64::from(v) / 255.0;
        if n <= 0.04045 {
            n / 12.92
        } else {
            ((n + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

fn contrast(a: Color, b: Color) -> f64 {
    let la = lum(a) + 0.05;
    let lb = lum(b) + 0.05;
    la.max(lb) / la.min(lb)
}

#[test]
fn english_and_arabic_export_invariants() {
    for exact in [
        [38, 134, 235, 255],
        SIGN_INK,
        [190, 60, 60, 255],
        [16, 140, 96, 255],
    ] {
        assert!(contrast(exact, WHITE) >= 3.0 && contrast(exact, GRAPHITE) >= 3.0);
        assert_eq!(
            balanced_ink(exact),
            exact,
            "passing color {exact:?} was altered"
        );
    }

    for (src, dom) in [
        ([10, 30, 140, 255], 2usize),   // dark blue -> lighter blue
        ([120, 15, 15, 255], 0usize),   // dark red -> lighter red
        ([15, 90, 25, 255], 1usize),    // dark green -> lighter green
        ([245, 200, 180, 255], 0usize), // pale peach -> darker peach
    ] {
        let adj = balanced_ink(src);
        assert!(
            contrast(adj, WHITE) >= 3.0,
            "{src:?} -> {adj:?} fails white"
        );
        assert!(
            contrast(adj, GRAPHITE) >= 3.0,
            "{src:?} -> {adj:?} fails graphite"
        );
        for other in 0..3 {
            if other != dom {
                assert!(adj[dom] > adj[other], "hue lost: {src:?} -> {adj:?}");
            }
        }
    }

    for (ar, label, script_label) in [
        (
            false,
            "Orders API",
            r#"<script>alert(1)</script> https://evil.test"#,
        ),
        (
            true,
            "خدمة الطلبات",
            r#"<script>alert('عربي')</script> onload=1 https://evil.test"#,
        ),
    ] {
        let mut s = DiagramSession::new_blank(640., 400.).unwrap();
        let pod = RESOURCES
            .iter()
            .find(|i| &*i.id == "kubernetes.pod")
            .unwrap();
        let pod_id = s.drop_icon(0, 0, pod, 40., 40., ar).unwrap();
        s.resize_node(0, pod_id, Box2::new(40., 40., 160., 64.))
            .unwrap();
        let sign_id = s.drop_symbol(0, "Database", 260., 40., false).unwrap();
        s.add_node(
            0,
            NodeKind::TextBox,
            Box2::new(40., 160., 200., 40.),
            script_label,
        )
        .unwrap();
        s.set_node_label(0, pod_id, label, Some(ar)).unwrap();
        s.set_node_label(0, sign_id, label, Some(ar)).unwrap();

        let drawio_before = write_drawio(&s).unwrap();
        for target in [
            Background::Any,
            Background::Light,
            Background::Dark,
            Background::White,
        ] {
            let opts = PictureOptions { target };
            let svg = write_svg_with_options(&s, 0, opts).unwrap();
            let lower = svg.to_ascii_lowercase();
            assert!(!lower.contains("<script"), "script tag in SVG: {svg}");
            assert!(
                roxmltree::Document::parse(&svg)
                    .unwrap()
                    .descendants()
                    .all(|n| !n.has_attribute("onload"))
            );
            assert!(
                !lower.contains("href=\"http"),
                "external href in SVG: {svg}"
            );
            assert!(!lower.contains("url(http"), "external url() in SVG: {svg}");
            assert!(!svg.contains("scale(-"), "logo mirrored in SVG");
            assert!(
                svg.contains("fill:#326ce5") || svg.contains("#326ce5"),
                "Kubernetes logo recolored"
            );
            let rect_count = svg.matches("<rect ").count();
            assert_eq!(
                rect_count,
                usize::from(target == Background::White),
                "unexpected plate rect for {target:?}"
            );
        }
        let dark_prep = PictureOptions {
            target: Background::Dark,
        }
        .prepare(&s.pages()[0]);
        assert_eq!(dark_prep.nodes[1].stroke, DARK_SIGN_INK);
        assert_eq!(write_drawio(&s).unwrap(), drawio_before);
    }

    let dashed_vertex = br#"<mxGraphModel pageWidth="400" pageHeight="300"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" value="Box" style="rounded=0;dashed=1;strokeColor=#000000;html=0;" vertex="1" parent="1"><mxGeometry x="20" y="20" width="80" height="40" as="geometry"/></mxCell></root></mxGraphModel>"#;
    assert!(
        DiagramSession::from_drawio(dashed_vertex)
            .unwrap()
            .import_simplified()
    );

    let rounded_ortho = br#"<mxGraphModel pageWidth="400" pageHeight="300"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" value="A" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="20" y="20" width="80" height="40" as="geometry"/></mxCell><mxCell id="3" value="B" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="200" y="120" width="80" height="40" as="geometry"/></mxCell><mxCell id="4" edge="1" parent="1" source="2" target="3" style="edgeStyle=orthogonalEdgeStyle;rounded=1;html=0;"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel>"#;
    assert!(
        DiagramSession::from_drawio(rounded_ortho)
            .unwrap()
            .import_simplified()
    );

    for exact_sample in [
        include_bytes!("../../docs/orders-en.drawio").as_slice(),
        include_bytes!("../../docs/orders-ar.drawio").as_slice(),
        include_bytes!("../../docs/kubernetes-resources.drawio").as_slice(),
        include_bytes!("../../docs/Contract_approval.drawio").as_slice(),
        include_bytes!("../../docs/اعتماد_العقود.drawio").as_slice(),
    ] {
        assert!(
            !DiagramSession::from_drawio(exact_sample)
                .unwrap()
                .import_simplified()
        );
    }
}

#[test]
fn opaque_box_dark_border_must_adjust_on_any_and_dark() {
    let mut s = DiagramSession::new_blank(400., 300.).unwrap();
    let id = s
        .add_node(
            0,
            NodeKind::Rectangle,
            Box2::new(40., 40., 120., 60.),
            "Box / مربع",
        )
        .unwrap();
    s.set_node_style(0, id, Some(Some(WHITE)), Some([0, 0, 0, 255]), Some(2.0))
        .unwrap();

    let any_p = PictureOptions {
        target: Background::Any,
    }
    .prepare(&s.pages()[0]);
    let stroke_any = any_p.nodes[0].stroke;
    assert!(
        contrast(stroke_any, GRAPHITE) >= 3.0 && contrast(stroke_any, WHITE) >= 3.0,
        "opaque box border stayed {stroke_any:?} (contrast on #1B1E25 = {:.2})",
        contrast(stroke_any, GRAPHITE)
    );

    let dark_p = PictureOptions {
        target: Background::Dark,
    }
    .prepare(&s.pages()[0]);
    let stroke_dark = dark_p.nodes[0].stroke;
    assert!(
        contrast(stroke_dark, GRAPHITE) >= 3.0,
        "opaque box border on Dark stayed {stroke_dark:?} (contrast on #1B1E25 = {:.2})",
        contrast(stroke_dark, GRAPHITE)
    );
}

#[test]
fn edge_crossing_translucent_box_must_still_pass_on_white_and_graphite() {
    let mut s = DiagramSession::new_blank(600., 300.).unwrap();
    let a = s
        .add_node(0, NodeKind::Rectangle, Box2::new(20., 100., 80., 60.), "A")
        .unwrap();
    let b = s
        .add_node(0, NodeKind::Rectangle, Box2::new(480., 100., 80., 60.), "B")
        .unwrap();
    let mid = s
        .add_node(0, NodeKind::Rectangle, Box2::new(220., 60., 140., 140.), "")
        .unwrap();
    s.set_node_style(0, mid, Some(Some([200, 200, 200, 128])), None, Some(0.0))
        .unwrap();
    let e = s
        .add_edge(0, (a, Port::East), (b, Port::West), false, "flow")
        .unwrap();
    s.set_edge_style(0, e, [20, 20, 20, 255], 2.0, (false, true))
        .unwrap();

    let prepared = PictureOptions {
        target: Background::Any,
    }
    .prepare(&s.pages()[0]);
    let edge_color = prepared.edges[0].stroke.color;
    assert!(
        contrast(edge_color, WHITE) >= 3.0 && contrast(edge_color, GRAPHITE) >= 3.0,
        "edge ink {edge_color:?} fails on transparent canvas (white={:.2}, graphite={:.2})",
        contrast(edge_color, WHITE),
        contrast(edge_color, GRAPHITE)
    );
}

#[test]
fn dark_export_must_preserve_hue_when_adjusting_ink() {
    let mut s = DiagramSession::new_blank(400., 300.).unwrap();
    let t = s
        .add_node(
            0,
            NodeKind::TextBox,
            Box2::new(40., 40., 160., 40.),
            "Alert / تنبيه",
        )
        .unwrap();
    s.set_node_ink(0, t, [120, 20, 20, 255]).unwrap(); // deep red

    let dark_p = PictureOptions {
        target: Background::Dark,
    }
    .prepare(&s.pages()[0]);
    let adjusted = dark_p.nodes[0].text_color;
    assert!(contrast(adjusted, GRAPHITE) >= 3.0);
    assert!(
        adjusted[0] > adjusted[1] + 20 && adjusted[0] > adjusted[2] + 20,
        "Dark export destroyed red hue and collapsed to {adjusted:?}"
    );

    let en = DiagramSession::from_drawio(include_bytes!("../../docs/orders-en.drawio")).unwrap();
    let en_dark = PictureOptions {
        target: Background::Dark,
    }
    .prepare(&en.pages()[0]);
    let purple_edge = en_dark
        .edges
        .iter()
        .find(|e| !e.stroke.dash.is_empty())
        .unwrap();
    assert!(
        purple_edge.stroke.color[2] > purple_edge.stroke.color[1] + 10,
        "Dark export collapsed purple dashed edge #6D67AC to neutral {:?}",
        purple_edge.stroke.color
    );
}

#[test]
fn white_export_with_explicit_page_background_must_keep_file_colors() {
    let mut s = DiagramSession::new_blank(400., 300.).unwrap();
    let t = s
        .add_node(
            0,
            NodeKind::TextBox,
            Box2::new(40., 40., 160., 40.),
            "Note / ملاحظة",
        )
        .unwrap();
    let subtle = [180, 185, 195, 255];
    s.set_node_ink(0, t, subtle).unwrap();
    let mut page = s.pages()[0].clone();
    page.background = Some("#eef2f6".into());

    let white_prep = PictureOptions {
        target: Background::White,
    }
    .prepare(&page);
    assert_eq!(
        white_prep.nodes[0].text_color, subtle,
        "White export altered explicit file color from {subtle:?} to {:?}",
        white_prep.nodes[0].text_color
    );
}

#[test]
fn picture_bounds_must_include_curved_edge_label() {
    for (rtl, label) in [(false, "Approved"), (true, "معتمد")] {
        let mut s = DiagramSession::new_blank(400., 500.).unwrap();
        let a = s
            .add_node(0, NodeKind::Rectangle, Box2::new(100., 40., 80., 40.), "A")
            .unwrap();
        let b = s
            .add_node(0, NodeKind::Rectangle, Box2::new(100., 340., 80., 40.), "B")
            .unwrap();
        let e = s
            .add_edge(0, (a, Port::South), (b, Port::North), false, label)
            .unwrap();
        s.set_curve(0, e, true).unwrap();
        s.set_edge_label(0, e, label.to_string(), Some(rtl))
            .unwrap();

        let page = &s.pages()[0];
        let bounds = page.picture_bounds();
        let lowered = page.lower().unwrap();
        let lbl = lowered
            .items
            .iter()
            .find_map(|i| match i {
                rosoom_core::Item::Text(t) if t.text == label => Some(t),
                _ => None,
            })
            .expect("curved edge label must be emitted");
        let expected_left = lbl.bounds.x;
        let expected_right = lbl.bounds.x + lbl.bounds.w;
        let expected_top = lbl.bounds.y;
        let expected_bottom = lbl.bounds.y + lbl.bounds.h;
        assert!(
            bounds.x <= expected_left
                && bounds.x + bounds.w >= expected_right
                && bounds.y <= expected_top
                && bounds.y + bounds.h >= expected_bottom,
            "curved edge label [{expected_left}, {expected_right}]x[{expected_top}, {expected_bottom}] clipped by picture_bounds [{}, {}]x[{}, {}] (rtl={rtl})",
            bounds.x,
            bounds.x + bounds.w,
            bounds.y,
            bounds.y + bounds.h,
        );
    }
}

#[test]
fn simplified_warning_must_not_fire_on_files_drawn_exactly() {
    let straight_rounded = br#"<mxGraphModel pageWidth="400" pageHeight="300"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" value="A" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="20" y="20" width="80" height="40" as="geometry"/></mxCell><mxCell id="3" value="B" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="200" y="20" width="80" height="40" as="geometry"/></mxCell><mxCell id="4" edge="1" parent="1" source="2" target="3" style="rounded=1;html=0;"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel>"#;
    assert!(
        !DiagramSession::from_drawio(straight_rounded)
            .unwrap()
            .import_simplified(),
        "false positive simplified warning on straight 2-point edge with rounded=1"
    );

    let curved_rounded = br#"<mxGraphModel pageWidth="400" pageHeight="300"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" value="A" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="20" y="20" width="80" height="40" as="geometry"/></mxCell><mxCell id="3" value="B" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="200" y="120" width="80" height="40" as="geometry"/></mxCell><mxCell id="4" edge="1" parent="1" source="2" target="3" style="curved=1;rounded=1;html=0;"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel>"#;
    assert!(
        !DiagramSession::from_drawio(curved_rounded)
            .unwrap()
            .import_simplified(),
        "false positive simplified warning on curved=1;rounded=1 edge"
    );

    let borderless_dashed = br#"<mxGraphModel pageWidth="400" pageHeight="300"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" value="Plain" style="text;strokeColor=none;fillColor=none;dashed=1;html=0;" vertex="1" parent="1"><mxGeometry x="20" y="20" width="80" height="40" as="geometry"/></mxCell></root></mxGraphModel>"#;
    assert!(
        !DiagramSession::from_drawio(borderless_dashed)
            .unwrap()
            .import_simplified(),
        "false positive simplified warning on borderless vertex with strokeColor=none;dashed=1"
    );
}
#[test]
fn transparent_sign_and_long_caption() {
    let mut s = DiagramSession::new_blank(640., 480.).unwrap();
    let sign = s.drop_symbol(0, "Database", 130., 120., false).unwrap();
    let label = s
        .add_node(
            0,
            NodeKind::TextBox,
            Box2::new(130., 120., 56., 56.),
            "Label",
        )
        .unwrap();
    s.set_node_ink(0, label, [0, 0, 0, 255]).unwrap();
    let text = "Production database for order and delivery history";
    s.set_node_label(0, sign, text, Some(false)).unwrap();
    let page = &s.pages()[0];
    assert!(page.picture_bounds().w > text.len() as f32 * 8.);
    let adjusted = PictureOptions::default().prepare(page);
    assert!(contrast(adjusted.nodes[1].text_color, GRAPHITE) >= 3.);
}

#[test]
fn thin_fill_between_sampling_points() {
    let mut s = DiagramSession::new_blank(800., 200.).unwrap();
    let a = s
        .add_node(0, NodeKind::Rectangle, Box2::new(10., 50., 40., 40.), "A")
        .unwrap();
    let b = s
        .add_node(0, NodeKind::Rectangle, Box2::new(720., 50., 40., 40.), "B")
        .unwrap();
    let strip = s
        .add_node(0, NodeKind::Rectangle, Box2::new(130., 25., 10., 100.), "")
        .unwrap();
    s.set_node_style(0, strip, Some(Some([0, 0, 0, 210])), None, None)
        .unwrap();
    let e = s
        .add_edge(0, (a, Port::East), (b, Port::West), false, "")
        .unwrap();
    s.set_edge_style(0, e, [0, 0, 0, 255], 2., (false, true))
        .unwrap();
    let p = PictureOptions {
        target: Background::Light,
    }
    .prepare(&s.pages()[0]);
    let ink = p.edges[0].stroke.color;
    assert!(contrast(ink, WHITE) >= 3. && contrast(ink, [45, 45, 45, 255]) >= 3.);
}

#[test]
fn user_recolored_neutral_sign_must_adjust_on_any_and_dark() {
    let mut s = DiagramSession::new_blank(400., 300.).unwrap();
    let dark_sign = s.drop_symbol(0, "Database", 40., 40., false).unwrap();
    let light_sign = s.drop_symbol(0, "Storage", 180., 40., false).unwrap();
    // User explicitly sets our own neutral signs to black (fails on #1B1E25) and white (fails on white)
    s.set_node_style(0, dark_sign, None, Some([0, 0, 0, 255]), None)
        .unwrap();
    s.set_node_style(0, light_sign, None, Some([255, 255, 255, 255]), None)
        .unwrap();

    let dark = PictureOptions {
        target: Background::Dark,
    }
    .prepare(&s.pages()[0]);
    assert!(contrast(dark.nodes[0].stroke, GRAPHITE) >= 3.);
    assert_eq!(dark.nodes[1].stroke, WHITE);
    let any_p = PictureOptions {
        target: Background::Any,
    }
    .prepare(&s.pages()[0]);
    let ds = any_p.nodes[0].stroke;
    let ls = any_p.nodes[1].stroke;
    assert!(
        contrast(ds, WHITE) >= 3.0 && contrast(ds, GRAPHITE) >= 3.0,
        "black neutral sign stayed {ds:?} on Any (contrast on #1B1E25 = {:.2}:1)",
        contrast(ds, GRAPHITE)
    );
    assert!(
        contrast(ls, WHITE) >= 3.0 && contrast(ls, GRAPHITE) >= 3.0,
        "white neutral sign stayed {ls:?} on Any (contrast on white = {:.2}:1)",
        contrast(ls, WHITE)
    );
}

#[test]
fn narrow_frame_long_title_svg_bounds() {
    let mut s = DiagramSession::new_blank(400., 300.).unwrap();
    s.add_frame(
        0,
        Box2::new(40., 40., 100., 80.),
        "Production Kubernetes Orders Cluster",
    )
    .unwrap();
    let b = s.pages()[0].picture_bounds();
    // Frame title starts at x = 40 + 38 = 78 and is 36 chars (~350px wide in SVG)
    assert!(
        b.x + b.w >= 300.0,
        "narrow frame long title overflows picture_bounds: {b:?}"
    );
}

#[test]
fn default_sign_inks_are_exact_in_each_export_mode() {
    let mut s = DiagramSession::new_blank(400., 300.).unwrap();
    s.drop_symbol(0, "Database", 40., 40., false).unwrap();
    for target in [
        Background::Any,
        Background::Light,
        Background::White,
        Background::Dark,
    ] {
        let ink = if target == Background::Dark {
            DARK_SIGN_INK
        } else {
            SIGN_INK
        };
        assert_eq!(
            PictureOptions { target }.prepare(&s.pages()[0]).nodes[0].stroke,
            ink
        );
    }
}
