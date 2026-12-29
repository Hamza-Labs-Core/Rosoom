// SPDX-License-Identifier: MPL-2.0
//! The names and values that a shape, a connector, a page and the file hold.
//! In the file they are attributes around the cell, as draw.io writes them.
use super::*;
use crate::placeholders::{Page as Values, Shown, Vars};
use std::sync::Arc;

const MAX_NAME_BYTES: usize = 256;
const MAX_VALUE_BYTES: usize = 16 * 1024;
const MAX_ENTRIES: usize = 1000;

/// What a shape, a connector or a page holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CellData {
    /// The label shows the value of each `%name%` in it.
    pub fills: bool,
    /// Names and values, in the order of the file.
    pub entries: Vec<(String, String)>,
}

// Custom data on the draw.io object (cell 0 for a page). Never export
// arbitrary data, comments or placeholders as alternative text.
fn description(data: &Held) -> &str {
    data.as_ref()
        .and_then(|d| d.value("description"))
        .unwrap_or_default()
        .trim()
}

impl DiagramNode {
    pub fn description(&self) -> &str {
        description(&self.data)
    }
}

impl DiagramEdge {
    pub fn description(&self) -> &str {
        description(&self.data)
    }
}

impl DiagramPage {
    pub fn description(&self) -> &str {
        description(&self.data)
    }

    pub fn visible_edges(&self) -> impl Iterator<Item = Cow<'_, DiagramEdge>> {
        let hidden = self.hidden();
        self.edges.iter().filter_map(move |e| {
            if self.layers[e.layer].hidden || e.hidden(&hidden) {
                return None;
            }
            Some(e.to_folded(&hidden).map_or(Cow::Borrowed(e), Cow::Owned))
        })
    }

    /// Contrast of a label against its solid fill, assuming white behind transparent paper.
    pub fn label_contrast(&self, ink: Color, fill: Option<Color>) -> f64 {
        use crate::picture::{contrast, over};
        let paper = self.background_color().unwrap_or([255; 4]);
        contrast(ink, fill.map_or(paper, |c| over(c, paper)))
    }

    /// Plain text for formats with one description per picture.
    pub fn descriptions(&self, view: Box2) -> String {
        let mut text = self.description().to_owned();
        for node in self.visible_nodes() {
            let b = node.bounds;
            if node.description().is_empty()
                || b.x >= view.x + view.w
                || b.y >= view.y + view.h
                || b.x + b.w <= view.x
                || b.y + b.h <= view.y
            {
                continue;
            }
            if !text.is_empty() {
                text.push('\n');
            }
            if !node.label.trim().is_empty() {
                text.push_str(&node.label);
                text.push_str(": ");
            }
            text.push_str(node.description());
        }
        // Only resolve routes when there are descriptions on connectors.
        let described: HashMap<_, _> = self
            .visible_edges()
            .filter(|e| !e.description().is_empty())
            .map(|e| (e.id, e))
            .collect();
        if !described.is_empty() {
            for route in resolve_page_connectors(self) {
                let Some(edge) = route.edge.and_then(|id| described.get(&id)) else {
                    continue;
                };
                if route.points.windows(2).any(|pair| {
                    let [(x, y), (u, v)] = [pair[0], pair[1]];
                    x.min(u) < view.x + view.w
                        && x.max(u) > view.x
                        && y.min(v) < view.y + view.h
                        && y.max(v) > view.y
                }) {
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    if !edge.label.trim().is_empty() {
                        text.push_str(&edge.label);
                        text.push_str(": ");
                    }
                    text.push_str(edge.description());
                }
            }
        }
        text
    }
}

impl CellData {
    pub fn is_empty(&self) -> bool {
        !self.fills && self.entries.is_empty()
    }

