// SPDX-License-Identifier: MPL-2.0
//! Drawings that Visio itself saved, compared with the XML inside them. The
//! XML is read here a second time and in another way: only the values that
//! Visio wrote are used, no formula. `data/visio/README.md` tells where the
//! files are from.
use rosoom_core::*;
use roxmltree::{Document as Xml, Node};
use std::{
    collections::{BTreeMap, HashMap},
    io::{Cursor, Read},
};

#[path = "support/vsdx.rs"]
mod vsdx;
use vsdx::{Drawing, cells, outline, shape};

type P = (f64, f64);
/// Shapes with an outline, lines, and texts that can be seen on a page.
type Counts = (usize, usize, usize);

const FILES: &[(&str, &[u8], &[Counts])] = &[
    (
        "connectors",
        include_bytes!("data/visio/connectors.vsdx"),
        &[(3, 2, 3), (3, 2, 5), (10, 0, 4)],
    ),
    (
        "groups",
        include_bytes!("data/visio/groups.vsdx"),
        &[(9, 2, 13), (0, 0, 0), (3, 0, 3)],
    ),
    (
        "houses",
        include_bytes!("data/visio/houses.vsdx"),
        &[(8, 0, 4)],
    ),
    (
        "labeled-lines",
        include_bytes!("data/visio/labeled-lines.vsdx"),
        &[(1, 2, 3)],
    ),
    (
        "nested-groups",
        include_bytes!("data/visio/nested-groups.vsdx"),
        &[(5, 0, 8)],
    ),
    (
        "router",
        include_bytes!("data/visio/router.vsdx"),
        &[(4, 0, 4)],
    ),
    (
        "title-and-star",
        include_bytes!("data/visio/title-and-star.vsdx"),
        &[(3, 0, 3)],
    ),
    (
        "turned",
        include_bytes!("data/visio/turned.vsdx"),
        &[(4, 0, 4), (0, 0, 0), (1, 0, 1)],
    ),
];

/// The parts of a file, and the parts that each of them links to.
struct Package {
    texts: HashMap<String, String>,
}
impl Package {
    fn open(bytes: &[u8]) -> Self {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut texts = HashMap::new();
        for at in 0..zip.len() {
            let mut part = zip.by_index(at).unwrap();
            let name = part.name().unwrap().into_owned();
            if name.starts_with("visio/") && (name.ends_with(".xml") || name.ends_with(".rels")) {
                let mut text = String::new();
                part.read_to_string(&mut text).unwrap();
                texts.insert(name, text);
            }
        }
        Self { texts }
    }
    fn docs(&self) -> HashMap<&str, Xml<'_>> {
        self.texts
            .iter()
            .map(|(name, text)| (name.as_str(), Xml::parse(text).unwrap()))
            .collect()
    }
}
fn attribute<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}
fn all<'a, 'b>(node: Node<'a, 'b>, name: &'static str) -> impl Iterator<Item = Node<'a, 'b>> {
    node.children().filter(move |n| n.tag_name().name() == name)
}
/// The part that a page or a master of a list is in.
fn part<'a, 'b>(docs: &'a HashMap<&str, Xml<'b>>, folder: &str, entry: Node) -> Node<'a, 'b> {
    let id = attribute(all(entry, "Rel").next().unwrap(), "id").unwrap();
    let links = &docs[format!("visio/{folder}/_rels/{folder}.xml.rels").as_str()];
    let link = all(links.root_element(), "Relationship").find(|n| n.attribute("Id") == Some(id));
    let target = link.unwrap().attribute("Target").unwrap();
    docs[format!("visio/{folder}/{target}").as_str()].root_element()
}
fn add_cells<'a>(node: Node<'a, '_>, to: &mut Cells<'a>) {
    for cell in all(node, "Cell") {
        if let (Some(name), Some(value)) = (cell.attribute("N"), cell.attribute("V")) {
            to.insert(name, value);
        }
    }
}

type Cells<'a> = HashMap<&'a str, &'a str>;
/// The kind of each row and its values.
type Rows<'a> = BTreeMap<u32, (&'a str, Cells<'a>)>;

