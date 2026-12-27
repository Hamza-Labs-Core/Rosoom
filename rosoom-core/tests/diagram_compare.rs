// SPDX-License-Identifier: MPL-2.0
//! Tests for Story #122: Multi-page non-destructive diagram version comparison
//! detecting Added, Removed, Moved/Resized, and Text/Style-Changed shapes &
//! connectors with bilingual EN/AR (BiDi-safe) summaries.

use rosoom_core::{
    Box2,
    compare::{ChangeKind, ChangedTarget, compare_sessions},
    edit::{DiagramSession, NodeKind, Port, RouteKind, Terminal},
    write::write_drawio,
};

#[test]
fn identical_diagrams_report_zero_differences_and_do_not_mutate_sessions() {
    let mut base = DiagramSession::new_blank(1000.0, 700.0).unwrap();
    let a = base
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(80.0, 100.0, 160.0, 70.0),
            "خدمة المصادقة",
        )
        .unwrap();
    let b = base
        .add_node(
            0,
            NodeKind::Cylinder,
            Box2::new(360.0, 95.0, 140.0, 80.0),
            "PostgreSQL",
        )
        .unwrap();
    base.add_edge(0, (a, Port::East), (b, Port::West), true, "TLS")
        .unwrap();

    let xml = write_drawio(&base).unwrap();
    let s1 = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let s2 = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let rev1 = s1.revision();
    let rev2 = s2.revision();

    let report = compare_sessions(&s1, &s2, "baseline.drawio");
    assert!(report.is_identical(), "{:?}", report.changes);
    assert_eq!(report.changes.len(), 0);
    assert_eq!(s1.revision(), rev1);
    assert_eq!(s2.revision(), rev2);
    assert!(!s1.is_dirty());
    assert!(!s2.is_dirty());
    assert!(report.header(false).contains("No differences"));
    assert!(report.header(true).contains("لا توجد فروق"));
}

#[test]
fn detects_added_removed_moved_resized_and_text_style_changed_shapes_and_connectors() {
    // Baseline v1 diagram
    let mut v1 = DiagramSession::new_blank(1200.0, 800.0).unwrap();
    let n_keep = v1
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(60.0, 80.0, 150.0, 70.0),
            "API Gateway",
        )
        .unwrap();
    let n_move = v1
        .add_node(
            0,
            NodeKind::Rectangle,
            Box2::new(300.0, 80.0, 140.0, 70.0),
            "Worker",
        )
        .unwrap();
    let n_style = v1
        .add_node(
            0,
            NodeKind::Diamond,
            Box2::new(300.0, 240.0, 130.0, 90.0),
            "مسموح؟",
        )
        .unwrap();
    let n_removed = v1
        .add_node(
            0,
            NodeKind::Ellipse,
            Box2::new(560.0, 80.0, 120.0, 60.0),
            "Legacy Cache",
        )
        .unwrap();
    let _e_mod = v1
        .add_edge(0, (n_keep, Port::East), (n_move, Port::West), true, "HTTP")
        .unwrap();
    let _e_rem = v1
        .add_edge(
            0,
            (n_move, Port::East),
            (n_removed, Port::West),
            true,
            "deprecated",
        )
        .unwrap();
    let _e_free = v1
        .connect(
            0,
            0,
            Terminal::Point(80.0, 420.0),
            Terminal::Point(220.0, 420.0),
            RouteKind::Straight,
            "Divider",
        )
        .unwrap();

    let v1_xml = write_drawio(&v1).unwrap();
    let baseline = DiagramSession::from_drawio(v1_xml.as_bytes()).unwrap();

    // Active v2 diagram loaded from v1_xml and edited across all categories
    let mut active = DiagramSession::from_drawio(v1_xml.as_bytes()).unwrap();
    let p0_nodes = active.pages()[0].nodes.clone();
    let id_by_label = |lbl: &str| {
        p0_nodes
            .iter()
            .find(|n| n.label == lbl)
            .map(|n| n.id)
            .unwrap()
    };
    let a_keep = id_by_label("API Gateway");
    let a_move = id_by_label("Worker");
    let a_style = id_by_label("مسموح؟");
    let a_removed = id_by_label("Legacy Cache");

    // 1. Move & resize "Worker"
    active
        .resize_node(0, a_move, Box2::new(340.0, 110.0, 180.0, 85.0))
        .unwrap();

    // 2. Text & style change on "مسموح؟"
    active
        .set_node_label(0, a_style, "مصرح به؟", Some(true))
        .unwrap();
    active
        .set_node_style(
            0,
            a_style,
            Some(Some([254, 243, 199, 255])),
            Some([180, 83, 9, 255]),
            Some(2.5),
        )
        .unwrap();

    // 3. Remove "Legacy Cache" and its connector
    let rem_edge_id = active.pages()[0]
        .edges
        .iter()
        .find(|e| e.label == "deprecated")
        .unwrap()
        .id;
    active.delete_edge(0, rem_edge_id).unwrap();
    active.delete_node(0, a_removed).unwrap();

    // 4. Modify connector "HTTP" -> "gRPC" + dashed
    let mod_edge_id = active.pages()[0]
        .edges
        .iter()
        .find(|e| e.label == "HTTP")
        .unwrap()
        .id;
    active
        .set_edge_label(0, mod_edge_id, "gRPC".to_string(), None)
        .unwrap();
    active.toggle_dash(0, mod_edge_id).unwrap();

    // 5. Move detached connector "Divider"
    let free_edge_id = active.pages()[0]
        .edges
        .iter()
        .find(|e| e.label == "Divider")
        .unwrap()
        .id;
    active
        .set_terminal(0, free_edge_id, false, Terminal::Point(280.0, 460.0))
        .unwrap();

    // 6. Add a brand-new Arabic node + connector
    let a_added = active
        .add_node(
            0,
            NodeKind::Cylinder,
            Box2::new(620.0, 110.0, 150.0, 80.0),
            "سجل التدقيق",
        )
        .unwrap();
    let _e_added = active
        .add_edge(0, (a_move, Port::East), (a_added, Port::West), true, "حدث")
        .unwrap();

    let report = compare_sessions(&active, &baseline, "v1.drawio");
    assert!(!report.is_identical());

    // Added shape + added connector
    assert!(
        report.changes.iter().any(|c| {
            c.kind == ChangeKind::Added
                && c.target == ChangedTarget::Shape
                && c.node_id == Some(a_added)
                && c.summary_en.contains("سجل التدقيق")
                && c.summary_ar.contains("سجل التدقيق")
        }),
        "must detect added Arabic shape: {:?}",
        report.changes
    );
    assert!(
        report.changes.iter().any(|c| {
            c.kind == ChangeKind::Added
                && c.target == ChangedTarget::Connector
                && c.summary_en.contains("حدث")
        }),
        "must detect added connector"
    );

    // Removed shape + removed connector (with ghost bounds & polyline preserved!)
    let rem_shape = report
        .changes
        .iter()
        .find(|c| {
            c.kind == ChangeKind::Removed
                && c.target == ChangedTarget::Shape
                && c.summary_en.contains("Legacy Cache")
        })
        .expect("must detect removed shape");
    assert!(rem_shape.node_id.is_none());
    assert!((rem_shape.bounds.x - 560.0).abs() < 1.0);

    let rem_conn = report
        .changes
        .iter()
        .find(|c| {
            c.kind == ChangeKind::Removed
                && c.target == ChangedTarget::Connector
                && c.summary_en.contains("deprecated")
        })
        .expect("must detect removed connector");
    assert!(rem_conn.points.len() >= 2);

    // Moved & resized shape "Worker" and moved detached connector "Divider"
    let moved_worker = report
        .changes
        .iter()
        .find(|c| c.node_id == Some(a_move))
        .expect("must detect moved/resized Worker");
    assert_eq!(moved_worker.kind, ChangeKind::MovedResized);
    assert!(moved_worker.old_bounds.is_some());

    let moved_conn = report
        .changes
        .iter()
        .find(|c| c.edge_id == Some(free_edge_id))
        .expect("must detect moved detached connector Divider");
    assert_eq!(moved_conn.kind, ChangeKind::MovedResized);

    assert!(
        !report.changes.iter().any(|c| c.node_id == Some(a_keep)),
        "untouched shape API Gateway must not be flagged as changed"
    );

    // Text & style changed shape "مسموح؟" -> "مصرح به؟"
    let mod_shape = report
        .changes
        .iter()
        .find(|c| c.node_id == Some(a_style))
        .expect("must detect text/style changed diamond");
    assert_eq!(mod_shape.kind, ChangeKind::Modified);
    assert!(mod_shape.summary_en.contains("مصرح به؟"));
    assert!(mod_shape.summary_ar.contains("مصرح به؟"));

    // Modified connector "HTTP" -> "gRPC"
    let mod_conn = report
        .changes
        .iter()
        .find(|c| c.edge_id == Some(mod_edge_id))
        .expect("must detect modified connector");
    assert_eq!(mod_conn.kind, ChangeKind::Modified);
    assert!(mod_conn.summary_en.contains("gRPC"));
}

