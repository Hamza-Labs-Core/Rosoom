// SPDX-License-Identifier: MPL-2.0
//! Rendering & export regression tests for `#121` (mathematics in labels across screen, PNG, SVG, and PDF).
#![cfg(feature = "bundled-fonts")]

mod support;

use rosoom_core::{
    Box2, Color, TextBox, Transform,
    edit::{DiagramSession, NodeKind, Port},
    math::layout_math_box,
    picture::{Background, PictureOptions},
    write::portable_svg,
};
use rosoom_render::{
    Glyph, Ink, Line, LocalText, Pen, Surface, draw_page, export_pdf, picture, picture_png,
};
use std::sync::Arc;

#[test]
fn arabic_text_around_inline_formula_preserves_rtl_reading_and_visual_order() {
    let tb = TextBox {
        bounds: Box2::new(20., 20., 420., 120.),
        text: r"البداية \(\frac{x + 1}{y - 1}\) النهاية".into(),
        font: "Alexandria".into(),
        size: 18.,
        math: true,
        ..TextBox::default()
    };

    let layout = layout_math_box(&tb).expect("bidi math layout");
    assert_eq!(layout.lines.len(), 1);
    let mline = &layout.lines[0];
    assert!(
        mline.text_line.rtl,
        "Arabic paragraph around inline formula must stay RTL"
    );
    assert_eq!(mline.equations.len(), 1);
    let eq_x = mline.equations[0].x;
    let eq_right = eq_x + mline.equations[0].equation.width * mline.equations[0].scale;

    // Partition shaped Arabic glyphs into those from before the formula ("البداية")
    // and those from after the formula ("النهاية") in `synth_text`.
    let marker = mline.synth_text.find('\u{200b}').expect("equation slot");
    let before_glyphs: Vec<f32> = mline
        .text_line
        .glyphs
        .iter()
        .filter(|g| {
            g.byte < marker && mline.synth_text[g.byte..].starts_with(|c: char| !c.is_whitespace())
        })
        .map(|g| g.x)
        .collect();
    let after_glyphs: Vec<f32> = mline
        .text_line
        .glyphs
        .iter()
        .filter(|g| {
            g.byte > marker && mline.synth_text[g.byte..].starts_with(|c: char| !c.is_whitespace())
        })
        .map(|g| g.x)
        .collect();

    assert!(!before_glyphs.is_empty() && !after_glyphs.is_empty());
    let min_before_x = before_glyphs.iter().copied().fold(f32::INFINITY, f32::min);
    let max_after_x = after_glyphs
        .iter()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);

    assert!(
        min_before_x >= eq_right - 1.0,
        "First Arabic word ('البداية') must sit to the RIGHT of the inline formula: min_before_x={min_before_x}, eq_right={eq_right}"
    );
    assert!(
        max_after_x <= eq_x + 1.0,
        "Second Arabic word ('النهاية') must sit to the LEFT of the inline formula: max_after_x={max_after_x}, eq_x={eq_x}"
    );

    // Inside the equation itself, numerator glyphs (`x`, `+`, `1`) run strictly left-to-right!
    let eq = &mline.equations[0].equation;
    assert!(eq.glyphs.len() >= 6);
    assert!(
        eq.glyphs[0].x < eq.glyphs[1].x && eq.glyphs[1].x < eq.glyphs[2].x,
        "Formula glyphs inside RTL paragraph must remain LTR: {:?}",
        eq.glyphs.iter().map(|g| g.x).collect::<Vec<_>>()
    );
}

