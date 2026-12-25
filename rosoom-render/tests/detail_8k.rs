// SPDX-License-Identifier: MPL-2.0
//! Arrows and pictures at 8K. With ROSOOM_8K_OUT the pictures and crops of
//! them at full size are kept.
#![cfg(feature = "bundled-fonts")]
use rosoom_core::{
    Box2, ConnectorCurve, Stroke,
    arrow::{build_connector_detailed, curve_detail},
    edit::DiagramSession,
    picture::{Background, PictureOptions},
    usvg::tiny_skia_path::PathSegment,
};
use rosoom_render::{LONGEST_SIDE, LocalText, picture_png, picture_region, render_tile, sk};

const HEADS: [&str; 22] = [
    "block",
    "classic",
    "open",
    "oval",
    "diamond",
    "diamondThin",
    "blockThin",
    "classicThin",
    "openThin",
    "box",
    "cross",
    "circle",
    "circlePlus",
    "dash",
    "async",
    "halfCircle",
    "ERone",
    "ERmandOne",
    "ERmany",
    "ERoneToMany",
    "ERzeroToOne",
    "ERzeroToMany",
];
const LOOKS: [&str; 5] = [
    "curved=1;",
    "rounded=1;",
    "curved=1;dashed=1;",
    "rounded=1;strokeWidth=5;",
    "curved=1;strokeWidth=0.75;",
];

/// Every head, on curved, rounded, dashed, thick and thin lines, some of which
/// jump over another line, and a shape with a shadow. 960 by 540.
fn drawing(arabic: bool, dark: bool) -> DiagramSession {
    let ink = if dark { "#C2D7F6" } else { "#1A3A6B" };
    let mut cells = String::new();
    for (i, head) in HEADS.iter().enumerate() {
        let (x, y) = (i % 6 * 160, i / 6 * 135);
        let style = LOOKS[i % LOOKS.len()];
        // Its plus shows only when it is not filled, as in draw.io.
        let filled = u8::from(*head != "circlePlus");
        cells += &format!(
            r#"<mxCell id="x{i}" style="endArrow=none;strokeColor={ink};" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="{}" y="{}" as="sourcePoint"/><mxPoint x="{}" y="{}" as="targetPoint"/></mxGeometry></mxCell><mxCell id="e{i}" style="{style}startArrow={head};endArrow={head};startFill={filled};jumpStyle=arc;strokeColor={ink};" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="{}" y="{}" as="sourcePoint"/><mxPoint x="{}" y="{}" as="targetPoint"/><Array as="points"><mxPoint x="{}" y="{}"/><mxPoint x="{}" y="{}"/></Array></mxGeometry></mxCell>"#,
            x + 80,
            y + 20,
            x + 80,
            y + 120,
            x + 15,
            y + 110,
            x + 145,
            y + 30,
            x + 60,
            y + 110,
            x + 100,
            y + 30,
        );
    }
    // The strips of an 8K picture meet at 136.5, 273 and 409.5. Lines of every
    // look, their heads and a shape lie across each of these borders.
    for i in 0..15 {
        let (x, y) = (i % 5 * 180, 136.5 * (i / 5 + 1) as f32);
        let (style, head) = (LOOKS[i % 5], HEADS[i]);
        for (part, from, to) in [("a", 70, 170), ("b", 10, 45)] {
            // The first crosses the border half way, the other with its head.
            let end = if part == "a" { 9. } else { 3. };
            cells += &format!(
                r#"<mxCell id="b{i}{part}" style="{style}startArrow={head};endArrow={head};strokeColor={ink};" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="{}" y="{}" as="sourcePoint"/><mxPoint x="{}" y="{}" as="targetPoint"/><Array as="points"><mxPoint x="{}" y="{}"/></Array></mxGeometry></mxCell>"#,
                x + from,
                y - 11.,
                x + to,
                y + end,
                x + (from + to) / 2,
                y - 5.,
            );
        }
    }
    for i in 1..4 {
        cells += &format!(
            r#"<mxCell id="c{i}" value="" style="ellipse;fillColor=#FFF2CC;strokeColor=#1A3A6B;" vertex="1" parent="1"><mxGeometry x="910" y="{}" width="40" height="17" as="geometry"/></mxCell>"#,
            136.5 * i as f32 - 8.
        );
    }
    let label = if arabic { "الدفع" } else { "Payment" };
    cells += &format!(
        r#"<mxCell id="s" value="{label}" style="rounded=1;shadow=1;fillColor=#DBEAFE;strokeColor=#1A3A6B;fontColor=#1A3A6B;" vertex="1" parent="1"><mxGeometry x="670" y="430" width="120" height="60" as="geometry"/></mxCell><mxCell id="o" value="" style="ellipse;fillColor=#FFF2CC;strokeColor=#1A3A6B;" vertex="1" parent="1"><mxGeometry x="820" y="430" width="100" height="60" as="geometry"/></mxCell>"#
    );
    let xml = format!(
        r#"<mxGraphModel pageWidth="960" pageHeight="540"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"#
    );
    DiagramSession::from_drawio(xml.as_bytes()).unwrap()
}

