// SPDX-License-Identifier: MPL-2.0
//! Visio stencils (`.vssx`, `.vssm`), read into reusable master pages with the
//! same style, theme, geometry, and text fidelity as `.vsdx` drawings.
use super::office::{Package, has_opc_macros};
use super::sheet::{Book, Kept, Links, Names};
use super::*;
use crate::write::escape_xml_attr;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Maximum masters retained from a single stencil package.
pub const MAX_STENCIL_MASTERS: usize = 4096;

/// What all masters of a package may take together. Each master is a small
/// drawing of its own and also stays within the limits of one drawing.
const STENCIL_SHAPES: usize = 4 * SHAPES;
const STENCIL_WORK: usize = 4 * WORK;
const STENCIL_COST: usize = 4 * COST;
const STENCIL_POINTS: usize = 4 * outline::POINTS;
const STENCIL_BOXES: usize = 4 * BOXES;

/// What the masters before this one took.
#[derive(Default)]
struct Spent {
    shapes: usize,
    work: usize,
    cost: usize,
    points: usize,
    boxes: usize,
}

impl Spent {
    /// Give the next master the room of a whole drawing. False when the package
    /// has none left.
    fn next(&mut self, state: &mut State) -> bool {
        self.shapes += std::mem::take(&mut state.shapes);
        self.work += std::mem::take(&mut state.work);
        self.cost += std::mem::take(&mut state.cost);
        self.points += std::mem::take(&mut state.points);
        self.boxes += std::mem::take(&mut state.boxes);
        self.shapes < STENCIL_SHAPES
            && self.work < STENCIL_WORK
            && self.cost < STENCIL_COST
            && self.points < STENCIL_POINTS
            && self.boxes < STENCIL_BOXES
    }
}

/// One reusable shape or connector master inside a [`VisioStencil`].
#[derive(Clone, Debug, PartialEq)]
pub struct VisioMaster {
    pub id: String,
    pub name: String,
    pub universal: String,
    pub prompt: String,
    pub page: Page,
}

/// A parsed `.vssx` or `.vssm` stencil library. Embedded VBA macro streams are
/// detected and flagged in [`Self::has_macros`] without ever being executed.
#[derive(Clone, Debug, PartialEq)]
pub struct VisioStencil {
    pub name: String,
    pub masters: Vec<VisioMaster>,
    pub has_macros: bool,
    pub unshown: Vec<Unshown>,
}

impl VisioStencil {
    /// Return indices of masters matching `query` across English universal
    /// names, localized/Arabic names, prompts, and the stencil's own title.
    pub fn matches(&self, query: &str) -> Vec<usize> {
        let q = crate::panel::normalize(query);
        if q.is_empty() {
            return (0..self.masters.len()).collect();
        }
        let group = crate::panel::normalize(&self.name);
        self.masters
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                let fields = [
                    group.as_str(),
                    &crate::panel::normalize(&m.name),
                    &crate::panel::normalize(&m.universal),
                    &crate::panel::normalize(&m.prompt),
                ];
                q.split_whitespace()
                    .all(|word| fields.iter().any(|f| f.contains(word)))
            })
            .map(|(i, _)| i)
            .collect()
    }
}

/// Check whether a Visio OPC package (`.vsdx`, `.vssx`, `.vssm`, `.vstx`,
/// `.vstm`) or binary OLE2 container (`.vsd`) carries an embedded VBA macro
/// project, without executing or interpreting any macro code.
pub fn visio_has_macros(bytes: &[u8]) -> bool {
    if bytes.starts_with(b"PK") {
        return Package::open(bytes).is_ok_and(|files| has_opc_macros(&files));
    }
    if bytes.starts_with(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1") {
        return super::super::cfb::has_vba_macros(bytes);
    }
    false
}

