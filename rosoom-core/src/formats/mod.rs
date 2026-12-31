// SPDX-License-Identifier: MPL-2.0
use super::*;
use anyhow::Context;
use roxmltree::{Document as Xml, Node};
use std::{
    collections::HashMap,
    io::{Cursor, Read},
};
pub(crate) mod cfb;
pub(crate) mod drawio;
pub(crate) mod odg;
pub(crate) mod office;
pub(crate) mod pdf;
pub(crate) mod svg;
pub(crate) mod visio;
pub(crate) mod vsd;
mod weight;
const MAX: usize = 8 * 1024 * 1024;
pub(crate) const XML_LIMIT: usize = 2 * 1024 * 1024;
pub(crate) const XML_TOO_LARGE: &str = "XML too large";
const TOO_MANY_NAMES: &str = "too many XML attributes or namespaces";
const TOO_DEEP: &str = "XML too deep";
const UNPACKED_TOO_LARGE: &str = "expanded size limit";
/// Is there nothing wrong with the file but its size, or that of a page in it?
pub(crate) fn is_too_much(error: &anyhow::Error) -> bool {
    let limits = [XML_TOO_LARGE, TOO_MANY_NAMES, TOO_DEEP, UNPACKED_TOO_LARGE];
    matches!(
        error.downcast_ref(),
        Some(roxmltree::Error::NodesLimitReached)
    ) || limits.contains(&error.to_string().as_str())
}
/// How much a diagram may hold.
pub(crate) struct Room {
    /// Bytes of the file, and of its pages once they are unpacked.
    pub file: usize,
    /// Bytes of it that are no pictures.
    pub xml: usize,
    pub nodes: u32,
    /// On one page, with its layers and the root of them.
    pub cells: usize,
    /// All labels together.
    pub text: usize,
    pub scene: usize,
}
/// For a file from anywhere.
pub(crate) const USUAL: Room = Room {
    file: crate::MAX_DOCUMENT_BYTES,
    xml: 16 * 1024 * 1024,
    nodes: 144_000,
    cells: crate::edit::MAX_CELLS_PER_PAGE + 2,
    text: crate::edit::MAX_SESSION_TEXT_BYTES,
    scene: 6_000_000,
};
/// For a recovery copy. This app wrote it, and a save would have refused to if
/// it holds more than a file may.
pub(crate) const WIDE: Room = Room {
    file: 512 * 1024 * 1024,
    xml: 512 * 1024 * 1024,
    nodes: u32::MAX,
    cells: usize::MAX,
    text: usize::MAX,
    scene: usize::MAX,
};
fn xml(s: &str) -> Result<Xml<'_>> {
    ensure!(s.len() <= XML_LIMIT, XML_TOO_LARGE);
    parse_xml(s, 30_000)
}
fn document_xml<'a>(s: &'a str, room: &Room) -> Result<Xml<'a>> {
    ensure!(s.len() <= room.file, crate::FILE_TOO_LARGE);
    // Only draw.io gets the larger allowance. Keep the original limits for
    // other XML formats, including SVG and individual Office parts.
    let d = parse_xml(s, room.nodes)?;
    if !matches!(tag(d.root_element()), "mxfile" | "mxGraphModel") {
        ensure!(s.len() <= XML_LIMIT, XML_TOO_LARGE);
        ensure!(
            d.descendants().nth(30_000).is_none(),
            roxmltree::Error::NodesLimitReached
        );
    }
    if s.len() <= room.xml {
        return Ok(d);
    }
    // Only the encoded image bytes are exempt from the structural XML budget.
    let pictures: usize = d
        .descendants()
        .filter(|n| tag(*n) == "mxCell")
        .filter_map(|n| n.attribute("style"))
        .filter_map(crate::embedded::source)
        .filter(|(url, _)| url.starts_with("data:image/"))
        .map(|(url, tail)| {
            url.len()
                + tail
                    .strip_prefix("base64,")
                    .map_or(0, |t| t.split(';').next().unwrap_or("").len())
        })
        .sum();
    // Compressed draw.io pages are checked after expansion in visit_models.
    let compressed: usize = d
        .root_element()
        .children()
        .filter(|n| crate::preserve::is_page(*n) && n.first_element_child().is_none())
        .filter_map(|n| n.text())
        .map(str::len)
        .sum();
    ensure!(
        s.len().saturating_sub(pictures + compressed) <= room.xml,
        XML_TOO_LARGE
    );
    Ok(d)
}
pub(crate) fn parse_xml(s: &str, nodes_limit: u32) -> Result<Xml<'_>> {
    ensure!(weight::can_be_parsed(s), TOO_MANY_NAMES);
    let d = Xml::parse_with_options(
        s,
        roxmltree::ParsingOptions {
            nodes_limit,
            allow_dtd: false,
            ..Default::default()
        },
    )?;
    for n in d.descendants() {
        ensure!(n.ancestors().take(66).count() <= 65, TOO_DEEP)
    }
    Ok(d)
}
fn read_limit(r: impl Read, limit: usize) -> Result<Vec<u8>> {
    let mut out = vec![];
    r.take(limit as u64 + 1).read_to_end(&mut out)?;
    ensure!(out.len() <= limit, UNPACKED_TOO_LARGE);
    Ok(out)
}
fn tag<'a>(n: Node<'a, '_>) -> &'a str {
    n.tag_name().name()
}
fn field<'a>(n: Node<'a, '_>, key: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == key).map(|a| a.value())
}
pub(crate) fn num(v: &str) -> Result<f32> {
    let v = v.trim();
    let (s, f) = [
        ("cm", 96. / 2.54),
        ("mm", 96. / 25.4),
        ("in", 96.),
        ("pt", 96. / 72.),
        ("px", 1.),
    ]
    .into_iter()
    .find_map(|(u, k)| v.strip_suffix(u).map(|s| (s, k)))
    .unwrap_or((v, 1.));
    let a = s.parse::<f32>()? * f;
    ensure!(a.is_finite() && a.abs() <= 100000., "invalid number");
    Ok(a)
}
fn val(n: Node, k: &str, default: f32) -> Result<f32> {
    field(n, k).map(num).unwrap_or(Ok(default))
}
pub(crate) fn color(v: &str) -> Option<Color> {
    // draw.io writes both page colours in one value. Diagrams keep the light one.
    let v = v
        .strip_prefix("light-dark(")
        .map(|v| {
            // The first one ends at a comma that is not inside `rgb(…)`.
            let mut depth = 0;
            let end = v.find(|c| {
                depth += i32::from(c == '(') - i32::from(c == ')');
                depth < 0 || (depth == 0 && c == ',')
            });
            &v[..end.unwrap_or(v.len())]
        })
        .unwrap_or(v)
        .trim();
    if let Some(parts) = v.strip_prefix("rgb(").and_then(|v| v.strip_suffix(')')) {
        let mut parts = parts.split(',').map(|n| n.trim().parse::<u8>().ok());
        let rgb = [parts.next()??, parts.next()??, parts.next()??, 255];
        return parts.next().is_none().then_some(rgb);
    }
    if let Some(color) = named_color(v) {
        return Some(color);
    }
    let s = v.trim_start_matches('#');
    if s.len() == 3 && s.is_ascii() {
        let v = u16::from_str_radix(s, 16).ok()?;
        return Some([
            ((v >> 8) * 17) as u8,
            (((v >> 4) & 15) * 17) as u8,
            ((v & 15) * 17) as u8,
            255,
        ]);
    }
    if s.len() != 6 {
        return None;
    }
    let x = u32::from_str_radix(s, 16).ok()?;
    Some([(x >> 16) as u8, (x >> 8) as u8, x as u8, 255])
}
/// A name such as `red`, which draw.io hands on to the browser as it is.
/// `transparent` is no color, and neither are the words of draw.io itself.
fn named_color(name: &str) -> Option<Color> {
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let c: svgtypes::Color = name.parse().ok()?;
    (c.alpha == 255).then_some([c.red, c.green, c.blue, 255])
}
fn label(page: &mut Page, bounds: Box2, text: &str, size: f32) -> Result<()> {
    let text = &text[..text.floor_char_boundary(4096)];
    let size = size.clamp(1., 512.);
    let bounds = Box2::new(bounds.x, bounds.y, bounds.w.max(1.), bounds.h.max(size));
    if !text.trim().is_empty() {
        page.items.push(Item::Text(TextBox {
            bounds,
            text: text.to_owned(),
            size,
            color: INK,
            ..Default::default()
        }));
    }
    Ok(())
}
fn reference(d: &mut Document, p: &mut Page, b: Box2, s: &str, link: bool) -> Result<()> {
    ensure!(
        s.len() <= 4096 && d.external.len() < 1024,
        "reference limit"
    );
    ensure!(b.w >= 0. && b.h >= 0., "invalid resource bounds");
    d.external.push(s.into());
    if link {
        p.links.push((b, s.into()))
    } else {
        let b = Box2::new(b.x, b.y, b.w.max(1.), b.h.max(1.));
        p.items.push(Item::Placeholder {
            bounds: b,
            reference: s.into(),
        })
    }
    Ok(())
}
// Charge expanded geometry, including groups, before retaining another page.
const SCENE_LIMIT: usize = 600_000;
fn scene_cost(items: &[Item]) -> usize {
    items
        .iter()
        // Whoever makes shadows counts them on their own.
        .filter(|i| !matches!(i, Item::Shadow(_)))
        .map(|i| {
            32 + match i {
                Item::Text(t) => t.text.len() * 4,
                Item::Shape(s) => s.path.points().len(),
                Item::Connector { points, .. } => points.len(),
                Item::Group { items, .. } => scene_cost(items),
                _ => 0,
            }
        })
        .sum()
}
fn push_page(d: &mut Document, p: Page) -> Result<()> {
    push_page_with_limit(d, p, SCENE_LIMIT)
}
fn push_page_with_limit(d: &mut Document, p: Page, limit: usize) -> Result<()> {
    ensure!(
        d.pages.len() < 64
            && d.pages
                .iter()
                .chain([&p])
                .map(|p| scene_cost(&p.items))
                .sum::<usize>()
                <= limit,
        "expanded scene limit"
    );
    d.pages.push(p);
    Ok(())
}
/// Sniff a bounded attachment. References are inert and untrusted.
///
/// On wasm32 there are no system fonts. Use [`crate::SvgFonts::parse`] to
/// supply fonts for standalone SVG text.
pub fn parse(bytes: &[u8]) -> Result<Document> {
    parse_impl(bytes, None)
}

