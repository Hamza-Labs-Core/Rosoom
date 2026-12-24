// SPDX-License-Identifier: MPL-2.0
//! Visio drawings (`.vsdx`), to look at. A shape takes what it does not say
//! itself from its master, and what the master does not say from the style
//! sheets. Its outline is drawn from the rows of its geometry sections.
//!
//! Visio measures in inches from the bottom left corner of the page, and turns
//! counterclockwise. What cannot be shown is left out and named in
//! [`Document::unshown`]; it never stops the rest.
use super::office::{Package, Unread};
use super::*;
use crate::embedded::{Budget, Content};
use std::{
    collections::{BTreeMap, HashSet},
    rc::Rc,
    sync::Arc,
};

mod outline;
mod sheet;
use outline::{Outline, P};
use sheet::{Book, Names, Sheet};

/// Shapes inside groups inside groups.
const DEPTH: usize = 32;
/// Shapes of all pages, those of a master counted each time it is used.
const SHAPES: usize = 20_000;
/// Values read for them. This bounds the time a small file can take.
const WORK: usize = 3_000_000;
const ITEMS: usize = 9_000;
const NAMED: usize = 512;
const REACH: f64 = 100_000.;
const DPI: f64 = 96.;
/// The largest page or master, and the largest picture.
const TEXT_BYTES: usize = 32 * 1024 * 1024;
const PICTURE_BYTES: usize = 16 * 1024 * 1024;

/// An affine map: `x' = a x + c y + e`, `y' = b x + d y + f`.
#[derive(Clone, Copy, Debug)]
struct Map {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}
impl Map {
    fn at(self, (x, y): P) -> P {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }
    /// First `inner`, then this one.
    fn after(self, inner: Map) -> Map {
        let (e, f) = self.at((inner.e, inner.f));
        Map {
            a: self.a * inner.a + self.c * inner.b,
            b: self.b * inner.a + self.d * inner.b,
            c: self.a * inner.c + self.c * inner.d,
            d: self.b * inner.c + self.d * inner.d,
            e,
            f,
        }
    }
    /// Mirror about a point of the shape, turn about it, and put it on `pin`.
    fn placed(pin: P, about: P, angle: f64, (across, down): (bool, bool)) -> Map {
        let (sin, cos) = angle.sin_cos();
        let sign = |on: bool| if on { -1. } else { 1. };
        let (a, b) = (cos * sign(across), sin * sign(across));
        let (c, d) = (-sin * sign(down), cos * sign(down));
        Map {
            a,
            b,
            c,
            d,
            e: pin.0 - a * about.0 - c * about.1,
            f: pin.1 - b * about.0 - d * about.1,
        }
    }
    fn is_usable(self) -> bool {
        [self.a, self.b, self.c, self.d, self.e, self.f]
            .iter()
            .all(|v| v.is_finite())
    }
}

struct PageInfo<'a> {
    name: String,
    /// Its part, when the package has it.
    part: Option<&'a str>,
    rels: &'a HashMap<String, String>,
    width: f64,
    height: f64,
    /// Page inches for one inch of the drawing.
    scale: f64,
    id: String,
    background: bool,
    behind: Option<String>,
    hidden: HashSet<u32>,
}
impl<'a> PageInfo<'a> {
    /// A page that nothing is said about: a letter page.
    fn plain(name: &str, part: Option<&'a str>, rels: &'a HashMap<String, String>) -> Self {
        Self {
            name: name.into(),
            part,
            rels,
            width: 816.,
            height: 1056.,
            scale: 1.,
            id: String::new(),
            background: false,
            behind: None,
            hidden: HashSet::new(),
        }
    }
}

/// What a group gives to the shapes in it.
struct Holder<'a> {
    map: Map,
    size: P,
    ids: Vec<&'a str>,
}

/// The pixels of a picture.
#[derive(Clone)]
struct Photo {
    width: u32,
    height: u32,
    rgba: Arc<[u8]>,
}

