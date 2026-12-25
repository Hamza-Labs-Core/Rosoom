// SPDX-License-Identifier: MPL-2.0
//! The room between the text of a shape and its border. It is the same
//! whatever is changed first, and after a save.
use rosoom_core::{
    Align, Anchor, Box2, Item,
    edit::{Cell, CellStyle, DiagramSession, Lettering, Motion, NodeKind, Retype},
    write::write_drawio,
};

fn open(xml: &str) -> DiagramSession {
    DiagramSession::from_drawio(xml.as_bytes()).unwrap_or_else(|e| panic!("{e:#}: {xml}"))
}

fn saved(s: &DiagramSession) -> String {
    write_drawio(s).unwrap()
}

/// How far from the side of the shape its text begins, now and in the file.
fn room(s: &DiagramSession) -> [f32; 2] {
    let one = |s: &DiagramSession| {
        let page = s.pages()[0].lower().unwrap();
        let text = page.items.iter().find_map(|i| match i {
            Item::Text(t) => Some(t.clone()),
            _ => None,
        });
        let t = text.unwrap();
        assert_eq!(t.align, Align::Left);
        t.bounds.x + t.insets[0] - s.pages()[0].nodes[0].bounds.x
    };
    [one(s), one(&open(&saved(s)))]
}

#[test]
fn a_new_shape_keeps_its_room_whatever_is_changed_first() {
    type Step = fn(&mut DiagramSession, u64);
    let left: Step = |s, id| {
        let left = [Retype::Align(Align::Left)];
        assert!(s.retype(0, &[Lettering::Shape(id)], &left).unwrap());
    };
    let others: [Step; 6] = [
        |s, id| {
            let bold = [Retype::Bold(false), Retype::Italic(true)];
            assert!(s.retype(0, &[Lettering::Shape(id)], &bold).unwrap());
        },
        |s, id| {
            let font = [Retype::Font("Arial".into()), Retype::Size(20.)];
            assert!(s.retype(0, &[Lettering::Shape(id)], &font).unwrap());
        },
        |s, id| {
            let whole = 0.."Shape".len();
            let line = Retype::Underline(true);
            assert!(s.retype_words(0, id, whole, &line).unwrap());
        },
        |s, id| assert!(s.stir_nodes(0, &[id], Motion::FlipAcross).unwrap()),
        |s, id| assert!(s.keep_ratio(0, &[id], true).unwrap()),
        |s, id| {
            let top = Retype::Anchor(Anchor::Top);
            assert!(s.retype_words(0, id, 0..2, &top).unwrap());
        },
    ];
    let new = || {
        let mut s = DiagramSession::new_blank(640., 400.).unwrap();
        let b = Box2::new(40., 40., 120., 60.);
        let id = s.add_node(0, NodeKind::Rectangle, b, "Shape").unwrap();
        (s, id)
    };
    let (mut s, id) = new();
    left(&mut s, id);
    assert_eq!(room(&s), [6., 6.]);
    for (i, other) in others.iter().enumerate() {
        let (mut first, id) = new();
        other(&mut first, id);
        left(&mut first, id);
        assert_eq!(room(&first), [6., 6.], "{i}, then left");
        let (mut last, id) = new();
        left(&mut last, id);
        other(&mut last, id);
        assert_eq!(room(&last), [6., 6.], "left, then {i}");
    }
}

#[test]
fn the_look_of_a_new_shape_brings_its_room() {
    let bold = |s: &mut DiagramSession, id: u64| {
        let bold = [Retype::Bold(false), Retype::Italic(true)];
        assert!(s.retype(0, &[Lettering::Shape(id)], &bold).unwrap());
    };
    let left = |s: &mut DiagramSession, id: u64| {
        let left = [Retype::Align(Align::Left)];
        s.retype(0, &[Lettering::Shape(id)], &left).unwrap();
    };
    // Copied here or in another window, to a new shape with or without changes.
    for case in 0..8 {
        let mut s = DiagramSession::new_blank(640., 400.).unwrap();
        let mut add = |kind, x: f32| {
            let b = Box2::new(x, 40., 120., 60.);
            s.add_node(0, kind, b, "Shape").unwrap()
        };
        let to = add(NodeKind::Rectangle, 40.);
        let from = add(NodeKind::RoundedRect, 240.);
        if case & 1 != 0 {
            bold(&mut s, to);
        }
        if case & 2 != 0 {
            left(&mut s, from);
        }
        let mut style = s.pages()[0].style_of(Cell::Shape(from)).unwrap();
        if case & 4 != 0 {
            style = CellStyle::from_text(&style.to_text().unwrap()).unwrap();
        }
        assert!(
            s.paste_style(0, &[Cell::Shape(to)], &style)
                .unwrap()
                .changed
        );
        left(&mut s, to);
        // The same as a new one with round corners, which take some room too.
        let mut plain = DiagramSession::new_blank(640., 400.).unwrap();
        let b = Box2::new(40., 40., 120., 60.);
        let id = plain
            .add_node(0, NodeKind::RoundedRect, b, "Shape")
            .unwrap();
        left(&mut plain, id);
        let [now, then] = room(&plain);
        assert!(now > 6. && now == then, "{now} {then}");
        assert_eq!(room(&s), [now, then], "{case}");
    }
}

#[test]
fn a_shape_the_file_has_without_a_style_keeps_the_room_of_draw_io() {
    let xml = r#"<mxGraphModel pageWidth="850" pageHeight="500"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="Shape" style="" vertex="1" parent="1"><mxGeometry x="40" y="40" width="120" height="60" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let left = Retype::Align(Align::Left);
    for whole in [true, false] {
        for flipped in [true, false] {
            let mut s = open(xml);
            let id = s.pages()[0].nodes[0].id;
            if flipped {
                assert!(s.stir_nodes(0, &[id], Motion::FlipAcross).unwrap());
            }
            if whole {
                let changes = std::slice::from_ref(&left);
                assert!(s.retype(0, &[Lettering::Shape(id)], changes).unwrap());
            } else {
                assert!(s.retype_words(0, id, 0..3, &left).unwrap());
            }
            assert_eq!(room(&s), [2., 2.], "{whole} {flipped}");
            assert!(!saved(&s).contains("spacing"), "{whole} {flipped}");
        }
    }
}
