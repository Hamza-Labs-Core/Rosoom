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
    cell::OnceCell,
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

#[cfg(test)]
mod budget;
mod connectors;
pub(crate) use connectors::spline_points;
mod copy;
mod metadata;
pub(crate) mod stencil;
mod writer;
pub use metadata::{VisioLayer, VisioPage, VisioShape};
pub use stencil::{
    MAX_STENCIL_MASTERS, VisioMaster, VisioStencil, read_visio_stencil, visio_has_macros,
};
mod outline;
mod shade;
mod sheet;
mod theme;
use outline::{Outline, P};
use shade::{Cast, Shadow};
use sheet::{Book, Kept, Links, Masters, Names, Sheet, Styles};
use theme::{Scope, Themes};

/// Shapes inside groups inside groups.
const DEPTH: usize = 32;
/// Shapes of all pages, those of a master counted each time it is used.
const SHAPES: usize = 20_000;
/// Values read for them. This bounds the time a small file can take.
const WORK: usize = 6_000_000;
/// Things to draw on a page.
const ITEMS: usize = 9_000;
/// Points and letters to draw in a file. The rest of the scene is for boxes.
const COST: usize = SCENE_LIMIT - 100_000;
/// Shapes over one of these limits that are still drawn as a box, and the
/// things that a page has together with them.
const BOXES: usize = 2_000;
const TOP: usize = 9_990;
/// What one of them takes of the scene, or a little less.
const BOX_COST: usize = 48;
const NAMED: usize = 512;
/// The most looks of letters, and of lines, in one text. The last one goes on
/// to the end.
const LOOKS: usize = 128;
const REACH: f64 = 100_000.;
const DPI: f64 = 96.;
/// The largest page or master, and the largest picture.
const TEXT_BYTES: usize = 32 * 1024 * 1024;
const PICTURE_BYTES: usize = 16 * 1024 * 1024;
/// Nodes and attributes of the XML: of one page, of the parts that stay in
/// memory for all pages (lists, masters, backgrounds), and of the whole file.
const PAGE_NODES: usize = 3_000_000;
const KEPT_NODES: usize = 4_000_000;
const NODES: usize = 12_000_000;
/// The same for all themes of a file. One has about a thousand.
const THEME_NODES: usize = 200_000;
const THEMES: usize = 64;
/// Visio writes no more than a few for an element.
const ATTRIBUTES: usize = 256;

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
    has_rel: bool,
    rels: &'a HashMap<String, String>,
    width: f64,
    height: f64,
    /// Page inches for one inch of the drawing.
    scale: f64,
    id: String,
    background: bool,
    behind: Option<String>,
    universal: String,
    layers: Vec<VisioLayer>,
    hidden: HashSet<u32>,
    scope: Scope,
    cast: Cast,
}
impl<'a> PageInfo<'a> {
    /// A page that nothing is said about: a letter page.
    fn plain(name: &str, part: Option<&'a str>, rels: &'a HashMap<String, String>) -> Self {
        Self {
            name: name.into(),
            part,
            has_rel: part.is_some(),
            rels,
            width: 816.,
            height: 1056.,
            scale: 1.,
            id: String::new(),
            background: false,
            behind: None,
            universal: String::new(),
            layers: vec![],
            hidden: HashSet::new(),
            scope: Scope::default(),
            cast: Cast::default(),
        }
    }
}

/// What a group gives to the shapes in it.
struct Holder<'a> {
    map: Map,
    size: P,
    ids: Vec<&'a str>,
    scope: Scope,
    /// It has a shadow for all that is in it.
    shaded: bool,
    parent: Option<usize>,
    layer: Option<usize>,
}

/// Where a shape is.
struct Place<'p, 'a> {
    owner: usize,
    names: &'p Names<'p>,
    holder: &'p Holder<'a>,
    map: Map,
    size: P,
}

