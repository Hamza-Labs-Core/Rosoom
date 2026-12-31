// SPDX-License-Identifier: MPL-2.0
//! Search in the labels and the data of all pages.
use super::*;

/// A shape, a connector or a label of a connector that has every word asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub page: usize,
    pub id: u64,
    /// The connector that it is, or is a label of. None for a shape.
    pub line: Option<u64>,
    /// Its label as it is shown.
    pub label: String,
    /// The name and the value with the words that are not in the label.
    pub entry: Option<(String, String)>,
}

/// The entry with most of these words, when the label and the data have all of
/// them. The outer `None` is for a cell that does not have them all.
fn search(
    words: &[&str],
    label: &str,
    data: Option<&CellData>,
    fold: &dyn Fn(&str) -> String,
) -> Option<Option<(String, String)>> {
    let label = fold(label);
    let missing: Vec<_> = words.iter().filter(|w| !label.contains(**w)).collect();
    if missing.is_empty() {
        return Some(None);
    }
    let entries = &data?.entries;
    let mut seen = vec![false; missing.len()];
    let mut best = (0, 0);
    for (at, (name, value)) in entries.iter().enumerate() {
        let text = fold(&format!("{name}: {value}"));
        let mut count = 0;
        for (word, seen) in missing.iter().zip(&mut seen) {
            if text.contains(**word) {
                *seen = true;
                count += 1;
            }
        }
        if count > best.0 {
            best = (count, at);
        }
    }
    let all = seen.into_iter().all(|seen| seen);
    all.then(|| Some(entries[best.1].clone()))
}

impl DiagramSession {
    /// The shapes, connectors and labels that have every word of `query` in
    /// their label or their data: first on the page `from`, then on those after
    /// it and round to the first ones. At most `most`. What is hidden is left out.
    /// `fold` gives a text the form in which it is compared.
    pub fn find(
        &self,
        query: &str,
        from: usize,
        most: usize,
        fold: &dyn Fn(&str) -> String,
    ) -> Vec<Found> {
        let query = fold(query);
        let words: Vec<_> = query.split_whitespace().collect();
        let mut found = Vec::new();
        if words.is_empty() {
            return found;
        }
        let count = self.pages.len();
        for page in (0..count).map(|i| (from + i) % count) {
            let shown = self.shown_page(page);
            let hidden = shown.hidden();
            let shapes = shown.nodes.iter().filter(|n| !hidden.contains(&n.id));
            let shapes = shapes.map(|n| (n.id, None, &n.label, &n.data));
            let lines = shown.edges.iter().filter(|e| !e.hidden(&hidden));
            let lines = lines.flat_map(|e| {
                let labels = e.labels.iter();
                let labels = labels.map(|l| (l.id, Some(e.id), &l.text, &l.data));
                std::iter::once((e.id, Some(e.id), &e.label, &e.data)).chain(labels)
            });
            for (id, line, label, data) in shapes.chain(lines) {
                let Some(entry) = search(&words, label, data.as_deref(), fold) else {
                    continue;
                };
                found.push(Found {
                    page,
                    id,
                    line,
                    label: label.clone(),
                    entry,
                });
                if found.len() == most {
                    return found;
                }
            }
        }
        found
    }
}

#[derive(Clone, Copy, Default)]
pub struct LabelQuery {
    pub page: Option<usize>,
    pub match_case: bool,
    pub whole_word: bool,
    pub exact_marks: bool,
}

#[derive(Debug)]
pub struct LabelHit {
    pub page: usize,
    pub id: u64,
    pub preview: std::sync::Arc<str>,
}

#[derive(Default)]
pub struct ReplaceReport {
    pub changed: usize,
    pub skipped: usize,
    pub simplified: usize,
}

