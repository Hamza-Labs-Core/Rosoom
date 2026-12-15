// SPDX-License-Identifier: MPL-2.0
use super::*;

pub fn package(d: &mut Document, bytes: &[u8]) -> Result<()> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes))?;
    ensure!(z.len() <= 512, "entry limit");
    ensure!(!z.has_duplicate_names(), "duplicate ZIP entry");
    ensure!(!z.has_overlapping_entries()?, "overlapping ZIP parts");

    let mut budget = MAX;
    let mut parts = vec![];
    for i in 0..z.len() {
        let mut f = z.by_index_raw(i)?;
        let name = f.name()?.into_owned();
        ensure!(
            f.enclosed_name().is_some()
                && !name.contains(['\\', ':'])
                && !name.split('/').any(|x| x == "..")
                && !f.is_symlink(),
            "unsafe entry"
        );
        ensure!(
            f.compressed_size() <= bytes.len() as u64
                && f.size() <= budget as u64
                && f.size() <= f.compressed_size().saturating_mul(150),
            "compression limit"
        );
        budget -= f.size() as usize;

        // A claimed compressed length may include padding or central directory bytes.
        let size = f.size() as usize;
        let data = match f.compression() {
            zip::CompressionMethod::Stored => {
                ensure!(f.compressed_size() == f.size(), "stored size");
                read_limit(&mut f, size)?
            }
            zip::CompressionMethod::Deflated => {
                let declared = f.compressed_size();
                let mut decoder = flate2::read::DeflateDecoder::new(&mut f);
                let data = read_limit(&mut decoder, size)?;
                ensure!(
                    decoder.total_in() == declared && data.len() as u64 <= decoder.total_in() * 150,
                    "actual compression ratio"
                );
                data
            }
            _ => bail!("unsupported compression"),
        };
        ensure!(
            data.len() == size && crc32fast::hash(&data) == f.crc32(),
            "ZIP checksum or size"
        );
        if name == "content.xml"
            || name.ends_with(".rels")
            || name.starts_with("visio/pages/page") && name.ends_with(".xml")
        {
            ensure!(size <= XML_LIMIT, "XML size");
            let s = String::from_utf8(data)?;
            parts.push((name, s))
        }
    }
    parts.sort_by_key(|(s, _)| (s.len(), s.clone()));
    let mut sheets = Vec::new();
    if let Some((_, src)) = parts
        .iter()
        .find(|(name, _)| name == "visio/pages/pages.xml")
    {
        let meta = xml(src)?;
        for page in meta.descendants().filter(|n| tag(*n) == "Page") {
            let cell = |key: &str, default: f32| -> Result<f32> {
                page.descendants()
                    .find(|n| field(*n, "N") == Some(key))
                    .and_then(|n| field(n, "V"))
                    .map(inches)
                    .unwrap_or(Ok(default))
            };
            sheets.push((
                field(page, "Name")
                    .or_else(|| field(page, "NameU"))
                    .unwrap_or("Page")
                    .to_owned(),
                cell("PageWidth", 816.)?,
                cell("PageHeight", 1056.)?,
            ))
        }
    }
    let mut sheets = sheets.into_iter();
    for (name, s) in parts {
        let doc = xml(&s)?;
        let root = doc.root_element();
        if name == "content.xml" {
            odf(d, root)?
        } else if name.ends_with(".rels") {
            for r in root
                .descendants()
                .filter(|n| field(*n, "TargetMode") == Some("External"))
            {
                if let Some(t) = field(r, "Target") {
                    ensure!(d.external.len() < 1024 && t.len() < 4096, "external limit");
                    d.external.push(t.into())
                }
            }
        } else if tag(root) == "PageContents" {
            let (title, w, h) = sheets.next().unwrap_or((name, 816., 1056.));
            visio_page(d, root, &title, w, h)?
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
        if let Some(c) = fill {
            if s.fill.is_some() {
                s.fill = Some(Fill::Solid(c))
            }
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
fn inches(v: &str) -> Result<f32> {
    let val = if let Ok(n) = v.trim().parse::<f32>() {
        n * 96.
    } else {
        num(v)?
    };
    ensure!(val.is_finite() && val.abs() <= 100000., "inch limit");
    Ok(val)
}
pub fn visio(d: &mut Document, root: Node, name: &str) -> Result<()> {
    visio_page(d, root, name, 816., 1056.)
}
fn visio_page(d: &mut Document, root: Node, name: &str, width: f32, height: f32) -> Result<()> {
    ensure!(d.pages.len() < 64, "page limit");
    let mut p = Page::new(name, width, height);
    let mut offsets: HashMap<_, (f32, f32)> = HashMap::new();
    let mut geometry_work = 0usize;
    for n in root.descendants().filter(|n| tag(*n) == "Shape") {
        geometry_work += n.descendants().count();
        ensure!(geometry_work <= 120000, "nested shape limit");
        let cells: HashMap<_, _> = n
            .children()
            .filter_map(|c| Some((field(c, "N")?, field(c, "V")?)))
            .collect();
        let inch = |key: &str, fallback: f32| {
            cells
                .get(key)
                .and_then(|v| inches(v).ok())
                .unwrap_or(fallback * 96.)
        };
        let (ox, oy) = n
            .ancestors()
            .skip(1)
            .find_map(|n| offsets.get(&n.id()).copied())
            .unwrap_or((0., 0.));
        if cells.contains_key("BeginX") {
            let points = vec![
                (ox + inch("BeginX", 0.), p.height - oy - inch("BeginY", 0.)),
                (ox + inch("EndX", 0.), p.height - oy - inch("EndY", 0.)),
            ];
            if points
                .iter()
                .any(|(x, y)| x.abs() > 100000. || y.abs() > 100000.)
            {
                continue;
            }
            p.items.push(Item::Connector {
                points,
                stroke: Stroke {
                    end_arrow: cells.get("EndArrow").is_some_and(|a| *a != "0"),
                    ..Default::default()
                },
            });
            continue;
        }
        let (w, h) = (inch("Width", 1.), inch("Height", 0.5));
        let x = ox + inch("PinX", 1.) - inch("LocPinX", w / 192.);
        let y = oy + inch("PinY", 1.) - inch("LocPinY", h / 192.);
        if x.abs() > 100000. || y.abs() > 100000. {
            continue;
        }
        if field(n, "Type") == Some("Group") {
            offsets.insert(n.id(), (x, y));
            continue;
        }
        if w <= 0. || h <= 0. {
            continue;
        }
        let b = Box2::new(x, p.height - y - h, w, h);
        let title = field(n, "NameU").unwrap_or("").to_ascii_lowercase();
        let k = if title.contains("decision") {
            "diamond"
        } else if title.contains("ellipse")
            || n.descendants().any(|c| field(c, "T") == Some("Ellipse"))
        {
            "ellipse"
        } else {
            "rect"
        };
        add(
            &mut p,
            k,
            b,
            cells.get("FillForegnd").and_then(|s| color(s)),
            &[],
        )?;
        if let Some(t) = find(n, "Text") {
            label(&mut p, b, &text(t), 16.)?
        }
    }
    push_page(d, p)?;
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
            ) {
                if let Ok(value) = v.parse() {
                    adj.push((k, value))
                }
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
            if let Some(id) = field(c, "link").or_else(|| field(c, "id")) {
                if let Some(url) = rels
                    .get(id)
                    .copied()
                    .or_else(|| id.contains(':').then_some(id))
                {
                    reference(d, &mut p, mapped, url, tag(c) == "hlinkClick")?
                }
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
