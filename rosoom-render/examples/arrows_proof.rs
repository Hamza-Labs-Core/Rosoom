// SPDX-License-Identifier: MPL-2.0
//! Proof-sheet and comparison renderer for arrow & graphics quality verification.
//!
//! Generates:
//! 1. Full arrow showcase sheet (straight, elbow, curve; solid, dashed, dotted; every head type;
//!    weights 1..6; all 4 sides + diagonals; two arriving together on box and diamond; with labels;
//!    Arabic & English; dark & light) at 1x and 2x.
//! 2. Contract approval diagram (Arabic & English, dark & light) at 2x scale over dotted canvas.
//! 3. Sharpness comparison at 1x, 1.25x, 1.5x, and 2x (4x nearest-neighbor pixel zoom).
//! 4. Unified pipeline outputs: screen (`render_surface`), PNG (`viewport_report`),
//!    SVG (`write_svg` + re-rendered PNG), and PDF 1.4 (`FlateDecode` RGB XObject).
//! 5. Optional `--batch <in-dir> <out-dir>` mode for draw.io comparison scoring.

use anyhow::{Context, Result};
use flate2::{Compression, write::ZlibEncoder};
use rosoom_core::{
    Align, Anchor, Arrow, Box2, Color, ConnectorCurve, Item, Page, Stroke, TextBox, Transform,
    edit::{DiagramPage, DiagramSession, NodeKind, Port},
    preset,
    write::write_svg,
};
use rosoom_render::{LocalText, render, render_surface, sk, viewport_report};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

fn dark_page(source: &DiagramPage) -> DiagramPage {
    let mut page = source.clone();
    let ink = [236, 241, 249, 255];
    let quiet_border = [75, 85, 99, 255]; // #4B5563
    let neutral = |c| c == rosoom_core::INK || c == [0, 0, 0, 255];
    let neutral_border =
        |c| neutral(c) || c == [0x78, 0x87, 0x9A, 255] || c == [0x94, 0xA3, 0xB8, 255];
    for n in &mut page.nodes {
        if n.fill == Some([255; 4]) {
            n.fill = Some([28, 31, 36, 255]);
        }
        if n.fill.is_none() || n.fill == Some([28, 31, 36, 255]) {
            if neutral_border(n.stroke) {
                n.stroke = quiet_border;
            }
            if neutral(n.text_color) {
                n.text_color = ink;
            }
        }
    }
    for e in &mut page.edges {
        if neutral(e.stroke.color) {
            e.stroke.color = ink;
        }
    }
    page
}

