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
                && (svg.contains("logo-") || svg.contains("<path "))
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