    pub(crate) fn value(&self, name: &str) -> Option<&str> {
        let mut entries = self.entries.iter();
        entries.find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    pub(super) fn bytes(&self) -> usize {
        let entries = self.entries.iter();
        entries.map(|(n, v)| 48 + n.len() + v.len()).sum()
    }
}

/// The lists to change. One that is `None` stays as it is.
#[derive(Clone, Debug, Default)]
pub struct DataChange {
    /// For the shape, the connector or its label with this number.
    pub cell: Option<(u64, CellData)>,
    pub page: Option<CellData>,
    pub file: Option<Vec<(String, String)>>,
}

/// Why a list of names and values cannot be used.
#[derive(Clone, PartialEq)]
pub enum BadData {
    /// A name is empty, or has a sign that no file can hold there.
    Name(String),
    /// draw.io uses this name itself.
    Reserved(String),
    Twice(String),
    /// The value of this name is too long or has signs that no file can hold.
    Value(String),
    TooMany,
    /// With it the file would be too large to be opened again.
    TooLarge,
    /// With it the file would have more parts than can be opened again.
    TooManyParts,
    /// The file has values that cannot be read, so that they would be lost.
    Unreadable,
}

// The editor can name the offending field by matching the variant. Neither
// display nor debug formatting should send a document's field names to logs.
impl std::fmt::Debug for BadData {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Self::Name(_) => "Name",
            Self::Reserved(_) => "Reserved",
            Self::Twice(_) => "Twice",
            Self::Value(_) => "Value",
            Self::TooMany => "TooMany",
            Self::TooLarge => "TooLarge",
            Self::TooManyParts => "TooManyParts",
            Self::Unreadable => "Unreadable",
        })
    }
}

impl std::fmt::Display for BadData {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "unusable data: {self:?}")
    }
}
impl std::error::Error for BadData {}

/// Can an attribute have this name? A colon would name a namespace.
fn is_name(name: &str) -> bool {
    let start = |c: char| {
        matches!(c, 'A'..='Z' | 'a'..='z' | '_' | '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}'
            | '\u{F8}'..='\u{2FF}' | '\u{370}'..='\u{37D}' | '\u{37F}'..='\u{1FFF}'
            | '\u{200C}'..='\u{200D}' | '\u{2070}'..='\u{218F}' | '\u{2C00}'..='\u{2FEF}'
            | '\u{3001}'..='\u{D7FF}' | '\u{F900}'..='\u{FDCF}' | '\u{FDF0}'..='\u{FFFD}'
            | '\u{10000}'..='\u{EFFFF}')
    };
    let more = |c: char| {
        start(c)
            || matches!(c, '-' | '.' | '0'..='9' | '\u{B7}' | '\u{300}'..='\u{36F}'
                | '\u{203F}'..='\u{2040}')
    };
    let mut chars = name.chars();
    chars.next().is_some_and(start) && chars.all(more) && name != "xmlns"
}

/// Only what differs from `old` is looked at: what a file came with stays. A
/// name of the `file` is not that of an attribute, so it can have any signs.
fn check(
    new: &[(String, String)],
    old: &[(String, String)],
    file: bool,
) -> std::result::Result<(), BadData> {
    let holds = |c: char| {
        matches!(c, '\n' | '\r' | '\t') || c >= ' ' && !matches!(c, '\u{FFFE}' | '\u{FFFF}')
    };
    if new.len() > MAX_ENTRIES.max(old.len()) {
        return Err(BadData::TooMany);
    }
    let known: HashMap<&str, &str> = old.iter().map(|(n, v)| (&**n, &**v)).collect();
    let mut seen = HashSet::new();
    for (name, value) in new {
        if !seen.insert(name) {
            return Err(BadData::Twice(name.clone()));
        }
        let before = known.get(name.as_str());
        if before.is_none() {
            if !file && matches!(name.as_str(), "id" | "label" | "placeholders") {
                return Err(BadData::Reserved(name.clone()));
            }
            let usable = if file {
                !name.trim().is_empty() && name.chars().all(holds)
            } else {
                is_name(name)
            };
            if name.len() > MAX_NAME_BYTES || !usable {
                return Err(BadData::Name(name.clone()));
            }
        }
        if before != Some(&value.as_str())
            && (value.len() > MAX_VALUE_BYTES || !value.chars().all(holds))
        {
            return Err(BadData::Value(name.clone()));
        }
    }
    Ok(())
}

type Held = Option<Arc<CellData>>;

fn held(new: CellData) -> Held {
    (!new.is_empty()).then(|| Arc::new(new))
}

