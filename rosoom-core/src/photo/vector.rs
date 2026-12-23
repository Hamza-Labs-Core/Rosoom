// SPDX-License-Identifier: MPL-2.0
//! SVG files as other programs write them. Logos have to follow strict rules,
//! and so does every SVG inside a diagram. A picture that someone inserts may
//! use styles, masks or filters: it is written again in the simple form, or
//! painted when it has parts that the simple form does not have.
use anyhow::{Result, ensure};
use image::{ImageDecoder, ImageReader};
use roxmltree::Node;
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Why an SVG file is not inserted.
pub const UNREADABLE_SVG: &str = "The SVG file has parts that cannot be read";
const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_NODES: u32 = 100_000;
/// Pictures inside the file, together.
const MAX_PIXELS: u64 = 64_000_000;
/// The longer side of a painted one.
const SIDE: f32 = 2048.;
/// How often every pixel can be painted by masks, filters and the like.
const MAX_PASSES: f32 = 300.;

/// Paint a drawing at this size, as straight RGBA.
pub type Draw<'a> = &'a dyn Fn(&usvg::Tree, u32, u32) -> Option<Vec<u8>>;

pub(super) enum Vector {
    Simple(String),
    Painted(image::RgbaImage),
}

/// The drawing without scripts, notes and names of other files, and its size.
pub(super) fn read(text: &str, draw: Draw) -> Result<(Vector, (f32, f32))> {
    ensure!(text.len() <= MAX_BYTES, super::TOO_LARGE);
    let options = roxmltree::ParsingOptions {
        // Some programs name their own namespaces there. Entities are bounded,
        // and none is read from another file.
        allow_dtd: true,
        nodes_limit: MAX_NODES,
        ..Default::default()
    };
    let xml = roxmltree::Document::parse_with_options(text, options)?;
    ensure!(
        xml.root_element().has_tag_name((SVG, "svg")),
        "not a picture"
    );
    check(xml.root_element())?;

    let pixels = AtomicU64::new(0);
    let mut options = crate::formats::svg::options();
    options.image_href_resolver.resolve_data = Box::new(|_, bytes, _| {
        let kind = image_kind(&bytes);
        let size = kind.and_then(|_| size(&bytes)).unwrap_or(MAX_PIXELS);
        if pixels.fetch_add(size, Ordering::Relaxed) + size > MAX_PIXELS {
            return None;
        }
        Some(kind?(bytes))
    });
    let tree = usvg::Tree::from_xmltree(&xml, &options)?;
    ensure!(pixels.load(Ordering::Relaxed) <= MAX_PIXELS, UNREADABLE_SVG);
    let size = (tree.size().width(), tree.size().height());

    // Written again there are only shapes left: no notes, no names, no editor.
    let simple = tree.to_string(&usvg::WriteOptions {
        coordinates_precision: 5,
        ..Default::default()
    });
    if crate::cloud::read_svg(simple.as_bytes()).is_ok() {
        return Ok((Vector::Simple(simple), size));
    }
    let area = size.0 * size.1;
    ensure!(passes(tree.root(), area, 0)? <= MAX_PASSES, UNREADABLE_SVG);
    let long = size.0.max(size.1);
    let scale = (long * 4.).clamp(512., SIDE) / long;
    let side = |v: f32| ((v * scale).round() as u32).max(1);
    let (w, h) = (side(size.0), side(size.1));
    let picture = draw(&tree, w, h).and_then(|rgba| image::RgbaImage::from_raw(w, h, rgba));
    let picture = picture.ok_or_else(|| anyhow::anyhow!(UNREADABLE_SVG))?;
    Ok((Vector::Painted(picture), size))
}

const SVG: &str = "http://www.w3.org/2000/svg";

