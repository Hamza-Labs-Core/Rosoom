// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    Box2, Item,
    cloud::{Artwork, Icon, RESOURCES, Registry},
    edit::{DiagramSession, Layer},
    panel::{Row, search},
    picture::PictureOptions,
    write::{write_drawio, write_svg_with_options},
};

#[test]
fn final_check_pr44() {
    {
        let icon = &RESOURCES[0];
        let mut s = DiagramSession::new_blank(400., 300.).unwrap();
        s.add_panel_node(0, &Row::Cloud(icon), Box2::new(40., 40., 64., 64.), "Pod 1")
            .unwrap();
        let doc = s.to_document().unwrap();
        let has_svg = doc.pages[0].items.iter().any(|i| matches!(i, Item::Group { items, .. } if items.iter().any(|c| matches!(c, Item::Svg(_)))));
        let svg = write_svg_with_options(&s, 0, PictureOptions::default()).unwrap();
        let reopened = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
        assert!(
            has_svg
                && (svg.contains("xlink:href=\"#logo") || svg.contains("<path "))
                && reopened.pages()[0].nodes[0].cloud_style.is_some()
        );
    }

    {
        let mut broken = Vec::new();
        for row in search("", None, &[], &[]) {
            if let Row::Shape(e) = row {
                let mut s = DiagramSession::new_blank(400., 300.).unwrap();
                s.add_panel_node(0, &row, Box2::new(20., 20., 120., 80.), "")
                    .unwrap();
                let svg = write_svg_with_options(&s, 0, PictureOptions::default()).unwrap();
                let plain_rect = svg.contains("<rect ")
                    && !svg.contains("<polygon ")
                    && !svg.contains("<ellipse ")
                    && !svg.contains("<path ");
                if e.key != "rectangle" && plain_rect {
                    broken.push(e.key);
                }
            }
        }
        assert!(broken.is_empty(), "{broken:?}");
    }

    {
        let mut s = DiagramSession::new_blank(400., 300.).unwrap();
        s.change_layer(
            0,
            1,
            Layer {
                name: "L1".into(),
                hidden: false,
                locked: false,
            },
        )
        .unwrap();
        s.change_layer(
            0,
            0,
            Layer {
                name: "L0".into(),
                hidden: false,
                locked: true,
            },
        )
        .unwrap();
        let rows = search("star", None, &[], &[]);
        let err = s
            .add_panel_node(0, &rows[0], Box2::new(10., 10., 76., 76.), "")
            .err()
            .map(|e| e.to_string());
        assert_eq!(err, None);
        assert_eq!(s.pages()[0].nodes[0].layer, 1);
    }

    {
        let queries = [
            "uml frame",
            "bpmn task",
            "bpmn event",
            "flowchart document",
            "actor uml",
            "rounded box",
            "سحاب\u{0670}ة",
        ];
        let zero: Vec<_> = queries
            .into_iter()
            .filter(|q| search(q, None, &[], &[]).is_empty())
            .collect();
        let mut kw = "a ".repeat(140);
        kw.push_str("needleword");
        let icon = Icon {
            set: "storage".into(),
            id: "b1".into(),
            en: "Bucket".into(),
            ar: "حاوية".into(),
            keywords: kw.into(),
            size: (64, 64),
            style: "shape=ex;".into(),
            drawio: vec![],
            light: Artwork::Bytes(br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16"/></svg>"##.as_slice().into()),
            dark: None,
        };
        let mut reg = Registry::default();
        assert!(reg.add(vec![icon.clone()]).is_ok());
        assert!(zero.is_empty(), "{zero:?}");
        assert_eq!(search("needleword", None, &[&icon], &[]).len(), 1);
        assert_eq!(search("storage bucket", None, &[&icon], &[]).len(), 1);
    }
}

#[test]
fn svg_preserves_shape_and_connector_lines_in_both_themes() -> anyhow::Result<()> {
    use rosoom_core::picture::Background;
    let xml = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
    <mxCell id="a" vertex="1" parent="1" style="html=1;align=right;verticalAlign=top;textDirection=rtl;spacingRight=10;" value="&lt;b&gt;مرحبا&lt;/b&gt;&lt;br&gt;&lt;font color='#ce3355' size='16'&gt;Team 2&lt;/font&gt;"><mxGeometry x="20" y="30" width="230" height="100" as="geometry"/></mxCell>
    <mxCell id="b" vertex="1" parent="1"><mxGeometry x="600" y="30" width="100" height="100" as="geometry"/></mxCell>
    <mxCell id="e" edge="1" parent="1" source="a" target="b" style="html=1;textDirection=ltr;" value="&lt;i&gt;Review&lt;/i&gt;&lt;br&gt;&lt;b&gt;تم&lt;/b&gt;"><mxGeometry relative="1" as="geometry"/></mxCell>
    </root></mxGraphModel>"#;
    let session = DiagramSession::from_drawio(xml.as_bytes())?;
    for target in [Background::Light, Background::Dark] {
        let svg = write_svg_with_options(&session, 0, PictureOptions { target })?;
        let doc = roxmltree::Document::parse(&svg)?;
        let lines: Vec<_> = doc
            .descendants()
            .filter(|n| n.has_tag_name("text"))
            .collect();
        assert_eq!(lines.len(), 4, "{svg}");
        for (pair, dir) in [(&lines[..2], "rtl"), (&lines[2..], "ltr")] {
            let anchor_x = |line: roxmltree::Node<'_, '_>| {
                let x = line.attribute("x").unwrap().parse::<f32>().unwrap();
                if dir == "rtl"
                    && let Some(width) = line.attribute("textLength")
                {
                    x + width.parse::<f32>().unwrap() / 2.
                } else {
                    x
                }
            };
            assert!((anchor_x(pair[0]) - anchor_x(pair[1])).abs() < 0.001);
            assert!(
                pair[0].attribute("y").unwrap().parse::<f32>()?
                    < pair[1].attribute("y").unwrap().parse::<f32>()?
            );
            for line in pair {
                assert_eq!(line.attribute("direction"), Some(dir));
                let anchor = if dir == "rtl" && !line.has_attribute("textLength") {
                    "start"
                } else {
                    "middle"
                };
                assert_eq!(line.attribute("text-anchor"), Some(anchor));
            }
        }
        for (line, (value, k, v)) in lines.iter().zip([
            ("مرحبا", "font-weight", "700"),
            ("Team 2", "fill", "#ce3355"),
            ("Review", "font-style", "italic"),
            ("تم", "font-weight", "700"),
        ]) {
            let span = line.first_element_child().unwrap();
            assert_eq!(span.text(), Some(value));
            assert_eq!(span.attribute(k), Some(v), "{svg}");
        }
    }
    Ok(())
}
