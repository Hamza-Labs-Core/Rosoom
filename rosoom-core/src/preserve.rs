// SPDX-License-Identifier: MPL-2.0
//! Draw.io source overlay. A comparison between two outputs of the same
//! writer identifies edits without treating implicit defaults as user edits.
//! Original XML, including extensions, is immutable and shared by undo states.
use crate::edit::SHARES;
use crate::write::escape_xml_attr;
use anyhow::{Context, Result, ensure};
use roxmltree::{Document, Node};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    sync::Arc,
};

#[derive(Clone, Debug, Default)]
pub(crate) struct Origin(Option<Arc<Source>>, pub(crate) Option<String>);
// Provenance is not part of the editable state.
impl PartialEq for Origin {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// What a file holds around its pages, word for word: the variables, settings
/// and namespaces of its first line, the elements Rosoom does not know, and
/// the comments before and after it all.
#[derive(Clone, Debug, Default)]
pub(crate) struct Around(Option<Arc<Wrapping>>);

#[derive(Debug)]
struct Wrapping {
    above: String,
    /// The opening tag, naming Rosoom.
    open: String,
    gaps: Vec<String>,
    vars: crate::placeholders::Vars,
    locked: bool,
    below: String,
}

impl Around {
    pub(crate) fn is_some(&self) -> bool {
        self.0.is_some()
    }
    pub(crate) fn vars(&self) -> &crate::placeholders::Vars {
        static NONE: crate::placeholders::Vars = crate::placeholders::Vars::NONE;
        self.0.as_ref().map_or(&NONE, |around| &around.vars)
    }
    pub(crate) fn locked(&self) -> bool {
        self.0.as_ref().is_some_and(|around| around.locked)
    }
    pub(crate) fn capture(root: Node) -> Result<Self> {
        if !root.has_tag_name("mxfile") {
            return Ok(Self::default());
        }
        let mut edits = vec![];
        attribute(&mut edits, root, "host", Some("Rosoom"));
        let whole = raw(root);
        let end = opening_end(whole)?;
        for (range, _) in &mut edits {
            range.start -= root.range().start;
            range.end -= root.range().start;
        }
        let mut gaps = vec![String::new()];
        for child in root.children() {
            if is_page(child) {
                gaps.push(String::new());
            } else if !child.is_text() {
                let part = gaps.last_mut().unwrap();
                part.push_str("  ");
                part.push_str(raw(child));
                part.push('\n');
            }
        }
        let (mut above, mut below) = (String::new(), String::new());
        for node in root.document().root().children().filter(|n| *n != root) {
            let part = if node.range().start < root.range().start {
                &mut above
            } else {
                &mut below
            };
            part.push_str(raw(node));
            part.push('\n');
        }
        Ok(Self(Some(Arc::new(Wrapping {
            above,
            open: apply(&whole[..end], edits)?,
            gaps,
            vars: crate::placeholders::file_vars(root),
            locked: matches!(
                unqualified(root, "locked").map(|a| a.value()),
                Some("1" | "true")
            ),
            below,
        }))))
    }

    /// Write what is before the pages, with `vars` if they were changed.
    pub(crate) fn open(
        &self,
        pages: usize,
        vars: Option<&crate::placeholders::Vars>,
        out: &mut String,
    ) -> Result<()> {
        let json = vars.map(|v| v.json());
        let Some(around) = &self.0 else {
            out.push_str("<mxfile host=\"Rosoom\"");
            if let Some(json) = json.flatten() {
                out.push_str(" vars=\"");
                escape_xml_attr(&json, out);
                out.push('"');
            }
            out.push_str(">\n");
            return Ok(());
        };
        // Parsed again only to set the number of pages, when the file says it.
        let line = format!("{}</mxfile>", around.open);
        let doc = Document::parse(&line)?;
        let mut edits = vec![];
        if unqualified(doc.root_element(), "pages").is_some() {
            let count = pages.to_string();
            attribute(&mut edits, doc.root_element(), "pages", Some(&count));
        }
        if let Some(json) = json {
            attribute(&mut edits, doc.root_element(), "vars", json.as_deref());
        }
        out.push_str(&around.above);
        out.push_str(&apply(&around.open, edits)?);
        out.push('\n');
        out.push_str(&around.gaps[0]);
        Ok(())
    }

    /// Keep extensions between pages. Collect leftover gaps at the end
    /// when pages are deleted, and keep trailing elements after added pages.
    pub(crate) fn between(&self, index: usize, out: &mut String) {
        if let Some(around) = &self.0
            && index > 0
            && index + 1 < around.gaps.len()
        {
            out.push_str(&around.gaps[index]);
        }
    }