fn mark(c: char) -> bool {
    matches!(c,'\u{0610}'..='\u{061a}'|'\u{064b}'..='\u{065f}'|'\u{0670}'|'\u{06d6}'..='\u{06dc}'|'\u{06df}'..='\u{06e4}'|'\u{06e7}'..='\u{06e8}'|'\u{06ea}'..='\u{06ed}')
}

impl LabelQuery {
    // Map boundaries back to original UTF-8, including trailing vowel marks.
    // Interior bytes of case expansions are never valid edit boundaries.
    fn fold(self, text: &str) -> (String, Vec<usize>) {
        let mut out = String::new();
        let mut offsets = Vec::new();
        for (i, c) in text.char_indices() {
            if !self.exact_marks && mark(c) {
                continue;
            }
            offsets.resize(out.len(), usize::MAX);
            offsets.push(i);
            if self.match_case {
                out.push(c)
            } else {
                out.extend(c.to_lowercase())
            }
        }
        offsets.resize(out.len(), usize::MAX);
        offsets.push(text.len());
        (out, offsets)
    }

    fn ranges(self, text: &str, needle: &str) -> Vec<std::ops::Range<usize>> {
        let (flat, map) = self.fold(text);
        let word = |c: char| c.is_alphanumeric() || c == '_' || mark(c);
        flat.match_indices(needle)
            .filter_map(|(i, _)| {
                let end = i + needle.len();
                if map[i] == usize::MAX
                    || map[end] == usize::MAX
                    || self.whole_word
                        && (flat[..i].chars().next_back().is_some_and(word)
                            || flat[end..].chars().next().is_some_and(word))
                {
                    return None;
                }
                Some(map[i]..map[end])
            })
            .collect()
    }
}

impl DiagramSession {
    pub fn label_hits(&self, query: &str, options: LabelQuery) -> Vec<LabelHit> {
        let mut hits = Vec::new();
        let needle = options.fold(query).0;
        if needle.is_empty() {
            return hits;
        }
        for (page, p) in self.pages.iter().enumerate() {
            if options.page.is_some_and(|i| i != page) {
                continue;
            }
            let mut collect = |id, text: &str| {
                let ranges = options.ranges(text, &needle);
                if !ranges.is_empty() {
                    let preview: std::sync::Arc<str> =
                        text.chars().take(200).collect::<String>().into();
                    hits.extend(ranges.into_iter().map(|_| LabelHit {
                        page,
                        id,
                        preview: preview.clone(),
                    }));
                }
            };
            for n in &p.nodes {
                collect(n.id, &n.label);
            }
            for e in &p.edges {
                collect(e.id, &e.label);
                for l in &e.labels {
                    collect(l.id, &l.text);
                }
            }
        }
        hits
    }

