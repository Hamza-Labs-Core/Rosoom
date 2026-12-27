// SPDX-License-Identifier: MPL-2.0
//! `%name%` in a label stands for a value of the cell, of what holds it, of
//! the page or of the file. The label keeps the name and only pictures of the
//! page show the value, so a saved file still has its placeholders.
use crate::edit::CellData;
use roxmltree::Node;
use std::{
    cell::{Cell, OnceCell},
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

/// One variable of the file.
#[derive(Clone, Debug)]
struct Var {
    name: String,
    /// `None` for a `null`, which stands for nothing.
    text: Option<String>,
    /// The value as the file writes it, so that a number keeps all its digits.
    json: String,
}

/// The variables of a file, in its order.
#[derive(Clone, Debug, Default)]
pub(crate) struct Vars {
    all: Vec<Var>,
    /// The file has something else in their place.
    unreadable: bool,
}

impl Vars {
    pub(crate) const NONE: Self = Self {
        all: Vec::new(),
        unreadable: false,
    };

    fn get(&self, name: &str) -> Option<&str> {
        let var = self.all.iter().find(|v| v.name == name)?;
        var.text.as_deref()
    }

    /// `None` when they cannot be read.
    pub(crate) fn entries(&self) -> Option<Vec<(String, String)>> {
        let shown = self
            .all
            .iter()
            .filter_map(|v| Some((v.name.clone(), v.text.clone()?)));
        (!self.unreadable).then(|| shown.collect())
    }

    /// The same variables with these names and values. What is not changed stays
    /// as the file writes it.
    pub(crate) fn with(&self, entries: &[(String, String)]) -> Self {
        let mut new: HashMap<&str, &str> = entries.iter().map(|(n, v)| (&**n, &**v)).collect();
        let mut all = Vec::new();
        for var in &self.all {
            match new.remove(var.name.as_str()) {
                Some(text) if var.text.as_deref() == Some(text) => all.push(var.clone()),
                Some(text) => {
                    let number = |s: &str| serde_json::from_str::<serde_json::Number>(s).is_ok();
                    let json = if number(&var.json) && number(text) && text.trim() == text {
                        text.to_owned()
                    } else {
                        quoted(text)
                    };
                    all.push(Var {
                        name: var.name.clone(),
                        text: Some(text.into()),
                        json,
                    });
                }
                None if var.text.is_none() => all.push(var.clone()),
                None => {}
            }
        }
        for (name, text) in entries {
            if new.remove(name.as_str()).is_some() {
                all.push(Var {
                    name: name.clone(),
                    text: Some(text.clone()),
                    json: quoted(text),
                });
            }
        }
        Self {
            all,
            unreadable: false,
        }
    }

    /// What the file has for them. `None` without any.
    pub(crate) fn json(&self) -> Option<String> {
        let all: Vec<_> = self
            .all
            .iter()
            .map(|v| format!("{}:{}", quoted(&v.name), v.json))
            .collect();
        (!all.is_empty()).then(|| format!("{{{}}}", all.join(",")))
    }

    pub(crate) fn bytes(&self) -> usize {
        let sizes = self.all.iter().map(|v| {
            let text = v.text.as_ref().map_or(0, String::len);
            96 + v.name.len() + text + v.json.len()
        });
        sizes.sum()
    }
}

fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

pub(crate) fn file_vars(root: Node) -> Vars {
    use serde_json::{Value, value::RawValue};
    let Some(json) = crate::preserve::unqualified(root, "vars")
        .map(|a| a.value())
        .filter(|v| !v.trim().is_empty())
    else {
        return Vars::default();
    };
    let Ok(vars) = serde_json::from_str::<BTreeMap<String, &RawValue>>(json) else {
        return Vars {
            all: Vec::new(),
            unreadable: true,
        };
    };
    let mut vars: Vec<_> = vars.into_iter().collect();
    // Each one is a piece of the text, so this is their order in the file.
    vars.sort_by_key(|(_, raw)| raw.get().as_ptr() as usize);
    let all = vars.into_iter().map(|(name, raw)| {
        let json = raw.get();
        let text = match serde_json::from_str(json) {
            Ok(Value::Null) => None,
            Ok(Value::String(text)) => Some(text),
            _ => Some(json.to_owned()),
        };
        Var {
            name,
            text,
            json: json.into(),
        }
    });
    Vars {
        all: all.collect(),
        unreadable: false,
    }
}

/// The date and the time as a label shows them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    pub date: String,
    pub time: String,
    pub both: String,
}

/// What `%filename%`, `%date%`, `%time%` and `%timestamp%` stand for. They stay
/// as they are written where nobody says it.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    pub file_name: Option<String>,
    pub now: Option<fn() -> Now>,
}