/// The lists as they were before a change.
#[derive(Clone, Debug, Default)]
pub(super) struct DataSwap {
    page: usize,
    cells: Vec<(u64, Held)>,
    own: Option<Held>,
    file: Option<Option<Arc<Vars>>>,
}

impl DataSwap {
    pub(super) fn swap(
        &mut self,
        pages: &mut [DiagramPage],
        vars: &mut Option<Arc<Vars>>,
    ) -> usize {
        let page = &mut pages[self.page];
        for (id, held) in &mut self.cells {
            if let Some(now) = page.data_mut(*id) {
                std::mem::swap(held, now);
            }
        }
        if let Some(own) = &mut self.own {
            std::mem::swap(own, &mut page.data);
        }
        if let Some(file) = &mut self.file {
            std::mem::swap(file, vars);
        }
        self.bytes()
    }

    fn bytes(&self) -> usize {
        let cells = self.cells.iter().map(|(_, held)| held);
        let held = cells.chain(&self.own).flatten().map(|d| d.bytes());
        let file = self.file.iter().flatten().map(|v| v.bytes());
        256 + held.chain(file).sum::<usize>()
    }
}

impl DiagramPage {
    fn data_mut(&mut self, id: u64) -> Option<&mut Held> {
        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
            return Some(&mut n.data);
        }
        self.edges.iter_mut().find_map(|e| {
            if e.id == id {
                return Some(&mut e.data);
            }
            let label = e.labels.iter_mut().find(|l| l.id == id)?;
            Some(&mut label.data)
        })
    }

    fn data(&self, id: u64) -> Option<&Held> {
        let node = self.nodes.iter().find(|n| n.id == id).map(|n| &n.data);
        node.or_else(|| {
            self.edges.iter().find_map(|e| {
                let label = || e.labels.iter().find(|l| l.id == id).map(|l| &l.data);
                if e.id == id { Some(&e.data) } else { label() }
            })
        })
    }

    /// Does a label of the page show values?
    fn fills(&self) -> bool {
        let on = |held: &Held| held.as_ref().is_some_and(|d| d.fills);
        self.nodes.iter().any(|n| on(&n.data))
            || self
                .edges
                .iter()
                .any(|e| on(&e.data) || e.labels.iter().any(|l| on(&l.data)))
    }

    /// Does a label ask for the name of the file?
    fn names_file(&self) -> bool {
        let asks = |held: &Held, label: &str| {
            held.as_ref().is_some_and(|d| d.fills) && label.contains("%filename%")
        };
        let node = |n: &DiagramNode| asks(&n.data, n.html_label.as_deref().unwrap_or(&n.label));
        let edge = |e: &DiagramEdge| {
            asks(&e.data, e.html_label.as_deref().unwrap_or(&e.label))
                || e.labels
                    .iter()
                    .any(|l| asks(&l.data, l.html.as_deref().unwrap_or(&l.text)))
        };
        self.nodes.iter().any(node) || self.edges.iter().any(edge)
    }
}

type Label = (String, Arc<Vec<crate::label::Run>>, Option<Arc<str>>);

/// A filled label as it is shown.
fn content(filled: String, html: bool) -> Label {
    let (label, runs) = crate::formats::drawio::content(&filled, html);
    (label, runs.into(), html.then(|| filled.into()))
}

/// Finds what a name stands for: the cell itself, what it is in, its layer,
/// the page and the file.
struct Lookup<'a> {
    page: &'a DiagramPage,
    nodes: HashMap<u64, &'a DiagramNode>,
    values: Values<'a>,
}

/// A cell whose label is filled, and what is around it.
#[derive(Clone, Copy)]
struct Asking<'a> {
    key: (char, u64),
    data: &'a Held,
    group: Option<u64>,
    layer: usize,
    /// The connector that this is a label of.
    line: Option<&'a DiagramEdge>,
}

