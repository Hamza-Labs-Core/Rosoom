// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::edit::{DiagramSession, Port};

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
        let (en, title, steps) = match self {
            Self::Web => (
                "Three-tier web app",
                "تطبيق ويب ثلاثي الطبقات",
                ["Amazon CloudFront", "Amazon EC2", "Amazon RDS"],
            ),
            Self::Cluster => {
                let bytes = if ar {
                    include_bytes!("../../../docs/orders-ar.drawio").as_slice()
                } else {
                    include_bytes!("../../../docs/orders-en.drawio").as_slice()
                };
                return DiagramSession::from_drawio(bytes);
            }
            Self::Events => (
                "Event processing",
                "معالجة الأحداث",
                ["Amazon API Gateway", "Amazon SQS", "AWS Lambda"],
            ),
            Self::Hybrid => (
                "Hybrid network",
                "شبكة هجينة",
                ["Router", "Azure Virtual Network", "Azure Virtual Machines"],
            ),
            Self::Pipeline => (
                "Data pipeline",
                "مسار البيانات",
                ["Cloud Storage", "Pub/Sub", "BigQuery"],
            ),
        };
        let mut s = DiagramSession::new_blank(720., 280.)?;
        s.add_frame(
            0,
            Box2::new(24., 24., 672., 232.),
            if ar { title } else { en },
        )?;
        let mut previous = None;
        for (i, step) in steps.iter().enumerate() {
            let col = if ar { 2 - i } else { i };
            let x = 120. + 200. * col as f32;
            let id = if let Some(icon) = resolve(&format!("mxgraph.kubernetes.{step}")) {
                s.drop_icon(0, icon, x + 8., 96., ar)?
            } else {
                let product = PRODUCTS
                    .iter()
                    .find(|p| p.name == *step)
                    .ok_or_else(|| anyhow::anyhow!("missing product"))?;
                s.drop_product(0, product, x, 96., ar)?
            };
            if let Some(last) = previous {
                s.add_edge(
                    0,
                    (last, if ar { Port::West } else { Port::East }),
                    (id, if ar { Port::East } else { Port::West }),
                    false,
                    "",
                )?;
            }
            previous = Some(id);
        }
        // Reload once to start with an empty undo stack.
        DiagramSession::from_drawio(crate::write::write_drawio(&s)?.as_bytes())
    }
}
#[test]
fn mirror_positions_only() {
    for kind in [
        Starter::Web,
        Starter::Cluster,
        Starter::Events,
        Starter::Hybrid,
        Starter::Pipeline,
    ] {
        let en = kind.create(false).unwrap();
        let ar = kind.create(true).unwrap();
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
