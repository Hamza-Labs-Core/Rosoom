// SPDX-License-Identifier: MPL-2.0
//! The labels of a connector: where they are along the line and beside it, and
//! adding, moving and removing them. A connector has a label of its own, and any
//! number of others. Both keep their place on the line when the line changes.
use super::*;
use crate::formats::drawio::label_defaults;
use std::sync::Arc;

type Point = (f32, f32);

/// Labels of one connector, besides its own.
const MAX_LABELS: usize = 64;

/// Where a label is, as draw.io keeps it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    /// Along the line: -1 at its start, 0 in the middle, 1 at its end.
    pub along: f32,
    /// Beside the line there, in page pixels.
    pub away: f32,
    /// From that place, whatever the direction of the line.
    pub offset: Point,
}

impl Place {
    /// The middle of the line, where Rosoom looks for a free spot itself.
    pub fn is_middle(&self) -> bool {
        [self.along, self.away, self.offset.0, self.offset.1]
            .iter()
            .all(|v| v.abs() < 0.01)
    }

    pub(crate) fn valid(&self) -> bool {
        [self.along, self.away, self.offset.0, self.offset.1]
            .iter()
            .all(|v| v.is_finite() && v.abs() <= MAX_COORD)
    }

    pub(crate) fn on(&self, line: &[Point]) -> Point {
        if line.is_empty() {
            return self.offset;
        }
        let (x, y) = crate::formats::drawio::edge_position(line, (self.along + 1.) / 2., self.away);
        (x + self.offset.0, y + self.offset.1)
    }

    /// The place of a point. Close to the line it is on the line, and close to
    /// the middle of the line it is the middle.
    pub(crate) fn of(line: &[Point], p: Point, snap: f32) -> Self {
        let length = |w: &[Point]| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
        let total: f32 = line.windows(2).map(length).sum();
        let mut run = 0.;
        let mut best: Option<(f32, f32, f32)> = None;
        for w in line.windows(2) {
            let len = length(w);
            if len > 0. {
                let (dx, dy) = ((w[1].0 - w[0].0) / len, (w[1].1 - w[0].1) / len);
                let (px, py) = (p.0 - w[0].0, p.1 - w[0].1);
                let t = (px * dx + py * dy).clamp(0., len);
                let (qx, qy) = (px - dx * t, py - dy * t);
                let gap = qx.hypot(qy);
                if best.is_none_or(|(old, ..)| gap < old) {
                    best = Some((gap, run + t, qx * dy - qy * dx));
                }
            }
            run += len;
        }
        let Some((gap, at, away)) = best else {
            let from = line.first().copied().unwrap_or_default();
            return Self {
                offset: ((p.0 - from.0).round(), (p.1 - from.1).round()),
                ..Self::default()
            };
        };
        let mut place = Self {
            along: ((at / total * 2. - 1.) * 10000.).round() / 10000.,
            ..Self::default()
        };
        if gap <= snap {
            if (at - total / 2.).abs() <= snap {
                place.along = 0.;
            }
            return place;
        }
        place.away = away.round();
        let on = place.on(line);
        place.offset = ((p.0 - on.0).round(), (p.1 - on.1).round());
        place
    }

    /// The same place on the line drawn the other way round.
    pub(super) fn reversed(self) -> Self {
        Self {
            along: -self.along,
            away: -self.away,
            offset: self.offset,
        }
    }
}

/// A label of a connector besides its own one.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeLabel {
    pub id: u64,
    pub text: String,
    pub place: Place,
    pub(crate) html: Option<Arc<str>>,
    pub(crate) runs: Arc<Vec<crate::label::Run>>,
    pub(crate) lost_formatting: bool,
    /// The draw.io style as it was read, so that nothing in it gets lost.
    pub(crate) style: String,
    /// The line around its letters in a picture of the page. No file says it.
    pub(crate) halo: Option<crate::Color>,
    /// The width and height in the file, if it has them.
    pub(crate) size: (Option<f32>, Option<f32>),
    pub(crate) data: Option<Arc<super::CellData>>,
}

/// The formatting inside a label of a connector.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabelFormat<'a> {
    /// Letters with a look of their own, by their place in the text. What a run
    /// does not say is as in the rest of the label.
    pub runs: &'a [crate::label::Run],
    /// What the runs do not show.
    pub inside: crate::label::Inside,
}

