// SPDX-License-Identifier: MPL-2.0
//! The window requests previews only for visible rows. Providers retain their
//! own icon data and handle installation outside the embedded viewer.
use crate::{
    Box2, Item, Page,
    shapes::{LIBRARY, geometry},
};
use anyhow::{Result, ensure};

use crate::{Fill, Transform, cloud::Icon, preset};
pub struct AvailableSet<'a> {
    pub id: &'a str,
    pub en: &'a str,
    pub ar: &'a str,
}
pub enum Row<'a> {
    Shape(&'static crate::shapes::Entry),
    Cloud(&'a Icon),
    GetOfficialSet(&'a AvailableSet<'a>),
}
fn normalize(s: &str) -> String {
    s.trim()
        .chars()
        .take(4096)
        .filter(|c| !matches!(c, 'ـ' | 'ً'..='ٟ' | '\u{0670}'))
        .map(|c| match c {
            'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
            'ة' => 'ه',
            'ى' => 'ي',
            _ => c.to_ascii_lowercase(),
        })
        .collect()
}
fn aliases(key: &str) -> &'static str {
    match key {
        "star" => "mxgraph.basic.star",
        "rectangle" => "box square rounded",
        "ellipse" => "circle oval",
        "rhombus" => "flowchart decision مخططات التدفق قرار",
        "cylinder3" => "db storage database قاعدة بيانات",
        "umlActor" => "uml actor user stickman",
        "callout" => "speech bubble",
        "note" => "sticky",
        "swimlane" => "pool",
        "table" => "erd entity relationship",
        "process" => "عملية",
        _ => "",
    }
}
pub fn group_name(group: &str, rtl: bool) -> &str {
    if !rtl {
        return group;
    }
    match group {
        "General" => "عام",
        "Flowchart" => "مخططات التدفق",
        "Callouts" => "وسائل الشرح",
        "Network" => "الشبكات",
        "Containers" => "الحاويات",
        "Tables" => "الجداول",
        _ => group,
    }
}