impl<'a> Lookup<'a> {
    fn value(&self, asking: Asking<'a>, name: &str) -> Option<String> {
        let kin = self.page.origin.kin();
        if name == "id" {
            // A new cell gets its number when it is saved.
            let (kind, id) = asking.key;
            return kin?.id(&format!("{kind}{id}")).map(str::to_owned);
        }
        let mut now = asking;
        // Bounded, as damaged groups could be in one another.
        for _ in 0..64 {
            if let Some(value) = now.data.as_ref().and_then(|d| d.value(name)) {
                return Some(value.into());
            }
            if let Some(line) = now.line {
                now = Asking {
                    key: ('e', line.id),
                    data: &line.data,
                    group: line.group_id,
                    layer: line.layer,
                    line: None,
                };
                continue;
            }
            let around = now.group.and_then(|id| self.nodes.get(&id));
            if let Some(kin) = kin {
                let (kind, id) = now.key;
                let parent = match around {
                    Some(n) => format!("n{}", n.id),
                    None => (now.layer + 1).to_string(),
                };
                if let Some(value) = kin.between(&format!("{kind}{id}"), &parent, name) {
                    return Some(value.into());
                }
            }
            let Some(n) = around else { break };
            now = Asking {
                key: ('n', n.id),
                data: &n.data,
                group: n.group_id,
                layer: n.layer,
                line: None,
            };
        }
        let layer = || kin?.held(&(now.layer + 1).to_string(), name);
        let page = || self.page.data.as_ref()?.value(name);
        match layer().or_else(page) {
            Some(value) => Some(value.into()),
            None => self.values.value(name),
        }
    }

    fn fill(&self, asking: Asking<'a>, label: &str) -> Option<String> {
        if !asking.data.as_ref().is_some_and(|d| d.fills) {
            return None;
        }
        self.values.fill(label, |name| self.value(asking, name))
    }
}