/// What is known and counted for all pages of a file.
#[derive(Default)]
struct State {
    unshown: Vec<Unshown>,
    pictures: Budget,
    decoded: HashMap<String, Option<Photo>>,
    shapes: usize,
    work: usize,
    /// Points and letters kept for all pages.
    cost: usize,
    /// It was said that a part of this page is missing.
    full: bool,
    page: usize,
    items: Vec<Item>,
}
impl State {
    fn name(&mut self, part: Part, name: &str) {
        if self.unshown.len() < NAMED || part == Part::Rest {
            self.unshown.push(Unshown {
                page: self.page,
                part,
                name: name.chars().take(64).collect(),
            });
        }
    }
}

/// Draws the shapes of one part.
struct Reader<'r, 'a, 'b> {
    book: &'a Book<'a, 'b>,
    state: &'r mut State,
    /// The bytes of a picture.
    photo: &'r dyn Fn(&str) -> Option<Vec<u8>>,
    /// A few parts of a file and not a package: a shape without an outline is
    /// drawn as what its name says.
    loose: bool,
    scale: f64,
    hidden: &'r HashSet<u32>,
}

/// The one page of a `PageContents` part that is not in a package.
pub(super) fn part(d: &mut Document, root: Node, name: &str) -> Result<()> {
    let none = HashMap::new();
    let info = PageInfo::plain(name, None, &none);
    let mut state = State::default();
    let mut reader = Reader {
        book: &Book::default(),
        state: &mut state,
        photo: &|_| None,
        loose: true,
        scale: DPI,
        hidden: &info.hidden,
    };
    reader.page(root, &info, info.height);
    let mut page = Page::new(name, info.width as f32, info.height as f32);
    page.items = state.items;
    d.unshown.append(&mut state.unshown);
    push_page(d, page)
}

pub(super) fn load(d: &mut Document, files: &Package) -> Result<()> {
    // All parts but the pages and the pictures, which are read one at a time.
    // A damaged one is only missing.
    let wanted = |name: &&str| {
        let part = name.strip_prefix("visio/").unwrap_or("");
        part == "document.xml"
            || part == "pages/pages.xml"
            || part.starts_with("masters/") && part.ends_with(".xml")
            || part.ends_with(".rels")
    };
    let texts: BTreeMap<&str, String> = files
        .names()
        .filter(wanted)
        .filter_map(|name| Some((name, text(files, name).ok()?)))
        .collect();
    let docs: BTreeMap<&str, Xml> = texts
        .iter()
        .filter_map(|(name, text)| Some((*name, parse_large(text).ok()?)))
        .collect();
    let mut sorted: Vec<&str> = files.names().filter(|name| is_page(name)).collect();
    sorted.sort_by_key(|name| (name.len(), *name));
    let links: HashMap<String, HashMap<String, String>> = docs
        .iter()
        .filter_map(|(name, doc)| {
            let (folder, file) = name.rsplit_once("/_rels/")?;
            let of = format!("{folder}/{}", file.strip_suffix(".rels")?);
            Some((of, relations(folder, doc.root_element())))
        })
        .collect();
    let none = HashMap::new();
    let rels = |part: &str| links.get(part).unwrap_or(&none);
    let book = Book::read(&docs, &links, &none);

    let mut pages = vec![];
    if let Some(list) = docs.get("visio/pages/pages.xml") {
        let targets = rels("visio/pages/pages.xml");
        let listed = list.descendants().filter(|n| tag(*n) == "Page");
        for (at, page) in listed.enumerate() {
            // A file that does not link its pages has them in order.
            let part = page
                .children()
                .find(|n| tag(*n) == "Rel")
                .and_then(|n| field(n, "id"))
                .and_then(|id| targets.get(id))
                .map(String::as_str)
                .or_else(|| sorted.get(at).copied().filter(|_| targets.is_empty()));
            pages.push(page_info(page, part, part.map_or(&none, rels)));
        }
    }
    if pages.is_empty() {
        for part in sorted {
            pages.push(PageInfo::plain(part, Some(part), rels(part)));
        }
    }
    let loose = !docs.contains_key("visio/document.xml");
    draw(d, &book, files, &pages, loose)
}

