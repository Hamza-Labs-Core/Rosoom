// SPDX-License-Identifier: MPL-2.0
//! The look of connectors and their labels: what is saved, what is copied, and
//! what one step of undo takes back.
use rosoom_core::{
    Arrow, Box2,
    edit::{DiagramSession, NodeKind, Place, Port, Restyle, RouteKind, Terminal},
    write::write_drawio,
};

/// A at 100, 100 and B at 500, 100, joined by a straight line at 140.
fn pair() -> (DiagramSession, [u64; 2], u64) {
    let mut s = DiagramSession::new_blank(1200., 900.).unwrap();
    let nodes = [100., 500.].map(|x| {
        s.add_node(0, NodeKind::Rectangle, Box2::new(x, 100., 100., 80.), "")
            .unwrap()
    });
    let [a, b] = nodes.map(|id| Terminal::Node(id, Port::Floating));
    let e = s.connect(0, 0, a, b, RouteKind::Straight, "").unwrap();
    (s, nodes, e)
}

fn reopen(s: &DiagramSession) -> DiagramSession {
    DiagramSession::from_drawio(write_drawio(s).unwrap().as_bytes()).unwrap()
}

fn place(along: f32, away: f32) -> Place {
    Place {
        along,
        away,
        offset: (0., 0.),
    }
}

/// Every label with its place, the connector's own first.
fn labels(s: &DiagramSession, edge: usize) -> Vec<(String, Place)> {
    let e = &s.pages()[0].edges[edge];
    std::iter::once(None)
        .chain(e.labels.iter().map(|l| Some(l.id)))
        .map(|l| {
            (
                e.label_text(l).unwrap().to_owned(),
                e.label_place(l).unwrap(),
            )
        })
        .collect()
}

#[test]
fn several_labels_survive_a_file_and_undo() {
    let (mut s, _, e) = pair();
    assert_eq!(s.add_label(0, e, place(0., 0.), "own").unwrap(), None);
    let near = s.add_label(0, e, place(-0.8, 12.), "1").unwrap();
    let far = s.add_label(0, e, place(0.8, -12.), "عدة").unwrap();
    assert!(near.is_some() && far.is_some() && near != far);
    let want = labels(&s, 0);
    assert_eq!(want.len(), 3);
    assert_eq!(labels(&reopen(&s), 0), want);
    s.undo();
    assert_eq!(labels(&s, 0), want[..2]);
    s.redo();
    s.remove_label(0, e, near).unwrap();
    assert_eq!(labels(&s, 0), [want[0].clone(), want[2].clone()]);
    assert!(s.add_label(0, e, place(0., 0.), "  ").is_err());
    assert!(s.move_label(0, e, near, place(0., 0.)).is_err());
}

#[test]
fn a_label_stays_at_its_part_of_a_new_route() {
    let (mut s, [_, b], e) = pair();
    s.add_label(0, e, place(-0.8, 0.), "start").unwrap();
    let before = s.pages()[0].label_point(e, place(-0.8, 0.)).unwrap();
    s.move_selection(0, &[b], 0., 400.).unwrap();
    s.restyle(0, &[e], &[Restyle::Route(RouteKind::RightAngled)])
        .unwrap();
    assert_eq!(labels(&s, 0)[0].1, place(-0.8, 0.));
    let after = s.pages()[0].label_point(e, place(-0.8, 0.)).unwrap();
    assert!((after.0 - before.0).hypot(after.1 - before.1) < 80.);
}

#[test]
fn a_dragged_label_is_drawn_where_it_was_dropped() {
    let (mut s, _, e) = pair();
    s.add_label(0, e, Place::default(), "Yes").unwrap();
    for p in [(260., 140.), (300., 100.), (420., 190.), (80., 300.)] {
        let at = s.pages()[0].place_at(e, p, 0.).unwrap();
        s.move_label(0, e, None, at).unwrap();
        let page = &s.pages()[0];
        let (x, y) = page.label_point(e, at).unwrap();
        assert!((x - p.0).hypot(y - p.1) < 1.5, "{p:?} became {x}, {y}");
        let (x, y) = page.label_spots()[0].bounds.center();
        assert!((x - p.0).hypot(y - p.1) < 1.5, "{p:?} is drawn at {x}, {y}");
    }
    // Close to the middle of the line, it is the middle again.
    let at = s.pages()[0].place_at(e, (353., 144.), 8.).unwrap();
    assert!(at.is_middle());
}

