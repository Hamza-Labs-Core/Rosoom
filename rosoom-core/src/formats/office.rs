// SPDX-License-Identifier: MPL-2.0
use super::*;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
};

/// Parts of one package. Every page, master and picture is a part.
const PARTS: usize = 20_000;
/// Bytes of a package that are unpacked at all.
const UNPACKED: usize = 256 * 1024 * 1024;

/// The parts of a package. Each one is unpacked when it is needed.
pub(crate) struct Package<'p> {
    zip: RefCell<zip::ZipArchive<Cursor<&'p [u8]>>>,
    /// Where each part is, and how large it says it is.
    parts: BTreeMap<String, (usize, usize)>,
    left: Cell<usize>,
}

/// Why a part cannot be used.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Unread {
    Damaged,
    /// Larger than a part can be, or than what is left for the whole file.
    Large {
        together: bool,
    },
}

impl<'p> Package<'p> {
    pub fn open(bytes: &'p [u8]) -> Result<Self> {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
        ensure!(zip.len() <= PARTS, crate::TOO_MANY_PARTS);
        ensure!(!zip.has_duplicate_names(), "duplicate ZIP entry");
        ensure!(!zip.has_overlapping_entries()?, "overlapping ZIP parts");
        let mut parts = BTreeMap::new();
        for at in 0..zip.len() {
            let f = zip.by_index_raw(at)?;
            let name = f.name()?.into_owned();
            ensure!(
                f.enclosed_name().is_some()
                    && !name.contains(['\\', ':'])
                    && !name.split('/').any(|x| x == "..")
                    && !f.is_symlink(),
                "unsafe entry"
            );
            let size = usize::try_from(f.size()).unwrap_or(usize::MAX);
            parts.insert(name, (at, size));
        }
        Ok(Self {
            zip: RefCell::new(zip),
            parts,
            left: Cell::new(UNPACKED),
        })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.parts.keys().map(String::as_str)
    }

    pub fn read(&self, name: &str, most: usize) -> Result<Vec<u8>, Unread> {
        let (at, size) = *self.parts.get(name).ok_or(Unread::Damaged)?;
        if size > most {
            return Err(Unread::Large { together: false });
        }
        let left = self.left.get().checked_sub(size);
        self.left.set(left.ok_or(Unread::Large { together: true })?);
        self.unpack(at, size).map_err(|_| Unread::Damaged)
    }

    fn unpack(&self, at: usize, size: usize) -> Result<Vec<u8>> {
        let mut zip = self.zip.borrow_mut();
        let mut f = zip.by_index_raw(at)?;
        // A claimed compressed length may include padding or central directory bytes.
        let declared = f.compressed_size();
        let data = match f.compression() {
            zip::CompressionMethod::Stored => {
                ensure!(declared == size as u64, "stored size");
                read_limit(&mut f, size)?
            }
            zip::CompressionMethod::Deflated => {
                let mut decoder = flate2::read::DeflateDecoder::new(&mut f);
                let data = read_limit(&mut decoder, size)?;
                ensure!(decoder.total_in() == declared, "compressed size");
                data
            }
            _ => bail!("unsupported compression"),
        };
        ensure!(
            data.len() == size && crc32fast::hash(&data) == f.crc32(),
            "ZIP checksum or size"
        );
        Ok(data)
    }
}

pub(super) fn has_opc_macros(files: &Package) -> bool {
    if files.names().any(|name| {
        let lower = name.to_ascii_lowercase();
        lower.ends_with("vbaproject.bin")
            || lower.ends_with("vbadata.xml")
            || lower.contains("/vba/")
    }) {
        return true;
    }
    files
        .read("[Content_Types].xml", XML_LIMIT)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .is_some_and(|xml| {
            xml.to_ascii_lowercase()
                .contains("application/vnd.ms-office.vbaproject")
        })
}