type Photo = Arc<crate::ScreenPhoto>;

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
    /// Points that outlines were made of.
    points: usize,
    boxes: usize,
    /// It was said that a part of this page is missing.
    full: bool,
    /// It was said that this page lacks colors of a theme.
    plain: bool,
    /// It was said that this page lacks shadows.
    unshaded: bool,
    page: usize,
    items: Vec<Item>,
    records: VisioPage,
    /// Parallel to items, including group shadows inserted before their ink.
    owners: Vec<usize>,
    layer_map: HashMap<u32, usize>,
    destinations: HashMap<String, usize>,
    metadata_bytes: usize,
    default_layer: usize,
    /// How many of them are shadows, and what all shadows of the file took.
    shades: usize,
    shade_cost: usize,
}
impl State {
    /// The things to draw on this page. Its shadows have room of their own.
    fn count(&self) -> usize {
        self.items.len() - self.shades
    }
    fn name(&mut self, part: Part, name: &str) {
        if self.unshown.len() < NAMED || matches!(part, Part::Rest | Part::Shadows) {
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
    book: &'r Book<'a, 'b>,
    state: &'r mut State,
    /// The bytes of a picture.
    photo: &'r dyn Fn(&str) -> Option<Vec<u8>>,
    /// A few parts of a file and not a package: a shape without an outline is
    /// drawn as what its name says.
    loose: bool,
    scale: f64,
    hidden: &'r HashSet<u32>,
    cast: Cast,
}

/// The one page of a `PageContents` part that is not in a package.
pub(super) fn part(d: &mut Document, root: Node, name: &str) -> Result<()> {
    let (masters, styles) = (Masters::new(), Styles::default());
    let (kept, links, none) = (HashMap::new(), Links::new(), HashMap::new());
    let themes = Themes::default();
    let info = PageInfo::plain(name, None, &none);
    let book = Book {
        masters: &masters,
        styles: &styles,
        themes: &themes,
        kept: &kept,
        links: &links,
        none: &none,
    };
    let mut state = State::default();
    let mut reader = Reader {
        book: &book,
        state: &mut state,
        photo: &|_| None,
        loose: true,
        scale: DPI,
        hidden: &info.hidden,
        cast: info.cast,
    };
    reader.state.begin_source(&info, false);
    reader.page(root, &info, info.height);
    let mut page = Page::new(name, info.width as f32, info.height as f32);
    page.diagram_id = Some("visio-0".into());
    state.finish_page(&mut page);
    d.unshown.append(&mut state.unshown);
    push_page(d, page)
}

pub(super) fn load(d: &mut Document, files: &Package) -> Result<()> {
    read(d, files).map(|_| ())
}

/// How many nodes can still be read.
struct Left {
    all: usize,
    kept: usize,
}
impl Left {
    fn page<'t>(&mut self, text: &'t str) -> Result<Xml<'t>, Unread> {
        self.parse(text, PAGE_NODES).map(|(doc, _)| doc)
    }
    /// A part that stays in memory.
    fn keep<'t>(&mut self, text: &'t str) -> Result<Xml<'t>, Unread> {
        let (doc, nodes) = self.parse(text, self.kept)?;
        self.kept -= nodes;
        Ok(doc)
    }
    fn parse<'t>(&mut self, text: &'t str, most: usize) -> Result<(Xml<'t>, usize), Unread> {
        // The part is measured before anything is made of it.
        let weight = weight::weigh(text);
        if weight.crowded > ATTRIBUTES
            || weight.depth > 4 * DEPTH
            || weight.namespaces > weight::NAMESPACES
        {
            return Err(Unread::Damaged);
        }
        let nodes = weight.nodes + weight.attributes;
        if nodes > most {
            return Err(Unread::Large { together: false });
        }
        let left = self.all.checked_sub(nodes);
        self.all = left.ok_or(Unread::Large { together: true })?;
        let options = roxmltree::ParsingOptions {
            nodes_limit: NODES as u32,
            allow_dtd: false,
            ..Default::default()
        };
        let doc = Xml::parse_with_options(text, options).map_err(|_| Unread::Damaged)?;
        Ok((doc, nodes))
    }
}

/// What is known of a file before its pages are read.
struct File<'t, 'p> {
    files: &'t Package<'p>,
    pages: &'t [PageInfo<'t>],
    masters: Masters<'t>,
    styles: Styles<'t>,
    themes: Themes,
    links: &'t Links,
    none: &'t HashMap<String, String>,
    loose: bool,
}

/// The texts of parts that are needed more than once, when they were read.
type Texts<'t> = HashMap<&'t str, OnceCell<String>>;

/// Those parts. Each is read and parsed the first time it is needed.
struct Shelf<'t> {
    texts: &'t Texts<'t>,
    parts: HashMap<&'t str, Result<Kept<'t>, Unread>>,
    /// Those whose masters are here too.
    followed: HashSet<&'t str>,
}
impl<'t> Shelf<'t> {
    fn fetch(&mut self, files: &Package, part: &str, left: &mut Left) {
        let Some((name, room)) = self.texts.get_key_value(part) else {
            return;
        };
        if self.parts.contains_key(name) {
            return;
        }
        let doc = text(files, name).and_then(|text| left.keep(room.get_or_init(|| text)));
        self.parts.insert(name, doc.map(Kept::new));
    }
    /// The masters with these numbers, and those that they name themselves.
    /// Each name counts as work, and those in a part are followed once.
    fn fetch_masters(
        &mut self,
        file: &File,
        mut ids: Vec<String>,
        left: &mut Left,
        work: &mut usize,
    ) {
        while let Some(id) = ids.pop() {
            *work += 1;
            if let Some(part) = file.masters.get(id.as_str()) {
                self.fetch(file.files, part, left);
                ids.extend(self.names(part));
            }
        }
    }
    /// The masters that a part names, the first time that this is asked.
    fn names(&mut self, part: &str) -> Vec<String> {
        match self.parts.get_key_value(part) {
            Some((part, Ok(kept))) if self.followed.insert(part) => kept.masters.clone(),
            _ => vec![],
        }
    }
}

