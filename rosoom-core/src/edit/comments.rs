// SPDX-License-Identifier: MPL-2.0
//! A versioned custom attribute on the draw.io user object (root for a page).
use super::{CellData, DataChange, DiagramNode, DiagramSession};
use anyhow::{Context, Result, ensure};

pub const KEY: &str = "rosoomCommentsV1";
/// Author, creation time (RFC 3339), plain text.
pub type Message = (String, String, String);
/// Resolution applies to the whole conversation. The first message starts it.
pub type Thread = (bool, Vec<Message>);

pub enum Action {
    Add(Message),
    Reply(usize, Message),
    Edit(usize, usize, String),
    Toggle(usize),
    Delete(usize, usize),
}

fn decode(data: &CellData) -> Result<Vec<Thread>> {
    let Some(value) = data.value(KEY) else {
        return Ok(vec![]);
    };
    let threads: Vec<Thread> =
        serde_json::from_str(value).map_err(|_| anyhow::anyhow!("invalid comments"))?;
    ensure!(
        threads.iter().all(|(_, messages)| !messages.is_empty()),
        "empty thread"
    );
    Ok(threads)
}

impl DiagramNode {
    pub fn open_comments(&self) -> usize {
        self.data
            .as_deref()
            .and_then(|d| decode(d).ok())
            .map_or(0, |v| v.iter().filter(|t| !t.0).count())
    }
}

impl DiagramSession {
    fn comment_data(&self, page: usize, id: Option<u64>) -> Result<CellData> {
        ensure!(page < self.pages().len(), "page");
        match id {
            Some(id) => self.cell_data(page, id).context("shape"),
            None => Ok(self.page_data(page)),
        }
    }
    pub fn comments(&self, page: usize, id: Option<u64>) -> Result<Vec<Thread>> {
        decode(&self.comment_data(page, id)?)
    }
    pub fn comment(&mut self, page: usize, id: Option<u64>, action: Action) -> Result<bool> {
        let mut data = self.comment_data(page, id)?;
        if let Some(id) = id {
            ensure!(self.pages()[page].lock_of(id).is_none(), "locked");
        }
        let mut threads = decode(&data)?;
        let valid = |m: &Message| {
            !m.0.trim().is_empty() && !m.1.trim().is_empty() && !m.2.trim().is_empty()
        };
        match action {
            Action::Add(m) => {
                ensure!(valid(&m), "empty comment");
                threads.push((false, vec![m]));
            }
            Action::Reply(i, m) => {
                ensure!(valid(&m), "empty reply");
                let t = threads.get_mut(i).context("thread")?;
                t.0 = false;
                t.1.push(m);
            }
            Action::Edit(i, j, text) => {
                ensure!(!text.trim().is_empty(), "empty edit");
                threads
                    .get_mut(i)
                    .and_then(|t| t.1.get_mut(j))
                    .context("message")?
                    .2 = text;
            }
            Action::Toggle(i) => {
                let t = threads.get_mut(i).context("thread")?;
                t.0 = !t.0;
            }
            Action::Delete(i, j) => {
                let t = threads.get_mut(i).context("thread")?;
                ensure!(j < t.1.len(), "message");
                if j == 0 {
                    threads.remove(i);
                } else {
                    t.1.remove(j);
                }
            }
        }
        data.entries.retain(|(key, _)| key != KEY);
        if !threads.is_empty() {
            data.entries
                .push((KEY.into(), serde_json::to_string(&threads)?));
        }
        let mut change = DataChange::default();
        if let Some(id) = id {
            change.cell = Some((id, data));
        } else {
            change.page = Some(data);
        }
        self.set_data(page, change)
    }
}