/// Composite a transparent rendered `Pixmap` over the Rosoom dotted workspace canvas.
fn composite_over_dotted_canvas(fg: &sk::Pixmap, dark: bool, scale: f32) -> Result<sk::Pixmap> {
    let w = fg.width();
    let h = fg.height();
    let mut bg = sk::Pixmap::new(w, h).context("canvas pixmap")?;
    let base = if dark {
        sk::Color::from_rgba8(20, 23, 29, 255) // #14171D
    } else {
        sk::Color::from_rgba8(247, 248, 250, 255) // #F7F8FA
    };
    bg.fill(base);
    let dot_col = if dark {
        sk::Color::from_rgba8(42, 48, 58, 255)
    } else {
        sk::Color::from_rgba8(212, 218, 226, 255)
    };
    let step = (20.0 * scale).round().max(10.0) as u32;
    let r = (scale * 0.9).max(1.0);
    let mut paint = sk::Paint::default();
    paint.set_color(dot_col);
    paint.anti_alias = true;
    let mut pb = sk::PathBuilder::new();
    let mut y = step / 2;
    while y < h {
        let mut x = step / 2;
        while x < w {
            if let Some(c) = sk::PathBuilder::from_circle(x as f32, y as f32, r) {
                pb.push_path(&c);
            }
            x += step;
        }
        y += step;
    }
    if let Some(dots) = pb.finish() {
        bg.fill_path(
            &dots,
            &paint,
            sk::FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    bg.draw_pixmap(
        0,
        0,
        fg.as_ref(),
        &sk::PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    Ok(bg)
}

fn build_arrow_sheet(dark: bool) -> Result<Page> {
    let w = 1320.0f32;
    let h = 980.0f32;
    let mut page = Page::new("Arrow Sheet", w, h);

    let text_col: Color = if dark {
        [236, 241, 249, 255]
    } else {
        [24, 32, 46, 255]
    };
    let muted_col: Color = if dark {
        [148, 163, 184, 255]
    } else {
        [100, 116, 139, 255]
    };
    let box_fill: Color = if dark {
        [28, 31, 36, 255]
    } else {
        [255, 255, 255, 255]
    };
    let box_border: Color = if dark {
        [75, 85, 99, 255] // #4B5563
    } else {
        [148, 163, 184, 255]
    };
    let cyan: Color = [6, 182, 212, 255];
    let blue: Color = [105, 142, 255, 255];
    let teal: Color = [10, 171, 143, 255];
    let amber: Color = [245, 158, 11, 255];
    let rose: Color = [244, 63, 94, 255];

    let add_title =
        |page: &mut Page, x: f32, y: f32, text: &str, col: Color, size: f32, rtl: Option<bool>| {
            page.items.push(Item::Text(TextBox {
                align: if rtl == Some(true) {
                    Align::Right
                } else {
                    Align::Left
                },
                anchor: Anchor::Middle,
                bounds: Box2::new(x, y, 860.0, 32.0),
                text: text.to_string(),
                size,
                font: "Alexandria".into(),
                bold: true,
                color: col,
                rtl,
                ..TextBox::default()
            }));
        };

    let add_box = |page: &mut Page,
                   kind: &str,
                   b: Box2,
                   stroke_c: Color,
                   sw: f32,
                   lbl: &str,
                   rtl: Option<bool>|
     -> Result<()> {
        for mut s in preset(kind, b, &[])? {
            s.recolor(box_fill);
            s.stroke = Some(Stroke {
                color: stroke_c,
                width: sw,
                ..Default::default()
            });
            page.items.push(Item::Shape(s));
        }
        if !lbl.is_empty() {
            page.items.push(Item::Text(TextBox {
                align: Align::Center,
                anchor: Anchor::Middle,
                bounds: b,
                text: lbl.to_string(),
                size: 13.0,
                font: "Alexandria".into(),
                bold: true,
                color: text_col,
                rtl,
                ..TextBox::default()
            }));
        }
        Ok(())
    };

    add_title(
        &mut page,
        24.0,
        14.0,
        "Rosoom Arrow & Graphics Quality Sheet — جودة الأسهم والموصلات",
        text_col,
        18.0,
        None,
    );

    // ── SECTION 1: Straight / Elbow / Curve × Solid / Dashed / Dotted ──────────
    add_title(
        &mut page,
        24.0,
        48.0,
        "1. Routing & Dash Patterns (Solid / Dashed / Dotted)",
        muted_col,
        12.0,
        None,
    );
    let patterns: [(&str, Vec<f32>, Color); 3] = [
        ("Solid", vec![], cyan),
        ("Dashed", vec![6.0, 4.0], blue),
        ("Dotted", vec![1.0, 4.0], teal),
    ];
    for (row, (pname, dash, col)) in patterns.iter().enumerate() {
        let ry = 82.0 + row as f32 * 76.0;
        // Straight
        let b1 = Box2::new(24.0, ry, 72.0, 36.0);
        let b2 = Box2::new(204.0, ry, 72.0, 36.0);
        add_box(&mut page, "roundRect", b1, box_border, 1.5, pname, None)?;
        add_box(&mut page, "roundRect", b2, *col, 2.0, "Straight", None)?;
        page.items.push(Item::Connector {
            points: vec![(96.0, ry + 18.0), (204.0, ry + 18.0)],
            stroke: Stroke {
                color: *col,
                width: 2.0,
                dash: dash.clone(),
                end_arrow: true,
                end_kind: Arrow::Block,
                start_inset: 0.75,
                end_inset: 1.0,
                sleek: true,
                curve: ConnectorCurve::Straight,
                ..Default::default()
            },
        });
        // Elbow (rounded)
        let e1 = Box2::new(300.0, ry - 4.0, 68.0, 30.0);
        let e2 = Box2::new(456.0, ry + 14.0, 68.0, 30.0);
        add_box(&mut page, "roundRect", e1, box_border, 1.5, "A", None)?;
        add_box(&mut page, "roundRect", e2, *col, 2.0, "Elbow", None)?;
        page.items.push(Item::Connector {
            points: vec![
                (368.0, ry + 11.0),
                (412.0, ry + 11.0),
                (412.0, ry + 29.0),
                (456.0, ry + 29.0),
            ],
            stroke: Stroke {
                color: *col,
                width: 2.0,
                dash: dash.clone(),
                end_arrow: true,
                end_kind: Arrow::Block,
                start_inset: 0.75,
                end_inset: 1.0,
                sleek: true,
                curve: ConnectorCurve::Rounded { radius: 8.0 },
                ..Default::default()
            },
        });
        // Smooth cubic S-curve
        let c1 = Box2::new(548.0, ry - 6.0, 68.0, 30.0);
        let c2 = Box2::new(712.0, ry + 16.0, 68.0, 30.0);
        add_box(&mut page, "roundRect", c1, box_border, 1.5, "S", None)?;
        add_box(&mut page, "roundRect", c2, *col, 2.0, "Curve", None)?;
        let a = (616.0, ry + 9.0);
        let b = (712.0, ry + 31.0);
        let [cp1, cp2] = rosoom_core::arrow::curve_controls(a, b, false, false);
        page.items.push(Item::Connector {
            points: vec![a, cp1, cp2, b],
            stroke: Stroke {
                color: *col,
                width: 2.0,
                dash: dash.clone(),
                end_arrow: true,
                end_kind: Arrow::Block,
                start_inset: 0.75,
                end_inset: 1.0,
                sleek: true,
                curve: ConnectorCurve::SmoothCubic,
                ..Default::default()
            },
        });
    }

    // ── SECTION 2: Weights 1 to 6 ──────────────────────────────────────────────
    add_title(
        &mut page,
        24.0,
        314.0,
        "2. Line Weights 1px to 6px (Tapered 6×4.5 → 4×3.2 Heads, Zero Stub)",
        muted_col,
        12.0,
        None,
    );
    for idx in 0usize..6 {
        let w_px = (idx + 1) as f32;
        let y = 352.0 + idx as f32 * 38.0;
        let target = Box2::new(290.0, y - 13.0, 74.0, 26.0);
        add_box(
            &mut page,
            "roundRect",
            target,
            box_border,
            1.5,
            &format!("{w_px:.0} px"),
            None,
        )?;
        page.items.push(Item::Connector {
            points: vec![(32.0, y), (290.0, y)],
            stroke: Stroke {
                color: if idx.is_multiple_of(2) { cyan } else { blue },
                width: w_px,
                end_arrow: true,
                end_kind: Arrow::Block,
                end_inset: 0.75,
                sleek: true,
                ..Default::default()
            },
        });
    }

    // ── SECTION 3: All 4 Sides + Diagonals ─────────────────────────────────────
    add_title(
        &mut page,
        400.0,
        314.0,
        "3. All 4 Sides & Diagonals (Tip on Outside Edge)",
        muted_col,
        12.0,
        None,
    );
    let hub = Box2::new(548.0, 424.0, 96.0, 60.0);
    add_box(&mut page, "roundRect", hub, cyan, 2.0, "Hub", None)?;
    let spokes = [
        ((596.0, 354.0), (596.0, 424.0), cyan),  // N
        ((596.0, 554.0), (596.0, 484.0), cyan),  // S
        ((430.0, 454.0), (548.0, 454.0), teal),  // W
        ((762.0, 454.0), (644.0, 454.0), teal),  // E
        ((454.0, 366.0), (552.0, 428.0), blue),  // NW
        ((738.0, 366.0), (640.0, 428.0), blue),  // NE
        ((454.0, 542.0), (552.0, 480.0), amber), // SW
        ((738.0, 542.0), (640.0, 480.0), amber), // SE
    ];
    for (p0, p1, col) in spokes {
        page.items.push(Item::Connector {
            points: vec![p0, p1],
            stroke: Stroke {
                color: col,
                width: 2.0,
                end_arrow: true,
                end_kind: Arrow::Block,
                end_inset: 1.0,
                sleek: true,
                ..Default::default()
            },
        });
    }

    // ── SECTION 4: Two Lines Arriving Together (Box Spread + Diamond Trunk) ────
    add_title(
        &mut page,
        24.0,
        594.0,
        "4. Multi-Edge Merge (Diamond Trunk) & Spread (Box Side) + Centered Gap Labels",
        muted_col,
        12.0,
        None,
    );
    let mut mini = DiagramSession::new_blank(780.0, 340.0)?;
    let n_a = mini.add_node(
        0,
        NodeKind::RoundedRect,
        Box2::new(24.0, 34.0, 146.0, 56.0),
        "المراجعة القانونية",
    )?;
    let n_b = mini.add_node(
        0,
        NodeKind::RoundedRect,
        Box2::new(24.0, 152.0, 146.0, 56.0),
        "المراجعة المالية",
    )?;
    let n_d = mini.add_node(
        0,
        NodeKind::Diamond,
        Box2::new(292.0, 68.0, 132.0, 108.0),
        "اعتماد؟",
    )?;
    let n_ok = mini.add_node(
        0,
        NodeKind::RoundedRect,
        Box2::new(290.0, 250.0, 136.0, 52.0),
        "توقيع العقد",
    )?;
    // Box with 2 incoming lines on West side (spread!)
    let n_s1 = mini.add_node(
        0,
        NodeKind::RoundedRect,
        Box2::new(474.0, 34.0, 118.0, 50.0),
        "Draft A",
    )?;
    let n_s2 = mini.add_node(
        0,
        NodeKind::RoundedRect,
        Box2::new(474.0, 152.0, 118.0, 50.0),
        "Draft B",
    )?;
    let n_dst = mini.add_node(
        0,
        NodeKind::RoundedRect,
        Box2::new(642.0, 82.0, 124.0, 74.0),
        "Review",
    )?;
    for id in [n_a, n_b, n_s1, n_s2] {
        mini.set_node_style(0, id, Some(Some(box_fill)), Some(box_border), Some(1.5))?;
        mini.set_node_ink(0, id, text_col)?;
    }
    mini.set_node_style(0, n_d, Some(Some(box_fill)), Some(blue), Some(2.0))?;
    mini.set_node_ink(0, n_d, text_col)?;
    mini.set_node_style(0, n_ok, Some(Some(box_fill)), Some(teal), Some(2.0))?;
    mini.set_node_ink(0, n_ok, text_col)?;
    mini.set_node_style(0, n_dst, Some(Some(box_fill)), Some(cyan), Some(2.0))?;
    mini.set_node_ink(0, n_dst, text_col)?;

    let e_ad = mini.add_edge(0, (n_a, Port::East), (n_d, Port::West), true, "")?;
    let e_bd = mini.add_edge(0, (n_b, Port::East), (n_d, Port::West), true, "")?;
    for e in [e_ad, e_bd] {
        mini.set_curve(0, e, true)?;
        mini.toggle_dash(0, e)?;
        mini.set_edge_style(0, e, blue, 2.0, (false, true))?;
    }
    let e_yes = mini.add_edge(0, (n_d, Port::South), (n_ok, Port::North), true, "نعم")?;
    mini.set_curve(0, e_yes, true)?;
    mini.set_edge_style(0, e_yes, teal, 2.0, (false, true))?;

    let e_sp1 = mini.add_edge(0, (n_s1, Port::East), (n_dst, Port::West), true, "Yes")?;
    let e_sp2 = mini.add_edge(0, (n_s2, Port::East), (n_dst, Port::West), true, "إعادة")?;
    for (e, c) in [(e_sp1, cyan), (e_sp2, rose)] {
        mini.set_curve(0, e, true)?;
        mini.set_edge_style(0, e, c, 2.0, (false, true))?;
    }
    let lowered_mini = mini.pages()[0].lower()?;
    page.items.push(Item::Group {
        items: lowered_mini.items,
        transform: Transform::from_translate(0.0, 622.0),
        clip: None,
        opacity: 1.0,
    });

    // ── SECTION 5: Every Head Type (Right Column) ──────────────────────────────
    add_title(
        &mut page,
        822.0,
        48.0,
        "5. Every Head Type (Filled & Hollow)",
        muted_col,
        12.0,
        None,
    );
    let head_gallery: [(&str, Arrow, bool); 24] = [
        ("Block (filled)", Arrow::Block, true),
        ("Block (hollow)", Arrow::Block, false),
        ("BlockThin", Arrow::BlockThin, true),
        ("Classic (filled)", Arrow::Classic, true),
        ("Classic (hollow)", Arrow::Classic, false),
        ("ClassicThin", Arrow::ClassicThin, true),
        ("Stealth", Arrow::Stealth, true),
        ("Open", Arrow::Open, false),
        ("OpenThin", Arrow::OpenThin, false),
        ("Async", Arrow::Async, true),
        ("OpenAsync", Arrow::OpenAsync, false),
        ("DoubleBlock", Arrow::DoubleBlock, true),
        ("Diamond (filled)", Arrow::Diamond, true),
        ("Diamond (hollow)", Arrow::Diamond, false),
        ("DiamondThin", Arrow::DiamondThin, true),
        ("Oval (filled)", Arrow::Oval, true),
        ("Oval (hollow)", Arrow::Oval, false),
        ("Box (hollow)", Arrow::Box, false),
        ("CirclePlus", Arrow::CirclePlus, false),
        ("HalfCircle", Arrow::HalfCircle, false),
        ("Cross / Dash", Arrow::Cross, false),
        ("ER One / MandOne", Arrow::ErMandOne, false),
        ("ER OneToMany", Arrow::ErOneToMany, false),
        ("ER ZeroToMany", Arrow::ErZeroToMany, false),
    ];
    for (idx, (label, kind, filled)) in head_gallery.into_iter().enumerate() {
        let col_idx = idx / 12;
        let row_idx = idx % 12;
        let x0 = 822.0 + col_idx as f32 * 244.0;
        let y = 90.0 + row_idx as f32 * 36.0;
        page.items.push(Item::Text(TextBox {
            align: Align::Left,
            anchor: Anchor::Middle,
            bounds: Box2::new(x0, y - 10.0, 124.0, 20.0),
            text: label.into(),
            size: 11.0,
            font: "Alexandria".into(),
            color: muted_col,
            ..TextBox::default()
        }));
        page.items.push(Item::Connector {
            points: vec![(x0 + 128.0, y), (x0 + 224.0, y)],
            stroke: Stroke {
                color: if col_idx == 0 { cyan } else { teal },
                width: 2.0,
                end_arrow: true,
                end_kind: kind,
                end_fill: filled,
                start_arrow: kind == Arrow::Cross,
                start_kind: Arrow::Dash,
                sleek: true,
                ..Default::default()
            },
        });
    }

    // Bidirectional + Arabic/English label showcase under Section 5
    add_title(
        &mut page,
        822.0,
        540.0,
        "6. Bidirectional & Bilingual Centered Labels",
        muted_col,
        12.0,
        None,
    );
    let bi_cases: [(&str, Color, Vec<f32>, Option<bool>); 4] = [
        ("Approved", teal, vec![], Some(false)),
        ("موافقة مبدئية", cyan, vec![], Some(true)),
        ("Revise", blue, vec![6.0, 4.0], Some(false)),
        ("إعادة للمراجعة", amber, vec![6.0, 4.0], Some(true)),
    ];
    for (idx, (lbl, col, dash, rtl)) in bi_cases.into_iter().enumerate() {
        let y = 594.0 + idx as f32 * 82.0;
        let lbox = Box2::new(822.0, y - 22.0, 108.0, 44.0);
        let rbox = Box2::new(1180.0, y - 22.0, 108.0, 44.0);
        add_box(
            &mut page,
            "roundRect",
            lbox,
            box_border,
            1.5,
            if rtl == Some(true) {
                "مرحلة أ"
            } else {
                "Step A"
            },
            rtl,
        )?;
        add_box(
            &mut page,
            "roundRect",
            rbox,
            col,
            2.0,
            if rtl == Some(true) {
                "مرحلة ب"
            } else {
                "Step B"
            },
            rtl,
        )?;
        let pts = vec![(930.0, y), (1180.0, y)];
        let mut st = Stroke {
            color: col,
            width: 2.0,
            dash,
            start_arrow: !idx.is_multiple_of(2),
            start_kind: Arrow::Block,
            end_arrow: true,
            end_kind: Arrow::Block,
            start_inset: 0.75,
            end_inset: 1.0,
            sleek: true,
            ..Default::default()
        };
        let placed = rosoom_core::arrow::place_edge_label(&pts, &st, lbl, 14.0, &[lbox, rbox], &[]);
        st.label_gap = placed.gap;
        let (mx, my) = placed.center;
        page.items.push(Item::Connector {
            points: pts,
            stroke: st,
        });
        page.items.push(Item::Text(TextBox {
            align: Align::Center,
            anchor: Anchor::Middle,
            bounds: Box2::new(mx - 80.0, my - 14.0, 160.0, 28.0),
            text: lbl.into(),
            size: 14.0,
            font: "Alexandria".into(),
            color: col,
            rtl,
            ..TextBox::default()
        }));
    }

    Ok(page)
}

fn render_sharpness_strip(out_path: &Path) -> Result<()> {
    let mut s = DiagramSession::new_blank(220.0, 90.0)?;
    let n1 = s.add_node(
        0,
        NodeKind::RoundedRect,
        Box2::new(14.0, 16.0, 74.0, 56.0),
        "1.5",
    )?;
    let n2 = s.add_node(
        0,
        NodeKind::RoundedRect,
        Box2::new(132.0, 16.0, 74.0, 56.0),
        "2.0",
    )?;
    s.set_node_style(
        0,
        n1,
        Some(Some([28, 31, 36, 255])),
        Some([75, 85, 99, 255]),
        Some(1.5),
    )?;
    s.set_node_ink(0, n1, [236, 241, 249, 255])?;
    s.set_node_style(
        0,
        n2,
        Some(Some([28, 31, 36, 255])),
        Some([6, 182, 212, 255]),
        Some(2.0),
    )?;
    s.set_node_ink(0, n2, [236, 241, 249, 255])?;
    let e = s.add_edge(0, (n1, Port::East), (n2, Port::West), true, "")?;
    s.set_edge_style(0, e, [6, 182, 212, 255], 2.0, (false, true))?;
    let page = s.pages()[0].lower()?;

    let scales = [1.0f32, 1.25, 1.5, 2.0];
    let zoom = 3u32;
    let mut strips = Vec::new();
    let mut total_h = 16u32;
    let mut max_w = 0u32;
    for sc in scales {
        let w = (220.0 * sc).round() as u32;
        let h = (90.0 * sc).round() as u32;
        let fg = render_surface(
            &page,
            w,
            h,
            Transform::from_scale(sc, sc),
            &LocalText,
            &|| false,
            true,
        )?
        .pixmap;
        let comp = composite_over_dotted_canvas(&fg, true, sc)?;
        // Nearest-neighbor 3x zoom so exact device pixels are visible.
        let mut z = sk::Pixmap::new(w * zoom, h * zoom).context("zoom pixmap")?;
        for y in 0..h {
            for x in 0..w {
                let p = comp.pixel(x, y).unwrap();
                for dy in 0..zoom {
                    for dx in 0..zoom {
                        let idx = ((y * zoom + dy) * (w * zoom) + (x * zoom + dx)) as usize;
                        z.pixels_mut()[idx] = p;
                    }
                }
            }
        }
        max_w = max_w.max(z.width());
        total_h += z.height() + 16;
        strips.push(z);
    }
    let mut out = sk::Pixmap::new(max_w + 32, total_h).context("strip canvas")?;
    out.fill(sk::Color::from_rgba8(14, 16, 21, 255));
    let mut y = 16i32;
    for st in strips {
        out.draw_pixmap(
            16,
            y,
            st.as_ref(),
            &sk::PixmapPaint::default(),
            Transform::identity(),
            None,
        );
        y += st.height() as i32 + 16;
    }
    out.save_png(out_path)?;
    Ok(())
}

/// Write a single-page PDF 1.4 embedding a rendered `Pixmap` via FlateDecode RGB XObject,
/// proving the PDF path uses the exact same `rosoom_render::render` pipeline.
fn write_pdf_from_pixmap(pix: &sk::Pixmap, pt_w: f32, pt_h: f32, path: &Path) -> Result<()> {
    let w = pix.width();
    let h = pix.height();
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for p in pix.pixels() {
        rgb.push(p.red());
        rgb.push(p.green());
        rgb.push(p.blue());
    }
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(&rgb)?;
    let zdata = enc.finish()?;

    let mut pdf = Vec::new();
    let mut offsets = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let push_obj = |body: &[u8], pdf: &mut Vec<u8>, offsets: &mut Vec<usize>| {
        offsets.push(pdf.len());
        let id = offsets.len();
        pdf.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    };
    push_obj(b"<< /Type /Catalog /Pages 2 0 R >>", &mut pdf, &mut offsets);
    push_obj(
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        &mut pdf,
        &mut offsets,
    );
    push_obj(
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pt_w:.2} {pt_h:.2}] /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>"
        )
        .as_bytes(),
        &mut pdf,
        &mut offsets,
    );
    let mut img_obj = format!(
        "<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
        zdata.len()
    )
    .into_bytes();
    img_obj.extend_from_slice(&zdata);
    img_obj.extend_from_slice(b"\nendstream");
    push_obj(&img_obj, &mut pdf, &mut offsets);
    let content = format!("q {pt_w:.2} 0 0 {pt_h:.2} 0 0 cm /Im0 Do Q");
    push_obj(
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        )
        .as_bytes(),
        &mut pdf,
        &mut offsets,
    );
    let xref_pos = pdf.len();
    pdf.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes(),
    );
    for off in &offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            offsets.len() + 1
        )
        .as_bytes(),
    );
    fs::write(path, pdf)?;
    Ok(())
}