fn read(d: &mut Document, files: &Package) -> Result<(State, Left)> {
    let mut left = Left {
        all: NODES,
        kept: KEPT_NODES,
    };
    // The lists, and what links to what. Pages, masters and pictures are read
    // when they are needed. A damaged part is only missing.
    let wanted = |name: &&str| {
        let part = name.strip_prefix("visio/").unwrap_or("");
        matches!(
            part,
            "document.xml" | "comments.xml" | "pages/pages.xml" | "masters/masters.xml"
        ) || part.ends_with(".rels")
    };
    let texts: BTreeMap<&str, String> = files
        .names()
        .filter(wanted)
        .filter_map(|name| Some((name, text(files, name).ok()?)))
        .collect();
    let docs: BTreeMap<&str, Xml> = texts
        .iter()
        .filter_map(|(name, text)| Some((*name, left.keep(text).ok()?)))
        .collect();
    let mut sorted: Vec<&str> = files.names().filter(|name| is_page(name)).collect();
    sorted.sort_by_key(|name| (name.len(), *name));
    let links: Links = docs
        .iter()
        .filter_map(|(name, doc)| {
            let (folder, file) = name.rsplit_once("/_rels/")?;
            let of = format!("{folder}/{}", file.strip_suffix(".rels")?);
            Some((of, relations(folder, doc.root_element())))
        })
        .collect();
    let none = HashMap::new();
    let rels = |part: &str| links.get(part).unwrap_or(&none);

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
    if pages.is_empty() && files.names().any(|name| name == "visio/document.xml") {
        pages.push(PageInfo::plain("Page-1", None, &none));
    }
    let mut themes = Themes::default();
    let mut room = THEME_NODES;
    let is_theme = |name: &&str| name.starts_with("visio/theme/") && name.ends_with(".xml");
    for name in files.names().filter(is_theme).take(THEMES) {
        // Without it the shapes that need it are plain, and the page says so.
        let Ok(text) = text(files, name) else {
            continue;
        };
        if let Ok((doc, nodes)) = left.parse(&text, room) {
            room -= nodes;
            themes.add(doc.root_element());
        }
    }
    let file = File {
        files,
        pages: &pages,
        masters: sheet::masters(
            docs.get("visio/masters/masters.xml"),
            links.get("visio/masters/masters.xml"),
        ),
        styles: sheet::styles(docs.get("visio/document.xml")),
        themes,
        links: &links,
        none: &none,
        loose: !files.names().any(|name| name == "visio/document.xml"),
    };
    let state = draw(d, &file, &mut left, docs.get("visio/comments.xml"))?;
    if super::office::has_opc_macros(files) {
        d.unshown.push(Unshown {
            page: 0,
            part: Part::Macros,
            name: String::new(),
        });
    }
    Ok((state, left))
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
    // Only the size on paper matters: a drawing of a house is as large as the
    // house. A page without a size, or that nobody could see, is a plain one.
    let fits = |v: &f64| (1. ..=REACH).contains(v);
    let size = |key| cell(key).map(|v| v * DPI * scale).filter(fits);
    let (width, height) = match (size("PageWidth"), size("PageHeight")) {
        (Some(width), Some(height)) => (width, height),
        _ => {
            scale = 1.;
            (816., 1056.)
        }
    };
    let layers = metadata::layers(sheet);
    let hidden = layers
        .iter()
        .filter(|l| !l.visible)
        .filter_map(|l| l.index)
        .collect();
    let said = |key: &str| {
        let mut cells = sheet?.children();
        field(cells.find(|n| field(*n, "N") == Some(key))?, "V")
    };
    PageInfo {
        name: field(page, "Name")
            .or_else(|| field(page, "NameU"))
            .unwrap_or("Page")
            .to_owned(),
        part,
        has_rel: page.children().any(|n| tag(n) == "Rel"),
        rels,
        width,
        height,
        scale,
        id: field(page, "ID").unwrap_or_default().to_owned(),
        background: matches!(field(page, "Background"), Some("1" | "true")),
        behind: field(page, "BackPage").map(str::to_owned),
        universal: field(page, "NameU").unwrap_or_default().into(),
        layers,
        hidden,
        scope: Scope::new(Scope::default(), said),
        cast: Cast::of_page(cell),
    }
}

