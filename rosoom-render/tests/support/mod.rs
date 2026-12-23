// SPDX-License-Identifier: MPL-2.0
pub fn render_svg(svg: &str, w: u32, h: u32) -> anyhow::Result<rosoom_render::sk::Pixmap> {
    let mut options = resvg::usvg::Options {
        font_family: "Carlito".into(),
        ..Default::default()
    };
    #[cfg(not(feature = "bundled-fonts"))]
    options
        .fontdb_mut()
        .load_font_data(include_bytes!("../../../assets/fonts/Alexandria.ttf").to_vec());
    #[cfg(feature = "bundled-fonts")]
    for family in ["Carlito", "Noto Naskh Arabic", "Alexandria"] {
        for bold in [false, true] {
            let face = nosos_text::Font::resolve(family, bold, false)
                .try_face()
                .unwrap();
            options
                .fontdb_mut()
                .load_font_data(face.raw_face().data.to_vec());
        }
    }
    let tree = resvg::usvg::Tree::from_str(svg, &options)?;
    let mut pix = rosoom_render::sk::Pixmap::new(w, h).unwrap();
    resvg::render(
        &tree,
        rosoom_render::sk::Transform::identity(),
        &mut pix.as_mut(),
    );
    Ok(pix)
}