impl DiagramSession {
    /// Page `index` as people see it, with the values its `%name%` placeholders
    /// stand for. Draw and export this one, and edit and save the page itself.
    pub fn shown_page(&self, index: usize) -> Cow<'_, DiagramPage> {
        self.shown_page_with(index, None)
    }

    /// Does the label of this shape show the values of its `%name%` placeholders?
    pub fn has_values(&self, index: usize, id: u64) -> bool {
        let held = self.pages[index].data(id);
        held.is_some_and(|d| d.as_ref().is_some_and(|d| d.fills))
    }

    /// [`Self::shown_page`], but with the label of the shape `raw` as it is written.
    pub fn shown_page_with(&self, index: usize, raw: Option<u64>) -> Cow<'_, DiagramPage> {
        let page = &self.pages[index];
        let mut shown = Cow::Borrowed(page);
        if let Some(id) = raw
            && let Some(i) = page.nodes.iter().position(|n| n.id == id)
            && page.nodes[i].cell_math(page.paper.math)
            && crate::math::may_contain_math(&page.nodes[i].label)
        {
            let node = &mut shown.to_mut().nodes[i];
            let mut style = if node.source_style.is_empty() {
                node.kind.drawio_style().to_owned()
            } else {
                node.source_style.to_string()
            };
            set_style(&mut style, "math", Some("0"));
            node.source_style = style.into();
            if let Some(cs) = node.cloud_style.as_deref() {
                let mut cs = cs.to_owned();
                set_style(&mut cs, "math", Some("0"));
                node.cloud_style = Some(cs.into());
            }
        }
        if !page.fills() {
            return shown;
        }
        let find = Lookup {
            page,
            nodes: page.nodes.iter().map(|n| (n.id, n)).collect(),
            values: Values::new(
                &page.name,
                index + 1,
                self.pages.len(),
                self.vars(),
                &self.shown,
            ),
        };
        for (i, node) in page.nodes.iter().enumerate() {
            if raw == Some(node.id) {
                continue;
            }
            let asking = Asking {
                key: ('n', node.id),
                data: &node.data,
                group: node.group_id,
                layer: node.layer,
                line: None,
            };
            let label = node.html_label.as_deref().unwrap_or(&node.label);
            if let Some(filled) = find.fill(asking, label) {
                let node = &mut shown.to_mut().nodes[i];
                (node.label, node.runs, node.html_label) =
                    content(filled, node.html_label.is_some());
            }
        }
        for (i, edge) in page.edges.iter().enumerate() {
            let asking = Asking {
                key: ('e', edge.id),
                data: &edge.data,
                group: edge.group_id,
                layer: edge.layer,
                line: None,
            };
            let label = edge.html_label.as_deref().unwrap_or(&edge.label);
            if let Some(filled) = find.fill(asking, label) {
                let edge = &mut shown.to_mut().edges[i];
                (edge.label, edge.runs, edge.html_label) =
                    content(filled, edge.html_label.is_some());
            }
            for (at, label) in edge.labels.iter().enumerate() {
                let asking = Asking {
                    key: ('l', label.id),
                    data: &label.data,
                    line: Some(edge),
                    ..asking
                };
                let text = label.html.as_deref().unwrap_or(&label.text);
                if let Some(filled) = find.fill(asking, text) {
                    let label = &mut shown.to_mut().edges[i].labels[at];
                    (label.text, label.runs, label.html) = content(filled, label.html.is_some());
                }
            }
        }
        shown
    }

    /// What the placeholders for the file name and the clock show. It is not
    /// part of the drawing. True when a label shows the name and it is new.
    pub fn show_as(&mut self, shown: Shown) -> bool {
        let renamed = self.shown.file_name != shown.file_name;
        self.shown = shown;
        renamed && self.pages.iter().any(DiagramPage::names_file)
    }

    pub(crate) fn vars(&self) -> &Vars {
        self.vars.as_deref().unwrap_or_else(|| self.around.vars())
    }

    /// The names and values of a shape, a connector or its label.
    pub fn cell_data(&self, page: usize, id: u64) -> Option<CellData> {
        let held = self.pages.get(page)?.data(id)?;
        Some(held.as_deref().cloned().unwrap_or_default())
    }

    pub fn page_data(&self, page: usize) -> CellData {
        let held = self.pages.get(page).and_then(|p| p.data.as_deref());
        held.cloned().unwrap_or_default()
    }

    /// The names and values that every page can show. None when the file has
    /// some that cannot be read.
    pub fn file_data(&self) -> Option<Vec<(String, String)>> {
        self.vars().entries()
    }

    /// Change the lists of a cell, its page and the file as one step. False when
    /// they are the same.
    pub fn set_data(&mut self, page: usize, change: DataChange) -> Result<bool> {
        let p = self.pages.get(page).context("page")?;
        let mut swap = DataSwap {
            page,
            ..Default::default()
        };
        if let Some((id, new)) = change.cell {
            let old = p.data(id).context("no such cell")?;
            let known = old.as_deref().map_or(&[][..], |d| &d.entries[..]);
            check(&new.entries, known, false)?;
            let new = held(new);
            if new != *old {
                swap.cells.push((id, new));
            }
        }
        if let Some(new) = change.page {
            let known = p.data.as_deref().map_or(&[][..], |d| &d.entries[..]);
            check(&new.entries, known, false)?;
            let new = held(new);
            if new != p.data {
                swap.own = Some(new);
            }
        }
        if let Some(new) = change.file {
            let old = self.vars();
            let known = old.entries().ok_or(BadData::Unreadable)?;
            check(&new, &known, true)?;
            if new != known {
                swap.file = Some(Some(Arc::new(old.with(&new))));
            }
        }
        if swap.cells.is_empty() && swap.own.is_none() && swap.file.is_none() {
            return Ok(false);
        }
        self.use_data(swap)?;
        Ok(true)
    }

    /// Give these shapes, connectors and labels of connectors the names and
    /// values as one step. Of a name that one has already, only the value
    /// changes, and its other names stay. False when nothing changes.
    pub fn paste_data(
        &mut self,
        page: usize,
        cells: &[u64],
        entries: &[(String, String)],
    ) -> Result<bool> {
        let p = self.pages.get(page).context("page")?;
        let mut swap = DataSwap {
            page,
            ..Default::default()
        };
        for id in cells {
            let old = p.data(*id).context("no such cell")?;
            let mut new = old.as_deref().cloned().unwrap_or_default();
            for (name, value) in entries {
                match new.entries.iter_mut().find(|(n, _)| n == name) {
                    Some((_, now)) => now.clone_from(value),
                    None => new.entries.push((name.clone(), value.clone())),
                }
            }
            let known = old.as_deref().map_or(&[][..], |d| &d.entries[..]);
            check(&new.entries, known, false)?;
            let new = held(new);
            if new != *old {
                swap.cells.push((*id, new));
            }
        }
        if swap.cells.is_empty() {
            return Ok(false);
        }
        self.use_data(swap)?;
        Ok(true)
    }

    fn use_data(&mut self, mut swap: DataSwap) -> Result<()> {
        // After the swap it holds what was there before.
        let bytes = self.swap_data(&mut swap);
        if let Err(error) = crate::write::write_drawio(self) {
            // Not if the file could not be saved before either.
            self.swap_data(&mut swap);
            if crate::write::write_drawio(self).is_ok() {
                return Err(refused(error));
            }
            self.swap_data(&mut swap);
        }
        self.record(bytes, Some(Change::Data(Box::new(swap))));
        Ok(())
    }

    fn swap_data(&mut self, swap: &mut DataSwap) -> usize {
        let (mut pages, mut vars) = (std::mem::take(&mut self.pages), self.vars.take());
        let bytes = swap.swap(&mut pages, &mut vars);
        (self.pages, self.vars) = (pages, vars);
        bytes
    }
}

