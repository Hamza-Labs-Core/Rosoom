// SPDX-License-Identifier: MPL-2.0
//! What a shape says about itself, its master for it, and the style sheets for
//! both.
use super::theme::{
    BACKGROUND, Fills, Line, Quick, Scope, Shade, Themes, Tone, Way, face, in_order, readable,
};
use super::*;
use crate::hatch;
use crate::label::Run;
use crate::picture::contrast;
use roxmltree::NodeId;
use std::ops::Range;

/// A shape of a master can come from another master.
const MASTERS: usize = 8;

#[derive(Clone, Copy)]
pub(super) struct Cell<'a> {
    pub v: &'a str,
    formula: &'a str,
    /// It is the value of a master, whose size may be another one.
    taken: bool,
}
type Cells<'a> = HashMap<&'a str, Cell<'a>>;

#[derive(Default)]
pub(super) struct Row<'a> {
    pub kind: &'a str,
    pub cells: Cells<'a>,
}
#[derive(Default)]
pub(super) struct Section<'a> {
    cells: Cells<'a>,
    pub rows: BTreeMap<u32, Row<'a>>,
}
type Sections<'a> = BTreeMap<(&'a str, u32), Section<'a>>;

/// The sizes that a formula can name.
pub(super) struct Names<'n> {
    pub size: (Option<f64>, Option<f64>),
    /// The size of the group around the shape, and its numbers.
    pub holder: Option<(P, &'n [&'n str])>,
}

pub(super) struct Sheet<'a, 'b> {
    pub cells: Cells<'a>,
    sections: Sections<'a>,
    /// The shape, its shape in the master, and so on, with the links of the
    /// part that each of them is in.
    pub(super) chain: Vec<(Node<'a, 'b>, &'a HashMap<String, String>)>,
    pub ids: Vec<&'a str>,
    pub name: &'a str,
    pub kind: Option<&'a str>,
    pub text: Option<Node<'a, 'b>>,
    pub foreign: Option<(Node<'a, 'b>, &'a HashMap<String, String>)>,
    pub lost_master: bool,
    /// It is not in the page itself, only in a master.
    taken: bool,
    /// Its style sheets for lines, for what they enclose and for text.
    styles: [Option<&'a str>; 3],
    pub scope: Scope,
}

/// A part that is needed more than once, and where things are in it.
pub(super) struct Kept<'b> {
    pub doc: Xml<'b>,
    /// The one shape of a master, or what holds all of them.
    root: NodeId,
    shapes: HashMap<String, NodeId>,
    /// How wide and high that one shape is.
    size: [Option<f64>; 2],
    /// The masters that its shapes name.
    pub masters: Vec<String>,
    /// An empty master cannot supply ink, cells or metadata to a bare reference.
    empty: bool,
    /// Shared across all instances after the referenced masters are loaded.
    empty_children: OnceCell<bool>,
}

struct Master<'a, 'b> {
    kept: &'a Kept<'b>,
    rels: &'a HashMap<String, String>,
}

pub(super) struct Style<'a> {
    name: &'a str,
    cells: Cells<'a>,
    sections: Sections<'a>,
    based_on: [Option<&'a str>; 3],
}

const LINE: usize = 0;
const FILL: usize = 1;
const TEXT: usize = 2;
/// The style sheet for the fill gives the shadow as well.
const SHADE: usize = 3;
const STYLES: [&str; 3] = ["LineStyle", "FillStyle", "TextStyle"];
/// The quick style: which color and which look of the theme each of them takes.
const QUICK: [[&str; 2]; 4] = [
    ["QuickStyleLineColor", "QuickStyleLineMatrix"],
    ["QuickStyleFillColor", "QuickStyleFillMatrix"],
    ["QuickStyleFontColor", "QuickStyleFontMatrix"],
    ["QuickStyleShadowColor", "QuickStyleEffectsMatrix"],
];
/// What a cell says that leaves its value to the theme.
const THEMED: &str = "Themed";
/// Set when a color is left to a theme that does not have it.
type Lacks = std::cell::Cell<bool>;
/// The stops that Visio has for a gradient.
const STOPS: u32 = 10;

#[derive(Default)]
pub(super) struct Styles<'a> {
    sheets: HashMap<&'a str, Style<'a>>,
    palette: HashMap<u32, Color>,
    faces: HashMap<u32, &'a str>,
}
/// The part of each master, by its number.
pub(super) type Masters<'a> = HashMap<&'a str, &'a str>;
pub(super) type Links = HashMap<String, HashMap<String, String>>;

/// The masters and the style sheets of a file.
pub(super) struct Book<'a, 'b> {
    pub masters: &'a Masters<'a>,
    pub styles: &'a Styles<'a>,
    pub themes: &'a Themes,
    /// What was read of the masters.
    pub kept: &'a HashMap<&'a str, Result<Kept<'b>, Unread>>,
    pub links: &'a Links,
    pub none: &'a HashMap<String, String>,
}

impl<'b> Kept<'b> {
    pub fn new(doc: Xml<'b>) -> Self {
        let node = doc.root_element();
        let (root, size) = {
            let mut top = shapes(node);
            let first = top.next().filter(|_| top.next().is_none());
            let root = first.unwrap_or(node);
            let size = ["Width", "Height"].map(|key| {
                let cell = root.children().find(|n| field(*n, "N") == Some(key))?;
                number(field(cell, "V")?)
            });
            (root.id(), size)
        };
        let shapes = node.descendants().filter(|n| tag(*n) == "Shape");
        let shapes = shapes
            .filter_map(|n| Some((field(n, "ID")?.to_owned(), n.id())))
            .collect();
        let masters = named_masters(node);
        let empty = tag(node) == "MasterContents"
            && node
                .children()
                .filter(Node::is_element)
                .all(|child| tag(child) == "Shapes" && !child.children().any(|n| n.is_element()));
        Self {
            doc,
            root,
            shapes,
            size,
            masters,
            empty,
            empty_children: OnceCell::new(),
        }
    }
}

/// The masters that shapes name, each once.
pub(super) fn named_masters(root: Node) -> Vec<String> {
    let shapes = root.descendants().filter(|n| tag(*n) == "Shape");
    let names: HashSet<&str> = shapes.filter_map(|n| field(n, "Master")).collect();
    names.into_iter().map(str::to_owned).collect()
}

/// The parts of the masters in `masters.xml`.
pub(super) fn masters<'a>(
    list: Option<&'a Xml>,
    links: Option<&'a HashMap<String, String>>,
) -> Masters<'a> {
    let (Some(list), Some(links)) = (list, links) else {
        return Masters::new();
    };
    let part = |master: Node<'a, '_>| {
        let link = master.children().find(|n| tag(*n) == "Rel")?;
        let part = links.get(field(link, "id")?)?;
        Some((field(master, "ID")?, part.as_str()))
    };
    list.root_element().children().filter_map(part).collect()
}