pub(crate) fn style_value<'a>(style: &'a str, key: &str) -> Option<&'a str> {
    style
        .split(';')
        .filter_map(|part| part.split_once('='))
        .filter(|(k, _)| *k == key)
        .map(|(_, v)| v)
        .next_back()
}

pub(crate) fn set_style(style: &mut String, key: &str, value: Option<&str>) {
    if style_value(style, key) == value {
        return;
    }
    // draw.io registers this URL under the family name.
    if key == "fontFamily" {
        set_style(style, "fontSource", None);
    }
    let mut kept: Vec<String> = style
        .split(';')
        .filter(|part| !part.is_empty() && part.split_once('=').is_none_or(|(k, _)| k != key))
        .map(str::to_owned)
        .collect();
    kept.extend(value.map(|v| format!("{key}={v}")));
    *style = kept.join(";");
    style.push(';');
}

impl EdgeLabel {
    fn new(id: u64, edge: &DiagramEdge, text: String, place: Place) -> Self {
        let size = edge.label_size();
        let mut style = format!(
            "edgeLabel;html=0;align=center;verticalAlign=middle;resizable=0;points=[];fontSize={size};"
        );
        if !edge.font_family.is_empty() {
            style.push_str(&format!("fontFamily={};", edge.font_family));
        }
        // draw.io writes an unnamed ink in black, so name any other one.
        if !edge.plain_ink() {
            let [r, g, b, _] = edge.label_color.unwrap_or(INK);
            style.push_str(&format!("fontColor=#{r:02X}{g:02X}{b:02X};"));
        }
        if edge.font_style != 0 {
            style.push_str(&format!("fontStyle={};", edge.font_style));
        }
        Self {
            id,
            text,
            place,
            html: None,
            runs: crate::label::kept(vec![]),
            lost_formatting: false,
            style,
            halo: None,
            size: (None, None),
            data: None,
        }
    }

    /// The direction written in the style, if one is.
    pub fn rtl(&self) -> Option<bool> {
        match style_value(&self.style, "textDirection") {
            Some("rtl") => Some(true),
            Some("ltr") => Some(false),
            _ => None,
        }
    }

    /// The file names no colour for its letters.
    pub(crate) fn plain_ink(&self) -> bool {
        style_value(&self.style, "fontColor")
            .and_then(crate::formats::color)
            .is_none()
    }

    /// The colour of its letters.
    pub(crate) fn ink(&self, edge: &DiagramEdge) -> crate::Color {
        style_value(&self.style, "fontColor")
            .and_then(crate::formats::color)
            .unwrap_or_else(|| label_defaults(&self.style, edge.sleek).1)
    }

    /// The same label in another ink, for a picture.
    pub(crate) fn inked(&self, [r, g, b, _]: crate::Color) -> Self {
        let mut label = self.clone();
        let color = format!("#{r:02X}{g:02X}{b:02X}");
        set_style(&mut label.style, "fontColor", Some(&color));
        label
    }

    /// Effective mathematical typesetting state for this extra connector label.
    #[inline]
    pub fn cell_math(&self, edge: &DiagramEdge, page_math: bool) -> bool {
        if memchr::memmem::find(self.style.as_bytes(), b"math=").is_some() {
            match crate::formats::drawio::said(&self.style, "math") {
                Some("1" | "true") => return true,
                Some("0" | "false") => return false,
                _ => {}
            }
        }
        edge.cell_math(page_math)
    }

    /// The text as it is drawn with its place on the line at `at`, and its turn.
    pub(crate) fn text_box(&self, edge: &DiagramEdge, at: Point) -> (TextBox, f32) {
        self.text_box_with_math(edge, at, false)
    }