/// Why a file with new data cannot be saved, if that can be told to people.
fn refused(error: anyhow::Error) -> anyhow::Error {
    let large = [crate::formats::XML_TOO_LARGE, crate::FILE_TOO_LARGE];
    if error
        .chain()
        .any(|e| large.contains(&e.to_string().as_str()))
    {
        return BadData::TooLarge.into();
    }
    let parts = |e: &(dyn std::error::Error + 'static)| {
        matches!(e.downcast_ref(), Some(roxmltree::Error::NodesLimitReached))
    };
    if error.chain().any(parts) {
        return BadData::TooManyParts.into();
    }
    error
}

fn tags(data: &Held) -> &str {
    data.as_deref()
        .and_then(|d| d.value("tags"))
        .unwrap_or_default()
}

impl DiagramNode {
    pub fn tags(&self) -> &str {
        tags(&self.data)
    }
}
impl DiagramEdge {
    pub fn tags(&self) -> &str {
        tags(&self.data)
    }
}
impl DiagramPage {
    pub fn tagged_cells(&self) -> impl Iterator<Item = (u64, &str)> {
        self.nodes
            .iter()
            .map(|n| (n.id, n.tags()))
            .chain(self.edges.iter().map(|e| (e.id, e.tags())))
    }
    pub fn hidden_tags(&self) -> &std::collections::BTreeSet<String> {
        &self.hidden_tags
    }
    pub(super) fn filtered(&self, tags: &str) -> bool {
        !self.hidden_tags.is_empty()
            && tags
                .split_whitespace()
                .any(|t| self.hidden_tags.contains(t))
    }
}

impl DiagramSession {
    /// Keep a tag selection in undo order without marking the drawing modified.
    pub fn record_tag_selection(&mut self, page: usize, before: Vec<u64>, after: Vec<u64>) {
        if before == after || page >= self.pages.len() {
            return;
        }
        let revision = self.revision;
        self.record(
            64 + 8 * (before.len() + after.len()),
            Some(Change::TagSelection(page, before, after)),
        );
        self.revision = revision;
    }

    pub fn pending_tag_selection(&self, redo: bool) -> Option<(usize, Vec<u64>)> {
        let history = if redo {
            &self.redo_stack
        } else {
            &self.undo_stack
        };
        match &history.back()?.change {
            Change::TagSelection(page, before, after) => {
                Some((*page, if redo { after.clone() } else { before.clone() }))
            }
            _ => None,
        }
    }

    /// Visibility is a view filter. Never rewrite a cell's own visible flag.
    pub fn filter_tag(&mut self, page: usize, tag: &str, hide: bool) -> Result<()> {
        let p = self.pages.get(page).context("page")?;
        ensure!(
            tag.split_whitespace().eq([tag]) && tag.len() <= MAX_VALUE_BYTES,
            "invalid tag"
        );
        if p.hidden_tags.contains(tag) == hide {
            return Ok(());
        }
        ensure!(
            !hide
                || p.tagged_cells()
                    .any(|(_, s)| s.split_whitespace().any(|t| t == tag)),
            "unknown tag"
        );
        self.record(tag.len() + 64, Some(Change::TagFilter(page, tag.into())));
        let tags = &mut self.pages[page].hidden_tags;
        if hide {
            tags.insert(tag.to_owned());
        } else {
            tags.remove(tag);
        }
        Ok(())
    }