pub fn package(d: &mut Document, bytes: &[u8]) -> Result<()> {
    let files = Package::open(bytes)?;
    if let Some(copy) = super::odg::own_copy(&files)
        && let Ok(session) = crate::edit::DiagramSession::from_drawio(copy.as_bytes())
    {
        return super::push_session(d, &session);
    }
    let has_masters = files.names().any(|n| n == "visio/masters/masters.xml");
    let drawing = files.names().any(|n| {
        visio::is_page(n)
            || n == "visio/pages/pages.xml"
            || (n == "visio/document.xml" && !has_masters)
    });
    let mut names: Vec<_> = files
        .names()
        .filter(|name| *name == "content.xml" || name.ends_with(".rels"))
        .collect();
    names.sort_by_key(|name| (name.len(), *name));
    for name in names {
        let read = files.read(name, XML_LIMIT);
        let read = read.map_err(|why| anyhow::anyhow!("{name}: {why:?}"));
        let done = read.and_then(|data| {
            let text = String::from_utf8(data)?;
            let doc = xml(&text)?;
            match name {
                "content.xml" => odf(d, doc.root_element()),
                _ => external(d, doc.root_element()),
            }
        });
        // A damaged part of a Visio drawing does not stop the others.
        if !drawing {
            done?;
        }
    }
    if drawing {
        visio::load(d, &files)?;
    }
    Ok(())
}
fn external(d: &mut Document, root: Node) -> Result<()> {
    for r in root
        .descendants()
        .filter(|n| field(*n, "TargetMode") == Some("External"))
    {
        if let Some(t) = field(r, "Target") {
            ensure!(d.external.len() < 1024 && t.len() < 4096, "external limit");
            d.external.push(t.into())
        }
    }
    Ok(())
}
fn find<'a, 'b>(n: Node<'a, 'b>, k: &str) -> Option<Node<'a, 'b>> {
    n.descendants().find(|c| tag(*c) == k)
}
fn text(n: Node) -> String {
    let mut out = String::new();
    for c in n.descendants() {
        if c.is_text() {
            out.push_str(c.text().unwrap_or(""))
        } else if matches!(tag(c), "p" | "pp" | "br" | "line-break")
            && !out.is_empty()
            && !out.ends_with('\n')
        {
            out.push('\n')
        }
    }
    out
}
fn odf_transform(n: Node) -> Result<Transform> {
    let mut t = Transform::identity();
    for parent in n.ancestors() {
        if let Some(spec) = field(parent, "transform") {
            for cmd in spec.split(')') {
                let Some((op, args)) = cmd.split_once('(') else {
                    continue;
                };
                let v = args
                    .split(|c: char| c == ',' || c.is_whitespace())
                    .filter(|s| !s.is_empty())
                    .map(num)
                    .collect::<Result<Vec<_>>>()?;
                let a = match (op.trim(), v.as_slice()) {
                    ("rotate", [r]) => Transform::from_rotate(-r.to_degrees()),
                    ("translate", [x, y]) => Transform::from_translate(*x, *y),
                    ("translate", [x]) => Transform::from_translate(*x, 0.),
                    ("scale", [x, y]) => Transform::from_scale(*x, *y),
                    ("scale", [x]) => Transform::from_scale(*x, *x),
                    ("matrix", [a, b, c, d, x, y]) => Transform::from_row(*a, *b, *c, *d, *x, *y),
                    _ => continue,
                };
                t = a.pre_concat(t);
            }
        }
    }
    ensure!(
        t.is_valid() && max_scale(t) <= 10000. && t.tx.abs() <= 100000. && t.ty.abs() <= 100000.,
        "ODF transform"
    );
    Ok(t)
}
fn map(t: Transform, (x, y): (f32, f32)) -> (f32, f32) {
    let mut pt = usvg::tiny_skia_path::Point::from_xy(x, y);
    t.map_point(&mut pt);
    (pt.x.clamp(-100000., 100000.), pt.y.clamp(-100000., 100000.))
}
fn mapped_bounds(b: Box2, t: Transform) -> Box2 {
    let (x, y) = (b.x, b.y);
    let (r, d) = (x + b.w, y + b.h);
    let pts = [(x, y), (x, d), (r, y), (r, d)].map(|(x, y)| {
        let mut p = usvg::tiny_skia_path::Point::from_xy(x, y);
        t.map_point(&mut p);
        (p.x, p.y)
    });
    let l = pts.iter().map(|p| p.0).fold(f32::INFINITY, f32::min);
    let top = pts.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
    Box2::new(
        l,
        top,
        pts.iter().map(|p| p.0 - l).fold(0., f32::max),
        pts.iter().map(|p| p.1 - top).fold(0., f32::max),
    )
}
fn add(p: &mut Page, kind: &str, b: Box2, fill: Option<Color>, adj: &[(&str, f64)]) -> Result<()> {
    let Ok(layers) = preset(kind, b, adj) else {
        return Ok(());
    };
    for mut s in layers {
        if let Some(c) = fill
            && s.fill.is_some()
        {
            s.fill = Some(Fill::Solid(c))
        }
        p.items.push(Item::Shape(s))
    }
    ensure!(p.items.len() < 10000, "shape limit");
    Ok(())
}
pub fn odf(d: &mut Document, root: Node) -> Result<()> {
    for page in root.descendants().filter(|n| tag(*n) == "page") {
        ensure!(d.pages.len() < 64, "page limit");
        let mut p = Page::new(field(page, "name").unwrap_or("Page"), 794., 1123.);
        for n in page.descendants().filter(Node::is_element) {
            if !matches!(
                tag(n),
                "rect" | "ellipse" | "circle" | "custom-shape" | "frame" | "line" | "connector"
            ) {
                continue;
            }
            let Ok(t) = odf_transform(n) else { continue };
            let b = Box2::new(
                val(n, "x", 0.).unwrap_or(0.),
                val(n, "y", 0.).unwrap_or(0.),
                val(n, "width", 96.).unwrap_or(96.),
                val(n, "height", 48.).unwrap_or(48.),
            );
            let mapped = mapped_bounds(b, t);
            if ![mapped.x, mapped.y, mapped.x + mapped.w, mapped.y + mapped.h]
                .iter()
                .all(|v| v.abs() <= 100000.)
            {
                continue;
            }
            if let Some(url) = n
                .ancestors()
                .find(|a| tag(*a) == "a")
                .and_then(|a| field(a, "href"))
            {
                reference(d, &mut p, mapped, url, true)?
            }
            if let Some(url) = find(n, "image")
                .and_then(|a| field(a, "href"))
                .filter(|s| s.contains(':') || s.starts_with('/') || s.starts_with("../"))
            {
                reference(d, &mut p, mapped, url, false)?
            }
            let kind = match tag(n) {
                "rect" => "rect",
                "ellipse" | "circle" => "ellipse",
                "custom-shape" => match find(n, "enhanced-geometry").and_then(|g| field(g, "type"))
                {
                    Some("diamond") => "diamond",
                    Some("round-rectangle") => "roundRect",
                    Some("right-arrow") => "rightArrow",
                    _ => "rect",
                },
                "frame" => {
                    if let Some(t) = find(n, "text-box") {
                        label(&mut p, mapped, &text(t), 16.)?
                    }
                    continue;
                }
                "line" | "connector" => {
                    p.items.push(Item::Connector {
                        points: vec![
                            map(
                                t,
                                (
                                    val(n, "x1", 0.).unwrap_or(0.),
                                    val(n, "y1", 0.).unwrap_or(0.),
                                ),
                            ),
                            map(
                                t,
                                (
                                    val(n, "x2", 0.).unwrap_or(0.),
                                    val(n, "y2", 0.).unwrap_or(0.),
                                ),
                            ),
                        ],
                        stroke: Stroke {
                            end_arrow: tag(n) == "connector",
                            ..Default::default()
                        },
                    });
                    continue;
                }
                _ => continue,
            };
            let start = p.items.len();
            if b.w <= 0. || b.h <= 0. {
                continue;
            }
            add(&mut p, kind, b, field(n, "fill-color").and_then(color), &[])?;
            p.items[start..].iter_mut().for_each(|item| {
                if let Item::Shape(s) = item
                    && let Some(path) = s.path.clone().transform(t)
                {
                    s.path = path
                }
            });
            label(&mut p, mapped, &text(n), 16.)?;
        }
        push_page(d, p)?
    }
    Ok(())
}
fn emu(n: Option<Node>, key: &str, fallback: f32) -> Result<f32> {
    let Some(v) = n.and_then(|n| field(n, key)) else {
        return Ok(fallback);
    };
    let x = v.parse::<i64>()? as f32 / 9525.;
    ensure!(x.abs() <= 100000., "EMU limit");
    Ok(x)
}
fn direct<'a, 'b>(n: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    n.children().find(|c| tag(*c) == name)
}
fn rgb(n: Node) -> Option<Color> {
    find(n, "srgbClr")
        .and_then(|n| field(n, "val"))
        .and_then(color)
}
fn marker(n: Node, key: &str) -> Option<Arrow> {
    match direct(n, key).and_then(|n| field(n, "type"))? {
        "triangle" => Some(Arrow::Triangle),
        "arrow" => Some(Arrow::Open),
        "stealth" => Some(Arrow::Stealth),
        "diamond" => Some(Arrow::Diamond),
        "oval" => Some(Arrow::Oval),
        _ => None,
    }
}
fn gradient(n: Node, b: Box2) -> Option<Fill> {
    let mut stops: Vec<_> = n
        .descendants()
        .filter(|c| tag(*c) == "gs")
        .filter_map(|c| Some(((val(c, "pos", 0.).ok()? / 100000.).clamp(0., 1.), rgb(c)?)))
        .take(256)
        .collect();
    if stops.is_empty() {
        let mut colors = n
            .descendants()
            .filter(|c| tag(*c) == "srgbClr")
            .filter_map(rgb);
        stops = vec![(0., colors.next()?), (1., colors.next()?)]
    }
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    if direct(n, "path").is_some() {
        Some(Fill::Radial {
            center: b.center(),
            radius: b.w.max(b.h) / 2.,
            stops,
        })
    } else {
        let angle = direct(n, "lin")
            .and_then(|c| field(c, "ang"))
            .and_then(|s| s.parse::<i32>().ok())
            .unwrap_or(0);
        Some(Fill::angled(b, angle as f32 / 60000., stops))
    }
}
/// Import a slide or worksheet shape fragment with its part's relationship XML.
/// Only external URL relationships become clickable.
pub fn parse_drawingml(bytes: &[u8], relationships: &[u8]) -> Result<Document> {
    let rels = xml(std::str::from_utf8(relationships)?)?;
    let mut targets = HashMap::new();
    for r in rels
        .descendants()
        .filter(|r| field(*r, "TargetMode") == Some("External"))
    {
        if let (Some(id), Some(url)) = (field(r, "Id"), field(r, "Target")) {
            targets.insert(id, url);
        }
    }
    let doc = xml(std::str::from_utf8(bytes)?)?;
    let mut d = Document::default();
    shapes(&mut d, doc.root_element(), &targets)?;
    Ok(d)
}
pub fn drawing(d: &mut Document, root: Node) -> Result<()> {
    shapes(d, root, &HashMap::new())
}
fn shapes(d: &mut Document, root: Node, rels: &HashMap<&str, &str>) -> Result<()> {
    let mut p = Page::new("DrawingML", 320., 180.);
    let mut valid = false;
    let mut seen = std::collections::HashSet::new();
    for geom in root.descendants().filter(|n| tag(*n) == "prstGeom") {
        let n = geom
            .ancestors()
            .find(|n| matches!(tag(*n), "sp" | "cxnSp" | "pic"))
            .or_else(|| geom.parent_element())
            .unwrap_or(root);
        if !seen.insert(n.id()) {
            continue;
        }
        ensure!(seen.len() <= 2000, "shape count");
        let props = direct(n, "spPr").unwrap_or(n);
        let xfrm = direct(props, "xfrm");
        let off = xfrm.and_then(|n| direct(n, "off"));
        let ext = xfrm.and_then(|n| direct(n, "ext"));
        let (Ok(x), Ok(y), Ok(w), Ok(h)) = (
            emu(off, "x", 10.),
            emu(off, "y", 10.),
            emu(ext, "cx", 300.),
            emu(ext, "cy", 160.),
        ) else {
            continue;
        };
        let b = Box2::new(x, y, w, h);
        if (x + w).abs() > 100000. || (y + h).abs() > 100000. {
            continue;
        }
        p.width = p.width.max(b.x + b.w + 10.).min(100000.);
        p.height = p.height.max(b.y + b.h + 10.).min(100000.);
        let mut adj = vec![];
        for g in geom.descendants().filter(|n| tag(*n) == "gd") {
            if let (Some(k), Some(v)) = (
                field(g, "name"),
                field(g, "fmla").and_then(|s| s.strip_prefix("val ")),
            ) && let Ok(value) = v.parse()
            {
                adj.push((k, value))
            }
        }
        let Some(k) = field(geom, "prst") else {
            continue;
        };
        let mut stroke = Stroke::default();
        let ln = direct(props, "ln");
        if let Some(ln) = ln {
            stroke.width = emu(Some(ln), "w", 1.5).unwrap_or(1.5).clamp(0.25, 512.);
            stroke.color = direct(ln, "solidFill").and_then(rgb).unwrap_or(INK);
            if let Some(a) = marker(ln, "headEnd") {
                stroke.start_arrow = true;
                stroke.start_kind = a
            }
            if let Some(a) = marker(ln, "tailEnd") {
                stroke.end_arrow = true;
                stroke.end_kind = a
            }
            if direct(ln, "prstDash")
                .and_then(|a| field(a, "val"))
                .is_some_and(|v| v != "solid")
            {
                stroke.dash = vec![6., 4.]
            }
        }
        let mut items = vec![];
        let flip = |key: &str| {
            if matches!(xfrm.and_then(|n| field(n, key)), Some("1" | "true")) {
                -1.
            } else {
                1.
            }
        };
        let (x, y) = b.center();
        let rot = xfrm
            .and_then(|n| field(n, "rot"))
            .unwrap_or("0")
            .parse::<f32>()
            .ok()
            .filter(|r| r.is_finite())
            .unwrap_or(0.)
            / 60000.;
        let tr = Transform::from_rotate_at(rot, x, y)
            .pre_translate(x, y)
            .pre_scale(flip("flipH"), flip("flipV"))
            .pre_translate(-x, -y);
        let line = matches!(k, "line" | "straightConnector1");
        let visible_line = line && ln.and_then(|n| direct(n, "noFill")).is_none();
        let mut text_bounds = b;
        if line {
            let points = vec![map(tr, (b.x, b.y)), map(tr, (b.x + b.w, b.y + b.h))];
            if visible_line {
                items.push(Item::Connector { points, stroke });
            }
        } else {
            let Ok(geometry) = preset_geometry(k, b, &adj) else {
                continue;
            };
            text_bounds = geometry.text_rect;
            let grad = direct(props, "gradFill").and_then(|g| gradient(g, b));
            let solid = direct(props, "solidFill").and_then(rgb);
            for mut s in geometry.layers {
                if s.fill.is_some() {
                    if direct(props, "noFill").is_some() {
                        s.fill = None
                    } else if let Some(ref grad) = grad {
                        s.fill = Some(grad.clone())
                    } else if direct(props, "pattFill").is_some() {
                        s.fill = Some(Fill::Hatch {
                            foreground: INK,
                            background: [255; 4],
                            tile: crate::hatch::FALLING,
                        })
                    } else if let Some(c) = solid {
                        s.recolor(c)
                    }
                }
                if s.stroke.is_some() {
                    s.stroke = if ln.and_then(|l| direct(l, "noFill")).is_some() {
                        None
                    } else {
                        Some(stroke.clone())
                    }
                }
                items.push(Item::Shape(s))
            }
        }
        let mapped = mapped_bounds(b, tr);
        for c in n
            .descendants()
            .filter(|c| matches!(tag(*c), "blip" | "hlinkClick"))
        {
            if let Some(id) = field(c, "link").or_else(|| field(c, "id"))
                && let Some(url) = rels
                    .get(id)
                    .copied()
                    .or_else(|| id.contains(':').then_some(id))
            {
                reference(d, &mut p, mapped, url, tag(c) == "hlinkClick")?
            }
        }
        let body = direct(n, "txBody").unwrap_or(n);
        let mut content = String::new();
        for el in body.descendants() {
            match tag(el) {
                "t" => content.push_str(el.text().unwrap_or("")),
                "br" => content.push('\n'),
                "p" if !content.is_empty() => content.push('\n'),
                _ => (),
            }
        }
        if !content.trim().is_empty() {
            let mut t = TextBox {
                bounds: text_bounds,
                text: content[..content.floor_char_boundary(4096)].to_string(),
                size: 20.,
                ..Default::default()
            };
            if let Some(pr) = find(body, "pPr") {
                t.rtl = field(pr, "rtl").map(|s| matches!(s, "1" | "true"));
                t.align = match field(pr, "algn") {
                    Some("l") => Align::Left,
                    Some("r") => Align::Right,
                    _ => Align::Center,
                }
            }
            if let Some(pr) = find(body, "bodyPr") {
                t.anchor = match field(pr, "anchor") {
                    Some("t") => Anchor::Top,
                    Some("b") => Anchor::Bottom,
                    _ => Anchor::Middle,
                };
                for (i, key) in ["lIns", "tIns", "rIns", "bIns"].iter().enumerate() {
                    t.insets[i] = emu(Some(pr), key, 0.).unwrap_or(0.)
                }
            }
            if let Some(pr) = find(body, "rPr") {
                t.font = find(pr, "latin")
                    .or_else(|| find(pr, "cs"))
                    .and_then(|n| field(n, "typeface"))
                    .unwrap_or("")
                    .to_string();
                t.bold = matches!(field(pr, "b"), Some("1" | "true"));
                t.italic = matches!(field(pr, "i"), Some("1" | "true"));
                t.size = (val(pr, "sz", 1500.).unwrap_or(1500.) / 75.).clamp(1., 512.);
                t.color = rgb(pr).unwrap_or(INK);
            }
            if t.bounds.h < t.size {
                t.bounds.y -= t.size / 2.;
                t.bounds.h = t.size * 1.3;
            }
            if t.bounds.w < 1. {
                t.bounds.x -= 40.;
                t.bounds.w = 80.;
            }
            items.push(Item::Text(t))
        }
        valid = true;
        if tr.is_identity() {
            p.items.extend(items)
        } else {
            if visible_line {
                p.items.push(items.remove(0))
            }
            if !items.is_empty() {
                p.items.push(Item::Group {
                    opacity: 1.,
                    transform: tr,
                    clip: None,
                    items,
                })
            }
        }
        ensure!(p.items.len() <= 10000, "shape limit");
    }
    ensure!(valid, "missing geometry");
    push_page(d, p)
}