    pub(crate) fn text_box_with_math(
        &self,
        edge: &DiagramEdge,
        at: Point,
        page_math: bool,
    ) -> (TextBox, f32) {
        let math = crate::math::may_contain_math(&self.text) && self.cell_math(edge, page_math);
        let (usual, ink) = label_defaults(&self.style, edge.sleek);
        let size = if edge.sleek {
            style_value(&self.style, "fontSize")
        } else {
            crate::formats::drawio::said(&self.style, "fontSize")
        };
        let size = size
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0. && *v <= 256.)
            .unwrap_or(usual);
        let (tw, th) = crate::arrow::estimate_label_size(&self.text, size);
        let mut text = TextBox {
            align: Align::Center,
            anchor: Anchor::Middle,
            text: self.text.clone(),
            runs: self.runs.to_vec(),
            size,
            font: edge.label_font(),
            color: ink,
            plain_ink: self.plain_ink(),
            halo: self.halo,
            math,
            ..TextBox::default()
        };
        let mut look = text.clone();
        crate::formats::drawio::label_style(&mut look, &self.style, None);
        let tw = look.natural_width().max(tw);
        let (w, h) = ((tw + 12.).max(120.), (th + 8.).max(28.));
        text.bounds = Box2::new(at.0 - w / 2., at.1 - h / 2., w, h);
        let turn = style_value(&self.style, "rotation")
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(0.);
        let sized = match self.size {
            (Some(w), Some(h)) if w > 0. && h > 0. => Some((w, h)),
            _ => None,
        };
        let from = sized.is_none().then_some(at);
        if let Some((w, h)) = sized {
            // draw.io puts the corner of a label with a size there.
            text.bounds = Box2::new(at.0, at.1, w, h.max(th));
        }
        let turn = turn + crate::formats::drawio::label_style(&mut text, &self.style, from);
        // It is broken into lines only where the file says so.
        let wrap = edge.sleek || style_value(&self.style, "whiteSpace") == Some("wrap");
        text.no_wrap |= sized.is_some() && !wrap;
        (text, turn)
    }

    /// draw.io leaves the page free behind a label, unless told not to.
    pub(crate) fn covers_line(&self) -> bool {
        style_value(&self.style, "labelBackgroundColor") != Some("none")
    }
}

/// The part of the page that the letters of a label take, without the empty
/// room around them.
pub(crate) fn ink(text: &TextBox) -> Box2 {
    let (_, h) = crate::arrow::estimate_label_size(&text.text, text.size);
    let mut w = text.drawn().width;
    if !text.no_wrap {
        w = w.min(text.bounds.w);
    }
    let mut b = placed(text, w, h);
    if let Some((left, right)) = text.sides() {
        (b.x, b.w) = (left, right - left);
    }
    reaching(b, text, 0.)
}

/// The box of a text made as tall as its letters and this room around them.
/// Arabic ones can go further down than the usual height of a line.
fn reaching(mut b: Box2, text: &TextBox, room: f32) -> Box2 {
    let (top, end) = text.letters_reach();
    let bottom = (b.y + b.h).max(end + room);
    b.y = b.y.min(top - room);
    b.h = bottom - b.y;
    b
}

/// The part of a line that its label hides. draw.io's own letters are often
/// wider than the ones of the font that stands in for theirs, so its lines
/// keep the usual room, or more if these letters need it.
pub(crate) fn letters(text: &TextBox, sleek: bool) -> Box2 {
    let b = ink(text);
    if sleek || !text.paragraphs.is_empty() {
        return b;
    }
    let (mut usual, h) = crate::arrow::estimate_label_size(&text.text, text.size);
    if !text.no_wrap {
        // Broken into lines, it is never wider than its box.
        usual = usual.min(text.bounds.w);
    }
    reaching(placed(text, usual.max(b.w + 1.), h), text, 0.75)
}

/// Where text of this size stands in its box.
fn placed(text: &TextBox, w: f32, h: f32) -> Box2 {
    let b = text.bounds;
    let x = match text.align {
        Align::Left => b.x,
        Align::Right => b.x + b.w - w,
        Align::Center => b.x + (b.w - w) / 2.,
    };
    let y = match text.anchor {
        Anchor::Top => b.y,
        Anchor::Bottom => b.y + b.h - h,
        Anchor::Middle => b.y + (b.h - h) / 2.,
    };
    Box2::new(x, y, w, h)
}

/// The line that places along a connector are measured on. For a curve draw.io
/// takes the straight legs between the points that shape it, unless the file
/// asks for the curve itself.
pub(crate) fn label_line(edge: &DiagramEdge, points: &[Point], stroke: &Stroke) -> Vec<Point> {
    if edge.along_curve && edge.curved {
        crate::arrow::drawn_points(points, stroke.curve)
    } else {
        points.to_vec()
    }
}

/// A drawn label of a connector: its own one, or the one with that number.
#[derive(Clone, Debug, PartialEq)]
pub struct LabelSpot {
    pub edge: u64,
    pub label: Option<u64>,
    pub bounds: Box2,
}

