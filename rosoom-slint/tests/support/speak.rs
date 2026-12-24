// SPDX-License-Identifier: MPL-2.0
/// Choose the language as Settings does. A window follows its next choice
/// there, so a language set on the window alone would not last.
fn speak(arabic: bool) {
    use maktab_kit::{settings, shared};
    settings::change(shared::Choices {
        language: Some(if arabic {
            shared::Language::Arabic
        } else {
            shared::Language::English
        }),
        ..Default::default()
    });
}