/// Refuse what would be missing from the picture, and what takes too long.
fn check(root: Node) -> Result<()> {
    let mut ids = HashMap::new();
    let (mut markers, mut corners) = (0usize, 0usize);
    for n in root.descendants().filter(Node::is_element) {
        if let Some(id) = n.attribute("id") {
            ids.entry(id).or_insert(n);
        }
        let name = n.tag_name().name();
        if name == "image" {
            // Only what is in the file itself is ever read.
            let kept = href(n).is_none_or(|v| {
                let v = v.trim_start();
                ["png", "jpeg", "jpg", "gif", "webp"].iter().any(|kind| {
                    v.strip_prefix("data:image/")
                        .is_some_and(|rest| rest.starts_with(kind))
                })
            });
            ensure!(kept, UNREADABLE_SVG);
        }
        // Text of a web page, unless something else stands in for it.
        ensure!(
            name != "foreignObject"
                || n.ancestors().any(|a| a.tag_name().name() == "switch")
                || n.descendants().filter(Node::is_text).all(|t| t
                    .text()
                    .unwrap_or_default()
                    .trim()
                    .is_empty()),
            UNREADABLE_SVG
        );
        if name == "marker" {
            markers += n.descendants().count();
        }
        corners += n
            .attribute("d")
            .or(n.attribute("points"))
            .map_or(0, str::len)
            / 4;
    }
    // A marker can stand at every corner.
    ensure!(markers.saturating_mul(corners) <= 4_000_000, UNREADABLE_SVG);
    let mut left = MAX_NODES;
    walk(root, &ids, 0, &mut left)
}

fn href<'a>(n: Node<'a, '_>) -> Option<&'a str> {
    n.attribute("href")
        .or_else(|| n.attribute(("http://www.w3.org/1999/xlink", "href")))
}

/// Count every element as often as it is drawn: one can stand for many.
fn walk<'a, 'b>(
    n: Node<'a, 'b>,
    ids: &HashMap<&str, Node<'a, 'b>>,
    depth: usize,
    left: &mut u32,
) -> Result<()> {
    ensure!(depth <= 100 && *left > 0, UNREADABLE_SVG);
    *left -= 1;
    if n.tag_name().name() == "use"
        && let Some(target) = href(n)
            .and_then(|v| v.trim().strip_prefix('#'))
            .and_then(|id| ids.get(id))
    {
        // One that draws itself is left out later.
        ensure!(!n.ancestors().any(|a| a == *target), UNREADABLE_SVG);
        walk(*target, ids, depth + 1, left)?;
    }
    for child in n.children().filter(Node::is_element) {
        walk(child, ids, depth + 1, left)?;
    }
    Ok(())
}

type Kind = fn(Arc<Vec<u8>>) -> usvg::ImageKind;

fn image_kind(bytes: &[u8]) -> Option<Kind> {
    Some(match image::guess_format(bytes).ok()? {
        image::ImageFormat::Png => usvg::ImageKind::PNG,
        image::ImageFormat::Jpeg => usvg::ImageKind::JPEG,
        image::ImageFormat::Gif => usvg::ImageKind::GIF,
        image::ImageFormat::WebP => usvg::ImageKind::WEBP,
        _ => return None,
    })
}

fn size(bytes: &[u8]) -> Option<u64> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format();
    let (w, h) = reader.ok()?.into_decoder().ok()?.dimensions();
    Some(u64::from(w) * u64::from(h))
}

/// How often the whole picture is painted by layers of its groups.
fn passes(group: &usvg::Group, area: f32, depth: usize) -> Result<f32> {
    ensure!(depth <= 200, UNREADABLE_SVG);
    let mut sum = 0.;
    if group.should_isolate() {
        let b = group.abs_layer_bounding_box();
        let part = (b.width() * b.height() / area).clamp(0.0005, 1.);
        let steps: usize = group.filters().iter().map(|f| f.primitives().len()).sum();
        let shapes = usize::from(group.clip_path().is_some()) + usize::from(group.mask().is_some());
        sum += part * (1 + 3 * steps + 2 * shapes) as f32;
    }
    for child in group.children() {
        if let usvg::Node::Group(g) = child {
            sum += passes(g, area, depth + 1)?;
        }
    }
    Ok(sum)
}