type Notes = HashMap<String, Vec<(Option<u32>, crate::edit::comments::Message)>>;

fn read_comments(doc: &Xml) -> Notes {
    let authors: HashMap<_, _> = doc
        .descendants()
        .filter(|n| n.has_tag_name("AuthorEntry"))
        .filter_map(|n| {
            Some((
                n.attribute("ID")?,
                n.attribute("Name").or_else(|| n.attribute("Initials"))?,
            ))
        })
        .collect();
    let mut notes = Notes::new();
    // Bound repeated author names independently of the XML input size.
    let mut room = TEXT_BYTES;
    for n in doc
        .descendants()
        .filter(|n| n.has_tag_name("CommentEntry"))
        .take(10000)
    {
        let Some(page) = n.attribute("PageID") else {
            continue;
        };
        let id = n.attribute("AuthorID").unwrap_or_default();
        let author = authors.get(id).copied().unwrap_or(id);
        let date = n.attribute("Date").unwrap_or_default();
        let body: String = n
            .descendants()
            .filter(|c| c.is_text())
            .filter_map(|c| c.text())
            .collect();
        let Some(left) = room.checked_sub(author.len() + date.len() + body.len() + page.len())
        else {
            break;
        };
        room = left;
        notes.entry(page.into()).or_default().push((
            n.attribute("ShapeID").and_then(|s| s.parse().ok()),
            (author.into(), date.into(), body),
        ));
    }
    notes
}