/// The style sheets in `document.xml`.
pub(super) fn styles<'a>(doc: Option<&'a Xml>) -> Styles<'a> {
    let mut out = Styles::default();
    let Some(doc) = doc else { return out };
    for list in doc.root_element().children() {
        let entries = list.children().filter(Node::is_element);
        match tag(list) {
            "Colors" => {
                for entry in entries.filter(|n| tag(*n) == "ColorEntry") {
                    let index = field(entry, "IX").and_then(|v| v.parse().ok());
                    let rgb = field(entry, "RGB").and_then(direct);
                    if let (Some(index), Some(rgb)) = (index, rgb) {
                        out.palette.insert(index, rgb);
                    }
                }
            }
            "FaceNames" => {
                for (at, entry) in entries.filter(|n| tag(*n) == "FaceName").enumerate() {
                    let index = field(entry, "ID").or_else(|| field(entry, "IX"));
                    let index = index.map_or(Some(at as u32), |v| v.parse().ok());
                    let name = field(entry, "NameU").or_else(|| field(entry, "Name"));
                    if let (Some(index), Some(name)) = (index, name.and_then(face)) {
                        out.faces.insert(index, name);
                    }
                }
            }
            _ => {}
        }
    }
    for sheet in doc.descendants().filter(|n| tag(*n) == "StyleSheet") {
        let (mut cells, mut sections) = Default::default();
        merge(sheet, false, &mut cells, &mut sections, &mut 0);
        if let Some(id) = field(sheet, "ID") {
            let based_on = STYLES.map(|key| field(sheet, key));
            let style = Style {
                name: field(sheet, "NameU").unwrap_or(""),
                cells,
                sections,
                based_on,
            };
            out.sheets.insert(id, style);
        }
    }
    out
}

impl Cell<'_> {
    pub fn length(&self, names: &Names) -> Option<f64> {
        // Visio writes the result of a formula with every shape that has
        // another one. Other programs may leave that to the reader.
        let own = self.taken.then(|| product(self.formula, names)).flatten();
        own.or_else(|| number(self.v))
    }
}

impl Section<'_> {
    pub fn is_on(&self, key: &str) -> bool {
        self.cells.get(key).is_some_and(|c| is_on(c.v))
    }
}

impl<'a, 'b> Sheet<'a, 'b> {
    pub fn length(&self, key: &str, names: &Names) -> Option<f64> {
        self.cells.get(key)?.length(names)
    }
    pub fn is_on(&self, key: &str) -> bool {
        self.cells.get(key).is_some_and(|c| is_on(c.v))
    }
    pub fn connections(&self) -> impl Iterator<Item = (&u32, &Row<'a>)> {
        self.sections
            .get(&("Connection", 0))
            .into_iter()
            .flat_map(|s| &s.rows)
    }
    pub fn geometry(&self) -> impl Iterator<Item = &Section<'a>> {
        self.sections
            .iter()
            .filter(|((name, _), _)| *name == "Geometry")
            .map(|(_, section)| section)
    }
    /// Its name in every language of Visio.
    pub fn universal_name(&self) -> &'a str {
        let name = self.chain.iter().find_map(|(n, _)| field(*n, "NameU"));
        name.unwrap_or(self.name)
    }
    pub fn has_geometry(&self) -> bool {
        self.geometry().next().is_some()
    }
}

impl<'a, 'b> Book<'a, 'b> {
    fn master(&self, id: &str) -> Option<Master<'a, 'b>> {
        let part = *self.masters.get(id)?;
        let kept = self.kept.get(part)?.as_ref().ok()?;
        let rels = self.links.get(part).unwrap_or(self.none);
        Some(Master { kept, rels })
    }

    /// The size that a shape has from its master.
    pub fn size(&self, node: Node) -> [Option<f64>; 2] {
        let master = field(node, "Master").and_then(|id| self.master(id));
        master.map_or([None; 2], |master| master.kept.size)
    }

    /// Everything a shape says, or its master for it.
    pub fn sheet(
        &self,
        node: Node<'a, 'b>,
        rels: &'a HashMap<String, String>,
        taken: bool,
        work: &mut usize,
    ) -> Sheet<'a, 'b> {
        let mut chain = vec![(node, rels)];
        let mut lost_master = false;
        while chain.len() < MASTERS {
            let (node, _) = chain[chain.len() - 1];
            let part = field(node, "MasterShape");
            let own = field(node, "Master");
            if part.is_none() && own.is_none() {
                break;
            }
            let id = own.or_else(|| node.ancestors().find_map(|n| field(n, "Master")));
            let next = id.and_then(|id| self.master(id)).and_then(|master| {
                let kept = master.kept;
                let root = match part {
                    Some(part) => *kept.shapes.get(part)?,
                    None => kept.root,
                };
                Some((kept.doc.get_node(root)?, master.rels))
            });
            let Some(next) = next else {
                lost_master = true;
                break;
            };
            chain.push(next);
        }
        let mut sheet = Sheet {
            cells: Cells::new(),
            sections: Sections::new(),
            ids: chain.iter().filter_map(|(n, _)| field(*n, "ID")).collect(),
            name: "",
            kind: None,
            text: None,
            foreign: None,
            lost_master,
            taken,
            styles: [None; 3],
            scope: Scope::default(),
            chain,
        };
        *work += 1;
        for (at, (node, rels)) in sheet.chain.iter().enumerate().rev() {
            merge(
                *node,
                taken || at > 0,
                &mut sheet.cells,
                &mut sheet.sections,
                work,
            );
            for child in node.children() {
                match tag(child) {
                    "Text" => sheet.text = Some(child),
                    "ForeignData" => sheet.foreign = Some((child, *rels)),
                    _ => {}
                }
            }
            sheet.name = field(*node, "Name")
                .or_else(|| field(*node, "NameU"))
                .unwrap_or(sheet.name);
            sheet.kind = field(*node, "Type").or(sheet.kind);
            for (style, key) in sheet.styles.iter_mut().zip(STYLES) {
                *style = field(*node, key).or(*style);
            }
        }
        sheet
    }

    /// The shelf already followed and charged the master names. If the
    /// last inherited list consists solely of references to empty parts,
    /// there is no child to paint or retain, even on a hidden layer.
    fn empty_children(&self, instance: Node, root: Node) -> bool {
        let Some(master) = field(instance, "Master").and_then(|id| self.master(id)) else {
            return false;
        };
        let kept = master.kept;
        if kept.doc.get_node(kept.root) != Some(root) {
            return false;
        }
        *kept.empty_children.get_or_init(|| {
            shapes(root).all(|child| {
                !child.has_children()
                    && child
                        .attributes()
                        .all(|attr| matches!(attr.name(), "ID" | "Master"))
                    && field(child, "Master")
                        .and_then(|id| self.master(id))
                        .is_some_and(|m| m.kept.empty)
            })
        })
    }