/// A part that is written as text.
fn text(files: &Package, name: &str) -> Result<String, Unread> {
    let bytes = files.read(name, TEXT_BYTES)?;
    // One letter that is not right does not stop the others.
    Ok(String::from_utf8(bytes)
        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
}

pub(super) fn is_page(name: &str) -> bool {
    name.strip_prefix("visio/pages/page")
        .and_then(|rest| rest.strip_suffix(".xml"))
        .is_some_and(|rest| rest != "s" && !rest.contains('/'))
}

fn parse_large(text: &str) -> Result<Xml<'_>> {
    // Every value of a drawing is a node of its own. The part is bounded.
    parse_nodes(text, 1_200_000, 4 * DEPTH)
}

/// The parts that a part links to, by the id of the link.
fn relations(folder: &str, root: Node) -> HashMap<String, String> {
    let inside =
        |n: &Node| tag(*n) == "Relationship" && field(*n, "TargetMode") != Some("External");
    root.children()
        .filter(inside)
        .filter_map(|n| {
            let target = field(n, "Target")?;
            let mut path: Vec<&str> = match target.strip_prefix('/') {
                Some(_) => vec![],
                None => folder.split('/').collect(),
            };
            for step in target.split('/') {
                match step {
                    "" | "." => {}
                    ".." => {
                        path.pop();
                    }
                    _ => path.push(step),
                }
            }
            Some((field(n, "Id")?.to_owned(), path.join("/")))
        })
        .collect()
}

fn page_info<'a>(
    page: Node,
    part: Option<&'a str>,
    rels: &'a HashMap<String, String>,
) -> PageInfo<'a> {
    let sheet = page.children().find(|n| tag(*n) == "PageSheet");
    let cell = |key: &str| {
        sheet?
            .children()
            .find(|n| field(*n, "N") == Some(key))
            .and_then(|n| sheet::number(field(n, "V")?))
    };
    let mut scale = match (cell("PageScale"), cell("DrawingScale")) {
        (Some(page), Some(drawing)) if page > 0. && drawing > 0. => page / drawing,
        _ => 1.,
    };
    let fits = |v: f64| (1. ..=REACH).contains(&v);
    let mut size = |key, inches: f64| {
        let v = cell(key).unwrap_or(inches) * DPI;
        if !fits(v * scale) {
            scale = 1.;
        }
        if fits(v) { v } else { inches * DPI }
    };
    let (width, height) = (size("PageWidth", 8.5), size("PageHeight", 11.));
    let hidden = sheet
        .into_iter()
        .flat_map(|n| n.children())
        .filter(|n| field(*n, "N") == Some("Layer"))
        .flat_map(|n| n.children())
        .filter(|row| {
            row.children()
                .any(|c| field(c, "N") == Some("Visible") && field(c, "V") == Some("0"))
        })
        .filter_map(|row| field(row, "IX")?.parse().ok())
        .collect();
    PageInfo {
        name: field(page, "Name")
            .or_else(|| field(page, "NameU"))
            .unwrap_or("Page")
            .to_owned(),
        part,
        rels,
        width: width * scale,
        height: height * scale,
        scale,
        id: field(page, "ID").unwrap_or_default().to_owned(),
        background: matches!(field(page, "Background"), Some("1" | "true")),
        behind: field(page, "BackPage").map(str::to_owned),
        hidden,
    }
}