const PAGE: Box2 = Box2 {
    x: 0.,
    y: 0.,
    w: 960.,
    h: 540.,
};

fn crop(from: &sk::Pixmap, (x, y, w, h): (u32, u32, u32, u32)) -> sk::Pixmap {
    from.clone_rect(sk::IntRect::from_xywh(x as i32, y as i32, w, h).unwrap())
        .unwrap()
}

/// `picture` on the paper of a dark page, to look at.
fn on_paper(picture: &sk::Pixmap, dark: bool) -> sk::Pixmap {
    let mut out = sk::Pixmap::new(picture.width(), picture.height()).unwrap();
    out.fill(if dark {
        sk::Color::from_rgba8(27, 30, 37, 255)
    } else {
        sk::Color::WHITE
    });
    let same = sk::Transform::identity();
    out.draw_pixmap(0, 0, picture.as_ref(), &Default::default(), same, None);
    out
}

#[test]
fn an_8k_picture_has_no_seams() {
    let keep = std::env::var_os("ROSOOM_8K_OUT").map(std::path::PathBuf::from);
    if let Some(dir) = &keep {
        std::fs::create_dir_all(dir).unwrap();
    }
    // The height of the strips that it is drawn in.
    let strip = 8_388_608 / 7680;
    let borders = || (strip..4320).step_by(strip as usize);
    let mut drawn = Vec::new();
    for (name, arabic, dark) in [("light-en", false, false), ("dark-ar", true, true)] {
        let session = drawing(arabic, dark);
        let page = &session.pages()[0];
        let options = PictureOptions {
            target: if dark {
                Background::Dark
            } else {
                Background::White
            },
        };
        let png = picture_png(page, options, PAGE, (7680, 4320), &LocalText).unwrap();
        let whole = sk::Pixmap::decode_png(&png).unwrap();
        // The pictures are kept first, so that they are there when a check fails.
        let shown = (name, session.clone(), options);
        drawn.push((shown, whole.clone()));
        let Some(dir) = &keep else { continue };
        std::fs::write(dir.join(format!("{name}-8k.png")), &png).unwrap();
        let small = picture_region(page, options, PAGE, 960, 540, &LocalText).unwrap();
        for (i, head) in HEADS.iter().enumerate() {
            let (x, y) = (i as u32 % 6 * 1280, i as u32 / 6 * 1080);
            on_paper(&crop(&whole, (x, y, 1280, 1080)), dark)
                .save_png(dir.join(format!("{name}-{i:02}-{head}.png")))
                .unwrap();
        }
        // The same place of a picture as large as the drawing, enlarged.
        let mut before = sk::Pixmap::new(1280, 1080).unwrap();
        before.draw_pixmap(
            0,
            0,
            crop(&small, (0, 0, 160, 135)).as_ref(),
            &Default::default(),
            sk::Transform::from_scale(8., 8.),
            None,
        );
        on_paper(&before, dark)
            .save_png(dir.join(format!("{name}-00-block-before.png")))
            .unwrap();
        on_paper(&crop(&whole, (5280, 3360, 2400, 960)), dark)
            .save_png(dir.join(format!("{name}-shapes.png")))
            .unwrap();
        for (i, border) in borders().enumerate() {
            on_paper(&crop(&whole, (0, border - 160, 7680, 320)), dark)
                .save_png(dir.join(format!("{name}-border-{}.png", i + 1)))
                .unwrap();
        }
    }

    for ((name, session, options), whole) in drawn {
        assert_eq!((whole.width(), whole.height()), (7680, 4320));
        let page = &session.pages()[0];
        let mut lowered = options.prepare(page);
        lowered.background = None;
        let mut lowered = lowered
            .lower_with_frame_ink(Some(options.frame_ink(page)))
            .unwrap();
        // As the picture has it, on all of the page.
        lowered.background = options.background(page);
        for border in borders() {
            // The rows around a border in one piece have the very same pixels.
            let top = border - 8;
            let there = sk::Transform::from_row(8., 0., 0., 8., 0., -(top as f32));
            let piece = render_tile(&lowered, 7680, 16, there, &LocalText, &|| false, false);
            let png = piece.unwrap().pixmap.encode_png().unwrap();
            let piece = sk::Pixmap::decode_png(&png).unwrap();
            let rows = &whole.pixels()[(top * 7680) as usize..][..16 * 7680];
            let differs = piece.pixels().iter().zip(rows).position(|(a, b)| a != b);
            let place = differs.map(|i| (i % 7680, top as usize + i / 7680));
            assert_eq!(place, None, "{name}: a seam at column and row");
            let ink = |rows: std::ops::Range<usize>| {
                let rows = &piece.pixels()[rows.start * 7680..rows.end * 7680];
                rows.iter().filter(|p| **p != piece.pixels()[0]).count()
            };
            // On both sides of it.
            assert!(ink(0..8) > 500 && ink(8..16) > 500, "{name}: a sample");
        }
    }
}

