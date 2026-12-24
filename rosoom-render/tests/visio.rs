// SPDX-License-Identifier: MPL-2.0
//! Visio outlines, compared with a picture of the same drawing as an SVG. The
//! SVG says its arcs and turns in its own way, and other code reads them.
use rosoom_core::parse;
use rosoom_render::{LocalText, render};

const HEAD: &str = "<Cell N='Width' V='2'/><Cell N='Height' V='1'/><Cell N='LocPinX' V='1'/><Cell N='LocPinY' V='0.5'/><Cell N='FillForegnd' V='#CFFAFE'/><Cell N='LineColor' V='#0E7490'/><Cell N='LineWeight' V='0.03125'/>";

fn row(at: usize, kind: &str, values: &[f64]) -> String {
    let cells: String = ["X", "Y", "A", "B", "C", "D"]
        .iter()
        .zip(values)
        .map(|(name, v)| format!("<Cell N='{name}' V='{v}'/>"))
        .collect();
    format!("<Row T='{kind}' IX='{at}'>{cells}</Row>")
}

#[test]
fn outlines_look_like_the_same_ones_in_an_svg() {
    let shape = |id: usize, pin: (f64, f64), pose: &str, rows: &[(&str, &[f64])]| {
        let rows: String = rows
            .iter()
            .enumerate()
            .map(|(i, (kind, values))| row(i + 1, kind, values))
            .collect();
        format!(
            "<Shape ID='{id}' Type='Shape'><Cell N='PinX' V='{}'/><Cell N='PinY' V='{}'/>{HEAD}{pose}<Section N='Geometry' IX='0'>{rows}</Section></Shape>",
            pin.0, pin.1
        )
    };
    // A box with round ends, a cut ellipse whose axis is turned, a wave, and
    // the first one again: turned and mirrored in a group that is turned.
    let ends: &[(&str, &[f64])] = &[
        ("MoveTo", &[0.5, 0.]),
        ("LineTo", &[1.5, 0.]),
        ("ArcTo", &[1.5, 1., 0.5]),
        ("LineTo", &[0.8, 1.]),
        ("ArcTo", &[0.5, 0., 0.3]),
    ];
    let angle = 30f64.to_radians();
    let (cos, sin) = (angle.cos(), angle.sin());
    // On an ellipse around (1, 0.5) with axes of 0.9 and 0.45 inches.
    let on = |t: f64| {
        let (x, y) = (0.9 * t.cos(), 0.45 * t.sin());
        (1. + x * cos - y * sin, 0.5 + x * sin + y * cos)
    };
    let (a, b, c) = (on(0.3), on(2.), on(4.));
    let cut: &[(&str, &[f64])] = &[
        ("MoveTo", &[a.0, a.1]),
        ("EllipticalArcTo", &[c.0, c.1, b.0, b.1, angle, 2.]),
        ("LineTo", &[a.0, a.1]),
    ];
    let wave: &[(&str, &[f64])] = &[
        ("RelMoveTo", &[0., 0.2]),
        ("RelCubBezTo", &[1., 0.2, 0.35, -0.2, 0.65, 0.6]),
        ("RelLineTo", &[1., 1.]),
        ("RelLineTo", &[0., 1.]),
        ("RelLineTo", &[0., 0.2]),
    ];
    let inner = shape(
        5,
        (1., 1.),
        "<Cell N='FlipX' V='1'/><Cell N='Angle' V='0.5'/>",
        ends,
    );
    let group = format!(
        "<Shape ID='4' Type='Group'><Cell N='PinX' V='6'/><Cell N='PinY' V='4'/><Cell N='Width' V='2'/><Cell N='Height' V='2'/><Cell N='LocPinX' V='1'/><Cell N='LocPinY' V='1'/><Cell N='Angle' V='0.25'/><Shapes>{inner}</Shapes></Shape>"
    );
    let visio = format!(
        "<PageContents><Shapes>{}{}{}{group}</Shapes></PageContents>",
        shape(1, (2., 9.), "", ends),
        shape(2, (6., 9.), "", cut),
        shape(3, (2., 4.), "", wave),
    );

    let look = r##"fill="#CFFAFE" stroke="#0E7490" stroke-width="0.03125""##;
    // The bow of 0.3 inches is on a circle with this radius.
    let chord = 0.3f64.hypot(1.);
    let radius = (chord * chord / 4. + 0.09) / 0.6;
    let ends = format!(
        r#"<path {look} d="M.5 0H1.5A.5 .5 0 0 1 1.5 1H.8A{radius} {radius} 0 0 1 .5 0Z"/>"#
    );
    let cut = format!(
        r#"<path {look} d="M{} {}A.9 .45 30 1 1 {} {}Z"/>"#,
        a.0, a.1, c.0, c.1
    );
    let wave = format!(r#"<path {look} d="M0 .2C.7 -.2 1.3 .6 2 .2V1H0Z"/>"#);
    let turn = |angle: f64| angle.to_degrees();
    // Its coordinates count upward from the bottom, like those of Visio.
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="816" height="1056" viewBox="0 0 816 1056"><g transform="translate(0 1056) scale(96 -96)"><g transform="translate(1 8.5)">{ends}</g><g transform="translate(5 8.5)">{cut}</g><g transform="translate(1 3.5)">{wave}</g><g transform="translate(6 4) rotate({}) translate(-1 -1) translate(1 1) rotate({}) scale(-1 1) translate(-1 -.5)">{ends}</g></g></svg>"#,
        turn(0.25),
        turn(0.5),
    );

    let picture = |source: &str| {
        let doc = parse(source.as_bytes()).unwrap();
        assert!(doc.unshown.is_empty());
        render(&doc.pages[0], 816, 1056, &LocalText).unwrap()
    };
    let (ours, svg) = (picture(&visio), picture(&svg));
    let differs = |(a, b): (&u8, &u8)| a.abs_diff(*b) > 48;
    let off = ours.data().iter().zip(svg.data()).filter(|p| differs(*p));
    let ink = svg.data().iter().filter(|v| **v < 200).count();
    let off = off.count();
    assert!(ink > 5_000, "nothing to compare: {ink}");
    assert!(off < 60, "{off} values differ");
}