    /// The shapes in a group. Those of its master that it does not mention are
    /// there too, unless it says that they are deleted. Those come with `true`.
    pub fn children(
        &self,
        sheet: &Sheet<'a, 'b>,
        work: &mut usize,
    ) -> Vec<(Node<'a, 'b>, &'a HashMap<String, String>, bool)> {
        let mut out = vec![];
        let mut known: HashSet<&str> = HashSet::new();
        for (at, (node, rels)) in sheet.chain.iter().enumerate() {
            if at > 0
                && at + 1 == sheet.chain.len()
                && self.empty_children(sheet.chain[at - 1].0, *node)
            {
                break;
            }
            let lists = node.children().filter(|n| tag(*n) == "Shapes");
            *work += lists.map(|list| list.children().count()).sum::<usize>();
            let mut added = vec![];
            let mut next = HashSet::new();
            for child in shapes(*node) {
                if field(child, "ID").is_some_and(|id| known.contains(id)) {
                    // What it stands for, further down, is known as well.
                    next.extend(field(child, "MasterShape"));
                    continue;
                }
                next.extend(field(child, "MasterShape"));
                if !field(child, "Del").is_some_and(is_on) {
                    added.push((child, *rels, sheet.taken || at > 0));
                }
            }
            known = next;
            // What the master has and the group does not mention lies behind.
            added.append(&mut out);
            out = added;
        }
        out
    }

