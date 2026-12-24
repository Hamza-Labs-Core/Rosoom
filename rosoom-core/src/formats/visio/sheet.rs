// SPDX-License-Identifier: MPL-2.0
//! What a shape says about itself, its master for it, and the style sheets for
//! both.
use super::*;
use roxmltree::NodeId;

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
    chain: Vec<(Node<'a, 'b>, &'a HashMap<String, String>)>,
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
}

struct Master<'a, 'b> {
    kept: &'a Kept<'b>,
    rels: &'a HashMap<String, String>,
}

pub(super) struct Style<'a> {
    cells: Cells<'a>,
    sections: Sections<'a>,
    based_on: [Option<&'a str>; 3],
}

const LINE: usize = 0;
const FILL: usize = 1;
const TEXT: usize = 2;
const STYLES: [&str; 3] = ["LineStyle", "FillStyle", "TextStyle"];

pub(super) type Styles<'a> = HashMap<&'a str, Style<'a>>;
/// The part of each master, by its number.
pub(super) type Masters<'a> = HashMap<&'a str, &'a str>;
pub(super) type Links = HashMap<String, HashMap<String, String>>;

/// The masters and the style sheets of a file.
pub(super) struct Book<'a, 'b> {
    pub masters: &'a Masters<'a>,
    pub styles: &'a Styles<'a>,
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
        Self {
            doc,
            root,
            shapes,
            size,
            masters,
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
    let sheets = doc.into_iter().flat_map(|doc| doc.descendants());
    let mut out = Styles::new();
    for sheet in sheets.filter(|n| tag(*n) == "StyleSheet") {
        let (mut cells, mut sections) = Default::default();
        merge(sheet, false, &mut cells, &mut sections, &mut 0);
        if let Some(id) = field(sheet, "ID") {
            let based_on = STYLES.map(|key| field(sheet, key));
            let style = Style {
                cells,
                sections,
                based_on,
            };
            out.insert(id, style);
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
        let known = |cells: &Cells<'a>| Some(cells.get(key)?.v).filter(|v| *v != "Themed");
        known(&sheet.cells).or_else(|| self.style(sheet, kind, |style| known(&style.cells)))
    }

    /// Whether the color inside a shape is one of its theme, which is not read.
    fn has_theme_color(&self, sheet: &Sheet<'a, 'b>) -> bool {
        let said = |cells: &Cells<'a>| cells.get("FillForegnd").map(|c| c.v);
        let v = said(&sheet.cells).or_else(|| self.style(sheet, FILL, |s| said(&s.cells)));
        v == Some("Themed")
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
        let radius = self.styled(sheet, LINE, "Rounding").and_then(number);
        radius.unwrap_or(0.)
    }

    /// Whether the text hides what is behind its letters.
    pub fn text_covers(&self, sheet: &Sheet<'a, 'b>) -> bool {
        let color = self.styled(sheet, TEXT, "TextBkgnd");
        color.is_some_and(|v| number(v) != Some(0.))
    }

    /// The same for the letters or the lines of a text.
    fn lettered(
        &self,
        sheet: &Sheet<'a, 'b>,
        section: &'static str,
        row: u32,
        key: &str,
    ) -> Option<&'a str> {
        let find = |sections: &Sections<'a>, row: u32| {
            // The first one with this name, without a look at the others.
            let mut found = sections.range((section, 0)..).inspect(|_| looked());
            let (_, section) = found.next().filter(|((name, _), _)| *name == section)?;
            Some(section.rows.get(&row)?.cells.get(key)?.v)
        };
        let known = |v: &&str| *v != "Themed";
        find(&sheet.sections, row).filter(known).or_else(|| {
            let read = |style: &Style<'a>| find(&style.sections, 0).filter(known);
            self.style(sheet, TEXT, read)
        })
    }

    fn style(
        &self,
        sheet: &Sheet<'a, 'b>,
        kind: usize,
        read: impl Fn(&Style<'a>) -> Option<&'a str>,
    ) -> Option<&'a str> {
        let mut id = sheet.styles[kind];
        for _ in 0..16 {
            let style = self.styles.get(id?)?;
            if let Some(v) = read(style) {
                return Some(v);
            }
            id = style.based_on[kind];
        }
        None
    }