fn draw(
    d: &mut Document,
    book: &Book,
    files: &Package,
    pages: &[PageInfo],
    loose: bool,
) -> Result<()> {
    let by_id: HashMap<&str, usize> = (0..pages.len())
        .rev()
        .filter(|at| !pages[*at].id.is_empty())
        .map(|at| (pages[at].id.as_str(), at))
        .collect();
    let behind = |page: &PageInfo| by_id.get(page.behind.as_deref()?).copied();
    // A background is seen behind its pages. One that no page has is a page.
    let used: HashSet<usize> = pages
        .iter()
        .filter(|page| !page.background)
        .filter_map(behind)
        .filter(|at| pages[*at].background)
        .collect();
    let photo = |part: &str| files.read(part, PICTURE_BYTES).ok();
    let mut state = State::default();
    // Backgrounds are needed again and again.
    let mut kept: HashMap<usize, Result<Rc<String>, Unread>> = HashMap::new();
    let mut count = 0;
    for at in (0..pages.len()).filter(|at| !used.contains(at)) {
        let page = &pages[at];
        if count == 64 {
            state.name(Part::Page, &page.name);
            continue;
        }
        state.page = count;
        state.full = false;
        count += 1;
        let mut layers = vec![at];
        while let Some(next) = behind(&pages[layers[layers.len() - 1]])
            .filter(|next| layers.len() < 8 && !layers.contains(next))
        {
            layers.push(next);
        }
        for layer in layers.into_iter().rev() {
            let info = &pages[layer];
            let read = || match info.part {
                Some(part) => text(files, part).map(Rc::new),
                None => Err(Unread::Damaged),
            };
            let source = if used.contains(&layer) {
                kept.entry(layer).or_insert_with(read).clone()
            } else {
                read()
            };
            let missing = match &source {
                Ok(source) => match parse_large(source) {
                    Ok(doc) if tag(doc.root_element()) == "PageContents" => {
                        let mut reader = Reader {
                            book,
                            state: &mut state,
                            photo: &photo,
                            loose,
                            scale: DPI,
                            hidden: &info.hidden,
                        };
                        reader.page(doc.root_element(), info, page.height);
                        continue;
                    }
                    _ => Part::Page,
                },
                Err(Unread::Large { together }) => Part::Large {
                    together: *together,
                },
                Err(Unread::Damaged) => Part::Page,
            };
            state.name(missing, &info.name);
        }
        let mut out = Page::new(&page.name, page.width as f32, page.height as f32);
        out.items = std::mem::take(&mut state.items);
        push_page(d, out)?;
    }
    d.unshown.append(&mut state.unshown);
    Ok(())
}