    /// The value of a cell that style sheets can give as well.
    fn styled(&self, sheet: &Sheet<'a, 'b>, kind: usize, key: &str) -> Option<&'a str> {
        let known = |cells: &Cells<'a>| Some(cells.get(key)?.v).filter(|v| *v != THEMED);
        known(&sheet.cells).or_else(|| self.style(sheet, kind, |style| known(&style.cells)))
    }

    /// The first thing that is said about a cell, also that it is themed.
    fn said(&self, sheet: &Sheet<'a, 'b>, kind: usize, key: &str) -> Option<&'a str> {
        let said = |cells: &Cells<'a>| cells.get(key).map(|c| c.v);
        said(&sheet.cells).or_else(|| self.style(sheet, kind, |s| said(&s.cells)))
    }

    /// The value of a cell. When it is themed and the theme is known, the theme
    /// gives it.
    fn value<T>(
        &self,
        sheet: &Sheet<'a, 'b>,
        kind: usize,
        key: &str,
        read: impl Fn(&str) -> Option<T>,
        theme: impl FnOnce() -> Option<T>,
    ) -> Option<T> {
        let themed = !self.themes.is_empty() && self.said(sheet, kind, key) == Some(THEMED);
        let own = themed.then(theme).flatten();
        own.or_else(|| self.styled(sheet, kind, key).and_then(read))
    }

    /// The themes that count for a shape inside something with others.
    pub fn scope(&self, sheet: &Sheet<'a, 'b>, outer: Scope) -> Scope {
        Scope::new(outer, |key| self.styled(sheet, FILL, key))
    }

    /// The part of the theme that the line, the fill or the text of a shape
    /// takes.
    fn quick(&self, sheet: &Sheet<'a, 'b>, kind: usize) -> Option<Quick<'a>> {
        if self.themes.is_empty() {
            return None;
        }
        let number = |kind, key| self.styled(sheet, kind, key)?.trim().parse::<u32>().ok();
        let [color, matrix] = QUICK[kind].map(|key| number(kind, key).unwrap_or(100));
        let connector = match number(FILL, "QuickStyleType") {
            Some(1 | 2) if kind != TEXT => false,
            Some(3) if kind != TEXT => true,
            _ => {
                let named = |style: &Style<'a>| (style.name == "Connector").then_some("");
                self.style(sheet, LINE, named).is_some()
            }
        };
        self.themes
            .quick(sheet.scope, connector, kind, (color, matrix))
    }

    /// The color of the theme for the line, the fill or the text of a shape.
    fn theme_color(&self, sheet: &Sheet<'a, 'b>, kind: usize) -> Option<Color> {
        let plain = |kind: usize| {
            let quick = self.quick(sheet, kind)?;
            // The picked color can be the one of the fill, so a text needs more.
            if kind == TEXT && quick.letters().is_none() && !quick.bare {
                return None;
            }
            let tone = match kind {
                LINE => quick.line().and_then(|line| line.paint.tone()),
                FILL => quick.fill().and_then(|(fill, _)| fill.tone()),
                _ => quick.letters().map(|letters| &letters.tone),
            };
            Some((quick.color(tone), quick.colors.named[BACKGROUND]))
        };
        let (own, back) = plain(kind)?;
        let flags = self.styled(sheet, FILL, "QuickStyleVariation");
        let flags = flags.and_then(number).unwrap_or(0.) as u32;
        // One flag for each kind: keep it apart from the background.
        if flags & [4, 8, 2][kind] == 0 {
            return Some(own);
        }
        let others: Vec<Color> = [TEXT, FILL, LINE]
            .into_iter()
            .filter(|other| *other != TEXT || kind == TEXT)
            .filter_map(|other| Some(plain(other)?.0))
            .collect();
        Some(readable(own, back, &others))
    }

    /// The color of the theme for a text that has `fill` behind it.
    fn text_color(&self, sheet: &Sheet<'a, 'b>, fill: Option<&Paint>) -> Option<Color> {
        let shown = self.theme_color(sheet, TEXT)?;
        let quick = self.quick(sheet, TEXT)?;
        let own = quick.color(quick.letters().map(|letters| &letters.tone));
        // The rule looks at the page and not at what is behind the text.
        let fill = fill.filter(|fill| shown != own && contrast(shown, fill.color()) < 1.5);
        Some(fill.map_or(shown, Paint::ink))
    }

    /// What is inside the outlines of a shape, when that is drawn at all.
    fn drawn_fill(&self, sheet: &Sheet<'a, 'b>, lacks: &Lacks) -> Option<Paint> {
        let mut all = sheet.geometry();
        let drawn = all.any(|s| !s.is_on("NoFill") && !s.is_on("NoShow"));
        drawn.then(|| self.paint(sheet, lacks)).flatten()
    }

    /// Whether a color that is seen is left to a theme that does not have it.
    pub fn lacks_color(&self, sheet: &Sheet<'a, 'b>, work: &mut usize) -> bool {
        if !sheet.scope.has_colors() {
            return false;
        }
        let unknown = |kind| self.theme_color(sheet, kind).is_none();
        let themed = |kind, key| self.said(sheet, kind, key) == Some(THEMED) && unknown(kind);
        let fill = || {
            let lacks = Lacks::default();
            self.drawn_fill(sheet, &lacks).is_some() && lacks.get()
        };
        let line = sheet.has_geometry() || sheet.cells.contains_key("BeginX");
        let mut text = || {
            let content = sheet.text.map(|text| written(text, 4096, Some(sheet)));
            content.is_some_and(|content| {
                *work += content.seen + content.letters.len() * 16;
                let mut rows = rows(&content.letters, content.text.len());
                rows.any(|(range, row)| {
                    !content.text[range].trim().is_empty()
                        && self.letters_say(sheet, row, "Color") == Some(THEMED)
                })
            })
        };
        line && themed(LINE, "LineColor") && self.stroke(sheet).is_some()
            || fill()
            || !sheet.is_on("HideText") && unknown(TEXT) && text()
    }

    /// The first thing that is said about the letters of a text, also that it
    /// is themed.
    fn letters_say(&self, sheet: &Sheet<'a, 'b>, row: u32, key: &str) -> Option<&'a str> {
        let list = "Character";
        let own = listed(&sheet.sections, list, row, key);
        own.or_else(|| self.style(sheet, TEXT, |style| listed(&style.sections, list, 0, key)))
    }

    /// What a group shows of its own: 0 nothing, 1 behind the shapes in it, 2
    /// before them.
    pub fn group_mode(&self, sheet: &Sheet<'a, 'b>) -> f64 {
        let mode = self.styled(sheet, FILL, "DisplayMode").and_then(number);
        mode.unwrap_or(2.)
    }

    /// The radius of the corners between straight lines. Like a width it is a
    /// size in the drawing and not on paper: Visio gives it the unit `DL`.
    pub fn rounding(&self, sheet: &Sheet<'a, 'b>) -> f64 {
        let theme = || Some(self.quick(sheet, LINE)?.line()?.rounding);
        self.value(sheet, LINE, "Rounding", number, theme)
            .unwrap_or(0.)
    }

    /// Whether the text hides what is behind its letters.
    pub fn text_covers(&self, sheet: &Sheet<'a, 'b>) -> bool {
        let color = self.styled(sheet, TEXT, "TextBkgnd");
        color.is_some_and(|v| number(v) != Some(0.))
    }

    /// The value of a cell for the letters or the lines of a text.
    fn lettered(
        &self,
        sheet: &Sheet<'a, 'b>,
        section: &'static str,
        row: u32,
        key: &str,
    ) -> Option<&'a str> {
        let known = |v: &&str| *v != THEMED;
        let own = listed(&sheet.sections, section, row, key).filter(known);
        own.or_else(|| {
            self.style(sheet, TEXT, |style| {
                listed(&style.sections, section, 0, key).filter(known)
            })
        })
    }

    fn style(
        &self,
        sheet: &Sheet<'a, 'b>,
        kind: usize,
        read: impl Fn(&Style<'a>) -> Option<&'a str>,
    ) -> Option<&'a str> {
        let kind = if kind == SHADE { FILL } else { kind };
        let mut id = sheet.styles[kind];
        for _ in 0..16 {
            let style = self.styles.sheets.get(id?)?;
            if let Some(v) = read(style) {
                return Some(v);
            }
            id = style.based_on[kind];
        }
        None
    }

    /// How transparent a color is, unless its theme says it with the color.
    fn clear(&self, sheet: &Sheet<'a, 'b>, kind: usize, key: &str) -> Option<f64> {
        let themed = self.said(sheet, kind, key) == Some(THEMED);
        if themed && self.quick(sheet, kind).is_some() {
            return None;
        }
        self.styled(sheet, kind, key).and_then(number)
    }

    fn ink(&self, value: &str) -> Option<Color> {
        let v = value.trim();
        if let Ok(index) = v.parse::<u32>() {
            if let Some(color) = self.styles.palette.get(&index) {
                return Some(*color);
            }
            let [_, r, g, b] = COLORS.get(index as usize)?.to_be_bytes();
            return Some([r, g, b, 255]);
        }
        direct(v)
    }

    pub fn stroke(&self, sheet: &Sheet<'a, 'b>) -> Option<Stroke> {
        let quick = self.quick(sheet, LINE);
        let line = quick.and_then(|quick| quick.line());
        let get =
            |key, theme: fn(&Line) -> f64| self.value(sheet, LINE, key, number, || line.map(theme));
        let pattern = get("LinePattern", |line| match line.paint {
            Fills::None => 0.,
            _ => line.pattern,
        });
        if pattern == Some(0.) {
            return None;
        }
        let color = self.value(
            sheet,
            LINE,
            "LineColor",
            |v| self.ink(v),
            || self.theme_color(sheet, LINE),
        );
        let clear = self.clear(sheet, LINE, "LineColorTrans");
        let start = get("BeginArrow", |line| line.ends[0][0]).unwrap_or(0.);
        let end = get("EndArrow", |line| line.ends[1][0]).unwrap_or(0.);
        let (start_kind, start_fill) = arrow(start);
        let (end_kind, end_fill) = arrow(end);
        // Visio's square end stops at the endpoint. Extended adds half
        // the pen width, which tiny-skia calls Square.
        let cap = self.value(
            sheet,
            LINE,
            "LineCap",
            |v| match number(v)? {
                0. => Some(LineCap::Round),
                1. => Some(LineCap::Butt),
                2. => Some(LineCap::Square),
                _ => None,
            },
            || line?.cap,
        );
        let mut stroke = Stroke {
            cap: cap.or_else(|| line?.cap).unwrap_or(LineCap::Butt),
            join: line.and_then(|line| line.join).unwrap_or(LineJoin::Miter),
            color: thinned(color.unwrap_or(INK), clear),
            start_arrow: start != 0.,
            end_arrow: end != 0.,
            start_kind,
            start_fill,
            end_kind,
            end_fill,
            start_size: get("BeginArrowSize", |line| line.ends[0][1]).and_then(arrow_size),
            end_size: get("EndArrowSize", |line| line.ends[1][1]).and_then(arrow_size),
            ..Default::default()
        };
        if let Some(width) = get("LineWeight", |line| line.width) {
            stroke.width = ((width * DPI) as f32).clamp(0.25, 512.);
        }
        stroke.dash = dashes(pattern.unwrap_or(1.), stroke.width);
        Some(stroke)
    }

    pub fn fill(&self, sheet: &Sheet<'a, 'b>) -> Option<Paint> {
        self.paint(sheet, &Lacks::default())
    }

    /// The fill, and whether one of its colors is left to a theme that does not
    /// have it.
    fn paint(&self, sheet: &Sheet<'a, 'b>, lacks: &Lacks) -> Option<Paint> {
        let quick = self.quick(sheet, FILL);
        let look = quick.and_then(|quick| quick.fill());
        let pattern = self.value(sheet, FILL, "FillPattern", number, || {
            look.map(|(fill, pattern)| match fill {
                Fills::None => 0.,
                _ => *pattern,
            })
        });
        if pattern == Some(0.) {
            return None;
        }
        let blend = look.and_then(|(fill, _)| match fill {
            Fills::Blend(way, stops) => Some((*way, stops)),
            _ => None,
        });
        let on = |v: &str| Some(is_on(v));
        let graded = self.value(sheet, FILL, "FillGradientEnabled", on, || {
            look.map(|_| blend.is_some())
        });
        if graded == Some(true) {
            let stops = self.stops(
                sheet,
                quick,
                blend.map(|(_, stops)| stops.as_slice()),
                lacks,
            );
            if stops.len() > 1 {
                let way = self.way(sheet, blend.map(|(way, _)| way));
                return Some(Paint::Blend(way, stops));
            }
        }
        let color = |key, trans| {
            let theme = self.theme_color(sheet, FILL);
            if theme.is_none() && self.said(sheet, FILL, key) == Some(THEMED) {
                lacks.set(true);
            }
            let color = self.value(sheet, FILL, key, |v| self.ink(v), || theme);
            thinned(color.unwrap_or([255; 4]), self.clear(sheet, FILL, trans))
        };
        let front = color("FillForegnd", "FillForegndTrans");
        if let Some((way, both)) = pattern.and_then(old_gradient) {
            let back = color("FillBkgnd", "FillBkgndTrans");
            let stops = if both {
                vec![(0., back), (0.5, front), (1., back)]
            } else {
                vec![(0., front), (1., back)]
            };
            return Some(Paint::Blend(way, stops));
        }
        let Some(tile) = pattern.and_then(hatch::visio) else {
            return (front[3] > 0).then_some(Paint::Plain(front));
        };
        let themed = |key| self.said(sheet, FILL, key) == Some(THEMED);
        let known = quick.filter(|_| self.theme_color(sheet, FILL).is_some());
        // A look can have a pattern with two colors of its own.
        let both = look.and_then(|(fill, _)| fill.tone()?.both());
        let (one, other) = both.unzip();
        let of_theme = |key, trans, tone: Option<Tone>| {
            let quick = known.filter(|_| themed(key))?;
            // A look with one color says nothing about the other one.
            let color = tone.map_or([255; 4], |tone| quick.color(Some(&tone)));
            Some(thinned(color, self.clear(sheet, FILL, trans)))
        };
        let (key, trans) = ("FillForegnd", "FillForegndTrans");
        let one = one.and_then(|tone| of_theme(key, trans, Some(tone)));
        let front = one.unwrap_or(front);
        let (key, trans) = ("FillBkgnd", "FillBkgndTrans");
        let back = of_theme(key, trans, other).unwrap_or_else(|| color(key, trans));
        (front[3] > 0 || back[3] > 0).then_some(Paint::Hatch { front, back, tile })
    }

    /// The shadow of a shape. `top` says that it is in no group.
    pub fn shadow(&self, sheet: &Sheet<'a, 'b>, top: bool, page: &Cast) -> Option<Shadow> {
        let quick = self.quick(sheet, SHADE);
        let look = quick.and_then(|quick| quick.shade());
        let pattern = self.value(sheet, SHADE, "ShdwPattern", number, || {
            look.map(|shade| f64::from(u8::from(shade.is_some())))
        });
        if pattern.is_none_or(|v| v == 0.) {
            return None;
        }
        let show = self.styled(sheet, SHADE, "ShapeShdwShow").and_then(number);
        if show == Some(1.) && !top {
            return None;
        }
        let shade = look.flatten();
        let get = |key, theme: fn(&Shade) -> f64| {
            self.value(sheet, SHADE, key, number, || shade.map(theme))
        };
        let kind = get("ShapeShdwType", |_| 1.).unwrap_or(0.);
        let cast = if kind == 0. {
            *page
        } else {
            Cast {
                kind,
                offset: (
                    get("ShapeShdwOffsetX", |shade| shade.offset.0).unwrap_or(0.),
                    get("ShapeShdwOffsetY", |shade| shade.offset.1).unwrap_or(0.),
                ),
                scale: get("ShapeShdwScaleFactor", |shade| shade.scale).unwrap_or(1.),
            }
        };
        // One inside the shape is not drawn.
        if cast.kind == 3. {
            return None;
        }
        let color = self.value(
            sheet,
            SHADE,
            "ShdwForegnd",
            |v| self.ink(v),
            || Some(quick?.color(shade.map(|shade| &shade.tone))),
        );
        let clear = self.clear(sheet, SHADE, "ShdwForegndTrans");
        let mut color = thinned(color.unwrap_or([0, 0, 0, 255]), clear);
        // One with a color of its own can still be as clear as the theme says.
        if let Some(quick) = quick
            && self.said(sheet, SHADE, "ShdwForegndTrans") == Some(THEMED)
        {
            color[3] = quick.color(shade.map(|shade| &shade.tone))[3];
        }
        let blur = get("ShapeShdwBlur", |shade| shade.blur).unwrap_or(0.);
        (color[3] > 0).then_some(Shadow {
            color,
            cast,
            blur,
            alone: show != Some(2.),
        })
    }

    /// Where the gradient inside a shape comes from.
    fn way(&self, sheet: &Sheet<'a, 'b>, theme: Option<Way>) -> Way {
        // The numbers are 1 to 7 for round gradients and 8 to 12 for square
        // ones, which are drawn round as well.
        let themed = self.said(sheet, FILL, "FillGradientDir") == Some(THEMED);
        if let Some(way) = theme.filter(|way| themed && matches!(way, Way::Around(..))) {
            return way;
        }
        let kind = self.styled(sheet, FILL, "FillGradientDir").and_then(number);
        let (x, y) = match kind.unwrap_or(0.) as u32 {
            1 | 8 => (1., 1.),
            2 | 9 => (0., 1.),
            3 | 10 => (0.5, 0.5),
            4 => (0.5, 1.),
            5 => (0.5, 0.),
            6 | 11 => (1., 0.),
            7 | 12 => (0., 0.),
            _ => {
                let angle = self.value(sheet, FILL, "FillGradientAngle", number, || match theme? {
                    Way::Along(angle) => Some(angle.to_radians()),
                    Way::Around(..) => None,
                });
                return Way::Along(angle.map_or(90., f64::to_degrees));
            }
        };
        Way::Around(x, y)
    }

    /// The colors of the gradient inside a shape.
    fn stops(
        &self,
        sheet: &Sheet<'a, 'b>,
        quick: Option<Quick<'a>>,
        theme: Option<&[(f32, Tone)]>,
        lacks: &Lacks,
    ) -> Vec<(f32, Color)> {
        let list = "FillGradient";
        let color = |at: &u32| listed(&sheet.sections, list, *at, "GradientStopColor").is_some();
        let own = sheet.sections.range((list, 0)..).next();
        let own = own.filter(|((name, _), _)| *name == list);
        let rows = own.into_iter().flat_map(|(_, section)| section.rows.keys());
        // A row without a color is not in the theme for it either.
        let rows: Vec<u32> = rows.copied().filter(color).collect();
        let has_own = !rows.is_empty();
        let read = |at: u32| {
            let known = theme.and_then(|stops| stops.get(at as usize));
            let said = |key| {
                if has_own {
                    listed(&sheet.sections, list, at, key)
                } else {
                    self.style(sheet, FILL, |s| listed(&s.sections, list, at, key))
                }
            };
            let own = |key| said(key).filter(|v| *v != THEMED);
            if quick.is_none() && said("GradientStopColor") == Some(THEMED) {
                lacks.set(true);
            }
            // Without the theme, the first style sheet has only one of them.
            let color = own("GradientStopColor")
                .and_then(|v| self.ink(v))
                .or_else(|| {
                    let (_, tone) = known?;
                    Some(quick?.color(Some(tone)))
                })?;
            let place = own("GradientStopPosition").and_then(number);
            let place = place.map(|v| v.clamp(0., 1.) as f32);
            let clear = own("GradientStopColorTrans").and_then(number);
            Some((place.or(known.map(|(at, _)| *at))?, thinned(color, clear)))
        };
        if has_own {
            return in_order(rows.into_iter().filter_map(read).collect());
        }
        let count = theme.map_or(STOPS, |stops| STOPS.max(stops.len() as u32));
        in_order((0..count).filter_map(read).collect())
    }

    /// The font of a row of letters, for Latin letters or for Arabic ones.
    fn font(&self, sheet: &Sheet<'a, 'b>, row: u32, complex: bool) -> Option<&'a str> {
        let key = ["Font", "ComplexScriptFont"][usize::from(complex)];
        let theme = || self.themes.faces(sheet.scope)?.pick(complex, false);
        let themed = self.letters_say(sheet, row, key) == Some(THEMED);
        let own = || {
            let v = self.lettered(sheet, "Character", row, key)?.trim();
            match v {
                "+mn-lt" | "+mj-lt" | "+mn-cs" | "+mj-cs" => self
                    .themes
                    .faces(sheet.scope)?
                    .pick(v.ends_with("-cs"), v.starts_with("+mj")),
                _ => face(v).or_else(|| self.styles.faces.get(&v.parse::<u32>().ok()?).copied()),
            }
        };
        themed.then(theme).flatten().or_else(own)
    }

    /// How the letters of one row look. `fill` is what is behind them.
    fn look(&self, sheet: &Sheet<'a, 'b>, row: u32, fill: Option<&Paint>) -> [Look<'a>; 2] {
        let letter = |key| self.lettered(sheet, "Character", row, key);
        let themed =
            |key| !self.themes.is_empty() && self.letters_say(sheet, row, key) == Some(THEMED);
        let style = themed("Style")
            .then(|| Some(self.quick(sheet, TEXT)?.letters()?.style))
            .flatten()
            .or_else(|| letter("Style").and_then(number));
        let color = themed("Color").then(|| self.text_color(sheet, fill));
        // Only the fill comes from the theme: the text has to fit it.
        let alone = color == Some(None)
            && self.said(sheet, FILL, "FillForegnd") == Some(THEMED)
            && self.quick(sheet, FILL).is_some();
        let color = color
            .flatten()
            .or_else(|| letter("Color").and_then(|v| self.ink(v)));
        let mut color = color.unwrap_or(INK);
        if alone && let Some(fill) = fill {
            color = fill.ink();
        }
        // White is drawn for a color of a theme that is missing, and light
        // letters on it could not be read.
        let light = color[..3].iter().map(|v| u32::from(*v)).sum::<u32>() > 3 * 160;
        let white = self.said(sheet, FILL, "FillForegnd") == Some(THEMED)
            && self.quick(sheet, FILL).is_none();
        if light && white && self.fill(sheet).is_some() {
            color = INK;
        }
        let size = |key| letter(key).and_then(number);
        let own = size("Size");
        // -1 is the size of the other letters.
        let other = size("ComplexScriptSize").filter(|v| *v > 0.).or(own);
        let latin = self.font(sheet, row, false);
        let complex = self.font(sheet, row, true).or(latin);
        let color = thinned(color, letter("ColorTrans").and_then(number));
        let look = |font, size: Option<f64>| Look {
            font,
            size: size.map_or(16., |v| (v * DPI) as f32).clamp(1., 512.),
            color,
            style: style.unwrap_or(0.) as u32 & 7,
        };
        [look(latin, own), look(complex, other)]
    }

    /// A text as it is drawn. `inside` says that the fill of the shape is
    /// behind it, and not the page.
    pub fn label(&self, sheet: &Sheet<'a, 'b>, content: Written, inside: bool) -> TextBox {
        let space = |key| self.styled(sheet, TEXT, key).and_then(number);
        let margin = |key| space(key).map_or(0., |v| (v * DPI).clamp(0., 1000.) as f32);
        let fill = inside.then(|| self.drawn_fill(sheet, &Lacks::default()));
        let fill = fill.flatten();
        let end = content.text.len();
        // The words that look alike.
        let mut known: HashMap<u32, [Look; 2]> = HashMap::new();
        let mut parts: Vec<(Range<usize>, Look)> = vec![];
        for (range, row) in rows(&content.letters, end) {
            let looks = known
                .entry(row)
                .or_insert_with(|| self.look(sheet, row, fill.as_ref()));
            for (range, complex) in scripts(&content.text, range) {
                let look = looks[usize::from(complex)];
                let full = parts.len() == LOOKS;
                match parts.last_mut() {
                    Some((last, same)) if full || *same == look => last.end = range.end,
                    _ => parts.push((range, look)),
                }
            }
        }
        let paragraph = |(range, row): (Range<usize>, u32)| {
            let line = |key| self.lettered(sheet, "Paragraph", row, key).and_then(number);
            let rtl = line("Flags").map(|v| v == 1.);
            let align = match line("HorzAlign").map(|v| v as i32) {
                Some(0) => Align::Left,
                Some(2) => Align::Right,
                // Spread over the whole width. The last line of such a text, and
                // so the only one of a short one, begins where one reads from.
                Some(3 | 4) if crate::edit::label_rtl(rtl, &content.text[range.clone()]) => {
                    Align::Right
                }
                Some(3 | 4) => Align::Left,
                _ => Align::Center,
            };
            Paragraph {
                start: range.start,
                align,
                rtl,
            }
        };
        let mut paragraphs: Vec<_> = rows(&content.lines, end).map(paragraph).collect();
        paragraphs.dedup_by(|b, a| (a.align, a.rtl) == (b.align, b.rtl));
        let (align, rtl) = paragraphs
            .first()
            .map_or((Align::Center, None), |p| (p.align, p.rtl));
        if paragraphs.len() < 2 {
            paragraphs.clear();
        }
        let first = parts.first().map(|(_, look)| *look).unwrap_or_default();
        // What all words have is said once, for the whole text.
        let every = parts.iter().fold(7, |all, (_, look)| all & look.style);
        if parts.len() < 2 {
            parts.clear();
        }
        let run = |(range, look): (Range<usize>, Look)| {
            let has = |bit| look.style & !every & bit != 0;
            Run {
                range,
                bold: has(1),
                italic: has(2),
                underline: has(4),
                font: (look.font != first.font).then(|| look.font.unwrap_or("Calibri").into()),
                size: (look.size != first.size).then_some(look.size),
                color: (look.color != first.color).then_some(look.color),
                link: None,
            }
        };
        TextBox {
            runs: parts.into_iter().map(run).collect(),
            paragraphs,
            align,
            rtl,
            anchor: match space("VerticalAlign") {
                Some(0.) => Anchor::Top,
                Some(2.) => Anchor::Bottom,
                _ => Anchor::Middle,
            },
            insets: ["LeftMargin", "TopMargin", "RightMargin", "BottomMargin"].map(margin),
            font: first.font.unwrap_or("").into(),
            size: first.size,
            color: first.color,
            bold: every & 1 != 0,
            italic: every & 2 != 0,
            underline: every & 4 != 0,
            text: content.text,
            ..Default::default()
        }
    }
}