#[test]
fn math_renders_in_png_portable_svg_raster_pdf_and_vector_pdf_surface() {
    let build_diagram = |math_on: bool| {
        let mut s = DiagramSession::new_blank(720., 360.).unwrap();
        s.set_page_math(0, math_on).unwrap();
        let n1 = s
            .add_node(
                0,
                NodeKind::RoundedRect,
                Box2::new(40., 60., 260., 140.),
                r"$$\frac{\alpha + \beta}{\sqrt{x^2 + 1}}$$",
            )
            .unwrap();
        let n2 = s
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(400., 60., 260., 140.),
                r"القيمة `sum_(i=1)^n i^2` موجبة",
            )
            .unwrap();
        s.add_edge(
            0,
            (n1, Port::East),
            (n2, Port::West),
            true,
            r"\(\left(\frac{a}{b}\right)\)",
        )
        .unwrap();
        s
    };

    let math_session = build_diagram(true);
    let raw_session = build_diagram(false);
    let opts = PictureOptions {
        target: Background::White,
    };

    // 1. PNG export & pixel comparison (`math=1` vs `math=0`)
    let png_view = math_session.pages()[0].picture_bounds();
    let png_bytes = picture_png(
        &math_session.pages()[0],
        opts,
        png_view,
        (720, 360),
        &LocalText,
    )
    .expect("picture_png");
    assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

    let pix_math = picture(&math_session.pages()[0], opts, 720, 360, &LocalText).unwrap();
    let pix_raw = picture(&raw_session.pages()[0], opts, 720, 360, &LocalText).unwrap();
    assert_ne!(
        pix_math.data(),
        pix_raw.data(),
        "typeset equation pixels must differ from raw TeX delimiter text"
    );

    // 2. Portable SVG export (`portable_svg`) renders both filled glyphs/bars and stroked radicals/parens
    let page = &math_session.pages()[0];
    let view = page.picture_bounds();
    let svg = portable_svg(page, view, opts, (720, 360), &LocalText, None).expect("portable_svg");
    assert!(
        svg.contains(r#"stroke-linecap="round""#),
        "portable_svg must serialize stroked radical and stretchy delimiter paths"
    );
    assert!(!svg.contains("<script") && !svg.contains("https://"));
    let svg_pix = support::render_svg(&svg, 720, 360).expect("resvg renders portable_svg");
    assert!(
        svg_pix
            .pixels()
            .iter()
            .any(|p| p.red() < 200 || p.green() < 200 || p.blue() < 200),
        "rendered SVG must contain visible dark ink"
    );

    // 3. Raster PDF export (`export_pdf`)
    let pdf_bytes = export_pdf(page, opts, &LocalText).expect("export_pdf");
    assert!(pdf_bytes.starts_with(b"%PDF-"));

    // 4. Vector Print / Save-as-PDF (`draw_page` onto `Surface`)
    #[derive(Default)]
    struct Recorder {
        fills: usize,
        strokes: usize,
        texts: Vec<String>,
    }
    impl Surface for Recorder {
        fn push_transform(&mut self, _: Transform) {}
        fn push_clip(&mut self, _: &rosoom_core::Path, _: bool) {}
        fn push_opacity(&mut self, _: f32) {}
        fn pop(&mut self) {}
        fn fill(&mut self, _: &rosoom_core::Path, _: &Ink, _: bool) {
            self.fills += 1;
        }
        fn stroke(&mut self, _: &rosoom_core::Path, _: &Ink, _: &Pen) {
            self.strokes += 1;
        }
        fn text(
            &mut self,
            text: &str,
            line: &Line,
            _: f32,
            _: f32,
            look: &dyn Fn(&Glyph) -> (Color, f32),
        ) {
            assert!(!line.glyphs.is_empty());
            for g in &line.glyphs {
                assert!(text.is_char_boundary(g.byte));
                let _ = look(g);
            }
            assert!(
                !text.contains('\u{fffc}'),
                "PDF text stream must never leak U+FFFC placeholder char: {text:?}"
            );
            self.texts.push(text.to_owned());
        }
        fn pixels(&mut self, _: &Arc<[u8]>, _: (u32, u32), _: Box2) {}
    }

    let lowered = page.lower().expect("lower math page");
    let mut rec = Recorder::default();
    let drawn = draw_page(&lowered, None, &mut rec, &|| false).expect("draw_page");
    assert!(
        !drawn.partial,
        "vector PDF surface must draw all math completely"
    );
    assert!(rec.fills >= 3 && rec.strokes >= 3);
    assert!(
        rec.texts.iter().any(|t| t.contains('α') && t.contains('β')),
        "vector PDF surface must receive shaped Greek equation text: {:?}",
        rec.texts
    );
}
