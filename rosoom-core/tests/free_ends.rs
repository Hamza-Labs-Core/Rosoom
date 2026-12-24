// SPDX-License-Identifier: MPL-2.0
//! Lines that are drawn inside a container, as the viewer shows them.
use rosoom_core::formats::parse;

/// Two containers, one in the other, a shape in the inner one, and lines.
fn file(lines: &str) -> String {
    format!(
        r#"<mxGraphModel pageWidth="900" pageHeight="700"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="outer" style="swimlane;startSize=20;" vertex="1" parent="1"><mxGeometry x="100" y="60" width="500" height="400" as="geometry"/></mxCell><mxCell id="inner" style="group;" vertex="1" parent="outer"><mxGeometry x="40" y="50" width="400" height="300" as="geometry"/></mxCell><mxCell id="a" style="rounded=0;" vertex="1" parent="inner"><mxGeometry x="20" y="20" width="80" height="40" as="geometry"/></mxCell>{lines}</root></mxGraphModel>"#
    )
}

fn drawn(xml: &str) -> String {
    let doc = parse(xml.as_bytes()).unwrap();
    format!("{:?}", doc.pages[0].items)
}

/// One line with its points moved by the corner of its parent.
fn line(style: &str, parent: &str, ends: &str, by: (i32, i32), points: [(i32, i32); 4]) -> String {
    let at = |i: usize| {
        let (x, y) = points[i];
        format!(r#"<mxPoint x="{}" y="{}""#, x + by.0, y + by.1)
    };
    format!(
        r#"<mxCell id="e" style="{style}" edge="1" parent="{parent}" {ends}><mxGeometry relative="1" as="geometry">{} as="sourcePoint"/>{} as="targetPoint"/><Array as="points">{}/>{}/></Array></mxGeometry></mxCell>"#,
        at(0),
        at(3),
        at(1),
        at(2)
    )
}

#[test]
fn a_line_in_a_container_is_drawn_where_the_container_is() {
    let points = [(20, 200), (120, 200), (120, 260), (300, 260)];
    for style in [
        "endArrow=classic;",
        "edgeStyle=orthogonalEdgeStyle;",
        "edgeStyle=segmentEdgeStyle;",
        "curved=1;",
    ] {
        for ends in ["", r#"source="a""#, r#"target="a""#] {
            // The same points, counted from the page.
            let on_page = drawn(&file(&line(style, "1", ends, (140, 110), points)));
            let inside = drawn(&file(&line(style, "inner", ends, (0, 0), points)));
            assert_eq!(inside, on_page, "{style} {ends}");
            let one_level = drawn(&file(&line(style, "outer", ends, (40, 50), points)));
            assert_eq!(one_level, on_page, "{style} {ends}");
            assert_ne!(
                on_page,
                drawn(&file(&line(style, "1", ends, (0, 0), points))),
                "the points are part of what is compared"
            );
        }
    }
}