/// How some letters look.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look<'a> {
    font: Option<&'a str>,
    size: f32,
    color: Color,
    /// 1 is bold, 2 italic and 4 underlined.
    style: u32,
}
impl Default for Look<'_> {
    fn default() -> Self {
        Self {
            font: None,
            size: 16.,
            color: INK,
            style: 0,
        }
    }
}

/// The parts of a text of this length, and the row that each of them names.
fn rows(marks: &[(usize, u32)], end: usize) -> impl Iterator<Item = (Range<usize>, u32)> + '_ {
    let ends = marks.iter().map(|m| m.0).chain([end]);
    let parts = [(0, 0)].into_iter().chain(marks.iter().copied()).zip(ends);
    parts
        .map(move |((from, row), to)| (from..to.min(end), row))
        .filter(|(range, _)| !range.is_empty())
}

/// The pieces of a part of a text that have a font of their own: Arabic and the
/// like, with `true`, and all others. Spaces, digits and signs go with the
/// letters before them.
fn scripts(text: &str, part: Range<usize>) -> Vec<(Range<usize>, bool)> {
    let mut out: Vec<(Range<usize>, bool)> = vec![];
    let kind = |c: char| {
        let complex = matches!(c as u32, 0x0590..=0x08ff | 0xfb1d..=0xfdff | 0xfe70..=0xfefe);
        c.is_alphabetic().then_some(complex)
    };
    for (at, c) in text[part.clone()].char_indices() {
        let Some(complex) = kind(c) else { continue };
        let at = part.start + at;
        match out.last_mut() {
            Some((_, last)) if *last == complex => {}
            Some((range, _)) => {
                range.end = at;
                out.push((at..part.end, complex));
            }
            None => out.push((part.start..part.end, complex)),
        }
    }
    if out.is_empty() {
        out.push((part, false));
    }
    out
}

