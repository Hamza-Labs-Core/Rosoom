// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{Transform, parse};
use rosoom_render::{LocalText, viewport};

fn pixels(style: &str, height: u32) -> impl Fn(u32, u32) -> u8 + use<> {
    let xml = format!(
        r#"<mxGraphModel pageWidth="400" pageHeight="400"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" vertex="1" parent="1" style="strokeColor=none;{style}"><mxGeometry x="20" y="20" width="120" height="{height}" as="geometry"/></mxCell></root></mxGraphModel>"#
    );
    let page = parse(xml.as_bytes()).unwrap().pages.remove(0);
    let pix = viewport(&page, 200, 300, Transform::identity(), &LocalText).unwrap();
    move |x, y| pix.pixel(x + 20, y + 20).unwrap().red()
}

#[test]
fn polygon_curves_bow_inward_only_on_selected_sides() {
    let red = pixels(
        "shape=mxgraph.basic.polygon;fillColor=#000000;polyCoords=[[0,0],[1,0],[1,1],[0,1]];polyCurves=[[&quot;Q&quot;,0.5,0.5],null,[],[&quot;Q&quot;,0.5,0.5]];",
        80,
    );
    // At t=1/2 the two quadratics pass through (60,20) and (30,40).
    for (x, y, expected) in [
        (60, 16, 255),
        (60, 24, 0),
        (26, 40, 255),
        (34, 40, 0),
        (116, 40, 0),
        (60, 76, 0),
    ] {
        assert_eq!(red(x, y), expected);
    }
}

#[test]
fn cube_faces_composite_over_the_gradient_or_the_page() {
    let red = pixels(
        "shape=cube;fillColor=#FFFFFF;gradientColor=#000000;darkOpacity=0.5;darkOpacity2=-0.5;",
        100,
    );
    for (x, y, expected) in [(60, 10, 114), (10, 60, 178), (60, 60, 101)] {
        assert!(red(x, y).abs_diff(expected) <= 2);
    }
    let bare = pixels(
        "shape=cube;fillColor=none;opacity=50;fillOpacity=10;darkOpacity=2;darkOpacity2=0.5;",
        100,
    );
    assert!(bare(60, 10).abs_diff(127) <= 1);
    assert!(bare(10, 60).abs_diff(191) <= 1);
    assert_eq!(bare(60, 60), 255);
}

#[test]
fn mirrored_heads_match_standalone_shapes() {
    for participant in [
        "hexagon",
        "cylinder3",
        "ellipse",
        "seqDatabase",
        "mxgraph.basic.pyramid",
    ] {
        let style = "size=40;fillColor=#000000;";
        let reference = pixels(&format!("shape={participant};{style}"), 40);
        let life = pixels(
            &format!("shape=umlLifeline;participant={participant};lifelineMirror=1;{style}"),
            200,
        );
        for y in 0..40 {
            for x in 0..120 {
                for offset in [0, 160] {
                    assert!(
                        life(x, y + offset).abs_diff(reference(x, y)) <= 2,
                        "{participant} at {x},{y}"
                    );
                }
            }
        }
        assert_eq!(life(60, 100), 255);
    }
    let db = pixels(
        "shape=umlLifeline;participant=seqDatabase;fillColor=#000000;",
        200,
    );
    assert_eq!((db(35, 20), db(60, 20), db(85, 20)), (255, 0, 255));
    for name in ["unknown", "umlLifeline"] {
        let life = pixels(
            &format!("shape=umlLifeline;participant={name};fillColor=#000000;"),
            200,
        );
        assert_eq!(life(2, 2), 0);
    }
}