/// What a shape says, over what its shape in the master says.
#[derive(Default)]
struct Sheet<'a> {
    cells: Cells<'a>,
    outlines: BTreeMap<u32, (Cells<'a>, Rows<'a>)>,
    text: String,
}
impl<'a> Sheet<'a> {
    fn add(&mut self, node: Node<'a, '_>) {
        add_cells(node, &mut self.cells);
        if let Some(text) = all(node, "Text").next() {
            self.text = text.descendants().filter_map(letters).collect();
        }
        let index = |n: Node| n.attribute("IX").unwrap().parse::<u32>().unwrap();
        for section in all(node, "Section").filter(|n| n.attribute("N") == Some("Geometry")) {
            let (flags, rows) = self.outlines.entry(index(section)).or_default();
            add_cells(section, flags);
            for row in all(section, "Row") {
                if row.attribute("Del") == Some("1") {
                    rows.remove(&index(row));
                    continue;
                }
                let known = rows.entry(index(row)).or_default();
                if let Some(kind) = row.attribute("T").filter(|kind| *kind != known.0) {
                    *known = (kind, HashMap::new());
                }
                add_cells(row, &mut known.1);
            }
        }
    }
    fn get(&self, key: &str, default: f64) -> f64 {
        let value = self.cells.get(key);
        value.map_or(default, |v| v.parse().unwrap())
    }
    fn is_on(&self, key: &str) -> bool {
        self.cells.get(key) == Some(&"1")
    }
}
fn letters(n: Node) -> Option<String> {
    let text = n.is_text().then(|| n.text()).flatten()?;
    // The reader begins a line for each paragraph, so spaces say nothing.
    Some(text.split_whitespace().collect())
}

/// What a page has to show, in pixels.
#[derive(Default)]
struct Wanted {
    /// Points that are on the outline of each shape, and how far from it a
    /// rounded corner can be.
    shapes: Vec<(Vec<P>, f64)>,
    /// Where each line begins and ends.
    lines: Vec<(P, P)>,
    /// Each text and the middle of its place.
    texts: Vec<(String, P)>,
}

