// SPDX-License-Identifier: MPL-2.0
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
                    let mut stream = ZlibDecoder::new(z);
                    let data = expand(&mut stream, z.len())?;
                    ensure!(
                        data.len() as u64 <= stream.total_in() * 150,
                        "PNG expansion ratio"
                    );
                    return decode(&data);
                }
                _ => (),
            }
        }
        b = &b[len + 12..];
    }
    bail!("no draw.io PNG metadata")
}
pub fn load(d: &mut Document, root: Node) -> Result<()> {
    let mut pixels = 32 * 1024 * 1024;
    visit_models(root, |m, name| model(d, m, name, &mut pixels))
}

fn visit_models(root: Node, mut visit: impl FnMut(Node, &str) -> Result<()>) -> Result<()> {
    if tag(root) == "mxGraphModel" {
        return visit(root, "1");
    }
    ensure!(tag(root) == "mxfile", "expected mxfile");
    let mut total = 0;
    for (index, n) in root.children().filter(|n| tag(*n) == "diagram").enumerate() {
        ensure!(index < 64, "page limit");

        let name = field(n, "name").unwrap_or("Diagram");
        if let Some(m) = n.first_element_child() {
            total += m.range().len();
            ensure!(total <= MAX, "page expansion limit");
            visit(m, name)?
        } else {
            let text = n.text().context("empty diagram")?.trim();
            let source = if text.starts_with('<') {
                text.to_string()
            } else {
                let z = STANDARD.decode(text.split_whitespace().collect::<String>())?;
                {
                    let mut stream = DeflateDecoder::new(&z[..]);
                    let data = read_limit(&mut stream, (MAX * 2).min(z.len() * 150))?;
                    ensure!(
                        data.len() as u64 <= stream.total_in() * 150,
                        "draw.io expansion ratio"
                    );
                    decode(&data)?
                }
            };
            total += source.len();
            ensure!(total <= MAX, "page expansion limit");
            visit(xml_with_limit(&source, MAX)?.root_element(), name)?
        }
    }
    Ok(())
}
fn bounds(n: Node) -> Result<Box2> {
    let mut b = Box2::new(
        val(n, "x", 0.)?,
        val(n, "y", 0.)?,
        val(n, "width", 80.)?,
        val(n, "height", 40.)?,
    );
    if let Some(raw) = n.parent().and_then(|p| field(p, "style"))
        && raw.contains("rosoomPad")
        && raw.contains("image=data:image/")
    {
        let st = style(raw);
        let pad = |key| st.get(key).map_or(Ok(0.), |v| num(v));
        let (dx, dy) = (pad("rosoomPadX")?, pad("rosoomPadY")?);
        ensure!(
            dx >= 0. && dy >= 0. && b.w + dx * 2. <= 100000. && b.h + dy * 2. <= 100000.,
            "invalid image padding"
        );
        b = Box2::new(b.x - dx, b.y - dy, b.w + 2. * dx, b.h + 2. * dy);
    }
    Ok(b)
}
fn border(b: Box2, to: (f32, f32)) -> (f32, f32) {
    let (x, y) = b.center();
    let (dx, dy) = (to.0 - x, to.1 - y);
    let k = (dx.abs() * 2. / b.w).max(dy.abs() * 2. / b.h).max(1.);
    (x + dx / k, y + dy / k)
}
type Style<'a> = HashMap<&'a str, &'a str>;
fn style(s: &str) -> Style<'_> {
    s.split(';')
        .filter_map(|pair| pair.split_once('='))
        .collect()
}
fn product_png(st: &Style, pixels: &mut usize) -> Result<Option<crate::cloud::Raster>> {
    let Some(encoded) = st
        .get("image")
        .and_then(|v| v.strip_prefix("data:image/png,"))
    else {
        return Ok(None);
    };
    if !st.contains_key("rosoomProduct") {
        return Ok(None);
    }
    ensure!(encoded.len() <= 2_796_204, "embedded PNG size");
    let png = crate::cloud::Raster::decode(&STANDARD.decode(encoded)?)?;
    *pixels = pixels
        .checked_sub(png.memory())
        .context("embedded PNG budget")?;
    Ok(Some(png))
}
fn product_art(st: &Style) -> Result<Option<crate::SvgTree>> {
    if !st.contains_key("rosoomProduct") || st.get("rosoomFallback") == Some(&"1") {
        return Ok(None);
    }
    let Some(data) = st.get("image") else {
        return Ok(None);
    };
    if data.starts_with("data:image/png,") {
        return Ok(None);
    }
    let encoded = data
        .strip_prefix("data:image/svg+xml,")
        .context("invalid product image")?;
    ensure!(
        encoded.len() <= crate::cloud::MAX_ART_BYTES.div_ceil(3) * 4,
        "product image size"
    );
    Ok(Some(crate::cloud::read_svg(&STANDARD.decode(encoded)?)?))
}
fn content(raw: &str, html: bool) -> String {
    if !html {
        return raw.to_owned();
    }
    let mut out = String::new();
    let mut rest = raw;
    while let Some((head, tail)) = rest.split_once('<') {
        out.push_str(head);
        let Some((tag, tail)) = tail.split_once('>') else {
            out.push('<');
            out.push_str(tail);
            rest = "";
            break;
        };
        let tag = tag
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_end_matches('/');
        if tag.eq_ignore_ascii_case("br")
            || ((tag.eq_ignore_ascii_case("div") || tag.eq_ignore_ascii_case("/div"))
                && !out.is_empty()
                && !out.ends_with('\n'))
        {
            out.push('\n')
        }
        rest = tail;
    }
    out.push_str(rest);
    out.trim_end_matches('\n')
        .replace("&nbsp;", "\u{a0}")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}