impl<'a, 'b> Reader<'_, 'a, 'b> {
    /// Draw a page on one that is `height` high. Both have the same bottom.
    fn page(&mut self, root: Node<'a, 'b>, page: &PageInfo<'a>, height: f64) {
        self.scale = DPI * page.scale;
        let holder = Holder {
            map: Map {
                a: self.scale,
                b: 0.,
                c: 0.,
                d: -self.scale,
                e: 0.,
                f: height,
            },
            size: (page.width / self.scale, page.height / self.scale),
            ids: vec![],
        };
        for shape in sheet::shapes(root) {
            self.shape(shape, page.rels, false, &holder, 0);
        }
    }

    /// Whether there is room for more. The first time there is not, say so.
    fn has_room(&mut self) -> bool {
        let room =
            self.state.shapes < SHAPES && self.state.work < WORK && self.state.items.len() < ITEMS;
        if !room {
            self.say_full();
        }
        room
    }
    fn say_full(&mut self) {
        if !self.state.full {
            self.state.full = true;
            self.state.name(Part::Rest, "");
        }
    }

    fn shape(
        &mut self,
        node: Node<'a, 'b>,
        rels: &'a HashMap<String, String>,
        taken: bool,
        holder: &Holder<'a>,
        depth: usize,
    ) {
        if !self.has_room() {
            return;
        }
        self.state.shapes += 1;
        let sheet = self.book.sheet(node, rels, taken, &mut self.state.work);
        if sheet.kind == Some("Guide") || self.is_hidden(&sheet) {
            return;
        }
        if depth >= DEPTH {
            self.state.name(Part::Shape, sheet.name);
            return;
        }
        if sheet.lost_master {
            self.state.name(Part::Master, sheet.name);
        }
        let outer = Names {
            size: (None, None),
            holder: Some((holder.size, holder.ids.as_slice())),
        };
        let width = sheet.length("Width", &outer);
        let outer = Names {
            size: (width, None),
            ..outer
        };
        let height = sheet.length("Height", &outer);
        let (w, h) = (width.unwrap_or(1.), height.unwrap_or(0.5));
        let names = Names {
            size: (Some(w), Some(h)),
            ..outer
        };
        let get = |key: &str, default: f64| sheet.length(key, &names).unwrap_or(default);
        let map = holder.map.after(Map::placed(
            (get("PinX", 1.), get("PinY", 1.)),
            (get("LocPinX", w / 2.), get("LocPinY", h / 2.)),
            get("Angle", 0.),
            (sheet.is_on("FlipX"), sheet.is_on("FlipY")),
        ));
        let start = self.state.items.len();
        let group = sheet.kind == Some("Group");
        let own = if group {
            self.book.group_mode(&sheet)
        } else {
            1.
        };
        let mut good = map.is_usable() && w.abs() <= REACH && h.abs() <= REACH;
        if good && own == 1. {
            good = self.own(&sheet, &names, holder, map, (w, h), group);
        }
        if !good {
            self.state.items.truncate(start);
            self.state.name(Part::Shape, sheet.name);
            return;
        }
        self.charge(start);
        let inside = Holder {
            map,
            size: (w, h),
            ids: sheet.ids.clone(),
        };
        for (child, rels, taken) in self.book.children(&sheet) {
            self.shape(child, rels, taken, &inside, depth + 1);
        }
        if own == 2. {
            let start = self.state.items.len();
            if !self.own(&sheet, &names, holder, map, (w, h), group) {
                self.state.items.truncate(start);
                self.state.name(Part::Shape, sheet.name);
            }
            self.charge(start);
        }
    }

    fn charge(&mut self, start: usize) {
        let cost = scene_cost(&self.state.items[start..]);
        if self.state.cost + cost > SCENE_LIMIT {
            self.state.items.truncate(start);
            self.say_full();
        } else {
            self.state.cost += cost;
        }
    }

    /// On layers, and all of them are hidden.
    fn is_hidden(&self, sheet: &Sheet) -> bool {
        let on = sheet.cells.get("LayerMember").map_or("", |cell| cell.v);
        let mut on = on
            .split(';')
            .filter_map(|n| n.trim().parse().ok())
            .peekable();
        !self.hidden.is_empty() && on.peek().is_some() && on.all(|n| self.hidden.contains(&n))
    }

    /// Draw the shape itself. False when it lies out of reach.
    fn own(
        &mut self,
        sheet: &Sheet<'a, 'b>,
        names: &Names,
        holder: &Holder,
        map: Map,
        size: P,
        group: bool,
    ) -> bool {
        let line = sheet.cells.contains_key("BeginX");
        let picture = sheet.foreign;
        let stroke = self.book.stroke(sheet);
        let fill = self.book.fill(sheet);
        let mut outlines = vec![];
        for section in sheet.geometry() {
            let outline = Outline::read(section, size, names);
            for row in &outline.unknown {
                self.state.name(Part::Outline((*row).into()), sheet.name);
            }
            if !outline.hidden {
                outlines.push(outline);
            }
        }
        // Rows that nobody can read, or an outline in a master that is missing.
        let lost = outlines.iter().any(|o| !o.unknown.is_empty())
            && outlines
                .iter()
                .all(|o| o.runs.is_empty() && o.endless.is_empty())
            || sheet.lost_master && !sheet.has_geometry();
        let start = self.state.items.len();
        let drawn = if lost && !line && !group && picture.is_none() {
            self.by_name(sheet, map, size, fill)
        } else if sheet.has_geometry() && !lost {
            self.outlines(&outlines, map, fill, stroke, line, picture.is_some())
        } else if line {
            self.straight(sheet, names, holder.map, stroke)
        } else if self.loose && !group && picture.is_none() {
            self.by_name(sheet, map, size, fill)
        } else {
            Some(None)
        };
        let Some(border) = drawn else { return false };
        if let Some((data, rels)) = picture {
            self.picture(sheet, names, data, rels, map, size);
        }
        self.state.items.extend(border);
        if !sheet.is_on("HideText") {
            let behind = (line && self.book.text_covers(sheet)).then_some(start);
            self.text(sheet, names, map, size, behind);
        }
        true
    }

    /// Paint the outlines of a shape: what they enclose together, with holes
    /// where two overlap, and then their lines. The lines come back when a
    /// picture goes under them.
    fn outlines(
        &mut self,
        outlines: &[Outline],
        map: Map,
        fill: Option<Fill>,
        stroke: Option<Stroke>,
        line: bool,
        picture: bool,
    ) -> Option<Option<Item>> {
        let reaches = outlines
            .iter()
            .flat_map(|o| o.points())
            .all(|p| in_reach(map.at(p)));
        if !reaches {
            return None;
        }
        // An open line with ends is drawn on its own.
        let ends = line
            || stroke
                .as_ref()
                .is_some_and(|s| s.start_arrow || s.end_arrow);
        let path = |fill: bool| {
            let mut path = PathBuilder::new();
            for o in outlines {
                if !(if fill { o.filled } else { o.lined }) {
                    continue;
                }
                for run in &o.runs {
                    // Visio fills only what is closed.
                    if run.closed || !fill && !ends {
                        run.trace(&mut path, |p| to_page(map, p));
                    }
                }
            }
            path.finish()
        };
        let shape = |path, fill, stroke| {
            Item::Shape(Shape {
                role: PresetPathFill::Normal,
                rule: FillRule::EvenOdd,
                path,
                fill,
                stroke,
            })
        };
        let inside = fill.is_some().then(|| path(true)).flatten();
        let lines = stroke.is_some().then(|| path(false)).flatten();
        let mut border = None;
        let plain = stroke.clone().map(|mut s| {
            (s.start_arrow, s.end_arrow) = (false, false);
            s
        });
        match (inside, lines) {
            (Some(a), Some(b)) if a == b && !picture => {
                self.state.items.push(shape(a, fill, plain));
            }
            (inside, lines) => {
                self.state
                    .items
                    .extend(inside.map(|path| shape(path, fill, None)));
                border = lines.map(|path| shape(path, None, plain));
                if !picture {
                    self.state.items.extend(border.take());
                }
            }
        }
        let Some(stroke) = stroke else {
            return Some(border);
        };
        for outline in outlines.iter().filter(|o| o.lined) {
            for run in outline.runs.iter().filter(|run| ends && !run.closed) {
                let points: Vec<_> = run.flat().map(|p| to_page(map, p)).collect();
                if points.len() > 1 {
                    self.state.items.push(Item::Connector {
                        points,
                        stroke: stroke.clone(),
                    });
                }
            }
            // A line without end goes from one side of the page to the other.
            for (from, to) in &outline.endless {
                let across = across_page(map.at(*from), map.at(*to));
                self.state
                    .items
                    .extend(across.map(|(from, to)| Item::Connector {
                        points: vec![from, to],
                        stroke: Stroke {
                            start_arrow: false,
                            end_arrow: false,
                            ..stroke.clone()
                        },
                    }));
            }
        }
        Some(border)
    }

    /// A line that has no outline goes straight from its begin to its end.
    fn straight(
        &mut self,
        sheet: &Sheet,
        names: &Names,
        map: Map,
        stroke: Option<Stroke>,
    ) -> Option<Option<Item>> {
        let point = |x, y| {
            let get = |key| sheet.length(key, names).unwrap_or(0.);
            map.at((get(x), get(y)))
        };
        let (from, to) = (point("BeginX", "BeginY"), point("EndX", "EndY"));
        if !in_reach(from) || !in_reach(to) {
            return None;
        }
        if let Some(stroke) = stroke {
            self.state.items.push(Item::Connector {
                points: vec![single(from), single(to)],
                stroke,
            });
        }
        Some(None)
    }

    fn by_name(
        &mut self,
        sheet: &Sheet,
        map: Map,
        (w, h): P,
        fill: Option<Fill>,
    ) -> Option<Option<Item>> {
        let name = sheet.universal_name().to_ascii_lowercase();
        let kind = if name.contains("decision") {
            "diamond"
        } else if name.contains("ellipse") {
            "ellipse"
        } else {
            "rect"
        };
        let (transform, b) = self.frame(map, (0., 0.), (w, h), false)?;
        // Nothing to draw when it has no size.
        let own = sheet.cells.contains_key("FillForegnd");
        for mut shape in preset(kind, b, &[]).unwrap_or_default() {
            if own && shape.fill.is_some() {
                shape.fill = fill.clone();
            }
            shape.path = shape.path.transform(transform)?;
            self.state.items.push(Item::Shape(shape));
        }
        Some(None)
    }

    /// A box of the shape, given by its bottom left corner and its size in
    /// inches: where the page has it, and what turns it there. Writing is never
    /// mirrored, a picture is.
    fn frame(&self, map: Map, (x, y): P, (w, h): P, writing: bool) -> Option<(Transform, Box2)> {
        let k = self.scale;
        let (wide, high) = (w * k, h * k);
        let mut map = map.after(Map {
            a: 1. / k,
            b: 0.,
            c: 0.,
            d: -1. / k,
            e: x,
            f: y + h,
        });
        // Now both sides count downward, so this is a mirror.
        if writing && map.a * map.d < map.b * map.c {
            map = map.after(Map {
                a: -1.,
                b: 0.,
                c: 0.,
                d: 1.,
                e: wide,
                f: 0.,
            });
        }
        let corners = [(0., 0.), (wide, 0.), (0., high), (wide, high)];
        if !corners.iter().all(|p| in_reach(map.at(*p))) {
            return None;
        }
        let size = |x: f64, y: f64| Box2::new(x as f32, y as f32, wide as f32, high as f32);
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        Some(
            if near(map.a, 1.) && near(map.b, 0.) && near(map.c, 0.) && near(map.d, 1.) {
                (Transform::identity(), size(map.e, map.f))
            } else {
                let [a, b, c, d, e, f] = [map.a, map.b, map.c, map.d, map.e, map.f];
                (
                    Transform::from_row(a as f32, b as f32, c as f32, d as f32, e as f32, f as f32),
                    size(0., 0.),
                )
            },
        )
    }

    fn put(&mut self, transform: Transform, clip: Option<Path>, item: Item) {
        self.state
            .items
            .push(if transform.is_identity() && clip.is_none() {
                item
            } else {
                Item::Group {
                    opacity: 1.,
                    transform,
                    clip,
                    items: vec![item],
                }
            });
    }

    fn picture(
        &mut self,
        sheet: &Sheet,
        names: &Names,
        data: Node,
        rels: &HashMap<String, String>,
        map: Map,
        (w, h): P,
    ) {
        let part = data
            .children()
            .find(|n| tag(*n) == "Rel")
            .and_then(|n| rels.get(field(n, "id")?));
        let ending = part
            .and_then(|part| part.rsplit_once('.'))
            .map(|(_, ending)| ending.to_ascii_lowercase())
            .unwrap_or_default();
        let kind = field(data, "ForeignType").unwrap_or("Bitmap");
        let content = match kind {
            "Object" | "Ink" => None,
            _ => part.and_then(|part| self.decode(part, &ending)),
        };
        if content.is_none() {
            let what = match kind {
                "Object" => Part::Object,
                "Ink" => Part::Ink,
                "EnhMetaFile" => Part::Picture("EMF".into()),
                "MetaFile" => Part::Picture("WMF".into()),
                _ => Part::Picture(ending.chars().take(8).collect::<String>().to_uppercase()),
            };
            self.state.name(what, sheet.name);
        }
        if w <= 0. || h <= 0. {
            return;
        }
        let get = |key: &str, default: f64| sheet.length(key, names).unwrap_or(default);
        let at = (get("ImgOffsetX", 0.), get("ImgOffsetY", 0.));
        let size = (get("ImgWidth", w), get("ImgHeight", h));
        let whole = content.is_none() || size.0 <= 0. || size.1 <= 0.;
        let (at, size) = if whole {
            ((0., 0.), (w, h))
        } else {
            (at, size)
        };
        let Some((transform, b)) = self.frame(map, at, size, false) else {
            return;
        };
        let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
        let cut = !(near(at.0, 0.) && near(at.1, 0.) && near(size.0, w) && near(size.1, h));
        // The shape is a window to a picture that is moved or larger.
        let clip = cut
            .then(|| {
                let k = self.scale;
                let (x, y) = (-at.0 * k, (at.1 + size.1 - h) * k);
                rect(Box2::new(
                    b.x + x as f32,
                    b.y + y as f32,
                    (w * k) as f32,
                    (h * k) as f32,
                ))
            })
            .flatten();
        let item = match content {
            Some(Photo {
                width,
                height,
                rgba,
            }) => rect(b).map(|path| {
                Item::Shape(Shape {
                    role: PresetPathFill::Normal,
                    rule: FillRule::Winding,
                    path,
                    fill: Some(Fill::Image {
                        width,
                        height,
                        rgba,
                        repeat: false,
                    }),
                    stroke: None,
                })
            }),
            _ => Some(Item::Placeholder {
                bounds: b,
                reference: String::new(),
            }),
        };
        if let Some(item) = item {
            self.put(transform, clip, item);
        }
    }

    fn decode(&mut self, part: &str, ending: &str) -> Option<Photo> {
        if let Some(known) = self.state.decoded.get(part) {
            return known.clone();
        }
        let mime = match ending {
            "png" => "data:image/png",
            "jpg" | "jpeg" => "data:image/jpeg",
            "gif" => "data:image/gif",
            "bmp" | "dib" => "data:image/bmp",
            _ => return None,
        };
        let content = (self.photo)(part).and_then(|bytes| {
            match self.state.pictures.raster(mime, bytes).ok()? {
                Content::Raster {
                    width,
                    height,
                    rgba,
                    ..
                } => Some(Photo {
                    width,
                    height,
                    rgba,
                }),
                _ => None,
            }
        });
        self.state.decoded.insert(part.into(), content.clone());
        content
    }

    /// `line` is where the items of a line begin whose text hides a part of it.
    fn text(
        &mut self,
        sheet: &Sheet<'a, 'b>,
        names: &Names,
        map: Map,
        (w, h): P,
        line: Option<usize>,
    ) {
        let Some(node) = sheet.text else { return };
        let content = office::text(node).replace(['\u{2028}', '\u{2029}'], "\n");
        let content = content.trim_end_matches(['\n', '\r']);
        if content.trim().is_empty() {
            return;
        }
        let get = |key: &str, default: f64| sheet.length(key, names).unwrap_or(default);
        let (tw, th) = (get("TxtWidth", w).max(0.), get("TxtHeight", h).max(0.));
        let map = map.after(Map::placed(
            (get("TxtPinX", w / 2.), get("TxtPinY", h / 2.)),
            (get("TxtLocPinX", tw / 2.), get("TxtLocPinY", th / 2.)),
            get("TxtAngle", 0.),
            (false, false),
        ));
        let mut label = self.book.label(sheet, node);
        // A line has no height, and its text is around it.
        let least = f64::from(label.size) * 1.3 / self.scale;
        let (wide, high) = (tw.max(1. / self.scale), th.max(least));
        label.no_wrap = tw <= least;
        let at = ((tw - wide) / 2., (th - high) / 2.);
        let Some((transform, bounds)) = self.frame(map, at, (wide, high), true) else {
            return;
        };
        if high > th {
            label.insets = [0.; 4];
        }
        label.bounds = bounds;
        label.text = content[..content.floor_char_boundary(4096)].to_owned();
        if let Some(line) = line {
            let b = crate::edit::letters(&label, false);
            let mut corners = [
                (b.x, b.y),
                (b.x + b.w, b.y),
                (b.x, b.y + b.h),
                (b.x + b.w, b.y + b.h),
            ]
            .map(|(x, y)| usvg::tiny_skia_path::Point::from_xy(x, y));
            transform.map_points(&mut corners);
            let xs = corners.map(|p| p.x);
            let ys = corners.map(|p| p.y);
            let least = |v: &[f32; 4]| v.iter().copied().fold(f32::INFINITY, f32::min) - 1.;
            let most = |v: &[f32; 4]| v.iter().copied().fold(f32::NEG_INFINITY, f32::max) + 1.;
            let (x, y) = (least(&xs), least(&ys));
            let room = Box2::new(x, y, most(&xs) - x, most(&ys) - y);
            for item in &mut self.state.items[line..] {
                if let Item::Connector { stroke, .. } = item {
                    stroke.gaps.push(room);
                }
            }
        }
        self.put(transform, None, Item::Text(label));
    }
}

fn rect(b: Box2) -> Option<Path> {
    let rect = usvg::tiny_skia_path::Rect::from_xywh(b.x, b.y, b.w, b.h)?;
    Some(PathBuilder::from_rect(rect))
}
fn in_reach((x, y): P) -> bool {
    x.abs() <= REACH && y.abs() <= REACH
}
fn single((x, y): P) -> (f32, f32) {
    (x as f32, y as f32)
}
fn to_page(map: Map, p: P) -> (f32, f32) {
    single(map.at(p))
}
/// The part of an endless line that can be on a page.
fn across_page(from: P, to: P) -> Option<((f32, f32), (f32, f32))> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let long = dx.hypot(dy);
    if !(long > 1e-9 && long.is_finite() && in_reach(from)) {
        return None;
    }
    let far = REACH / 4. / long;
    let at = |t: f64| single((from.0 + dx * t, from.1 + dy * t));
    Some((at(-far), at(far)))
}