/// What the names stand for that do not belong to one cell.
pub(crate) struct Page<'a> {
    pub(crate) name: &'a str,
    number: usize,
    count: usize,
    vars: &'a Vars,
    shown: &'a Shown,
    now: OnceCell<Option<Now>>,
    /// Bytes of text the values may still add, so that a small file cannot
    /// grow without end.
    room: Cell<usize>,
}

impl<'a> Page<'a> {
    pub(crate) fn new(
        name: &'a str,
        number: usize,
        count: usize,
        vars: &'a Vars,
        shown: &'a Shown,
    ) -> Self {
        Self {
            name,
            number,
            count,
            vars,
            shown,
            now: OnceCell::new(),
            room: Cell::new(1024 * 1024),
        }
    }

    pub(crate) fn value(&self, name: &str) -> Option<String> {
        let now = || {
            let now = self.now.get_or_init(|| self.shown.now.map(|now| now()));
            now.clone()
        };
        match name {
            "page" => Some(self.name.into()),
            "pagenumber" => Some(self.number.to_string()),
            "pagecount" => Some(self.count.to_string()),
            "date" => now().map(|now| now.date),
            "time" => now().map(|now| now.time),
            "timestamp" => now().map(|now| now.both),
            _ => {
                let own = self.vars.get(name).map(str::to_owned);
                own.or_else(|| self.shown.file_name.clone().filter(|_| name == "filename"))
            }
        }
    }

    /// The label with its values, or `None` when it stays as it is.
    pub(crate) fn fill(
        &self,
        label: &str,
        value: impl Fn(&str) -> Option<String>,
    ) -> Option<String> {
        let filled = fill(label, value)?;
        let more = filled.len().saturating_sub(label.len());
        let room = self.room.get().checked_sub(more)?;
        if filled.len() > 16384 {
            return None;
        }
        self.room.set(room);
        Some(filled)
    }
}

#[derive(Debug, Default)]
struct Holder {
    values: Vec<(String, String)>,
    parent: Option<String>,
}

