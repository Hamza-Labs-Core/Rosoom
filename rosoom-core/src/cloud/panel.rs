// SPDX-License-Identifier: MPL-2.0
use super::{Icon, RESOURCES};

#[derive(Default)]
pub struct Panel {
    pub favourites: Vec<std::sync::Arc<str>>,
    pub recent: Vec<std::sync::Arc<str>>,
}
impl Panel {
    pub fn search(&self, query: &str) -> Vec<&'static Icon> {
        self.search_in(RESOURCES.iter(), query)
    }
    pub fn search_in<'a>(
        &self,
        icons: impl Iterator<Item = &'a Icon>,
        query: &str,
    ) -> Vec<&'a Icon> {
        let q = query.trim().to_lowercase();
        let mut rows: Vec<_> = icons
            .filter(|i| {
                let text = format!("{} {} {} {}", i.id, i.en, i.ar, i.keywords).to_lowercase();
                q.split_whitespace().all(|word| text.contains(word))
            })
            .collect();
        rows.sort_by_key(|i| {
            (
                !self.favourites.contains(&i.id),
                self.recent
                    .iter()
                    .position(|id| id == &i.id)
                    .unwrap_or(usize::MAX),
            )
        });
        rows
    }
    pub fn favourite(&mut self, i: &Icon) {
        if let Some(pos) = self.favourites.iter().position(|id| *id == i.id) {
            self.favourites.remove(pos);
        } else {
            self.favourites.push(i.id.clone())
        }
    }
    pub fn used(&mut self, i: &Icon) {
        self.recent.retain(|id| *id != i.id);
        self.recent.insert(0, i.id.clone());
        self.recent.truncate(16);
    }
}
