// SPDX-License-Identifier: MPL-2.0
//! The window requests previews only for visible rows. Providers retain their
//! own icon data and handle installation outside the embedded viewer.
use crate::{
    Box2, Item, Page,
    shapes::{LIBRARY, geometry},
};
use anyhow::{Result, ensure};

pub trait Icon {
    fn id(&self) -> &str;
    fn set(&self) -> &str;
    fn en(&self) -> &str;
    fn ar(&self) -> &str;
    fn keywords(&self) -> &[&str];
    fn size(&self) -> (f32, f32);
    fn style(&self) -> &str;
    fn preview(&self, dark: bool) -> Result<Page>;
}
pub struct AvailableSet<'a> {
    pub id: &'a str,
    pub en: &'a str,
    pub ar: &'a str,
}
pub enum Row<'a> {
    Shape(&'static crate::shapes::Entry),
    Cloud(&'a dyn Icon),
    GetOfficialSet(&'a AvailableSet<'a>),
}
fn normalize(s: &str) -> String {
    s.chars()
        .take(256)
        .filter(|c| !matches!(c, 'ـ' | 'ً'..='ْ'))
        .map(|c| match c {
            'أ' | 'إ' | 'آ' => 'ا',
            'ى' => 'ي',
            _ => c.to_ascii_lowercase(),
        })
        .collect()
}
pub fn search<'a>(
    query: &str,
    group: Option<&str>,
    icons: &'a [&'a dyn Icon],
    available: &'a [AvailableSet<'a>],
) -> Vec<Row<'a>> {
    let q = normalize(query);
    let matches = |set: &str, fields: &[&str]| {
        group.is_none_or(|g| g == set)
            && (q.is_empty() || fields.iter().any(|v| normalize(v).contains(&q)))
    };
    let mut rows: Vec<_> = LIBRARY
        .iter()
        .filter(|e| matches(e.group, &[e.en, e.ar, e.key, e.group]))
        .map(Row::Shape)
        .collect();
    for &icon in icons {
        if matches(icon.set(), &[icon.id(), icon.en(), icon.ar()])
            || matches(icon.set(), icon.keywords())
        {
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
impl Row<'_> {
    pub fn preview(&self, dark: bool) -> Result<Option<Page>> {
        let e = match self {
            Self::Cloud(icon) => return icon.preview(dark).map(Some),
            Self::GetOfficialSet(_) => return Ok(None),
            Self::Shape(e) => e,
        };
        let mut p = Page::new(e.en, 64., 48.);
        let b = match e.key {
            "umlActor" => Box2::new(22., 5., 20., 38.),
            "mxgraph.bpmn.event" | "mxgraph.bpmn.gateway2" | "star" => Box2::new(14., 6., 36., 36.),
            _ => Box2::new(7., 8., 50., 32.),
        };
        for mut layer in geometry(e.key, b)?.layers {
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
            Self::Shape(e) => Some(format!("shape={};whiteSpace=wrap;", e.key)),
            Self::Cloud(icon) => Some(icon.style().to_owned()),
            Self::GetOfficialSet(_) => None,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grouped() {
        assert_eq!(search("إِطَار", Some("UML"), &[], &[]).len(), 1);
        assert_eq!(search("AcTor", None, &[], &[]).len(), 1);
        for row in search("", None, &[], &[]) {
            for dark in [false, true] {
                assert!(row.preview(dark).unwrap().is_some())
            }
        }
    }
}
