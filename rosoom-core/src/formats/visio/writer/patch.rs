// SPDX-License-Identifier: MPL-2.0
//! Compare two projections made by the same writer. Only a difference between
//! those projections is an edit. The source XML can contain far more detail
//! than either projection, especially for master instances and painted ink.
use super::*;
use roxmltree::{Document, Node};
use std::ops::Range;

fn raw<'a>(n: Node<'_, 'a>) -> &'a str {
    &n.document().input_text()[n.range()]
}

pub(super) fn child<'a, 'b>(n: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    n.children().find(|c| c.has_tag_name(name))
}

fn named<'a, 'b>(n: Node<'a, 'b>, tag: &str, key: &str) -> Option<Node<'a, 'b>> {
    n.children()
        .find(|c| c.has_tag_name(tag) && c.attribute("N") == Some(key))
}

pub(super) fn number(n: Node, key: &str) -> Option<u64> {
    n.attribute(key)?.parse().ok()
}

#[derive(Default)]
pub(super) struct Changes(Vec<(Range<usize>, String)>);

impl Changes {
    pub(super) fn replace(&mut self, n: Node, text: impl Into<String>) {
        self.0.push((n.range(), text.into()));
    }

    pub(super) fn attr(&mut self, n: Node, key: &str, value: &str) {
        let value = esc(value).replace('\'', "&apos;");
        if let Some(a) = n.attribute_node(key) {
            self.0.push((a.range_value(), value));
        } else {
            let at =
                n.range().start + 1 + raw(n)[1..].find([' ', '\t', '\r', '\n', '/', '>']).unwrap();
            self.0.push((at..at, format!(r#" {key}="{value}""#)));
        }
    }

    pub(super) fn append(&mut self, n: Node, text: &str) {
        if text.is_empty() {
            return;
        }
        let xml = raw(n);
        if xml.ends_with("/>") {
            let name = xml[1..].split([' ', '\t', '\r', '\n', '/']).next().unwrap();
            self.0.push((
                n.range().end - 2..n.range().end,
                format!(">{text}</{name}>"),
            ));
        } else {
            let at = n.range().start + xml.rfind("</").unwrap();
            self.0.push((at..at, text.to_owned()));
        }
    }

    fn before(&mut self, n: Node, text: &str) {
        if !text.is_empty() {
            let at = n.range().start;
            self.0.push((at..at, text.to_owned()));
        }
    }

    pub(super) fn fragment(mut self, n: Node) -> Result<String> {
        let start = n.range().start;
        for (r, _) in &mut self.0 {
            r.start -= start;
            r.end -= start;
        }
        self.apply(raw(n))
    }

    pub(super) fn apply(mut self, xml: &str) -> Result<String> {
        self.0.sort_by_key(|(r, _)| (r.start, r.end));
        let mut out = String::new();
        let mut at = 0;
        for (range, text) in self.0 {
            out.push_str(
                xml.get(at..range.start)
                    .context("overlapping Visio changes")?,
            );
            out.push_str(&text);
            ensure!(out.len() <= crate::MAX_DOCUMENT_BYTES, "Visio part limit");
            at = range.end;
        }
        out.push_str(&xml[at..]);
        Ok(out)
    }
}

fn value(n: Node, key: &str) -> Option<f32> {
    named(n, "Cell", key)?
        .attribute("V")?
        .parse::<f32>()
        .ok()
        .filter(|x| x.is_finite())
}

fn resized(changes: &mut Changes, source: Node, old: Node, new: Node, reshaped: bool) {
    let ratio = |key| {
        let scale = value(new, key)? / value(old, key)?;
        (scale.is_finite() && scale != 1.).then_some(scale)
    };
    let (sx, sy) = (ratio("Width"), ratio("Height"));
    if sx.is_none() && sy.is_none() {
        return;
    }
    // Scale local coordinates, retaining formulas and all non-geometric rows.
    for section in source.children().filter(|n| {
        n.has_tag_name("Section")
            && matches!(
                n.attribute("N"),
                Some("Geometry" | "Connection" | "Connections")
            )
    }) {
        if reshaped && section.attribute("N") == Some("Geometry") {
            continue;
        }
        for row in section.children().filter(|n| n.has_tag_name("Row")) {
            let kind = row.attribute("T").unwrap_or_default();
            if kind.starts_with("Rel") {
                continue;
            }
            for c in row.children().filter(|c| c.has_tag_name("Cell")) {
                let scale = match c.attribute("N") {
                    Some("X") => sx,
                    Some("Y") => sy,
                    Some("A" | "C") if kind == "Ellipse" => sx,
                    Some("B" | "D") if kind == "Ellipse" => sy,
                    _ => None,
                };
                if let Some(k) = scale
                    && let Some(x) = c.attribute("V").and_then(|s| s.parse::<f32>().ok())
                    && (x * k).is_finite()
                    && x != 0.
                {
                    changes.attr(c, "V", &(x * k).to_string());
                }
            }
        }
    }
}

// Keep run-specific font and paragraph cells that the editor cannot express.
fn text_rows(changes: &mut Changes, source: Node, old: Option<Node>, new: Node) {
    let existing: HashMap<_, _> = source
        .children()
        .filter(|n| n.has_tag_name("Row"))
        .filter_map(|n| Some((number(n, "IX")?, n)))
        .collect();
    let mut added = String::new();
    for row in new.children().filter(|n| n.has_tag_name("Row")) {
        let ix = number(row, "IX").unwrap_or_default();
        let Some(&dest) = existing.get(&ix) else {
            added += raw(row);
            continue;
        };
        let before = old.and_then(|s| s.children().find(|n| number(*n, "IX") == Some(ix)));
        let mut cells = String::new();
        for next in row.children().filter(|n| n.has_tag_name("Cell")) {
            let key = next.attribute("N").unwrap();
            if before.and_then(|n| named(n, "Cell", key)).map(raw) == Some(raw(next)) {
                continue;
            }
            if let Some(c) = named(dest, "Cell", key) {
                changes.replace(c, raw(next));
            } else {
                cells += raw(next);
            }
        }
        changes.append(dest, &cells);
    }
    changes.append(source, &added);
}

fn shape(changes: &mut Changes, source: Node, old: Node, new: Node, reshaped: bool) {
    let edge = named(new, "Cell", "BeginX").is_some();
    let mut cells = String::new();
    let mut sections = String::new();
    let mut tail = String::new();
    if !edge {
        resized(changes, source, old, new, reshaped);
    }
    let route_changed = edge
        && ([
            "BeginX",
            "BeginY",
            "EndX",
            "EndY",
            "BegTrigger",
            "EndTrigger",
        ]
        .iter()
        .any(|key| named(old, "Cell", key).map(raw) != named(new, "Cell", key).map(raw))
            || named(old, "Section", "Geometry").map(raw)
                != named(new, "Section", "Geometry").map(raw));
    if route_changed && let Some(angle) = named(source, "Cell", "Angle") {
        changes.replace(angle, r#"<Cell N="Angle" V="0"/>"#);
    }
    for next in new.children().filter(|c| c.has_tag_name("Cell")) {
        let key = next.attribute("N").unwrap();
        let previous = named(old, "Cell", key);
        let route_cell = matches!(
            key,
            "PinX"
                | "PinY"
                | "Width"
                | "Height"
                | "LocPinX"
                | "LocPinY"
                | "BeginX"
                | "BeginY"
                | "EndX"
                | "EndY"
                | "BegTrigger"
                | "EndTrigger"
        );
        if previous.map(raw) == Some(raw(next)) && !(route_changed && route_cell) {
            continue;
        }
        let original = named(source, "Cell", key);
        if !edge
            && matches!(key, "PinX" | "PinY" | "Angle")
            && let (Some(x), Some(a), Some(b)) =
                (value(source, key), value(old, key), value(new, key))
        {
            // Preview ink can be padded or rotated and the local pin can be
            // off center. Apply the edit as a delta to the actual source pin.
            let mut text = String::new();
            cell(&mut text, key, x + (b - a));
            if let Some(c) = original {
                changes.replace(c, text);
            } else {
                cells += &text;
            }
        } else if let Some(c) = original {
            if !edge && matches!(key, "LocPinX" | "LocPinY") && c.has_attribute("F") {
                changes.attr(c, "V", next.attribute("V").unwrap());
            } else {
                changes.replace(c, raw(next));
            }
        } else {
            cells += raw(next);
        }
    }
    for key in ["BegTrigger", "EndTrigger", "LayerMember"] {
        if named(old, "Cell", key).is_some()
            && named(new, "Cell", key).is_none()
            && let Some(n) = named(source, "Cell", key)
        {
            changes.replace(n, "");
        }
    }
    for key in [
        "Geometry",
        "Connection",
        "Character",
        "Paragraph",
        "Property",
        "Hyperlink",
    ] {
        let a = named(old, "Section", key);
        let b = named(new, "Section", key);
        if key == "Geometry" {
            if !reshaped && !route_changed {
                continue;
            }
        } else if a.map(raw) == b.map(raw) {
            continue;
        }
        let original = named(source, "Section", key).or_else(|| {
            if key == "Connection" {
                named(source, "Section", "Connections")
            } else {
                None
            }
        });
        if matches!(key, "Character" | "Paragraph")
            && let (Some(section), Some(after)) = (original, b)
        {
            text_rows(changes, section, a, after);
        } else if key == "Connection"
            && let (Some(section), Some(after)) = (original, b)
        {
            let existing: HashSet<_> = section.children().filter_map(|r| number(r, "IX")).collect();
            let mut added = String::new();
            for row in after.children().filter(|n| n.has_tag_name("Row")) {
                if number(row, "IX").is_some_and(|i| !existing.contains(&i)) {
                    added += raw(row);
                }
            }
            changes.append(section, &added);
        } else if let Some(section) = original {
            if b.is_some() || !matches!(key, "Character" | "Paragraph") {
                changes.replace(section, b.map(raw).unwrap_or_default());
            }
        } else if let Some(b) = b {
            sections += raw(b);
        }
    }
    let text = child(new, "Text").map(raw);
    if child(old, "Text").map(raw) != text {
        let body = text.unwrap_or("<Text/>");
        if let Some(n) = child(source, "Text") {
            changes.replace(n, body);
        } else {
            tail += body;
        }
    }
    if let Some(n) = source
        .children()
        .find(|c| c.is_element() && !c.has_tag_name("Cell"))
    {
        changes.before(n, &cells);
        cells.clear();
    }
    if let Some(n) = source
        .children()
        .find(|c| matches!(c.tag_name().name(), "Text" | "Shapes" | "ForeignData"))
    {
        changes.before(n, &sections);
        sections.clear();
    }
    changes.append(source, &(cells + &sections + &tail));
}

fn shapes<'a, 'b>(doc: &'a Document<'b>) -> HashMap<u64, Node<'a, 'b>> {
    doc.descendants()
        .filter(|n| n.has_tag_name("Shape"))
        .filter_map(|n| Some((number(n, "ID")?, n)))
        .collect()
}

fn endpoint_key(n: Node) -> Option<(u64, bool)> {
    Some((
        number(n, "FromSheet")?,
        match n.attribute("FromCell")? {
            "BeginX" | "BeginY" => false,
            "EndX" | "EndY" => true,
            _ => return None,
        },
    ))
}

fn glue<'a>(doc: &Document<'a>) -> HashMap<(u64, bool), &'a str> {
    doc.descendants()
        .filter(|n| n.has_tag_name("Connect"))
        .filter_map(|n| Some((endpoint_key(n)?, raw(n))))
        .collect()
}

pub(super) fn contents(
    source: &Document,
    before: &str,
    after: &str,
    reshaped: &HashSet<u64>,
) -> Result<String> {
    let xml = source.input_text();
    if before == after {
        return Ok(xml.to_owned());
    }
    let (old, new) = (Document::parse(before)?, Document::parse(after)?);
    let (a, b) = (shapes(&old), shapes(&new));
    let mut changes = Changes::default();
    let mut removed = HashSet::new();
    for n in source
        .descendants()
        .filter(|n| n.has_tag_name("Shape") && n.parent().is_some_and(|p| p.has_tag_name("Shapes")))
    {
        let Some(id) = number(n, "ID") else { continue };
        if n.ancestors().skip(1).any(|p| {
            p.has_tag_name("Shape") && number(p, "ID").is_some_and(|i| removed.contains(&i))
        }) {
            removed.insert(id);
            continue;
        }
        if let Some(&prev) = a.get(&id) {
            if let Some(&next) = b.get(&id) {
                if raw(prev) != raw(next) {
                    shape(&mut changes, n, prev, next, reshaped.contains(&id));
                    if let Some(children) = child(next, "Shapes") {
                        let mut extra = String::new();
                        for added in children.children().filter(|c| c.has_tag_name("Shape")) {
                            if number(added, "ID").is_some_and(|key| !a.contains_key(&key)) {
                                extra += raw(added);
                            }
                        }
                        if let Some(list) = child(n, "Shapes") {
                            changes.append(list, &extra);
                        } else if !extra.is_empty() {
                            changes.append(n, &format!("<Shapes>{extra}</Shapes>"));
                        }
                    }
                }
            } else {
                changes.replace(n, "");
                removed.insert(id);
            }
        }
    }
    let root = source.root_element();
    let mut append = String::new();
    let mut added = String::new();
    for n in child(new.root_element(), "Shapes")
        .unwrap()
        .children()
        .filter(|n| n.has_tag_name("Shape"))
    {
        if number(n, "ID").is_some_and(|id| !a.contains_key(&id)) {
            added += raw(n);
        }
    }
    if let Some(list) = child(root, "Shapes") {
        changes.append(list, &added);
    } else if !added.is_empty() {
        write!(append, "<Shapes>{added}</Shapes>")?;
    }
    let (prev, next) = (glue(&old), glue(&new));
    let changed = |key| prev.get(&key) != next.get(&key);
    if let Some(list) = child(root, "Connects") {
        for n in list.children().filter(|n| n.has_tag_name("Connect")) {
            if ["FromSheet", "ToSheet"]
                .iter()
                .any(|k| number(n, k).is_some_and(|id| removed.contains(&id)))
                || endpoint_key(n).is_some_and(changed)
            {
                changes.replace(n, "");
            }
        }
    }
    let mut links = String::new();
    for n in new.descendants().filter(|n| n.has_tag_name("Connect")) {
        if endpoint_key(n).is_some_and(changed) {
            links += raw(n);
        }
    }
    if let Some(list) = child(root, "Connects") {
        changes.append(list, &links);
    } else if !links.is_empty() {
        write!(append, "<Connects>{links}</Connects>")?;
    }
    changes.append(root, &append);
    changes.apply(xml)
}