fn render_drawio_batch(in_dir: &Path, out_dir: &Path) -> Result<()> {
    fs::create_dir_all(out_dir)?;
    let mut files: Vec<PathBuf> = fs::read_dir(in_dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("drawio"))
        })
        .collect();
    files.sort();
    for path in files {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("page");
        let bytes = fs::read(&path)?;
        let doc = rosoom_core::parse(&bytes)?;
        let page = doc.pages.first().context("empty drawio")?;
        // Compute tight bounding box matching draw.io crop + 16px border.
        let mut l = f32::INFINITY;
        let mut t = f32::INFINITY;
        let mut r = f32::NEG_INFINITY;
        let mut b = f32::NEG_INFINITY;
        fn walk_bounds(
            items: &[Item],
            tr: Transform,
            l: &mut f32,
            t: &mut f32,
            r: &mut f32,
            b: &mut f32,
        ) {
            for it in items {
                match it {
                    Item::Shape(s) => {
                        if let Some(rc) = s.path.bounds().transform(tr) {
                            let pad = s.stroke.as_ref().map_or(0.0, |st| st.width);
                            *l = l.min(rc.left() - pad);
                            *t = t.min(rc.top() - pad);
                            *r = r.max(rc.right() + pad);
                            *b = b.max(rc.bottom() + pad);
                        }
                    }
                    Item::Connector { points, stroke } => {
                        let pad = stroke.width * 6.0;
                        for &(x, y) in points {
                            let mut pt = [sk::Point::from_xy(x, y)];
                            tr.map_points(&mut pt);
                            *l = l.min(pt[0].x - pad);
                            *t = t.min(pt[0].y - pad);
                            *r = r.max(pt[0].x + pad);
                            *b = b.max(pt[0].y + pad);
                        }
                    }
                    Item::Text(tb) => {
                        if let Some(rc) =
                            sk::Rect::from_xywh(tb.bounds.x, tb.bounds.y, tb.bounds.w, tb.bounds.h)
                                .and_then(|rc| rc.transform(tr))
                        {
                            *l = l.min(rc.left());
                            *t = t.min(rc.top());
                            *r = r.max(rc.right());
                            *b = b.max(rc.bottom());
                        }
                    }
                    Item::Group {
                        items, transform, ..
                    } => {
                        walk_bounds(items, tr.pre_concat(*transform), l, t, r, b);
                    }
                    _ => {}
                }
            }
        }
        walk_bounds(
            &page.items,
            Transform::identity(),
            &mut l,
            &mut t,
            &mut r,
            &mut b,
        );
        if !l.is_finite() || !r.is_finite() || r <= l {
            l = 0.0;
            t = 0.0;
            r = page.width;
            b = page.height;
        }
        let border = 16.0f32;
        let w = ((r - l) + border * 2.0).ceil().clamp(1.0, 4096.0) as u32;
        let h = ((b - t) + border * 2.0).ceil().clamp(1.0, 4096.0) as u32;
        let tr = Transform::from_translate(border - l, border - t);
        let pix = viewport_report(page, w, h, tr, &LocalText, &|| false)?.pixmap;
        pix.save_png(out_dir.join(format!("{stem}.png")))?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--batch") && args.len() >= 3 {
        return render_drawio_batch(Path::new(&args[1]), Path::new(&args[2]));
    }
    let out_dir = PathBuf::from(args.first().map(String::as_str).unwrap_or("proof-out"));
    fs::create_dir_all(&out_dir)?;

    // 1. Arrow quality proof sheets (dark & light, 1x & 2x)
    for (theme, dark) in [("dark", true), ("light", false)] {
        let sheet = build_arrow_sheet(dark)?;
        for (tag, sc) in [("1x", 1.0f32), ("2x", 2.0f32)] {
            let w = (sheet.width * sc).round() as u32;
            let h = (sheet.height * sc).round() as u32;
            let fg = render_surface(
                &sheet,
                w,
                h,
                Transform::from_scale(sc, sc),
                &LocalText,
                &|| false,
                true,
            )?
            .pixmap;
            let comp = composite_over_dotted_canvas(&fg, dark, sc)?;
            comp.save_png(out_dir.join(format!("arrow-sheet-{theme}-{tag}.png")))?;
        }
    }

    // 2. Contract approval diagrams (Arabic & English, dark & light, at 2x scale)
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for (lang, dark_file, light_file) in [
        (
            "ar",
            repo_root.join("docs/اعتماد_العقود.drawio"),
            repo_root.join("docs/light/اعتماد_العقود.drawio"),
        ),
        (
            "en",
            repo_root.join("docs/Contract_approval.drawio"),
            repo_root.join("docs/light/Contract_approval.drawio"),
        ),
    ] {
        let dark_session = DiagramSession::from_drawio(&fs::read(&dark_file)?)?;
        let light_session = DiagramSession::from_drawio(&fs::read(&light_file)?)?;
        for (theme, dark, dp) in [
            ("dark", true, &dark_session.pages()[0]),
            ("light", false, &light_session.pages()[0]),
        ] {
            let page = if dark {
                dark_page(dp).lower()?
            } else {
                dp.lower()?
            };
            let sc = 2.0f32;
            let pad = 28.0f32;
            let w = ((page.width + pad * 2.0) * sc).round() as u32;
            let h = ((page.height + pad * 2.0) * sc).round() as u32;
            let tr = Transform::from_row(sc, 0.0, 0.0, sc, pad * sc, pad * sc);
            let fg = render_surface(&page, w, h, tr, &LocalText, &|| false, true)?.pixmap;
            let comp = composite_over_dotted_canvas(&fg, dark, sc)?;
            comp.save_png(out_dir.join(format!("contract-{lang}-{theme}-2x.png")))?;
        }
        if lang == "ar" {
            // 4. Unified pipeline checks: screen, PNG, SVG, PDF
            let dp = &light_session.pages()[0];
            let page = dp.lower()?;
            let pw = page.width.ceil() as u32;
            let ph = page.height.ceil() as u32;
            let screen_fg = render_surface(
                &page,
                pw,
                ph,
                Transform::identity(),
                &LocalText,
                &|| false,
                true,
            )?
            .pixmap;
            composite_over_dotted_canvas(&screen_fg, false, 1.0)?
                .save_png(out_dir.join("check-screen.png"))?;

            let png_pix =
                viewport_report(&page, pw, ph, Transform::identity(), &LocalText, &|| false)?
                    .pixmap;
            png_pix.save_png(out_dir.join("check-png.png"))?;

            let svg_str = write_svg(&light_session, 0)?;
            fs::write(out_dir.join("check-export.svg"), &svg_str)?;
            let svg_doc = rosoom_core::parse(svg_str.as_bytes())?;
            let svg_pix = render(&svg_doc.pages[0], pw * 2, ph * 2, &LocalText)?;
            svg_pix.save_png(out_dir.join("check-svg-rendered.png"))?;

            let pdf_pix = render(&page, pw * 2, ph * 2, &LocalText)?;
            write_pdf_from_pixmap(
                &pdf_pix,
                page.width,
                page.height,
                &out_dir.join("check-export.pdf"),
            )?;
        }
    }

    // 3. Sharpness zoom strip (1x, 1.25x, 1.5x, 2x)
    render_sharpness_strip(&out_dir.join("sharpness-1x-125x-150x-2x.png"))?;

    // 4. Rounded probe comparison (if present in out_dir)
    let probe_path = out_dir.join("rounded-probe.drawio");
    if probe_path.exists() {
        let pbytes = fs::read(&probe_path)?;
        let vdoc = rosoom_core::parse(&pbytes)?;
        let vp = &vdoc.pages[0];
        let sc = 2.0f32;
        let w = (vp.width * sc).round() as u32;
        let h = (vp.height * sc).round() as u32;
        viewport_report(vp, w, h, Transform::from_scale(sc, sc), &LocalText, &|| {
            false
        })?
        .pixmap
        .save_png(out_dir.join("rounded-probe-rosoom-viewer-2x.png"))?;
        let esess = DiagramSession::from_drawio(&pbytes)?;
        let ep = esess.pages()[0].lower()?;
        viewport_report(
            &ep,
            w,
            h,
            Transform::from_scale(sc, sc),
            &LocalText,
            &|| false,
        )?
        .pixmap
        .save_png(out_dir.join("rounded-probe-rosoom-editor-2x.png"))?;
    }

    println!("Wrote all proof artifacts to {}", out_dir.display());
    Ok(())
}
