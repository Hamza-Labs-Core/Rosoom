//! Sequence diagrams look as they do in draw.io: lifelines have a head and a
//! dashed line below it, and messages are level.
use rosoom_core::{Box2, Item, Page, edit::DiagramSession, write::write_drawio};

const LIFELINE: &str = "shape=umlLifeline;perimeter=lifelinePerimeter;whiteSpace=wrap;html=1;container=1;collapsible=0;recursiveResize=0;outlineConnect=0;rounded=1;";
const BAR: &str = "html=1;points=[];perimeter=orthogonalPerimeter;";
const LEVEL: &str = "html=1;verticalAlign=bottom;endArrow=block;";

fn vertex(id: &str, parent: &str, style: &str, value: &str, b: [f32; 4]) -> String {
    let [x, y, w, h] = b;
    format!(
        r#"<mxCell id="{id}" value="{value}" style="{style}" vertex="1" parent="{parent}"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
    )
}

fn message(style: &str, ends: (&str, &str), bends: &[(f32, f32)]) -> String {
    let mut points = String::new();
    for (x, y) in bends {
        points += &format!(r#"<mxPoint x="{x}" y="{y}"/>"#);
    }
    if !points.is_empty() {
        points = format!(r#"<Array as="points">{points}</Array>"#);
    }
    format!(
        r#"<mxCell id="m" value="" style="{style}" edge="1" parent="1" source="{}" target="{}"><mxGeometry relative="1" as="geometry">{points}</mxGeometry></mxCell>"#,
        ends.0, ends.1
    )
}

/// Two lifelines at 50 and 250, each with a bar on its line, and a third bar
/// on the first one.
fn file(message: &str) -> String {
    let cells = [
        vertex("a", "1", LIFELINE, ":Shop", [50., 40., 100., 400.]),
        vertex("b", "1", LIFELINE, ":Bank", [250., 40., 100., 400.]),
        vertex("p", "a", BAR, "", [45., 100., 10., 230.]),
        vertex("q", "b", BAR, "", [45., 120., 10., 100.]),
        vertex("r", "a", BAR, "", [50., 200., 10., 60.]),
    ]
    .concat();
    format!(
        r#"<mxGraphModel pageWidth="640" pageHeight="480"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}{message}</root></mxGraphModel>"#
    )
}

/// The same file in the editor and in the viewer.
fn pages(xml: &str) -> [(&'static str, Page); 2] {
    let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    [
        ("editor", session.pages()[0].lower().unwrap()),
        (
            "viewer",
            rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0),
        ),
    ]
}

fn line(page: &Page) -> Vec<(f32, f32)> {
    let mut lines = page.items.iter().filter_map(|i| match i {
        Item::Connector { points, .. } => Some(points.clone()),
        _ => None,
    });
    let line = lines.next().expect("a line");
    assert!(lines.next().is_none(), "one line");
    line
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.1
}

#[test]
fn messages_between_bars_are_level() {
    let elbow = format!("{LEVEL}edgeStyle=elbowEdgeStyle;elbow=vertical;");
    let sequence = format!("{LEVEL}edgeStyle=sequenceEdgeStyle;curved=0;rounded=0;");
    let corner = "entryX=0;entryY=0;";
    // The bars are at 95 to 105 and 295 to 305. The second starts at 160.
    for (style, bends, y) in [
        (format!("{LEVEL}{corner}"), &[][..], 160.),
        (format!("{elbow}{corner}"), &[], 160.),
        (format!("{sequence}{corner}"), &[], 160.),
        // The shared leg is where the first bend is; the others say nothing.
        (elbow.clone(), &[(200., 200.)], 200.),
        (elbow.clone(), &[(180., 210.), (230., 210.)], 210.),
        (sequence.clone(), &[(200., 230.)], 230.),
        // Out of reach of the second bar, it stays on the bar.
        (sequence.clone(), &[(200., 330.)], 260.),
        // Half way between both middles, at 255 and 210.
        (sequence.clone(), &[], 232.5),
        // From one middle to the other, level at the one of the start.
        (LEVEL.into(), &[], 255.),
    ] {
        for (name, page) in pages(&file(&message(&style, ("p", "q"), bends))) {
            let line = line(&page);
            let told = format!("{style} {bends:?} in the {name}: {line:?}");
            assert!(line.iter().all(|p| close(p.1, y)), "{told}");
            let (first, last) = (line[0], line[line.len() - 1]);
            assert!(close(first.0, 105.) && close(last.0, 295.), "{told}");
        }
    }
}

#[test]
fn messages_between_lifelines_meet_the_dashed_line() {
    for (style, bends, y) in [
        ("edgeStyle=sequenceEdgeStyle;", &[(200., 300.)][..], 300.),
        (
            "edgeStyle=elbowEdgeStyle;elbow=vertical;",
            &[(200., 300.)],
            300.,
        ),
        // Never at the head, which ends at 80.
        ("edgeStyle=sequenceEdgeStyle;", &[(200., 50.)], 80.),
        ("exitX=0.5;exitY=0.5;exitPerimeter=0;", &[], 240.),
    ] {
        let style = format!("{LEVEL}{style}");
        for (name, page) in pages(&file(&message(&style, ("a", "b"), bends))) {
            let line = line(&page);
            let told = format!("{style} in the {name}: {line:?}");
            assert!(line.iter().all(|p| close(p.1, y)), "{told}");
            let (first, last) = (line[0], line[line.len() - 1]);
            assert!(close(first.0, 100.) && close(last.0, 300.), "{told}");
        }
    }
}

#[test]
fn a_message_to_the_same_lifeline_is_a_loop_at_its_side() {
    let style = format!("{LEVEL}edgeStyle=sequenceEdgeStyle;rounded=0;");
    for (bends, want) in [
        // The first bar reaches from 140 to 370, the third from 240 to 300.
        (&[][..], [(135., 255.), (135., 285.)]),
        (&[(160., 250.), (160., 290.)], [(160., 250.), (160., 290.)]),
    ] {
        for (name, page) in pages(&file(&message(&style, ("p", "r"), bends))) {
            let line = line(&page);
            let told = format!("{bends:?} in the {name}: {line:?}");
            assert_eq!(line.len(), 4, "{told}");
            for (at, want) in line[1..3].iter().zip(want) {
                assert!(close(at.0, want.0) && close(at.1, want.1), "{told}");
            }
            // Out of the right side of one and into the right side of the other.
            assert!(
                close(line[0].0, 105.) && close(line[0].1, want[0].1),
                "{told}"
            );
            assert!(
                close(line[3].0, 110.) && close(line[3].1, want[1].1),
                "{told}"
            );
        }
    }
}

#[test]
fn a_message_stays_level_when_its_bar_moves() {
    for style in [
        "edgeStyle=elbowEdgeStyle;elbow=vertical;entryX=0;entryY=0;",
        "edgeStyle=sequenceEdgeStyle;",
        "entryX=0;entryY=0;",
    ] {
        let xml = file(&message(&format!("{LEVEL}{style}"), ("p", "q"), &[]));
        let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let bar = s.pages()[0]
            .nodes
            .iter()
            .find(|n| n.bounds.x == 295.)
            .map(|n| (n.id, n.bounds))
            .unwrap();
        let to = Box2::new(bar.1.x + 60., bar.1.y + 35., bar.1.w, bar.1.h);
        s.resize_node(0, bar.0, to).unwrap();
        let line = line(&s.pages()[0].lower().unwrap());
        assert!(
            line.iter().all(|p| close(p.1, line[0].1)),
            "{style} {line:?}"
        );
        assert!(close(line[line.len() - 1].0, 355.), "{style} {line:?}");
        // Saved and opened again, it is the same line.
        let again = write_drawio(&s).unwrap();
        for (name, page) in pages(&again) {
            assert_eq!(self::line(&page), line, "{style} in the {name}");
        }
    }
}

#[test]
fn a_message_bent_by_hand_keeps_its_shape_while_it_is_dragged() {
    let style = format!("{LEVEL}edgeStyle=sequenceEdgeStyle;");
    let shape = [(160., 170.), (240., 210.)];
    for more in [&[][..], &[(260., 230.)]] {
        let bends = [&shape[..], more].concat();
        let xml = file(&message(&style, ("p", "q"), &bends));
        let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let id = s.pages()[0].edges[0].id;
        let (grip, at) = s.pages()[0].grips(id)[0];
        let to = (at.0 + 10., at.1 + 15.);
        assert!(s.bend(0, id, grip, to, 0., false).unwrap());
        let moved = line(&s.pages()[0].lower().unwrap());
        // Two bends share one handle and move together. Of more bends each has
        // its own, and the others stay where they were put.
        let together = bends.len() == 2;
        assert_eq!(at, if together { (200., 190.) } else { bends[0] });
        let wanted: Vec<_> = bends
            .iter()
            .enumerate()
            .map(|(i, p)| match together || i == 0 {
                true => (p.0 + 10., p.1 + 15.),
                false => *p,
            })
            .collect();
        assert_eq!(moved[1..moved.len() - 1], wanted[..]);
        let file = write_drawio(&s).unwrap();
        let again = DiagramSession::from_drawio(file.as_bytes()).unwrap();
        assert_eq!(line(&again.pages()[0].lower().unwrap()), moved);
    }
}

#[test]
fn a_message_can_be_dragged_up_and_down() {
    let style = format!("{LEVEL}edgeStyle=sequenceEdgeStyle;");
    let open = |style: &str, ends| {
        let xml = file(&message(style, ends, &[]));
        let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let id = s.pages()[0].edges[0].id;
        (s, id)
    };
    let (mut s, id) = open(&style, ("p", "q"));
    let grips = s.pages()[0].grips(id);
    assert_eq!(grips.len(), 1, "{grips:?}");
    assert!(s.bend(0, id, grips[0].0, (200., 190.), 0., false).unwrap());
    let moved = line(&s.pages()[0].lower().unwrap());
    assert!(moved.iter().all(|p| close(p.1, 190.)), "{moved:?}");
    // The loop of a message to itself keeps its two heights.
    let (mut s, id) = open(&style, ("p", "r"));
    let grip = s.pages()[0].grips(id)[0].0;
    assert!(s.bend(0, id, grip, (170., 200.), 0., false).unwrap());
    let moved = line(&s.pages()[0].lower().unwrap());
    assert_eq!(moved[1..3], [(170., 255.), (170., 285.)]);
    // A fixed end holds the message, so there is nothing to drag.
    let (s, id) = open(&format!("{style}entryX=0;entryY=0;"), ("p", "q"));
    assert!(s.pages()[0].grips(id).is_empty());
}

#[test]
fn a_lifeline_has_a_head_and_a_dashed_line() {
    let plain = message(LEVEL, ("p", "q"), &[]);
    for (name, page) in pages(&file(&plain)) {
        let shapes: Vec<_> = page
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Shape(s) => Some((s.path.bounds(), s)),
                _ => None,
            })
            .collect();
        let head = shapes
            .iter()
            .find(|(r, _)| close(r.left(), 50.) && close(r.width(), 100.))
            .expect("a head");
        assert!(
            close(head.0.top(), 40.) && close(head.0.height(), 40.),
            "{name}"
        );
        assert!(head.1.stroke.as_ref().unwrap().dash.is_empty(), "{name}");
        let below = shapes
            .iter()
            .find(|(r, _)| close(r.left(), 100.) && r.width() == 0.)
            .expect("a line");
        assert!(
            close(below.0.top(), 80.) && close(below.0.bottom(), 440.),
            "{name}"
        );
        assert_eq!(below.1.stroke.as_ref().unwrap().dash, [3., 3.], "{name}");
        let label = page.items.iter().find_map(|i| match i {
            Item::Text(t) if t.text == ":Shop" => Some(t.bounds.center().1),
            _ => None,
        });
        assert!(close(label.unwrap(), 60.), "{name}: {label:?}");
        assert!(
            !page
                .items
                .iter()
                .any(|i| matches!(i, Item::Text(t) if t.text == "umlLifeline")),
            "{name}"
        );
    }
}

#[test]
fn an_untouched_sequence_diagram_is_written_back_exactly() {
    let style = format!("{LEVEL}edgeStyle=elbowEdgeStyle;elbow=vertical;entryX=0;entryY=0;");
    let bends = [(180., 210.), (230., 210.)];
    for style in [
        style,
        format!("{LEVEL}edgeStyle=sequenceEdgeStyle;curved=0;"),
    ] {
        let line = message(&style, ("p", "q"), &bends);
        let s = DiagramSession::from_drawio(file(&line).as_bytes()).unwrap();
        let again = write_drawio(&s).unwrap();
        assert!(again.contains(&line), "{again}");
        assert!(again.contains(LIFELINE) && again.contains(BAR), "{again}");
    }
}