    /// The ordinal uses the same page, cell and occurrence order as label_hits.
    /// Stage all writes before taking a single document checkpoint.
    pub fn replace_labels(
        &mut self,
        query: &str,
        replacement: &str,
        options: LabelQuery,
        only: Option<usize>,
    ) -> Result<ReplaceReport> {
        let mut report = ReplaceReport::default();
        let needle = options.fold(query).0;
        if needle.is_empty() {
            return Ok(report);
        }
        let mut ordinal = 0;
        let mut pages = self.pages.clone();
        let mut total =
            session_text_bytes(&pages) + caption_bytes(pages.iter().flat_map(|p| &p.edges));
        let mut rewrite = |text: &str, html: Option<&str>, locked: bool| -> Result<LabelEdit> {
            let ranges = options.ranges(text, &needle);
            let start = ordinal;
            ordinal += ranges.len();
            let selected = match only {
                Some(i) if (start..ordinal).contains(&i) => &ranges[i - start..=i - start],
                Some(_) => return Ok(LabelEdit::Same),
                None => ranges.as_slice(),
            };
            if locked || selected.is_empty() {
                report.skipped += selected.len();
                return Ok(LabelEdit::Same);
            }
            let removed: usize = selected.iter().map(|r| r.len()).sum();
            let len = (text.len() - removed)
                .saturating_add(replacement.len().saturating_mul(selected.len()));
            ensure!(
                len <= MAX_LABEL_BYTES && total - text.len() + len <= MAX_SESSION_TEXT_BYTES,
                "text limit"
            );
            let mut new = String::with_capacity(len);
            let mut last = 0;
            for r in selected {
                new.push_str(&text[last..r.start]);
                new.push_str(replacement);
                last = r.end;
            }
            new.push_str(&text[last..]);
            let Ok(edit) = prepare_label(html, text, new) else {
                report.skipped += selected.len();
                return Ok(LabelEdit::Same);
            };
            if !matches!(edit, LabelEdit::Same) {
                total = total - text.len() + len;
                report.changed += selected.len();
                report.simplified += usize::from(matches!(edit, LabelEdit::Rich(_, true)));
            }
            Ok(edit)
        };
        for (index, p) in pages.iter_mut().enumerate() {
            if options.page.is_some_and(|i| i != index) {
                continue;
            }
            for n in &mut p.nodes {
                let edit = rewrite(
                    &n.label,
                    n.html_label.as_deref(),
                    n.locked || p.layers[n.layer].locked,
                )?;
                if !matches!(edit, LabelEdit::Same) {
                    n.html_edited = true;
                    sheet::forget_label_key(n);
                }
                update_label(
                    &mut n.label,
                    &mut n.html_label,
                    &mut n.runs,
                    &mut n.lost_formatting,
                    edit,
                );
            }
            for e in &mut p.edges {
                let locked = e.locked || p.layers[e.layer].locked;
                let edit = rewrite(&e.label, e.html_label.as_deref(), locked)?;
                update_label(
                    &mut e.label,
                    &mut e.html_label,
                    &mut e.runs,
                    &mut e.lost_formatting,
                    edit,
                );
                for l in &mut e.labels {
                    let edit = rewrite(&l.text, l.html.as_deref(), locked)?;
                    update_label(
                        &mut l.text,
                        &mut l.html,
                        &mut l.runs,
                        &mut l.lost_formatting,
                        edit,
                    );
                }
            }
        }
        if report.changed > 0 {
            ensure!(
                approx_pages_bytes(&pages).max(approx_pages_bytes(&self.pages))
                    <= MAX_HISTORY_BYTES,
                "undo budget"
            );
            self.checkpoint();
            self.pages = pages;
        }
        Ok(report)
    }
}

/// One editable label on a page ready for spellchecking, with byte ranges to skip
/// (math formulas when `math=1`, `%placeholder%` tokens, URLs, and link runs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpellPassage {
    pub page: usize,
    pub place: Lettering,
    pub text: String,
    pub skip: Vec<std::ops::Range<usize>>,
}

/// Compute byte ranges inside `text` that spellchecking must skip (math formulas when
/// `has_math`, URLs/email links, and `%placeholder%` tokens when `fills_placeholders`).
pub fn collect_skip_ranges(
    text: &str,
    runs: &[crate::label::Run],
    has_math: bool,
    fills_placeholders: bool,
) -> Vec<std::ops::Range<usize>> {
    if !has_math
        && runs.is_empty()
        && !fills_placeholders
        && memchr::memchr2(b':', b'w', text.as_bytes()).is_none()
    {
        return Vec::new();
    }
    let mut skip = Vec::new();
    if has_math {
        skip.extend(crate::math::math_ranges(text));
    }
    for run in runs {
        if run.link.is_some() && run.range.start < run.range.end && run.range.end <= text.len() {
            let slice = &text[run.range.clone()];
            if slice.contains("://") || slice.contains('@') || slice.starts_with("www.") {
                skip.push(run.range.clone());
            }
        }
    }
    // Skip inline URLs and emails in plain text
    for (offset, token) in split_whitespace_spans(text) {
        if token.starts_with("http://")
            || token.starts_with("https://")
            || token.starts_with("mailto:")
            || token.starts_with("www.")
        {
            skip.push(offset..offset + token.len());
        }
    }
    if fills_placeholders {
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%'
                && let Some(rel) = bytes[i + 1..]
                    .iter()
                    .position(|&b| b == b'%' || b.is_ascii_whitespace())
            {
                let end = i + 1 + rel;
                if bytes[end] == b'%' && end > i + 1 {
                    skip.push(i..end + 1);
                    i = end + 1;
                    continue;
                }
            }
            i += 1;
        }
    }
    skip
}

