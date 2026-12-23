// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::edit::DiagramSession;

#[derive(Clone, Copy)]
pub enum Starter {
    Web,
    Cluster,
    Events,
    Hybrid,
    Pipeline,
}
impl Starter {
    pub fn create(self, ar: bool) -> Result<DiagramSession> {
        let bytes: &[u8] = match (self, ar) {
            (Self::Web, false) => include_bytes!("../../../docs/web-en.drawio"),
            (Self::Web, true) => include_bytes!("../../../docs/web-ar.drawio"),
            (Self::Events, false) => include_bytes!("../../../docs/events-en.drawio"),
            (Self::Events, true) => include_bytes!("../../../docs/events-ar.drawio"),
            (Self::Hybrid, false) => include_bytes!("../../../docs/hybrid-en.drawio"),
            (Self::Hybrid, true) => include_bytes!("../../../docs/hybrid-ar.drawio"),
            (Self::Pipeline, false) => include_bytes!("../../../docs/pipeline-en.drawio"),
            (Self::Pipeline, true) => include_bytes!("../../../docs/pipeline-ar.drawio"),
            (Self::Cluster, false) => include_bytes!("../../../docs/orders-en.drawio"),
            (Self::Cluster, true) => include_bytes!("../../../docs/orders-ar.drawio"),
        };
        DiagramSession::from_drawio(bytes)
    }
}
#[test]
fn bilingual_templates_have_editable_attached_edges() {
    for kind in [
        Starter::Web,
        Starter::Cluster,
        Starter::Events,
        Starter::Hybrid,
        Starter::Pipeline,
    ] {
        let en = kind.create(false).unwrap();
        let ar = kind.create(true).unwrap();
        for doc in [&en, &ar] {
            let page = &doc.pages()[0];
            assert!(page.edges.len() >= 8);
            assert!(page.nodes.iter().filter(|n| n.frame.is_some()).count() >= 3);
            assert!(page.edges.iter().any(|e| !e.stroke.dash.is_empty()));
            if !matches!(kind, Starter::Cluster) {
                assert!(page.edges.iter().any(|e| !e.label.is_empty()));
            }
            let xml = crate::write::write_drawio(doc).unwrap();
            let reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
            assert_eq!(xml, crate::write::write_drawio(&reopened).unwrap());
            assert!(
                doc.pages()[0]
                    .edges
                    .iter()
                    .all(|e| e.from_node.is_some() && e.to_node.is_some())
            );
            assert!(!doc.import_simplified());
        }
        let left = &en.pages()[0];
        let right = &ar.pages()[0];
        assert_eq!(left.nodes.len(), right.nodes.len());
        assert_eq!(left.edges.len(), right.edges.len());
        for (a, b) in left.nodes.iter().zip(&right.nodes) {
            assert_eq!(a.cloud_style, b.cloud_style);
            if a.frame.is_some() {
                assert_eq!(
                    a.frame_symbol(),
                    b.frame_symbol(),
                    "{} / {}",
                    a.label,
                    b.label
                );
            }
            if !matches!(kind, Starter::Cluster)
                && let Some(style) = &a.cloud_style
            {
                assert!(style.contains("shape=image;aspect=fixed;image=data:image/svg+xml,"));
            }
            assert_eq!(a.bounds.y, b.bounds.y);
            // Orders widens the Arabic public subnet for its title and shifts
            // the load balancer and HTTPS label to keep their ink clear.
            let centers = a.bounds.x + b.bounds.x + (a.bounds.w + b.bounds.w) / 2.;
            let tolerance = if matches!(kind, Starter::Cluster) {
                5.
            } else {
                0.
            };
            assert!(
                (centers - left.width).abs() <= tolerance,
                "{} / {}",
                a.label,
                b.label
            );
        }
        let svg = crate::write::write_svg(&ar, 0).unwrap();
        assert!(svg.contains("<path"));
        assert!(!svg.contains("href=\"http"));
        roxmltree::Document::parse(&svg).unwrap();
    }
}
