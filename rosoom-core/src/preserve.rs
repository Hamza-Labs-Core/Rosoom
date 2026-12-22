// SPDX-License-Identifier: MPL-2.0
//! Draw.io source overlay. A comparison between two outputs of the same
//! writer identifies edits without treating implicit defaults as user edits.
//! Original XML, including extensions, is immutable and shared by undo states.
use crate::write::escape_xml_attr;
use anyhow::{Context, Result, ensure};
use roxmltree::{Document, Node};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    sync::Arc,
};

#[derive(Clone, Debug, Default)]
pub(crate) struct Origin(Option<Arc<Source>>);
// Provenance is not part of the editable state.
impl PartialEq for Origin {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Debug)]
struct Source {
    model: String,
    diagram_attrs: String,
    before: String,
    keys: HashMap<usize, String>,
}
type Edits = Vec<(Range<usize>, String)>;
fn apply(source: &str, mut changes: Edits) -> Result<String> {
    changes.sort_by_key(|(r, _)| (r.start, r.end));
    let mut result = String::new();
    let mut cursor = 0;
    for (range, value) in changes {
        ensure!(cursor <= range.start, "overlapping cell changes");
        result.push_str(&source[cursor..range.start]);
        result.push_str(&value);
        cursor = range.end;
    }
    result.push_str(&source[cursor..]);
    Ok(result)
}
fn attribute(changes: &mut Edits, node: Node, key: &str, value: Option<&str>) {
    let mut encoded = String::new();
    if let Some(v) = value {
        escape_xml_attr(v, &mut encoded);
    }
    if let Some(attr) = node.attribute_node(key) {
        if value.is_none() {
            changes.push((attr.range(), String::new()));
        } else if value != Some(attr.value()) {
            changes.push((attr.range_value(), encoded));
        }
    } else if value.is_some() {
        let pos = node.range().start + 1 + node.tag_name().name().len();
        changes.push((pos..pos, format!(" {key}=\"{encoded}\"")));
    }
}
fn raw<'a>(node: Node<'_, 'a>) -> &'a str {
    &node.document().input_text()[node.range()]
}
fn container<'a, 'b>(c: Node<'a, 'b>) -> Node<'a, 'b> {
    c.parent_element()
        .filter(|p| matches!(p.tag_name().name(), "object" | "UserObject"))
        .unwrap_or(c)
}
fn cell_map<'a>(doc: &'a Document<'a>) -> HashMap<&'a str, Node<'a, 'a>> {
    doc.descendants()
        .filter(|n| n.has_tag_name("mxCell"))
        .filter_map(|n| Some((n.attribute("id")?, n)))
        .collect()
}
fn style_parts(style: &str) -> BTreeMap<&str, &str> {
    style
        .split(';')
        .filter_map(|kv| kv.split_once('='))
        .collect()
}
fn update_style(changes: &mut Edits, cell: Node, old: Node, new: Node) {
    let input = cell.attribute("style").unwrap_or_default();
    let a = style_parts(old.attribute("style").unwrap_or_default());
    let b = style_parts(new.attribute("style").unwrap_or_default());
    let mut delta: BTreeMap<_, _> = a
        .keys()
        .chain(b.keys())
        .filter(|k| a.get(*k) != b.get(*k))
        .map(|&k| (k, b.get(k).copied()))
        .collect();
    if old.attribute("value") != new.attribute("value")
        && style_parts(input).get("html") == Some(&"1")
        && b.get("html") != Some(&"1")
    {
        delta.insert("html", Some("0"));
    }
    if delta.is_empty() {
        return;
    }
    let mut result = String::new();
    for part in input.split_inclusive(';') {
        let key = part.split_once('=').map(|(k, _)| k);
        if key.is_none_or(|k| !delta.contains_key(k)) {
            result.push_str(part);
        }
    }
    for (key, value) in delta {
        if let Some(v) = value {
            if !result.is_empty() && !result.ends_with(';') {
                result.push(';');
            }
            result.push_str(key);
            result.push('=');
            result.push_str(v);
            result.push(';');
        }
    }
    attribute(changes, cell, "style", Some(&result));
}
fn geometry<'a, 'b>(n: Node<'a, 'b>) -> Option<Node<'a, 'b>> {
    n.children().find(|g| g.has_tag_name("mxGeometry"))
}
fn update_geometry(changes: &mut Edits, cell: Node, old: Node, new: Node) -> Result<()> {
    let (Some(a), Some(b)) = (geometry(old), geometry(new)) else {
        return Ok(());
    };
    if raw(a) == raw(b) {
        return Ok(());
    }
    let Some(g) = geometry(cell) else {
        return append_children(changes, cell, raw(b));
    };
    for k in ["x", "y", "width", "height"] {
        if a.attribute(k) != b.attribute(k) {
            attribute(changes, g, k, b.attribute(k));
        }
    }
    let mut added = String::new();
    for role in ["sourcePoint", "targetPoint", "points"] {
        fn child<'a, 'b>(n: Node<'a, 'b>, role: &str) -> Option<Node<'a, 'b>> {
            n.children().find(|v| v.attribute("as") == Some(role))
        }
        let previous = child(a, role).map(raw);
        let current = child(b, role).map(raw);
        if previous == current {
            continue;
        }
        if let Some(existing) = child(g, role) {
            changes.push((existing.range(), current.unwrap_or("").to_owned()));
        } else if let Some(v) = current {
            added.push_str(v);
        }
    }
    append_children(changes, g, &added)
}
fn append_children(changes: &mut Edits, n: Node, xml: &str) -> Result<()> {
    if xml.is_empty() {
        return Ok(());
    }
    if raw(n).ends_with("/>") {
        let end = n.range().end;
        changes.push((end - 2..end, format!(">{xml}</{}>", n.tag_name().name())));
    } else {
        let end = n.range().start + raw(n).rfind("</").context("missing closing element")?;
        changes.push((end..end, xml.into()));
    }
    Ok(())
}
impl Origin {
    pub(crate) fn capture(
        model: Node,
        diagram: Option<Node>,
        before: String,
        keys: HashMap<usize, String>,
    ) -> Self {
        let mut attrs = String::new();
        if let Some(page) = diagram {
            for a in page.attributes().filter(|a| a.name() != "name") {
                attrs.push(' ');
                attrs.push_str(&page.document().input_text()[a.range()]);
            }
        }
        Self(Some(Arc::new(Source {
            model: raw(model).into(),
            diagram_attrs: attrs,
            before,
            keys,
        })))
    }

