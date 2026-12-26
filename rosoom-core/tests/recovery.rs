// SPDX-License-Identifier: MPL-2.0
//! A copy of unsaved work is written even when a save would refuse, and gives back all that
//! the editor held.
use rosoom_core::{
    Box2,
    edit::{DiagramSession, NodeKind},
    recovery,
    write::write_drawio,
};

const FILE: &str = r#"<mxfile host="app" agent="somebody"><diagram id="d" name="Plan"><mxGraphModel grid="1" gridSize="10"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="&lt;b&gt;First&lt;/b&gt;" style="html=1;unknown=7;" vertex="1" parent="1"><mxGeometry x="10" y="10" width="90" height="40" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#;

fn open(xml: &str) -> DiagramSession {
    DiagramSession::from_drawio(xml.as_bytes()).unwrap()
}

fn shape(session: &mut DiagramSession, page: usize, at: usize, label: &str) {
    let bounds = Box2::new((at % 70 * 10) as f32, (at / 70 * 8) as f32, 8., 6.);
    session
        .add_node(page, NodeKind::Rectangle, bounds, label)
        .unwrap();
}

#[test]
fn a_copy_is_what_a_save_would_write() {
    let mut session = open(FILE);
    shape(&mut session, 0, 3, "Not saved yet");
    let copy = recovery::write(&session.without_history()).unwrap();
    assert_eq!(copy.lost().count(), 0);
    assert_eq!(
        String::from_utf8(copy.bytes).unwrap(),
        write_drawio(&session).unwrap()
    );
}

#[test]
fn nothing_to_undo_goes_along_and_nothing_else_is_missing() {
    let mut session = open(FILE);
    shape(&mut session, 0, 3, "New");
    let copy = session.without_history();
    assert!(session.can_undo() && !copy.can_undo());
    assert!(copy.is_dirty() && copy.revision() == session.revision());
    assert_eq!(copy.pages(), session.pages());
}

/// Every edit stays within the limits of its page, and the whole does not within those of a
/// file.
#[test]
fn a_diagram_that_is_too_large_to_save_still_has_a_copy() {
    let cell = |at: usize| {
        let (x, y) = (at % 70 * 10, at / 70 * 8);
        format!(
            r#"<mxCell id="s{at}" value="Recovery test shape label" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="8" height="6" as="geometry"/></mxCell>"#
        )
    };
    // 40,000 rectangles and a million label bytes exceed the cumulative
    // scene allowance even when the individual pages are compressed.
    let cells: String = (0..10_000).map(cell).collect();
    let full = open(&format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"#
    ));
    let mut session = open(FILE);
    for page in 0..4 {
        if page > 0 {
            session.add_page("More", 800., 600.).unwrap();
        }
        session
            .paste_page(page, 0, &full.pages()[0], 0., 0.)
            .unwrap();
    }
    assert!(write_drawio(&session).is_err(), "too many parts for a file");
    let copy = recovery::write(&session).unwrap();
    assert_eq!(copy.lost().count(), 0);
    assert!(DiagramSession::from_drawio(&copy.bytes).is_err());
    let again = recovery::open(&copy.bytes).unwrap();
    let count = |s: &DiagramSession| -> Vec<_> {
        let pages = s.pages().iter();
        pages.map(|p| (p.name.clone(), p.nodes.len())).collect()
    };
    assert_eq!(count(&again), count(&session));
    // The file that it is from is still in it.
    let text = String::from_utf8(copy.bytes).unwrap();
    assert!(text.contains("agent=\"somebody\"") && text.contains("unknown=7"));
}