#[test]
fn compares_across_multiple_pages_including_added_and_removed_pages() {
    let mut base = DiagramSession::new_blank(900.0, 600.0).unwrap();
    base.rename_page(0, "Overview").unwrap();
    base.add_node(
        0,
        NodeKind::Rectangle,
        Box2::new(100.0, 100.0, 140.0, 60.0),
        "Core",
    )
    .unwrap();
    let p_old = base.add_page("Retired Page", 900.0, 600.0).unwrap();
    base.add_node(
        p_old,
        NodeKind::Ellipse,
        Box2::new(120.0, 120.0, 120.0, 60.0),
        "Old Service",
    )
    .unwrap();

    let mut cur = DiagramSession::from_drawio(write_drawio(&base).unwrap().as_bytes()).unwrap();
    cur.delete_page(1).unwrap();
    let p_new = cur.add_page("Security Page", 900.0, 600.0).unwrap();
    let sec_node = cur
        .add_node(
            p_new,
            NodeKind::RoundedRect,
            Box2::new(140.0, 120.0, 170.0, 70.0),
            "جدار الحماية",
        )
        .unwrap();

    let report = compare_sessions(&cur, &base, "prev.drawio");
    assert!(
        report.changes.iter().any(|c| {
            c.kind == ChangeKind::Removed
                && c.target == ChangedTarget::Page
                && c.summary_en.contains("Retired Page")
        }),
        "must report removed page: {:?}",
        report.changes
    );
    assert!(
        report.changes.iter().any(|c| {
            c.kind == ChangeKind::Added
                && c.page_index == 1
                && c.node_id == Some(sec_node)
                && c.summary_ar.contains("جدار الحماية")
        }),
        "must report added items on newly added page with navigable page_index: {:?}",
        report.changes
    );

    let announce_en = report.changes[0].announcement(0, report.changes.len(), false);
    let announce_ar = report.changes[0].announcement(0, report.changes.len(), true);
    assert!(announce_en.contains("1 of "), "{announce_en}");
    assert!(announce_ar.contains("1 من "), "{announce_ar}");
}
