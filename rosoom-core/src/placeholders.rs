// SPDX-License-Identifier: MPL-2.0
//! `%name%` in a label stands for a value of the cell, of what holds it, of
//! the page or of the file. The label keeps the name and only pictures of the
//! page show the value, so a saved file still has its placeholders.
use roxmltree::Node;
use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap},
};

/// The variables of a file.
pub(crate) type Vars = BTreeMap<String, String>;

pub(crate) fn file_vars(root: Node) -> Vars {
    use serde_json::{Map, Value};
    let Some(json) = root.attribute("vars") else {
        return Vars::new();
    };
    let vars: Map<String, Value> = serde_json::from_str(json).unwrap_or_default();
    vars.into_iter()
        .filter_map(|(name, value)| match value {
            Value::Null => None,
            Value::String(text) => Some((name, text)),
            other => Some((name, other.to_string())),
        })
        .collect()
}

/// What the names stand for that do not belong to one cell.
pub(crate) struct Page<'a> {
    pub name: &'a str,
    pub number: usize,
    pub count: usize,
    pub vars: &'a Vars,
    /// Bytes of text the values may still add, so that a small file cannot
    /// grow without end.
    pub room: Cell<usize>,
}

impl<'a> Page<'a> {
    pub(crate) fn new(name: &'a str, number: usize, count: usize, vars: &'a Vars) -> Self {
        Self {
            name,
            number,
            count,
            vars,
            room: Cell::new(1024 * 1024),
        }
    }

    fn value(&self, name: &str) -> Option<String> {
        match name {
            "page" => Some(self.name.into()),
            "pagenumber" => Some(self.number.to_string()),
            "pagecount" => Some(self.count.to_string()),
            _ => self.vars.get(name).cloned(),
        }
    }
}

#[derive(Debug, Default)]
struct Holder {
    values: Vec<(String, String)>,
    parent: Option<String>,
}

/// The values the cells of one page hold, and which labels ask for them.
#[derive(Debug, Default)]
pub(crate) struct Fields {
    holders: HashMap<String, Holder>,
    /// From the name a label has in the caller to the id of its cell.
    labels: HashMap<String, String>,
}

impl Fields {
    /// `None` when no label of the page has placeholders.
    pub(crate) fn capture(model: Node, key: impl Fn(Node, &str) -> Option<String>) -> Option<Self> {
        let mut fields = Self::default();
        let cells = || model.descendants().filter(|n| n.has_tag_name("mxCell"));
        for cell in cells() {
            let object = wrapper(cell);
            if object.and_then(|o| o.attribute("placeholders")) == Some("1")
                && let Some(id) = id(cell)
                && let Some(key) = key(cell, id)
            {
                fields.labels.insert(key, id.into());
            }
        }
        if fields.labels.is_empty() {
            return None;
        }
        for cell in cells() {
            let Some(id) = id(cell) else { continue };
            let values = wrapper(cell)
                .into_iter()
                .flat_map(|o| o.attributes())
                .map(|a| (a.name().into(), a.value().into()))
                .collect();
            let parent = cell.attribute("parent").map(str::to_owned);
            fields.holders.insert(id.into(), Holder { values, parent });
        }
        Some(fields)
    }

    pub(crate) fn has(&self, key: &str) -> bool {
        self.labels.contains_key(key)
    }

    /// The label with its values, or `None` when it stays as it is.
    pub(crate) fn fill(&self, key: &str, label: &str, page: &Page) -> Option<String> {
        let id = self.labels.get(key)?;
        let filled = fill(label, |name| {
            if name == "id" {
                return Some(id.clone());
            }
            let mut next = Some(id);
            // Bounded, because the parents of a damaged file can form a ring.
            for _ in 0..64 {
                let Some(holder) = next.and_then(|id| self.holders.get(id)) else {
                    break;
                };
                if let Some((_, value)) = holder.values.iter().find(|(n, _)| n == name) {
                    return Some(value.clone());
                }
                next = holder.parent.as_ref();
            }
            page.value(name)
        })?;
        let more = filled.len().saturating_sub(label.len());
        let room = page.room.get().checked_sub(more)?;
        if filled.len() > 16384 {
            return None;
        }
        page.room.set(room);
        Some(filled)
    }
}

fn wrapper<'a, 'b>(cell: Node<'a, 'b>) -> Option<Node<'a, 'b>> {
    cell.parent_element()
        .filter(|n| matches!(n.tag_name().name(), "object" | "UserObject"))
}

fn id<'a>(cell: Node<'a, '_>) -> Option<&'a str> {
    cell.attribute("id")
        .or_else(|| wrapper(cell)?.attribute("id"))
}

/// Names hold no spaces, quotes, braces or `=;^`. `%%name%` shows `%name%`,
/// and a name without a value stays as it is written.
fn fill(text: &str, value: impl Fn(&str) -> Option<String>) -> Option<String> {
    let mut out = String::new();
    let (mut kept, mut at) = (0, 0);
    while let Some(start) = text[at..].find('%').map(|i| at + i) {
        let rest = &text[start + 1..];
        let end = rest.find(['%', '{', '}', '^', ' ', '"', '\'', '=', ';']);
        let Some(name) = end
            .filter(|&n| n > 0 && rest[n..].starts_with('%'))
            .map(|n| &rest[..n])
        else {
            at = start + 1;
            continue;
        };
        at = start + name.len() + 2;
        let new = if start > kept && text[..start].ends_with('%') {
            Some(format!("{name}%"))
        } else if matches!(name, "label" | "tooltip") {
            None
        } else {
            value(name)
        };
        if let Some(new) = new {
            out.push_str(&text[kept..start]);
            out.push_str(&new);
            kept = at;
        }
    }
    (kept > 0).then(|| out + &text[kept..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_filled_and_everything_else_stays() {
        let value = |name: &str| match name {
            "project" => Some("مشروع ألفا".to_owned()),
            "empty" => Some(String::new()),
            "loop" => Some("%loop%".into()),
            _ => None,
        };
        for (text, shown) in [
            ("%project%", "مشروع ألفا"),
            ("الاسم: %project%، %project%", "الاسم: مشروع ألفا، مشروع ألفا"),
            ("[%empty%]", "[]"),
            ("%loop%", "%loop%"),
            ("a %%project% b", "a %project% b"),
            ("%unknown% %project%", "%unknown% مشروع ألفا"),
            ("100% of %project%", "100% of مشروع ألفا"),
        ] {
            assert_eq!(fill(text, value).as_deref(), Some(shown), "{text}");
        }
        for text in [
            "",
            "%",
            "%%",
            "50% / 60%",
            "%label%",
            "%date{yyyy}%",
            "%a b%",
        ] {
            assert_eq!(fill(text, value), None, "{text}");
        }
    }
}
