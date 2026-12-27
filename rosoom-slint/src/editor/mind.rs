// SPDX-License-Identifier: MPL-2.0
use super::*;
use rosoom_core::edit::Mind;

pub(super) fn message(action: Idea, rtl: bool) -> &'static str {
    match (action, rtl) {
        (Idea::Paste, true) => "انسخ قائمة بعنوان واحد. استخدم علامة جدولة أو مسافتين لكل مستوى.",
        (Idea::Paste, false) => {
            "Copy a list with one root. Indent each level with a tab or two spaces."
        }
        (Idea::Sibling, true) => "للجذر فروع فقط. اضغط Tab لإضافة فرع.",
        (Idea::Sibling, false) => "Use Tab to add a child to the root.",
        (Idea::Copy, true) => "تعذّر نسخ القائمة.",
        (Idea::Copy, false) => "Could not copy the outline.",
        (_, true) => "تعذّر تنفيذ الأمر هنا. اختر فكرة في شجرة قابلة للتحرير.",
        (_, false) => "Unavailable here. Select an idea in an editable tree.",
    }
}

impl Editor {
    pub(super) fn describe_idea(&self, ui: &EditorWindow) -> String {
        let rtl = ui.get_rtl();
        let name = self.describe(rtl);
        if ui.get_mind_mode() {
            if let Some(n) = self.node()
                && !ui.get_selection().multiple
                && let Ok((level, count, folded)) = self.session.idea_info(self.page, n.id)
            {
                let state = match (rtl, folded) {
                    (true, true) => "مطوي",
                    (true, false) => "مفتوح",
                    (false, true) => "folded",
                    (false, false) => "open",
                };
                let [r, g, b, _] = n.stroke;
                let colour = format!("#{r:02X}{g:02X}{b:02X}");
                return if rtl {
                    format!(
                        "خريطة ذهنية، {name}، المستوى {level}، الفروع {count}، {state}، اللون {colour}"
                    )
                } else {
                    format!(
                        "Mind map, {name}, level {level}, {count} children, {state}, colour {colour}"
                    )
                };
            }
            ui.set_mind_mode(false);
        }
        name
    }

    pub(super) fn idea(&mut self, ui: &EditorWindow, action: Idea) -> Result<()> {
        self.flush()?;
        self.landed = None;
        if action == Idea::Toggle && ui.get_mind_mode() {
            ui.set_mind_mode(false);
            return self.sync(ui);
        }
        let rtl = ui.get_rtl();
        let page = self.page;
        let new_root =
            action == Idea::Toggle && self.cursor.nodes.is_empty() && !ui.get_selection().edge;
        let id = if new_root || action == Idea::Paste {
            let text = if new_root {
                if rtl { "فكرة" } else { "Idea" }.to_string()
            } else {
                clipboard::outline()?
            };
            self.session
                .import_map(page, ui.get_layer() as usize, &text, rtl)?
        } else {
            ensure!(!ui.get_selection().multiple, "select one idea");
            let id = self.node().context("no idea")?.id;
            match action {
                Idea::Toggle => {
                    self.session.idea_info(page, id)?;
                    id
                }
                Idea::Copy => return clipboard::copy_text(self.session.map_text(page, id)?),
                _ => {
                    let op = match action {
                        Idea::Child => Mind::Child,
                        Idea::Sibling => Mind::Sibling,
                        Idea::Parent => Mind::Parent,
                        Idea::First => Mind::First,
                        Idea::Next => Mind::Next,
                        Idea::Previous => Mind::Previous,
                        Idea::Earlier => Mind::MoveUp,
                        Idea::Later => Mind::MoveDown,
                        Idea::Fold => Mind::FoldBranch,
                        Idea::Colour => Mind::Colour,
                        _ => unreachable!(),
                    };
                    self.session.mind(page, id, op, rtl)?
                }
            }
        };
        let p = self.active();
        let size = (p.width, p.height);
        let bounds = p.nodes.iter().find(|n| n.id == id).map(|n| n.bounds);
        ui.set_mind_mode(true);
        self.show_place(
            ui,
            page,
            Cursor {
                nodes: vec![id],
                ..Default::default()
            },
            size,
            bounds,
        )?;
        if new_root || matches!(action, Idea::Child | Idea::Sibling) {
            self.landed = Some((id, self.session.revision()));
        }
        Ok(())
    }
}