fn split_whitespace_spans(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (idx, ch) in text.char_indices() {
        if ch.is_whitespace() {
            if let Some(s) = start.take() {
                out.push((s, &text[s..idx]));
            }
        } else if start.is_none() {
            start = Some(idx);
        }
    }
    if let Some(s) = start {
        out.push((s, &text[s..]));
    }
    out
}

impl DiagramPage {
    /// Visit every editable, visible shape and connector label on this page by `&str` reference
    /// without cloning label strings. Returning `true` from `visit` stops iteration early.
    pub fn for_each_spell_label<F>(&self, mut visit: F)
    where
        F: FnMut(Lettering, &str, &[crate::label::Run], bool, bool) -> bool,
    {
        let mut hidden = None;
        let page_math = self.paper.math;
        for n in &self.nodes {
            if n.is_mute()
                || n.locked
                || !self.layers[n.layer].editable()
                || n.label_is_cut()
                || n.label.trim().is_empty()
            {
                continue;
            }
            if hidden.get_or_insert_with(|| self.hidden()).contains(&n.id) {
                continue;
            }
            let has_math = crate::math::may_contain_math(&n.label) && n.cell_math(page_math);
            let fills = n.label.contains('%') && n.data.as_ref().is_some_and(|d| d.fills);
            if visit(Lettering::Shape(n.id), &n.label, &n.runs, has_math, fills) {
                return;
            }
        }
        for e in &self.edges {
            if e.locked || !self.layers[e.layer].editable() || !e.has_labels() {
                continue;
            }
            if e.hidden(hidden.get_or_insert_with(|| self.hidden())) {
                continue;
            }
            if !e.label_is_cut(None) && !e.label.trim().is_empty() {
                let has_math = crate::math::may_contain_math(&e.label) && e.cell_math(page_math);
                let fills = e.label.contains('%') && e.data.as_ref().is_some_and(|d| d.fills);
                if visit(
                    Lettering::Line(e.id, None),
                    &e.label,
                    &e.runs,
                    has_math,
                    fills,
                ) {
                    return;
                }
            }
            for l in &e.labels {
                if !e.label_is_cut(Some(l.id)) && !l.text.trim().is_empty() {
                    let has_math =
                        crate::math::may_contain_math(&l.text) && l.cell_math(e, page_math);
                    let fills = l.text.contains('%')
                        && (l.data.as_ref().is_some_and(|d| d.fills)
                            || e.data.as_ref().is_some_and(|d| d.fills));
                    if visit(
                        Lettering::Line(e.id, Some(l.id)),
                        &l.text,
                        &l.runs,
                        has_math,
                        fills,
                    ) {
                        return;
                    }
                }
            }
        }
    }

    /// Editable, visible shape and connector labels on this page for spellchecking.
    pub fn spell_passages(&self, page_index: usize) -> Vec<SpellPassage> {
        let mut out = Vec::new();
        self.for_each_spell_label(|place, text, runs, has_math, fills| {
            let skip = collect_skip_ranges(text, runs, has_math, fills);
            out.push(SpellPassage {
                page: page_index,
                place,
                text: text.to_owned(),
                skip,
            });
            false
        });
        out
    }
}

impl DiagramSession {
    /// Editable, visible labels across all pages in page and reading order.
    pub fn all_spell_passages(&self) -> Vec<SpellPassage> {
        let mut out = Vec::new();
        for (idx, page) in self.pages.iter().enumerate() {
            out.extend(page.spell_passages(idx));
        }
        out
    }