fn draw(d: &mut Document, file: &File, left: &mut Left, comments: Option<&Xml>) -> Result<State> {
    let notes = comments.map(read_comments).unwrap_or_default();
    let mut note_room = TEXT_BYTES;
    let (files, pages) = (file.files, file.pages);
    let by_id: HashMap<&str, usize> = (0..pages.len())
        .rev()
        .filter(|at| !pages[*at].id.is_empty())
        .map(|at| (pages[at].id.as_str(), at))
        .collect();
    let behind = |page: &PageInfo| by_id.get(page.behind.as_deref()?).copied();
    // A background is seen behind its pages. One that no page has is a page.
    let mut used = HashSet::new();
    for page in pages.iter().filter(|p| !p.background) {
        let mut next = behind(page);
        while let Some(index) = next {
            if !pages[index].background || !used.insert(index) {
                break;
            }
            next = behind(&pages[index]);
        }
    }
    let photo = |part: &str| files.read(part, PICTURE_BYTES).ok();
    let mut state = State::default();
    let texts: Texts = files
        .names()
        .filter(|name| name.starts_with("visio/") && name.ends_with(".xml"))
        .map(|name| (name, OnceCell::new()))
        .collect();
    let mut shelf = Shelf {
        texts: &texts,
        parts: HashMap::new(),
        followed: HashSet::new(),
    };
    let visible = (0..pages.len()).filter(|at| !used.contains(at));
    for at in visible.clone().take(64) {
        for key in [&pages[at].name, &pages[at].universal, &pages[at].id] {
            if !key.is_empty() {
                state.destinations.entry(key.clone()).or_insert(at);
            }
        }
    }
    for (count, at) in visible.enumerate() {
        let page = &pages[at];
        if count >= 64 {
            state.name(Part::Page, &page.name);
            continue;
        }
        state.page = count;
        (state.full, state.plain, state.unshaded) = (false, false, false);
        let mut layers = vec![at];
        let mut seen = HashSet::from([at]);
        while let Some(id) = pages[*layers.last().unwrap()].behind.as_deref() {
            let Some(&next) = by_id.get(id) else {
                state.name(Part::Background, id);
                break;
            };
            if !seen.insert(next) || layers.len() >= 64 {
                state.name(Part::Background, id);
                break;
            }
            layers.push(next);
        }
        let mut out = Page::new(&page.name, page.width as f32, page.height as f32);
        state.records.page_id = page.id.parse().ok();
        state.records.background = page.background;
        state.records.scale = page.scale;
        for layer in layers.into_iter().rev() {
            let info = &pages[layer];
            state.begin_source(info, layer != at);
            // Shape numbers are local to the source page, even when the
            // same background is behind several foreground pages.
            if let Some(entries) = notes.get(&info.id) {
                for (id, (author, date, body)) in entries {
                    let Some(left) =
                        note_room.checked_sub(author.len() + date.len() + body.len() + 64)
                    else {
                        state.name(Part::VisioData, &info.name);
                        break;
                    };
                    note_room = left;
                    state.records.note_sources.push(state.default_layer);
                    out.comments
                        .push((*id, (author.clone(), date.clone(), body.clone())));
                }
            }
            if info.part.is_none() && !info.has_rel {
                continue;
            }
            let part = info.part.unwrap_or("");
            // A background is needed again and again, any other page once.
            let source = if used.contains(&layer) {
                shelf.fetch(files, part, left);
                None
            } else {
                Some(text(files, part))
            };
            let own = source.as_ref().map(|source| match source {
                Ok(text) => left.page(text),
                Err(why) => Err(*why),
            });
            let masters = match &own {
                Some(Ok(doc)) => sheet::named_masters(doc.root_element()),
                Some(Err(_)) => vec![],
                None => shelf.names(part),
            };
            shelf.fetch_masters(file, masters, left, &mut state.work);
            let doc = match &own {
                Some(Ok(doc)) => Ok(doc),
                Some(Err(why)) => Err(*why),
                None => match shelf.parts.get(part) {
                    Some(Ok(kept)) => Ok(&kept.doc),
                    Some(Err(why)) => Err(*why),
                    None => Err(Unread::Damaged),
                },
            };
            let missing = match doc {
                Ok(doc) if tag(doc.root_element()) == "PageContents" => {
                    let book = Book {
                        masters: &file.masters,
                        styles: &file.styles,
                        themes: &file.themes,
                        kept: &shelf.parts,
                        links: file.links,
                        none: file.none,
                    };
                    let mut reader = Reader {
                        book: &book,
                        state: &mut state,
                        photo: &photo,
                        loose: file.loose,
                        scale: DPI,
                        hidden: &info.hidden,
                        cast: info.cast,
                    };
                    reader.page(doc.root_element(), info, page.height);
                    continue;
                }
                Ok(_) | Err(Unread::Damaged) => Part::Page,
                Err(Unread::Large { together }) => Part::Large { together },
            };
            state.name(missing, &info.name);
        }

        out.diagram_id = Some(format!("visio-{at}"));
        state.finish_page(&mut out);
        state.shades = 0;
        push_page(d, out)?;
    }
    d.unshown.append(&mut state.unshown);
    Ok(state)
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
            scope: page.scope,
            shaded: false,
            parent: None,
            layer: None,
        };
        for link in root
            .children()
            .filter(|n| n.has_tag_name("Connects"))
            .flat_map(|n| n.children())
            .filter(|n| n.has_tag_name("Connect"))
        {
            let number = |k: &str| link.attribute(k)?.parse::<u32>().ok();
            if let (Some(edge), Some(node), Some(end)) = (
                number("FromSheet"),
                number("ToSheet"),
                link.attribute("FromCell"),
            ) && matches!(end, "BeginX" | "EndX")
            {
                // Connections.X1 names row zero. PinX refers to the whole shape.
                let row = match link.attribute("ToCell") {
                    Some("PinX" | "PinY") => None,
                    cell => cell
                        .and_then(|s| {
                            s.strip_prefix("Connections.X")
                                .or_else(|| s.strip_prefix("Connections.Y"))
                        })
                        .and_then(|s| s.parse::<u32>().ok()?.checked_sub(1))
                        .or_else(|| number("ToPart")?.checked_sub(100)),
                };
                self.state
                    .records
                    .glue
                    .insert((self.state.default_layer, edge, end == "EndX"), (node, row));
            }
        }
        for shape in sheet::shapes(root) {
            self.shape(shape, page.rels, false, &holder, 0);
        }
    }

    /// Whether there is room for more. The first time there is not, say so.
    fn has_room(&mut self) -> bool {
        let state = &self.state;
        let room = state.shapes < SHAPES
            && state.work < WORK
            && state.cost < COST
            && state.count() < ITEMS;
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
            self.boxed(node, holder);
            self.state.owners.resize(self.state.items.len(), usize::MAX);
            return;
        }
        self.state.shapes += 1;
        let mut sheet = self.book.sheet(node, rels, taken, &mut self.state.work);
        sheet.scope = self.book.scope(&sheet, holder.scope);
        let layers = sheet.cells.get("LayerMember").map_or("", |cell| cell.v);
        if sheet.kind == Some("Guide") {
            return;
        }
        if depth >= DEPTH {
            self.state.name(Part::Shape, sheet.name);
            return;
        }
        if sheet.lost_master {
            self.state.name(Part::Master, sheet.name);
        }
        if !self.state.plain && self.book.lacks_color(&sheet, &mut self.state.work) {
            self.state.plain = true;
            self.state.name(Part::Theme, "");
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
        if !map.is_usable() || w.abs() > REACH || h.abs() > REACH {
            self.state.name(Part::Shape, sheet.name);
            return;
        }
        let place = Place {
            owner: self.state.records.shapes.len(),
            names: &names,
            holder,
            map,
            size: (w, h),
        };
        let mode = if sheet.kind == Some("Group") {
            self.book.group_mode(&sheet)
        } else {
            1.
        };
        let start = self.state.items.len();
        let owner = place.owner;
        self.state
            .record(node, &sheet, layers, holder.layer, &place);
        let shadow = self.book.shadow(&sheet, depth == 0, &self.cast);
        let shadow = shadow.filter(|_| !holder.shaded);
        if mode == 1. {
            self.show(node, &sheet, &place);
        }
        self.state.owners.resize(self.state.items.len(), owner);
        // Also when the group itself cannot be shown.
        // A child expanded from a master has an ID in that master, not
        // in this page. It must never claim an unrelated local Shape.
        if taken {
            self.state.records.shapes[owner]
                .data
                .entries
                .push(("visioInherited".into(), "1".into()));
        }
        self.state.records.shapes[owner].parent = holder.parent;
        self.state.records.shapes[owner].group = sheet.kind == Some("Group");
        let inside = Holder {
            parent: Some(owner),
            map,
            size: (w, h),
            ids: sheet.ids.clone(),
            scope: sheet.scope,
            layer: Some(self.state.records.shapes[owner].layer),
            shaded: holder.shaded || shadow.as_ref().is_some_and(|shadow| shadow.alone),
        };
        let children = self.book.children(&sheet, &mut self.state.work);
        for (child, rels, taken) in children {
            self.shape(child, rels, taken, &inside, depth + 1);
        }
        if mode == 2. {
            self.show(node, &sheet, &place);
        }
        self.state.owners.resize(self.state.items.len(), owner);
        if let Some(shadow) = shadow {
            let before = self.state.items.len();
            self.shade(start, &shadow);
            if self.state.items.len() > before {
                self.state.owners.insert(start, owner);
            }
        }
    }

    /// Draw the shape itself, or say why it is not there.
    fn show(&mut self, node: Node<'a, 'b>, sheet: &Sheet<'a, 'b>, place: &Place) {
        let start = self.state.items.len();
        if !self.own(sheet, place) {
            self.state.items.truncate(start);
            self.state.name(Part::Shape, sheet.name);
        } else if !self.charge(start, COST) {
            self.say_full();
            if sheet.kind != Some("Group") {
                self.boxed(node, place.holder);
            }
        }
    }

    /// Count what was drawn, or take it back when it is too much.
    fn charge(&mut self, start: usize, most: usize) -> bool {
        let cost = self.state.cost + scene_cost(&self.state.items[start..]);
        let good = cost <= most;
        if good {
            self.state.cost = cost;
        } else {
            self.state.items.truncate(start);
        }
        good
    }

    /// A plain box, or a straight line, for a shape that there is no room for.
    /// It takes little time: only what the shape says itself is read, not its
    /// master.
    fn boxed(&mut self, node: Node<'a, 'b>, holder: &Holder) {
        if self.state.boxes >= BOXES || self.state.count() >= TOP {
            return;
        }
        self.state.boxes += 1;
        let own: Vec<_> = node.children().take(256).collect();
        let cells: HashMap<&str, &str> = own
            .iter()
            .filter(|n| tag(**n) == "Cell")
            .filter_map(|n| Some((field(*n, "N")?, field(*n, "V")?)))
            .collect();
        let says = |key: &str| cells.get(key).copied().unwrap_or("");
        let get = |key: &str, default: f64| sheet::number(says(key)).unwrap_or(default);
        if field(node, "Type") == Some("Guide") || self.is_hidden(says("LayerMember")) {
            return;
        }
        let start = self.state.items.len();
        if cells.contains_key("BeginX") {
            let from = holder.map.at((get("BeginX", 0.), get("BeginY", 0.)));
            let to = holder.map.at((get("EndX", 0.), get("EndY", 0.)));
            if in_reach(from) && in_reach(to) && says("LinePattern") != "0" {
                self.state.items.push(Item::Connector {
                    points: vec![single(from), single(to)],
                    stroke: Stroke::default(),
                });
            }
        } else {
            let [wide, high] = self.book.size(node);
            let w = get("Width", wide.unwrap_or(1.));
            let h = get("Height", high.unwrap_or(0.5));
            let map = holder.map.after(Map::placed(
                (get("PinX", 1.), get("PinY", 1.)),
                (get("LocPinX", w / 2.), get("LocPinY", h / 2.)),
                get("Angle", 0.),
                (says("FlipX") == "1", says("FlipY") == "1"),
            ));
            if !map.is_usable() {
                return;
            }
            if says("LinePattern") != "0" || says("FillPattern") != "0" {
                let name = field(node, "NameU").or(field(node, "Name"));
                self.by_name(name.unwrap_or(""), map, (w, h), None);
            }
            // A text only when the boxes that can still come have room.
            if !self.charge(start, SCENE_LIMIT) {
                return;
            }
            let start = self.state.items.len();
            let text = own.iter().find(|n| tag(**n) == "Text");
            let text = text.filter(|_| says("HideText") != "1");
            let text = text.map_or(String::new(), |n| written(*n, 256, None).text);
            let place = self.frame(map, (0., 0.), (w, h), true);
            if let Some((transform, bounds)) = place.filter(|_| !text.trim().is_empty()) {
                let label = TextBox {
                    bounds,
                    text: text.trim().to_owned(),
                    ..Default::default()
                };
                self.put(transform, None, Item::Text(label));
            }
            let boxes = (BOXES - self.state.boxes) * BOX_COST;
            self.charge(start, SCENE_LIMIT - boxes);
            return;
        }
        self.charge(start, SCENE_LIMIT);
    }

    /// On layers, and all of them are hidden.
    fn is_hidden(&self, layers: &str) -> bool {
        let mut on = layers
            .split(';')
            .filter_map(|n| n.trim().parse().ok())
            .peekable();
        !self.hidden.is_empty() && on.peek().is_some() && on.all(|n| self.hidden.contains(&n))
    }

    /// Draw the shape itself. False when it lies out of reach.
    fn own(&mut self, sheet: &Sheet<'a, 'b>, place: &Place) -> bool {
        let Place {
            owner,
            names,
            holder,
            map,
            size,
        } = *place;
        let group = sheet.kind == Some("Group");
        let line = sheet.cells.contains_key("BeginX");
        let picture = sheet.foreign;
        let stroke = self.book.stroke(sheet);
        let fill = self.book.fill(sheet).map(|paint| paint.on(map, size));
        let rounding = self.book.rounding(sheet);
        let mut outlines = vec![];
        for section in sheet.geometry() {
            let outline = Outline::read(section, size, names, &mut self.state.points);
            for row in &outline.unknown {
                self.state.name(Part::Outline((*row).into()), sheet.name);
            }
            if outline.cut {
                self.say_full();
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
            || sheet.lost_master && !sheet.has_geometry()
            || outlines.iter().any(|o| o.cut);
        let start = self.state.items.len();
        let drawn = if lost && !line && !group && picture.is_none() {
            self.by_name(sheet.universal_name(), map, size, Some((fill, stroke)))
        } else if sheet.has_geometry() && !lost {
            if line
                && let [outline] = outlines.as_slice()
                && let [run] = outline.runs.as_slice()
                && !run.closed
            {
                self.state.records.shapes[owner].route = run.route(map, rounding > 0.);
            }
            // Round the viewer's ink only after taking the editable controls.
            for outline in &mut outlines {
                outline.round(rounding);
            }
            self.outlines(&outlines, map, fill, stroke, line, picture.is_some())
        } else if line {
            self.straight(sheet, names, holder.map, stroke)
        } else if self.loose && !group && picture.is_none() {
            self.by_name(sheet.universal_name(), map, size, Some((fill, stroke)))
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
            // An open line encloses nothing that a text could lie on.
            let filled = lost
                || outlines
                    .iter()
                    .any(|o| o.filled && o.runs.iter().any(|run| run.closed));
            self.text(sheet, names, map, size, (behind, filled));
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

    /// A box, or what the name of the shape says that it is.
    fn by_name(
        &mut self,
        name: &str,
        map: Map,
        (w, h): P,
        paint: Option<(Option<Fill>, Option<Stroke>)>,
    ) -> Option<Option<Item>> {
        let name = name.to_ascii_lowercase();
        let kind = if name.contains("decision") {
            "diamond"
        } else if name.contains("ellipse") {
            "ellipse"
        } else {
            "rect"
        };
        let (transform, b) = self.frame(map, (0., 0.), (w, h), false)?;
        // Nothing to draw when it has no size.
        for mut shape in preset(kind, b, &[]).unwrap_or_default() {
            if let Some((fill, stroke)) = &paint {
                if shape.fill.is_some() {
                    shape.fill.clone_from(fill);
                }
                if shape.stroke.is_some() {
                    shape.stroke.clone_from(stroke);
                }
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
            Some(photo) => rect(b).map(|path| {
                Item::Shape(Shape {
                    role: PresetPathFill::Normal,
                    rule: FillRule::Winding,
                    path,
                    fill: Some(Fill::Photo(photo)),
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
                Content::Raster { screen, .. } => Some(screen),
                _ => None,
            }
        });
        self.state.decoded.insert(part.into(), content.clone());
        content
    }

    /// `line` is where the items of a line begin whose text hides a part of it.
    /// `filled` says whether the shape encloses anything.
    fn text(
        &mut self,
        sheet: &Sheet<'a, 'b>,
        names: &Names,
        map: Map,
        (w, h): P,
        (line, filled): (Option<usize>, bool),
    ) {
        let Some(node) = sheet.text else { return };
        let mut content = written(node, 4096, Some(sheet));
        // Every row of letters and of lines that it names is looked up.
        self.state.work += content.seen + (content.letters.len() + content.lines.len()) * 16;
        let end = content.text.trim_end_matches(['\n', '\r']).len();
        content.text.truncate(end);
        if content.text.trim().is_empty() {
            return;
        }
        let get = |key: &str, default: f64| sheet.length(key, names).unwrap_or(default);
        let (tw, th) = (get("TxtWidth", w).max(0.), get("TxtHeight", h).max(0.));
        let own = Map::placed(
            (get("TxtPinX", w / 2.), get("TxtPinY", h / 2.)),
            (get("TxtLocPinX", tw / 2.), get("TxtLocPinY", th / 2.)),
            get("TxtAngle", 0.),
            (false, false),
        );
        let (x, y) = own.at((tw / 2., th / 2.));
        let within = |v: f64, size: f64| (size.min(0.)..=size.max(0.)).contains(&v);
        let map = map.after(own);
        let inside = filled && within(x, w) && within(y, h);
        let mut label = self.book.label(sheet, content, inside);
        // A line has no height, and its text is around it.
        let sizes = label.runs.iter().filter_map(|run| run.size);
        let least = f64::from(sizes.fold(label.size, f32::max)) * 1.3 / self.scale;
        let (wide, high) = (tw.max(1. / self.scale), th.max(least));
        label.no_wrap = tw <= least;
        // Grow a short block away from the anchored edge. Local Y points up.
        let y = match label.anchor {
            Anchor::Top => th - high,
            Anchor::Middle => (th - high) / 2.,
            Anchor::Bottom => 0.,
        };
        let at = ((tw - wide) / 2., y);
        let Some((transform, bounds)) = self.frame(map, at, (wide, high), true) else {
            return;
        };
        label.bounds = bounds;
        // Margins that leave no width would leave no line either.
        label.no_wrap |= label.content_box().w <= 0.;
        // Its letters are measured, up to three times.
        self.state.work += label.text.len() * 3;
        label.fit_lines();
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

/// The first bytes of a text.
#[derive(Default)]
struct Written {
    text: String,
    /// From which byte on the letters, and the lines, look as a row of their
    /// section says. Before the first one that is row 0.
    letters: Vec<(usize, u32)>,
    lines: Vec<(usize, u32)>,
    /// How much was looked at for it.
    seen: usize,
}

fn written(node: Node, most: usize, sheet: Option<&Sheet>) -> Written {
    let mut out = String::new();
    let mut seen = 0;
    let (mut letters, mut lines) = (vec![], vec![]);
    let mark = |list: &mut Vec<(usize, u32)>, at: usize, n: Node| {
        let row = field(n, "IX").and_then(|v| v.parse().ok()).unwrap_or(0);
        // Two marks in one place: the last one counts.
        if list.last().is_some_and(|last| last.0 == at) {
            list.pop();
        }
        if list.len() < LOOKS {
            list.push((at, row));
        }
    };
    for n in node.descendants() {
        seen += 1;
        // A field normally contains its formatted display text. Only use the
        // stored value when the writer left the marker empty. Never run F.
        let stored = || {
            if tag(n) != "fld" || n.has_children() {
                return None;
            }
            sheet?.field_value(field(n, "IX")?.parse().ok()?)
        };
        let text = if n.is_text() { n.text() } else { stored() };
        if let Some(text) = text {
            let text = &text[..text.floor_char_boundary(most - out.len())];
            seen += text.len() / 64;
            out.push_str(&text.replace(['\u{2028}', '\u{2029}'], "\n"));
        } else if matches!(tag(n), "p" | "pp" | "br") && !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        match tag(n) {
            "cp" => mark(&mut letters, out.len(), n),
            "pp" => mark(&mut lines, out.len(), n),
            _ => {}
        }
        if out.len() >= most {
            break;
        }
    }
    Written {
        text: out,
        letters,
        lines,
        seen,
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