    pub(crate) fn write(&self, generated: &str, out: &mut String) -> Result<()> {
        let Some(source) = self.0.as_ref() else {
            out.push_str(generated);
            return Ok(());
        };
        let current = Document::parse(generated)?;
        out.push_str("  <diagram");
        out.push_str(&source.diagram_attrs);
        out.push_str(" name=\"");
        escape_xml_attr(
            current.root_element().attribute("name").unwrap_or_default(),
            out,
        );
        out.push_str("\">\n");
        if source.before == generated {
            out.push_str(&source.model);
        } else {
            out.push_str(&source.overlay(&current)?);
        }
        out.push_str("\n  </diagram>\n");
        Ok(())
    }
}
impl Source {
    fn overlay(&self, current: &Document) -> Result<String> {
        let orig = Document::parse(&self.model)?;
        let before = Document::parse(&self.before)?;
        let root = orig.root_element();
        let mut changes = vec![];
        fn model<'a>(d: &'a Document<'a>) -> Node<'a, 'a> {
            d.descendants()
                .find(|n| n.has_tag_name("mxGraphModel"))
                .unwrap()
        }
        for k in ["pageWidth", "pageHeight", "background"] {
            if model(&before).attribute(k) != model(current).attribute(k) {
                attribute(&mut changes, root, k, model(current).attribute(k));
            }
        }
        let old = cell_map(&before);
        let new = cell_map(current);
        let mut ids = HashMap::new();
        let mut used = HashSet::new();
        let mut original = Vec::new();
        for c in root.descendants().filter(|c| c.has_tag_name("mxCell")) {
            let id = c.attribute("id").or_else(|| container(c).attribute("id"));
            if let Some(id) = id {
                used.insert(id.to_string());
            }
            if let Some(k) = self.keys.get(&c.range().start) {
                if let Some(id) = id {
                    ids.insert(k.as_str(), id.to_string());
                }
                original.push((c, k.as_str()));
            }
        }
        let mut pending = Vec::new();
        for cell in current.descendants().filter(|n| n.has_tag_name("mxCell")) {
            let key = cell.attribute("id").context("missing generated id")?;
            if old.contains_key(key) {
                continue;
            }
            let mut id = key.to_owned();
            while used.contains(&id) {
                id.push('_');
            }
            used.insert(id.clone());
            ids.insert(key, id);
            pending.push(cell);
        }
        for (c, k) in original {
            let Some(&a) = old.get(k) else { continue };
            let Some(&b) = new.get(k) else {
                changes.push((container(c).range(), String::new()));
                continue;
            };
            if raw(a) == raw(b) {
                continue;
            }
            if a.attribute("value") != b.attribute("value") {
                let wrapper = container(c);
                if wrapper != c && !c.has_attribute("value") {
                    attribute(&mut changes, wrapper, "label", b.attribute("value"));
                } else {
                    attribute(&mut changes, c, "value", b.attribute("value"));
                }
            }
            for name in ["visible", "collapsed", "source", "target", "parent"] {
                if a.attribute(name) != b.attribute(name) {
                    let v = b.attribute(name).map(|v| {
                        if matches!(name, "visible" | "collapsed") {
                            v
                        } else {
                            ids.get(v).map_or(v, String::as_str)
                        }
                    });
                    attribute(&mut changes, c, name, v);
                }
            }
            update_style(&mut changes, c, a, b);
            update_geometry(&mut changes, c, a, b)?;
        }
        let mut added = String::new();
        for cell in pending {
            let mut edits = vec![];
            for key in ["id", "parent", "source", "target"] {
                if let Some(id) = cell.attribute(key).and_then(|id| ids.get(id)) {
                    attribute(&mut edits, cell, key, Some(id));
                }
            }
            for (r, _) in &mut edits {
                r.start -= cell.range().start;
                r.end -= cell.range().start;
            }
            added.push_str(&apply(raw(cell), edits)?);
        }
        append_children(
            &mut changes,
            root.children()
                .find(|n| n.has_tag_name("root"))
                .unwrap_or(root),
            &added,
        )?;
        apply(&self.model, changes)
    }
}