impl DiagramEdge {
    /// The file names no colour for its own label, and it has been given none
    /// since. It is draw.io's black, or white where the page is dark, so
    /// `label_color` does not tell how it looks.
    pub fn plain_ink(&self) -> bool {
        let black = |c: crate::Color| c[..3] == crate::plain_ink::BLACK[..3];
        self.plain_ink && self.label_color.is_some_and(black)
    }

    pub(crate) fn label_size(&self) -> f32 {
        self.font_size
            .unwrap_or(if self.sleek { 14.0 } else { 12.0 })
    }

    pub(crate) fn label_font(&self) -> String {
        if self.sleek && self.font_family.is_empty() {
            "Alexandria".into()
        } else {
            self.font_family.clone()
        }
    }

    /// The file wants the line drawn behind the label too.
    pub(crate) fn uncut(&self) -> bool {
        style_value(&self.hang, "labelBackgroundColor") == Some("none")
    }

    /// Effective mathematical typesetting state for this connector's own label.
    #[inline]
    pub fn cell_math(&self, page_math: bool) -> bool {
        let Some(raw) = self.extra.as_deref() else {
            return page_math;
        };
        if memchr::memmem::find(raw.as_bytes(), b"math=").is_none() {
            return page_math;
        }
        match crate::formats::drawio::said(raw, "math") {
            Some("1" | "true") => true,
            Some("0" | "false") => false,
            _ => page_math,
        }
    }

    /// The connector's own label with its place on the line at `at`.
    #[cfg(test)]
    pub(crate) fn own_box(&self, at: Point) -> TextBox {
        self.own_box_with_math(at, false)
    }

    pub(crate) fn own_box_with_math(&self, at: Point, page_math: bool) -> TextBox {
        let size = self.label_size();
        let (tw, th) = crate::arrow::estimate_label_size(&self.label, size);
        let bits = |bit: u8| self.font_style & bit != 0;
        let math = crate::math::may_contain_math(&self.label) && self.cell_math(page_math);
        let mut text = TextBox {
            align: Align::Center,
            anchor: Anchor::Middle,
            text: self.label.clone(),
            runs: self.runs.to_vec(),
            size,
            font: self.label_font(),
            bold: bits(1),
            italic: bits(2),
            underline: bits(4),
            rtl: self.rtl,
            math,
            ..TextBox::default()
        };
        let tw = text.natural_width().max(tw);
        let (w, h) = ((tw + 12.).max(120.), (th + 8.).max(28.));
        let (w, h) = if style_value(&self.hang, "whiteSpace") == Some("wrap")
            && let Some(width) = style_value(&self.hang, "labelWidth")
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|v| (1.0..=100000.).contains(v))
        {
            // Shaping caps the line count at the box height. Measure with the
            // same vertical room as TextBox::fit_lines before anchoring the label.
            text.bounds = Box2::new(0., 0., width, 100000.);
            (width, h.max(text.lines_height() + 8.))
        } else {
            (w, h)
        };
        text.bounds = Box2::new(at.0 - w * 0.5, at.1 - h * 0.5, w, h);
        if !self.hang.is_empty() {
            crate::formats::drawio::label_style(&mut text, &self.hang, Some(at));
            (text.italic, text.underline) = (bits(2), bits(4));
        }
        text
    }

    pub(crate) fn has_labels(&self) -> bool {
        !self.label.trim().is_empty() || !self.labels.is_empty()
    }

    /// Bytes of text in all labels.
    pub(crate) fn text_len(&self) -> usize {
        self.labels
            .iter()
            .fold(self.label.len(), |sum, l| sum.saturating_add(l.text.len()))
    }

    /// One of the labels: its own, or the one with that number.
    pub fn label_text(&self, label: Option<u64>) -> Option<&str> {
        match label {
            None => Some(&self.label),
            Some(id) => Some(&self.labels.iter().find(|l| l.id == id)?.text),
        }
    }

    fn label_html(&self, label: Option<u64>) -> Option<&str> {
        match label {
            None => self.html_label.as_deref(),
            Some(id) => self.labels.iter().find(|l| l.id == id)?.html.as_deref(),
        }
    }

    /// Is the label too long for its words to be changed?
    pub fn label_is_cut(&self, label: Option<u64>) -> bool {
        self.label_html(label).is_some_and(crate::label::is_cut)
    }

    /// What the label has besides words.
    pub fn label_inside(&self, label: Option<u64>) -> crate::label::Inside {
        self.label_html(label)
            .map(crate::label::inside)
            .unwrap_or_default()
    }

    /// The formatting inside one of the labels: its own, or the one with that
    /// number. None when there is no such label. [`DiagramPage::typeface`]
    /// tells how the label looks as a whole.
    pub fn label_format(&self, label: Option<u64>) -> Option<LabelFormat<'_>> {
        let runs = match label {
            None => &self.runs,
            Some(id) => &self.labels.iter().find(|l| l.id == id)?.runs,
        };
        Some(LabelFormat {
            runs,
            inside: self.label_inside(label),
        })
    }

    /// Feed the formatting inside all of its labels to a hasher, and nothing
    /// else of the connector. Two connectors with the same labels of which some
    /// letters differ in their look give different values. The same labels give
    /// the same value, also after a save. No text is made for it, so it is fast
    /// enough for each edit of a large page.
    pub fn hash_label_format(&self, state: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        let own = std::iter::once((&self.html_label, &self.runs));
        let others = self.labels.iter().map(|l| (&l.html, &l.runs));
        for (html, runs) in own.chain(others) {
            let inside = html.as_deref().map(crate::label::inside);
            inside.unwrap_or_default().hash(state);
            runs.hash(state);
        }
    }

    pub fn label_rtl(&self, label: Option<u64>) -> Option<bool> {
        match label {
            None => self.rtl,
            Some(id) => self.labels.iter().find(|l| l.id == id)?.rtl(),
        }
    }

    pub fn label_place(&self, label: Option<u64>) -> Option<Place> {
        match label {
            None => Some(self.place),
            Some(id) => Some(self.labels.iter().find(|l| l.id == id)?.place),
        }
    }

    fn put_label(&mut self, label: Option<u64>, place: Place) {
        match label {
            None => self.place = place,
            Some(id) => {
                for l in self.labels.iter_mut().filter(|l| l.id == id) {
                    l.place = place;
                }
            }
        }
    }
}

