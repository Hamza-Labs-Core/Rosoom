// SPDX-License-Identifier: MPL-2.0
//! Compile the editor UI with the Maktab-Kit `.slint` library, which the kit's
//! own build script publishes as `DEP_MAKTAB_KIT_UI_DIR`, and put the user guide
//! into the app for the help window.
fn main() {
    maktab_kit::guide::embed("../docs/guide");
    let kit = std::env::var_os("DEP_MAKTAB_KIT_UI_DIR").expect("maktab-kit is a dependency");
    // For tests/cashmere.rs.
    println!(
        "cargo:rustc-env=MAKTAB_KIT_UI={}",
        std::path::Path::new(&kit).display()
    );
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
    slint_build::compile_with_config("src/editor.slint", config.clone())
        .expect("compile the editor UI");
    // A host window for tests/viewer.rs: RosoomViewer is for other apps, and
    // no window of this one uses it.
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("embed.rs");
    let inputs = slint_build::compile_with_output_path("tests/embed.slint", out, config)
        .expect("compile the viewer for hosts");
    for input in inputs {
        println!("cargo:rerun-if-changed={}", input.display());
    }
}