fn caption(p: &mut Page, b: Box2, raw: &str, st: &Style) -> Result<()> {
    let text = content(raw, st.get("html") == Some(&"1"));
    if text.trim().is_empty() {
        return Ok(());
    }
    label(
        p,
        b,
        &text,
        st.get("fontSize").and_then(|s| num(s).ok()).unwrap_or(16.),
    )?;
    if let Some(Item::Text(t)) = p.items.last_mut() {
        t.align = match st.get("align").copied() {
            Some("left") => Align::Left,
            Some("right") => Align::Right,
            _ => Align::Center,
        };
        t.anchor = match st.get("verticalAlign").copied() {
            Some("top") => Anchor::Top,
            Some("bottom") => Anchor::Bottom,
            _ => Anchor::Middle,
        };
        t.rtl = match st.get("textDirection").copied() {
            Some("rtl") => Some(true),
            Some("ltr") => Some(false),
            _ => None,
        };
        t.font = st.get("fontFamily").copied().unwrap_or("").into();
        let bits = st
            .get("fontStyle")
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(0);
        t.bold = bits & 1 != 0;
        t.italic = bits & 2 != 0;
        t.color = st.get("fontColor").and_then(|s| color(s)).unwrap_or(INK);
        if let Some(pct) = st
            .get("textOpacity")
            .or_else(|| st.get("opacity"))
            .and_then(|v| num(v).ok())
        {
            t.color[3] = (pct.clamp(0.0, 100.0) / 100.0 * 255.0).round() as u8;
        }
        t.insets = [st.get("spacing").and_then(|s| num(s).ok()).unwrap_or(0.); 4];
    }
    Ok(())
}
fn edge_position(pts: &[(f32, f32)], fraction: f32, normal: f32) -> (f32, f32) {
    let length = |w: &[(f32, f32)]| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
    let mut left = pts.windows(2).map(length).sum::<f32>() * fraction.clamp(0., 1.);
    for w in pts.windows(2) {
        let len = length(w);
        if len > 0. && left <= len {
            let (dx, dy) = ((w[1].0 - w[0].0) / len, (w[1].1 - w[0].1) / len);
            return (
                w[0].0 + dx * left + dy * normal,
                w[0].1 + dy * left - dx * normal,
            );
        }
        left -= len
    }
    pts[pts.len() - 1]
}
fn edge_label(p: &mut Page, c: Node, points: &[(f32, f32)]) -> Result<()> {
    let Some(raw) = field(c, "value") else {
        return Ok(());
    };
    let g = c.children().find(|n| tag(*n) == "mxGeometry").unwrap_or(c);
    let rel = field(g, "relative") == Some("1");
    let (x, y) = (val(g, "x", 0.)?, val(g, "y", 0.)?);
    let (mut a, mut b) = if rel {
        edge_position(points, (x + 1.) / 2., y)
    } else {
        let (a, b) = edge_position(points, 0.5, 0.);
        (a + x, b + y)
    };
    if let Some(o) = g.children().find(|n| field(*n, "as") == Some("offset")) {
        a += val(o, "x", 0.)?;
        b += val(o, "y", 0.)?
    }
    let (w, h) = (
        val(g, "width", 100.)?.max(1.),
        val(g, "height", 32.)?.max(1.),
    );
    caption(
        p,
        Box2::new(a - w / 2., b - h / 2., w, h),
        raw,
        &style(field(c, "style").unwrap_or("")),
    )
}
fn wrapper<'a, 'b>(cell: Node<'a, 'b>) -> Node<'a, 'b> {
    cell.parent_element()
        .filter(|n| matches!(tag(*n), "object" | "UserObject"))
        .unwrap_or(cell)
}

fn cell_id<'a>(cell: Node<'a, '_>) -> Option<&'a str> {
    field(cell, "id").or_else(|| field(wrapper(cell), "id"))
}

fn cell_label<'a>(cell: Node<'a, '_>) -> &'a str {
    field(cell, "value")
        .or_else(|| field(wrapper(cell), "label"))
        .unwrap_or_default()
}

