// SPDX-License-Identifier: MPL-2.0
//! Embedded editable diagrams. The chooser can preview the same XML that opens.
use crate::edit::DiagramSession;
use anyhow::{Context, Result};

pub struct Template {
    pub id: &'static str,
    pub english: &'static str,
    pub arabic: &'static str,
    pub category: &'static str,
    pub source: &'static str,
}

impl Template {
    pub fn drawio(&self, arabic: bool, dark: bool) -> Result<String> {
        let xml = roxmltree::Document::parse(self.source)?;
        let page = xml
            .root_element()
            .children()
            .filter(|n| n.has_tag_name("diagram"))
            .nth(2 * usize::from(dark) + usize::from(arabic))
            .context("missing template variant")?;
        Ok(format!("<mxfile>{}</mxfile>", &self.source[page.range()]))
    }

    pub fn instantiate(&self, arabic: bool, dark: bool) -> Result<DiagramSession> {
        DiagramSession::from_drawio(self.drawio(arabic, dark)?.as_bytes())
    }

    pub fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        [self.id, self.english, self.arabic, self.category]
            .iter()
            .any(|s| s.to_lowercase().contains(&q))
    }
}

macro_rules! template {
    ($id:literal,$en:literal,$ar:literal,$group:literal) => {
        Template {
            id: $id,
            english: $en,
            arabic: $ar,
            category: $group,
            source: include_str!(concat!("../../docs/gallery/", $id, ".drawio")),
        }
    };
}

pub static BUILTINS: &[Template] = &[
    template!("organization", "Org chart", "الهيكل التنظيمي", "people"),
    template!("uml", "UML class diagram", "مخطط الفئات", "software"),
    template!("database", "Database", "قاعدة بيانات", "software"),
    template!("swimlanes", "Swimlanes", "مسارات العمل", "process"),
    template!("flowchart", "Flowchart", "مخطط انسيابي", "process"),
    template!("sequence", "Sequence diagram", "مخطط التسلسل", "software"),
    template!("mind-map", "Mind map", "خريطة ذهنية", "planning"),
    template!("floor-plan", "Floor plan", "مسقط أفقي", "planning"),
    template!("timeline", "Timeline", "خط زمني", "planning"),
    template!("network", "Cloud network", "شبكة سحابية", "infrastructure"),
    template!("kubernetes", "Kubernetes", "كوبيرنتيس", "infrastructure"),
];
