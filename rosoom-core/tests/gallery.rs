// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{Arrow, Item, edit::DiagramSession, parse, write::write_drawio};

#[test]
fn gallery_round_trip_and_clearance() -> anyhow::Result<()> {
    for (name, bytes) in [
        (
            "organization",
            include_bytes!("../../docs/gallery/organization.drawio").as_slice(),
        ),
        (
            "uml",
            include_bytes!("../../docs/gallery/uml.drawio").as_slice(),
        ),
        (
            "database",
            include_bytes!("../../docs/gallery/database.drawio").as_slice(),
        ),
        (
            "swimlanes",
            include_bytes!("../../docs/gallery/swimlanes.drawio").as_slice(),
        ),
    ] {
        let s = DiagramSession::from_drawio(bytes)?;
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
            }
            for (a, b) in page.edges.iter().zip(&again.edges) {
                assert_eq!(a.from_node, b.from_node);
                assert_eq!(a.to_node, b.to_node);
                assert_eq!(a.waypoints, b.waypoints);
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
            for item in &view.items {
                let Item::Connector { points, .. } = item else {
                    continue;
                };
                for segment in points.windows(2) {
                    let [a, b] = segment else { unreachable!() };
                    assert!(a.0 == b.0 || a.1 == b.1);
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
        }
    }
    Ok(())
}