struct Walk<'a, 'b> {
    masters: HashMap<&'a str, Node<'a, 'b>>,
    wanted: Wanted,
}
impl<'a, 'b> Walk<'a, 'b> {
    fn shape(&mut self, node: Node<'a, 'b>, master: Option<&'a str>, to_page: &dyn Fn(P) -> P) {
        if node.attribute("Del") == Some("1") {
            return;
        }
        let master = node.attribute("Master").or(master);
        let mut sheet = Sheet::default();
        if let Some(root) = master.and_then(|id| self.masters.get(id)) {
            let mut shapes = root
                .descendants()
                .filter(|n| n.tag_name().name() == "Shape");
            let base = match node.attribute("MasterShape") {
                Some(id) => shapes.find(|n| n.attribute("ID") == Some(id)),
                None => shapes.next().filter(|_| node.has_attribute("Master")),
            };
            if let Some(base) = base {
                sheet.add(base);
            }
        }
        sheet.add(node);
        let (w, h) = (sheet.get("Width", 0.), sheet.get("Height", 0.));
        let pin = (sheet.get("PinX", 0.), sheet.get("PinY", 0.));
        let about = (sheet.get("LocPinX", w / 2.), sheet.get("LocPinY", h / 2.));
        let (sin, cos) = sheet.get("Angle", 0.).sin_cos();
        let sign = |key: &str| if sheet.is_on(key) { -1. } else { 1. };
        let (across, down) = (sign("FlipX"), sign("FlipY"));
        let place = |(x, y): P| {
            let (x, y) = ((x - about.0) * across, (y - about.1) * down);
            to_page((pin.0 + x * cos - y * sin, pin.1 + x * sin + y * cos))
        };
        let mut points = vec![];
        for (flags, rows) in sheet.outlines.values() {
            if flags.get("NoShow") == Some(&"1") {
                continue;
            }
            for (kind, cells) in rows.values() {
                let point = |x: &str, y: &str| -> P {
                    (cells[x].parse().unwrap(), cells[y].parse().unwrap())
                };
                match *kind {
                    "Ellipse" => points.extend([place(point("A", "B")), place(point("C", "D"))]),
                    kind => {
                        let (x, y) = point("X", "Y");
                        let part = kind.starts_with("Rel");
                        points.push(place(if part { (x * w, y * h) } else { (x, y) }));
                    }
                }
            }
        }
        let clear = |key: &str| sheet.cells.get(key) == Some(&"0");
        let seen = points.len() > 1 && !(clear("LinePattern") && clear("FillPattern"));
        if sheet.cells.contains_key("BeginX") {
            let end = |x, y| to_page((sheet.get(x, 0.), sheet.get(y, 0.)));
            self.wanted
                .lines
                .push((end("BeginX", "BeginY"), end("EndX", "EndY")));
        } else if seen {
            // An arc is nearer to its corner than this in a right angle.
            let cut = sheet.get("Rounding", 0.) * 96. * (2_f64.sqrt() - 1.);
            self.wanted.shapes.push((points, cut));
        }
        if !sheet.text.is_empty() && !sheet.is_on("HideText") {
            let (tw, th) = (sheet.get("TxtWidth", w), sheet.get("TxtHeight", h));
            let (sin, cos) = sheet.get("TxtAngle", 0.).sin_cos();
            let x = tw / 2. - sheet.get("TxtLocPinX", tw / 2.);
            let y = th / 2. - sheet.get("TxtLocPinY", th / 2.);
            let middle = place((
                sheet.get("TxtPinX", w / 2.) + x * cos - y * sin,
                sheet.get("TxtPinY", h / 2.) + x * sin + y * cos,
            ));
            self.wanted.texts.push((sheet.text.clone(), middle));
        }
        for child in all(node, "Shapes").flat_map(|n| all(n, "Shape")) {
            self.shape(child, master, &place);
        }
    }
}
fn wanted(bytes: &[u8]) -> Vec<Wanted> {
    let package = Package::open(bytes);
    let docs = package.docs();
    let masters = docs.get("visio/masters/masters.xml");
    let masters: HashMap<_, _> = masters
        .into_iter()
        .flat_map(|list| all(list.root_element(), "Master"))
        .map(|n| (n.attribute("ID").unwrap(), part(&docs, "masters", n)))
        .collect();
    let list = docs["visio/pages/pages.xml"].root_element();
    all(list, "Page")
        .map(|page| {
            let mut sheet = HashMap::new();
            add_cells(all(page, "PageSheet").next().unwrap(), &mut sheet);
            let get = |key: &str| sheet[key].parse::<f64>().unwrap();
            assert_eq!(get("PageScale"), get("DrawingScale"));
            let height = get("PageHeight");
            let mut walk = Walk {
                masters: masters.clone(),
                wanted: Wanted::default(),
            };
            let root = part(&docs, "pages", page);
            for shape in all(root, "Shapes").flat_map(|n| all(n, "Shape")) {
                walk.shape(shape, None, &|(x, y)| (x * 96., (height - y) * 96.));
            }
            walk.wanted
        })
        .collect()
}

/// Every straight piece of what is drawn.
fn pieces(shape: &Shape) -> Vec<(P, P)> {
    use usvg::tiny_skia_path::{PathSegment::*, Point};
    let double = |p: Point| (f64::from(p.x), f64::from(p.y));
    let mut out = vec![];
    let (mut first, mut at) = ((0., 0.), (0., 0.));
    for segment in shape.path.segments() {
        let (a, b, end) = match segment {
            MoveTo(p) => {
                (first, at) = (double(p), double(p));
                continue;
            }
            LineTo(p) => (at, double(p), double(p)),
            CubicTo(a, b, c) => (double(a), double(b), double(c)),
            QuadTo(..) => panic!("not made here"),
            Close => (at, first, first),
        };
        let from = at;
        for i in 1..=32 {
            let t = f64::from(i) / 32.;
            let s = 1. - t;
            let mix = |p: f64, a: f64, b: f64, c: f64| {
                p * s * s * s + 3. * a * s * s * t + 3. * b * s * t * t + c * t * t * t
            };
            let next = (mix(from.0, a.0, b.0, end.0), mix(from.1, a.1, b.1, end.1));
            out.push((at, next));
            at = next;
        }
    }
    out
}
fn apart(a: P, b: P) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}
fn from_piece(p: P, (a, b): (P, P)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let long = dx * dx + dy * dy;
    let t = if long > 0. {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / long).clamp(0., 1.)
    } else {
        0.
    };
    apart(p, (a.0 + t * dx, a.1 + t * dy))
}
/// Every text, and the middle of its box on the page.
fn texts(items: &[Item], place: Transform, out: &mut Vec<(String, P)>) {
    for item in items {
        match item {
            Item::Text(text) => {
                let (x, y) = text.bounds.center();
                let mut p = usvg::tiny_skia_path::Point::from_xy(x, y);
                place.map_point(&mut p);
                let letters = text.text.split_whitespace().collect();
                out.push((letters, (f64::from(p.x), f64::from(p.y))));
            }
            Item::Group {
                transform, items, ..
            } => texts(items, place.pre_concat(*transform), out),
            _ => {}
        }
    }
}

