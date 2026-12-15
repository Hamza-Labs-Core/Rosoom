// SPDX-License-Identifier: MPL-2.0
//! ECMA-376 guides. Only the embedded preset tables are evaluated.
// Data extracted from rust-office-art 0.1.9, see docs/preset-data-license.txt.
use super::*;
use roxmltree::Node;
use std::{collections::HashMap, sync::LazyLock};
type N = Node<'static, 'static>;
static DATA: LazyLock<roxmltree::Document<'static>> = LazyLock::new(|| {
    roxmltree::Document::parse(include_str!("presets.xml")).expect("embedded ECMA data")
});
static INDEX: LazyLock<HashMap<&'static str, N>> = LazyLock::new(|| {
    DATA.root_element()
        .children()
        .filter(Node::is_element)
        .map(|n| (n.tag_name().name(), n))
        .collect()
});
#[derive(Clone, Debug, PartialEq)]
pub struct ConnectionSite {
    pub x: f32,
    pub y: f32,
    pub degrees: f32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct PresetGeometry {
    pub layers: Vec<Shape>,
    pub text_rect: Box2,
    pub sites: Vec<ConnectionSite>,
}
fn child(n: N, key: &str) -> Option<N> {
    n.children().find(|c| c.has_tag_name(key))
}
const RAD: f64 = std::f64::consts::PI / 10800000.;
type Guides = HashMap<&'static str, f64>;
fn value(g: &Guides, s: &str) -> f64 {
    if let Some(&v) = g.get(s) {
        return v;
    }
    for (prefix, key) in [("wd", "w"), ("hd", "h"), ("ssd", "ss")] {
        if let Some(den) = s.strip_prefix(prefix) {
            return g[key] / den.parse::<f64>().unwrap_or(1.);
        }
    }
    if let Some((num, den)) = s.split_once("cd") {
        return 21600000. * num.parse::<f64>().unwrap_or(1.) / den.parse::<f64>().unwrap_or(1.);
    }
    s.parse().unwrap_or(0.)
}
fn guides(node: N, b: Box2, adj: &[(&str, f64)]) -> Guides {
    let (w, h) = (b.w as f64, b.h as f64);
    let mut g = HashMap::from([
        ("l", 0.),
        ("t", 0.),
        ("w", w),
        ("h", h),
        ("r", w),
        ("b", h),
        ("hc", w / 2.),
        ("vc", h / 2.),
        ("ss", w.min(h)),
        ("ls", w.max(h)),
    ]);
    for list in ["avLst", "gdLst"] {
        for gd in child(node, list)
            .into_iter()
            .flat_map(|n| n.children())
            .filter(Node::is_element)
        {
            let key = gd.attribute("name").unwrap();
            if list == "avLst"
                && let Some((_, v)) = adj.iter().find(|(k, _)| *k == key)
            {
                g.insert(key, *v);
                continue;
            }
            let mut f = gd.attribute("fmla").unwrap().split_whitespace();
            let op = f.next().unwrap();
            let mut next = || value(&g, f.next().unwrap_or("0"));
            let (x, y, z) = (next(), next(), next());
            let v = match op {
                "val" => x,
                "+-" => x + y - z,
                "*/" => x * y / z,
                "+/" => (x + y) / z,
                "pin" => y.max(x).min(z),
                "min" => x.min(y),
                "max" => x.max(y),
                "abs" => x.abs(),
                "sqrt" => x.sqrt(),
                "mod" => x.hypot(y).hypot(z),
                "?:" => {
                    if x > 0. {
                        y
                    } else {
                        z
                    }
                }
                "sin" => x * (y * RAD).sin(),
                "cos" => x * (y * RAD).cos(),
                "tan" => x * (y * RAD).tan(),
                "at2" => y.atan2(x) / RAD,
                "cat2" => x * z.atan2(y).cos(),
                "sat2" => x * z.atan2(y).sin(),
                _ => 0.,
            };
            g.insert(key, if v.is_finite() { v } else { 0. });
        }
    }
    g
}
/// Geometry, text bounds and connector sites in the caller's coordinate space.
pub fn preset_geometry(name: &str, b: Box2, adj: &[(&str, f64)]) -> Result<PresetGeometry> {
    let layers = preset(name, b, adj)?;
    let mut text_rect = b;
    let mut sites = vec![];
    if let Some(&n) = INDEX.get(name) {
        let g = guides(n, b, adj);
        let get = |n: N, k: &str| value(&g, n.attribute(k).unwrap_or("0")) as f32;
        if let Some(r) = child(n, "rect") {
            let (x, y) = (get(r, "l"), get(r, "t"));
            text_rect = Box2::new(b.x + x, b.y + y, get(r, "r") - x, get(r, "b") - y)
        }
        for c in child(n, "cxnLst")
            .into_iter()
            .flat_map(|n| n.children())
            .filter(Node::is_element)
        {
            if let Some(pt) = child(c, "pos") {
                sites.push(ConnectionSite {
                    x: b.x + get(pt, "x"),
                    y: b.y + get(pt, "y"),
                    degrees: get(c, "ang") / 60000.,
                })
            }
        }
    }
    ensure!(
        [
            text_rect.x,
            text_rect.y,
            text_rect.x + text_rect.w,
            text_rect.y + text_rect.h
        ]
        .iter()
        .all(|v| v.abs() <= 100000.)
            && sites
                .iter()
                .all(|s| s.x.abs() <= 100000. && s.y.abs() <= 100000. && s.degrees.is_finite()),
        "preset guide bounds"
    );
    Ok(PresetGeometry {
        layers,
        text_rect,
        sites,
    })
}
pub(super) fn override_paths(
    name: &str,
    b: Box2,
    adj: &[(&str, f64)],
) -> Result<Option<Vec<Shape>>> {
    let Some((&n, paths)) = INDEX
        .get(name)
        .and_then(|n| Some((n, child(*n, "pathLst")?)))
    else {
        return Ok(None);
    };
    let g = guides(n, b, adj);
    let get = |n: N, k: &str| value(&g, n.attribute(k).unwrap_or("0")) as f32;
    let mut layers = vec![];
    for path in paths.children().filter(Node::is_element) {
        let sx = path.attribute("w").map_or(1., |_| b.w / get(path, "w"));
        let sy = path.attribute("h").map_or(1., |_| b.h / get(path, "h"));
        let mut p = PathBuilder::new();
        let mut pos = (b.x, b.y);
        for cmd in path.children().filter(Node::is_element) {
            let mut pts = cmd
                .children()
                .filter(Node::is_element)
                .map(|n| (b.x + get(n, "x") * sx, b.y + get(n, "y") * sy));
            match cmd.tag_name().name() {
                "moveTo" => {
                    pos = pts.next().unwrap();
                    p.move_to(pos.0, pos.1)
                }
                "lnTo" => {
                    pos = pts.next().unwrap();
                    p.line_to(pos.0, pos.1)
                }
                "cubicBezTo" => {
                    let (a, c) = (pts.next().unwrap(), pts.next().unwrap());
                    pos = pts.next().unwrap();
                    p.cubic_to(a.0, a.1, c.0, c.1, pos.0, pos.1)
                }
                "arcTo" => {
                    let (rx, ry) = (get(cmd, "wR"), get(cmd, "hR"));
                    let st = get(cmd, "stAng") * RAD as f32;
                    let sweep = get(cmd, "swAng") * RAD as f32;
                    let count = (sweep.abs() / std::f32::consts::FRAC_PI_2)
                        .ceil()
                        .clamp(1., 8.) as i32;
                    let param = |a: f32| (rx * a.sin()).atan2(ry * a.cos());
                    let mut a = param(st);
                    let (rx, ry) = (rx * sx, ry * sy);
                    let (cx, cy) = (pos.0 - rx * a.cos(), pos.1 - ry * a.sin());
                    for i in 1..=count {
                        let end = param(st + sweep * i as f32 / count as f32);
                        let delta = (end - a).sin().atan2((end - a).cos());
                        let k = 4. / 3. * (delta / 4.).tan();
                        let to = (cx + rx * end.cos(), cy + ry * end.sin());
                        p.cubic_to(
                            pos.0 - k * rx * a.sin(),
                            pos.1 + k * ry * a.cos(),
                            to.0 + k * rx * end.sin(),
                            to.1 - k * ry * end.cos(),
                            to.0,
                            to.1,
                        );
                        a = end;
                        pos = to
                    }
                }
                "close" => p.close(),
                _ => bail!("unexpected preset command"),
            }
        }
        let fill = path.attribute("fill") != Some("none") && !matches!(name, "line" | "lineInv");
        if let Some(data) = p.finish() {
            layers.push(Shape {
                path: data,
                role: if fill {
                    PresetPathFill::Normal
                } else {
                    PresetPathFill::None
                },
                rule: FillRule::Winding,
                fill: fill.then_some(Fill::Solid([213, 232, 250, 255])),
                stroke: (path.attribute("stroke") != Some("false")).then(Stroke::default),
            })
        }
    }
    ensure!(!layers.is_empty(), "empty preset");
    Ok(Some(layers))
}
