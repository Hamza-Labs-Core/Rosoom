// SPDX-License-Identifier: MPL-2.0
use anyhow::Result;
use rosoom_core::{
    Box2,
    edit::{DiagramSession, NodeKind, Port},
    layout::{Direction, Layout, LayoutOptions},
    write::write_drawio,
};

fn graph() -> Result<(DiagramSession, Vec<u64>)> {
    let mut s = DiagramSession::new_blank(1200., 900.)?;
    let mut ids = Vec::new();
    for i in 0..6 {
        ids.push(s.add_node(
            0,
            NodeKind::Rectangle,
            Box2::new(80. + i as f32 * 122., 100. + i as f32 * 20., 80., 50.),
            i.to_string(),
        )?);
    }
    for (a, b) in [(0, 1), (0, 2), (1, 3), (1, 4), (2, 5)] {
        s.add_edge(0, (ids[a], Port::East), (ids[b], Port::West), true, "")?;
    }
    Ok((s, ids))
}
fn bounds(s: &DiagramSession) -> Vec<Box2> {
    s.pages()[0].nodes.iter().map(|n| n.bounds).collect()
}

#[test]
fn new_layouts_are_deterministic_nonoverlapping_and_use_ordinary_geometry() -> Result<()> {
    let (original, _) = graph()?;
    let before = write_drawio(&original)?;
    for layout in [
        Layout::Layered,
        Layout::Circle,
        Layout::Rings,
        Layout::Organic,
        Layout::MindMap,
        Layout::Compact,
    ] {
        let mut s = original.clone();
        s.auto_layout(0, layout)?;
        let placed = bounds(&s);
        for (i, a) in placed.iter().enumerate() {
            for b in &placed[i + 1..] {
                assert!(
                    a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y,
                    "{layout:?}"
                );
            }
        }
        let xml = write_drawio(&s)?;
        assert!(xml.contains("<mxGeometry"));
        let opened = DiagramSession::from_drawio(xml.as_bytes())?;
        assert_eq!(opened.pages()[0].nodes.len(), placed.len());
        for (a, b) in placed.iter().zip(bounds(&opened)) {
            assert!(
                (a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01,
                "{layout:?}"
            );
        }
        assert!(s.undo());
        assert_eq!(write_drawio(&s)?, before);
        assert_eq!(s.pages()[0].edges, original.pages()[0].edges);
        s.auto_layout(0, layout)?;
        assert_eq!(bounds(&s), placed);
    }
    Ok(())
}

#[test]
fn rtl_direction_and_balanced_branches() -> Result<()> {
    let (s, _) = graph()?;
    for layout in [
        Layout::Tree,
        Layout::Organization,
        Layout::MindMap,
        Layout::Compact,
        Layout::Layered,
        Layout::Circle,
    ] {
        for direction in [Direction::LeftToRight, Direction::RightToLeft] {
            let mut copy = s.clone();
            let options = LayoutOptions {
                direction,
                balanced: false,
                ..Default::default()
            };
            copy.layout_with_options(0, layout, &[], None, options)?;
            let b = bounds(&copy);
            assert_eq!(
                b[0].x > b[1].x,
                direction == Direction::RightToLeft,
                "{layout:?}"
            );
        }
    }
    let mut copy = s.clone();
    copy.layout_with_options(
        0,
        Layout::MindMap,
        &[],
        None,
        LayoutOptions {
            direction: Direction::RightToLeft,
            ..Default::default()
        },
    )?;
    let b = bounds(&copy);
    assert!(b[1].x < b[0].x && b[2].x > b[0].x && b[3].x < b[1].x);
    Ok(())
}

#[test]
fn selection_spacing_single_shape_fallback_and_group_scope() -> Result<()> {
    let (mut s, ids) = graph()?;
    let before = bounds(&s);
    let options = LayoutOptions {
        direction: Direction::LeftToRight,
        spacing: 64.,
        ..Default::default()
    };
    s.layout_with_options(0, Layout::Compact, &ids[..3], None, options)?;
    let b = bounds(&s);
    assert_eq!(b[1].x - b[0].x - b[0].w, 64.);
    assert_eq!(b[3..], before[3..]);
    assert!(s.undo());
    s.layout_with_options(0, Layout::Circle, &ids[..1], None, options)?;
    assert_ne!(bounds(&s)[5], before[5]);
    assert!(s.undo());
    let group = s.group_selection(0, &ids[..3])?;
    let start = write_drawio(&s)?;
    let node = |s: &DiagramSession, id| {
        s.pages()[0]
            .nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap()
            .bounds
    };
    let frame = node(&s, group);
    assert!(s.layout_with_options(0, Layout::Compact, &[group], None, options)?);
    assert_eq!(node(&s, group).x, frame.x);
    assert_ne!(node(&s, ids[1]), before[1]);
    assert_eq!(node(&s, ids[3]), before[3]);
    assert_eq!(s.pages()[0].below(vec![group]).len(), 3);
    assert!(s.undo());
    assert_eq!(write_drawio(&s)?, start);
    for arrange_contents in [false, true] {
        s.layout_with_options(
            0,
            Layout::Compact,
            &[],
            None,
            LayoutOptions {
                arrange_contents,
                ..options
            },
        )?;
        assert_eq!(node(&s, ids[1]).y == node(&s, ids[0]).y, arrange_contents);
        assert!(s.undo());
        assert_eq!(write_drawio(&s)?, start);
    }
    Ok(())
}

#[test]
fn connectors_only_respects_scope_and_restores_manual_bends() -> Result<()> {
    let xml = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
    <mxCell id="a" parent="1" vertex="1"><mxGeometry x="20" y="50" width="80" height="40" as="geometry"/></mxCell>
    <mxCell id="b" parent="1" vertex="1"><mxGeometry x="300" y="50" width="80" height="40" as="geometry"/></mxCell>
    <mxCell id="c" parent="1" vertex="1"><mxGeometry x="600" y="50" width="80" height="40" as="geometry"/></mxCell>
    <mxCell id="e" parent="1" edge="1" source="a" target="b"><mxGeometry relative="1" as="geometry"><Array as="points"><mxPoint x="200" y="200"/></Array></mxGeometry></mxCell>
    <mxCell id="f" parent="1" edge="1" source="b" target="c"><mxGeometry relative="1" as="geometry"><Array as="points"><mxPoint x="500" y="200"/></Array></mxGeometry></mxCell>
    </root></mxGraphModel>"#;
    let mut s = DiagramSession::from_drawio(xml.as_bytes())?;
    let before = bounds(&s);
    let edges = s.pages()[0].edges.clone();
    let ids: Vec<_> = s.pages()[0].nodes.iter().take(2).map(|n| n.id).collect();
    assert!(!edges[0].waypoints.is_empty());
    for (selection, edge) in [(ids.as_slice(), None), (&[][..], Some(edges[0].id))] {
        assert!(s.layout_with_options(
            0,
            Layout::Connectors,
            selection,
            edge,
            Default::default()
        )?);
        assert_eq!(bounds(&s), before);
        assert_ne!(s.pages()[0].edges[0].waypoints, edges[0].waypoints);
        assert_eq!(s.pages()[0].edges[1], edges[1]);
        assert!(s.undo());
        assert_eq!(s.pages()[0].edges, edges);
        assert!(!s.can_undo());
    }
    Ok(())
}

#[test]
fn swimlane_keeps_its_origin_children_and_outside_shapes() -> Result<()> {
    let xml = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
    <mxCell id="lane" style="swimlane;container=1;startSize=30;" parent="1" vertex="1"><mxGeometry x="80" y="80" width="460" height="300" as="geometry"/></mxCell>
    <mxCell id="a" parent="lane" vertex="1"><mxGeometry x="20" y="60" width="80" height="40" as="geometry"/></mxCell>
    <mxCell id="b" parent="lane" vertex="1"><mxGeometry x="300" y="180" width="80" height="40" as="geometry"/></mxCell>
    <mxCell id="c" parent="1" vertex="1"><mxGeometry x="600" y="50" width="80" height="40" as="geometry"/></mxCell>
    </root></mxGraphModel>"#;
    let mut s = DiagramSession::from_drawio(xml.as_bytes())?;
    let before = bounds(&s);
    let lane = s.pages()[0].nodes[0].id;
    assert_eq!(s.pages()[0].below(vec![lane]).len(), 2);
    for layout in [Layout::Compact, Layout::Tree, Layout::Layered] {
        assert!(s.layout_with_options(
            0,
            layout,
            &[lane],
            None,
            LayoutOptions {
                direction: Direction::RightToLeft,
                ..Default::default()
            }
        )?);
        let after = bounds(&s);
        assert_eq!(after[0], before[0]);
        assert_eq!(after[3], before[3]);
        assert_ne!(after[1..3], before[1..3]);
        let opened = DiagramSession::from_drawio(write_drawio(&s)?.as_bytes())?;
        assert_eq!(bounds(&opened), after);
        assert!(s.undo());
        assert_eq!(bounds(&s), before);
    }
    Ok(())
}
