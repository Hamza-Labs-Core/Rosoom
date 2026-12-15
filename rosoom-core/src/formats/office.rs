use super::*;

pub fn package(d: &mut Document, bytes: &[u8]) -> Result<()> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes))?;
    ensure!(z.len() <= 512, "entry limit");
    let mut budget = MAX;
    let mut parts = vec![];
    for i in 0..z.len() {
        let mut f = z.by_index(i)?;
        ensure!(
            f.enclosed_name().is_some()
                && !f.name().contains(['\\', ':'])
                && !f.name().split('/').any(|x| x == "..")
                && !f.is_symlink(),
            "unsafe entry"
        );
        ensure!(
            f.size() <= budget as u64 && f.size() <= f.compressed_size().saturating_mul(150),
            "compression limit"
        );
        budget -= f.size() as usize;
        let name = f.name().to_owned();
        if name == "content.xml"
            || name.ends_with(".rels")
            || name.starts_with("visio/pages/page") && name.ends_with(".xml")
        {
            let size = f.size() as usize;
            let s = String::from_utf8(read_limit(&mut f, size.min(XML_LIMIT))?)?;
            ensure!(s.len() == size, "size mismatch");
            parts.push((name, s))
        }
    }
    parts.sort_by_key(|(s, _)| (s.len(), s.clone()));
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
            visio(d, root, &name)?
        }
    }
    Ok(())
}
fn find<'a, 'b>(n: Node<'a, 'b>, k: &str) -> Option<Node<'a, 'b>> {
    n.descendants().find(|c| tag(*c) == k)
}
fn text(n: Node) -> String {
    n.descendants()
        .filter(Node::is_text)
        .filter_map(|c| c.text())
        .collect()
}
fn add(p: &mut Page, kind: &str, b: Box2, fill: Option<Color>, adj: &[(&str, f64)]) -> Result<()> {
    for mut s in preset(kind, b, adj)? {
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
            let b = Box2::new(
                val(n, "x", 0.)?,
                val(n, "y", 0.)?,
                val(n, "width", 96.)?,
                val(n, "height", 48.)?,
            );
            if let Some(url) = field(n, "href") {
                reference(d, &mut p, b, url, tag(n) == "a")?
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
                        label(&mut p, b, &text(t), 16.)?
                    }
                    continue;
                }
                "line" | "connector" => {
                    p.items.push(Item::Connector {
                        points: vec![
                            (val(n, "x1", 0.)?, val(n, "y1", 0.)?),
                            (val(n, "x2", 0.)?, val(n, "y2", 0.)?),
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
            add(&mut p, kind, b, field(n, "fill-color").and_then(color), &[])?;
            label(&mut p, b, &text(n), 16.)?;
        }
        push_page(d, p)?
    }
    Ok(())
}
pub fn visio(d: &mut Document, root: Node, name: &str) -> Result<()> {
    ensure!(d.pages.len() < 64, "page limit");
    let mut p = Page::new(name, 816., 1056.);
    let mut geometry_work = 0usize;
    for n in root.descendants().filter(|n| tag(*n) == "Shape") {
        geometry_work += n.descendants().count();
        ensure!(geometry_work <= 120000, "nested shape limit");
        let cells: HashMap<_, _> = n
            .children()
            .filter_map(|c| Some((field(c, "N")?, field(c, "V")?)))
            .collect();
        let inch = |key: &str, fallback: f32| -> Result<f32> {
            Ok(96.
                * cells
                    .get(key)
                    .map(|s| num(s))
                    .transpose()?
                    .unwrap_or(fallback))
        };
        if cells.contains_key("BeginX") {
            p.items.push(Item::Connector {
                points: vec![
                    (inch("BeginX", 0.)?, p.height - inch("BeginY", 0.)?),
                    (inch("EndX", 0.)?, p.height - inch("EndY", 0.)?),
                ],
                stroke: Stroke {
                    end_arrow: cells.get("EndArrow").is_some_and(|a| *a != "0"),
                    ..Default::default()
                },
            });
            continue;
        }
        if field(n, "Type") == Some("Group") {
            continue;
        }
        let (w, h) = (inch("Width", 1.)?, inch("Height", 0.5)?);
        let b = Box2::new(
            inch("PinX", 1.)? - w / 2.,
            p.height - inch("PinY", 1.)? - h / 2.,
            w,
            h,
        );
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
    Ok(v.parse::<i64>()? as f32 / 9525.)
}
pub fn drawing(d: &mut Document, root: Node) -> Result<()> {
    let mut p = Page::new("DrawingML", 320., 180.);
    let mut seen = std::collections::HashSet::new();
    for geom in root.descendants().filter(|n| tag(*n) == "prstGeom") {
        let n = geom
            .ancestors()
            .find(|n| matches!(tag(*n), "sp" | "cxnSp"))
            .unwrap_or(root);
        ensure!(
            seen.insert(n.id()) && seen.len() <= 2000,
            "duplicate or excessive shape geometry"
        );
        let off = find(n, "off");
        let ext = find(n, "ext");
        let b = Box2::new(
            emu(off, "x", 10.)?,
            emu(off, "y", 10.)?,
            emu(ext, "cx", 300.)?,
            emu(ext, "cy", 160.)?,
        );
        p.width = p.width.max(b.x + b.w + 10.);
        p.height = p.height.max(b.y + b.h + 10.);
        let mut adj = vec![];
        for g in geom.descendants().filter(|n| tag(*n) == "gd") {
            let v = field(g, "fmla")
                .and_then(|v| v.strip_prefix("val "))
                .context("adjustment formula")?;
            adj.push((field(g, "name").context("guide name")?, v.parse()?));
        }
        let k = field(geom, "prst").context("preset name")?;
        let mut stroke = Stroke::default();
        if let Some(ln) = find(n, "ln") {
            stroke.width = emu(Some(ln), "w", 1.5)?;
            stroke.start_arrow =
                find(ln, "headEnd").is_some_and(|a| field(a, "type") != Some("none"));
            stroke.end_arrow =
                find(ln, "tailEnd").is_some_and(|a| field(a, "type") != Some("none"));
            if find(ln, "prstDash").is_some_and(|a| field(a, "val") != Some("solid")) {
                stroke.dash = vec![6., 4.]
            }
        }
        if k == "line" || k == "straightConnector1" {
            p.items.push(Item::Connector {
                points: vec![(b.x, b.y), (b.x + b.w, b.y + b.h)],
                stroke,
            });
        } else {
            let mut items = vec![];
            let colors: Vec<_> = n
                .descendants()
                .filter(|c| tag(*c) == "srgbClr")
                .filter_map(|c| field(c, "val").and_then(color))
                .collect();
            for mut s in preset(k, b, &adj)? {
                if s.fill.is_some() {
                    if find(n, "gradFill").is_some() && colors.len() >= 2 {
                        s.fill = Some(Fill::Linear {
                            start: (b.x, b.y),
                            end: (b.x + b.w, b.y),
                            stops: vec![(0., colors[0]), (1., colors[1])],
                        })
                    } else if find(n, "pattFill").is_some() {
                        s.fill = Some(Fill::Hatch {
                            foreground: INK,
                            background: [255; 4],
                        })
                    } else if let Some(c) = colors.first() {
                        s.fill = Some(Fill::Solid(*c))
                    }
                }
                if s.stroke.is_some() {
                    s.stroke = Some(stroke.clone())
                }
                items.push(Item::Shape(s))
            }
            let rot = find(n, "xfrm")
                .and_then(|t| field(t, "rot"))
                .unwrap_or("0")
                .parse::<i32>()? as f32
                / 60000.;
            if rot == 0. {
                p.items.extend(items)
            } else {
                let (x, y) = b.center();
                p.items.push(Item::Group {
                    transform: Transform::from_rotate_at(rot, x, y),
                    clip: None,
                    items,
                })
            }
        }
        for c in n
            .descendants()
            .filter(|c| matches!(tag(*c), "blip" | "hlinkClick"))
        {
            if let Some(s) = field(c, "link")
                .or_else(|| field(c, "id"))
                .or_else(|| field(c, "embed"))
            {
                reference(d, &mut p, b, s, tag(c) == "hlinkClick")?
            }
        }
        let t: String = n
            .descendants()
            .filter(|c| tag(*c) == "t")
            .filter_map(|c| c.text())
            .collect();
        label(&mut p, b, &t, 20.)?;
        ensure!(p.items.len() <= 10000, "shape limit");
    }
    ensure!(!p.items.is_empty(), "missing geometry");
    push_page(d, p)?;
    Ok(())
}