#[cfg(test)]
thread_local! {
    /// Sections that were looked at for the letters and lines of texts.
    pub(super) static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
fn looked() {
    #[cfg(test)]
    LOOKED.with(|count| count.set(count.get() + 1));
}

/// A cell in a row of a section.
fn listed<'a>(
    sections: &Sections<'a>,
    section: &'static str,
    row: u32,
    key: &str,
) -> Option<&'a str> {
    // The first one with this name, without a look at the others.
    let mut found = sections.range((section, 0)..).inspect(|_| looked());
    let (_, section) = found.next().filter(|((name, _), _)| *name == section)?;
    Some(section.rows.get(&row)?.cells.get(key)?.v)
}

/// The shapes that a part, a master or a group has at its first level. Some
/// programs leave out the list around them.
pub(super) fn shapes<'a, 'b>(node: Node<'a, 'b>) -> impl Iterator<Item = Node<'a, 'b>> {
    node.children()
        .flat_map(|n| {
            let list = (tag(n) == "Shapes").then(|| n.children());
            list.into_iter().flatten().chain([n])
        })
        .filter(|n| tag(*n) == "Shape")
}

/// Put what a sheet says over what is known.
fn merge<'a>(
    node: Node<'a, '_>,
    taken: bool,
    cells: &mut Cells<'a>,
    sections: &mut Sections<'a>,
    work: &mut usize,
) {
    let read = |cells: &mut Cells<'a>, node: Node<'a, '_>, work: &mut usize| {
        for cell in node.children() {
            // What is not known is looked at as well.
            *work += 1;
            if tag(cell) != "Cell" {
                continue;
            }
            if let (Some(name), Some(v)) = (field(cell, "N"), field(cell, "V")) {
                let formula = field(cell, "F").unwrap_or("");
                *work += (v.len() + formula.len()) / 64;
                let cell = Cell { v, formula, taken };
                cells.insert(name, cell);
            }
        }
    };
    let gone = |node: Node| field(node, "Del").is_some_and(is_on);
    let index = |node: Node| field(node, "IX").and_then(|v| v.parse::<u32>().ok());
    read(cells, node, work);
    for section in node.children().filter(|n| tag(*n) == "Section") {
        let Some(name) = field(section, "N") else {
            continue;
        };
        let name = if name == "Connections" {
            "Connection"
        } else {
            name
        };
        if !matches!(
            name,
            "Geometry" | "Connection" | "Character" | "Paragraph" | "FillGradient" | "Field"
        ) {
            continue;
        }
        let key = (name, index(section).unwrap_or(0));
        if gone(section) {
            sections.remove(&key);
            continue;
        }
        let known = sections.entry(key).or_default();
        read(&mut known.cells, section, work);
        let mut next = u32::from(name != "Connection");
        for row in section.children().filter(|n| tag(*n) == "Row") {
            let at = index(row).unwrap_or(next);
            next = at.saturating_add(1);
            if gone(row) {
                known.rows.remove(&at);
                continue;
            }
            let known = known.rows.entry(at).or_default();
            if let Some(kind) = field(row, "T").filter(|kind| *kind != known.kind) {
                *known = Row {
                    kind,
                    cells: Cells::new(),
                };
            }
            read(&mut known.cells, row, work);
        }
    }
}