type Endpoint = (
    (f32, f32),
    Option<(Box2, f32)>,
    bool,
    Option<crate::edit::PortDir>,
);
fn model(d: &mut Document, m: Node, name: &str, pixels: &mut usize) -> Result<()> {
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
    let mut rotations: HashMap<&str, f32> = HashMap::new();
    let cells = m.descendants().filter(|n| tag(*n) == "mxCell");
    // Resolve ancestors before painting. A parent may be later in z-order.
    let parents: HashMap<_, _> = cells
        .clone()
        .filter_map(|c| cell_id(c).map(|id| (id, c)))
        .collect();
    let mut hidden = std::collections::HashSet::new();
    let mut offsets = HashMap::new();
    for c in cells.clone() {
        let Some(id) = cell_id(c) else {
            continue;
        };
        if field(c, "visible") == Some("0") {
            hidden.insert(id);
        }
        let mut cursor = field(c, "parent");
        let (mut dx, mut dy) = (0., 0.);
        for _ in 0..64 {
            let Some(parent) = cursor.and_then(|k| parents.get(k)).copied() else {
                break;
            };
            if field(parent, "visible") == Some("0")
                || field(parent, "collapsed") == Some("1")
                || field(parent, "style")
                    .unwrap_or("")
                    .split(';')
                    .any(|p| p == "rosoomFrame=1")
            {
                hidden.insert(id);
                break;
            }
            if field(parent, "vertex") == Some("1")
                && let Some(g) = parent.children().find(|n| tag(*n) == "mxGeometry")
            {
                dx += val(g, "x", 0.)?;
                dy += val(g, "y", 0.)?;
            }
            cursor = field(parent, "parent");
        }
        offsets.insert(id, (dx, dy));
    }
    let cells = cells.filter(|n| {
        ![cell_id(*n), field(*n, "source"), field(*n, "target")]
            .into_iter()
            .flatten()
            .any(|id| hidden.contains(id))
    });
    if let Some(bg) = field(m, "background").and_then(color) {
        for mut shape in preset("rect", Box2::new(0., 0., p.width, p.height), &[])? {
            shape.stroke = None;
            shape.recolor(bg);
            p.items.push(Item::Shape(shape));
        }
    }
    let edge_ids: std::collections::HashSet<_> = cells
        .clone()
        .filter(|n| field(*n, "edge") == Some("1"))
        .filter_map(|n| field(n, "id"))
        .collect();
    let mut labels: HashMap<&str, Vec<Node>> = HashMap::new();
    for c in cells.clone().filter(|n| field(*n, "vertex") == Some("1")) {
        if let Some(id) = field(c, "parent").filter(|id| edge_ids.contains(id)) {
            labels.entry(id).or_default().push(c);
            continue;
        }
        let Some(mut b) = c
            .children()
            .find(|n| tag(*n) == "mxGeometry")
            .and_then(|g| bounds(g).ok())
        else {
            continue;
        };
        if let Some(&(dx, dy)) = cell_id(c).and_then(|id| offsets.get(id)) {
            b.x += dx;
            b.y += dy;
        }
        if b.x.abs() > 100000. || b.y.abs() > 100000. {
            continue;
        }
        b.w = b.w.max(1.);
        b.h = b.h.max(1.);
        let wrapper = wrapper(c);
        if let Some(id) = field(c, "id").or_else(|| field(wrapper, "id")) {
            boxes.insert(id, b);
        }
        let raw = field(c, "style").unwrap_or("");
        let st: HashMap<_, _> = raw.split(';').filter_map(|s| s.split_once('=')).collect();
        let rot = st
            .get("rotation")
            .and_then(|v| num(v).ok())
            .filter(|r| r.is_finite() && r.abs() > 0.01);
        if let (Some(id), Some(r)) = (field(c, "id").or_else(|| field(wrapper, "id")), rot) {
            rotations.insert(id, r);
        }
        let apply_opacity = |mut col: Color, key: &str| -> Color {
            if let Some(pct) = st
                .get(key)
                .or_else(|| st.get("opacity"))
                .and_then(|v| num(v).ok())
            {
                let a = (pct.clamp(0.0, 100.0) / 100.0 * 255.0).round() as u8;
                col[3] = a;
            }
            col
        };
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
            "parallelogram" => "parallelogram",
            "arrow" => "rightArrow",
            _ if st.get("rounded") == Some(&"1") => "roundRect",
            _ => "rect",
        };
        let item_start = p.items.len();
        let icon = crate::cloud::from_style(raw).or_else(|| crate::cloud::resolve(key));
        let sign = crate::cloud::style_sign(raw).or_else(|| crate::cloud::sign_key(key));
        let product = crate::cloud::display_name(raw);
        if let Some(name) = sign {
            p.items.push(crate::cloud::place(
                crate::cloud::colored_symbol(
                    name,
                    apply_opacity(
                        st.get("rosoomStroke")
                            .and_then(|s| color(s))
                            .unwrap_or(crate::cloud::SIGN_INK),
                        "strokeOpacity",
                    ),
                )?,
                b,
            ));
        } else if let Some(icon) = icon {
            p.items.push(crate::cloud::place(icon.light.load()?, b));
        } else if let Some(png) = product_png(&st, pixels)? {
            p.items.push(png.item(b)?);
        } else if product.is_some() {
            p.items.push(match product_art(&st)? {
                Some(tree) => crate::cloud::place(tree, b),
                None => crate::cloud::placeholder(raw, b, crate::cloud::SIGN_INK)?,
            });
        } else if let Some(url) = st.get("image") {
            reference(d, &mut p, b, url, false)?
        } else if key.starts_with("mxgraph.") || key.starts_with("stencil(") {
            reference(d, &mut p, b, key, false)?
        } else if key != "text" {
            let radius = if st.get("absoluteArcSize") == Some(&"1") {
                st.get("arcSize").and_then(|v| num(v).ok()).map(|v| v * 0.5)
            } else if st.contains_key("rosoomFrame") {
                Some(8.)
            } else {
                None
            };
            let adj = radius
                .filter(|_| kind == "roundRect")
                .map(|v| [("adj", (100000. * v / b.w.min(b.h)).clamp(0., 50000.) as f64)]);
            let Ok(shapes) = preset(kind, b, adj.as_slice().as_flattened()) else {
                continue;
            };
            let stroke_w = st
                .get("strokeWidth")
                .and_then(|v| num(v).ok())
                .unwrap_or(1.5)
                .clamp(0.0, 512.);
            for mut s in shapes {
                if let Some(v) = st.get("fillColor") {
                    if let Some(c) = color(v) {
                        s.recolor(apply_opacity(c, "fillOpacity"))
                    } else if *v == "none" {
                        s.fill = None
                    }
                } else if let Some(Fill::Solid(c)) = s.fill {
                    s.fill = Some(Fill::Solid(apply_opacity(c, "fillOpacity")));
                }
                if s.fill.is_some()
                    && let Some(end) = st.get("gradientColor").and_then(|s| color(s))
                {
                    let start = match s.fill {
                        Some(Fill::Solid(c)) => c,
                        _ => [255; 4],
                    };
                    let end = apply_opacity(end, "fillOpacity");
                    s.fill = Some(Fill::Linear {
                        start: (b.x, b.y),
                        end: (b.x, b.y + b.h),
                        stops: vec![(0., start), (1., end)],
                    })
                }
                if s.stroke.is_some() {
                    if stroke_w == 0.0 || st.get("strokeColor") == Some(&"none") {
                        s.stroke = None;
                    } else if let Some(v) = st.get("strokeColor") {
                        s.stroke = color(v).map(|c| Stroke {
                            color: apply_opacity(c, "strokeOpacity"),
                            width: stroke_w,
                            ..Default::default()
                        });
                    } else if let Some(ref mut sk) = s.stroke {
                        sk.width = stroke_w;
                        sk.color = apply_opacity(sk.color, "strokeOpacity");
                    }
                }
                p.items.push(Item::Shape(s))
            }
        }
        if let Some(url) = field(c, "link").or_else(|| field(wrapper, "link")) {
            reference(d, &mut p, b, url, true)?
        }
        let label = content(cell_label(c), st.get("html") == Some(&"1"));
        let name = crate::cloud::service_name(raw, &label);
        let mut bounds = if icon.is_some() || sign.is_some() || product.is_some() {
            crate::cloud::caption(b, raw)
        } else {
            b
        };
        let mut service_bounds = bounds;
        if name.is_some() && !label.trim().is_empty() {
            let gap = st.get("fontSize").and_then(|s| num(s).ok()).unwrap_or(16.) * 1.28;
            if bounds.y < b.y {
                bounds.y -= gap;
            } else {
                service_bounds.y += gap;
            }
        }
        caption(&mut p, bounds, cell_label(c), &st)?;
        if let Some(service) = name {
            let mut service_style = st.clone();
            service_style.insert("html", "0");
            service_style.insert("textDirection", "ltr");
            caption(&mut p, service_bounds, &service, &service_style)?;
        }
        if let Some(rot) = rot {
            let items = p.items.split_off(item_start);
            if !items.is_empty() {
                let (cx, cy) = b.center();
                p.items.push(Item::Group {
                    opacity: 1.0,
                    transform: Transform::from_rotate_at(rot, cx, cy),
                    clip: None,
                    items,
                });
            }
        }
        ensure!(p.items.len() < 10000, "shape limit");
    }
    for c in cells.filter(|n| field(*n, "edge") == Some("1")) {
        let st = style(field(c, "style").unwrap_or(""));
        let resolve_end = |key: &str, x_key: &str, y_key: &str| -> Result<Endpoint> {
            if let Some(id) = field(c, key)
                && let Some(&b) = boxes.get(id)
            {
                let rot = rotations.get(id).copied().unwrap_or(0.0);
                if let (Some(rx), Some(ry)) = (
                    st.get(x_key).and_then(|v| num(v).ok()),
                    st.get(y_key).and_then(|v| num(v).ok()),
                ) && (0.0..=1.0).contains(&rx)
                    && (0.0..=1.0).contains(&ry)
                {
                    let local = (b.x + b.w * rx, b.y + b.h * ry);
                    let pt = if rot.abs() > 0.01 {
                        crate::edit::rotate_point(local, b.center(), rot)
                    } else {
                        local
                    };
                    let dir = crate::edit::port_exit_dir(rx, ry, rot);
                    return Ok((pt, Some((b, rot)), true, dir));
                }
                return Ok((b.center(), Some((b, rot)), false, None));
            }
            let attr = format!("{key}Point");
            let pt = c
                .descendants()
                .find(|n| field(*n, "as") == Some(&attr))
                .context("missing endpoint")?;
            Ok(((val(pt, "x", 0.)?, val(pt, "y", 0.)?), None, true, None))
        };
        let (Ok(src), Ok(dst)) = (
            resolve_end("source", "exitX", "exitY"),
            resolve_end("target", "entryX", "entryY"),
        ) else {
            continue;
        };
        let mut waypoints = Vec::new();
        for pt in c
            .descendants()
            .filter(|n| tag(*n) == "mxPoint" && field(*n, "as").is_none())
        {
            if let (Ok(x), Ok(y)) = (val(pt, "x", 0.), val(pt, "y", 0.)) {
                waypoints.push((x, y))
            }
        }
        let clip_vertex = |v: Option<(Box2, f32)>,
                           pinned: bool,
                           pt: (f32, f32),
                           toward: (f32, f32)|
         -> (f32, f32) {
            if pinned {
                return pt;
            }
            let Some((b, rot)) = v else {
                return pt;
            };
            if rot.abs() > 0.01 {
                let local_toward = crate::edit::rotate_point(toward, b.center(), -rot);
                let clipped = border(b, local_toward);
                crate::edit::rotate_point(clipped, b.center(), rot)
            } else {
                border(b, toward)
            }
        };
        let mut points = Vec::new();
        if waypoints.is_empty() && st.get("edgeStyle") == Some(&"orthogonalEdgeStyle") {
            let start_pt = clip_vertex(src.1, src.2, src.0, dst.0);
            let end_pt = clip_vertex(dst.1, dst.2, dst.0, src.0);
            let start_box = src.1.map(|(b, r)| crate::edit::rotated_aabb(b, r));
            let end_box = dst.1.map(|(b, r)| crate::edit::rotated_aabb(b, r));
            points.push(start_pt);
            points.extend(crate::edit::orthogonal_elbows(
                start_pt, end_pt, src.3, dst.3, start_box, end_box,
            ));
            points.push(end_pt);
        } else {
            let first_toward = waypoints.first().copied().unwrap_or(dst.0);
            let last_toward = waypoints.last().copied().unwrap_or(src.0);
            points.push(clip_vertex(src.1, src.2, src.0, first_toward));
            points.extend_from_slice(&waypoints);
            points.push(clip_vertex(dst.1, dst.2, dst.0, last_toward));
        }
        if st.get("curved") == Some(&"1") {
            points = crate::edit::curve(
                points[0],
                points[points.len() - 1],
                &waypoints,
                st.get("exitX").and_then(|x| num(x).ok()) == Some(0.5),
                st.get("entryX").and_then(|x| num(x).ok()) == Some(0.5),
            );
        }
        let stroke = edge_stroke(&st);
        let id = field(c, "id").unwrap_or("");
        let (x, y) = edge_position(&points, 0.5, 0.);
        if !id.is_empty() {
            boxes.insert(id, Box2::new(x, y, 0.001, 0.001));
        }
        let mut captions = Page::new("", 1., 1.);
        let _ = edge_label(&mut captions, c, &points);
        if let Some(children) = labels.remove(id) {
            ensure!(children.len() * points.len() < 100000, "edge label work");
            for child in children {
                let _ = edge_label(&mut captions, child, &points);
            }
        }
        if stroke.width > 0.0 {
            p.items.push(Item::Connector { points, stroke })
        }
        p.items.extend(captions.items);
    }
    push_page(d, p)?;
    Ok(())
}

