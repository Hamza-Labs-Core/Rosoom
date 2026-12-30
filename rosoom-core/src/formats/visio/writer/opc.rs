// SPDX-License-Identifier: MPL-2.0
//! OPC overlay for an imported drawing. All part reads go through Package's
//! duplicate, path, decompression and CRC checks. Relationships are data only.
use super::super::{field, is_page, relations};
use super::*;
use patch::{Changes, child, number};
use roxmltree::{Document, Node};
use std::collections::BTreeMap;

const LIST: &str = "visio/pages/pages.xml";
const LINKS: &str = "visio/pages/_rels/pages.xml.rels";
const TYPES: &str = "[Content_Types].xml";
const DOC_LINKS: &str = "visio/_rels/document.xml.rels";
const NOTES: &str = "visio/comments.xml";
type Parts = BTreeMap<String, Vec<u8>>;

fn unpack(bytes: &[u8]) -> Result<Parts> {
    ensure!(
        bytes.len() <= crate::MAX_DOCUMENT_BYTES,
        "Visio package limit"
    );
    let package = Package::open(bytes)?;
    let mut parts = Parts::new();
    let mut room = crate::MAX_DOCUMENT_BYTES;
    for name in package.names() {
        let data = package
            .read(name, room)
            .map_err(|_| anyhow::anyhow!("unreadable Visio part"))?;
        room = room.checked_sub(data.len()).context("Visio part limit")?;
        parts.insert(name.to_owned(), data);
    }
    Ok(parts)
}

fn take(parts: &mut Parts, name: &str, default: String) -> Result<String> {
    Ok(match parts.remove(name) {
        Some(bytes) => String::from_utf8(bytes)?,
        None => default,
    })
}

fn rels_path(name: &str) -> Result<String> {
    let (folder, file) = name.rsplit_once('/').context("invalid Visio page")?;
    Ok(format!("{folder}/_rels/{file}.rels"))
}

fn page_index(page: &DiagramPage) -> Option<usize> {
    page.diagram_id()?.strip_prefix("visio-")?.parse().ok()
}

fn data<'a>(page: &'a DiagramPage, key: &str) -> Option<&'a str> {
    page.data.as_ref()?.value(key)
}

fn first(page: &DiagramPage) -> usize {
    data(page, "visioFirstLayer")
        .and_then(|s| s.parse().ok())
        .filter(|&i| i < page.layers.len())
        .unwrap_or(0)
}

fn rel_id<'a>(page: Node<'a, '_>) -> Option<&'a str> {
    field(child(page, "Rel")?, "id")
}

fn page_cells(page: &DiagramPage, dpi: f32) -> String {
    let mut out = String::new();
    cell(&mut out, "PageWidth", page.width / dpi);
    cell(&mut out, "PageHeight", page.height / dpi);
    out
}

// Reserve the original rows, including ones deleted in this session.
// Layer positions in the editor include an extra unnamed default layer.
fn layer_ids(page: &DiagramPage, base: &DiagramPage) -> Vec<Option<u32>> {
    let mut used: HashSet<_> = base
        .visio_layers
        .iter()
        .skip(first(base))
        .flatten()
        .map(|&(ix, _)| ix)
        .collect();
    let mut ids = vec![None; page.layers.len()];
    let start = first(page);
    let mut next = 0;
    for (i, l) in page.layers.iter().enumerate().skip(start) {
        if let Some(&(ix, _)) = page.visio_layers.get(i).and_then(Option::as_ref) {
            ids[i] = Some(ix);
        } else if !l.name.is_empty()
            || l.hidden
            || l.locked
            || (i != start && i >= page.visio_layers.len())
        {
            while !used.insert(next) {
                next += 1;
            }
            ids[i] = Some(next);
        }
    }
    ids
}

