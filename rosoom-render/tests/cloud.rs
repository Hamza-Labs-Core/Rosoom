// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    cloud::{SIGNS, symbol},
    *,
};
use rosoom_render::{LocalText, render};
#[test]
fn symbol_sheet() -> anyhow::Result<()> {
    let mut page = Page::new("Signs", 1792., 1120.);
    for dark in [false, true] {
        let x = if dark { 896. } else { 0. };
        let mut bg = preset("rect", Box2::new(x, 0., 896., 1120.), &[])?;
        for shape in &mut bg {
            shape.recolor(if dark {
                [21, 34, 52, 255]
            } else {
                [250, 252, 255, 255]
            });
            shape.stroke = None;
        }
        page.items.extend(bg.into_iter().map(Item::Shape));
        for (i, (name, _)) in SIGNS.iter().enumerate() {
            let col = i % 8;
            let row = i / 8;
            for (size, top, step) in [(32., 8., 44.), (48., 228., 60.), (96., 528., 116.)] {
                let n = 8;
                let scale = size / 24.;
                let w = 896. / n as f32;
                let dx = x + col as f32 * w + (w - size) / 2.;
                let dy = top + row as f32 * step;
                page.items.push(Item::Group {
                    opacity: 1.,
                    clip: None,
                    transform: Transform::from_row(scale, 0., 0., scale, dx, dy),
                    items: vec![Item::Svg(symbol(name, dark)?)],
                });
            }
        }
    }
    let pix = render(&page, 1792, 1120, &LocalText)?;
    if let Ok(path) = std::env::var("ROSOOM_SHEET") {
        std::fs::write(path, pix.encode_png()?)?;
    }
    Ok(())
}
#[test]
fn regional_service() -> anyhow::Result<()> {
    use rosoom_core::{cloud::resolve, edit::DiagramSession};
    for ar in [false, true] {
        for dark in [false, true] {
            let mut s = DiagramSession::new_blank(1440., 800.)?;
            let at = |x: f32, w: f32| if ar { 1440. - x - w } else { x };
            let l = |en: &'static str, arabic: &'static str| if ar { arabic } else { en };
            let ink = if dark { [235, 242, 255, 255] } else { INK };
            for (x, y, w, h, name, border) in [
                (
                    150.,
                    32.,
                    1260.,
                    736.,
                    l("North region", "المنطقة الشمالية"),
                    [87, 145, 219, 255],
                ),
                (
                    174.,
                    90.,
                    1212.,
                    654.,
                    l(
                        "Orders network   ·   10.20.0.0/16",
                        "شبكة الطلبات   ·   10.20.0.0/16",
                    ),
                    [30, 157, 168, 255],
                ),
                (
                    198.,
                    148.,
                    205.,
                    572.,
                    l("Public subnet", "شبكة فرعية عامة"),
                    [104, 163, 138, 255],
                ),
                (
                    427.,
                    148.,
                    935.,
                    572.,
                    l(
                        "Private subnet   ·   10.20.2.0/24",
                        "شبكة فرعية خاصة   ·   10.20.2.0/24",
                    ),
                    [134, 137, 195, 255],
                ),
                (
                    451.,
                    206.,
                    572.,
                    490.,
                    l("Orders cluster", "عنقود الطلبات"),
                    [93, 143, 207, 255],
                ),
            ] {
                let id = s.add_frame(0, Box2::new(at(x, w), y, w, h), name)?;
                s.set_node_style(
                    0,
                    id,
                    Some(Some([103, 159, 210, 10])),
                    Some(border),
                    Some(1.25),
                )?;
                s.set_node_ink(0, id, ink)?;
            }
            for (x, y, code, label) in [
                (76., 395., "User", l("Customers", "العملاء")),
                (
                    300.,
                    395.,
                    "Load balancer",
                    l("Load balancer", "موازن الحمل"),
                ),
                (534., 395., "ing", l("Ingress", "بوابة الدخول")),
                (682., 395., "svc", l("Orders service", "خدمة الطلبات")),
                (906., 305., "pod", "Pod 01"),
                (906., 467., "pod", "Pod 02"),
                (682., 600., "deploy", l("Deployment", "النشر")),
                (
                    1122.,
                    305.,
                    "Database",
                    l("Primary database", "قاعدة البيانات"),
                ),
                (1272., 305., "Database", l("Read replica", "نسخة للقراءة")),
                (
                    1122.,
                    467.,
                    "Storage",
                    l("Object storage", "تخزين الكائنات"),
                ),
                (1272., 600., "Monitor", l("Monitoring", "المراقبة")),
            ] {
                let id = if let Some(icon) = resolve(&format!("mxgraph.kubernetes.{code}")) {
                    s.drop_icon(0, icon, at(x - 32., 64.), y - 32., ar)?
                } else {
                    s.drop_symbol(0, code, at(x - 28., 56.), y - 28., dark)?
                };
                s.set_node_label(0, id, label, Some(ar))?;
                s.set_node_ink(0, id, ink)?;
            }
            let mut page = s.pages()[0].lower()?;
            if dark {
                let mut bg = preset("rect", Box2::new(0., 0., 1440., 800.), &[])?.remove(0);
                bg.recolor([24, 29, 38, 255]);
                bg.stroke = None;
                page.items.insert(0, Item::Shape(bg));
            }
            let line = if dark {
                [40, 207, 222, 255]
            } else {
                [4, 140, 170, 255]
            };
            let aux = if dark {
                [180, 180, 255, 255]
            } else {
                [109, 103, 172, 255]
            };
            let mut route = |points: &[(f32, f32)], dash: bool| {
                page.items.push(Item::Connector {
                    points: points.iter().map(|&(x, y)| (at(x, 0.), y)).collect(),
                    stroke: Stroke {
                        color: if dash { aux } else { line },
                        width: 1.8,
                        dash: if dash { vec![6., 5.] } else { vec![] },
                        end_arrow: true,
                        ..Default::default()
                    },
                });
            };
            for (a, b) in [(111., 263.), (337., 496.), (572., 644.)] {
                route(&[(a, 395.), (b, 395.)], false);
            }
            for y in [305., 467.] {
                route(&[(720., 395.), (785., 395.), (785., y), (868., y)], false);
                route(
                    &[(720., 600.), (834., 600.), (834., y + 20.), (872., y + 20.)],
                    true,
                );
                route(&[(944., y), (1086., y)], false);
            }
            route(&[(1158., 305.), (1236., 305.)], false);
            route(&[(1272., 381.), (1272., 565.)], true);
            route(
                &[(944., 485.), (982., 485.), (982., 600.), (1236., 600.)],
                true,
            );
            for (x, y, text) in [
                (165., 372., "HTTPS"),
                (776., 578., l("manages", "يدير")),
                (1188., 577., l("metrics", "مقاييس")),
                (1197., 281., l("sync", "مزامنة")),
            ] {
                page.items.push(Item::Text(TextBox {
                    text: text.into(),
                    bounds: Box2::new(at(x - 48., 96.), y - 12., 96., 24.),
                    color: ink,
                    size: 13.,
                    ..Default::default()
                }));
            }
            let pix = render(&page, 1440, 800, &LocalText)?;
            if let Ok(path) = std::env::var("ROSOOM_SHEET") {
                let name = format!(
                    "region-{}-{}.png",
                    if ar { "ar" } else { "en" },
                    if dark { "dark" } else { "light" }
                );
                std::fs::write(
                    std::path::Path::new(&path).with_file_name(name),
                    pix.encode_png()?,
                )?;
            }
        }
    }
    Ok(())
}