/// Open a `.vssx` or `.vssm` Visio stencil package into a [`VisioStencil`].
pub fn read_visio_stencil(name: &str, bytes: &[u8]) -> Result<VisioStencil> {
    ensure!(
        bytes.len() <= crate::MAX_DOCUMENT_BYTES,
        crate::FILE_TOO_LARGE
    );
    let files = Package::open(bytes)?;
    let has_macros = has_opc_macros(&files);
    let mut left = Left {
        all: NODES,
        kept: KEPT_NODES,
    };
    let wanted = |part_name: &&str| {
        let sub = part_name.strip_prefix("visio/").unwrap_or("");
        matches!(sub, "document.xml" | "masters/masters.xml") || sub.ends_with(".rels")
    };
    let texts: BTreeMap<&str, String> = files
        .names()
        .filter(wanted)
        .filter_map(|part_name| Some((part_name, text(&files, part_name).ok()?)))
        .collect();
    let docs: BTreeMap<&str, Xml> = texts
        .iter()
        .filter_map(|(part_name, content)| Some((*part_name, left.keep(content).ok()?)))
        .collect();
    let masters_doc = docs
        .get("visio/masters/masters.xml")
        .context("missing visio/masters/masters.xml")?;

    let links: Links = docs
        .iter()
        .filter_map(|(part_name, doc)| {
            let (folder, file) = part_name.rsplit_once("/_rels/")?;
            let of = format!("{folder}/{}", file.strip_suffix(".rels")?);
            Some((of, relations(folder, doc.root_element())))
        })
        .collect();
    let none = HashMap::new();

    let mut themes = Themes::default();
    let mut room = THEME_NODES;
    let is_theme =
        |part_name: &&str| part_name.starts_with("visio/theme/") && part_name.ends_with(".xml");
    for part_name in files.names().filter(is_theme).take(THEMES) {
        let Ok(content) = text(&files, part_name) else {
            continue;
        };
        if let Ok((doc, nodes)) = left.parse(&content, room) {
            room -= nodes;
            themes.add(doc.root_element());
        }
    }

    let file = File {
        files: &files,
        pages: &[],
        masters: sheet::masters(Some(masters_doc), links.get("visio/masters/masters.xml")),
        styles: sheet::styles(docs.get("visio/document.xml")),
        themes,
        links: &links,
        none: &none,
        loose: !files
            .names()
            .any(|part_name| part_name == "visio/document.xml"),
    };

    let all_xml: Texts = files
        .names()
        .filter(|part_name| part_name.starts_with("visio/") && part_name.ends_with(".xml"))
        .map(|part_name| (part_name, OnceCell::new()))
        .collect();
    let mut shelf = Shelf {
        texts: &all_xml,
        parts: HashMap::new(),
        followed: HashSet::new(),
    };
    let photo = |part: &str| files.read(part, PICTURE_BYTES).ok();
    let mut state = State::default();
    let mut out_masters = Vec::new();
    let mut spent = Spent::default();

    if has_macros {
        state.unshown.push(Unshown {
            page: 0,
            part: Part::Macros,
            name: String::new(),
        });
    }

    for master_node in masters_doc
        .root_element()
        .children()
        .filter(|n| tag(*n) == "Master")
    {
        if matches!(field(master_node, "Hidden"), Some("1" | "true" | "TRUE")) {
            continue;
        }
        if out_masters.len() >= MAX_STENCIL_MASTERS || !spent.next(&mut state) {
            state.name(Part::Rest, "");
            break;
        }
        let Some(id) = field(master_node, "ID").filter(|s| !s.is_empty()) else {
            continue;
        };
        let universal = field(master_node, "NameU").unwrap_or("").to_owned();
        let display = field(master_node, "Name")
            .filter(|s| !s.is_empty())
            .or_else(|| (!universal.is_empty()).then_some(universal.as_str()))
            .unwrap_or(id)
            .to_owned();
        let prompt = field(master_node, "Prompt").unwrap_or("").to_owned();

        state.page = out_masters.len();
        (state.full, state.plain, state.unshaded) = (false, false, false);

        shelf.fetch_masters(&file, vec![id.to_owned()], &mut left, &mut state.work);
        let Some(&part_path) = file.masters.get(id) else {
            state.name(Part::Master, &display);
            continue;
        };
        let kept = match shelf.parts.get(part_path) {
            Some(Ok(kept)) => kept,
            Some(Err(Unread::Large { together })) => {
                state.name(
                    Part::Large {
                        together: *together,
                    },
                    &display,
                );
                continue;
            }
            _ => {
                state.name(Part::Master, &display);
                continue;
            }
        };

        let book = Book {
            masters: &file.masters,
            styles: &file.styles,
            themes: &file.themes,
            kept: &shelf.parts,
            links: file.links,
            none: file.none,
        };
        let master_rels = file.links.get(part_path).unwrap_or(&none);
        let Some((w_in, h_in, synthetic_xml)) =
            build_master_instance_xml(id, kept, &book, master_rels, &mut state.work)
        else {
            continue;
        };
        let Ok(page_doc) = left.page(&synthetic_xml) else {
            state.name(Part::Master, &display);
            continue;
        };

        let mut info = PageInfo::plain(&display, None, &none);
        info.width = (w_in * DPI).clamp(1., REACH);
        info.height = (h_in * DPI).clamp(1., REACH);
        state.records.background = false;
        state.records.scale = 1.;
        state.begin_source(&info, false);

        let mut reader = Reader {
            book: &book,
            state: &mut state,
            photo: &photo,
            loose: file.loose,
            scale: DPI,
            hidden: &info.hidden,
            cast: info.cast,
        };
        reader.page(page_doc.root_element(), &info, info.height);

        let mut page = Page::new(&display, info.width as f32, info.height as f32);
        page.diagram_id = Some(format!("stencil-{}", out_masters.len()));
        state.finish_page(&mut page);
        state.shades = 0;

        if page.items.is_empty()
            && page
                .visio
                .as_ref()
                .is_none_or(|v| v.shapes.iter().all(|s| s.hidden.is_empty()))
        {
            continue;
        }

        out_masters.push(VisioMaster {
            id: id.to_owned(),
            name: display,
            universal,
            prompt,
            page,
        });
    }

    let clean_name = name.trim();
    Ok(VisioStencil {
        name: if clean_name.is_empty() {
            "Visio Stencil".into()
        } else {
            clean_name.into()
        },
        masters: out_masters,
        has_macros,
        unshown: state.unshown,
    })
}

