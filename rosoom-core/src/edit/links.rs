// SPDX-License-Identifier: MPL-2.0
//! The links of the shapes of a file, for a PDF of an edited drawing.
use super::{DiagramPage, rotate_point};
use crate::Box2;
use roxmltree::Node;
use std::collections::HashMap;

/// As long as a link of a drawing can be, and as many as a page can have.
const LONGEST: usize = 4096;
const MOST: usize = 1024;

fn usable(link: &str) -> Option<&str> {
    let link = link.trim();
    (!link.is_empty() && link.len() <= LONGEST).then_some(link)
}

/// The links that stand in the cells of a page themselves, under the name that
/// `key` gives a cell. Most stand around them, with the names and values.
pub(crate) fn capture(
    model: Node,
    key: impl Fn(Node) -> Option<String>,
) -> HashMap<String, String> {
    let cells = model.descendants().filter(|n| n.has_tag_name("mxCell"));
    cells
        .filter_map(|cell| {
            let link = usable(cell.attribute("link")?)?;
            Some((key(cell)?, link.to_owned()))
        })
        .take(MOST)
        .collect()
}

impl DiagramPage {
    /// The original draw.io diagram identifier used by data:page/id links.
    pub fn diagram_id(&self) -> Option<&str> {
        self.origin.diagram_id()
    }

    /// Where the shapes with a link are that are shown, and their links.
    pub fn links(&self) -> Vec<(Box2, String)> {
        let links = self.origin.links().filter(|links| !links.is_empty());
        let link = |n: &super::DiagramNode| {
            let own = links.and_then(|links| links.get(&format!("n{}", n.id)));
            own.map(String::as_str)
                .or_else(|| usable(n.data.as_ref()?.value("link")?))
                .map(str::to_owned)
        };
        let hidden = self.hidden();
        let shown = self.nodes.iter().filter(|n| !hidden.contains(&n.id));
        shown
            .filter_map(|n| {
                let link = link(n)?;
                let (b, middle) = (n.bounds, n.bounds.center());
                let corners = [
                    (b.x, b.y),
                    (b.x + b.w, b.y),
                    (b.x + b.w, b.y + b.h),
                    (b.x, b.y + b.h),
                ]
                .map(|corner| rotate_point(corner, middle, n.rotation_deg));
                let least = |at: fn(&(f32, f32)) -> f32| {
                    corners.iter().map(at).fold(f32::INFINITY, f32::min)
                };
                let most = |at: fn(&(f32, f32)) -> f32| {
                    corners.iter().map(at).fold(f32::NEG_INFINITY, f32::max)
                };
                let (x, y) = (least(|p| p.0), least(|p| p.1));
                let area = Box2::new(x, y, most(|p| p.0) - x, most(|p| p.1) - y);
                Some((area, link))
            })
            .take(MOST)
            .collect()
    }
}
