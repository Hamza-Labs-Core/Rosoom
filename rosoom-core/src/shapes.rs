// SPDX-License-Identifier: MPL-2.0
//! draw.io style keys mapped to our existing ECMA geometry and local line work.
use super::*;
use anyhow::Context;

pub struct Entry {
    pub key: &'static str,
    pub group: &'static str,
    pub en: &'static str,
    pub ar: &'static str,
    preset: &'static str,
}
pub static LIBRARY: &[Entry] = &[
    Entry {
        key: "rectangle",
        group: "General",
        en: "Rectangle",
        ar: "مستطيل",
        preset: "rect",
    },
    Entry {
        key: "ellipse",
        group: "General",
        en: "Ellipse",
        ar: "بيضاوي",
        preset: "ellipse",
    },
    Entry {
        key: "rhombus",
        group: "General",
        en: "Diamond",
        ar: "معين",
        preset: "diamond",
    },
    Entry {
        key: "triangle",
        group: "General",
        en: "Triangle",
        ar: "مثلث",
        preset: "triangle",
    },
    Entry {
        key: "hexagon",
        group: "General",
        en: "Hexagon",
        ar: "سداسي",
        preset: "hexagon",
    },
    Entry {
        key: "cloud",
        group: "General",
        en: "Cloud",
        ar: "سحابة",
        preset: "cloud",
    },
    Entry {
        key: "cylinder3",
        group: "General",
        en: "Database",
        ar: "قاعدة بيانات",
        preset: "can",
    },
    Entry {
        key: "parallelogram",
        group: "General",
        en: "Parallelogram",
        ar: "متوازي الأضلاع",
        preset: "parallelogram",
    },
    Entry {
        key: "note",
        group: "General",
        en: "Note",
        ar: "ملاحظة",
        preset: "rect",
    },
    Entry {
        key: "star",
        group: "General",
        en: "Star",
        ar: "نجمة",
        preset: "star5",
    },
    Entry {
        key: "trapezoid",
        group: "General",
        en: "Trapezoid",
        ar: "شبه منحرف",
        preset: "trapezoid",
    },
    Entry {
        key: "process",
        group: "Flowchart",
        en: "Process",
        ar: "عملية",
        preset: "flowChartPredefinedProcess",
    },
    Entry {
        key: "document",
        group: "Flowchart",
        en: "Document",
        ar: "مستند",
        preset: "flowChartDocument",
    },
    Entry {
        key: "mxgraph.flowchart.terminator",
        group: "Flowchart",
        en: "Start end",
        ar: "بداية نهاية",
        preset: "flowChartTerminator",
    },
    Entry {
        key: "mxgraph.flowchart.decision",
        group: "Flowchart",
        en: "Decision",
        ar: "قرار",
        preset: "diamond",
    },
    Entry {
        key: "mxgraph.flowchart.data",
        group: "Flowchart",
        en: "Data",
        ar: "بيانات",
        preset: "flowChartInputOutput",
    },
    Entry {
        key: "mxgraph.flowchart.delay",
        group: "Flowchart",
        en: "Delay",
        ar: "تأخير",
        preset: "flowChartDelay",
    },
    Entry {
        key: "mxgraph.flowchart.manual_input",
        group: "Flowchart",
        en: "Manual input",
        ar: "إدخال يدوي",
        preset: "flowChartManualInput",
    },
    Entry {
        key: "mxgraph.flowchart.preparation",
        group: "Flowchart",
        en: "Preparation",
        ar: "تحضير",
        preset: "flowChartPreparation",
    },
    Entry {
        key: "mxgraph.flowchart.off_page_connector",
        group: "Flowchart",
        en: "Off page connector",
        ar: "موصل صفحة",
        preset: "flowChartOffpageConnector",
    },
    Entry {
        key: "umlActor",
        group: "UML",
        en: "Actor",
        ar: "ممثل",
        preset: "ellipse",
    },
    Entry {
        key: "partialRectangle",
        group: "UML",
        en: "Class compartment",
        ar: "حقل فئة",
        preset: "rect",
    },
    Entry {
        key: "umlFrame",
        group: "UML",
        en: "Frame",
        ar: "إطار",
        preset: "rect",
    },
    Entry {
        key: "mxgraph.bpmn.event",
        group: "BPMN",
        en: "Event",
        ar: "حدث",
        preset: "ellipse",
    },
    Entry {
        key: "mxgraph.bpmn.gateway2",
        group: "BPMN",
        en: "Gateway",
        ar: "بوابة",
        preset: "diamond",
    },
    Entry {
        key: "mxgraph.bpmn.task",
        group: "BPMN",
        en: "Task",
        ar: "مهمة",
        preset: "roundRect",
    },
    Entry {
        key: "mxgraph.er.entity",
        group: "Entity relationship",
        en: "Entity",
        ar: "كيان",
        preset: "rect",
    },
    Entry {
        key: "mxgraph.er.attribute",
        group: "Entity relationship",
        en: "Attribute",
        ar: "سمة",
        preset: "ellipse",
    },
    Entry {
        key: "mxgraph.er.relationship",
        group: "Entity relationship",
        en: "Relationship",
        ar: "علاقة",
        preset: "diamond",
    },
    Entry {
        key: "swimlane",
        group: "Containers",
        en: "Swimlane",
        ar: "مسار",
        preset: "rect",
    },
    Entry {
        key: "mxgraph.orgchart.person",
        group: "Organization",
        en: "Person",
        ar: "شخص",
        preset: "rect",
    },
    Entry {
        key: "mxgraph.networks.server",
        group: "Network",
        en: "Server",
        ar: "خادم",
        preset: "rect",
    },
    Entry {
        key: "arrow",
        group: "Arrows",
        en: "Right arrow",
        ar: "سهم يمين",
        preset: "rightArrow",
    },
    Entry {
        key: "flexArrow",
        group: "Arrows",
        en: "Arrow",
        ar: "سهم",
        preset: "rightArrow",
    },
    Entry {
        key: "callout",
        group: "Callouts",
        en: "Callout",
        ar: "تعليق",
        preset: "wedgeRectCallout",
    },
    Entry {
        key: "table",
        group: "Tables",
        en: "Table",
        ar: "جدول",
        preset: "rect",
    },
    Entry {
        key: "tableRow",
        group: "Tables",
        en: "Table row",
        ar: "صف",
        preset: "rect",
    },
];
fn key(raw: &str) -> &str {
    let first = raw.split(';').next().unwrap_or("");
    match raw
        .rsplit(';')
        .find_map(|s| s.strip_prefix("shape="))
        .unwrap_or(first)
    {
        "" | "rect" => "rectangle",
        "cylinder" => "cylinder3",
        s if s.contains('=') => "rectangle",
        s => s,
    }
}
pub fn unknown(raw: &str) -> Option<&str> {
    let k = key(raw);
    (k != "text" && !LIBRARY.iter().any(|e| e.key == k)).then(|| &k[..k.floor_char_boundary(96)])
}
pub(crate) fn retain(raw: &str) -> Result<String> {
    ensure!(raw.len() <= 4096, "vertex style limit");
    let absolute = raw.split(';').any(|v| v == "absoluteArcSize=1");
    let mut out = String::new();
    for part in raw.split(';').filter(|s| !s.is_empty()) {
        if part == "spacing=6"
            || (absolute && (part.starts_with("arcSize=") || part.starts_with("absoluteArcSize=")))
        {
            continue;
        }
        if part.split_once('=').is_some_and(|(k, _)| {
            matches!(
                k,
                "fillColor"
                    | "fillOpacity"
                    | "strokeColor"
                    | "strokeWidth"
                    | "strokeOpacity"
                    | "fontColor"
                    | "fontSize"
                    | "textOpacity"
                    | "rotation"
                    | "textDirection"
                    | "html"
            )
        }) {
            continue;
        }
        out.push_str(part);
        out.push(';');
    }
    Ok(out)
}
pub fn geometry(raw: &str, b: Box2) -> Result<PresetGeometry> {
    let k = key(raw);
    let get = |name: &str| {
        raw.rsplit(';')
            .filter_map(|s| s.split_once('='))
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v)
    };
    let number = |name: &str, d: f32| {
        get(name)
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|x| x.is_finite())
            .unwrap_or(d)
    };
    let mut preset = LIBRARY
        .iter()
        .find(|e| e.key == k)
        .map_or("rect", |e| e.preset);
    let mut adj = vec![];
    let short = b.w.min(b.h);
    if preset == "rect" && get("rounded") == Some("1") {
        preset = "roundRect";
        let radius = if get("absoluteArcSize") == Some("1") {
            number("arcSize", 20.) / 2.
        } else {
            short * number("arcSize", 15.) / 100.
        };
        if get("arcSize").is_some() {
            adj.push(("adj", f64::from((radius / short).clamp(0., 0.5)) * 100000.));
        }
    }

    let mut g = preset_geometry(preset, b, &adj)?;
    let mut path = PathBuilder::new();
    let mut line = |pts: &[(f32, f32)]| {
        for (i, &(x, y)) in pts.iter().enumerate() {
            let (x, y) = (b.x + x * b.w, b.y + y * b.h);
            if i == 0 {
                path.move_to(x, y)
            } else {
                path.line_to(x, y)
            }
        }
    };
    match k {
        "triangle" | "note" => {
            let mut outline = PathBuilder::new();
            let (x, y, r, d) = (b.x, b.y, b.x + b.w, b.y + b.h);
            outline.move_to(x, y);
            if k == "triangle" {
                outline.line_to(r, y + b.h / 2.);
                g.text_rect = Box2::new(x, y + b.h / 4., b.w / 2., b.h / 2.);
                g.sites = vec![];
                for (u, v, degrees) in [
                    (0., 0.5, 180.),
                    (1., 0.5, 0.),
                    (0.5, 0.25, 270.),
                    (0.5, 0.75, 90.),
                ] {
                    g.sites.push(ConnectionSite {
                        x: x + u * b.w,
                        y: y + v * b.h,
                        degrees,
                    })
                }
            } else {
                let f = number("size", 20.).clamp(0., short);
                outline.line_to(r - f, y);
                outline.line_to(r, y + f);
                outline.line_to(r, d);
                line(&[(1. - f / b.w, 0.), (1. - f / b.w, f / b.h), (1., f / b.h)]);
                g.text_rect.h -= f / 2.;
                g.text_rect.y += f / 2.;
            }
            outline.line_to(x, d);
            outline.close();
            g.layers.first_mut().context("empty outline")?.path =
                outline.finish().context("invalid outline")?;
        }
        "partialRectangle" => {
            for layer in &mut g.layers {
                layer.stroke = None;
            }
            for (side, a, z) in [
                ("top", (0., 0.), (1., 0.)),
                ("right", (1., 0.), (1., 1.)),
                ("bottom", (1., 1.), (0., 1.)),
                ("left", (0., 1.), (0., 0.)),
            ] {
                if get(side) != Some("0") {
                    line(&[a, z]);
                }
            }
        }
        "swimlane" | "table" | "umlFrame" => {
            let horizontal = get("horizontal") != Some("0");
            let len = if horizontal { b.h } else { b.w };
            let size = number("startSize", if k == "table" { 0. } else { 23. }).clamp(0., len);
            let t = size / len;
            if t > 0. {
                if horizontal {
                    line(&[(0., t), (1., t)]);
                    g.text_rect.h = size
                } else {
                    let t = if get("flipH") == Some("1") {
                        g.text_rect.x += b.w - size;
                        1. - t
                    } else {
                        t
                    };
                    line(&[(t, 0.), (t, 1.)]);
                    g.text_rect.w = size
                }
            }
        }
        "mxgraph.networks.server" => {
            for y in [0.25, 0.5, 0.75] {
                line(&[(0., y), (1., y)]);
                line(&[(0.1, y - 0.125), (0.2, y - 0.125)])
            }
        }
        "mxgraph.orgchart.person" => {
            line(&[(0.35, 0.), (0.35, 1.)]);
            g.text_rect.x += b.w * 0.35;
            g.text_rect.w = b.w * 0.65;
        }
        "umlActor" => {
            g.layers = crate::preset(
                "ellipse",
                Box2::new(b.x + b.w * 0.25, b.y, b.w * 0.5, b.h * 0.25),
                &[],
            )?;
            line(&[(0.5, 0.25), (0.5, 2. / 3.), (0., 1.)]);
            line(&[(0.5, 2. / 3.), (1., 1.)]);
            line(&[(0., 1. / 3.), (1., 1. / 3.)]);
            if get("verticalLabelPosition").is_none() {
                g.text_rect = Box2::new(b.x - b.w / 2., b.y + b.h, b.w * 2., 30.);
            } else {
                g.text_rect = b;
            }
            g.sites.clear();
            for (x, y, degrees) in [
                (0., 1. / 3., 180.),
                (1., 1. / 3., 0.),
                (0.5, 0., 270.),
                (0., 1., 90.),
                (1., 1., 90.),
            ] {
                g.sites.push(ConnectionSite {
                    x: b.x + b.w * x,
                    y: b.y + b.h * y,
                    degrees,
                });
            }
        }
        "mxgraph.bpmn.event" if get("outline") == Some("standard") => {
            let inset = short * 0.09;
            for mut circle in crate::preset(
                "ellipse",
                Box2::new(b.x + inset, b.y + inset, b.w - 2. * inset, b.h - 2. * inset),
                &[],
            )? {
                circle.fill = None;
                g.layers.push(circle);
            }
        }
        "mxgraph.bpmn.gateway2" if get("symbol") == Some("plus") => {
            line(&[(0.25, 0.5), (0.75, 0.5)]);
            line(&[(0.5, 0.25), (0.5, 0.75)])
        }
        _ => {}
    }
    if let Some(path) = path.finish() {
        g.layers.push(Shape {
            path,
            role: PresetPathFill::Normal,
            rule: FillRule::Winding,
            fill: None,
            stroke: Some(Stroke::default()),
        });
    }
    if g.sites.is_empty() {
        for (x, y, degrees) in [
            (0., 0.5, 180.),
            (1., 0.5, 0.),
            (0.5, 0., 270.),
            (0.5, 1., 90.),
        ] {
            g.sites.push(ConnectionSite {
                x: b.x + x * b.w,
                y: b.y + y * b.h,
                degrees,
            })
        }
    }
    Ok(g)
}