fn edge_stroke(st: &Style) -> Stroke {
    // The editor uses the stroke color for the label even when the line
    // itself is hidden. Keep the original label color in that case without
    // letting `strokeOpacity` hide visible text.
    let hidden_stroke = st.get("strokeColor") == Some(&"none");
    let mut edge_color = if hidden_stroke {
        st.get("fontColor")
    } else {
        st.get("strokeColor")
    }
    .and_then(|s| color(s))
    .unwrap_or(INK);
    let opacity_pct = if hidden_stroke {
        st.get("textOpacity")
    } else {
        st.get("strokeOpacity")
    }
    .or_else(|| st.get("opacity"))
    .and_then(|v| num(v).ok());
    if let Some(pct) = opacity_pct {
        edge_color[3] = (pct.clamp(0.0, 100.0) / 100.0 * 255.0).round() as u8;
    }
    let mut stroke = Stroke {
        width: if hidden_stroke {
            0.
        } else {
            st.get("strokeWidth")
                .and_then(|v| num(v).ok())
                .unwrap_or(1.5)
                .clamp(0.0, 512.)
        },
        color: edge_color,
        dash: if st.get("dashed") == Some(&"1") {
            vec![6., 4.]
        } else {
            vec![]
        },
        start_arrow: st.get("startArrow").is_some_and(|v| *v != "none"),
        end_arrow: st.get("endArrow") != Some(&"none"),
        ..Default::default()
    };
    let arrow = |k| match st.get(k).copied() {
        Some("open") => Arrow::Open,
        Some("diamond") => Arrow::Diamond,
        Some("oval") => Arrow::Oval,
        _ => Arrow::Triangle,
    };
    stroke.start_kind = arrow("startArrow");
    stroke.end_kind = arrow("endArrow");
    stroke
}