/// Half a pixel of the page. Curves are drawn a little inside themselves.
const NEAR: f64 = 0.5;

#[test]
fn drawings_from_visio_show_what_their_xml_says() {
    for (name, bytes, counts) in FILES {
        compare(name, bytes, counts);
    }
}

/// Figures whose parts are only named on the page and drawn in the master, with
/// a text that is hidden, and lines that jump over another one.
#[test]
fn figures_from_a_master_show_what_their_xml_says() {
    let head = outline(
        0,
        &[],
        &[("Ellipse", &["0.15", "0.15", "0.3", "0.15", "0.15", "0.3"])],
    );
    let body = outline(
        0,
        &[("NoFill", "1")],
        &[
            ("MoveTo", &["0.25", "0.65"]),
            ("LineTo", &["0.25", "0.25"]),
            ("MoveTo", &["0", "0.5"]),
            ("LineTo", &["0.5", "0.5"]),
            ("MoveTo", &["0", "0"]),
            ("ArcTo", &["0.5", "0", "0.25"]),
        ],
    );
    let hidden = cells(&[("HideText", "1")]) + "<Text>M1</Text>";
    let parts = [
        shape("ID='6' Type='Shape'", (0.25, 0.8), (0.3, 0.3), &head),
        shape("ID='7' Type='Shape'", (0.25, 0.325), (0.5, 0.65), &body),
        shape("ID='8' Type='Shape'", (0.25, 0.5), (0.1, 0.1), &hidden),
    ];
    let below = cells(&[
        ("TxtPinX", "0.25"),
        ("TxtPinY", "-0.2"),
        ("TxtWidth", "1.5"),
        ("TxtHeight", "0.3"),
        ("TxtLocPinX", "0.75"),
        ("TxtLocPinY", "0.15"),
    ]);
    let figure = shape(
        "ID='5' Type='Group'",
        (0.25, 0.5),
        (0.5, 1.),
        &format!("{below}<Shapes>{}</Shapes>", parts.concat()),
    );
    let oval = shape(
        "ID='5' Type='Shape'",
        (1., 0.5),
        (2., 1.),
        &outline(0, &[], &[("Ellipse", &["1", "0.5", "2", "0.5", "1", "1"])]),
    );
    let put = |id: u32, x: f64, more: &str, text: &str| {
        let parts: String = (6..9)
            .map(|part| {
                let id = id + part;
                format!("<Shape ID='{id}' Type='Shape' MasterShape='{part}'/>")
            })
            .collect();
        shape(
            &format!("ID='{id}' Type='Group' Master='1'"),
            (x, 5.),
            (0.5, 1.),
            &format!("{more}<Text>{text}</Text><Shapes>{parts}</Shapes>"),
        )
    };
    let case = |id: u32, y: f64, text: &str| {
        let head = format!("ID='{id}' Type='Shape' Master='2'");
        shape(&head, (5., y), (2., 1.), &format!("<Text>{text}</Text>"))
    };
    let line = |id: u32, from: P, to: P| {
        let ends = [
            ("BeginX", from.0),
            ("BeginY", from.1),
            ("EndX", to.0),
            ("EndY", to.1),
        ];
        let ends: String = ends
            .iter()
            .map(|(name, v)| format!("<Cell N='{name}' V='{v}'/>"))
            .collect();
        let long = (to.0 - from.0).to_string();
        let rows = outline(
            0,
            &[("NoFill", "1")],
            &[
                ("MoveTo", &["0", "0"]),
                ("LineTo", &["0.5", "0"]),
                ("EllipticalArcTo", &["0.7", "0", "0.6", "0.1", "0", "1"]),
                ("LineTo", &[&long, "0"]),
            ],
        );
        let middle = ((from.0 + to.0) / 2., from.1);
        shape(
            &format!("ID='{id}' Type='Shape'"),
            middle,
            (to.0 - from.0, 0.),
            &(ends + &rows),
        )
    };
    let shapes = [
        put(20, 1.5, "", "Reader"),
        put(
            40,
            8.5,
            &cells(&[("FlipX", "1"), ("Angle", "0.2")]),
            "أمين المكتبة",
        ),
        case(60, 5., "Borrow a book"),
        case(61, 3., "Return a book"),
        line(70, (2., 5.), (4., 5.)),
        line(71, (6., 5.), (8., 5.)),
    ];
    let sheet = cells(&[
        ("PageWidth", "10"),
        ("PageHeight", "10"),
        ("PageScale", "1"),
        ("DrawingScale", "1"),
    ]);
    let bytes = Drawing::default()
        .master(1, &figure)
        .master(2, &oval)
        .page("ID='0' Name='Library'", &sheet, &shapes.concat())
        .write();
    compare("figures", &bytes, &[(6, 2, 4)]);
}

