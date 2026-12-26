// SPDX-License-Identifier: MPL-2.0
use super::*;
use rosoom_core::edit::comments::Action;

pub(super) fn badges(ui: &EditorWindow, page: &DiagramPage) {
    let marks = page.nodes.iter().filter_map(|node| {
        let count = node.open_comments();
        if count == 0 || page.is_hidden(node) {
            return None;
        }
        Some(CommentMark {
            left: node.bounds.x + node.bounds.w,
            top: node.bounds.y,
            count: count as i32,
            name: node.label.as_str().into(),
        })
    });
    ui.set_comment_marks(model(marks));
}

impl Editor {
    fn comment_shape(&self) -> Option<u64> {
        if self.view.is_some() {
            return None;
        }
        match (self.cursor.nodes.as_slice(), self.cursor.fixed.as_slice()) {
            ([id], []) => Some(*id),
            ([], [id]) if self.shape(*id).is_some() => Some(*id),
            _ => None,
        }
    }
    pub(super) fn open_comments(&self, w: &EditorWindow) {
        w.set_comment_shape(self.comment_shape().is_some());
        w.set_comment_page(self.comment_shape().is_none());
        w.set_comment_filter(0);
        w.set_comment_body(Default::default());
        w.set_comment_mode(0);
        self.list_comments(w);
        w.set_comments_open(true);
    }
    fn list_comments(&self, w: &EditorWindow) {
        let rtl = w.get_rtl();
        let mut rows = Vec::new();
        w.set_comment_error(Default::default());
        if let Some(view) = &self.view {
            for (shape, (author, date, body)) in &view[self.page].page.comments {
                let target = match shape {
                    Some(id) if rtl => format!("شكل {id}"),
                    Some(id) => format!("Shape {id}"),
                    None if rtl => "صفحة".into(),
                    None => "Page".into(),
                };
                rows.push(CommentRow {
                    heading: format!(
                        "{target} · \u{2068}{author}\u{2069} · \u{2066}{date}\u{2069}"
                    )
                    .into(),
                    body: body.as_str().into(),
                    ..Default::default()
                });
            }
        } else {
            let id = if w.get_comment_page() {
                None
            } else {
                self.comment_shape()
            };
            match self.session.comments(self.page, id) {
                Ok(threads) => {
                    for (i, (done, messages)) in threads.into_iter().enumerate() {
                        if matches!((w.get_comment_filter(), done), (1, true) | (2, false)) {
                            continue;
                        }
                        for (j, (author, date, body)) in messages.into_iter().enumerate() {
                            let status = match (done, rtl) {
                                (true, true) => "محلول",
                                (true, false) => "Resolved",
                                (false, true) => "مفتوح",
                                _ => "Open",
                            };
                            let heading = format!(
                                "#{} · {status} · \u{2068}{author}\u{2069} · \u{2066}{date}\u{2069}",
                                i + 1
                            );
                            rows.push(CommentRow {
                                thread: i as i32,
                                part: j as i32,
                                done,
                                heading: heading.into(),
                                body: body.into(),
                            });
                        }
                    }
                }
                Err(_) => w.set_comment_error(
                    if rtl {
                        "تعذرت قراءة التعليقات"
                    } else {
                        "Cannot read these comments"
                    }
                    .into(),
                ),
            }
        }
        w.set_comment_rows(model(rows.into_iter()));
    }

    pub(super) fn comment_action(&mut self, w: &EditorWindow, op: i32, i: i32, j: i32) {
        if !w.get_comments_open() {
            return;
        }
        if op == 0 {
            self.list_comments(w);
            return;
        }
        if self.view.is_some() {
            return;
        }
        let id = if w.get_comment_page() {
            None
        } else {
            let Some(id) = self.comment_shape() else {
                return;
            };
            Some(id)
        };
        let (i, j) = (i as usize, j as usize);
        let body = w.get_comment_body().trim().to_owned();
        let message = || {
            (
                w.get_comment_author().trim().to_owned(),
                chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                body.clone(),
            )
        };
        let action = match op {
            1 => Action::Add(message()),
            2 => Action::Reply(i, message()),
            3 => Action::Edit(i, j, body.clone()),
            4 => Action::Toggle(i),
            5 => Action::Delete(i, j),
            _ => return,
        };
        let before = self.session.clone();
        let result = self
            .session
            .comment(self.page, id, action)
            .and_then(|_| self.sync(w));
        tracing::debug!(
            op,
            shape = id.is_some(),
            accepted = result.is_ok(),
            "comment action"
        );
        if result.is_err() {
            self.session = before;
            let _ = self.sync(w);
            w.set_comment_error(
                if w.get_rtl() {
                    "تعذر الحفظ. تحقق من الاسم والنص وحجم التعليقات."
                } else {
                    "Could not save. Check name, text and comment size."
                }
                .into(),
            );
            return;
        }
        w.set_comment_mode(0);
        w.set_comment_body(Default::default());
        if op <= 2 {
            w.set_comment_filter(0);
        }
        self.list_comments(w);
    }
}
