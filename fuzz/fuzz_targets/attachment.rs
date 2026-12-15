// SPDX-License-Identifier: MPL-2.0
#![no_main]
use libfuzzer_sys::fuzz_target;
fuzz_target!(|data: &[u8]| {
    if let Ok(doc) = rosoom_core::parse(data) {
        for page in doc.pages.iter().take(2) {
            let _ = rosoom_render::render(page, 256, 256, &rosoom_render::LocalText);
        }
    }
});