#[test]
fn reversing_and_copying_keep_labels_in_place() {
    let (mut s, nodes, e) = pair();
    s.add_label(0, e, place(0., 0.), "own").unwrap();
    s.add_label(0, e, place(-0.5, 15.), "near A").unwrap();
    let at = |s: &DiagramSession, edge: usize| {
        let page = &s.pages()[0];
        let e = &page.edges[edge];
        let place = e.labels[0].place;
        page.label_point(e.id, place).unwrap()
    };
    let before = at(&s, 0);
    s.reverse_edges(0, &[e]).unwrap();
    let after = at(&s, 0);
    assert!((before.0 - after.0).hypot(before.1 - after.1) < 0.5);
    s.duplicate_selection(0, 0, &nodes, None, (0., 300.))
        .unwrap();
    assert_eq!(s.pages()[0].edges.len(), 2);
    assert_eq!(labels(&s, 0), labels(&s, 1));
    let copy = at(&s, 1);
    assert!((copy.0 - after.0).abs() < 0.5 && (copy.1 - after.1 - 300.).abs() < 0.5);
}

const FILE: &str = r##"<mxfile><diagram id="p" name="Page"><mxGraphModel dx="800" dy="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="A" style="rounded=0;html=1;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="80" height="40" as="geometry"/></mxCell><mxCell id="b" value="B" style="rounded=0;html=1;" vertex="1" parent="1"><mxGeometry x="400" y="40" width="80" height="40" as="geometry"/></mxCell><mxCell id="e" style="endArrow=ERmany;startArrow=ERone;html=1;custom=1;" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"/></mxCell><mxCell id="l1" value="&lt;b&gt;many&lt;/b&gt;" style="edgeLabel;html=1;align=center;verticalAlign=middle;resizable=0;points=[];" vertex="1" connectable="0" parent="e"><mxGeometry x="0.5" y="-10" relative="1" as="geometry"><mxPoint x="3" y="4" as="offset"/></mxGeometry></mxCell><mxCell id="l2" value="one" style="edgeLabel;html=1;note=kept;" vertex="1" connectable="0" parent="e"><mxGeometry x="-0.5" relative="1" as="geometry"><mxPoint as="offset"/></mxGeometry></mxCell></root></mxGraphModel></diagram></mxfile>"##;

/// The cell with this id, from its first letter to its last.
fn cell<'a>(xml: &'a str, id: &str) -> &'a str {
    let start = xml.find(&format!("<mxCell id=\"{id}\"")).unwrap();
    let end = xml[start..].find("</mxCell>").unwrap();
    &xml[start..start + end + 9]
}

#[test]
fn labels_of_another_app_are_written_back_as_they_were() {
    let mut s = DiagramSession::from_drawio(FILE.as_bytes()).unwrap();
    let untouched = write_drawio(&s).unwrap();
    for id in ["a", "b", "e", "l1", "l2"] {
        assert_eq!(cell(&untouched, id), cell(FILE, id));
    }
    let edge = s.pages()[0].edges[0].clone();
    assert_eq!(edge.labels.len(), 2);
    let place = edge.labels[0].place;
    assert_eq!(
        (place.along, place.away, place.offset),
        (0.5, -10., (3., 4.))
    );

    // Moving one leaves the other, and the look of the moved one, alone.
    let (e, many) = (edge.id, edge.labels[0].id);
    s.move_label(
        0,
        e,
        Some(many),
        Place {
            along: 0.2,
            ..place
        },
    )
    .unwrap();
    let saved = write_drawio(&s).unwrap();
    assert_eq!(cell(&saved, "l2"), cell(FILE, "l2"));
    assert_eq!(cell(&saved, "a"), cell(FILE, "a"));
    assert!(saved.contains("&lt;b&gt;many&lt;/b&gt;"));
    assert_eq!(labels(&reopen(&s), 0), labels(&s, 0));
}