impl DiagramPage {
    /// Where the labels of the connectors are drawn, in stacking order.
    pub fn label_spots(&self) -> Vec<LabelSpot> {
        if !self.edges.iter().any(DiagramEdge::has_labels) {
            return Vec::new();
        }
        resolve_page_connectors(self)
            .into_iter()
            .flat_map(ResolvedConnector::spots)
            .collect()
    }

    /// Where one label is drawn once `place` is its place.
    pub fn label_spot(&self, edge: u64, label: Option<u64>, place: Place) -> Option<LabelSpot> {
        let e = self.edges.iter().find(|e| e.id == edge)?;
        let at = place.on(&self.line_of(e)?.0);
        let (text, turn) = match label {
            None => (e.own_box_with_math(at, self.paper.math), 0.),
            Some(id) => {
                e.labels
                    .iter()
                    .find(|l| l.id == id)?
                    .text_box_with_math(e, at, self.paper.math)
            }
        };
        Some(LabelSpot {
            edge,
            label,
            bounds: rotated_aabb(ink(&text), turn),
        })
    }

    /// The point on the page that a place on a connector stands for.
    pub fn label_point(&self, edge: u64, place: Place) -> Option<Point> {
        let e = self.edges.iter().find(|e| e.id == edge)?;
        Some(place.on(&self.line_of(e)?.0))
    }

    /// The line that places are measured on, and the drawn one if that is a curve.
    fn line_of(&self, edge: &DiagramEdge) -> Option<(Vec<Point>, Option<Vec<Point>>)> {
        let mut near = self.touching([edge.from_node, edge.to_node]);
        near.insert(edge.id);
        let drawn = resolve_connectors(self, Some(&near), false)
            .into_iter()
            .find(|c| c.edge == Some(edge.id))?;
        let line = label_line(edge, &drawn.points, &drawn.stroke);
        let curve = (edge.curved && !edge.along_curve)
            .then(|| crate::arrow::drawn_points(&drawn.points, drawn.stroke.curve));
        Some((line, curve))
    }

    /// The place on a connector for a label let go at a point.
    pub fn place_at(&self, edge: u64, p: Point, snap: f32) -> Option<Place> {
        let e = self.edges.iter().find(|e| e.id == edge)?;
        let (line, curve) = self.line_of(e)?;
        let Some(curve) = curve else {
            return Some(Place::of(&line, p, snap));
        };
        // It settles on the line that is seen.
        let near = Place::of(&curve, p, snap);
        if near.is_middle() {
            return Some(near);
        }
        let settled = near.away == 0. && near.offset == (0., 0.);
        let at = if settled { near.on(&curve) } else { p };
        Some(Place::of(&line, at, 0.))
    }
}

