// SPDX-License-Identifier: MPL-2.0
//! Drawing links are untrusted, including the ones read from disk.
use super::*;

const PAGE: &str = "data:page/id,";

fn clean(text: &str) -> bool {
    !text.is_empty() && text.len() <= 4096 && !text.chars().any(|c| {
        c.is_control() || matches!(c,'\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'"'|'<'|'>'|'|'|'*')
    })
}

fn mail(text: &str) -> bool {
    text.get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("mailto:"))
        && text[7..]
            .split('?')
            .next()
            .is_some_and(|to| to.contains('@') && !to.starts_with('-'))
        && !text.contains([' ', '\\'])
        && !text.to_ascii_lowercase().contains("%0a")
        && !text.to_ascii_lowercase().contains("%0d")
}

fn local(text: &str) -> Option<PathBuf> {
    let decoded;
    let mut raw = text;
    if let Some(path) = text.strip_prefix("file://") {
        if !path.starts_with('/') {
            return None;
        }
        decoded = percent_encoding::percent_decode_str(path)
            .decode_utf8()
            .ok()?;
        raw = &decoded;
        if cfg!(windows) && raw.as_bytes().get(2) == Some(&b':') {
            raw = &raw[1..];
        }
    }
    if !clean(raw)
        || ["//", "\\\\", "/\\", "\\/"]
            .iter()
            .any(|s| raw.starts_with(*s))
    {
        return None;
    }
    let path = Path::new(raw);
    let drive = cfg!(windows) && path.is_absolute() && raw.as_bytes().get(1) == Some(&b':');
    if raw[if drive { 2 } else { 0 }..].contains([':', '?', '#']) {
        return None;
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "pdf"
            | "txt"
            | "md"
            | "csv"
            | "drawio"
            | "odg"
            | "fodg"
            | "mmd"
            | "dot"
            | "xml"
            | "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "gif"
            | "docx"
            | "xlsx"
            | "pptx"
            | "odt"
            | "ods"
            | "odp"
    )
    .then(|| path.to_owned())
}

/// Resolve relative paths before preview. Dispatch checks this again even
/// when a caller invokes the window callback directly.
pub(super) fn preview(text: &str, file: Option<&Path>) -> Option<String> {
    if !clean(text) || text.trim() != text {
        return None;
    }
    if web_link(text).is_some()
        || mail(text)
        || text
            .strip_prefix(PAGE)
            .or_else(|| text.strip_prefix("page://"))
            .or_else(|| text.strip_prefix('#'))
            .is_some_and(|id| !id.is_empty())
    {
        return Some(text.into());
    }
    let path = local(text)?;
    let path = if path.is_absolute() {
        path
    } else {
        file?.parent()?.join(path)
    };
    let path = std::path::absolute(path).ok()?;
    let text = path.to_str()?;
    local(text)?;
    Some(text.to_owned())
}