#[test]
fn further_labels_can_be_read_in_a_picture_for_a_dark_page() {
    use rosoom_core::{
        picture::{Background, PictureOptions},
        write::write_svg_with_options,
    };
    // One label names its colour, the other does not.
    let file = FILE.replace("note=kept;", "note=kept;fontColor=#102030;");
    let s = DiagramSession::from_drawio(file.as_bytes()).unwrap();
    let ink = |target, word: &str| {
        let svg = write_svg_with_options(&s, 0, PictureOptions { target }).unwrap();
        // The first one is the title of the label, for screen readers.
        let end = svg.rfind(&format!(">{word}<")).unwrap();
        let text = &svg[svg[..end].rfind("<text").unwrap()..end];
        let (_, fill) = text.split_once("fill=\"#").unwrap();
        u32::from_str_radix(&fill[..6], 16).unwrap()
    };
    for word in ["many", "one"] {
        let [_, r, g, b] = ink(Background::Dark, word).to_be_bytes();
        let bright = (u32::from(r) + 3 * u32::from(g) + u32::from(b)) / 5;
        assert!(bright > 85, "{word}: {r} {g} {b}");
    }
    assert_eq!(ink(Background::White, "one"), 0x102030);
}

#[test]
fn one_change_for_many_connectors_is_one_step() {
    let (mut s, [a, b], e) = pair();
    let [a, b] = [a, b].map(|id| Terminal::Node(id, Port::Floating));
    let f = s.connect(0, 0, b, a, RouteKind::Curved, "").unwrap();
    let before = s.pages()[0].edges.clone();
    let changes = [
        Restyle::Width(3.),
        Restyle::Opacity(0.5),
        Restyle::Dash(vec![3., 6.]),
        Restyle::Head {
            start: true,
            kind: Some((Arrow::ErMany, false)),
        },
        Restyle::Head {
            start: false,
            kind: Some((Arrow::Diamond, false)),
        },
        Restyle::HeadSize {
            start: false,
            size: Some(12.),
        },
    ];
    assert!(s.restyle(0, &[e, f], &changes).unwrap());
    assert!(!s.restyle(0, &[e, f], &changes).unwrap(), "nothing new");
    for doc in [&s, &reopen(&s)] {
        for e in &doc.pages()[0].edges {
            let k = &e.stroke;
            assert_eq!((k.width, k.color[3], &k.dash[..]), (3., 128, &[3., 6.][..]));
            assert_eq!((k.start_kind, k.end_kind), (Arrow::ErMany, Arrow::Diamond));
            assert!(!k.end_fill && k.end_size == Some(12.));
        }
    }
    s.undo();
    assert_eq!(s.pages()[0].edges, before);
    for bad in [
        Restyle::Width(-1.),
        Restyle::Width(f32::NAN),
        Restyle::Opacity(1.1),
        Restyle::Dash(vec![0.; 2]),
    ] {
        assert!(s.restyle(0, &[e, f], &[bad]).is_err());
    }
    assert_eq!(s.pages()[0].edges, before);
}

#[test]
fn every_arrowhead_survives_a_file() {
    use Arrow::{Box as Square, *};
    let (mut s, _, e) = pair();
    for kind in [
        Triangle,
        Open,
        Diamond,
        Oval,
        Classic,
        ClassicThin,
        BlockThin,
        OpenThin,
        Async,
        OpenAsync,
        DiamondThin,
        DoubleBlock,
        ErOne,
        ErMandOne,
        ErMany,
        ErOneToMany,
        ErZeroToOne,
        ErZeroToMany,
        Cross,
        Dash,
        CirclePlus,
        HalfCircle,
        Square,
        BaseDash,
        Circle,
    ] {
        for start in [true, false] {
            let head = Restyle::Head {
                start,
                kind: Some((kind, true)),
            };
            s.restyle(0, &[e], &[head]).unwrap();
        }
        let opened = reopen(&s);
        let stroke = &opened.pages()[0].edges[0].stroke;
        assert_eq!((stroke.start_kind, stroke.end_kind), (kind, kind));
    }
}

#[test]
fn the_next_connector_takes_over_the_look() {
    let (mut s, [a, b], e) = pair();
    s.restyle(
        0,
        &[e],
        &[Restyle::Width(5.), Restyle::Color([9, 8, 7, 255])],
    )
    .unwrap();
    let look = s.pages()[0].edges[0].look();
    s.draw_like(Some(look));
    let [a, b] = [a, b].map(|id| Terminal::Node(id, Port::Floating));
    let draft = s.draft(0, 0, b, a, RouteKind::Straight).unwrap();
    s.connect(0, 0, b, a, RouteKind::Straight, "").unwrap();
    let new = &s.pages()[0].edges[1];
    assert_eq!((new.stroke.width, new.stroke.color), (5., [9, 8, 7, 255]));
    assert_eq!(draft.stroke, new.stroke, "what is shown is what is drawn");
}