fn is_on(v: &str) -> bool {
    matches!(v.trim(), "1" | "true" | "TRUE")
}

/// The colors that Visio gives by their number.
const COLORS: [u32; 24] = [
    0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x800000,
    0x008000, 0x000080, 0x808000, 0x800080, 0x008080, 0xC0C0C0, 0xE6E6E6, 0xCDCDCD, 0xB3B3B3,
    0x9A9A9A, 0x808080, 0x666666, 0x4D4D4D, 0x333333, 0x1A1A1A,
];

/// What is inside a shape.
pub(super) enum Paint {
    Plain(Color),
    Blend(Way, Vec<(f32, Color)>),
    Hatch {
        front: Color,
        back: Color,
        tile: hatch::Tile,
    },
}
impl Paint {
    /// One color for all of it, as it is seen on white.
    fn color(&self) -> Color {
        let one = |c: &Color, at: usize| {
            let (v, a) = (u32::from(c[at]), u32::from(c[3]));
            (v * a + 255 * (255 - a)) / 255
        };
        let mean = |at: usize| match self {
            Self::Plain(c) => one(c, at) as u8,
            Self::Hatch { front, back, tile } => one(&hatch::mean(*front, *back, tile), at) as u8,
            Self::Blend(_, stops) => {
                let all: u32 = stops.iter().map(|(_, c)| one(c, at)).sum();
                (all / (stops.len() as u32).max(1)) as u8
            }
        };
        [mean(0), mean(1), mean(2), 255]
    }
    /// Black or white, whichever can be read better on it.
    fn ink(&self) -> Color {
        let (color, black, white) = (self.color(), [0, 0, 0, 255], [255; 4]);
        if contrast(black, color) >= contrast(white, color) {
            black
        } else {
            white
        }
    }
    /// On the page, for a shape of this size that `map` puts there.
    pub fn on(self, map: Map, (w, h): P) -> Fill {
        let (way, stops) = match self {
            Self::Plain(color) => return Fill::Solid(color),
            Self::Blend(way, stops) => (way, stops),
            Self::Hatch { front, back, tile } => {
                return Fill::Hatch {
                    foreground: front,
                    background: back,
                    tile,
                };
            }
        };
        let (w, h) = (w.abs(), h.abs());
        let page = |x: f64, y: f64| single(map.at((x * w, (1. - y) * h)));
        let fill = match way {
            Way::Along(angle) => {
                let (y, x) = angle.to_radians().sin_cos();
                // So long that the first and the last color are in corners.
                let long = (w * x.abs() + h * y.abs()) / 2.;
                let at = |long: f64| {
                    let (x, y) = (w / 2. + long * x, h / 2. - long * y);
                    single(map.at((x, y)))
                };
                (long > 1e-6).then(|| (at(-long), at(long)))
            }
            Way::Around(x, y) => {
                let center = page(x, y);
                let far = |(x, y): (f32, f32)| (x - center.0).hypot(y - center.1);
                let corners = [(0., 0.), (1., 0.), (0., 1.), (1., 1.)];
                let radius = corners.map(|(x, y)| far(page(x, y)));
                let radius = radius.into_iter().fold(0., f32::max);
                if radius > 1e-3 && radius.is_finite() {
                    return Fill::Radial {
                        center,
                        radius,
                        stops,
                    };
                }
                None
            }
        };
        match fill {
            Some((start, end)) => Fill::Linear { start, end, stops },
            None => Fill::Solid(stops.first().map_or([255; 4], |(_, color)| *color)),
        }
    }
}