fn compare(name: &str, bytes: &[u8], counts: &[Counts]) {
    let doc = parse(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(doc.unshown, [], "{name}: something is left out");
    let wanted = wanted(bytes);
    let found: Vec<Counts> = wanted
        .iter()
        .map(|w| (w.shapes.len(), w.lines.len(), w.texts.len()))
        .collect();
    assert_eq!(found, counts, "{name}: the XML");
    assert_eq!(doc.pages.len(), counts.len(), "{name}: pages");
    for (at, (page, wanted)) in doc.pages.iter().zip(&wanted).enumerate() {
        let here = format!("{name}, page {}", at + 1);
        check_shapes(&here, page, wanted);
        check_lines(&here, page, wanted);
        check_texts(&here, page, wanted);
    }
}

/// Each shape of the file is drawn where its rows say, and nothing else is.
fn check_shapes(here: &str, page: &Page, wanted: &Wanted) {
    let drawn: Vec<_> = page
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Shape(shape) => Some(pieces(shape)),
            _ => None,
        })
        .collect();
    let mut known = vec![false; drawn.len()];
    for (at, (points, cut)) in wanted.shapes.iter().enumerate() {
        let distance = |pieces: &Vec<(P, P)>, p: P| {
            let all = pieces.iter().map(|piece| from_piece(p, *piece));
            all.fold(f64::MAX, f64::min)
        };
        let mut missing = points.clone();
        for (pieces, known) in drawn.iter().zip(&mut known) {
            let before = missing.len();
            missing.retain(|p| distance(pieces, *p) > NEAR + cut);
            *known |=
                missing.len() < before || points.iter().all(|p| distance(pieces, *p) <= NEAR + cut);
        }
        assert!(
            missing.is_empty(),
            "{here}: shape {at} is not drawn through {missing:?}"
        );
    }
    assert!(
        known.iter().all(|known| *known),
        "{here}: something is drawn that is not in the file: {known:?}"
    );
}

/// Each line runs from its begin to its end.
fn check_lines(here: &str, page: &Page, wanted: &Wanted) {
    let mut drawn: Vec<(P, P)> = page
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Connector { points, .. } => {
                let double = |p: &(f32, f32)| (f64::from(p.0), f64::from(p.1));
                Some((double(points.first()?), double(points.last()?)))
            }
            _ => None,
        })
        .collect();
    assert_eq!(drawn.len(), wanted.lines.len(), "{here}: lines");
    for line in &wanted.lines {
        let same = |d: &(P, P)| apart(d.0, line.0) <= NEAR && apart(d.1, line.1) <= NEAR;
        let at = drawn.iter().position(same);
        let at = at.unwrap_or_else(|| panic!("{here}: no line {line:?} in {drawn:?}"));
        drawn.swap_remove(at);
    }
}

/// Each text is there once, and in its place.
fn check_texts(here: &str, page: &Page, wanted: &Wanted) {
    let mut drawn = vec![];
    texts(&page.items, Transform::identity(), &mut drawn);
    assert_eq!(drawn.len(), wanted.texts.len(), "{here}: texts {drawn:?}");
    for (text, middle) in &wanted.texts {
        let same = |d: &(String, P)| d.0 == *text && apart(d.1, *middle) <= NEAR;
        let at = drawn.iter().position(same);
        let at = at.unwrap_or_else(|| panic!("{here}: no {text:?} at {middle:?} in {drawn:?}"));
        drawn.swap_remove(at);
    }
}
