// SPDX-License-Identifier: MPL-2.0
//! Visio outlines, compared with a picture of the same drawing as an SVG. The
//! SVG says its arcs and turns in its own way, and other code reads them.
use rosoom_core::parse;
use rosoom_core::{Box2, Color, Fill, Item, Page, preset};
use rosoom_render::{Glyph, Ink, Line, LocalText, Pen, Surface, draw_page, render, sk};
use std::sync::Arc;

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

const RED: Color = [200, 0, 0, 255];
const SAND: Color = [250, 240, 200, 255];

fn boxed(place: [f32; 4], fill: Fill) -> Item {
    let [x, y, w, h] = place;
    let mut shape = preset("rect", Box2::new(x, y, w, h), &[])
        .unwrap()
        .remove(0);
    shape.fill = Some(fill);
    shape.stroke = None;
    Item::Shape(shape)
}
fn sheet(items: Vec<Item>) -> Page {
    let mut page = Page::new("p", 64., 64.);
    page.items = items;
    page
}
/// Bricks.
const TILE: [u8; 8] = [0x55, 0xEE, 0x55, 0xBB, 0x55, 0xEE, 0x55, 0xBB];
fn hatched() -> Item {
    let fill = Fill::Hatch {
        foreground: RED,
        background: SAND,
        tile: TILE,
    };
    boxed([8., 8., 48., 48.], fill)
}

#[test]
fn a_hatch_shows_its_tile_and_from_far_away_one_color() {
    let page = sheet(vec![hatched()]);
    for scale in [1, 3] {
        let size = 64 * scale;
        let pix = render(&page, size, size, &LocalText).unwrap();
        for y in 8..56 {
            for x in 8..56 {
                let set = TILE[y as usize % 8] & (0x80 >> (x % 8)) != 0;
                let p = pix
                    .pixel(x * scale + scale / 2, y * scale + scale / 2)
                    .unwrap();
                let wanted = if set { RED } else { SAND };
                let seen = [p.red(), p.green(), p.blue(), p.alpha()];
                assert_eq!(seen, wanted, "{x} {y} at {scale}");
            }
        }
    }
    // Too small for lines: every pixel inside is the same.
    let pix = render(&page, 16, 16, &LocalText).unwrap();
    let one = pix.pixel(5, 5).unwrap();
    for (x, y) in [(6, 5), (7, 9), (11, 12)] {
        assert_eq!(pix.pixel(x, y), Some(one));
    }
    assert!(one.green() > 60 && one.green() < 160, "{one:?}");
}

#[test]
fn shadows_do_not_cost_a_page_its_shapes() {
    let black = |alpha: u8| Fill::Solid([0, 0, 0, alpha]);
    // More than there is room for.
    let layers = vec![boxed([0., 0., 64., 64.], black(1)); 30_000];
    let page = sheet(vec![Item::Shadow(layers), hatched()]);
    let seen = rosoom_render::render_surface(
        &page,
        64,
        64,
        sk::Transform::identity(),
        &LocalText,
        &|| false,
        true,
    )
    .unwrap();
    assert!(!seen.partial);
    let p = seen.pixmap.pixel(8, 8).unwrap();
    assert_eq!([p.red(), p.green(), p.blue()], SAND[..3]);

    // One that is there lies behind its shape.
    let page = sheet(vec![
        Item::Shadow(vec![boxed([12., 12., 48., 48.], black(128))]),
        hatched(),
    ]);
    let pix = render(&page, 64, 64, &LocalText).unwrap();
    let p = pix.pixel(12, 12).unwrap();
    assert_eq!(p.alpha(), 255);
    let beside = pix.pixel(58, 58).unwrap();
    let away = pix.pixel(2, 2).unwrap();
    assert!(beside != away, "{beside:?} {away:?}");
}

/// Counts what is drawn on paper.
#[derive(Default)]
struct Paper {
    open: usize,
    fills: Vec<Ink>,
    lines: Vec<(Ink, Pen)>,
    pictures: usize,
}
impl Surface for Paper {
    fn push_transform(&mut self, _: sk::Transform) {
        self.open += 1;
    }
    fn push_clip(&mut self, _: &sk::Path, _: bool) {
        self.open += 1;
    }
    fn push_opacity(&mut self, _: f32) {
        self.open += 1;
    }
    fn pop(&mut self) {
        self.open -= 1;
    }
    fn fill(&mut self, _: &sk::Path, ink: &Ink, _: bool) {
        self.fills.push(ink.clone());
    }
    fn stroke(&mut self, _: &sk::Path, ink: &Ink, pen: &Pen) {
        self.lines.push((ink.clone(), pen.clone()));
    }
    fn text(&mut self, _: &str, _: &Line, _: f32, _: f32, _: &dyn Fn(&Glyph) -> (Color, f32)) {}
    fn pixels(&mut self, _: &Arc<[u8]>, _: (u32, u32), _: Box2) {
        self.pictures += 1;
    }
}

#[test]
fn a_hatch_and_a_shadow_are_lines_and_shapes_on_paper() {
    let draw = |items: Vec<Item>| {
        let mut paper = Paper::default();
        assert!(!draw_page(&sheet(items), None, &mut paper, &|| false).unwrap());
        assert_eq!((paper.open, paper.pictures), (0, 0));
        paper
    };
    // Falling lines are one shape over the background.
    let falling = Fill::Hatch {
        foreground: RED,
        background: SAND,
        tile: rosoom_core::hatch::FALLING,
    };
    let paper = draw(vec![boxed([8., 8., 48., 48.], falling)]);
    assert_eq!(paper.fills, [Ink::Solid(SAND), Ink::Solid(RED)]);
    assert!(paper.lines.is_empty());
    // Each row of a wall is a dashed line.
    let paper = draw(vec![hatched()]);
    assert_eq!(paper.fills, [Ink::Solid(SAND)]);
    assert_eq!(paper.lines.len(), 8);
    for (ink, pen) in &paper.lines {
        assert_eq!(*ink, Ink::Solid(RED));
        assert!(pen.width == 1. && pen.dash.iter().sum::<f32>() == 8.);
    }

    let gray = [0, 0, 0, 60];
    let shadow = Item::Shadow(vec![boxed([12., 12., 48., 48.], Fill::Solid(gray))]);
    let paper = draw(vec![shadow, boxed([8., 8., 48., 48.], Fill::Solid(SAND))]);
    assert_eq!(paper.fills, [Ink::Solid(gray), Ink::Solid(SAND)]);
}
