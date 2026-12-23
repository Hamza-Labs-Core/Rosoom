// SPDX-License-Identifier: MPL-2.0
use super::*;
use rosoom_core::cloud::Starter;
use std::collections::HashMap;

struct Template {
    id: &'static str,
    english: &'static str,
    arabic: &'static str,
    category: &'static str,
    create: Box<dyn Fn(bool, bool) -> Result<DiagramSession>>,
}

fn registry() -> Vec<Template> {
    let mut entries = vec![Template {
        id: "blank",
        english: "Blank diagram",
        arabic: "رسم فارغ",
        category: "blank",
        create: Box::new(|_, _| DiagramSession::new_blank(960., 640.)),
    }];
    for (id, english, arabic, category, starter) in [
        (
            "web",
            "Three-tier web app",
            "تطبيق ويب من ثلاث طبقات",
            "infrastructure",
            Starter::Web,
        ),
        (
            "cluster",
            "Kubernetes orders",
            "الطلبات في Kubernetes",
            "infrastructure",
            Starter::Cluster,
        ),
        (
            "events",
            "Event processing",
            "معالجة الأحداث",
            "process",
            Starter::Events,
        ),
        (
            "hybrid",
            "Hybrid network",
            "شبكة هجينة",
            "infrastructure",
            Starter::Hybrid,
        ),
        (
            "pipeline",
            "Data pipeline",
            "مسار البيانات",
            "process",
            Starter::Pipeline,
        ),
    ] {
        entries.push(Template {
            id,
            english,
            arabic,
            category,
            create: Box::new(move |ar, _| starter.create(ar)),
        });
    }
    entries.extend(rosoom_core::templates::BUILTINS.iter().map(|t| Template {
        id: t.id,
        english: t.english,
        arabic: t.arabic,
        category: t.category,
        create: Box::new(move |ar, dark| t.instantiate(ar, dark)),
    }));
    entries
}

fn matches(t: &Template, q: &str, group: i32) -> bool {
    let category = match t.category {
        "people" | "process" => 1,
        "software" | "infrastructure" => 2,
        "planning" => 3,
        _ => 0,
    };
    (group == 0 || group == category)
        && [t.english, t.arabic, t.id, t.category]
            .iter()
            .any(|s| s.to_lowercase().contains(q))
}

fn thumbnail(t: &Template, ar: bool, dark: bool) -> Result<Image> {
    if t.id == "blank" {
        return Ok(Image::default());
    }
    let session = (t.create)(ar, dark)?;
    let original = &session.pages()[0];
    let page = if dark && original.background_color().is_none() {
        dark_page(original)
    } else {
        original.clone()
    };
    let target = if dark {
        rosoom_core::picture::Background::Dark
    } else {
        rosoom_core::picture::Background::Light
    };
    let pix = rosoom_render::picture(
        &page,
        rosoom_core::picture::PictureOptions { target },
        640,
        360,
        &rosoom_render::LocalText,
    )?;
    Ok(Image::from_rgba8_premultiplied(
        SharedPixelBuffer::clone_from_slice(pix.data(), pix.width(), pix.height()),
    ))
}

fn replace(ui: &EditorWindow, editor: &mut Editor, mut session: DiagramSession) -> Result<()> {
    session.mark_unsaved();
    let mut next = Editor {
        session,
        page: 0,
        cursor: Cursor::default(),
        rendered: None,
        pending: Vec::new(),
        install_dir: editor.install_dir.clone(),
        current_file: None,
    };
    if let Err(err) = next.sync(ui) {
        editor.sync(ui)?;
        return Err(err);
    }
    *editor = next;
    ui.set_doc_name(Default::default());
    ui.set_simplified(editor.session.import_simplified());
    let path = |export| {
        crate::update::default_document_path(export, None, editor.install_dir.as_deref())
            .to_string_lossy()
            .into_owned()
            .into()
    };
    ui.set_default_save_path(path(false));
    ui.set_default_export_path(path(true));

    ui.set_error(Default::default());
    Ok(())
}

pub(super) fn wire(ui: &EditorWindow, state: Rc<RefCell<Editor>>) {
    let entries = Rc::new(registry());
    ui.set_has_planning(entries.iter().any(|t| t.category == "planning"));
    let list = entries.clone();
    let cache = RefCell::new(HashMap::new());
    let weak = ui.as_weak();
    ui.on_search_templates(move |query, group| {
        let Some(w) = weak.upgrade() else { return };
        let (ar, dark) = (w.get_rtl(), w.get_dark());
        let q = query.trim().to_lowercase();
        let mut cache = cache.borrow_mut();
        let mut cards = Vec::new();
        for (i, t) in list
            .iter()
            .enumerate()
            .filter(|(_, t)| matches(t, &q, group))
        {
            let art = cache
                .entry((i, ar, dark))
                .or_insert_with(|| thumbnail(t, ar, dark).unwrap_or_default());
            cards.push(TemplateCard {
                index: i as i32,
                title: if ar { t.arabic } else { t.english }.into(),
                art: art.clone(),
            });
        }
        if group == 0 {
            // Sort only the combined view. Keep the registry index for opening
            // a card and preserve the original order inside each category.
            const FIRST: &[&str] = &[
                "blank",
                "flowchart",
                "organization",
                "mind-map",
                "timeline",
                "swimlanes",
                "database",
                "uml",
                "sequence",
                "floor-plan",
            ];
            cards.sort_by_key(|card| {
                FIRST
                    .iter()
                    .position(|id| *id == list[card.index as usize].id)
                    .unwrap_or(FIRST.len())
            });
        }
        w.set_template_cards(ModelRc::new(VecModel::from(cards)));
    });
    let weak = ui.as_weak();
    ui.on_start_template(move |index, confirmed| {
        let Some(w) = weak.upgrade() else {
            return false;
        };
        let Some(t) = entries.get(index as usize) else {
            return false;
        };
        if !w.get_templates_open() || w.get_update_installing() || !w.invoke_flush() {
            return false;
        }
        let mut editor = state.borrow_mut();
        if !confirmed && (editor.session.is_dirty() || w.get_dirty()) {
            return false;
        }
        (t.create)(w.get_rtl(), w.get_dark())
            .and_then(|session| replace(&w, &mut editor, session))
            .is_ok()
    });
}