    /// Replace a single verified byte `range` inside a shape or connector label as one undo step,
    /// keeping plain text as ordinary `.drawio` text and preserving inline HTML formatting when present.
    pub fn replace_label_range(
        &mut self,
        page: usize,
        place: Lettering,
        range: std::ops::Range<usize>,
        expected: &str,
        replacement: &str,
    ) -> Result<bool> {
        let sheet = self.pages.get(page).context("page index out of bounds")?;
        if expected == replacement {
            return Ok(false);
        }
        match place {
            Lettering::Shape(id) => {
                let Some(at) = sheet.nodes.iter().position(|n| {
                    n.id == id && !n.is_mute() && !n.locked && sheet.layers[n.layer].editable()
                }) else {
                    return Ok(false);
                };
                let old = &sheet.nodes[at];
                if old.label.get(range.clone()) != Some(expected) {
                    return Ok(false);
                }
                let mut next =
                    String::with_capacity(old.label.len() - range.len() + replacement.len());
                next.push_str(&old.label[..range.start]);
                next.push_str(replacement);
                next.push_str(&old.label[range.end..]);
                self.check_label(&next, old.label.len())?;
                let edit = prepare_label(old.html_label.as_deref(), &old.label, next)?;
                if matches!(edit, LabelEdit::Same) {
                    return Ok(false);
                }
                self.checkpoint_node(page, at);
                let node = &mut self.pages[page].nodes[at];
                node.html_edited = true;
                sheet::forget_label_key(node);
                update_label(
                    &mut node.label,
                    &mut node.html_label,
                    &mut node.runs,
                    &mut node.lost_formatting,
                    edit,
                );
                Ok(true)
            }
            Lettering::Line(edge_id, sub) => {
                let Ok(idx) = self.edge_index(page, edge_id) else {
                    return Ok(false);
                };
                let edge = &self.pages[page].edges[idx];
                match sub {
                    None => {
                        if edge.label.get(range.clone()) != Some(expected) {
                            return Ok(false);
                        }
                        let mut next = String::with_capacity(
                            edge.label.len() - range.len() + replacement.len(),
                        );
                        next.push_str(&edge.label[..range.start]);
                        next.push_str(replacement);
                        next.push_str(&edge.label[range.end..]);
                        self.check_label(&next, edge.label.len())?;
                        let edit = prepare_label(edge.html_label.as_deref(), &edge.label, next)?;
                        if matches!(edit, LabelEdit::Same) {
                            return Ok(false);
                        }
                        self.checkpoint();
                        let e = &mut self.pages[page].edges[idx];
                        update_label(
                            &mut e.label,
                            &mut e.html_label,
                            &mut e.runs,
                            &mut e.lost_formatting,
                            edit,
                        );
                        Ok(true)
                    }
                    Some(lid) => {
                        let Some(lat) = edge.labels.iter().position(|l| l.id == lid) else {
                            return Ok(false);
                        };
                        let l = &edge.labels[lat];
                        if l.text.get(range.clone()) != Some(expected) {
                            return Ok(false);
                        }
                        let mut next =
                            String::with_capacity(l.text.len() - range.len() + replacement.len());
                        next.push_str(&l.text[..range.start]);
                        next.push_str(replacement);
                        next.push_str(&l.text[range.end..]);
                        self.check_label(&next, l.text.len())?;
                        let edit = prepare_label(l.html.as_deref(), &l.text, next)?;
                        if matches!(edit, LabelEdit::Same) {
                            return Ok(false);
                        }
                        self.checkpoint();
                        let l = &mut self.pages[page].edges[idx].labels[lat];
                        update_label(
                            &mut l.text,
                            &mut l.html,
                            &mut l.runs,
                            &mut l.lost_formatting,
                            edit,
                        );
                        Ok(true)
                    }
                }
            }
        }
    }
}