fn layers(page: &DiagramPage, ids: &[Option<u32>]) -> String {
    let mut out = String::from(r#"<Section N="Layer">"#);
    for (i, l) in page.layers.iter().enumerate().skip(first(page)) {
        let Some(ix) = ids[i] else { continue };
        write!(out, r#"<Row IX="{ix}">"#).unwrap();
        cell(&mut out, "Name", &l.name);
        cell(&mut out, "Visible", u8::from(!l.hidden));
        cell(&mut out, "Lock", u8::from(l.locked));
        let print = page
            .visio_layers
            .get(i)
            .copied()
            .flatten()
            .is_none_or(|(_, print)| print);
        cell(&mut out, "Print", u8::from(print));
        out.push_str("</Row>");
    }
    out + "</Section>"
}

fn entry(
    node: Node,
    base: &DiagramPage,
    page: &DiagramPage,
    writer: &PageWriter,
    link: &str,
) -> Result<String> {
    let mut edit = Changes::default();
    if base.name != page.name {
        edit.attr(node, "Name", &page.name);
    }
    let mut extra = String::new();
    let mut sheet_add = String::new();
    let sheet = child(node, "PageSheet");
    for (key, old, new) in [
        ("PageWidth", base.width, page.width),
        ("PageHeight", base.height, page.height),
    ] {
        if old == new {
            continue;
        }
        let mut xml = String::new();
        cell(&mut xml, key, new / writer.dpi);
        if let Some(c) = sheet.and_then(|s| s.children().find(|c| c.attribute("N") == Some(key))) {
            edit.replace(c, xml);
        } else {
            sheet_add += &xml;
        }
    }
    if base.layers != page.layers || base.visio_layers != page.visio_layers {
        let xml = layers(page, &writer.layer_ids);
        if let Some(n) =
            sheet.and_then(|s| s.children().find(|c| c.attribute("N") == Some("Layer")))
        {
            edit.replace(n, xml);
        } else {
            sheet_add += &xml;
        }
    }
    if let Some(sheet) = sheet {
        edit.append(sheet, &sheet_add);
    } else if !sheet_add.is_empty() {
        write!(extra, "<PageSheet>{sheet_add}</PageSheet>")?;
    }
    if !link.is_empty()
        && let Some(n) = child(node, "Rel")
    {
        edit.replace(n, link);
    } else {
        extra += link;
    }
    edit.append(node, &extra);
    edit.fragment(node)
}

fn items(page: &DiagramPage) -> impl Iterator<Item = (u64, Option<&CellData>)> {
    let skip = first(page);
    page.nodes
        .iter()
        .filter(move |n| n.layer >= skip)
        .map(|n| (n.id, n.data.as_deref()))
        .chain(
            page.edges
                .iter()
                .filter(move |e| e.layer >= skip)
                .map(|e| (e.id, e.data.as_deref())),
        )
}

impl PageWriter {
    fn identify(&mut self, source: &Document, base: &DiagramPage, page: &DiagramPage) {
        let mut used: HashSet<_> = source
            .descendants()
            .filter(|n| n.has_tag_name("Shape"))
            .filter_map(|n| number(n, "ID"))
            .collect();
        let mut next = 1;
        for (id, info) in items(base) {
            self.imported.insert(id);
            if let Some(d) = info
                && d.value("visioInherited").is_none()
                && let Some(sheet) = d.value("visioShape").and_then(|s| s.parse::<u64>().ok())
                && used.contains(&sheet)
            {
                self.ids.insert(id, sheet);
            }
        }
        // Reserve even IDs of deleted, unsupported and nested shapes. A pasted
        // copy may have exactly the same user properties as its original.
        for (id, _) in items(base).chain(items(page)) {
            self.ids.entry(id).or_insert_with(|| {
                while !used.insert(next) {
                    next += 1;
                }
                next
            });
        }
    }
}

#[derive(Default)]
struct Overlay {
    added_types: String,
    removed: HashSet<String>,
    images: HashSet<String>,
    notes: Notes,
    previous: Notes,
    image_bytes: usize,
}

impl Overlay {
    fn write_page(
        &mut self,
        parts: &mut Parts,
        zip: &mut Archive,
        path: &str,
        mut writer: PageWriter,
        base: Option<&DiagramPage>,
        page: &DiagramPage,
    ) -> Result<()> {
        let links = rels_path(path)?;
        let original = parts
            .get(&links)
            .map(|v| std::str::from_utf8(v))
            .transpose()?;
        if let Some(xml) = original {
            writer.rels = source_xml(xml)?
                .descendants()
                .filter_map(|n| n.attribute("Id").map(str::to_owned))
                .collect();
        }
        writer.files = std::mem::take(&mut self.images);
        let xml = take(
            parts,
            path,
            format!(r#"<PageContents xmlns="{NS}" xmlns:r="{OFFICE}"/>"#),
        )?;
        let source = source_xml(&xml)?;
        let before = if let Some(base) = base {
            writer.identify(&source, base, page);
            let current = std::mem::replace(&mut writer.layer_ids, layer_ids(base, base));
            self.previous.add(base.data.as_deref(), writer.page, None)?;
            let original = writer.contents(
                base,
                first(base)..base.layers.len(),
                &mut self.previous,
                zip,
            )?;
            writer.layer_ids = current;
            Some(original)
        } else {
            None
        };
        self.notes.add(page.data.as_deref(), writer.page, None)?;
        let after = writer.contents(page, first(page)..page.layers.len(), &mut self.notes, zip)?;
        let output = match before {
            Some(before) => {
                let kinds: HashMap<_, _> = base
                    .into_iter()
                    .flat_map(|p| &p.nodes)
                    .map(|n| (n.id, n.kind))
                    .collect();
                let reshaped: HashSet<_> = page
                    .nodes
                    .iter()
                    .filter(|n| kinds.get(&n.id).is_some_and(|kind| *kind != n.kind))
                    .map(|n| writer.sheet(n.id))
                    .collect();
                patch::contents(&source, &before, &after, &reshaped)?
            }
            None => after,
        };
        self.image_bytes = self
            .image_bytes
            .checked_add(writer.image_bytes)
            .context("Visio media limit")?;
        ensure!(
            self.image_bytes <= crate::MAX_DOCUMENT_BYTES,
            "Visio media limit"
        );
        self.images = writer.files;
        for (file, mime) in writer.images {
            write!(
                self.added_types,
                r#"<Override PartName="/visio/media/{file}" ContentType="{}"/>"#,
                esc(&mime)
            )?;
        }
        if writer.media != START {
            let xml = take(parts, &links, format!("{START}</Relationships>"))?;
            let root = source_xml(&xml)?;
            let mut changes = Changes::default();
            changes.append(root.root_element(), &writer.media[START.len()..]);
            parts.insert(links, changes.apply(&xml)?.into_bytes());
        }
        parts.insert(path.to_owned(), output.into_bytes());
        Ok(())
    }

    fn comments(&mut self, parts: &mut Parts) -> Result<()> {
        if self.previous == self.notes {
            return Ok(());
        }
        if !parts.contains_key(NOTES) && self.notes.count > 0 {
            self.added_types.push_str(r#"<Override PartName="/visio/comments.xml" ContentType="application/vnd.ms-visio.comments+xml"/>"#);
            let xml = take(parts, DOC_LINKS, format!("{START}</Relationships>"))?;
            let doc = source_xml(&xml)?;
            let ids: HashSet<_> = doc
                .descendants()
                .filter_map(|n| n.attribute("Id"))
                .collect();
            let mut id = 1;
            while ids.contains(format!("rId{id}").as_str()) {
                id += 1;
            }
            let mut link = String::new();
            rel(&mut link, id, &format!("{REL}/comments"), "comments.xml");
            let mut edit = Changes::default();
            edit.append(doc.root_element(), &link);
            parts.insert(DOC_LINKS.into(), edit.apply(&xml)?.into_bytes());
        }
        let xml = format!(
            r#"<Comments xmlns="{NS}"><AuthorList>{}</AuthorList><CommentList>{}</CommentList></Comments>"#,
            self.notes.authors, self.notes.body
        );
        parts.insert(NOTES.into(), xml.into_bytes());
        Ok(())
    }

    fn types(&self, parts: &mut Parts) -> Result<()> {
        if self.added_types.is_empty() && self.removed.is_empty() {
            return Ok(());
        }
        let xml = take(
            parts,
            TYPES,
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#
                .to_owned(),
        )?;
        let doc = source_xml(&xml)?;
        let mut changes = Changes::default();
        for n in doc.root_element().children() {
            if n.attribute("PartName")
                .is_some_and(|p| self.removed.contains(p.trim_start_matches('/')))
            {
                changes.replace(n, "");
            }
        }
        changes.append(doc.root_element(), &self.added_types);
        parts.insert(TYPES.into(), changes.apply(&xml)?.into_bytes());
        Ok(())
    }
}

pub(super) fn save(bytes: &[u8], base: &[DiagramPage], pages: &[DiagramPage]) -> Result<Vec<u8>> {
    let mut parts = unpack(bytes)?;
    if base == pages {
        return Ok(bytes.to_vec());
    }
    let mut zip = zip::ZipWriter::new(Cursor::new(vec![]));
    let mut overlay = Overlay::default();
    let mut sorted = Vec::new();
    for path in parts.keys() {
        if is_page(path) {
            sorted.push(path.clone());
        }
        if let Some(file) = path.strip_prefix("visio/media/") {
            overlay.images.insert(file.to_ascii_lowercase());
        }
    }
    sorted.sort_by(|a, b| (a.len(), a).cmp(&(b.len(), b)));
    let mut fallback = format!(r#"<Pages xmlns="{NS}" xmlns:r="{OFFICE}">"#);
    for (i, page) in base.iter().enumerate() {
        write!(fallback, r#"<Page ID="{i}" Name="{}"/>"#, esc(&page.name))?;
    }
    let list = take(&mut parts, LIST, fallback + "</Pages>")?;
    let refs = take(&mut parts, LINKS, format!("{START}</Relationships>"))?;
    let manifest = source_xml(&list)?;
    let relationships = source_xml(&refs)?;
    let targets = relations("visio/pages", relationships.root_element());
    let entries: Vec<_> = manifest
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("Page"))
        .collect();
    let mut taken: HashSet<_> = entries.iter().filter_map(|&n| number(n, "ID")).collect();
    let mut rids: HashSet<_> = relationships
        .descendants()
        .filter_map(|n| n.attribute("Id").map(str::to_owned))
        .collect();
    let mut names: HashSet<_> = parts.keys().map(|s| s.to_ascii_lowercase()).collect();
    // Editor diagram IDs survive a move. Resolve the recorded Visio ID in
    // the package before following its relationship, even for Page ID=0.
    let by_id: HashMap<_, _> = entries
        .iter()
        .enumerate()
        .filter_map(|(at, &n)| Some((number(n, "ID")?, at)))
        .collect();
    // A background shared by surviving pages is kept exactly once. If its
    // last foreground was deleted it must not reappear as a new visible tab.
    let backgrounds = |roots: Vec<usize>| {
        let mut used = HashSet::new();
        for mut index in roots {
            while let Some(next) = entries
                .get(index)
                .and_then(|&n| number(n, "BackPage"))
                .and_then(|id| by_id.get(&id).copied())
            {
                if !matches!(entries[next].attribute("Background"), Some("1" | "true"))
                    || !used.insert(next)
                {
                    break;
                }
                index = next;
            }
        }
        used
    };
    let foregrounds = entries
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            (!matches!(n.attribute("Background"), Some("1" | "true"))).then_some(i)
        })
        .collect();
    let hidden = backgrounds(foregrounds);
    let visible: Vec<_> = (0..entries.len()).filter(|i| !hidden.contains(i)).collect();
    let mut originals = HashMap::new();
    let mut indices = HashMap::new();
    for (visible_at, page) in base.iter().enumerate() {
        let ordinal = page_index(page).context("missing Visio page identity")?;
        let index = data(page, "visioPage")
            .and_then(|v| v.parse::<u64>().ok())
            .and_then(|id| by_id.get(&id).copied())
            .or_else(|| visible.get(visible_at).copied())
            .unwrap_or(ordinal);
        originals.insert(index, page);
        indices.insert(ordinal, index);
    }
    let locate = |page: &DiagramPage| indices.get(&page_index(page)?).copied();
    let retained: HashSet<_> = pages.iter().filter_map(locate).collect();
    let mut orphaned = backgrounds(originals.keys().copied().collect());
    let shared = backgrounds(retained.iter().copied().collect());
    orphaned.retain(|i| !shared.contains(i));
    let mut rel_changes = Changes::default();
    let mut extra = String::new();
    let mut deleted = HashSet::new();
    let mut ordered = Vec::new();
    let mut id = 1;
    let mut rid = 1;
    let mut file = 1;
    let mut target = |index: usize| -> Result<String> {
        if let Some(path) = entries
            .get(index)
            .and_then(|&n| rel_id(n))
            .and_then(|r| targets.get(r))
        {
            ensure!(
                path.starts_with("visio/pages/") && path != LIST && path.ends_with(".xml"),
                "invalid Visio page target"
            );
            return Ok(path.clone());
        }
        if targets.is_empty()
            && let Some(path) = sorted.get(index)
        {
            return Ok(path.clone());
        }
        loop {
            let path = format!("visio/pages/page{file}.xml");
            file += 1;
            if names.insert(path.to_ascii_lowercase())
                && !names.contains(&rels_path(&path)?.to_ascii_lowercase())
            {
                return Ok(path);
            }
        }
    };
    for (index, &node) in entries.iter().enumerate() {
        if orphaned.contains(&index)
            || (originals.contains_key(&index) && !retained.contains(&index))
        {
            if let Some(r) = rel_id(node) {
                deleted.insert(r);
            }
            let path = target(index)?;
            for name in [rels_path(&path)?, path] {
                parts.remove(&name);
                overlay.removed.insert(name);
            }
        }
    }
    for n in relationships.root_element().children() {
        if n.attribute("Id").is_some_and(|r| deleted.contains(r)) {
            rel_changes.replace(n, "");
        }
    }
    let mut written = HashSet::new();
    for page in pages {
        let index = locate(page);
        let old = index.and_then(|i| originals.get(&i).copied());
        let node = index.and_then(|i| entries.get(i).copied());
        let path = target(index.unwrap_or(usize::MAX))?;
        ensure!(written.insert(path.clone()), "duplicate page target");
        let p = if let Some(num) = node.and_then(|n| number(n, "ID")) {
            usize::try_from(num)?
        } else {
            while !taken.insert(id) {
                id += 1;
            }
            usize::try_from(id)?
        };
        let mut link = String::new();
        if node
            .and_then(rel_id)
            .is_none_or(|r| !targets.contains_key(r))
        {
            while !rids.insert(format!("rId{rid}")) {
                rid += 1;
            }
            rel(
                &mut extra,
                rid,
                &format!("{REL}/page"),
                &esc(&path["visio/pages/".len()..]),
            );
            write!(link, r#"<Rel xmlns:r="{OFFICE}" r:id="rId{rid}"/>"#)?;
        }
        if !parts.contains_key(&path) {
            write!(
                overlay.added_types,
                r#"<Override PartName="/{}" ContentType="application/vnd.ms-visio.page+xml"/>"#,
                esc(&path)
            )?;
        }
        let mut writer = PageWriter::new(p);
        writer.layer_ids = layer_ids(page, old.unwrap_or(page));
        if let (Some(n), Some(base)) = (node, old) {
            writer.dpi *= data(base, "visioScale")
                .and_then(|s| s.parse::<f32>().ok())
                .filter(|x| x.is_finite() && *x > 0.)
                .unwrap_or(1.);
            ordered.push(entry(n, base, page, &writer, &link)?);
        } else {
            ordered.push(format!(
                r#"<Page ID="{p}" Name="{}"><PageSheet>{}{}</PageSheet>{link}</Page>"#,
                esc(&page.name),
                page_cells(page, writer.dpi),
                layers(page, &writer.layer_ids)
            ));
        }
        overlay.write_page(&mut parts, &mut zip, &path, writer, old, page)?;
    }
    // Background pages can be shared by several foregrounds. Leave their
    // original records in place and reorder only the visible page slots.
    let mut list_changes = Changes::default();
    let mut ordered = ordered.into_iter();
    for (i, &n) in entries.iter().enumerate() {
        if orphaned.contains(&i) {
            list_changes.replace(n, "");
        } else if originals.contains_key(&i) {
            list_changes.replace(n, ordered.next().unwrap_or_default());
        }
    }
    list_changes.append(manifest.root_element(), &ordered.collect::<String>());
    rel_changes.append(relationships.root_element(), &extra);
    parts.insert(LIST.into(), list_changes.apply(&list)?.into_bytes());
    parts.insert(LINKS.into(), rel_changes.apply(&refs)?.into_bytes());
    overlay.comments(&mut parts)?;
    overlay.types(&mut parts)?;
    let mut room = crate::MAX_DOCUMENT_BYTES - overlay.image_bytes;
    for (path, data) in parts {
        room = room.checked_sub(data.len()).context("Visio part limit")?;
        part(&mut zip, &path, data)?;
    }
    let result = zip.finish()?.into_inner();
    ensure!(
        result.len() <= crate::MAX_DOCUMENT_BYTES,
        "Visio package too large"
    );
    ensure!(
        crate::parse(&result)?.pages.len() == pages.len(),
        "Visio page validation"
    );
    Ok(result)
}
