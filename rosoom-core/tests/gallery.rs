// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{Arrow, Item, edit::DiagramSession, parse, write::write_drawio};

#[test]
fn gallery_round_trip_and_clearance() -> anyhow::Result<()> {
    for template in rosoom_core::templates::BUILTINS {
        let name = template.id;
        let bytes = template.source.as_bytes();
        let s = DiagramSession::from_drawio(bytes)?;
        for ar in [false, true] {
            for dark in [false, true] {
                let fresh = template.instantiate(ar, dark)?;
                assert_eq!(fresh.pages().len(), 1);
                assert!(!fresh.can_undo());
                assert_eq!(
                    fresh.pages()[0].name,
                    s.pages()[usize::from(ar) + 2 * usize::from(dark)].name
                );
            }
        }
        let xml = write_drawio(&s)?;
        let reopened = DiagramSession::from_drawio(xml.as_bytes())?;
        assert_eq!(s.pages().len(), 4);
        assert_eq!(reopened.pages().len(), 4);
        let doc = parse(bytes)?;
        for ((page, again), view) in s.pages().iter().zip(reopened.pages()).zip(doc.pages) {
            assert_eq!((page.width, page.height), (1440., 900.));
            assert_eq!(page.nodes.len(), again.nodes.len());
            assert_eq!(page.edges.len(), again.edges.len());
            for (a, b) in page.nodes.iter().zip(&again.nodes) {
                assert_eq!(a.label, b.label);
                assert_eq!(a.html_label, b.html_label);
                assert_eq!(a.bounds, b.bounds);
                assert_eq!(a.group_id, b.group_id);
            }
            for (a, b) in page.edges.iter().zip(&again.edges) {
                assert_eq!(a.from_node, b.from_node);
                assert_eq!(a.to_node, b.to_node);
                assert_eq!(a.waypoints, b.waypoints);
                if name == "timeline" {
                    assert!(a.waypoints.is_empty(), "milestones must connect directly");
                }
            }
            if name == "database" {
                assert!(
                    again
                        .edges
                        .iter()
                        .all(|e| e.stroke.start_kind == Arrow::ErOne
                            && e.stroke.end_kind == Arrow::ErMany)
                );
            }
            if name == "sequence" {
                assert_eq!(page.edges.len(), 10);
                for (i, e) in again.edges.iter().enumerate() {
                    let reply = matches!(i + 1, 3 | 4 | 8 | 9 | 10);
                    assert!(e.stroke.end_arrow && (reply || e.stroke.end_fill));
                    assert_eq!(!e.stroke.dash.is_empty(), reply);
                    assert_eq!(
                        e.stroke.end_kind,
                        if reply { Arrow::Open } else { Arrow::Triangle }
                    );
                }
            }
            if name == "uml" {
                assert_eq!(again.edges.len(), 5);
                assert_eq!(again.edges[1].stroke.start_kind, Arrow::Diamond);
                assert!(again.edges[1].stroke.start_arrow && again.edges[1].stroke.start_fill);
                assert!(again.edges.iter().all(|e| !e.stroke.end_arrow));
            }
            let mut horizontal = Vec::new();
            let mut vertical = Vec::new();
            for item in &view.items {
                let Item::Connector { points, .. } = item else {
                    continue;
                };
                if name == "timeline" {
                    let (x, y) = points[0];
                    assert!(
                        points.iter().all(|p| p.0 == x) || points.iter().all(|p| p.1 == y),
                        "stepped timeline connector {points:?}"
                    );
                }
                for segment in points.windows(2) {
                    let [a, b] = segment else { unreachable!() };
                    assert!(a.0 == b.0 || a.1 == b.1);
                    if a.0 == b.0 {
                        vertical.push((a.0, a.1.min(b.1), a.1.max(b.1)));
                    } else {
                        horizontal.push((a.1, a.0.min(b.0), a.0.max(b.0)));
                    }
                    for node in &page.nodes {
                        // The swimlane body intentionally encloses its process.
                        if node.source_style.contains("swimlane") && node.label.is_empty() {
                            continue;
                        }
                        let r = node.bounds;
                        let overlap = a.0.min(b.0) < r.x + r.w - 0.01
                            && a.0.max(b.0) > r.x + 0.01
                            && a.1.min(b.1) < r.y + r.h - 0.01
                            && a.1.max(b.1) > r.y + 0.01;
                        assert!(
                            !overlap,
                            "{name} {} {:?} crosses {}",
                            page.name, segment, node.label
                        );
                    }
                }
            }
            for (x, top, bottom) in vertical {
                for &(y, left, right) in &horizontal {
                    assert!(
                        !(top < y && y < bottom && left < x && x < right),
                        "{name} {} crosses at {x},{y}",
                        page.name
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn new_labels_use_alexandria_and_imported_fonts_survive() -> anyhow::Result<()> {
    use rosoom_core::{
        Box2,
        edit::{NodeKind, Port},
    };
    let mut s = DiagramSession::new_blank(600., 400.)?;
    let a = s.add_node(
        0,
        NodeKind::RoundedRect,
        Box2::new(20., 50., 120., 70.),
        "Start",
    )?;
    let b = s.add_node(
        0,
        NodeKind::Rectangle,
        Box2::new(360., 50., 120., 70.),
        "End",
    )?;
    s.add_edge(0, (a, Port::East), (b, Port::West), false, "Next")?;
    let xml = write_drawio(&s)?;
    assert_eq!(xml.matches("fontFamily=Alexandria;").count(), 3);
    let imported = DiagramSession::from_drawio(xml.replace("Alexandria", "Arial").as_bytes())?;
    assert_eq!(
        write_drawio(&imported)?
            .matches("fontFamily=Arial;")
            .count(),
        3
    );
    let svg = rosoom_core::write::write_svg(&imported, 0)?;
    assert_eq!(svg.matches(r#"font-family="Arial, Carlito,"#).count(), 3);
    for item in imported.pages()[0].lower()?.items {
        if let Item::Text(label) = item {
            assert_eq!(label.font, "Arial");
        }
    }
    Ok(())
}

#[test]
fn tables_move_with_rows_and_attached_relationships() -> anyhow::Result<()> {
    let db = rosoom_core::templates::BUILTINS
        .iter()
        .find(|t| t.id == "database")
        .unwrap();
    for ar in [false, true] {
        let mut s = db.instantiate(ar, false)?;
        let original = s.pages()[0].clone();
        let edge = &original.edges[0];
        let id = edge.from_node.unwrap().0;
        let start = s.resolve_edge_points(0, edge.id).unwrap();
        assert_eq!(
            original
                .nodes
                .iter()
                .filter(|n| n.group_id == Some(id))
                .count(),
            5
        );
        s.move_node(0, id, 20., 30.)?;
        let saved = write_drawio(&s)?;
        let reopened = DiagramSession::from_drawio(saved.as_bytes())?;
        let moved = reopened.resolve_edge_points(0, edge.id).unwrap();
        assert_eq!(moved[0], (start[0].0 + 20., start[0].1 + 30.));
        assert_eq!(moved.last(), start.last());
        for (old, new) in original.nodes.iter().zip(&reopened.pages()[0].nodes) {
            let mut expected = old.bounds;
            if old.id == id || old.group_id == Some(id) {
                expected.x += 20.;
                expected.y += 30.;
            }
            assert_eq!(new.bounds, expected);
            assert_eq!(new.group_id, old.group_id);
        }
        assert!(s.undo());
        assert_eq!(s.pages()[0].nodes, original.nodes);
        s.auto_layout(0, rosoom_core::layout::Layout::RightToLeft)?;
        let origin = |nodes: &[rosoom_core::edit::DiagramNode]| {
            nodes.iter().find(|n| n.id == id).unwrap().bounds
        };
        let before = origin(&original.nodes);
        let after = origin(&s.pages()[0].nodes);
        for (old, new) in original
            .nodes
            .iter()
            .zip(&s.pages()[0].nodes)
            .filter(|(n, _)| n.group_id == Some(id))
        {
            assert_eq!(
                (old.bounds.x - before.x, old.bounds.y - before.y),
                (new.bounds.x - after.x, new.bounds.y - after.y)
            );
        }
        s.delete_node(0, id)?;
        assert!(!s.pages()[0].nodes.iter().any(|n| n.group_id == Some(id)));
    }
    Ok(())
}
