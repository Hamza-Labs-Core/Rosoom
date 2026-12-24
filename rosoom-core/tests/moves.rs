// SPDX-License-Identifier: MPL-2.0
//! Many shapes that move at once: each ends up where it should, in the container
//! below it, and its connectors go along.
use rosoom_core::{
    Box2,
    edit::{DiagramNode, DiagramPage, DiagramSession},
    write::write_drawio,
};
use std::collections::{HashMap, HashSet};

/// Containers of three sizes that lie over each other, one of them folded and one
/// hidden, and shapes with connectors between them.
fn file() -> String {
    let mut xml =
        String::from(r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>"#);
    let mut cell = |id: String, parent: &str, style: &str, more: &str, b: [i32; 4]| {
        let [x, y, w, h] = b;
        xml.push_str(&format!(
            r#"<mxCell id="{id}" value="{id}" style="{style}" vertex="1" parent="{parent}" {more}><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
        ));
    };
    for i in 0..6 {
        let more = ["", "", "", r#"visible="0""#, r#"collapsed="1""#, ""][i as usize];
        let size = 500 - 60 * i;
        let place = [300 * (i % 3), 250 * (i / 3), size, size - 40];
        cell(format!("h{i}"), "1", "swimlane;", more, place);
    }
    for i in 0..120 {
        let place = [i % 12 * 85, i / 12 * 65, 50, 30];
        cell(format!("v{i}"), "1", "rounded=1;", "", place);
    }
    // These two are in a container that moves itself.
    cell("in0".into(), "h2", "rounded=1;", "", [20, 40, 50, 30]);
    cell("in1".into(), "h2", "rounded=1;", "", [120, 90, 50, 30]);
    for i in 1..120 {
        let bend = r#"<Array as="points"><mxPoint x="7" y="9"/></Array>"#;
        let bend = if i % 3 == 0 { bend } else { "" };
        xml.push_str(&format!(
            r#"<mxCell id="e{i}" style="html=0;" edge="1" parent="1" source="v{}" target="v{i}"><mxGeometry relative="1" as="geometry">{bend}</mxGeometry></mxCell>"#,
            i - 1
        ));
    }
    xml + "</root></mxGraphModel>"
}

fn find<'a>(p: &'a DiagramPage, id: u64) -> &'a DiagramNode {
    p.nodes.iter().find(|n| n.id == id).unwrap()
}

/// The smallest container under the middle of a shape, worked out on its own for
/// this one shape, as it was before moves got faster.
fn under(p: &DiagramPage, b: Box2, moving: &HashSet<u64>) -> Option<u64> {
    let (x, y) = b.center();
    let open = |n: &&DiagramNode| {
        n.label.starts_with('h') && !n.state.hidden && n.state.fold.is_none_or(|f| !f.folded)
    };
    p.nodes
        .iter()
        .filter(open)
        .filter(|n| !moving.contains(&n.id))
        .filter(|n| n.bounds.contains(x, y) && !(n.bounds.w <= b.w && n.bounds.h <= b.h))
        .min_by(|a, b| (a.bounds.w * a.bounds.h).total_cmp(&(b.bounds.w * b.bounds.h)))
        .map(|n| n.id)
}

#[test]
fn every_moved_shape_line_and_container_ends_up_in_its_place() {
    for (dx, dy) in [(40., 30.), (-90., 110.), (310., -20.)] {
        let mut s = DiagramSession::from_drawio(file().as_bytes()).unwrap();
        let before = s.pages()[0].clone();
        let chosen = |n: &&DiagramNode| {
            let number = n
                .label
                .strip_prefix('v')
                .and_then(|v| v.parse::<u32>().ok());
            n.label == "h2" || number.is_some_and(|i| i % 4 != 0)
        };
        let ids: Vec<u64> = before.nodes.iter().filter(chosen).map(|n| n.id).collect();
        assert_eq!(ids.len(), 91);
        let mut moving: HashSet<u64> = ids.iter().copied().collect();
        let inside = before.nodes.iter().filter(|n| n.label.starts_with("in"));
        moving.extend(inside.map(|n| n.id));

        s.move_selection(0, &ids, dx, dy).unwrap();
        let after = &s.pages()[0];
        assert_eq!(after.nodes.len(), before.nodes.len());
        let mut joined = HashMap::new();
        for old in &before.nodes {
            let new = find(after, old.id);
            if !moving.contains(&old.id) {
                assert_eq!((new.bounds, new.group_id), (old.bounds, old.group_id));
                continue;
            }
            let b = Box2::new(
                old.bounds.x + dx,
                old.bounds.y + dy,
                old.bounds.w,
                old.bounds.h,
            );
            assert_eq!(new.bounds, b, "{}", old.label);
            let parent = match old.label.starts_with("in") {
                true => old.group_id,
                false => under(&before, b, &moving),
            };
            assert_eq!(new.group_id, parent, "{}", old.label);
            *joined.entry(parent).or_insert(0) += 1;
        }
        assert!(joined.len() > 2, "into several containers: {joined:?}");
        for (old, new) in before.edges.iter().zip(&after.edges) {
            assert_eq!(
                (old.id, old.from_node, old.to_node),
                (new.id, new.from_node, new.to_node)
            );
            let ends = [old.from_node, old.to_node].map(|t| t.unwrap().0);
            // Bends go along when both ends do.
            let by = match ends.iter().all(|id| moving.contains(id)) {
                true => (dx, dy),
                false => (0., 0.),
            };
            let bends: Vec<_> = old
                .waypoints
                .iter()
                .map(|p| (p.0 + by.0, p.1 + by.1))
                .collect();
            assert_eq!(new.waypoints, bends);
        }
        let again = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
        for n in &again.pages()[0].nodes {
            let same = after.nodes.iter().find(|o| o.label == n.label).unwrap();
            assert_eq!(n.bounds, same.bounds);
        }
        assert!(s.undo());
        assert_eq!(s.pages()[0], before);
    }
}