pub fn search<'a>(
    query: &str,
    group: Option<&str>,
    icons: &'a [&'a Icon],
    available: &'a [AvailableSet<'a>],
) -> Vec<Row<'a>> {
    let q = normalize(query);
    let matches = |set: &str, fields: &[&str]| {
        if group.is_some_and(|g| g != set) {
            return false;
        }
        if q.is_empty() {
            return true;
        }
        let searchable = std::iter::once(set)
            .chain(fields.iter().copied())
            .map(normalize)
            .collect::<Vec<_>>();
        q.split_whitespace()
            .all(|word| searchable.iter().any(|v| v.contains(word)))
    };
    let mut rows: Vec<_> = LIBRARY
        .iter()
        .filter(|e| !matches!(e.key, "tableRow" | "flexArrow"))
        .filter(|e| {
            matches(
                e.group,
                &[e.en, e.ar, e.key, group_name(e.group, true), aliases(e.key)],
            )
        })
        .map(Row::Shape)
        .collect();
    for &icon in icons {
        let mut fields = vec![
            icon.id.as_ref(),
            icon.en.as_ref(),
            icon.ar.as_ref(),
            icon.keywords.as_ref(),
        ];
        fields.extend(icon.drawio.iter().map(|s| s.as_ref()));
        if matches(&icon.set, &fields) {
            rows.push(Row::Cloud(icon))
        }
    }
    for set in available {
        if matches(set.id, &[set.id, set.en, set.ar]) {
            rows.push(Row::GetOfficialSet(set))
        }
    }
    rows
}
fn style(key: &str) -> String {
    let options = match key {
        "mxgraph.bpmn.gateway2" => "symbol=plus;",
        "mxgraph.bpmn.event" => "outline=standard;",
        "table" => "startSize=12;container=1;",
        "swimlane" => return "swimlane;startSize=23;container=1;whiteSpace=wrap;".into(),
        "star" => return "shape=mxgraph.basic.star;whiteSpace=wrap;".into(),
        "partialRectangle" => "left=0;right=0;",
        _ => "",
    };
    format!("shape={key};{options}whiteSpace=wrap;")
}
impl Row<'_> {
    pub fn preview(&self, dark: bool) -> Result<Option<Page>> {
        let e = match self {
            Self::Cloud(icon) => {
                let tree = icon.preview(dark)?;
                let plate = dark && icon.dark.is_none();
                let size = tree.size();
                let scale = (48. / size.width()).min(36. / size.height());
                let mut page = Page::new(&icon.en, 64., 48.);
                if plate {
                    for mut s in preset("roundRect", Box2::new(3., 2., 58., 44.), &[])? {
                        s.fill = Some(Fill::Solid([255; 4]));
                        s.stroke = None;
                        page.items.push(Item::Shape(s));
                    }
                }
                page.items.push(Item::Group {
                    transform: Transform::from_row(
                        scale,
                        0.,
                        0.,
                        scale,
                        (64. - size.width() * scale) / 2.,
                        (48. - size.height() * scale) / 2.,
                    ),
                    items: vec![Item::Svg(tree)],
                    opacity: 1.,
                    clip: None,
                });
                return Ok(Some(page));
            }
            Self::GetOfficialSet(_) => return Ok(None),
            Self::Shape(e) => e,
        };
        let mut p = Page::new(e.en, 64., 48.);
        let b = match e.key {
            "umlActor" => Box2::new(22., 5., 20., 38.),
            "mxgraph.bpmn.event" | "mxgraph.bpmn.gateway2" | "star" => Box2::new(14., 6., 36., 36.),
            _ => Box2::new(7., 8., 50., 32.),
        };
        // The thumbnail is only 50 px wide. Preserve the default 30 px fold
        // on full-size notes and the saved size on imported drawings.
        let mut preview = style(e.key);
        if e.key == "note" {
            preview.push_str("size=12;");
        }
        for mut layer in geometry(&preview, b)?.layers {
            layer.fill = None;
            if let Some(s) = &mut layer.stroke {
                s.width = 1.5;
                s.color = if dark {
                    [224, 232, 244, 255]
                } else {
                    [31, 43, 61, 255]
                };
                p.items.push(Item::Shape(layer))
            }
        }
        ensure!(!p.items.is_empty(), "empty preview");
        Ok(Some(p))
    }
    pub fn style(&self) -> Option<String> {
        match self {
            Self::Shape(e) => Some(style(e.key)),
            Self::Cloud(icon) => Some(icon.style.to_string()),
            Self::GetOfficialSet(_) => None,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bilingual_flowchart_search() {
        let keys = |q: &str| {
            search(q, None, &[], &[])
                .into_iter()
                .filter_map(|row| {
                    if let Row::Shape(e) = row {
                        Some(e.key)
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(keys("flowchart"), keys("مخطط"));
        assert_eq!(keys("decision"), vec!["rhombus"]);
        assert_eq!(keys("قَرَار"), keys("decision"));
    }
    #[test]
    fn search_never_loads_artwork() {
        let icon = Icon {
            set: "storage".into(),
            id: "bucket".into(),
            en: "Bucket".into(),
            ar: "حاوية".into(),
            keywords: "S3".into(),
            size: (64, 64),
            style: "shape=example;".into(),
            drawio: vec!["mxgraph.storage.bucket".into()],
            light: crate::cloud::Artwork::Bundled(|| panic!("eager art")),
            dark: None,
        };
        let icons = [&icon];
        assert_eq!(search("mxgraph.storage.bucket", None, &icons, &[]).len(), 1);
        assert!(matches!(
            search("s3", None, &icons, &[]).as_slice(),
            [Row::Cloud(_)]
        ));
        assert!(matches!(
            search("حاوية", None, &icons, &[]).as_slice(),
            [Row::Cloud(_)]
        ));
        let sets = [AvailableSet {
            id: "storage",
            en: "Storage",
            ar: "تخزين",
        }];
        assert!(matches!(
            search("تخزين", None, &[], &sets).as_slice(),
            [Row::GetOfficialSet(_)]
        ));
    }
    #[test]
    fn catalog_rows_have_distinct_names_and_styles() {
        let mut names = std::collections::HashSet::new();
        let mut arabic = std::collections::HashSet::new();
        let mut styles = std::collections::HashSet::new();
        for row in search("", None, &[], &[]) {
            if let Row::Shape(e) = row {
                assert!(
                    names.insert(e.en)
                        && arabic.insert(e.ar)
                        && styles.insert(row.style().unwrap()),
                    "{}",
                    e.key
                );
            }
        }
    }
    #[test]
    fn grouped() {
        assert_eq!(search("إِطَار", Some("UML"), &[], &[]).len(), 1);
        assert!(
            matches!(search("mxgraph.basic.star",None,&[],&[]).as_slice(),[Row::Shape(e)] if e.key == "star")
        );
        assert_eq!(search("AcTor", None, &[], &[]).len(), 1);
        for row in search("", None, &[], &[]) {
            for dark in [false, true] {
                assert!(row.preview(dark).unwrap().is_some())
            }
        }
    }
}