    pub fn stroke(&self, sheet: &Sheet<'a, 'b>) -> Option<Stroke> {
        let get = |key| self.styled(sheet, LINE, key);
        let arrow = |key| get(key).and_then(number).is_some_and(|v| v != 0.);
        if get("LinePattern").and_then(number) == Some(0.) {
            return None;
        }
        let mut stroke = Stroke {
            color: get("LineColor").and_then(ink).unwrap_or(INK),
            start_arrow: arrow("BeginArrow"),
            end_arrow: arrow("EndArrow"),
            ..Default::default()
        };
        if let Some(width) = get("LineWeight").and_then(number) {
            stroke.width = ((width * DPI) as f32).clamp(0.25, 512.);
        }
        Some(stroke)
    }

    pub fn fill(&self, sheet: &Sheet<'a, 'b>) -> Option<Fill> {
        let get = |key| self.styled(sheet, FILL, key);
        if get("FillPattern").and_then(number) == Some(0.) {
            return None;
        }
        let mut color = get("FillForegnd").and_then(ink).unwrap_or([255; 4]);
        if let Some(clear) = get("FillForegndTrans").and_then(number) {
            color[3] = ((1. - clear.clamp(0., 1.)) * 255.).round() as u8;
        }
        (color[3] > 0).then_some(Fill::Solid(color))
    }

    /// How a text looks: its first letters and its first line say it.
    pub fn label(&self, sheet: &Sheet<'a, 'b>, text: Node) -> TextBox {
        let first = |mark: &str| {
            text.children()
                .take_while(|n| !n.is_text())
                .find(|n| tag(*n) == mark)
                .and_then(|n| field(n, "IX")?.parse().ok())
                .unwrap_or(0)
        };
        let (letters, line) = (first("cp"), first("pp"));
        let letter = |key| self.lettered(sheet, "Character", letters, key);
        let line = |key| {
            self.lettered(sheet, "Paragraph", line, key)
                .and_then(number)
        };
        let space = |key| self.styled(sheet, TEXT, key).and_then(number);
        let style = letter("Style").and_then(number).unwrap_or(0.) as u32;
        let margin = |key| space(key).map_or(0., |v| (v * DPI).clamp(0., 1000.) as f32);
        let mut color = letter("Color").and_then(ink).unwrap_or(INK);
        // White is drawn for a color of the theme, and light letters on it
        // could not be read.
        let light = color[..3].iter().map(|v| u32::from(*v)).sum::<u32>() > 3 * 160;
        if light && self.has_theme_color(sheet) && self.fill(sheet).is_some() {
            color = INK;
        }
        TextBox {
            align: match line("HorzAlign") {
                Some(0.) => Align::Left,
                Some(2.) => Align::Right,
                _ => Align::Center,
            },
            anchor: match space("VerticalAlign") {
                Some(0.) => Anchor::Top,
                Some(2.) => Anchor::Bottom,
                _ => Anchor::Middle,
            },
            rtl: line("Flags").map(|v| v == 1.),
            insets: ["LeftMargin", "TopMargin", "RightMargin", "BottomMargin"].map(margin),
            size: letter("Size")
                .and_then(number)
                .map_or(16., |v| (v * DPI) as f32)
                .clamp(1., 512.),
            color,
            bold: style & 1 != 0,
            italic: style & 2 != 0,
            underline: style & 4 != 0,
            ..Default::default()
        }
    }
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
        if !matches!(name, "Geometry" | "Character" | "Paragraph") {
            continue;
        }
        let key = (name, index(section).unwrap_or(0));
        if gone(section) {
            sections.remove(&key);
            continue;
        }
        let known = sections.entry(key).or_default();
        read(&mut known.cells, section, work);
        let mut next = 1;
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

/// `#RRGGBB`, or the number of a color.
fn ink(v: &str) -> Option<Color> {
    let v = v.trim();
    if v.starts_with('#') {
        return color(v);
    }
    let [_, r, g, b] = COLORS.get(v.parse::<usize>().ok()?)?.to_be_bytes();
    Some([r, g, b, 255])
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