fn value(data: &rosoom_core::edit::CellData, key: &str) -> String {
    data.entries
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

impl Editor {
    pub(super) fn focus_target(&self, ui: &EditorWindow, id: Option<u64>) {
        let data = id
            .and_then(|id| self.session.cell_data(self.page, id))
            .unwrap_or_default();
        ui.set_focus_hint(value(&data, "tooltip").into());
        ui.set_focus_link(
            preview(&value(&data, "link"), self.current_file.as_deref())
                .unwrap_or_default()
                .into(),
        );
    }

    fn at(&mut self, x: f32, y: f32, hint: bool) -> Option<String> {
        if let Some(pages) = &self.view {
            let page = &pages.get(self.page)?.page;
            if let Some(target) = page.targets.iter().rev().find(|t| t.contains(x, y)) {
                return Some(if hint {
                    target.hint.clone()
                } else {
                    target.link.clone()
                });
            }
            return if hint {
                None
            } else {
                page.hit(x, y).map(str::to_owned)
            };
        }
        let id = self
            .session
            .hit_test_node(self.page, x, y)
            .or_else(|| self.active().locked_at(x, y))
            .or_else(|| self.line_at((x, y), 5.).map(|v| v.0))
            .or_else(|| self.near_line((x, y), 5., true).map(|v| v.0))?;
        Some(value(
            &self.session.cell_data(self.page, id)?,
            if hint { "tooltip" } else { "link" },
        ))
    }

    fn visit(&mut self, ui: &EditorWindow, url: &str) -> Result<()> {
        let url = preview(url, self.current_file.as_deref()).context("unsafe link")?;
        if let Some(id) = url
            .strip_prefix(PAGE)
            .or_else(|| url.strip_prefix("page://"))
        {
            let page = if let Some(pages) = &self.view {
                pages
                    .iter()
                    .position(|p| p.page.diagram_id.as_deref() == Some(id))
            } else {
                self.session
                    .pages()
                    .iter()
                    .enumerate()
                    .find(|(index, p)| {
                        p.diagram_id().map_or_else(
                            || id == format!("page-{}", index + 1),
                            |actual| actual == id,
                        )
                    })
                    .map(|(index, _)| index)
            }
            .context("page")?;
            self.flush()?;
            return self.show_place(ui, page, Cursor::default(), (0., 0.), None);
        }
        if let Some(id) = url.strip_prefix('#') {
            if let Some(pages) = &self.view {
                let page = &pages[self.page].page;
                let bounds = page
                    .targets
                    .iter()
                    .find(|t| t.id == id)
                    .context("target")?
                    .bounds;
                let cursor = Cursor {
                    found: Some((self.page, bounds)),
                    ..Default::default()
                };
                return self.show_place(
                    ui,
                    self.page,
                    cursor,
                    (page.width, page.height),
                    Some(bounds),
                );
            }
            let id = self.active().link_cell(id).context("target")?;
            return self.go_to(ui, &format!("{} {id}", self.page));
        }
        if let Some(path) = local(&url) {
            let actual = path.canonicalize()?;
            ensure!(
                actual.is_file() && actual.extension() == path.extension(),
                "file target changed"
            );
        }
        webbrowser::open(&url)?;
        Ok(())
    }
}

pub(super) fn wire(ui: &EditorWindow, state: &Rc<RefCell<Editor>>) {
    let window = ui.as_weak();
    let viewed = state.clone();
    ui.on_next_target(move || {
        let Some(w) = window.upgrade() else { return };
        let mut s = viewed.borrow_mut();
        let index = s.page;
        let Some(pages) = &s.view else { return };
        let page = &pages[index].page;
        let size = (page.width, page.height);
        let after = s
            .cursor
            .found
            .and_then(|(_, b)| page.targets.iter().position(|t| t.bounds == b))
            .map_or(0, |i| i + 1);
        let Some(target) = page.targets[after..]
            .iter()
            .chain(&page.targets[..after])
            .find(|t| !t.hint.is_empty() || !t.link.is_empty())
        else {
            return;
        };
        let bounds = target.bounds;
        let hint = target.hint.clone();
        let link = preview(&target.link, s.current_file.as_deref()).unwrap_or_default();
        let cursor = Cursor {
            found: Some((index, bounds)),
            ..Default::default()
        };
        if s.show_place(&w, index, cursor, size, Some(bounds)).is_ok() {
            w.set_focus_hint(hint.into());
            w.set_focus_link(link.into());
        }
    });
    let links = state.clone();
    ui.on_link_at(move |x, y| {
        let Ok(mut s) = links.try_borrow_mut() else {
            return Default::default();
        };
        let url = s.at(x, y, false).unwrap_or_default();
        preview(&url, s.current_file.as_deref())
            .unwrap_or_default()
            .into()
    });
    let hints = state.clone();
    ui.on_hint_at(move |x, y| {
        hints
            .try_borrow_mut()
            .ok()
            .and_then(|mut s| s.at(x, y, true))
            .unwrap_or_default()
            .into()
    });
    ui.on_browser_link(|url| web_link(&url).is_some());
    let weak = ui.as_weak();
    let state = state.clone();
    ui.on_open_link(move |url| {
        let Some(w) = weak.upgrade() else { return };
        if state.borrow_mut().visit(&w, &url).is_err() {
            w.set_error(
                if w.get_rtl() {
                    "تعذّر فتح الرابط."
                } else {
                    "Could not open the link."
                }
                .into(),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_checked_before_preview_and_dispatch() {
        for bad in [
            "javascript:alert(1)",
            "vBsCrIpT:x",
            "data:text/html,x",
            "cmd:calc.exe",
            "powershell:foo.pdf",
            "file:///C:/Windows/notepad.exe",
            "run.bat",
            "demo.pdf.lnk",
            "//host/share/a.pdf",
            r"\\host\a.pdf",
            "file://host/file.pdf",
            "file:///tmp/a%00.pdf",
            "https://good@evil/",
            "https://host/\u{202e}abc",
            "mailto:a@b?subject=x%0d%0aCc:y",
            "data:page/id,",
            "#",
        ] {
            assert!(
                preview(bad, Some(Path::new("plan.drawio"))).is_none(),
                "{bad}"
            );
        }
        for url in [
            "https://example.org/?a=1&b=2",
            "http://example.org",
            "mailto:team@example.org",
            "#shape-2",
            "data:page/id,p1",
            "page://p1",
        ] {
            assert_eq!(preview(url, None).as_deref(), Some(url));
        }
        let doc = std::env::current_dir().unwrap().join("plan.drawio");
        let resolved = preview("notes/plan.pdf", Some(&doc)).unwrap();
        assert_eq!(
            Path::new(&resolved),
            doc.parent().unwrap().join("notes/plan.pdf")
        );
        assert!(preview("notes/plan.pdf", None).is_none());
    }
}
