// SPDX-License-Identifier: MPL-2.0
//! What the question about unsaved changes and Save as need from here.
use super::*;

/// The name of the file in `path` without its ending, by bytes. All of the
/// path when it ends in no name.
fn name_in(path: &str) -> (usize, usize) {
    let file = Path::new(path);
    let text = |part: Option<&std::ffi::OsStr>| part.and_then(|p| p.to_str().map(str::len));
    match (text(file.file_name()), text(file.file_stem())) {
        (Some(name), Some(stem)) if !path.ends_with(['/', '\\']) && name <= path.len() => {
            let start = path.len() - name;
            (start, start + stem)
        }
        _ => (0, path.len()),
    }
}

/// Why nothing was saved: this value is not one the field takes.
fn not_saved(value: Option<&str>, rtl: bool) -> String {
    // Apart from the direction of the sentence, and short.
    let value = value.map(|v| maktab_kit::names::short(v.trim()));
    match (value, rtl) {
        (Some(v), false) if v.is_empty() => "Not saved. This field needs a value.".into(),
        (Some(v), true) if v.is_empty() => "لم يُحفظ المخطط. يحتاج هذا الحقل إلى قيمة.".into(),
        (Some(v), false) => format!("Not saved. Correct the value “\u{2068}{v}\u{2069}” first."),
        (Some(v), true) => {
            format!("لم يُحفظ المخطط. صحّح القيمة «\u{2068}{v}\u{2069}» أولًا.")
        }
        (None, false) => "Not saved. What you typed last could not be applied.".into(),
        (None, true) => "لم يُحفظ المخطط. تعذّر تطبيق آخر ما كتبته.".into(),
    }
}

pub(super) fn wire(ui: &EditorWindow, state: &Rc<RefCell<Editor>>) {
    ui.global::<TextOps>().on_name_in(|path| {
        let (start, end) = name_in(&path);
        Part {
            start: start as i32,
            end: end as i32,
        }
    });
    let weak = ui.as_weak();
    let state = state.clone();
    ui.on_refused_draft(move || {
        let Some(w) = weak.upgrade() else {
            return Field::Label;
        };
        let s = state.borrow();
        let draft = s.pending.first();
        let value = draft.map(|edit| edit.value.as_str());
        w.set_error(not_saved(value, w.get_rtl()).into());
        draft.map_or(Field::Label, |edit| edit.field)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_in_a_path() {
        for (path, name) in [
            ("/home/me/diagram.drawio", "diagram"),
            ("/مخططات/خطة 2027.drawio", "خطة 2027"),
            ("plan.v2.svg", "plan.v2"),
            ("plan", "plan"),
            ("/home/me/", "/home/me/"),
            ("", ""),
        ] {
            let (start, end) = name_in(path);
            assert_eq!(&path[start..end], name, "{path}");
        }
    }
}