#[test]
fn a_drawing_that_starts_anywhere_has_no_seams() {
    // 1024 wide, so that a unit is 7.5 pixels, and many starts are half a pixel
    // aside.
    let session = drawing(false, false);
    let page = &session.pages()[0];
    let options = PictureOptions {
        target: Background::White,
    };
    let picture = |x: f32, y: f32| {
        let view = Box2::new(x, y, 1024., 576.);
        let png = picture_png(page, options, view, (7680, 4320), &LocalText).unwrap();
        sk::Pixmap::decode_png(&png).unwrap()
    };
    for start in [1., 2., 3., 4.] {
        // The same drawing 120 pixels higher. Its strips meet at other places,
        // so a seam in one of the two pictures is not in the other.
        let (one, other) = (picture(-start, -start), picture(-start, 16. - start));
        let mut rows = one.pixels()[120 * 7680..].iter().zip(other.pixels());
        let differs = rows.position(|(a, b)| a != b);
        let place = differs.map(|i| (i % 7680, 120 + i / 7680));
        assert_eq!(place, None, "from {start}: a seam at column and row");
    }
}

#[test]
fn a_picture_beyond_the_bound_is_refused() {
    let session = drawing(false, false);
    let page = &session.pages()[0];
    for size in [(LONGEST_SIDE + 1, 100), (100, LONGEST_SIDE + 1), (0, 100)] {
        assert!(picture_png(page, Default::default(), PAGE, size, &LocalText).is_err());
    }
    assert!(
        picture_png(
            page,
            Default::default(),
            PAGE,
            (LONGEST_SIDE, 8),
            &LocalText
        )
        .is_ok()
    );
}

/// The farthest place of the true curve from the drawn one, in pixels.
fn gap(points: [(f32, f32); 3], curve: ConnectorCurve, detail: usize, scale: f32) -> f32 {
    let stroke = Stroke {
        curve,
        ..Default::default()
    };
    let built = build_connector_detailed(&points, &stroke, None, detail).unwrap();
    let mut line = Vec::new();
    for segment in built.shaft_paths[0].segments() {
        if let PathSegment::MoveTo(p) | PathSegment::LineTo(p) = segment {
            line.push((p.x, p.y));
        }
    }
    let line = rosoom_core::edit::Route {
        id: 1,
        points: line,
    };
    let mut most = 0f32;
    for i in 0..=5000 {
        let t = i as f32 / 5000.;
        let u = 1. - t;
        let at = |a: f32, c: f32, b: f32| u * u * a + 2. * u * t * c + t * t * b;
        let [a, c, b] = points;
        most = most.max(line.distance((at(a.0, c.0, b.0), at(a.1, c.1, b.1))));
    }
    most * scale
}

#[test]
fn no_step_of_a_curve_can_be_seen() {
    let wide = [(0., 0.), (1000., 0.), (1000., 800.)];
    for scale in [1., 2., 3., 8., 10., 24.] {
        let off = gap(wide, ConnectorCurve::Curved, curve_detail(scale), scale);
        assert!(off < 0.15, "{off} pixels at {scale}");
    }
    // With the usual number of steps they could.
    assert!(gap(wide, ConnectorCurve::Curved, 1, 24.) > 0.5);
}