    pub(crate) fn close(&self, pages: usize, out: &mut String) {
        if let Some(around) = &self.0 {
            let first = pages.min(around.gaps.len() - 1).max(1);
            for gap in &around.gaps[first..] {
                out.push_str(gap);
            }
        }
        out.push_str("</mxfile>\n");
        if let Some(around) = &self.0 {
            out.push_str(&around.below);
        }
    }
}

#[derive(Debug)]
struct Source {
    /// What stands beside the diagram inside its page.
    preceding: String,
    beside: String,
    namespaces: Arc<str>,
    kin: Option<crate::placeholders::Kin>,
    model: String,
    diagram_id: Option<String>,
    diagram_attrs: String,
    compressed: Option<String>,
    before: String,
    keys: HashMap<usize, String>,
    node_ids: HashSet<u64>,
    /// A group with a label is not among its nodes.
    hides_a_label: bool,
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
/// roxmltree's string lookup matches local names in every namespace.
/// Extension attributes must never supply or replace a draw.io setting.
pub(crate) fn unqualified<'a, 'input>(
    node: Node<'a, 'input>,
    key: &str,
) -> Option<roxmltree::Attribute<'a, 'input>> {
    node.attributes()
        .find(|a| a.namespace().is_none() && a.name() == key)
}

fn attribute(changes: &mut Edits, node: Node, key: &str, value: Option<&str>) {
    let mut encoded = String::new();
    if let Some(v) = value {
        escape_xml_attr(v, &mut encoded);
    }
    if let Some(attr) = unqualified(node, key) {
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
pub(crate) fn is_page(node: Node) -> bool {
    node.has_tag_name("diagram")
        && node
            .parent_element()
            .is_some_and(|p| p.tag_name().namespace() == node.tag_name().namespace())
}

/// Namespace declarations are absent from Node::attributes(). A quoted '>'
/// in a declaration must not truncate the opening tag.
pub(crate) fn opening_end(xml: &str) -> Result<usize> {
    let mut quote = None;
    for (i, byte) in xml.bytes().enumerate() {
        match (quote, byte) {
            (None, b'>') => return Ok(i + 1),
            (None, b'\'' | b'"') => quote = Some(byte),
            (Some(q), b) if q == b => quote = None,
            _ => {}
        }
    }
    anyhow::bail!("missing opening tag")
}

/// Share file namespace bindings across pages, even for a large namespace URI.
pub(crate) fn file_namespaces(root: Node) -> Arc<str> {
    let mut attrs = String::new();
    for ns in root.namespaces() {
        if let Some(prefix) = ns.name() {
            attrs.push_str(" xmlns:");
            attrs.push_str(prefix);
            attrs.push_str("=\"");
            escape_xml_attr(ns.uri(), &mut attrs);
            attrs.push('"');
        }
    }
    attrs.into()
}

fn raw<'a>(node: Node<'_, 'a>) -> &'a str {
    &node.document().input_text()[node.range()]
}
fn container<'a, 'b>(c: Node<'a, 'b>) -> Node<'a, 'b> {
    c.parent_element()
        .filter(|p| matches!(p.tag_name().name(), "object" | "UserObject"))
        .unwrap_or(c)
}
fn cell_id<'a>(c: Node<'a, '_>) -> Option<&'a str> {
    c.attribute("id").or_else(|| container(c).attribute("id"))
}
/// The label of a cell of the writer.
fn label<'a>(c: Node<'a, '_>) -> Option<&'a str> {
    let around = container(c);
    let name = if around == c { "value" } else { "label" };
    around.attribute(name)
}
fn cell_map<'a>(doc: &'a Document<'a>) -> HashMap<&'a str, Node<'a, 'a>> {
    doc.descendants()
        .filter(|n| n.has_tag_name("mxCell"))
        .filter_map(|n| Some((cell_id(n)?, n)))
        .collect()
}
/// The names and values that the writer put around a cell.
fn held<'a>(c: Node<'a, '_>) -> Vec<(&'a str, &'a str)> {
    let around = container(c);
    if around == c {
        return Vec::new();
    }
    let all = around.attributes().map(|a| (a.name(), a.value()));
    all.filter(|(name, _)| !matches!(*name, "id" | "label"))
        .collect()
}
/// Change the names and values around a cell, and the label with them. A cell
/// that had none gets an element around it, as draw.io writes it.
fn update_data(changes: &mut Edits, cell: Node, old: Node, new: Node) {
    let relabelled = label(old) != label(new);
    let around = container(cell);
    let (was, now) = (held(old), held(new));
    // Older files put these directly on mxCell. When edited, migrate them
    // to the wrapper so a stale inner attribute cannot shadow the edit.
    if was != now {
        for name in ["link", "tooltip"] {
            if cell.has_attribute(name) {
                attribute(changes, cell, name, None);
            }
        }
    }
    if around == cell && !now.is_empty() && was != now {
        let source = cell.document().input_text();
        let mut open = String::from("<object label=\"");
        if relabelled {
            escape_xml_attr(label(new).unwrap_or_default(), &mut open);
        } else if let Some(value) = cell.attribute_node("value") {
            // As it was, unless a quote in it would end it here.
            match &source[value.range_value()] {
                raw if raw.contains('"') => escape_xml_attr(value.value(), &mut open),
                raw => open.push_str(raw),
            }
        }
        open.push('"');
        for (name, value) in now {
            open.push_str(&format!(" {name}=\""));
            escape_xml_attr(value, &mut open);
            open.push('"');
        }
        if let Some(id) = cell.attribute_node("id") {
            open.push(' ');
            open.push_str(&source[id.range()]);
        }
        open.push('>');
        let range = cell.range();
        changes.push((range.start..range.start, open));
        attribute(changes, cell, "id", None);
        attribute(changes, cell, "value", None);
        changes.push((range.end..range.end, "</object>".into()));
        return;
    }
    if relabelled {
        if around != cell && !cell.has_attribute("value") {
            attribute(changes, around, "label", label(new));
        } else {
            attribute(changes, cell, "value", label(new));
        }
    }
    if was == now {
        return;
    }
    let find = |all: &[(&str, &str)], name: &str| all.iter().any(|(n, _)| *n == name);
    for (name, _) in was
        .iter()
        .filter(|(name, _)| around != cell && !find(&now, name))
    {
        attribute(changes, around, name, None);
    }
    // A new one goes after the one before it, so that the list keeps its order.
    let mut place = around.range().start + 1 + around.tag_name().name().len();
    for (name, value) in now {
        if let Some(there) = around.attribute_node(name) {
            attribute(changes, around, name, Some(value));
            place = there.range().end;
        } else {
            let mut added = format!(" {name}=\"");
            escape_xml_attr(value, &mut added);
            added.push('"');
            changes.push((place..place, added));
        }
    }
}
fn style_parts(style: &str) -> BTreeMap<&str, &str> {
    style
        .split(';')
        .filter_map(|kv| kv.split_once('='))
        .collect()
}
/// The points of a connector, as they are written.
fn points<'a>(cell: Node<'_, 'a>) -> Option<&'a str> {
    let mut parts = geometry(cell)?.children();
    parts.find(|n| n.attribute("as") == Some("points")).map(raw)
}
/// What becomes of the mark beside the points of a curve.
#[derive(Clone, Copy, PartialEq)]
enum Mark<'a> {
    /// As it is in the file, with the points as they are there.
    Kept,
    /// Rosoom shapes the curve, or it is Rosoom's own and bent by hand, which
    /// has a mark too. The mark and its points are written together.
    Made(&'a str),
    /// The points that are written were made by hand.
    Gone,
}
fn curve_mark<'a>(cell: Node, old: Node, new: Node<'a, '_>) -> Mark<'a> {
    fn mark<'a>(n: Node<'a, '_>) -> Option<&'a str> {
        let style = style_parts(n.attribute("style")?);
        style.get(crate::edit::CURVE_MARK).copied()
    }
    let written = old.attribute("parent") != new.attribute("parent")
        || points(old) != points(new)
        || geometry(cell).is_none() && geometry(old).map(raw) != geometry(new).map(raw);
    let stale = points(cell).is_some() && mark(old) != mark(new);
    match mark(new) {
        Some(now) if written || stale => Mark::Made(now),
        None if mark(cell).is_some() && (written || stale) => Mark::Gone,
        _ => Mark::Kept,
    }
}
fn update_style(changes: &mut Edits, cell: Node, old: Node, new: Node, mark: Mark) {
    let moved = |end: &str| old.attribute(end) != new.attribute(end);
    if old.attribute("style") == new.attribute("style")
        && label(old) == label(new)
        && !moved("source")
        && !moved("target")
        && mark == Mark::Kept
    {
        return;
    }
    let input = cell.attribute("style").unwrap_or_default();
    let a = style_parts(old.attribute("style").unwrap_or_default());
    let b = style_parts(new.attribute("style").unwrap_or_default());
    let mut delta: BTreeMap<_, _> = a
        .keys()
        .chain(b.keys())
        .filter(|k| a.get(*k) != b.get(*k))
        .map(|&k| (k, b.get(k).copied()))
        .collect();
    match mark {
        Mark::Kept => delta.remove(crate::edit::CURVE_MARK),
        Mark::Made(mark) => delta.insert(crate::edit::CURVE_MARK, Some(mark)),
        Mark::Gone => delta.insert(crate::edit::CURVE_MARK, None),
    };
    if cell.has_attribute("locked")
        && let Some(&v) = delta.get("locked")
    {
        attribute(changes, cell, "locked", v);
    }
    if label(old) != label(new)
        && style_parts(input).get("html") == Some(&"1")
        && b.get("html") != Some(&"1")
    {
        delta.insert("html", Some("0"));
    }
    let source = style_parts(input);
    if delta.contains_key("fontFamily") && source.contains_key("fontSource") {
        delta.insert("fontSource", None);
    }
    // One opacity for the whole connector would still count for its line, and
    // draw.io multiplies the two.
    if cell.attribute("edge") == Some("1")
        && !b.contains_key("opacity")
        && source.contains_key("opacity")
        && delta.contains_key("strokeOpacity")
    {
        delta.insert("opacity", None);
    }
    // The same for a shape: once one part has its own, all of them do.
    if cell.attribute("vertex") == Some("1")
        && !b.contains_key("opacity")
        && let Some(&whole) = source.get("opacity")
        && SHARES.iter().any(|key| delta.contains_key(key))
    {
        delta.insert("opacity", None);
        for key in SHARES {
            if let Some(&v) = b.get(key) {
                delta.insert(key, Some(v));
            } else if key != "textOpacity" && !a.contains_key(key) && !source.contains_key(key) {
                delta.insert(key, Some(whole));
            }
        }
    }
    // An end that was moved drops all that the file said about its old place,
    // also what had no meaning while that end was free.
    for (end, prefix) in [("source", "exit"), ("target", "entry")] {
        if moved(end) || delta.keys().any(|k| k.starts_with(prefix)) {
            let old = style_parts(input).into_keys();
            for key in old.filter(|k| k.starts_with(prefix)) {
                delta.entry(key).or_insert(b.get(key).copied());
            }
        }
    }
    // The names without a value, such as `ellipse;`.
    let names = |n: Node| -> Vec<String> {
        let style = n.attribute("style").unwrap_or_default();
        let names = style.split(';').filter(|p| !p.is_empty());
        names
            .filter(|p| !p.contains('='))
            .map(str::to_owned)
            .collect()
    };
    let (was, now) = (names(old), names(new));
    if delta.is_empty() && was == now {
        return;
    }
    if delta.get("edgeStyle").is_some_and(Option::is_some) {
        // It would keep the new way of the connector out of use.
        delta.insert("noEdgeStyle", None);
    }
    let mut result = String::new();
    // The first name says what shape it is.
    for name in now.iter().filter(|n| !was.contains(n)) {
        result.push_str(name);
        result.push(';');
    }
    for part in input.split_inclusive(';') {
        let kept = match part.split_once('=') {
            Some((key, _)) => !delta.contains_key(key),
            None => {
                let gone = |n: &String| n == part.trim_end_matches(';');
                !was.iter().any(gone) || now.iter().any(gone)
            }
        };
        if kept {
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
fn subtract(value: Option<&str>, shift: f32) -> Result<Option<String>> {
    value
        .map(|s| Ok((s.parse::<f32>()? - shift).to_string()))
        .transpose()
}
fn local_points(node: Node, offset: (f32, f32)) -> Result<String> {
    if offset == (0., 0.) {
        return Ok(raw(node).into());
    }
    let mut edits = vec![];
    for point in node.descendants().filter(|n| n.has_tag_name("mxPoint")) {
        for (key, shift) in [("x", offset.0), ("y", offset.1)] {
            attribute(
                &mut edits,
                point,
                key,
                subtract(point.attribute(key), shift)?.as_deref(),
            );
        }
    }
    relative_edits(node, edits)
}
fn relative_edits(node: Node, mut edits: Edits) -> Result<String> {
    for (r, _) in &mut edits {
        r.start -= node.range().start;
        r.end -= node.range().start;
    }
    apply(raw(node), edits)
}
fn update_geometry(
    changes: &mut Edits,
    cell: Node,
    old: Node,
    new: Node,
    offset: (f32, f32),
    reparented: bool,
    mark: Mark,
) -> Result<()> {
    let marked = matches!(mark, Mark::Made(_));
    let (Some(a), Some(b)) = (geometry(old), geometry(new)) else {
        return Ok(());
    };
    if raw(a) == raw(b) && !reparented && !marked {
        return Ok(());
    }
    let Some(g) = geometry(cell) else {
        return append_children(changes, cell, &local_points(b, offset)?);
    };
    // A place along a connector does not depend on where its parent is.
    let relative = b.attribute("relative") == Some("1");
    for k in ["x", "y", "width", "height"] {
        let shift = match k {
            _ if relative => 0.,
            "x" => offset.0,
            "y" => offset.1,
            _ => 0.,
        };
        if a.attribute(k) != b.attribute(k) || (reparented && matches!(k, "x" | "y")) {
            attribute(changes, g, k, subtract(b.attribute(k), shift)?.as_deref());
        }
    }
    let mut added = String::new();
    for role in [
        "sourcePoint",
        "targetPoint",
        "points",
        "offset",
        "alternateBounds",
    ] {
        fn child<'a, 'b>(n: Node<'a, 'b>, role: &str) -> Option<Node<'a, 'b>> {
            n.children().find(|v| v.attribute("as") == Some(role))
        }
        let previous = child(a, role).map(raw);
        let next = child(b, role);
        let same = previous == next.map(raw) && !(marked && role == "points");
        if same && !reparented {
            continue;
        }
        let shift = if role == "offset" { (0., 0.) } else { offset };
        let local = next.map(|v| local_points(v, shift)).transpose()?;
        let current = local.as_deref();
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
    pub(crate) fn diagram_id(&self) -> Option<&str> {
        self.1
            .as_deref()
            .or_else(|| self.0.as_ref()?.diagram_id.as_deref())
    }

    pub(crate) fn kin(&self) -> Option<&crate::placeholders::Kin> {
        self.0.as_ref()?.kin.as_ref()
    }
    pub(crate) fn original_key(&self, id: &str) -> Option<String> {
        let source = self.0.as_ref()?;
        let (xml, base) = source.scoped_model();
        let doc = Document::parse(&xml).ok()?;
        let cell = doc
            .descendants()
            .find(|n| n.has_tag_name("mxCell") && cell_id(*n) == Some(id))?;
        source.keys.get(&(cell.range().start - base)).cloned()
    }

    pub(crate) fn contains_node(&self, id: u64) -> bool {
        self.0
            .as_ref()
            .is_some_and(|source| source.node_ids.contains(&id))
    }
    pub(crate) fn hides_a_label(&self) -> bool {
        self.0.as_ref().is_some_and(|source| source.hides_a_label)
    }
    /// The styles that the file gives these shapes and groups.
    pub(crate) fn styles_of(&self, wanted: impl Fn(u64) -> bool) -> HashMap<u64, String> {
        let Some(source) = self.0.as_ref() else {
            return HashMap::new();
        };
        let (xml, base) = source.scoped_model();
        let Ok(doc) = Document::parse(&xml) else {
            return HashMap::new();
        };
        doc.descendants()
            .filter(|n| n.has_tag_name("mxCell"))
            .filter_map(|cell| {
                let key = source.keys.get(&(cell.range().start - base))?;
                let id = key.strip_prefix('n')?.parse().ok()?;
                let style = cell.attribute("style").unwrap_or_default();
                wanted(id).then(|| (id, style.to_owned()))
            })
            .collect()
    }
    pub(crate) fn capture(
        model: Node,
        diagram: Option<Node>,
        namespaces: Arc<str>,
        before: String,
        keys: HashMap<usize, String>,
    ) -> Result<Self> {
        let mut attrs = String::new();
        let (preceding, beside) = if let Some(page) = diagram {
            let xml = raw(page);
            let end = opening_end(xml)? - 1;
            let start = xml[..end].find(char::is_whitespace).unwrap_or(end);
            if let Some(name) = unqualified(page, "name") {
                let base = page.range().start;
                attrs.push_str(xml[start..name.range().start - base].trim_end());
                attrs.push_str(&xml[name.range().end - base..end]);
            } else {
                attrs.push_str(&xml[start..end]);
            }
            if model.parent() == Some(page) {
                // Keep the gaps around an inline graph verbatim, including
                // indentation and extensions. Cell offsets stay model-relative.
                let base = page.range().start;
                let close = xml.rfind("</").context("missing diagram end")?;
                (
                    xml[end + 1..model.range().start - base].to_owned(),
                    xml[model.range().end - base..close].to_owned(),
                )
            } else {
                // Encoded graphs come from a separate document. Never copy
                // their payload text alongside the decoded model.
                let mut preceding = String::from("\n");
                for child in page.children().filter(|child| !child.is_text()) {
                    preceding.push_str(raw(child));
                    preceding.push('\n');
                }
                (preceding, String::from("\n  "))
            }
        } else {
            (String::from("\n"), String::from("\n  "))
        };
        Ok(Self(
            Some(Arc::new(Source {
                preceding,
                beside,
                namespaces,
                kin: crate::placeholders::Kin::capture(model, |cell| {
                    keys.get(&(cell.range().start - model.range().start))
                }),
                model: raw(model).into(),
                diagram_id: diagram.and_then(|d| d.attribute("id")).map(str::to_owned),
                diagram_attrs: attrs,
                compressed: diagram
                    .filter(|d| {
                        d.first_element_child().is_none()
                            && d.text().is_some_and(|s| !s.trim_start().starts_with('<'))
                    })
                    .map(|d| raw(d).to_owned()),
                before,
                hides_a_label: model.descendants().any(|n| {
                    n.has_tag_name("mxCell")
                        && n.attribute("vertex") == Some("1")
                        && !keys.contains_key(&(n.range().start - model.range().start))
                        && crate::formats::drawio::is_named_group(n)
                }),
                node_ids: keys
                    .values()
                    .filter_map(|k| k.strip_prefix('n')?.parse().ok())
                    .collect(),
                keys,
            })),
            None,
        ))
    }

    pub(crate) fn is_some(&self) -> bool {
        self.0.is_some()
    }

    pub(crate) fn diagram_id(&self) -> Option<&str> {
        self.1
            .as_deref()
            .or_else(|| self.0.as_ref()?.diagram_id.as_deref())
    }

    /// Map internal session node/edge IDs back to their original source XML cell IDs.
    pub(crate) fn source_ids(&self) -> (HashMap<u64, String>, HashMap<u64, String>) {
        let mut nodes = HashMap::new();
        let mut edges = HashMap::new();
        let Some(source) = self.0.as_ref() else {
            return (nodes, edges);
        };
        let (scoped, base) = source.scoped_model();
        let Ok(orig) = Document::parse(&scoped) else {
            return (nodes, edges);
        };
        let Some(root) = orig.descendants().find(|n| n.has_tag_name("mxGraphModel")) else {
            return (nodes, edges);
        };
        for c in root.descendants().filter(|c| c.has_tag_name("mxCell")) {
            let Some(xml_id) = cell_id(c) else { continue };
            let Some(offset) = c.range().start.checked_sub(base) else {
                continue;
            };
            let Some(k) = source.keys.get(&offset) else {
                continue;
            };
            if let Some(num) = k.strip_prefix('n').and_then(|s| s.parse::<u64>().ok()) {
                nodes.insert(num, xml_id.to_string());
            } else if let Some(num) = k.strip_prefix('e').and_then(|s| s.parse::<u64>().ok()) {
                edges.insert(num, xml_id.to_string());
            }
        }
        (nodes, edges)
    }
    /// Preserve the entire original wrapper and payload without recompressing.
    pub(crate) fn unchanged_compressed(&self, generated: &str) -> Option<&str> {
        if self.1.is_some() {
            return None;
        }
        let source = self.0.as_ref()?;
        source
            .compressed
            .as_deref()
            .filter(|_| source.before == generated)
    }
    pub(crate) fn should_compress(&self, bytes: usize) -> bool {
        bytes > 512 * 1024 && self.0.as_ref().is_none_or(|s| s.compressed.is_some())
    }
    pub(crate) fn write(&self, generated: &str, out: &mut String) -> Result<()> {
        let Some(source) = self.0.as_ref() else {
            out.push_str(generated);
            return Ok(());
        };
        let current = Document::parse(generated)?;
        out.push_str("  <diagram");
        out.push_str(&source.diagram_attrs);
        if let Some(id) = &self.1 {
            out.push_str(" id=\"");
            escape_xml_attr(id, out);
            out.push('"');
        }
        out.push_str(" name=\"");
        escape_xml_attr(
            current.root_element().attribute("name").unwrap_or_default(),
            out,
        );
        out.push_str("\">");
        out.push_str(&source.preceding);
        if source.before == generated {
            out.push_str(&source.model);
        } else {
            out.push_str(&source.overlay(&current)?);
        }
        out.push_str(&source.beside);
        out.push_str("</diagram>\n");
        Ok(())
    }
}
impl Source {
    /// A detached graph needs both ancestors' namespace bindings. Keep
    /// cell offsets relative to the graph and never emit these parents.
    fn scoped_model(&self) -> (std::borrow::Cow<'_, str>, usize) {
        if self.namespaces.is_empty() && !self.diagram_attrs.contains("xmlns:") {
            return (self.model.as_str().into(), 0);
        }
        let mut xml = format!("<mxfile{}><diagram{}>", self.namespaces, self.diagram_attrs);
        let base = xml.len();
        xml.push_str(&self.model);
        xml.push_str("</diagram></mxfile>");
        (xml.into(), base)
    }

    fn overlay(&self, current: &Document) -> Result<String> {
        let (scoped, base) = self.scoped_model();
        let orig = Document::parse(&scoped)?;
        let before = Document::parse(&self.before)?;
        let root = model(&orig);
        let mut changes = vec![];
        fn model<'a>(d: &'a Document<'a>) -> Node<'a, 'a> {
            d.descendants()
                .find(|n| n.has_tag_name("mxGraphModel"))
                .unwrap()
        }
        for k in [
            "pageWidth",
            "pageHeight",
            "background",
            "gridSize",
            "gridColor",
            "rosoomMargin",
            "rosoomUnit",
            "rosoomVertical",
            "rosoomHorizontal",
            "rosoomRuler",
            "rosoomRight",
            "backgroundImage",
        ] {
            if model(&before).attribute(k) != model(current).attribute(k) {
                attribute(&mut changes, root, k, model(current).attribute(k));
            }
        }
        // An explicit paper resize replaces an imported infinite canvas or
        // scaled sheet. Leave these preferences alone on unrelated edits.
        if ["pageWidth", "pageHeight"]
            .iter()
            .any(|&key| model(&before).attribute(key) != model(current).attribute(key))
        {
            attribute(&mut changes, root, "page", Some("1"));
            attribute(&mut changes, root, "pageScale", Some("1"));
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
            if let Some(k) = self.keys.get(&(c.range().start - base)) {
                if let Some(id) = id {
                    ids.insert(k.as_str(), id.to_string());
                }
                original.push((c, k.as_str()));
            }
        }
        let mut pending = Vec::new();
        for cell in current.descendants().filter(|n| n.has_tag_name("mxCell")) {
            let key = cell_id(cell).context("missing generated id")?;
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
        let cells: HashMap<_, _> = root
            .descendants()
            .filter(|n| n.has_tag_name("mxCell"))
            .filter_map(|c| {
                Some((
                    c.attribute("id").or_else(|| container(c).attribute("id"))?,
                    c,
                ))
            })
            .collect();
        // A skipped group has no editor node to delete. Remove its wrapper
        // when the editable container holding it was deleted with its contents.
        for &c in cells.values().filter(|c| {
            c.attribute("vertex") == Some("1") && !self.keys.contains_key(&(c.range().start - base))
        }) {
            let mut cursor = c;
            for _ in 0..64 {
                let Some(&parent) = cursor.attribute("parent").and_then(|id| cells.get(id)) else {
                    break;
                };
                if let Some(k) = self.keys.get(&(parent.range().start - base)) {
                    if !new.contains_key(k.as_str()) {
                        changes.push((container(c).range(), String::new()));
                    }
                    break;
                }
                cursor = parent;
            }
        }
        // The canonical writer already subtracted editable parents. Only
        // subtract the origins of intervening groups omitted by the editor.
        let skipped = |c: Node| -> Result<(f32, f32)> {
            let mut offset = (0., 0.);
            let mut next = c.attribute("parent").and_then(|id| cells.get(id)).copied();
            for _ in 0..64 {
                let Some(parent) = next else { break };
                if self.keys.contains_key(&(parent.range().start - base))
                    || parent.attribute("vertex") != Some("1")
                {
                    break;
                }
                if let Some(g) = geometry(parent) {
                    offset.0 += g.attribute("x").unwrap_or("0").parse::<f32>()?;
                    offset.1 += g.attribute("y").unwrap_or("0").parse::<f32>()?;
                }
                next = parent
                    .attribute("parent")
                    .and_then(|id| cells.get(id))
                    .copied();
            }
            Ok(offset)
        };
        for (c, k) in original {
            let Some(&a) = old.get(k) else { continue };
            let Some(&b) = new.get(k) else {
                changes.push((container(c).range(), String::new()));
                continue;
            };
            if raw(container(a)) == raw(container(b)) {
                continue;
            }
            update_data(&mut changes, c, a, b);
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
            let mark = curve_mark(c, a, b);
            update_style(&mut changes, c, a, b, mark);
            let reparented = a.attribute("parent") != b.attribute("parent");
            let offset = if reparented { (0., 0.) } else { skipped(c)? };
            update_geometry(&mut changes, c, a, b, offset, reparented, mark)?;
        }
        let mut added = String::new();
        for cell in pending {
            let mut edits = vec![];
            for (node, key) in [
                (container(cell), "id"),
                (cell, "parent"),
                (cell, "source"),
                (cell, "target"),
            ] {
                if let Some(id) = node.attribute(key).and_then(|id| ids.get(id)) {
                    attribute(&mut edits, node, key, Some(id));
                }
            }
            added.push_str(&relative_edits(container(cell), edits)?);
        }
        if let (Some(&a), Some(&b)) = (old.get("0"), new.get("0"))
            && held(a) != held(b)
        {
            if let Some(cell) = crate::placeholders::page_cell(root) {
                update_data(&mut changes, cell, a, b);
            } else {
                // The layers stand in a cell that the file leaves out.
                added.push_str(raw(container(b)));
            }
        }
        append_children(
            &mut changes,
            root.children()
                .find(|n| n.has_tag_name("root"))
                .unwrap_or(root),
            &added,
        )?;
        let xml = apply(&scoped, changes)?;
        let unscoped = |mut xml: String| {
            if base != 0 {
                xml.truncate(xml.len() - "</diagram></mxfile>".len());
                xml.drain(..base);
            }
            xml
        };
        let (was, now) = (places(&before), places(current));
        if was == now {
            return Ok(unscoped(xml));
        }
        // Labels go with their connector, not with the order of shapes.
        let shapes = |cells: &[Place]| -> Vec<String> {
            let shapes = cells.iter().filter(|c| c.is_shape());
            shapes.map(|c| c.id.to_owned()).collect()
        };
        let order = shapes(&now);
        // Pending cells were appended in parent-first order above. If that
        // already gives the requested order, keep the original vertex slots:
        // they also contain edge labels absent from the shape list.
        let xml = if order.starts_with(&shapes(&was)) {
            xml
        } else {
            let order: Vec<_> = order
                .iter()
                .filter_map(|id| ids.get(id.as_str()))
                .map(String::as_str)
                .collect();
            reorder(&xml, &order)?
        };
        let lines: HashSet<_> = covered_lines(&was, &now)
            .into_iter()
            .filter_map(|id| ids.get(id))
            .map(String::as_str)
            .collect();
        raise_lines(xml, &lines).map(unscoped)
    }
}

/// Where the writer has a cell: what it is in, and what a line joins.
#[derive(PartialEq)]
struct Place<'a> {
    id: &'a str,
    parent: &'a str,
    line: bool,
    ends: [Option<&'a str>; 2],
}

impl Place<'_> {
    fn is_shape(&self) -> bool {
        self.id.starts_with('n')
    }
}

fn places<'a>(doc: &'a Document<'a>) -> Vec<Place<'a>> {
    doc.descendants()
        .filter(|n| n.has_tag_name("mxCell"))
        .filter_map(|n| {
            Some(Place {
                id: cell_id(n)?,
                parent: n.attribute("parent")?,
                line: n.attribute("edge") == Some("1"),
                ends: ["source", "target"].map(|end| n.attribute(end)),
            })
        })
        .collect()
}

/// The lines from the file that a lane or a frame could cover now: one of their
/// shapes or they themselves went into another one, or what they are in has its
/// shapes in another order. Rosoom paints lines last, but draw.io paints what is
/// in a lane in the order of the file.
fn covered_lines<'a>(was: &[Place<'a>], now: &[Place<'a>]) -> Vec<&'a str> {
    fn parents<'a>(cells: &[Place<'a>]) -> HashMap<&'a str, &'a str> {
        cells.iter().map(|c| (c.id, c.parent)).collect()
    }
    let (old, new) = (parents(was), parents(now));
    let gone = |id: &str| old.get(id).is_some_and(|p| new.get(id) != Some(p));
    // The shapes that are still where they were, for each parent.
    let kept = |cells: &[Place<'a>]| {
        let mut kept: HashMap<&str, Vec<&str>> = HashMap::new();
        for c in cells.iter().filter(|c| c.is_shape()) {
            if old.get(c.id) == new.get(c.id) {
                kept.entry(c.parent).or_default().push(c.id);
            }
        }
        kept
    };
    let before = kept(was);
    let mut sorted: HashSet<&str> = kept(now)
        .into_iter()
        .filter(|(parent, shapes)| before.get(parent) != Some(shapes))
        .map(|(parent, _)| parent)
        .collect();
    // A new lane comes with a body, while a new shape on the page belongs on
    // top of the older lines there.
    sorted.extend(
        now.iter()
            .filter(|c| c.is_shape() && c.parent.starts_with('n'))
            .filter(|c| old.get(c.id) != Some(&c.parent))
            .map(|c| c.parent),
    );
    now.iter()
        .filter(|c| c.line && old.contains_key(c.id))
        .filter(|c| {
            gone(c.id) || sorted.contains(c.parent) || c.ends.iter().flatten().any(|id| gone(id))
        })
        .map(|c| c.id)
        .collect()
}

/// Put these lines and their labels after the last shape of their parent, when
/// there is still one behind them.
fn raise_lines(xml: String, lines: &HashSet<&str>) -> Result<String> {
    if lines.is_empty() {
        return Ok(xml);
    }
    let doc = Document::parse(&xml)?;
    let cells: Vec<_> = doc
        .descendants()
        .filter(|n| n.has_tag_name("mxCell"))
        .filter_map(|c| {
            let wrapper = container(c);
            let id = c.attribute("id").or_else(|| wrapper.attribute("id"))?;
            Some((id, c, wrapper))
        })
        .collect();
    let by_id: HashMap<_, _> = cells.iter().map(|(id, c, _)| (*id, *c)).collect();
    let is = |c: &Node, kind: &str| c.attribute(kind) == Some("1");
    // The last shape right in each parent, and the last one anywhere in it.
    let mut last: HashMap<&str, (usize, Node)> = HashMap::new();
    let mut labels: HashMap<&str, Vec<Node>> = HashMap::new();
    for (_, c, wrapper) in cells.iter().filter(|(_, c, _)| is(c, "vertex")) {
        let Some(parent) = c.attribute("parent") else {
            continue;
        };
        if by_id.get(parent).is_some_and(|p| is(p, "edge")) {
            labels.entry(parent).or_default().push(*wrapper);
            continue;
        }
        let start = wrapper.range().start;
        let mut cursor = Some(parent);
        for level in 0..64 {
            let Some(id) = cursor else { break };
            let entry = last.entry(id).or_insert((0, *wrapper));
            if level == 0 {
                entry.0 = start;
            }
            entry.1 = *wrapper;
            cursor = by_id.get(id).and_then(|p| p.attribute("parent"));
        }
    }
    let mut changes = vec![];
    for (id, c, wrapper) in cells.iter().filter(|(id, ..)| lines.contains(id)) {
        let Some((direct, after)) = c.attribute("parent").and_then(|p| last.get(p)) else {
            continue;
        };
        if wrapper.range().start > *direct {
            continue;
        }
        let own = labels.get(id).into_iter().flatten();
        let mut moved = String::new();
        for cell in std::iter::once(wrapper).chain(own) {
            // Only among cells of the same list.
            if cell.parent_element() != after.parent_element() {
                continue;
            }
            let range = cell.range();
            let start = xml[..range.start].trim_end().len();
            moved.push_str(&xml[start..range.end]);
            changes.push((start..range.end, String::new()));
        }
        let end = after.range().end;
        changes.push((end..end, moved));
    }
    apply(&xml, changes)
}

// Reuse the original XML slots. Comments, whitespace, layer cells and edge
// records stay in place. A wrapped cell travels with its complete wrapper.
fn reorder(xml: &str, order: &[&str]) -> Result<String> {
    let doc = Document::parse(xml)?;
    let mut slots = Vec::new();
    let mut nodes = HashMap::new();
    let mut original = Vec::new();
    for c in doc
        .descendants()
        .filter(|n| n.has_tag_name("mxCell") && n.attribute("vertex") == Some("1"))
    {
        let wrapper = container(c);
        let Some(id) = c.attribute("id").or_else(|| wrapper.attribute("id")) else {
            continue;
        };
        original.push(id);
        slots.push(wrapper);
        nodes.insert(id, (wrapper, c.attribute("parent")));
    }
    let mut seen = HashSet::new();
    let mut sorted = Vec::new();
    for &id in order.iter().chain(original.iter()) {
        let mut cursor = id;
        let mut chain = Vec::new();
        while seen.insert(cursor) {
            let Some(&(wrapper, parent)) = nodes.get(cursor) else {
                break;
            };
            chain.push(wrapper);
            let Some(next) = parent else { break };
            cursor = next;
        }
        sorted.extend(chain.into_iter().rev());
    }
    ensure!(
        slots.len() == sorted.len(),
        "inconsistent source cell order"
    );
    let edits = slots
        .into_iter()
        .zip(sorted)
        .filter(|(a, b)| a != b)
        .map(|(a, b)| (a.range(), raw(b).to_owned()))
        .collect();
    apply(xml, edits)
}