impl ResolvedConnector {
    pub(super) fn spots(self) -> Vec<LabelSpot> {
        let Some(edge) = self.edge else {
            return Vec::new();
        };
        self.labels
            .into_iter()
            .map(|c| LabelSpot {
                edge,
                label: c.label,
                bounds: rotated_aabb(ink(&c.text), c.angle),
            })
            .collect()
    }
}

impl DiagramSession {
    pub(super) fn check_label(&self, text: &str, replaced: usize) -> Result<()> {
        let now = caption_bytes(self.pages.iter().flat_map(|p| &p.edges));
        ensure!(
            text.len() <= MAX_LABEL_BYTES
                && now.max(session_text_bytes(&self.pages)) - replaced + text.len()
                    <= MAX_SESSION_TEXT_BYTES,
            "text limit"
        );
        Ok(())
    }

    /// Add a label at a place on a connector. The first one is its own label.
    pub fn add_label(
        &mut self,
        page: usize,
        edge: u64,
        place: Place,
        text: &str,
    ) -> Result<Option<u64>> {
        let index = self.edge_index(page, edge)?;
        self.check_label(text, 0)?;
        ensure!(place.valid(), "label outside canvas limits");
        let e = &self.pages[page].edges[index];
        ensure!(e.labels.len() < MAX_LABELS, "too many labels");
        let p = &self.pages[page];
        ensure!(
            p.cells() + p.layers.len() - 1 < MAX_CELLS_PER_PAGE,
            "page cell limit exceeded"
        );
        ensure!(!text.trim().is_empty(), "empty label");
        let own = e.label.trim().is_empty();
        self.checkpoint();
        if own {
            let e = &mut self.pages[page].edges[index];
            e.html_label = None;
            e.runs = Default::default();
            e.label = text.to_owned();
            e.place = place;
            return Ok(None);
        }
        let id = self.alloc_id();
        let e = &mut self.pages[page].edges[index];
        let label = EdgeLabel::new(id, e, text.to_owned(), place);
        e.labels.push(label);
        Ok(Some(id))
    }

    pub fn move_label(
        &mut self,
        page: usize,
        edge: u64,
        label: Option<u64>,
        place: Place,
    ) -> Result<bool> {
        let index = self.edge_index(page, edge)?;
        ensure!(place.valid(), "label outside canvas limits");
        let now = self.pages[page].edges[index].label_place(label);
        if now.context("label not found")? == place {
            return Ok(false);
        }
        self.checkpoint();
        self.pages[page].edges[index].put_label(label, place);
        Ok(true)
    }

    /// Change the text or the direction of a label. The error is `TooLong`
    /// when its end was not read.
    pub fn set_label(
        &mut self,
        page: usize,
        edge: u64,
        label: Option<u64>,
        text: String,
        rtl: Option<bool>,
    ) -> Result<()> {
        let Some(id) = label else {
            return self.set_edge_label(page, edge, text, rtl);
        };
        let index = self.edge_index(page, edge)?;
        let labels = &self.pages[page].edges[index].labels;
        let at = labels
            .iter()
            .position(|l| l.id == id)
            .context("label not found")?;
        self.check_label(&text, labels[at].text.len())?;
        let edit = prepare_label(labels[at].html.as_deref(), &labels[at].text, text)?;
        self.checkpoint();
        let l = &mut self.pages[page].edges[index].labels[at];
        update_label(
            &mut l.text,
            &mut l.html,
            &mut l.runs,
            &mut l.lost_formatting,
            edit,
        );
        if l.rtl() != rtl {
            let value = rtl.map(|rtl| if rtl { "rtl" } else { "ltr" });
            set_style(&mut l.style, "textDirection", value);
        }
        Ok(())
    }

    /// Take a label off its connector.
    pub fn remove_label(&mut self, page: usize, edge: u64, label: Option<u64>) -> Result<()> {
        let index = self.edge_index(page, edge)?;
        let e = &self.pages[page].edges[index];
        ensure!(e.label_text(label).is_some(), "label not found");
        self.checkpoint();
        let e = &mut self.pages[page].edges[index];
        match label {
            None => {
                e.label = String::new();
                e.html_label = None;
                e.runs = Default::default();
                e.place = Place::default();
            }
            Some(id) => e.labels.retain(|l| l.id != id),
        }
        Ok(())
    }
}
