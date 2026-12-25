// SPDX-License-Identifier: MPL-2.0
//! Cropping pictures, and keeping proportions.
use super::caption::{set_style, style_value};
use super::*;
use crate::crop::{Corners, Crop};

/// The smallest part of a picture that can be left, in units of the page.
const SMALLEST: f32 = 8.;

impl DiagramNode {
    /// A picture that may be cropped. Logos are never changed.
    fn photo(&self) -> Option<&crate::embedded::Picture> {
        if self.cloud_style.is_some() {
            return None;
        }
        self.picture.as_deref().filter(|p| !p.label && p.is_shown())
    }

    /// draw.io's "constrain proportions": the shape grows evenly.
    pub fn keeps_ratio(&self) -> bool {
        if let Some(raw) = self.cloud_style.as_deref() {
            return style_value(raw, "aspect") == Some("fixed");
        }
        match self.picture.as_deref() {
            Some(pic) => pic.fixed,
            None => style_value(&self.source_style, "aspect") == Some("fixed"),
        }
    }

    fn keep_ratio(&mut self, on: bool) {
        let value = on.then_some("fixed");
        if let Some(raw) = self.cloud_style.as_deref() {
            let mut style = raw.to_owned();
            set_style(&mut style, "aspect", value);
            self.cloud_style = Some(style.into());
        } else if let Some(pic) = self.picture.as_deref() {
            self.picture = Some(std::sync::Arc::new(pic.with_style("aspect", value)));
        } else {
            let mut style = if self.source_style.is_empty() {
                self.kind.drawio_style().to_owned()
            } else {
                self.source_style.to_string()
            };
            set_style(&mut style, "aspect", value);
            self.put_style(style);
        }
    }
}

impl DiagramPage {
    /// A picture that can be cropped: where all of it would be, and the part
    /// that is shown. Both are upright, also when the picture is turned.
    pub fn crop_boxes(&self, id: u64) -> Option<(Box2, Box2)> {
        let node = self.nodes.iter().find(|n| n.id == id)?;
        let pic = node.photo()?;
        let b = node.bounds;
        Some((pic.mirrored(pic.whole(b), b), pic.mirrored(pic.rect(b), b)))
    }

    /// A page with all of the picture and nothing else.
    pub fn whole_picture(&self, id: u64) -> Option<Page> {
        let (all, _) = self.crop_boxes(id)?;
        let pic = self.nodes.iter().find(|n| n.id == id)?.photo()?;
        let mut page = Page::new("", all.w, all.h);
        let b = Box2::new(0., 0., all.w, all.h);
        let mut items = Vec::new();
        pic.with_style("clipPath", None).fill(&mut items, b);
        page.items = match pic.mirror(b) {
            Some(transform) => vec![Item::Group {
                opacity: 1.,
                transform,
                clip: None,
                items,
            }],
            None => items,
        };
        Some(page)
    }
}

impl DiagramSession {
    fn open_node(&self, page: usize, id: u64) -> Result<usize> {
        let page = self.pages.get(page).context("page index out of bounds")?;
        let at = page
            .nodes
            .iter()
            .position(|n| n.id == id && page.layers[n.layer].editable())
            .context("node not found")?;
        ensure!(!page.nodes[at].locked, "node is locked");
        Ok(at)
    }

    /// Show only this part of a picture. `part` is upright, as given by
    /// [`DiagramPage::crop_boxes`]. False when that changes nothing.
    pub fn crop_picture(&mut self, page: usize, id: u64, part: Box2) -> Result<bool> {
        validate_box(part)?;
        let at = self.open_node(page, id)?;
        let sheet = &self.pages[page];
        let (all, shown) = sheet.crop_boxes(id).context("not a picture")?;
        let node = &sheet.nodes[at];
        let pic = node.photo().context("not a picture")?;
        // Never more than the picture has.
        let w = part.w.clamp(SMALLEST.min(all.w), all.w);
        let h = part.h.clamp(SMALLEST.min(all.h), all.h);
        let part = Box2::new(
            part.x.min(all.x + all.w - w).max(all.x),
            part.y.min(all.y + all.h - h).max(all.y),
            w,
            h,
        );
        let same = |a: f32, b: f32| (a - b).abs() < 0.01;
        if same(part.x, shown.x)
            && same(part.y, shown.y)
            && same(part.w, shown.w)
            && same(part.h, shown.h)
        {
            return Ok(false);
        }
        // The style counts from the picture's own left and top.
        let own = pic.mirrored(part, all);
        let crop = Crop {
            part: Box2::new(
                (own.x - all.x) / all.w,
                (own.y - all.y) / all.h,
                own.w / all.w,
                own.h / all.h,
            ),
            corners: pic.crop.map_or(Corners::Round(0.), |c| c.corners),
        };
        let style = (!crop.is_whole()).then(|| crop.style());
        let mut new = pic.with_style("clipPath", style.as_deref());
        new = new.with_style("aspect", Some("fixed"));
        // The part stays where it is on the page, also when it is turned.
        let (cx, cy) = node.bounds.center();
        let (px, py) = part.center();
        let (x, y) = rotate_point((px, py), (cx, cy), node.rotation_deg);
        let bounds = Box2::new(x - w / 2., y - h / 2., w, h);
        validate_box(bounds)?;
        let mut updated = sheet.translated(&[(at, bounds)])?;
        updated.nodes[at].bounds = bounds;
        updated.nodes[at].picture = Some(std::sync::Arc::new(new));
        self.checkpoint();
        self.pages[page] = updated;
        Ok(true)
    }

    /// Keep the proportions of these shapes from now on, or stop that.
    pub fn keep_ratio(&mut self, page: usize, ids: &[u64], on: bool) -> Result<bool> {
        let mut changed = Vec::new();
        for &id in ids {
            let at = self.open_node(page, id)?;
            let node = &self.pages[page].nodes[at];
            if !node.group && node.keeps_ratio() != on {
                changed.push(at);
            }
        }
        if changed.is_empty() {
            return Ok(false);
        }
        self.checkpoint();
        for at in changed {
            let sheet = &self.pages[page];
            let mut node = sheet.nodes[at].clone();
            sheet.restyle(&mut node, |n| {
                n.keep_ratio(on);
                Ok(())
            })?;
            self.pages[page].nodes[at] = node;
        }
        Ok(true)
    }
}
