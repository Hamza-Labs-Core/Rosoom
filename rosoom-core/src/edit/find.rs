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
