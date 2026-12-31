// SPDX-License-Identifier: MPL-2.0
//! Export styling operates on a detached page, never the saved document.
#[cfg(test)]
use crate::INK;
use crate::{
    Color,
    edit::{DiagramPage, Lettering, PlainInk},
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Background {
    #[default]
    Any,
    Light,
    Dark,
    White,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct PictureOptions {
    pub target: Background,
}

fn luminance([r, g, b, _]: Color) -> f64 {
    let linear = |v: u8| {
        let n = f64::from(v) / 255.;
        if n <= 0.04045 {
            n / 12.92
        } else {
            ((n + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}
const WHITE: Color = [255; 4];
const GRAPHITE: Color = [27, 30, 37, 255];
pub(crate) fn over(c: Color, bg: Color) -> Color {
    let alpha = u32::from(c[3]);
    let mut out = WHITE;
    for i in 0..3 {
        out[i] = ((u32::from(c[i]) * alpha + u32::from(bg[i]) * (255 - alpha) + 127) / 255) as u8;
    }
    out
}

pub(crate) fn contrast(ink: Color, paper: Color) -> f64 {
    let a = luminance(over(ink, paper)) + 0.05;
    let b = luminance(paper) + 0.05;
    a.max(b) / a.min(b)
}

fn legible(c: Color, papers: [Color; 2]) -> Color {
    // A deliberately translucent stroke or label must keep its coverage.
    if c[3] < 255 || papers.iter().all(|&p| contrast(c, p) >= 3.) {
        return c;
    }
    let [a, b] = papers.map(luminance);
    let low = 3. * (a.min(b) + 0.05) - 0.05;
    let high = (a.max(b) + 0.05) / 3. - 0.05;
    // In single-paper mode there is no interval between two backgrounds.
    // Pick the nearest accessible luminance on either side of that paper.
    let target = if low >= high {
        let dark = (a.min(b) + 0.05) / 3. - 0.055;
        let light = 3. * (a.max(b) + 0.05) - 0.045;
        if dark >= 0. && (light > 1. || luminance(c) - dark < light - luminance(c)) {
            dark
        } else if light <= 1. {
            light
        } else {
            // Neither side can reach 3:1 on both papers.
            if a.min(b) + 0.05 > 1.05 * 0.05 / (a.max(b) + 0.05) {
                0.
            } else {
                1.
            }
        }
    } else {
        let gap = ((high - low) * 0.25).min(0.005);
        0.176_f64.clamp(low + gap, high - gap)
    };
    let up = luminance(c) < target;
    let mut result = c;
    let mut lo = 0.;
    let mut hi = 1.;
    for _ in 0..12 {
        let t = (lo + hi) * 0.5;
        for i in 0..3 {
            let v = f64::from(c[i]);
            result[i] = (v + t * (if up { 255. } else { 0. } - v)).round() as u8;
        }
        if (luminance(result) < target) == up {
            lo = t;
        } else {
            hi = t;
        }
    }
    result
}

pub fn balanced_ink(c: Color) -> Color {
    legible(c, [WHITE, GRAPHITE])
}

fn behind(
    page: &DiagramPage,
    hidden: &std::collections::HashSet<u64>,
    end: usize,
    (x, y): (f32, f32),
    mut papers: [Color; 2],
) -> Option<[Color; 2]> {
    for n in &page.nodes[..end] {
        if hidden.contains(&n.id) {
            continue;
        }
        let (lx, ly) = crate::edit::rotate_point((x, y), n.bounds.center(), -n.rotation_deg);
        if !n.bounds.contains(lx, ly) {
            continue;
        }
        if let Some(style) = n.cloud_style.as_deref() {
            if crate::cloud::style_sign(style).is_some() {
                continue;
            }
            return None;
        }
        if let Some(fill) = n.fill_at(lx, ly) {
            if fill[3] == 255 && end < page.nodes.len() {
                return None;
            }
            papers = papers.map(|p| over(fill, p));
        }
    }
    Some(papers)
}

// Split a segment where it enters or leaves rotated fill bounds. A fixed
// sample grid misses narrow strips, especially on long connectors.
fn crossings(
    page: &DiagramPage,
    hidden: &std::collections::HashSet<u64>,
    a: (f32, f32),
    b: (f32, f32),
) -> Vec<f32> {
    let mut cuts = vec![0., 1.];
    for n in &page.nodes {
        if hidden.contains(&n.id) || n.cloud_style.is_some() {
            continue;
        }
        let local = |p| crate::edit::rotate_point(p, n.bounds.center(), -n.rotation_deg);
        let (x, y) = local(a);
        let (u, v) = local(b);
        for (bounds, _) in n.fills().filter(|(_, c)| c[3] != 0) {
            let mut start = 0_f32;
            let mut end = 1_f32;
            for (from, delta, min, max) in [
                (x, u - x, bounds.x, bounds.x + bounds.w),
                (y, v - y, bounds.y, bounds.y + bounds.h),
            ] {
                if delta == 0. {
                    if from < min || from > max {
                        end = 0.;
                    }
                } else {
                    let lo = (min - from) / delta;
                    let hi = (max - from) / delta;
                    start = start.max(lo.min(hi));
                    end = end.min(lo.max(hi));
                }
            }
            if start < end {
                cuts.extend([start, end]);
            }
        }
    }
    cuts.sort_unstable_by(f32::total_cmp);
    cuts.dedup();
    cuts
}
fn edge_ink(source: Color, papers: [Color; 2], surfaces: &[Color]) -> Color {
    let mut best = legible(source, papers);
    if source[3] < 255 || surfaces.len() <= 2 {
        return best;
    }
    let score = |c| {
        surfaces
            .iter()
            .map(|&p| contrast(c, p))
            .fold(f64::INFINITY, f64::min)
    };
    let mut quality = score(best);
    if quality >= 3. {
        return best;
    }
    // Some combinations have no common 3:1 tone. Maximize the worst case
    // among tones which still pass on the bare canvas.
    for step in 1..=64 {
        for end in [0., 255.] {
            let mut candidate = WHITE;
            for i in 0..3 {
                let channel = f64::from(source[i]);
                candidate[i] = (channel + (end - channel) * f64::from(step) / 64.).round() as u8;
            }
            if papers.iter().any(|&p| contrast(candidate, p) < 3.) {
                continue;
            }
            let value = score(candidate);
            if value > quality {
                quality = value;
                best = candidate;
            }
            if quality >= 3. {
                return best;
            }
        }
    }
    best
}
/// Give the letters without a colour in the file the look of the screen, and
/// say which ones have it. On a picture for any background those that lie on the
/// open page are left out: they follow the rules of the picture.
fn settle_plain(
    page: &DiagramPage,
    p: &mut DiagramPage,
    papers: [Color; 2],
) -> HashMap<Lettering, PlainInk> {
    if !page.has_plain_ink() {
        return HashMap::new();
    }
    let looks = if page.background_color().is_none() && papers != [WHITE; 2] {
        // Letters of the same colour on white and on dark lie on something.
        let [light, mut looks] = page.plain_looks_on([WHITE, GRAPHITE]);
        looks.retain(|whose, look| {
            let other = light.get(whose).filter(|other| other.color == look.color);
            if let Some(other) = other
                && papers[0] == WHITE
            {
                look.halo = look.halo.or(other.halo);
            }
            other.is_some()
        });
        looks
    } else {
        let [looks] = page.plain_looks_on([crate::plain_ink::paper(Some(papers[0]))]);
        looks
    };
    // Black ones have that look already.
    let new = looks.iter().filter(|(_, look)| !look.is_usual());
    p.wear_plain_looks(&new.map(|(whose, look)| (*whose, *look)).collect());
    looks
}
impl PictureOptions {
    pub fn background(self, page: &DiagramPage) -> Option<Color> {
        page.background_color()
            .or_else(|| (self.target == Background::White).then_some(WHITE))
    }
    fn papers(self, page: &DiagramPage) -> [Color; 2] {
        if let Some(bg) = self.background(page) {
            return [bg; 2];
        }
        match self.target {
            Background::Any => [WHITE, GRAPHITE],
            Background::Dark => [GRAPHITE; 2],
            _ => [WHITE; 2],
        }
    }
    pub fn prepare(self, page: &DiagramPage) -> DiagramPage {
        let mut p = page.clone();
        let papers = self.papers(page);
        let settled = settle_plain(page, &mut p, papers);
        if self.target == Background::White {
            return p;
        }
        let hidden = page.hidden();
        if self.target == Background::Dark && luminance(papers[0]) < 0.13 {
            crate::cloud::brighten_signs(&mut p);
        }
        for (i, n) in p.nodes.iter_mut().enumerate() {
            if hidden.contains(&n.id) {
                continue;
            }
            let at = |point| behind(page, &hidden, i, point, papers);
            if let Some(mut bg) = at(n.caption_bounds().center())
                && (n.cloud_style.is_some() || n.fill.is_none_or(|fill| fill[3] != 255))
            {
                if let Some(fill) = n.fill.filter(|_| n.cloud_style.is_none()) {
                    bg = bg.map(|p| over(fill, p));
                }
                if !settled.contains_key(&Lettering::Shape(n.id)) {
                    // On a known dark surface, black lettering can still switch
                    // to white without increasing the user's chosen opacity.
                    n.text_color = match n.text_color {
                        ink @ [0, 0, 0, 1..=254] if bg[0] == bg[1] => {
                            crate::plain_ink::ink_on(ink, bg[0])
                        }
                        ink => legible(ink, bg),
                    };
                }
                if let Some(html) = n
                    .html_label
                    .as_deref()
                    .and_then(|s| crate::label::recolor(s, |c| legible(c, bg)))
                {
                    let mut parsed = crate::TextBox::default();
                    crate::label::rich(&mut parsed, &html);
                    n.runs = parsed.runs.into();
                    n.html_label = Some(html);
                }
            }
            if let Some(bg) = at(n.bounds.center()) {
                n.stroke = legible(n.stroke, bg);
            }
        }
        let walls = crate::edit::Walls::of(page);
        for e in &mut p.edges {
            if e.hidden(&hidden) || page.layers[e.layer].hidden {
                continue;
            }
            let pts = crate::edit::edge_points_past(page, e, walls.as_ref());
            if pts.len() < 2 {
                continue;
            }
            // Keep bare paper in the constraints even when a line crosses a fill.
            let mut surfaces = papers.to_vec();
            for segment in pts.windows(2) {
                let [a, b] = [segment[0], segment[1]];
                for span in crossings(page, &hidden, a, b).windows(2).take(128) {
                    let t = (span[0] + span[1]) * 0.5;
                    let point = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                    if let Some(found) = behind(page, &hidden, page.nodes.len(), point, papers) {
                        for color in found {
                            if surfaces.len() < 64 && !surfaces.contains(&color) {
                                surfaces.push(color);
                            }
                        }
                    }
                }
            }
            // Further labels name their own colour, or take the connector's.
            let labels: Vec<_> = e
                .labels
                .iter()
                .map(|l| {
                    if settled.contains_key(&Lettering::Line(e.id, Some(l.id))) {
                        return l.clone();
                    }
                    l.inked(edge_ink(l.ink(e), papers, &surfaces))
                })
                .collect();
            e.labels = labels;
            let line = e.stroke.color;
            e.stroke.color = edge_ink(line, papers, &surfaces);
            // A ring on the open page is as dark as the page, and so is one
            // whose outline is now too light for white.
            if self.target == Background::Dark
                && luminance(papers[0]) < 0.13
                && crate::arrow::has_blank(&e.stroke)
                && let Ok(built) = crate::arrow::build_connector(&pts, &e.stroke)
            {
                let faint = e.stroke.color != line && contrast(e.stroke.color, WHITE) < 3.;
                for (ring, paper) in built.head_blanks.iter().zip(&mut e.stroke.paper) {
                    let Some(b) = ring.as_ref().map(|r| r.bounds()) else {
                        continue;
                    };
                    let middle = ((b.left() + b.right()) / 2., (b.top() + b.bottom()) / 2.);
                    let end = page.nodes.len();
                    if faint || behind(page, &hidden, end, middle, papers) == Some(papers) {
                        let [r, g, b, _] = papers[0];
                        *paper = [r, g, b];
                    }
                }
            }
            let whose = Lettering::Line(e.id, None);
            if !e.label.trim().is_empty() && !settled.contains_key(&whose) {
                let ink = e.label_color.unwrap_or(crate::INK);
                e.label_color = Some(edge_ink(ink, papers, &surfaces));
            }
        }
        p
    }
    pub fn frame_ink(self, page: &DiagramPage) -> Color {
        let bg = self.papers(page);
        if self.target == Background::Dark && luminance(bg[0]) < 0.13 {
            crate::cloud::DARK_SIGN_INK
        } else {
            crate::cloud::SIGN_INK
        }
    }
}

impl DiagramPage {
    /// Give letters without a colour these looks for good, for a picture of
    /// some of the page: what lies under them there may not be in it. Never for
    /// a page that is saved.
    pub fn wear_plain_looks(&mut self, looks: &HashMap<Lettering, PlainInk>) {
        for n in self.nodes.iter_mut().filter(|n| n.plain_ink()) {
            if let Some(look) = looks.get(&Lettering::Shape(n.id)) {
                (n.text_color, n.halo, n.plain_ink) = (look.color, look.halo.is_some(), false);
            }
        }
        for e in &mut self.edges {
            if e.plain_ink()
                && let Some(look) = looks.get(&Lettering::Line(e.id, None))
            {
                (e.label_color, e.halo, e.plain_ink) = (Some(look.color), look.halo, false);
            }
            for l in e.labels.iter_mut().filter(|l| l.plain_ink()) {
                if let Some(look) = looks.get(&Lettering::Line(e.id, Some(l.id))) {
                    *l = l.inked(look.color);
                    l.halo = look.halo;
                }
            }
        }
    }

    /// World-space viewport shared by image, vector and print exports.
    pub fn picture_bounds(&self) -> crate::Box2 {
        self.drawing_bounds(16.)
            .unwrap_or_else(|| crate::Box2::new(0., 0., self.width, self.height))
    }

    pub(crate) fn drawing_bounds(&self, gutter: f32) -> Option<crate::Box2> {
        use crate::{
            Box2,
            edit::{resolve_page_connectors, rotate_point},
        };
        let hidden = self.hidden();
        let (mut left, mut top, mut right, mut bottom) = (
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        );
        let mut include = |(x, y): (f32, f32), dx: f32, dy: f32| {
            left = left.min(x - dx);
            top = top.min(y - dy);
            right = right.max(x + dx);
            bottom = bottom.max(y + dy);
        };
        for n in self.nodes.iter().filter(|n| !hidden.contains(&n.id)) {
            if !n.label.is_empty() {
                let b = n.caption_bounds();
                let width = n
                    .label
                    .lines()
                    .map(|s| {
                        s.chars()
                            .map(|ch| if ch.is_ascii_lowercase() { 0.65 } else { 1. })
                            .sum::<f32>()
                    })
                    .fold(0., f32::max)
                    * n.font_size;
                // SVG frame titles start beside the 20px sign. Include the
                // far end in the correct reading direction, even on narrow frames.
                if n.frame.is_some() && b.w >= 54. && n.bounds.h >= 36. {
                    let x = if crate::edit::label_rtl(n.rtl, &n.label) {
                        b.x + b.w - 38. - width
                    } else {
                        b.x + 38. + width
                    };
                    for y in [b.y, b.y + b.h] {
                        include(
                            rotate_point((x, y), n.bounds.center(), n.rotation_deg),
                            0.,
                            0.,
                        );
                    }
                } else if width > b.w {
                    for dx in [-width / 2., width / 2.] {
                        let (cx, cy) = b.center();
                        include(
                            rotate_point((cx + dx, cy), n.bounds.center(), n.rotation_deg),
                            b.h / 2.,
                            b.h / 2.,
                        );
                    }
                }
            }
            for b in std::iter::once(n.bounds)
                .chain((!n.label.is_empty()).then(|| n.caption_bounds()))
                .chain(n.service_name().map(|_| n.service_bounds()))
            {
                let half = n.stroke_width * 0.5;
                for x in [b.x, b.x + b.w] {
                    for y in [b.y, b.y + b.h] {
                        include(
                            rotate_point((x, y), n.bounds.center(), n.rotation_deg),
                            half,
                            half,
                        );
                    }
                }
            }
        }
        for conn in resolve_page_connectors(self) {
            if conn.points.len() < 2 {
                continue;
            }
            let half = conn.stroke.width * 0.5;
            for (i, &pt) in conn.points.iter().enumerate() {
                let arrow = (i == 0 && conn.stroke.start_arrow)
                    || (i + 1 == conn.points.len() && conn.stroke.end_arrow);
                let d = if arrow {
                    let (hl, hw) = crate::arrow::head_size(&conn.stroke, i == 0);
                    half + hl.max(hw)
                } else {
                    half
                };
                include(pt, d, d);
            }
            for lbl in conn.labels.into_iter().map(|c| c.text) {
                let (tw, th) = crate::arrow::estimate_label_size(&lbl.text, lbl.size);
                let char_w = lbl
                    .text
                    .lines()
                    .map(|l| l.chars().count() as f32)
                    .fold(0.0f32, f32::max)
                    * (lbl.size * 0.55);
                include(
                    lbl.bounds.center(),
                    (tw * 0.5).max(char_w * 0.5).max(60.0),
                    (th * 0.5).max(14.0),
                );
            }
        }
        if !left.is_finite() {
            return None;
        }
        Some(Box2::new(
            left - gutter,
            top - gutter,
            right - left + 2. * gutter,
            bottom - top + 2. * gutter,
        ))
    }
}
/// Straight RGBA from the renderer. JPEG callers paint opaque paper first.
pub fn encode_picture(pixels: &[u8], (w, h): (u32, u32), webp: bool) -> anyhow::Result<Vec<u8>> {
    use image::{
        ExtendedColorType, ImageEncoder,
        codecs::{jpeg::JpegEncoder, webp::WebPEncoder},
    };
    anyhow::ensure!(
        u64::from(w) * u64::from(h) == pixels.len() as u64 / 4 && pixels.len().is_multiple_of(4),
        "invalid raster"
    );
    let mut bytes = Vec::new();
    if webp {
        WebPEncoder::new_lossless(&mut bytes).write_image(
            pixels,
            w,
            h,
            ExtendedColorType::Rgba8,
        )?;
    } else {
        let rgb: Vec<u8> = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[1], c[2]])
            .collect();
        JpegEncoder::new_with_quality(&mut bytes, 92).write_image(
            &rgb,
            w,
            h,
            ExtendedColorType::Rgb8,
        )?;
    }
    Ok(bytes)
}

pub fn png_metadata(xml: &str) -> String {
    percent_encoding::utf8_percent_encode(xml, percent_encoding::NON_ALPHANUMERIC).to_string()
}

/// Encode one or more straight-RGBA frames into an infinitely looping `.gif`.
pub fn encode_gif(
    frames: &[Vec<u8>],
    (w, h): (u32, u32),
    delay_ms: u32,
) -> anyhow::Result<Vec<u8>> {
    use image::{
        Delay, Frame, RgbaImage,
        codecs::gif::{GifEncoder, Repeat},
    };
    anyhow::ensure!(
        !frames.is_empty() && w > 0 && h > 0,
        "invalid GIF dimensions"
    );
    let expected = u64::from(w) * u64::from(h) * 4;
    let delay = Delay::from_numer_denom_ms(delay_ms.clamp(20, 10_000), 1);
    let mut bytes = Vec::new();
    {
        let mut encoder = GifEncoder::new_with_speed(&mut bytes, 10);
        encoder.set_repeat(Repeat::Infinite)?;
        for raw in frames {
            anyhow::ensure!(raw.len() as u64 == expected, "invalid GIF frame raster");
            let img = RgbaImage::from_raw(w, h, raw.clone())
                .ok_or_else(|| anyhow::anyhow!("invalid GIF frame buffer"))?;
            encoder.encode_frame(Frame::from_parts(img, 0, 0, delay))?;
        }
    }
    Ok(bytes)
}

/// Decode all frames of a `.gif` into `(width, height, rgba8)` tuples.
pub fn decode_gif_frames(bytes: &[u8]) -> anyhow::Result<Vec<(u32, u32, Vec<u8>)>> {
    use image::{AnimationDecoder, codecs::gif::GifDecoder};
    let decoder = GifDecoder::new(std::io::Cursor::new(bytes))?;
    let frames = decoder.into_frames().collect_frames()?;
    Ok(frames
        .into_iter()
        .map(|f| {
            let buf = f.into_buffer();
            let (w, h) = buf.dimensions();
            (w, h, buf.into_raw())
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Box2,
        edit::{DiagramSession, NodeKind},
        write::*,
    };
    #[test]
    fn a_ring_on_a_dark_page_is_dark() -> anyhow::Result<()> {
        use crate::{Arrow::ErZeroToMany, edit::Port};
        let mut s = DiagramSession::new_blank(600., 200.)?;
        let mut ids = Vec::new();
        for x in [20., 400.] {
            let place = Box2::new(x, 50., 80., 60.);
            ids.push(s.add_node(0, NodeKind::Rectangle, place, "a")?);
        }
        s.add_edge(0, (ids[0], Port::East), (ids[1], Port::West), false, "")?;
        let mut page = s.pages()[0].clone();
        let stroke = &mut page.edges[0].stroke;
        stroke.color = [0, 0, 0, 255];
        (stroke.end_arrow, stroke.end_fill) = (true, true);
        stroke.end_kind = ErZeroToMany;
        let ring = |target, page: &DiagramPage| {
            let p = PictureOptions { target }.prepare(page);
            p.edges[0].stroke.paper[1]
        };
        assert_ne!(ring(Background::Dark, &page), [255; 3]);
        assert_eq!(ring(Background::White, &page), [255; 3]);
        // The page of the file is white, and stays so.
        page.background = Some("#FFFFFF".into());
        assert_eq!(ring(Background::Dark, &page), [255; 3]);
        Ok(())
    }
    #[test]
    fn preserve_paper_and_filled_text() -> anyhow::Result<()> {
        let mut s = DiagramSession::new_blank(200., 100.)?;
        for (i, kind) in [NodeKind::Rectangle, NodeKind::TextBox]
            .into_iter()
            .enumerate()
        {
            s.add_node(0, kind, Box2::new(90. * i as f32, 10., 80., 60.), "test")?;
        }
        let before = write_drawio(&s)?;
        let mut test_page = s.pages()[0].clone();
        let near_black = [9, 10, 11, 255];
        test_page.nodes[1].text_color = near_black;
        assert_ne!(
            PictureOptions::default().prepare(&test_page).nodes[1].text_color,
            near_black
        );
        assert_eq!(
            PictureOptions {
                target: Background::White
            }
            .prepare(&test_page),
            test_page
        );
        let opts = PictureOptions {
            target: Background::Dark,
        };
        let page = opts.prepare(&s.pages()[0]);
        assert_eq!(page.nodes[0].text_color, INK);
        assert_ne!(page.nodes[1].text_color, INK);
        assert_eq!(write_drawio(&s)?, before);
        let xml = before.replace("<mxGraphModel ", r##"<mxGraphModel background="#112233" "##);
        let saved = DiagramSession::from_drawio(xml.as_bytes())?;
        assert_eq!(opts.background(&saved.pages()[0]), Some([17, 34, 51, 255]));
        assert!(write_svg(&saved, 0)?.contains("#112233"));
        Ok(())
    }

    #[test]
    fn translucent_custom_ink_survives_picture_preparation() -> anyhow::Result<()> {
        let mut s = DiagramSession::new_blank(300., 200.)?;
        let id = s.add_node(0, NodeKind::TextBox, Box2::new(10., 10., 90., 40.), "label")?;
        let cell = crate::edit::Cell::Shape(id);
        for (hex, percent, expected) in [
            ("#112233", 35, [17, 34, 51, 89]),
            ("#000000", 0, [0; 4]),
            ("#000000", 35, [0, 0, 0, 89]),
        ] {
            let style = s.pages()[0].style_text(cell).unwrap();
            s.set_style_text(
                0,
                cell,
                &format!("{style};fontColor={hex};textOpacity={percent};"),
            )?;
            let page = &s.pages()[0];
            for target in [Background::Any, Background::Light, Background::Dark] {
                let shown = PictureOptions { target }.prepare(page).nodes[0].text_color;
                if target == Background::Dark && expected == [0, 0, 0, 89] {
                    assert_eq!(shown, [255, 255, 255, 89]);
                    assert!(contrast(shown, GRAPHITE) >= 3.);
                } else {
                    assert_eq!(shown, expected, "{target:?}");
                }
            }
            assert_eq!(page.nodes[0].text_color, expected);
        }
        Ok(())
    }

    #[test]
    fn crop_and_composite() -> anyhow::Result<()> {
        let mut s = DiagramSession::new_blank(800., 600.)?;
        s.add_node(
            0,
            NodeKind::TextBox,
            Box2::new(-120., -80., 100., 60.),
            "outside",
        )?;
        let mut p = s.pages()[0].clone();
        let b = p.picture_bounds();
        assert_eq!((b.x, b.y, b.w, b.h), (-136., -96., 132., 92.));
        assert!(write_svg(&s, 0)?.contains("viewBox=\"-136 -96 132 92\""));
        p.nodes[0].text_color = [0, 0, 0, 90];
        p.background = Some("#1b1e25".into());
        let ink = PictureOptions::default().prepare(&p).nodes[0].text_color;
        assert!(contrast(ink, GRAPHITE) >= 3.);
        assert_eq!(ink[3], 90);
        assert_eq!(p.nodes[0].text_color, [0, 0, 0, 90]);
        p.background = None;
        let opts = PictureOptions {
            target: Background::Dark,
        };
        let shown = opts.prepare(&p).nodes[0].text_color;
        assert!(contrast(shown, GRAPHITE) >= 3.);
        assert_eq!(shown[3], 90);
        for input in [
            include_bytes!("../../docs/orders-en.drawio").as_slice(),
            include_bytes!("../../docs/orders-ar.drawio").as_slice(),
        ] {
            let sample = DiagramSession::from_drawio(input)?;
            let p = &sample.pages()[0];
            let prepared = PictureOptions::default().prepare(p);
            for (i, n) in prepared.nodes.iter().enumerate() {
                if let Some(papers) = behind(
                    p,
                    &p.hidden(),
                    i,
                    n.caption_bounds().center(),
                    [WHITE, GRAPHITE],
                ) {
                    for paper in papers {
                        let bg = if n.cloud_style.is_none() {
                            n.fill.map_or(paper, |c| over(c, paper))
                        } else {
                            paper
                        };
                        assert!(
                            contrast(n.text_color, bg) >= 3.,
                            "{} {:?} {:?}",
                            n.label,
                            n.text_color,
                            bg
                        );
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn text_over_art_and_translucent_fill() -> anyhow::Result<()> {
        let mut s = DiagramSession::new_blank(500., 500.)?;
        s.drop_icon(0, 0, &crate::cloud::RESOURCES[0], 20., 20., false)?;
        let label = s.add_node(0, NodeKind::TextBox, Box2::new(20., 20., 64., 64.), "tag")?;
        s.set_node_ink(0, label, WHITE)?;
        let card = s.add_node(
            0,
            NodeKind::Rectangle,
            Box2::new(100., 100., 80., 60.),
            "card",
        )?;
        s.set_node_style(0, card, Some(Some([16, 32, 48, 204])), None, None)?;
        s.set_node_ink(0, card, WHITE)?;
        let p = PictureOptions::default().prepare(&s.pages()[0]);
        assert_eq!(p.nodes[1].text_color, WHITE);
        assert_eq!(p.nodes[2].text_color, WHITE);
        Ok(())
    }
    #[test]
    fn five_backgrounds() -> anyhow::Result<()> {
        let blue = [38, 134, 235, 255];
        assert_eq!(balanced_ink(blue), blue);
        assert_ne!(balanced_ink(INK), INK);
        let check = |source: Color, c: Color| {
            let y = luminance(c) + 0.05;
            for bg in [
                [255; 4],
                [232, 236, 244, 255],
                [27, 30, 37, 255],
                [0, 0, 0, 255],
                [255, 203, 50, 255],
            ] {
                if source == c && !matches!(bg, [255, 255, 255, 255] | [27, 30, 37, 255]) {
                    continue;
                }
                let b = luminance(bg) + 0.05;
                assert!(b.max(y) / b.min(y) >= 3., "{c:?} on {bg:?}");
            }
        };
        for c in [
            [255; 4],
            [0, 0, 0, 255],
            [255, 0, 0, 255],
            [0, 0, 255, 255],
            crate::cloud::SIGN_INK,
        ] {
            check(c, balanced_ink(c));
        }
        let mut samples = vec![
            include_bytes!("../../docs/orders-en.drawio").to_vec(),
            include_bytes!("../../docs/orders-ar.drawio").to_vec(),
        ];
        for path in ["../docs/Contract_approval.drawio", "../contract.drawio"] {
            if std::path::Path::new(path).exists() {
                samples.push(std::fs::read(path)?);
            }
        }
        for input in samples {
            let s = DiagramSession::from_drawio(&input)?;
            let opts = PictureOptions::default();
            let page = opts.prepare(&s.pages()[0]);
            for (n, original) in page.nodes.iter().zip(&s.pages()[0].nodes) {
                if n.fill.is_none_or(|c| c[3] < 255) || n.cloud_style.is_some() {
                    if n.text_color == balanced_ink(original.text_color) {
                        check(original.text_color, n.text_color);
                    } else {
                        for paper in [WHITE, GRAPHITE] {
                            assert!(contrast(n.text_color, paper) >= 3.);
                        }
                    }
                    if n.stroke == balanced_ink(original.stroke) {
                        check(original.stroke, n.stroke);
                    } else {
                        for paper in [WHITE, GRAPHITE] {
                            assert!(contrast(n.stroke, paper) >= 3.);
                        }
                    }
                }
            }
            for (e, original) in page.edges.iter().zip(&s.pages()[0].edges) {
                if e.stroke.color == balanced_ink(original.stroke.color) {
                    check(original.stroke.color, e.stroke.color);
                } else {
                    for paper in [WHITE, GRAPHITE] {
                        assert!(contrast(e.stroke.color, paper) >= 3.);
                    }
                }
            }
            check(crate::cloud::SIGN_INK, opts.frame_ink(&page));
            assert_eq!(
                PictureOptions {
                    target: Background::White
                }
                .prepare(&s.pages()[0]),
                s.pages()[0]
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod codecs {
    use super::*;
    #[test]
    fn jpeg_and_lossless_webp_decode() -> anyhow::Result<()> {
        for webp in [false, true] {
            let pixels = [180, 100, 65, 255].repeat(13 * 7);
            let bytes = encode_picture(&pixels, (13, 7), webp)?;
            let decoded = image::load_from_memory(&bytes)?.to_rgba8();
            assert_eq!(decoded.dimensions(), (13, 7));
            if webp {
                assert_eq!(&bytes[12..16], b"VP8L");
                assert_eq!(decoded.as_raw(), &pixels);
            } else {
                assert!(bytes.starts_with(&[255, 216]));
                assert!(decoded[(0, 0)][0].abs_diff(180) < 5);
            }
        }
        let bytes = encode_picture(&[4, 5, 6, 120], (1, 1), true)?;
        assert_eq!(image::load_from_memory(&bytes)?.to_rgba8()[(0, 0)][3], 120);
        Ok(())
    }
}
