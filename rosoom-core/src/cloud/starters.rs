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
            assert!(doc.pages()[0].edges.len() >= 2);
            assert!(
                doc.pages()[0]
                    .edges
                    .iter()
                    .all(|e| e.from_node.is_some() && e.to_node.is_some())
            );
            assert!(!doc.import_simplified());
        }
        let first = |s: &DiagramSession| {
            s.pages()[0]
                .nodes
                .iter()
                .find(|n| n.cloud_style.is_some())
                .unwrap()
                .bounds
                .x
        };
        assert!(first(&en) < first(&ar));
        assert_eq!(
            en.pages()[0].nodes[1].cloud_style,
            ar.pages()[0].nodes[1].cloud_style
        );
        let svg = crate::write::write_svg(&ar, 0).unwrap();
        assert!(svg.contains("<path"));
        assert!(!svg.contains("href=\"http"));
        roxmltree::Document::parse(&svg).unwrap();
    }
}