/// Style parameters exposed to the editor. Size values are in page units,
/// except relative arcSize which is a percentage of the shorter side.
pub fn handles(style: &str) -> &'static [&'static str] {
    match key(style) {
        "note" => &["size"],
        "swimlane" | "table" | "umlFrame" => &["startSize"],
        "rectangle" if style.split(';').any(|s| s == "rounded=1") => &["arcSize"],
        _ => &[],
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actor_stretches_and_lane_header_can_move_right() {
        let b = Box2::new(10., 20., 120., 80.);
        let actor = geometry("shape=umlActor", b).unwrap();
        let head = actor.layers[0].path.bounds();
        assert_eq!((head.width(), head.height()), (60., 20.));
        let lane = geometry("swimlane;horizontal=0;startSize=32;flipH=1", b).unwrap();
        assert_eq!(lane.text_rect, Box2::new(98., 20., 32., 80.));
        let row = geometry("shape=partialRectangle;left=0;bottom=0;right=0", b).unwrap();
        assert_eq!(row.layers.last().unwrap().path.points().len(), 2);
    }
    #[test]
    fn catalog_is_drawable() {
        for entry in LIBRARY {
            let geo = geometry(entry.key, Box2::new(10., 20., 140., 80.))
                .unwrap_or_else(|e| panic!("{} {e}", entry.key));
            assert!(
                !geo.layers.is_empty()
                    && !geo.sites.is_empty()
                    && geo.text_rect.w > 0.
                    && geo.text_rect.h > 0.,
                "{}",
                entry.key
            );
        }
    }
    #[test]
    fn mirrored_header_drag_round_trips_and_undoes() {
        let xml=br#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" vertex="1" parent="1" style="swimlane;horizontal=0;flipH=1;startSize=20;"><mxGeometry x="10" width="120" height="60" as="geometry"/></mxCell></root></mxGraphModel>"#;
        let mut s = edit::DiagramSession::from_drawio(xml).unwrap();
        s.move_shape_handle(0, 2, "startSize", (100., 30.)).unwrap();
        assert!(write::write_drawio(&s).unwrap().contains("startSize=30;"));
        assert!(s.undo());
        assert!(write::write_drawio(&s).unwrap().contains("startSize=20;"));
    }
    #[test]
    fn handles_are_bounded() {
        let b = Box2::new(0., 0., 100., 60.);
        assert_eq!(
            geometry("swimlane;startSize=1e20", b).unwrap().text_rect.h,
            60.
        );
        assert_eq!(
            geometry("swimlane;startSize=NaN", b).unwrap().text_rect.h,
            23.
        );
        assert_ne!(
            geometry("note;size=7", b).unwrap(),
            geometry("note;size=17", b).unwrap()
        );
        assert!(retain(&"a".repeat(4097)).is_err());
    }
    #[test]
    fn unknown_styles_survive() {
        let xml=br#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" vertex="1" parent="1" style="shape=vendor.thing;custom=a&amp;b;"><mxGeometry width="120" height="60" as="geometry"/></mxCell></root></mxGraphModel>"#;
        let session = edit::DiagramSession::from_drawio(xml).unwrap();
        let saved = write::write_drawio(&session).unwrap();
        assert!(saved.contains("shape=vendor.thing;custom=a&amp;b;"));
        assert!(edit::DiagramSession::from_drawio(saved.as_bytes()).is_ok());
        assert!(
            session.to_document().unwrap().pages[0]
                .items
                .iter()
                .any(|i| matches!(i,Item::Text(t) if t.text=="vendor.thing"))
        );
    }
}
