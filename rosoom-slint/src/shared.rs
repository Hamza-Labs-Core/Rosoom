// SPDX-License-Identifier: MPL-2.0
//! What Rosoom shares with the other Maktab apps: the Settings window, whose
//! language, theme and dark pages are one choice for all of them, and the help
//! window with the guide of `docs/guide`.
use crate::editor::{self, EditorWindow};
use maktab_kit::{
    App,
    settings::{self, Look},
    shared::{Choices, Language, Theme},
};
use slint::ComponentHandle;

/// The user guide, checked and embedded by `build.rs`.
static GUIDE: maktab_kit::guide::Source = include!(concat!(env!("OUT_DIR"), "/guide.rs"));

/// Where "Open online" finds the same guide.
const SITE: &str = "https://rosoom.hamzalabs.dev";

/// Read the settings of this user and follow them. The app calls this before
/// its first window. A window made without it, as in the tests, keeps its
/// choices in memory and never sees or changes those of the user.
pub fn start_settings() {
    settings::start(Choices::default());
    // A style can be copied from one window to another. Each is a process.
    if let Some(folder) = editor::kept() {
        editor::share_styles(&folder);
        editor::formats::keep_choice_in(Some(folder.clone()));
        editor::persist_in(folder);
    }
}

fn language(arabic: bool) -> Option<Language> {
    Some(if arabic {
        Language::Arabic
    } else {
        Language::English
    })
}

fn theme(dark: bool) -> Option<Theme> {
    Some(if dark { Theme::Dark } else { Theme::Light })
}

/// A version from before the shared settings closed for the update to this one,
/// with these on screen. They count only where no Maktab app has a choice yet.
/// That version always started in Arabic and light, whatever the system said,
/// so only English, dark and the white page were chosen by someone.
pub(crate) fn hand_over(dark: bool, arabic: bool, white: bool) {
    settings::start(Choices {
        language: language(arabic).filter(|_| !arabic),
        theme: theme(dark).filter(|_| dark),
        dark_pages: white.then_some(false),
        ..Choices::default()
    });
}

/// Give a window the shared Settings and help. From here on it follows the
/// shared choices.
pub(crate) fn install(ui: &EditorWindow) {
    ui.global::<crate::Tokens>()
        .set_reduced_motion(maktab_kit::motion::reduced());
    if !settings::active() {
        let own = Choices {
            language: language(true),
            theme: theme(false),
            ..Choices::default()
        };
        settings::start_in(None, own);
    }
    // The commands of the window: from what it shows to the other one.
    let weak = ui.as_weak();
    ui.on_toggle_theme(move || {
        if let Some(ui) = weak.upgrade() {
            settings::change(Choices {
                theme: theme(!ui.get_dark()),
                ..Choices::default()
            });
        }
    });
    let weak = ui.as_weak();
    ui.on_toggle_language(move || {
        if let Some(ui) = weak.upgrade() {
            settings::change(Choices {
                language: language(!ui.get_rtl()),
                ..Choices::default()
            });
        }
    });
    let weak = ui.as_weak();
    ui.on_flip_page(move || {
        if let Some(ui) = weak.upgrade() {
            settings::change(Choices {
                dark_pages: Some(ui.get_page_white()),
                ..Choices::default()
            });
        }
    });
    let weak = ui.as_weak();
    maktab_kit::install_settings! {
        ui: *ui, app: App::Rosoom, types: crate::editor, window: SettingsWindow,
        applied: |ui: &EditorWindow, look: &Look| {
            ui.set_page_white(look.page < 0);
            editor::set_dark_page(ui, look.page.abs());
            ui.invoke_look_changed();
        },
        opened: |window: &crate::SettingsWindow| {
            window.set_default_format(editor::formats::chosen());
            let (settings, ui) = (window.as_weak(), weak.clone());
            window.on_choose_default_format(move |row| {
                editor::formats::choose(row);
                if let Some(window) = settings.upgrade() {
                    window.set_default_format(editor::formats::chosen());
                }
                if let Some(ui) = ui.upgrade() {
                    ui.invoke_default_format_changed();
                }
            });
        },
    }
    let weak = ui.as_weak();
    maktab_kit::install_help! {
        ui: *ui, app: App::Rosoom, types: crate::editor, guide: &GUIDE,
        site: SITE,
        // The same question as for a link in a drawing.
        online: move |address: &str| {
            if let Some(ui) = weak.upgrade() {
                editor::ask_to_open(&ui, address);
            }
        },
    }
}