fn build_master_instance_xml<'a, 'b>(
    id: &str,
    kept: &'a Kept<'b>,
    book: &Book<'a, 'b>,
    master_rels: &'a HashMap<String, String>,
    work: &mut usize,
) -> Option<(f64, f64, String)> {
    let top: Vec<_> = sheet::shapes(kept.doc.root_element()).collect();
    if top.is_empty() {
        return None;
    }
    let mut escaped_id = String::new();
    escape_xml_attr(id, &mut escaped_id);

    if top.len() == 1 {
        let resolved = book.sheet(top[0], master_rels, true, work);
        if resolved.kind == Some("Guide") {
            return None;
        }
        if resolved.cells.contains_key("BeginX") {
            let names = Names {
                size: (None, None),
                holder: None,
            };
            let bx = resolved.length("BeginX", &names).unwrap_or(0.);
            let by = resolved.length("BeginY", &names).unwrap_or(0.);
            let ex = resolved.length("EndX", &names).unwrap_or(1.);
            let ey = resolved.length("EndY", &names).unwrap_or(0.);
            let (dx, dy) = (ex - bx, ey - by);
            let w = dx.abs().clamp(0.5, REACH / DPI);
            let h = dy.abs().clamp(0.5, REACH / DPI);
            let (cx, cy) = (w / 2., h / 2.);
            let (nbx, nby, nex, ney) = (cx - dx / 2., cy - dy / 2., cx + dx / 2., cy + dy / 2.);
            let xml = format!(
                "<PageContents><Shapes><Shape ID='1' Type='Shape' Master=\"{escaped_id}\"><Cell N='BeginX' V='{nbx}'/><Cell N='BeginY' V='{nby}'/><Cell N='EndX' V='{nex}'/><Cell N='EndY' V='{ney}'/></Shape></Shapes></PageContents>"
            );
            return Some((w, h, xml));
        }
        let outer = Names {
            size: (None, None),
            holder: None,
        };
        let width = resolved.length("Width", &outer);
        let outer2 = Names {
            size: (width, None),
            holder: None,
        };
        let height = resolved.length("Height", &outer2);
        let w = width.unwrap_or(1.).abs().clamp(1. / DPI, REACH / DPI);
        let h = height.unwrap_or(0.5).abs().clamp(1. / DPI, REACH / DPI);
        let names = Names {
            size: (Some(w), Some(h)),
            holder: None,
        };
        let loc_x = resolved.length("LocPinX", &names).unwrap_or(w / 2.);
        let loc_y = resolved.length("LocPinY", &names).unwrap_or(h / 2.);
        let kind_attr = match resolved.kind {
            Some("Group") => " Type='Group'",
            _ => " Type='Shape'",
        };
        let xml = format!(
            "<PageContents><Shapes><Shape ID='1'{kind_attr} Master=\"{escaped_id}\"><Cell N='PinX' V='{loc_x}'/><Cell N='PinY' V='{loc_y}'/></Shape></Shapes></PageContents>"
        );
        return Some((w, h, xml));
    }

    let (mut min_x, mut min_y) = (f64::INFINITY, f64::INFINITY);
    let (mut max_x, mut max_y) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for node in &top {
        let resolved = book.sheet(*node, master_rels, true, work);
        if resolved.kind == Some("Guide") {
            continue;
        }
        let outer = Names {
            size: (None, None),
            holder: None,
        };
        if resolved.cells.contains_key("BeginX") {
            let bx = resolved.length("BeginX", &outer).unwrap_or(0.);
            let by = resolved.length("BeginY", &outer).unwrap_or(0.);
            let ex = resolved.length("EndX", &outer).unwrap_or(1.);
            let ey = resolved.length("EndY", &outer).unwrap_or(0.);
            min_x = min_x.min(bx).min(ex);
            max_x = max_x.max(bx).max(ex);
            min_y = min_y.min(by).min(ey);
            max_y = max_y.max(by).max(ey);
        } else {
            let width = resolved.length("Width", &outer);
            let outer2 = Names {
                size: (width, None),
                holder: None,
            };
            let height = resolved.length("Height", &outer2);
            let cw = width.unwrap_or(1.).abs();
            let ch = height.unwrap_or(0.5).abs();
            let names = Names {
                size: (Some(cw), Some(ch)),
                holder: None,
            };
            let px = resolved.length("PinX", &names).unwrap_or(cw / 2.);
            let py = resolved.length("PinY", &names).unwrap_or(ch / 2.);
            let lx = resolved.length("LocPinX", &names).unwrap_or(cw / 2.);
            let ly = resolved.length("LocPinY", &names).unwrap_or(ch / 2.);
            min_x = min_x.min(px - lx);
            max_x = max_x.max(px - lx + cw);
            min_y = min_y.min(py - ly);
            max_y = max_y.max(py - ly + ch);
        }
    }
    if !min_x.is_finite() || !min_y.is_finite() {
        return None;
    }
    let w = (max_x - min_x).clamp(0.5, REACH / DPI);
    let h = (max_y - min_y).clamp(0.5, REACH / DPI);
    let (loc_x, loc_y) = (min_x + w / 2., min_y + h / 2.);
    let (cx, cy) = (w / 2., h / 2.);
    let xml = format!(
        "<PageContents><Shapes><Shape ID='1' Type='Group' Master=\"{escaped_id}\"><Cell N='Width' V='{w}'/><Cell N='Height' V='{h}'/><Cell N='LocPinX' V='{loc_x}'/><Cell N='LocPinY' V='{loc_y}'/><Cell N='PinX' V='{cx}'/><Cell N='PinY' V='{cy}'/></Shape></Shapes></PageContents>"
    );
    Some((w, h, xml))
}