impl Holder {
    fn of(cell: Node) -> Self {
        let values = wrapper(cell)
            .into_iter()
            .flat_map(|o| o.attributes())
            .map(|a| (a.name().into(), a.value().into()));
        Self {
            values: values.collect(),
            parent: cell.attribute("parent").map(str::to_owned),
        }
    }
    fn value(&self, name: &str) -> Option<&str> {
        let mut values = self.values.iter();
        values.find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// The values the cells of one page of a file hold, and which labels ask for
/// them.
#[derive(Debug, Default)]
pub(crate) struct Fields {
    holders: HashMap<String, Holder>,
    labels: HashSet<String>,
}

impl Fields {
    /// `None` when no label of the page has placeholders.
    pub(crate) fn capture(model: Node) -> Option<Self> {
        let cells = || model.descendants().filter(|n| n.has_tag_name("mxCell"));
        let labels: HashSet<_> = cells()
            .filter(|c| wrapper(*c).and_then(|o| o.attribute("placeholders")) == Some("1"))
            .filter_map(|c| id(c).map(str::to_owned))
            .collect();
        if labels.is_empty() {
            return None;
        }
        let holders = cells().filter_map(|c| Some((id(c)?.into(), Holder::of(c))));
        Some(Self {
            holders: holders.collect(),
            labels,
        })
    }

    /// The label with its values, or `None` when it stays as it is.
    pub(crate) fn fill(&self, id: &str, label: &str, page: &Page) -> Option<String> {
        self.labels.get(id)?;
        page.fill(label, |name| {
            if name == "id" {
                return Some(id.into());
            }
            let mut next = Some(id);
            // Bounded, because the parents of a damaged file can form a ring.
            for _ in 0..64 {
                let Some(holder) = next.and_then(|id| self.holders.get(id)) else {
                    break;
                };
                if let Some(value) = holder.value(name) {
                    return Some(value.into());
                }
                next = holder.parent.as_deref();
            }
            page.value(name)
        })
    }
}

/// What the editor does not know about the cells of a page: their names in the
/// file, what its layers hold, and the groups it leaves out.
#[derive(Debug)]
pub(crate) struct Kin {
    /// From the name a cell has in the editor to the one in the file, and back.
    ids: HashMap<String, String>,
    keys: HashMap<String, String>,
    holders: HashMap<String, Holder>,
}

impl Kin {
    /// `None` when no cell of the page holds a value.
    pub(crate) fn capture<'k>(
        model: Node,
        key: impl Fn(Node) -> Option<&'k String>,
    ) -> Option<Self> {
        let cells = || model.descendants().filter(|n| n.has_tag_name("mxCell"));
        cells().find(|c| wrapper(*c).is_some())?;
        let (mut ids, mut keys, mut holders) = (HashMap::new(), HashMap::new(), HashMap::new());
        for cell in cells() {
            let Some(id) = id(cell) else { continue };
            if let Some(key) = key(cell) {
                ids.insert(key.clone(), id.to_owned());
                keys.insert(id.to_owned(), key.clone());
            }
            holders.insert(id.to_owned(), Holder::of(cell));
        }
        Some(Self { ids, keys, holders })
    }

    pub(crate) fn id(&self, key: &str) -> Option<&str> {
        self.ids.get(key).map(String::as_str)
    }

    /// The value that this cell had in the file.
    pub(crate) fn held(&self, key: &str, name: &str) -> Option<&str> {
        self.holders.get(self.id(key)?)?.value(name)
    }

    /// The value that a group between a cell and what it is in has, when that is
    /// still what it was in.
    pub(crate) fn between(&self, key: &str, parent: &str, name: &str) -> Option<&str> {
        let mut found = None;
        let mut next = self.holders.get(self.id(key)?)?.parent.as_deref();
        for _ in 0..64 {
            let id = next?;
            if let Some(key) = self.keys.get(id) {
                return found.filter(|_| key == parent);
            }
            let holder = self.holders.get(id)?;
            found = found.or_else(|| holder.value(name));
            next = holder.parent.as_deref();
        }
        None
    }
}

pub(crate) fn wrapper<'a, 'b>(cell: Node<'a, 'b>) -> Option<Node<'a, 'b>> {
    cell.parent_element()
        .filter(|n| matches!(n.tag_name().name(), "object" | "UserObject"))
}

fn id<'a>(cell: Node<'a, '_>) -> Option<&'a str> {
    cell.attribute("id")
        .or_else(|| wrapper(cell)?.attribute("id"))
}

/// The names and values around a cell. Those that draw.io uses itself are left
/// out.
pub(crate) fn data(cell: Node) -> Option<Arc<CellData>> {
    let around = wrapper(cell);
    let own = |name: &str| matches!(name, "id" | "label" | "placeholders");
    let mut data = CellData {
        fills: around.and_then(|n| n.attribute("placeholders")) == Some("1"),
        entries: around
            .into_iter()
            .flat_map(|n| n.attributes())
            .filter(|a| a.namespace().is_none() && !own(a.name()))
            .map(|a| (a.name().into(), a.value().into()))
            .collect(),
    };
    for name in ["link", "tooltip"] {
        if let Some(value) = cell.attribute(name) {
            data.entries.retain(|(key, _)| key != name);
            data.entries.push((name.into(), value.into()));
        }
    }
    (!data.is_empty()).then(|| Arc::new(data))
}

/// The cell of the page itself, which holds its data.
pub(crate) fn page_cell<'a, 'b>(model: Node<'a, 'b>) -> Option<Node<'a, 'b>> {
    let cells = || model.descendants().filter(|n| n.has_tag_name("mxCell"));
    cells().find(|c| id(*c) == Some("0")).or_else(|| {
        cells().find(|c| {
            !["parent", "vertex", "edge"]
                .iter()
                .any(|k| c.has_attribute(*k))
        })
    })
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
    fn file_values_keep_how_they_are_written() {
        let xml =
            r#"<mxfile vars='{"z":1e400,"a":"\u0645","none":null,"big":12345678901234567890}'/>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let vars = file_vars(doc.root_element());
        let mut entries = vars.entries().unwrap();
        let shown: Vec<_> = entries.iter().map(|(n, v)| (&**n, &**v)).collect();
        assert_eq!(
            shown,
            [("z", "1e400"), ("a", "م"), ("big", "12345678901234567890")]
        );
        assert_eq!(vars.get("none"), None);
        entries[2].1 = "7".into();
        entries.push(("new".into(), "7".into()));
        assert_eq!(
            vars.with(&entries).json().unwrap(),
            r#"{"z":1e400,"a":"\u0645","none":null,"big":7,"new":"7"}"#
        );
        entries[2].1 = "seven".into();
        assert!(
            vars.with(&entries)
                .json()
                .unwrap()
                .contains(r#""big":"seven""#)
        );
        assert_eq!(vars.with(&[]).json().as_deref(), Some(r#"{"none":null}"#));
        assert_eq!(Vars::NONE.with(&[]).json(), None);

        let doc = roxmltree::Document::parse("<mxfile vars='[1]'/>").unwrap();
        assert_eq!(file_vars(doc.root_element()).entries(), None);
    }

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
