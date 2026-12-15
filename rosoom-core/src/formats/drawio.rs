use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::read::{DeflateDecoder, ZlibDecoder};
fn decode(b: &[u8]) -> Result<String> {
    Ok(percent_encoding::percent_decode(b)
        .decode_utf8()?
        .into_owned())
}
fn expand(r: impl Read, len: usize) -> Result<Vec<u8>> {
    read_limit(r, XML_LIMIT.min(len * 150))
}
pub fn png(mut b: &[u8]) -> Result<String> {
    b = &b[8..];
    while b.len() >= 12 {
        let len = u32::from_be_bytes(b[..4].try_into()?) as usize;
        ensure!(len <= b.len() - 12, "short PNG chunk");
        let data = &b[8..8 + len];
        if let Some(body) = data.strip_prefix(b"mxfile\0") {
            ensure!(
                crc32fast::hash(&b[4..8 + len])
                    == u32::from_be_bytes(b[8 + len..12 + len].try_into()?),
                "PNG CRC"
            );
            match &b[4..8] {
                b"tEXt" => return decode(body),
                b"zTXt" => {
                    let z = body.strip_prefix(&[0]).context("PNG compression")?;
                    return decode(&expand(ZlibDecoder::new(z), z.len())?);
                }
                _ => (),
            }
        }
        b = &b[len + 12..];
    }
    bail!("no draw.io PNG metadata")
}
pub fn load(d: &mut Document, root: Node) -> Result<()> {
    if tag(root) == "mxGraphModel" {
        return model(d, root, "1");
    }
    ensure!(tag(root) == "mxfile", "expected mxfile");
    let mut total = 0;
    for n in root.children().filter(|n| tag(*n) == "diagram") {
        ensure!(d.pages.len() < 64, "page limit");
        let name = field(n, "name").unwrap_or("Diagram");
        if let Some(m) = n.first_element_child() {
            model(d, m, name)?
        } else {
            let text = n.text().context("empty diagram")?.trim();
            let source = if text.starts_with('<') {
                text.to_string()
            } else {
                let z = STANDARD.decode(text)?;
                decode(&expand(DeflateDecoder::new(&z[..]), z.len())?)?
            };
            total += source.len();
            ensure!(total <= MAX, "page expansion limit");
            model(d, xml(&source)?.root_element(), name)?
        }
    }
    Ok(())
}
fn bounds(n: Node) -> Result<Box2> {
    Ok(Box2::new(
        val(n, "x", 0.)?,
        val(n, "y", 0.)?,
        val(n, "width", 80.)?,
        val(n, "height", 40.)?,
    ))
}
fn border(b: Box2, to: (f32, f32)) -> (f32, f32) {
    let (x, y) = b.center();
    let (dx, dy) = (to.0 - x, to.1 - y);
    let k = (dx.abs() * 2. / b.w).max(dy.abs() * 2. / b.h).max(1.);
    (x + dx / k, y + dy / k)
}
fn model(d: &mut Document, m: Node, name: &str) -> Result<()> {
    ensure!(tag(m) == "mxGraphModel", "expected graph");
    let mut p = Page::new(
        name,
        val(m, "pageWidth", 850.)?,
        val(m, "pageHeight", 1100.)?,
    );
    ensure!(
        m.descendants()
            .filter(|n| tag(*n) == "mxCell")
            .take(5001)
            .count()
            <= 5000,
        "cell limit"
    );
    let mut boxes = HashMap::new();
    let cells = m.descendants().filter(|n| tag(*n) == "mxCell");
    for c in cells.clone().filter(|n| field(*n, "vertex") == Some("1")) {
        let g = c
            .children()
            .find(|n| tag(*n) == "mxGeometry")
            .context("missing vertex geometry")?;
        let mut b = bounds(g)?;
        if let Some(parent) = field(c, "parent").and_then(|id| boxes.get(id)).copied() {
            let a: Box2 = parent;
            b.x += a.x;
            b.y += a.y;
        }
        ensure!(b.w > 0. && b.h > 0., "invalid vertex");
        let wrapper = c.parent_element().unwrap_or(c);
        if let Some(id) = field(c, "id").or_else(|| field(wrapper, "id")) {
            boxes.insert(id, b);
        }
        let raw = field(c, "style").unwrap_or("");
        let st: HashMap<_, _> = raw.split(';').filter_map(|s| s.split_once('=')).collect();
        let key = st
            .get("shape")
            .copied()
            .unwrap_or(raw.split(';').next().unwrap_or(""));
        let kind = match key {
            "ellipse" => "ellipse",
            "rhombus" => "diamond",
            "triangle" => "triangle",
            "hexagon" => "hexagon",
            "cloud" => "cloud",
            "cylinder" | "cylinder3" => "can",
            "arrow" => "rightArrow",
            _ if st.get("rounded") == Some(&"1") => "roundRect",
            _ => "rect",
        };
        if let Some(url) = st.get("image") {
            reference(d, &mut p, b, url, false)?
        } else if key.starts_with("mxgraph.") || key.starts_with("stencil(") {
            reference(d, &mut p, b, key, false)?
        } else if key != "text" {
            for mut s in preset(kind, b, &[])? {
                if let Some(v) = st.get("fillColor") {
                    s.fill = color(v).map(Fill::Solid)
                }
                if let Some(end) = st.get("gradientColor").and_then(|s| color(s)) {
                    let start = match s.fill {
                        Some(Fill::Solid(c)) => c,
                        _ => [255; 4],
                    };
                    s.fill = Some(Fill::Linear {
                        start: (b.x, b.y),
                        end: (b.x, b.y + b.h),
                        stops: vec![(0., start), (1., end)],
                    })
                }
                if let Some(v) = st.get("strokeColor") {
                    s.stroke = color(v).map(|color| Stroke {
                        color,
                        ..Default::default()
                    })
                }
                p.items.push(Item::Shape(s))
            }
        }
        if let Some(url) = field(c, "link").or_else(|| field(wrapper, "link")) {
            reference(d, &mut p, b, url, true)?
        }
        let mut inside = false;
        let text: String = field(c, "value")
            .or_else(|| field(wrapper, "label"))
            .unwrap_or("")
            .chars()
            .filter(|ch| match ch {
                '<' => {
                    inside = true;
                    false
                }
                '>' => {
                    inside = false;
                    false
                }
                _ => !inside,
            })
            .collect();
        label(
            &mut p,
            b,
            &text,
            st.get("fontSize")
                .map(|s| num(s))
                .transpose()?
                .unwrap_or(16.),
        )?;
        ensure!(p.items.len() < 10000, "shape limit");
    }
    for c in cells.filter(|n| field(*n, "edge") == Some("1")) {
        let endpoint = |key: &str| -> Result<Box2> {
            if let Some(b) = field(c, key).and_then(|id| boxes.get(id)) {
                return Ok(*b);
            }
            let attr = format!("{key}Point");
            let pt = c
                .descendants()
                .find(|n| field(*n, "as") == Some(&attr))
                .context("missing endpoint")?;
            Ok(Box2::new(
                val(pt, "x", 0.)?,
                val(pt, "y", 0.)?,
                0.001,
                0.001,
            ))
        };
        let a = endpoint("source")?;
        let b = endpoint("target")?;
        let st = field(c, "style").unwrap_or("");
        let mut points = vec![border(a, b.center())];
        for pt in c
            .descendants()
            .filter(|n| tag(*n) == "mxPoint" && field(*n, "as").is_none())
        {
            points.push((val(pt, "x", 0.)?, val(pt, "y", 0.)?))
        }
        points.push(border(b, a.center()));
        p.items.push(Item::Connector {
            points,
            stroke: Stroke {
                dash: if st.contains("dashed=1") {
                    vec![6., 4.]
                } else {
                    vec![]
                },
                start_arrow: st.contains("startArrow=") && !st.contains("startArrow=none"),
                end_arrow: !st.contains("endArrow=none"),
                ..Default::default()
            },
        })
    }
    push_page(d, p)?;
    Ok(())
}