#[test]
fn an_opacity_from_a_file_can_be_changed() {
    let look = "endArrow=ERmany;startArrow=ERone;html=1;custom=1;";
    for (label, text) in [
        ("", None),
        ("fontColor=#203040;textOpacity=50;", Some("textOpacity=50")),
    ] {
        let file = FILE.replace(look, &format!("{look}opacity=50;strokeOpacity=40;{label}"));
        for (part, key) in [(1., None), (0.8, Some("strokeOpacity=80"))] {
            let mut s = DiagramSession::from_drawio(file.as_bytes()).unwrap();
            let e = s.pages()[0].edges[0].id;
            assert_eq!(s.pages()[0].edges[0].stroke.color[3], 51);
            s.restyle(0, &[e], &[Restyle::Opacity(part)]).unwrap();
            let saved = write_drawio(&s).unwrap();
            let line = cell(&saved, "e");
            // draw.io multiplies the two, so the old one has to go.
            assert!(!line.contains(";opacity="), "{line}");
            assert!(key.is_none_or(|k| line.contains(k)), "{line}");
            assert!(text.is_none_or(|t| line.contains(t)), "{line}");
            let color = reopen(&s).pages()[0].edges[0].stroke.color;
            assert_eq!(color[3], (part * 255.) as u8);
        }
    }
}

#[test]
fn labels_on_a_curve_are_where_draw_io_puts_them() {
    // Two points shape an automatic curve. draw.io measures along the legs
    // between them.
    let (mut s, [_, b], e) = pair();
    s.move_node(0, b, 0., 200.).unwrap();
    s.restyle(0, &[e], &[Restyle::Route(RouteKind::Curved)])
        .unwrap();
    s.add_label(0, e, place(-0.5, 0.), "start").unwrap();
    let xml = write_drawio(&s).unwrap();
    let edge = &xml[xml.find("edge=\"1\"").unwrap()..];
    let points: Vec<(f32, f32)> = edge
        .split("<mxPoint x=\"")
        .skip(1)
        .take(2)
        .map(|p| {
            let mut numbers = p.split('"');
            let x = numbers.next().unwrap().parse().unwrap();
            (x, numbers.nth(1).unwrap().parse().unwrap())
        })
        .collect();
    let route = s.pages()[0].route(e).unwrap().points;
    let mut line = vec![route[0]];
    line.extend(points);
    line.push(route[route.len() - 1]);
    let length = |w: &[(f32, f32)]| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
    let mut left = line.windows(2).map(length).sum::<f32>() / 4.;
    let leg = line
        .windows(2)
        .find(|w| {
            let inside = left <= length(w);
            if !inside {
                left -= length(w);
            }
            inside
        })
        .unwrap();
    let part = left / length(leg);
    let want = (
        leg[0].0 + (leg[1].0 - leg[0].0) * part,
        leg[0].1 + (leg[1].1 - leg[0].1) * part,
    );
    let at = s.pages()[0].label_point(e, place(-0.5, 0.)).unwrap();
    assert!(
        (at.0 - want.0).hypot(at.1 - want.1) < 0.5,
        "{at:?}, not {want:?}"
    );
    // Dropped beside the curve or on it, a label stays there.
    let on = route[route.len() / 4];
    for (p, snap) in [((on.0 + 30., on.1 - 40.), 0.), ((on.0 + 2., on.1), 6.)] {
        let place = s.pages()[0].place_at(e, p, snap).unwrap();
        let at = s.pages()[0].label_point(e, place).unwrap();
        assert!((at.0 - p.0).hypot(at.1 - p.1) < 3., "{p:?} became {at:?}");
    }
}

#[test]
fn a_colour_does_not_look_for_a_new_route() {
    let (mut s, _, e) = pair();
    s.restyle(0, &[e], &[Restyle::Route(RouteKind::RightAngled)])
        .unwrap();
    let before = s.pages()[0].edges[0].waypoints.clone();
    s.restyle(0, &[e], &[Restyle::Color([200, 30, 30, 255])])
        .unwrap();
    assert_eq!(s.pages()[0].edges[0].waypoints, before);
    assert!(s.pages()[0].edges[0].finds_its_way());
}