/// A color with the transparency that a cell says, from 0 to 1.
fn thinned(mut color: Color, clear: Option<f64>) -> Color {
    if let Some(clear) = clear {
        color[3] = ((1. - clear.clamp(0., 1.)) * 255.).round() as u8;
    }
    color
}

/// The fill patterns that are gradients: where they come from, and whether the
/// first color is in the middle.
fn old_gradient(pattern: f64) -> Option<(Way, bool)> {
    Some(match pattern as u32 {
        25 => (Way::Along(0.), false),
        26 => (Way::Along(0.), true),
        27 => (Way::Along(180.), false),
        28 => (Way::Along(90.), false),
        29 => (Way::Along(90.), true),
        30 => (Way::Along(270.), false),
        31 | 36 => (Way::Around(0., 0.), false),
        32 | 37 => (Way::Around(1., 0.), false),
        33 | 38 => (Way::Around(0., 1.), false),
        34 | 39 => (Way::Around(1., 1.), false),
        35 | 40 => (Way::Around(0.5, 0.5), false),
        _ => return None,
    })
}

/// The nearest of Rosoom's arrowheads for the number of one in Visio, and
/// whether it is filled.
fn arrow(number: f64) -> (Arrow, bool) {
    match number as u32 {
        1 | 3 | 7 | 43..=45 => (Arrow::Open, false),
        2 | 6 => (Arrow::Block, true),
        5 => (Arrow::Classic, true),
        8 => (Arrow::Stealth, true),
        9 | 23 => (Arrow::Dash, false),
        10 | 42 => (Arrow::Oval, true),
        11 => (Arrow::Box, true),
        12 => (Arrow::OpenThin, false),
        13 => (Arrow::BlockThin, true),
        14 => (Arrow::BlockThin, false),
        15 | 16 | 18 => (Arrow::Block, false),
        17 | 19 => (Arrow::Classic, false),
        20 | 41 => (Arrow::Oval, false),
        21 => (Arrow::Box, false),
        22 | 34 | 38 => (Arrow::Diamond, false),
        24 => (Arrow::ErOne, false),
        25 | 26 => (Arrow::ErMandOne, false),
        27 => (Arrow::ErMany, false),
        28 => (Arrow::ErOneToMany, false),
        29 => (Arrow::ErZeroToMany, true),
        30..=33 | 35..=37 => (Arrow::ErZeroToOne, true),
        39 => (Arrow::DoubleBlock, true),
        40 => (Arrow::DoubleBlock, false),
        _ => (Arrow::Triangle, true),
    }
}
/// The size of an arrowhead in pixels, or nothing for the usual one.
fn arrow_size(number: f64) -> Option<f32> {
    let sizes = [3., 4.5, 0., 9., 12., 18., 24.];
    let size = sizes.get(number.max(0.) as usize).copied();
    size.filter(|size| *size > 0.)
}

/// The dashes and gaps of a line pattern, in line widths.
fn dashes(pattern: f64, width: f32) -> Vec<f32> {
    let (dash, dot, gap) = (6., 1., 3.);
    let units: &[f32] = match pattern as u32 {
        2 => &[dash, gap],
        3 => &[dot, gap],
        4 => &[dash, gap, dot, gap],
        5 => &[dash, gap, dot, gap, dot, gap],
        6 => &[dash, gap, dash, gap, dot, gap],
        7 => &[14., gap, dash, gap],
        8 => &[14., gap, dash, gap, dash, gap],
        9 => &[3., 1.5],
        10 => &[dot, 1.5],
        11 => &[3., 1.5, dot, 1.5],
        12 => &[3., 1.5, dot, 1.5, dot, 1.5],
        13 => &[3., 1.5, 3., 1.5, dot, 1.5],
        14 => &[7., 1.5, 3., 1.5],
        15 => &[7., 1.5, 3., 1.5, 3., 1.5],
        16 => &[12., 6.],
        17 => &[dot, 6.],
        18 => &[12., 6., dot, 6.],
        19 => &[12., 6., dot, 6., dot, 6.],
        20 => &[12., 6., 12., 6., dot, 6.],
        21 => &[28., 6., 12., 6.],
        22 => &[28., 6., 12., 6., 12., 6.],
        23 => &[dot, dot],
        _ => &[],
    };
    units.iter().map(|unit| unit * width.max(1.)).collect()
}

/// A literal color, independent of the document palette.
fn direct(v: &str) -> Option<Color> {
    let v = v.trim();
    if v.starts_with('#') || v.starts_with("rgb(") {
        return color(v);
    }
    let rgb = v.strip_prefix("RGB(")?;
    if rgb.len() > 64 {
        return None;
    }
    color(&format!("rgb({rgb}"))
}

impl Sheet<'_, '_> {
    pub fn field_value(&self, row: u32) -> Option<&str> {
        listed(&self.sections, "Field", row, "Value")
    }
}

/// A value as Visio writes it, in inches or without a unit.
pub(super) fn number(v: &str) -> Option<f64> {
    let v = v.trim();
    let n = v
        .parse()
        .ok()
        .or_else(|| num(v).ok().map(|v| f64::from(v) / DPI))?;
    (f64::is_finite(n) && n.abs() <= 1e6).then_some(n)
}

/// What a formula like `Width*0.5` or `Sheet.5!Height*1` gives here. Others are
/// not calculated: the value that is written with them stays.
fn product(formula: &str, names: &Names) -> Option<f64> {
    let formula = formula.trim();
    let formula = formula
        .strip_prefix("GUARD(")
        .and_then(|f| f.strip_suffix(')'))
        .unwrap_or(formula);
    if !formula.contains("Width") && !formula.contains("Height") {
        return None;
    }
    let mut out = 1.;
    for factor in formula.split('*') {
        let factor = factor.trim();
        out *= match factor.split_once('!') {
            Some((sheet, name)) => {
                let (size, ids) = names.holder?;
                ids.contains(&sheet.strip_prefix("Sheet.")?).then_some(())?;
                match name {
                    "Width" => size.0,
                    "Height" => size.1,
                    _ => return None,
                }
            }
            None => match factor {
                "Width" => names.size.0?,
                "Height" => names.size.1?,
                _ => factor.parse().ok()?,
            },
        };
    }
    out.is_finite().then_some(out)
}