use crate::edit::{DiagramEdge, DiagramNode, DiagramPage, NodeKind, Port};

fn direction(st: &Style) -> Option<bool> {
    match st.get("textDirection").copied() {
        Some("rtl") => Some(true),
        Some("ltr") => Some(false),
        _ => None,
    }
}

/// Reuse the bounded XML/decompression path, but retain cell IDs and attachments
/// that would otherwise be lost when lowering to display items.
pub(crate) fn editable(bytes: &[u8]) -> Result<(Vec<DiagramPage>, bool)> {
    let mut simplified = false;
    let mut remaining = SCENE_LIMIT;
    let mut pixels = 32 * 1024 * 1024;
    let doc = xml_with_limit(std::str::from_utf8(bytes)?, MAX)?;
    let mut diagrams = doc
        .root_element()
        .children()
        .filter(|n| tag(*n) == "diagram");
    let mut pages = Vec::new();
    let mut next_id = 2;
    visit_models(doc.root_element(), |m, name| {
        ensure!(tag(m) == "mxGraphModel", "expected graph");
        let cells = m.descendants().filter(|n| tag(*n) == "mxCell");
        ensure!(cells.clone().take(5001).count() <= 5000, "cell limit");
        let mut keys = HashMap::new();
        let key_offset = |cell: Node| cell.range().start - m.range().start;
        let mut page = DiagramPage {
            origin: Default::default(),
            background: field(m, "background").map(str::to_owned),
            name: name.to_owned(),
            width: val(m, "pageWidth", 850.)?,
            height: val(m, "pageHeight", 1100.)?,
            nodes: vec![],
            edges: vec![],
            layers: vec![],
        };
        // Index first so parent offsets are independent of XML order. Bound
        // ancestor work even for cyclic or adversarial parent references.
        let mut indexed = HashMap::new();
        let mut layers = HashMap::new();
        for c in cells.clone() {
            let layer = field(c, "parent") == Some("0")
                && field(c, "vertex") != Some("1")
                && field(c, "edge") != Some("1");
            if layer {
                let name = cell_label(c);
                ensure!(name.len() <= 128, "layer name limit");
                keys.insert(key_offset(c), (page.layers.len() + 1).to_string());
                layers.insert(cell_id(c).context("layer id")?, page.layers.len());
                page.layers.push(crate::edit::Layer {
                    name: name.to_owned(),
                    hidden: field(c, "visible") == Some("0"),
                    locked: matches!(field(c, "locked"), Some("1" | "true"))
                        || style(field(c, "style").unwrap_or_default()).get("locked") == Some(&"1"),
                });
            }
            if let Some(id) = cell_id(c) {
                ensure!(indexed.insert(id, c).is_none(), "duplicate cell id");
            }
            let st = style(field(c, "style").unwrap_or_default());
            for object in [c, wrapper(c)] {
                ensure!(
                    field(object, "link").is_none() && !st.contains_key("link"),
                    "links require the viewer"
                );
                ensure!(
                    layer
                        || !matches!(field(object, "locked"), Some("1" | "true"))
                            && !matches!(st.get("locked").copied(), Some("1" | "true"))
                            && st.get("movable") != Some(&"0")
                            && st.get("editable") != Some(&"0"),
                    "locked objects require the viewer"
                );
                ensure!(
                    (layer || field(object, "visible") != Some("0"))
                        && (field(object, "collapsed") != Some("1")
                            || st.contains_key("rosoomFrame")),
                    "hidden or collapsed content requires the viewer"
                );
            }
            simplified |= wrapper(c) != c
                || (field(c, "edge") == Some("1")
                    && st.get("rounded") == Some(&"1")
                    && st.get("curved") != Some(&"1")
                    && (st.get("edgeStyle") == Some(&"orthogonalEdgeStyle")
                        || c.descendants()
                            .any(|n| tag(n) == "mxPoint" && field(n, "as").is_none())))
                || (field(c, "vertex") == Some("1")
                    && st.get("dashed") == Some(&"1")
                    && st.get("strokeColor") != Some(&"none")
                    && st.get("strokeWidth") != Some(&"0"))
                || st.get("html") == Some(&"1")
                || st.keys().any(|k| matches!(*k, "gradientColor" | "shadow"))
                || (!st.contains_key("rosoomFrame")
                    && st.get("align").is_some_and(|v| *v != "center"))
                || (!st.contains_key("rosoomFrame")
                    && !st.contains_key("verticalLabelPosition")
                    && st.get("verticalAlign").is_some_and(|v| *v != "middle"))
                || st.get("fontFamily").is_some_and(|v| *v != "Alexandria")
                || st.get("fontStyle").is_some_and(|v| *v != "1")
                || (!layer
                    && field(c, "vertex") != Some("1")
                    && field(c, "edge") != Some("1")
                    && !cell_label(c).is_empty());
        }
        if page.layers.is_empty() {
            page.layers.push(crate::edit::Layer {
                name: String::new(),
                hidden: false,
                locked: false,
            });
        }
        let parent_offset = |cell: Node| -> Result<(f32, f32, usize)> {
            let mut parent = field(cell, "parent");
            let (mut x, mut y) = (0., 0.);
            for _ in 0..64 {
                let Some(id) = parent else {
                    return Ok((x, y, 0));
                };
                if let Some(&layer) = layers.get(id) {
                    return Ok((x, y, layer));
                }
                let Some(&p) = indexed.get(id) else {
                    ensure!(matches!(id, "0" | "1"), "missing parent");
                    return Ok((x, y, 0));
                };
                ensure!(
                    field(p, "edge") != Some("1"),
                    "edge children require the viewer"
                );
                if field(p, "vertex") == Some("1") {
                    let geom = p
                        .children()
                        .find(|n| tag(*n) == "mxGeometry")
                        .context("missing parent geometry")?;
                    x += val(geom, "x", 0.)?;
                    y += val(geom, "y", 0.)?;
                }
                parent = field(p, "parent");
            }
            bail!("cyclic or deeply nested parents")
        };
        let mut ids = HashMap::new();
        for c in cells.clone().filter(|c| field(*c, "vertex") == Some("1")) {
            let raw = field(c, "style").unwrap_or_default();
            let st = style(raw);
            let key = st
                .get("shape")
                .copied()
                .unwrap_or(raw.split(';').next().unwrap_or_default());
            let icon = crate::cloud::from_style(raw).or_else(|| crate::cloud::resolve(key));
            let sign = crate::cloud::style_sign(raw).or_else(|| crate::cloud::sign_key(key));
            let product = crate::cloud::display_name(raw);
            ensure!(
                icon.is_some() || sign.is_some() || product.is_some() || !st.contains_key("image"),
                "unsupported image"
            );
            if key == "group" {
                let geom = c
                    .children()
                    .find(|n| tag(*n) == "mxGeometry")
                    .context("missing group geometry")?;
                ensure!(
                    field(geom, "relative") != Some("1"),
                    "relative group geometry"
                );
                parent_offset(c)?;
                ensure!(
                    cell_label(c).is_empty() && !st.contains_key("rotation"),
                    "unsupported group content"
                );
                simplified = true;
                continue;
            }
            let kind = match key {
                "text" => NodeKind::TextBox,
                "ellipse" => NodeKind::Ellipse,
                "rhombus" => NodeKind::Diamond,
                "parallelogram" => NodeKind::Parallelogram,
                "cylinder" | "cylinder3" => NodeKind::Cylinder,
                "" | "rectangle" | "rect" => NodeKind::Rectangle,
                s if s.contains('=') => NodeKind::Rectangle,
                _ if icon.is_some() || sign.is_some() || product.is_some() => NodeKind::Rectangle,
                _ => bail!("unsupported shape"),
            };
            let kind = if kind == NodeKind::Rectangle && st.get("rounded") == Some(&"1") {
                NodeKind::RoundedRect
            } else {
                kind
            };
            let geom = c
                .children()
                .find(|n| tag(*n) == "mxGeometry")
                .context("missing geometry")?;
            ensure!(field(geom, "relative") != Some("1"), "relative geometry");
            let mut b = bounds(geom)?;
            let (dx, dy, layer) = parent_offset(c)?;
            b.x += dx;
            b.y += dy;
            ensure!(
                b.x.is_finite() && b.y.is_finite() && b.x.abs() <= 100000. && b.y.abs() <= 100000.,
                "coordinate range"
            );
            simplified |= field(c, "parent")
                .and_then(|id| indexed.get(id))
                .is_some_and(|p| {
                    field(*p, "vertex") == Some("1")
                        && !style(field(*p, "style").unwrap_or("")).contains_key("rosoomFrame")
                });
            ids.insert(cell_id(c).context("missing id")?, (next_id, b));
            let paint = |key: &str, opacity: &str, default: Color| {
                let mut rgba = st.get(key).and_then(|v| color(v)).unwrap_or(default);
                if let Some(pct) = st
                    .get(opacity)
                    .or_else(|| st.get("opacity"))
                    .and_then(|v| num(v).ok())
                {
                    rgba[3] = (pct.clamp(0., 100.) * 2.55).round() as u8;
                }
                rgba
            };
            let number = |key: &str, default: f32| st.get(key).map_or(Ok(default), |v| num(v));
            keys.insert(key_offset(c), format!("n{next_id}"));
            page.nodes.push(DiagramNode {
                id: next_id,
                kind,
                bounds: b,
                rotation_deg: number("rotation", 0.)?,
                label: content(cell_label(c), st.get("html") == Some(&"1")),
                rtl: direction(&st),
                fill: (kind != NodeKind::TextBox && st.get("fillColor") != Some(&"none"))
                    .then(|| paint("fillColor", "fillOpacity", [218, 232, 252, 255])),
                stroke: paint(
                    if sign.is_some() && st.contains_key("rosoomStroke") {
                        "rosoomStroke"
                    } else {
                        "strokeColor"
                    },
                    "strokeOpacity",
                    if sign.is_some() {
                        crate::cloud::SIGN_INK
                    } else {
                        INK
                    },
                ),
                stroke_width: if kind == NodeKind::TextBox || st.get("strokeColor") == Some(&"none")
                {
                    0.
                } else {
                    number("strokeWidth", 1.5)?
                },
                font_size: number("fontSize", 16.)?,
                font_family: if st.get("fontFamily") == Some(&"Alexandria") {
                    "Alexandria"
                } else {
                    ""
                },
                text_color: paint("fontColor", "textOpacity", INK),
                locked: false,
                group_id: None,
                cloud_style: (icon.is_some() || sign.is_some() || product.is_some())
                    .then(|| raw.into()),
                raster: product_png(&st, &mut pixels)?,
                art: product_art(&st)?,
                frame: st
                    .get("rosoomFrame")
                    .map(|v| *v == "1" || field(c, "collapsed") == Some("1")),
                layer,
                headline: st.get("fontStyle") == Some(&"1"),
                radius: if st.get("absoluteArcSize") == Some(&"1") {
                    Some(number("arcSize", 20.)?.max(0.) * 0.5)
                } else {
                    None
                },
            });
            next_id += 1;
        }
        // Bare draw.io groups have no editable shape. Keep the closest
        // editable ancestor and let the source overlay retain any intervening groups.
        let editable_parent = |c: Node| {
            let mut parent = field(c, "parent");
            for _ in 0..64 {
                let key = parent?;
                if let Some(&(id, _)) = ids.get(key) {
                    return Some(id);
                }
                parent = field(*indexed.get(key)?, "parent");
            }
            None
        };
        for c in cells.clone().filter(|c| field(*c, "vertex") == Some("1")) {
            if let Some(&(id, _)) = cell_id(c).and_then(|k| ids.get(k))
                && let Some(node) = page.nodes.iter_mut().find(|n| n.id == id)
            {
                node.group_id = editable_parent(c);
            }
        }
        for c in cells.filter(|c| field(*c, "edge") == Some("1")) {
            let st = style(field(c, "style").unwrap_or_default());
            let (dx, dy, layer) = parent_offset(c)?;
            simplified |= field(c, "parent")
                .and_then(|id| indexed.get(id))
                .is_some_and(|p| field(*p, "vertex") == Some("1"));
            let edge_label_text = content(cell_label(c), st.get("html") == Some(&"1"));
            if !edge_label_text.trim().is_empty() {
                let hidden_stroke = st.get("strokeColor") == Some(&"none");
                let eff_text_op = st
                    .get("textOpacity")
                    .or_else(|| st.get("opacity"))
                    .and_then(|v| num(v).ok())
                    .unwrap_or(100.0)
                    .clamp(0.0, 100.0);
                let eff_stroke_op = st
                    .get("strokeOpacity")
                    .or_else(|| st.get("opacity"))
                    .and_then(|v| num(v).ok())
                    .unwrap_or(100.0)
                    .clamp(0.0, 100.0);
                let has_label_overrides = [
                    "labelPosition",
                    "verticalLabelPosition",
                    "align",
                    "verticalAlign",
                    "labelBackgroundColor",
                    "labelBorderColor",
                    "fontStyle",
                    "fontFamily",
                    "whiteSpace",
                    "overflow",
                ]
                .iter()
                .any(|k| st.contains_key(k))
                    || [
                        "spacing",
                        "spacingTop",
                        "spacingBottom",
                        "spacingLeft",
                        "spacingRight",
                    ]
                    .iter()
                    .any(|k| st.get(k).is_some_and(|v| num(v).ok() != Some(0.0)))
                    || st
                        .get("fontSize")
                        .is_some_and(|v| num(v).ok() != Some(12.0))
                    || (!hidden_stroke
                        && st.get("fontColor").is_some_and(|v| {
                            color(v) != st.get("strokeColor").and_then(|s| color(s))
                        }))
                    || (!hidden_stroke && (eff_text_op - eff_stroke_op).abs() > 0.5)
                    || c.children()
                        .find(|n| tag(*n) == "mxGeometry")
                        .is_some_and(|g| {
                            field(g, "x").is_some_and(|v| num(v).ok() != Some(0.0))
                                || field(g, "y").is_some_and(|v| num(v).ok() != Some(0.0))
                                || field(g, "width").is_some_and(|v| num(v).ok() != Some(120.0))
                                || field(g, "height").is_some_and(|v| num(v).ok() != Some(28.0))
                                || g.children().any(|n| field(n, "as") == Some("offset"))
                        });
                simplified |= has_label_overrides;
            }
            let point = |pt: Node| -> Result<_> {
                let x = dx + val(pt, "x", 0.)?;
                let y = dy + val(pt, "y", 0.)?;
                ensure!(
                    x.is_finite() && y.is_finite() && x.abs() <= 100000. && y.abs() <= 100000.,
                    "coordinate range"
                );
                Ok((x, y))
            };
            let endpoint =
                |key: &str, terminal: &str, x: &str, y: &str, other: &str| -> Result<_> {
                    if let Some(id) = field(c, key) {
                        let &(node, b) = ids.get(id).context("missing endpoint")?;
                        let port = if let (Some(rx), Some(ry)) = (st.get(x), st.get(y)) {
                            match (num(rx)?, num(ry)?) {
                                (0.5, 0.) => Port::North,
                                (0.5, 1.) => Port::South,
                                (0., 0.5) => Port::West,
                                (1., 0.5) => Port::East,
                                (0.5, 0.5) => Port::Center,
                                _ => bail!("unsupported anchor"),
                            }
                        } else if let Some((_, target)) = field(c, other).and_then(|v| ids.get(v)) {
                            let dx = target.center().0 - b.center().0;
                            let dy = target.center().1 - b.center().1;
                            if dx.abs() >= dy.abs() {
                                if dx >= 0. { Port::East } else { Port::West }
                            } else if dy >= 0. {
                                Port::South
                            } else {
                                Port::North
                            }
                        } else {
                            Port::Center
                        };
                        Ok((Some((node, port)), None))
                    } else {
                        let pt = c
                            .descendants()
                            .find(|n| field(*n, "as") == Some(terminal))
                            .context("missing terminal")?;
                        Ok((None, Some(point(pt)?)))
                    }
                };
            let (from_node, from_point) =
                endpoint("source", "sourcePoint", "exitX", "exitY", "target")?;
            let (to_node, to_point) =
                endpoint("target", "targetPoint", "entryX", "entryY", "source")?;
            let mut waypoints = c
                .descendants()
                .filter(|n| tag(*n) == "mxPoint" && field(*n, "as").is_none())
                .map(point)
                .collect::<Result<Vec<_>>>()?;
            if st.get("rosoomAutoCurve") == Some(&"1") && st.get("curved") == Some(&"1") {
                let anchor = |terminal: Option<(u64, Port)>, point| {
                    terminal
                        .and_then(|(id, port)| {
                            page.nodes
                                .iter()
                                .find(|n| n.id == id)
                                .map(|n| port.anchor_on_node(n))
                        })
                        .or(point)
                };
                if let (Some(a), Some(b)) =
                    (anchor(from_node, from_point), anchor(to_node, to_point))
                    && waypoints
                        == crate::edit::curve_controls(
                            a,
                            b,
                            from_node.is_some_and(|(_, p)| p.is_vertical()),
                            to_node.is_some_and(|(_, p)| p.is_vertical()),
                        )
                {
                    waypoints.clear();
                }
            }
            keys.insert(key_offset(c), format!("e{next_id}"));
            page.edges.push(DiagramEdge {
                group_id: editable_parent(c),
                id: next_id,
                from_node,
                to_node,
                from_point,
                to_point,
                waypoints,
                label: edge_label_text,
                rtl: direction(&st),
                stroke: edge_stroke(&st),
                orthogonal: st.get("edgeStyle") == Some(&"orthogonalEdgeStyle"),
                layer,
                curved: st.get("curved") == Some(&"1"),
            });
            next_id += 1;
        }
        // Charge expanded geometry before retaining the page or decompressing
        // another. Drop the temporary scene immediately.
        remaining = remaining
            .checked_sub(scene_cost(&page.lower()?.items))
            .context("expanded scene limit")?;
        page.origin = crate::preserve::Origin::capture(
            m,
            diagrams.next(),
            crate::write::canonical_page(&page, pages.len())?,
            keys,
        );
        pages.push(page);
        Ok(())
    })?;
    Ok((pages, simplified))
}
