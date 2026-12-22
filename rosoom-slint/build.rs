// SPDX-License-Identifier: MPL-2.0
//! Compile the editor UI with the Maktab-Kit `.slint` library, which the kit's
//! own build script publishes as `DEP_MAKTAB_KIT_UI_DIR`.
fn main() {
    let kit = std::env::var_os("DEP_MAKTAB_KIT_UI_DIR").expect("maktab-kit is a dependency");
    println!(
        "cargo:rustc-env=KIT_FONTS={}/fonts",
        std::path::Path::new(&kit).display()
    );
    let config = slint_build::CompilerConfiguration::new()
        .with_library_paths(std::collections::HashMap::from([(
            "maktab-kit".to_string(),
            kit.into(),
        )]))
        // The title-bar test finds the kit's controls by their labels.
        .with_debug_info(true);
    slint_build::compile_with_config("src/editor.slint", config).expect("compile the editor UI");
}