    /// One history entry even for a selection with different existing tags.
    pub fn assign_tag(&mut self, page: usize, ids: &[u64], tag: &str, add: bool) -> Result<bool> {
        ensure!(
            tag.split_whitespace().eq([tag]) && tag.len() <= MAX_VALUE_BYTES,
            "invalid tag"
        );
        let p = self.pages.get(page).context("page")?;
        let mut swap = DataSwap {
            page,
            ..Default::default()
        };
        let mut seen = HashSet::new();
        let mut bytes = 0;
        for &id in ids {
            if !seen.insert(id) {
                continue;
            }
            let old = p.data(id).context("cell")?;
            let current = tags(old);
            if current.split_whitespace().any(|t| t == tag) == add {
                continue;
            }
            let mut new = old.as_deref().cloned().unwrap_or_default();
            let value = if add {
                format!("{current} {tag}").trim().to_owned()
            } else {
                current
                    .split_whitespace()
                    .filter(|&t| t != tag)
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            if value.is_empty() {
                new.entries.retain(|(k, _)| k != "tags");
            } else if let Some((_, v)) = new.entries.iter_mut().find(|(k, _)| k == "tags") {
                *v = value;
            } else {
                new.entries.push(("tags".into(), value));
            }
            check(
                &new.entries,
                old.as_deref().map_or(&[], |d| d.entries.as_slice()),
                false,
            )?;
            bytes += new.bytes();
            ensure!(bytes <= crate::MAX_DOCUMENT_BYTES, "tag budget");
            swap.cells.push((id, held(new)));
        }
        if swap.cells.is_empty() {
            return Ok(false);
        }
        self.use_data(swap)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_of_a_refusal_is_the_real_one() {
        let reason = |xml: String| {
            let error = crate::parse(xml.as_bytes()).err().unwrap();
            refused(error.context("serialized")).downcast::<BadData>()
        };
        let many = format!(
            "<mxfile>{}</mxfile>",
            "<a/>".repeat(crate::formats::USUAL.nodes as usize + 1)
        );
        assert_eq!(reason(many).unwrap(), BadData::TooManyParts);
        let long = format!("<mxfile a='{}'/>", "x".repeat(crate::formats::USUAL.xml));
        assert_eq!(reason(long).unwrap(), BadData::TooLarge);
        // Any other one stays what it is.
        assert!(reason("<mxfile".into()).is_err());
    }

    #[test]
    fn names_are_what_a_file_can_hold() {
        for name in ["owner", "رقم_الجهاز", "المالك", "a-1.b", "_x", "Größe"] {
            assert!(is_name(name), "{name}");
        }
        for name in [
            "", "1a", "a b", "a:b", "a=b", "a%", "xmlns", "-a", "a\"b", "<a",
        ] {
            assert!(!is_name(name), "{name}");
        }
    }

    #[test]
    fn what_a_file_came_with_is_not_checked_again() {
        let pair = |n: &str, v: &str| (n.to_owned(), v.to_owned());
        let old = [pair("two words", "\u{1}")];
        assert_eq!(check(&old, &old, false), Ok(()));
        let wrong = |new: &[(String, String)]| check(new, &old, false).unwrap_err();
        assert!(matches!(
            wrong(&[pair("two words", "\u{2}")]),
            BadData::Value(_)
        ));
        assert!(matches!(wrong(&[pair("more words", "")]), BadData::Name(_)));
        assert!(matches!(wrong(&[pair("label", "")]), BadData::Reserved(_)));
        assert!(matches!(
            wrong(&[pair("a", ""), pair("a", "")]),
            BadData::Twice(_)
        ));
        // Names of the file can have spaces.
        assert_eq!(check(&[pair("more words", "")], &[], true), Ok(()));
        for name in ["", " ", "\u{1}"] {
            let bad = check(&[pair(name, "")], &[], true);
            assert_eq!(bad, Err(BadData::Name(name.into())));
        }
        let long = "x".repeat(MAX_VALUE_BYTES + 1);
        assert!(matches!(wrong(&[pair("a", &long)]), BadData::Value(_)));
    }
}