/// [`parse`], with what a label shows for the name of the file and the time.
pub fn parse_as(bytes: &[u8], shown: &crate::Shown) -> Result<Document> {
    parse_cached(bytes, None, &HashMap::new(), shown)
}

fn push_session(d: &mut Document, session: &crate::edit::DiagramSession) -> Result<()> {
    for page in session.pages() {
        push_page(d, page.lower()?)?;
    }
    Ok(())
}

fn parse_impl(bytes: &[u8], fonts: Option<&svg::SvgFonts>) -> Result<Document> {
    parse_cached(bytes, fonts, &HashMap::new(), &Default::default())
}
pub(crate) fn parse_cached(
    bytes: &[u8],
    fonts: Option<&svg::SvgFonts>,
    cache: &HashMap<&str, &str>,
    shown: &crate::Shown,
) -> Result<Document> {
    ensure!(
        bytes.len() <= crate::MAX_DOCUMENT_BYTES,
        crate::FILE_TOO_LARGE
    );
    // A package can be as large as any other file: only what is needed of it
    // is unpacked.
    if bytes.starts_with(b"\x89PNG") {
        ensure!(bytes.len() <= MAX, "attachment too large");
    }
    let mut d = Document::default();
    if bytes.starts_with(b"PK") {
        if let Some(imported) = crate::import::import_zip_package(bytes)? {
            for p in imported.session.pages() {
                push_page(&mut d, p.lower()?)?;
            }
        } else {
            office::package(&mut d, bytes)?;
        }
    } else if bytes.starts_with(cfb::CFB_MAGIC) || bytes.starts_with(vsd::VSD_RAW_MAGIC) {
        vsd::load(&mut d, bytes)?;
    } else {
        let stripped = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
        let trimmed = stripped.trim_ascii_start();
        if trimmed.starts_with(b"{") || trimmed.starts_with(b"[") {
            let imported = crate::import::import_json_bytes(stripped, None)?
                .ok_or_else(|| anyhow::anyhow!("unsupported drawing"))?;
            for p in imported.session.pages() {
                push_page(&mut d, p.lower()?)?;
            }
        } else if !trimmed.starts_with(b"<")
            && !pdf::is(bytes)
            && let Some(imported) = crate::import::import_text(stripped, None)?
        {
            push_session(&mut d, &imported.session)?;
        } else {
            let held;
            let web = drawio::web_xml(bytes)?;
            let s = if let Some(xml) = web.as_deref() {
                xml
            } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                held = drawio::png(bytes)?;
                &held
            } else if pdf::is(bytes) {
                held = pdf::diagram(bytes)?;
                &held
            } else {
                std::str::from_utf8(stripped)?
            };
            let doc = match document_xml(s, &USUAL) {
                // Pictures in a flat drawing take more room than other XML has.
                Err(_) if odg::is_flat(s) => {
                    let (session, _) = crate::edit::DiagramSession::from_odg(bytes)?;
                    push_session(&mut d, &session)?;
                    return Ok(d);
                }
                read => read?,
            };
            let root = doc.root_element();
            match tag(root) {
                "document" => {
                    let (session, _) = crate::edit::DiagramSession::from_odg(bytes)?;
                    push_session(&mut d, &session)?;
                }
                "svg" => {
                    if let Some(content) = field(root, "content") {
                        drawio::load(&mut d, xml(content)?.root_element(), shown)?
                    } else if let Some(imported) = crate::import::import_miro_svg_node(s, root)? {
                        for p in imported.session.pages() {
                            push_page(&mut d, p.lower()?)?;
                        }
                    } else {
                        svg::load(&mut d, s, root, fonts)?
                    }
                }
                "graphml" => {
                    let imported = crate::import::import_graphml_node(root)?;
                    for p in imported.session.pages() {
                        push_page(&mut d, p.lower()?)?;
                    }
                }
                "mxfile" | "mxGraphModel" => drawio::load_cached(&mut d, root, cache, shown)?,
                "sp" | "cxnSp" | "spPr" | "prstGeom" | "grpSp" | "wsDr" | "spTree" | "pic" => {
                    office::drawing(&mut d, root)?
                }
                "document-content" => office::odf(&mut d, root)?,
                "PageContents" => visio::part(&mut d, root, "Page")?,
                _ => bail!("unsupported drawing"),
            }
        }
    }
    ensure!(
        !d.pages.is_empty() && d.pages.len() <= 64,
        "invalid page count"
    );
    for p in &d.pages {
        ensure!(
            p.width >= 1. && p.height >= 1. && p.width <= 100000. && p.height <= 100000.,
            "invalid page size"
        )
    }
    Ok(d)
}
