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

fn proportional(formula: &str, axis: &str) -> bool {
    let Some(rest) = formula.trim().strip_prefix(axis) else {
        return false;
    };
    let rest = rest.trim();
    if rest.is_empty() {
        return true;
    }
    let Some(factor) = rest.strip_prefix(['*', '/']) else {
        return false;
    };
    factor
        .trim()
        .parse::<f64>()
        .is_ok_and(|k| k.is_finite() && (!rest.starts_with('/') || k != 0.))
}

fn scaled_cell(changes: &mut Changes, c: Node, axis: &str, result: f32) {
    if let Some(formula) = c.attribute("F")
        && !proportional(formula, axis)
    {
        let mut text = String::new();
        cell(&mut text, c.attribute("N").unwrap(), result);
        changes.replace(c, text);
    } else {
        changes.attr(c, "V", &result.to_string());
    }
}

fn ratio(old: Node, new: Node, key: &str) -> Option<f32> {
    let scale = value(new, key)? / value(old, key)?;
    (scale.is_finite() && scale != 1.).then_some(scale)
}

fn resized(changes: &mut Changes, source: Node, old: Node, new: Node, reshaped: bool) {
    let (sx, sy) = (ratio(old, new, "Width"), ratio(old, new, "Height"));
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
        if section.attribute("N") == Some("Geometry") {
            if reshaped {
                continue;
            }
        } else if named(old, "Section", "Connection").is_some()
            && named(new, "Section", "Connection").is_none()
        {
            // Removal replaces this entire range.
            continue;
        }
        for row in section.children().filter(|n| n.has_tag_name("Row")) {
            let kind = row.attribute("T").unwrap_or_default();
            if kind.starts_with("Rel") {
                continue;
            }
            for c in row.children().filter(|c| c.has_tag_name("Cell")) {
                let scale = match c.attribute("N") {
                    Some("X") => sx.map(|k| ("Width", k)),
                    Some("Y") => sy.map(|k| ("Height", k)),
                    Some("A" | "C") if kind == "Ellipse" => sx.map(|k| ("Width", k)),
                    Some("B" | "D") if kind == "Ellipse" => sy.map(|k| ("Height", k)),
                    _ => None,
                };
                if let Some((axis, k)) = scale
                    && let Some(x) = c.attribute("V").and_then(|s| s.parse::<f32>().ok())
                    && (x * k).is_finite()
                {
                    scaled_cell(changes, c, axis, x * k);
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

// The editable pin is centered in the preview. Subtract its local
// displacement and add the displacement of the real ShapeSheet pin.
fn pin_shift(source: Node, old: Node, new: Node, axis: &str, local: &str) -> Option<(f32, f32)> {
    let scale = ratio(old, new, axis)?;
    let start = value(source, local)?;
    let end = start * scale;
    let correction = (end - start) - (value(new, local)? - value(old, local)?);
    (end.is_finite() && correction.is_finite()).then_some((end, correction))
}

fn shape(
    changes: &mut Changes,
    source: Node,
    old: Node,
    new: Node,
    reshaped: bool,
    children: &str,
) {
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
        let shift = match key {
            "LocPinX" | "PinX" if !edge => pin_shift(source, old, new, "Width", "LocPinX"),
            "LocPinY" | "PinY" if !edge => pin_shift(source, old, new, "Height", "LocPinY"),
            _ => None,
        };
        let correction = shift.map_or(0., |(_, delta)| delta);
        if previous.map(raw) == Some(raw(next))
            && !(route_changed && route_cell)
            && correction == 0.
        {
            continue;
        }
        let original = named(source, "Cell", key);
        if matches!(key, "LocPinX" | "LocPinY")
            && let (Some(c), Some((pin, _))) = (original, shift)
        {
            scaled_cell(
                changes,
                c,
                if key == "LocPinX" { "Width" } else { "Height" },
                pin,
            );
            continue;
        }
        let mut text = String::new();
        if !edge
            && matches!(key, "PinX" | "PinY" | "Angle")
            && let (Some(a), Some(b)) = (value(old, key), value(new, key))
        {
            // Use the actual source pin for padded or rotated preview ink.
            cell(
                &mut text,
                key,
                value(source, key).unwrap_or(a) + (b - a) + correction,
            );
        } else {
            text += raw(next);
        }
        if let Some(c) = original {
            changes.replace(c, text);
        } else {
            cells += &text;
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
            for extra in source
                .children()
                .filter(|n| n.has_tag_name("Section") && n.attribute("N") == Some("Geometry"))
                .skip(1)
            {
                changes.replace(extra, "");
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
            let mut existing = HashSet::new();
            let mut next = 0;
            for r in section.children().filter(|n| n.has_tag_name("Row")) {
                let ix = number(r, "IX").unwrap_or(next);
                existing.insert(ix);
                next = ix.saturating_add(1);
            }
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
    changes.append(source, &(cells + &sections + &tail + children));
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

fn parent_shape_id(n: Node) -> Option<u64> {
    let parent = n.parent_element()?.parent_element()?;
    if parent.has_tag_name("Shape") {
        number(parent, "ID")
    } else {
        None
    }
}

fn children<'a, 'b>(n: Node<'a, 'b>) -> impl Iterator<Item = Node<'a, 'b>> {
    child(n, "Shapes")
        .into_iter()
        .flat_map(|list| list.children())
        .filter(|c| c.has_tag_name("Shape"))
}

// Work from leaves up. Each fragment has one owner in the new tree. Keep
// source order and unknown siblings when editing an existing Shapes list.
struct Hierarchy<'a, 'b> {
    before: HashMap<u64, Node<'a, 'b>>,
    after: HashMap<u64, Node<'a, 'b>>,
    ready: HashMap<u64, String>,
}

impl Hierarchy<'_, '_> {
    fn moved(&self, id: u64) -> bool {
        self.before
            .get(&id)
            .zip(self.after.get(&id))
            .is_some_and(|(&a, &b)| parent_shape_id(a) != parent_shape_id(b))
    }

    fn place(
        &mut self,
        changes: &mut Changes,
        source: Node,
        next: Node,
        generated: bool,
    ) -> String {
        for n in children(source) {
            let Some(id) = number(n, "ID") else { continue };
            if !generated
                && self.before.contains_key(&id)
                && (!self.after.contains_key(&id) || self.moved(id))
            {
                changes.replace(n, "");
            } else if let Some(fragment) = self.ready.remove(&id) {
                changes.replace(n, fragment);
            }
        }
        if generated {
            return String::new();
        }
        let mut extra = String::new();
        for n in children(next) {
            if let Some(id) = number(n, "ID")
                && (!self.before.contains_key(&id) || self.moved(id))
                && let Some(fragment) = self.ready.remove(&id)
            {
                extra += &fragment;
            }
        }
        if let Some(list) = child(source, "Shapes") {
            changes.append(list, &extra);
        } else if !extra.is_empty() {
            return format!("<Shapes>{extra}</Shapes>");
        }
        String::new()
    }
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
    let original = shapes(source);
    let mut tree = Hierarchy {
        before: shapes(&old),
        after: shapes(&new),
        ready: HashMap::new(),
    };
    let removed: HashSet<_> = tree
        .before
        .keys()
        .filter(|id| !tree.after.contains_key(*id))
        .copied()
        .collect();
    let order: Vec<_> = new
        .descendants()
        .filter(|n| n.has_tag_name("Shape"))
        .collect();
    for next in order.into_iter().rev() {
        let id = number(next, "ID").context("missing generated shape ID")?;
        let mut edits = Changes::default();
        let fragment = if let (Some(&src), Some(&prev)) = (original.get(&id), tree.before.get(&id))
        {
            if raw(prev) == raw(next) && !tree.moved(id) {
                // The original parent already contains this exact fragment.
                continue;
            }
            let extra = tree.place(&mut edits, src, next, false);
            shape(&mut edits, src, prev, next, reshaped.contains(&id), &extra);
            edits.fragment(src)?
        } else {
            tree.place(&mut edits, next, next, true);
            edits.fragment(next)?
        };
        tree.ready.insert(id, fragment);
    }
    let root = source.root_element();
    let mut changes = Changes::default();
    let mut append = tree.place(&mut changes, root, new.root_element(), false);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(original: &str, before: &str, after: &str, reshape: bool) -> String {
        let page = |shapes: &str| {
            format!(
                "<PageContents><Shapes>{shapes}</Shapes><Connects><Connect FromSheet='8' FromCell='EndX' ToSheet='1'/></Connects></PageContents>"
            )
        };
        let xml = page(original);
        let doc = Document::parse(&xml).unwrap();
        let ids = if reshape {
            HashSet::from([1])
        } else {
            HashSet::new()
        };
        let output = contents(&doc, &page(before), &page(after), &ids).unwrap();
        Document::parse(&output).unwrap();
        output
    }

    #[test]
    fn promoted_children_keep_glue_after_deleting_the_group() {
        let src = "<Shape ID='4'><Shapes><Shape ID='1' MasterShape='7'/></Shapes></Shape>";
        let result = patch(src, src, "<Shape ID='1'/>", false);
        assert!(result.contains("MasterShape='7'") && result.contains("ToSheet='1'"));
    }

    #[test]
    fn resizing_scales_local_pin_and_removes_contradictory_formulas() {
        let src = "<Shape ID='1'><Cell N='PinX' V='3'/><Cell N='Width' V='2'/><Cell N='LocPinX' V='0.5' F='Width*0.25'/><Section N='Geometry'><Row T='LineTo'><Cell N='X' V='1.5' F='Width-0.5'/></Row><Row T='LineTo'><Cell N='X' V='1' F='Height*0.5'/></Row><Row T='LineTo'><Cell N='X' V='1' F='Width/2'/></Row></Section></Shape>";
        let old = "<Shape ID='1'><Cell N='PinX' V='3.5'/><Cell N='Width' V='2'/><Cell N='LocPinX' V='1'/></Shape>";
        let new = "<Shape ID='1'><Cell N='PinX' V='4.5'/><Cell N='Width' V='4'/><Cell N='LocPinX' V='2'/></Shape>";
        let xml = patch(src, old, new, false);
        let doc = Document::parse(&xml).unwrap();
        let node = child(child(doc.root_element(), "Shapes").unwrap(), "Shape").unwrap();
        assert_eq!(value(node, "LocPinX"), Some(1.));
        assert_eq!(value(node, "PinX"), Some(3.5));
        assert!(xml.contains("Width*0.25") && xml.contains("Width/2"));
        assert!(!xml.contains("Width-0.5") && !xml.contains("Height*0.5"));
    }

    #[test]
    fn edit_and_add_child_to_empty_instance() {
        let xml = patch(
            "<Shape ID='1' Master='2'/>",
            "<Shape ID='1'/>",
            "<Shape ID='1'><Cell N='PinX' V='2'/><Shapes><Shape ID='3'/></Shapes></Shape>",
            false,
        );
        assert!(xml.contains("Master='2'") && xml.contains("PinX") && xml.contains("ID='3'"));
    }

    #[test]
    fn removing_ports_during_resize_does_not_edit_their_coordinates() {
        let src = "<Shape ID='1'><Cell N='Width' V='2'/><Section N='Connection'><Row><Cell N='X' V='1'/></Row></Section></Shape>";
        let xml = patch(
            src,
            src,
            "<Shape ID='1'><Cell N='Width' V='4'/></Shape>",
            false,
        );
        assert!(!xml.contains("N='Connection'"));
    }

    #[test]
    fn reshape_removes_all_old_outlines_and_preserves_implicit_ports() {
        let src = "<Shape ID='1'><Section N='Geometry' IX='0'/><Section N='Geometry' IX='1'/><Section N='Connection'><Row/><Row IX='5'/><Row/></Section></Shape>";
        let new = "<Shape ID='1'><Section N='Geometry' IX='0'><Row T='Ellipse'/></Section><Section N='Connection'><Row IX='0'/><Row IX='5'/><Row IX='6'/><Row IX='7'/></Section></Shape>";
        let xml = patch(src, src, new, true);
        assert_eq!(xml.matches("N='Geometry'").count(), 1);
        assert_eq!(xml.matches("<Row").count(), 5);
        assert!(xml.contains("IX='7'"));
    }
}
