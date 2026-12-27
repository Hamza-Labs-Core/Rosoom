// SPDX-License-Identifier: MPL-2.0
//! BPMN palette roles resolve to editable draw.io styles. The native settings
//! also drive the geometry when another editor has removed the palette role.
use super::*;

pub(crate) fn style(key: &str) -> Option<String> {
    let (kind, options) = match key {
        "mxgraph.bpmn.event" => ("event", "outline=catching;symbol=message;"),
        "mxgraph.bpmn.gateway2" => ("gateway2", "outline=none;gwType=parallel;"),
        "mxgraph.bpmn.task" => ("task2", "taskMarker=abstract;"),
        "bpmnStart" => ("event", "outline=standard;symbol=general;"),
        "bpmnEnd" => ("event", "outline=end;symbol=general;"),
        "bpmnIntermediate" => ("event", "outline=throwing;symbol=general;"),
        "bpmnMessage" => ("event", "outline=standard;symbol=message;"),
        "bpmnTimer" => ("event", "outline=standard;symbol=timer;"),
        "bpmnEscalation" => ("event", "outline=eventInt;symbol=escalation;"),
        "bpmnError" => ("event", "outline=eventInt;symbol=error;"),
        "bpmnCompensation" => ("event", "outline=eventInt;symbol=compensation;"),
        "bpmnConditional" => ("event", "outline=standard;symbol=conditional;"),
        "bpmnLink" => ("event", "outline=catching;symbol=link;"),
        "bpmnSignal" => ("event", "outline=standard;symbol=signal;"),
        "bpmnMultiple" => ("event", "outline=standard;symbol=multiple;"),
        "bpmnParallelMultiple" => ("event", "outline=eventInt;symbol=parallelMultiple;"),
        "bpmnCancel" => ("event", "outline=boundInt;symbol=cancel;"),
        "bpmnTerminate" => ("event", "outline=end;symbol=terminate;"),
        "bpmnUser" => ("task2", "taskMarker=user;"),
        "bpmnService" => ("task2", "taskMarker=service;"),
        "bpmnSend" => ("task2", "taskMarker=send;"),
        "bpmnReceive" => ("task2", "taskMarker=receive;"),
        "bpmnManual" => ("task2", "taskMarker=manual;"),
        "bpmnBusinessRule" => ("task2", "taskMarker=businessRule;"),
        "bpmnScript" => ("task2", "taskMarker=script;"),
        "bpmnLoop" => ("task2", "isLoopStandard=1;"),
        "bpmnPar" => ("task2", "isLoopMultiParallel=1;"),
        "bpmnSeq" => ("task2", "isLoopMultiSeq=1;"),
        "bpmnComp" => ("task2", "isLoopComp=1;"),
        "bpmnSub" => ("task2", "isLoopSub=1;"),
        "bpmnAdHoc" => ("task2", "isAdHoc=1;isLoopSub=1;"),
        "bpmnCall" => ("task2", "bpmnShapeType=call;"),
        "bpmnTransaction" => ("task2", "bpmnShapeType=transaction;"),
        "bpmnEventSub" => (
            "task2",
            "bpmnShapeType=subprocess;outline=eventNonint;symbol=message;isLoopSub=1;",
        ),
        "bpmnXor" => ("gateway2", "outline=none;gwType=exclusive;"),
        "bpmnOr" => ("gateway2", "outline=end;symbol=general;"),
        "bpmnComplex" => ("gateway2", "outline=none;gwType=complex;"),
        "bpmnBased" => ("gateway2", "outline=catching;symbol=multiple;"),
        "bpmnExclusiveStart" => ("gateway2", "outline=standard;symbol=multiple;"),
        "bpmnParallelStart" => ("gateway2", "outline=standard;symbol=parallelMultiple;"),
        "bpmnObject" => ("data2", "bpmnTransferType=none;"),
        "bpmnInput" => ("data2", "bpmnTransferType=input;"),
        "bpmnOutput" => ("data2", "bpmnTransferType=output;"),
        "bpmnCollection" => ("data2", "bpmnTransferType=none;isCollection=1;"),

        _ => return None,
    };
    let settings = match kind {
        "task2" => "rectStyle=rounded;size=10;container=1;collapsible=0;",
        "event" => "perimeter=ellipsePerimeter;verticalLabelPosition=bottom;verticalAlign=top;",
        "gateway2" => "perimeter=rhombusPerimeter;verticalLabelPosition=bottom;verticalAlign=top;",
        _ => "size=15;verticalLabelPosition=bottom;verticalAlign=top;",
    };
    Some(format!(
        "shape=mxgraph.bpmn.{kind};{settings}{options}whiteSpace=wrap;rosoomBpmn={key};"
    ))
}

// Glyph coordinates use a 20-unit square independent of the label direction.
struct Mark<'a> {
    layers: &'a mut Vec<Shape>,
    x: f32,
    y: f32,
    size: f32,
}
impl Mark<'_> {
    fn path(&mut self, pts: &[(i8, i8)], solid: bool) {
        let mut path = PathBuilder::new();
        for (i, &(x, y)) in pts.iter().enumerate() {
            let x = self.x + self.size * f32::from(x) / 20.;
            let y = self.y + self.size * f32::from(y) / 20.;
            if i == 0 {
                path.move_to(x, y);
            } else {
                path.line_to(x, y);
            }
        }
        if solid {
            path.close();
        }
        if let Some(path) = path.finish() {
            self.layers.push(Shape {
                path,
                role: if solid {
                    PresetPathFill::Darken
                } else {
                    PresetPathFill::Normal
                },
                rule: FillRule::Winding,
                fill: None,
                stroke: Some(Stroke::default()),
            });
        }
    }
    fn line(&mut self, pts: &[(i8, i8)]) {
        self.path(pts, false);
    }
    fn circle(&mut self, x: f32, y: f32, r: f32, solid: bool) -> Result<()> {
        let u = self.size / 20.;
        for mut s in crate::preset(
            "ellipse",
            Box2::new(
                self.x + (x - r) * u,
                self.y + (y - r) * u,
                2. * r * u,
                2. * r * u,
            ),
            &[],
        )? {
            s.fill = None;
            if solid {
                s.role = PresetPathFill::Darken;
            }
            self.layers.push(s);
        }
        Ok(())
    }
    fn symbol(&mut self, k: &str, solid: bool) -> Result<()> {
        match k {
            "message" | "receive" | "send" => {
                self.path(&[(0, 3), (20, 3), (20, 17), (0, 17), (0, 3)], solid);
                self.line(&[(0, 3), (10, 11), (20, 3)]);
                if solid && let Some(flap) = self.layers.last_mut() {
                    flap.role = PresetPathFill::Lighten;
                }
            }
            "timer" => {
                self.circle(10., 10., 9., false)?;
                for i in 0..12 {
                    let a = i as f32 * std::f32::consts::PI / 6.;
                    let tick = |r: f32| {
                        (
                            (10. + r * a.cos()).round() as i8,
                            (10. + r * a.sin()).round() as i8,
                        )
                    };
                    self.line(&[tick(7.), tick(9.)]);
                }
                self.line(&[(10, 4), (10, 10), (15, 13)]);
            }
            "signal" => self.path(&[(10, 1), (20, 18), (0, 18), (10, 1)], solid),
            "multiple" => self.path(
                &[(10, 0), (20, 8), (16, 19), (4, 19), (0, 8), (10, 0)],
                solid,
            ),
            "escalation" => self.path(&[(10, 0), (19, 20), (10, 13), (1, 20), (10, 0)], solid),
            "error" => self.path(
                &[
                    (0, 19),
                    (6, 1),
                    (13, 10),
                    (20, 1),
                    (14, 19),
                    (7, 10),
                    (0, 19),
                ],
                solid,
            ),
            "compensation" => {
                for x in [0, 10] {
                    self.path(&[(x, 10), (x + 10, 2), (x + 10, 18), (x, 10)], solid);
                }
            }
            "link" => self.path(
                &[
                    (0, 6),
                    (10, 6),
                    (10, 1),
                    (20, 10),
                    (10, 19),
                    (10, 14),
                    (0, 14),
                    (0, 6),
                ],
                solid,
            ),
            "cancel" | "exclusive" => {
                self.line(&[(2, 2), (18, 18)]);
                self.line(&[(2, 18), (18, 2)]);
            }
            "terminate" => self.circle(10., 10., 9., true)?,
            "parallelMultiple" | "parallel" | "complex" | "plus" | "sub" => {
                if k == "sub" {
                    self.line(&[(0, 0), (20, 0), (20, 20), (0, 20), (0, 0)]);
                }
                if k == "complex" {
                    self.symbol("exclusive", false)?;
                }
                self.line(&[(10, 2), (10, 18)]);
                self.line(&[(2, 10), (18, 10)]);
            }
            "conditional" | "businessRule" | "script" => {
                self.line(&[(2, 1), (18, 1), (18, 19), (2, 19), (2, 1)]);
                for y in [6, 10, 14] {
                    self.line(&[(4, y), (16, y)]);
                }
                if k == "businessRule" {
                    self.line(&[(8, 6), (8, 19)]);
                }
                if k == "script" {
                    self.line(&[(2, 1), (0, 4), (2, 4)]);
                    self.line(&[(18, 19), (20, 16), (18, 16)]);
                }
            }
            "user" => {
                self.circle(10., 5., 4., false)?;
                self.line(&[
                    (1, 19),
                    (2, 13),
                    (7, 10),
                    (10, 14),
                    (13, 10),
                    (18, 13),
                    (19, 19),
                    (1, 19),
                ]);
            }
            "service" => {
                self.circle(10., 10., 3., false)?;
                self.line(&[
                    (8, 0),
                    (12, 0),
                    (12, 3),
                    (14, 4),
                    (17, 2),
                    (19, 5),
                    (16, 8),
                    (17, 9),
                    (20, 9),
                    (20, 12),
                    (17, 12),
                    (16, 14),
                    (18, 17),
                    (15, 19),
                    (12, 16),
                    (11, 20),
                    (8, 20),
                    (8, 17),
                    (6, 16),
                    (3, 18),
                    (1, 15),
                    (4, 12),
                    (0, 12),
                    (0, 8),
                    (4, 8),
                    (1, 5),
                    (4, 2),
                    (7, 4),
                    (8, 0),
                ]);
            }
            "manual" => self.line(&[
                (0, 9),
                (4, 8),
                (9, 2),
                (12, 2),
                (9, 7),
                (20, 7),
                (20, 10),
                (13, 10),
                (19, 10),
                (19, 13),
                (13, 13),
                (18, 13),
                (18, 16),
                (13, 16),
                (16, 16),
                (16, 19),
                (7, 19),
                (3, 16),
                (0, 16),
                (0, 9),
            ]),
            "loop" => {
                self.line(&[
                    (3, 9),
                    (5, 4),
                    (10, 2),
                    (15, 4),
                    (18, 10),
                    (15, 16),
                    (9, 18),
                    (4, 15),
                    (2, 12),
                    (2, 18),
                ]);
                self.line(&[(2, 12), (8, 12)]);
            }
            "adHoc" => self.line(&[(0, 13), (4, 7), (7, 7), (13, 13), (16, 13), (20, 7)]),
            "sequential" | "instances" => {
                for a in [4, 10, 16] {
                    if k == "instances" {
                        self.line(&[(a, 2), (a, 18)]);
                    } else {
                        self.line(&[(2, a), (18, a)]);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

pub(super) fn draw(raw: &str, k: &str, b: Box2, g: &mut PresetGeometry) -> Result<()> {
    let get = |name: &str| crate::formats::drawio::said(raw, name).unwrap_or("");
    let d = b.w.min(b.h);
    let outline = get("outline");
    let symbol = get("symbol");
    let mut m = Mark {
        layers: &mut g.layers,
        x: b.x + (b.w - d) / 2.,
        y: b.y + (b.h - d) / 2.,
        size: d,
    };
    match k {
        "mxgraph.bpmn.event" | "mxgraph.bpmn.gateway2" => {
            let gateway = k.ends_with("gateway2");
            if gateway {
                let gw = get("gwType");
                if !gw.is_empty() || symbol == "plus" || (outline.is_empty() && symbol.is_empty()) {
                    m.size = d * 0.55;
                    m.x += d * 0.225;
                    m.y += d * 0.225;
                    return m.symbol(if gw.is_empty() { "parallel" } else { gw }, false);
                }
                if outline != "none" {
                    m.circle(10., 10., 5.6, false)?;
                }
            }
            if !gateway && outline == "end" {
                m.circle(10., 10., 9.45, false)?;
            }
            if matches!(
                outline,
                "throwing" | "catching" | "boundInt" | "boundNonint"
            ) {
                m.circle(10., 10., if gateway { 4.5 } else { 8.4 }, false)?;
            }
            let f = if gateway { 0.33 } else { 0.54 };
            m.x += d * (1. - f) / 2.;
            m.y += d * (1. - f) / 2.;
            m.size = d * f;
            m.symbol(symbol, matches!(outline, "throwing" | "end"))?;
        }
        "mxgraph.bpmn.data2" => {
            m.x = b.x + d * 0.05;
            m.y = b.y + d * 0.07;
            m.size = d * 0.34;
            let transfer = get("bpmnTransferType");
            if matches!(transfer, "input" | "output") {
                m.symbol("link", transfer == "output")?;
            }
            if get("isCollection") == "1" {
                m.x = b.x + b.w / 2. - m.size / 2.;
                m.y = b.y + b.h - m.size * 1.1;
                m.symbol("instances", false)?;
            }
        }
        _ => {
            let kind = get("bpmnShapeType");
            if kind == "call"
                && let Some(stroke) = m.layers.first_mut().and_then(|s| s.stroke.as_mut())
            {
                stroke.width *= 3.;
            }
            if kind == "transaction" {
                let inset = d * 0.06;
                for mut s in crate::preset(
                    "roundRect",
                    Box2::new(b.x + inset, b.y + inset, b.w - 2. * inset, b.h - 2. * inset),
                    &[],
                )? {
                    s.fill = None;
                    m.layers.push(s);
                }
            }
            m.x = b.x + d * 0.09;
            m.y = b.y + d * 0.09;
            m.size = d * 0.25;
            if kind == "subprocess" && outline != "none" {
                m.circle(10., 10., 10., false)?;
                m.x += m.size * 0.2;
                m.y += m.size * 0.2;
                m.size *= 0.6;
                m.symbol(symbol, false)?;
            } else {
                let task = get("taskMarker");
                m.symbol(task, task == "send")?;
            }
            let marks = [
                ("isLoopStandard", "loop"),
                ("isLoopMultiParallel", "instances"),
                ("isLoopMultiSeq", "sequential"),
                ("isLoopSub", "sub"),
                ("isLoopComp", "compensation"),
                ("isAdHoc", "adHoc"),
            ];
            let active = marks.into_iter().filter(|(key, _)| get(key) == "1");
            let n = active.clone().count() as f32;
            m.size = (d * 0.19).min(b.w / (n + 1.) * 0.8);
            m.x = b.x + b.w / 2. - (n * 1.2 - 0.2) * m.size / 2.;
            m.y = b.y + b.h - 1.35 * m.size;
            for (_, mark) in active {
                m.symbol(mark, false)?;
                m.x += 1.2 * m.size;
            }
        }
    }
    Ok(())
}

// Apply after the editor or draw.io reader has supplied the actual pen.
pub(crate) fn ink(raw: &str, i: usize, s: &mut Shape) {
    let Some(pen) = &mut s.stroke else { return };
    let get = |key: &str| crate::formats::drawio::said(raw, key).unwrap_or("");
    if s.role == PresetPathFill::Darken {
        s.fill = Some(Fill::Solid(pen.color));
    }
    if s.role == PresetPathFill::Lighten {
        let [r, g, b, a] = pen.color;
        pen.color = if u16::from(r) + u16::from(g) + u16::from(b) > 382 {
            [0, 0, 0, a]
        } else {
            [255, 255, 255, a]
        };
    }
    let event = key(raw) == "mxgraph.bpmn.event";
    if i == 0 && get("bpmnShapeType") == "call" {
        pen.width *= 3.;
    }
    if event && i <= 1 && get("outline") == "end" {
        pen.width *= 2.;
    }
    if (get("bpmnShapeType") == "subprocess"
        && (i == 0 || (i == 1 && get("outline") == "eventNonint")))
        || (event
            && (i == 0 && get("outline") == "eventNonint"
                || i <= 1 && get("outline") == "boundNonint"))
    {
        pen.dash = vec![3. * pen.width, 2. * pen.width];
    }
    if i > 0
        && key(raw) == "mxgraph.bpmn.gateway2"
        && (!get("gwType").is_empty() || get("outline") == "end")
    {
        pen.width *= 2.;
    }
}

/// Choices are computed from the original selection, so browsing the list
/// never commits a change or loses unrelated style fields.
pub fn choices(raw: &str, edge: bool, rtl: bool) -> Vec<(String, String)> {
    let name = |en: &str, ar: &str| if rtl { ar.to_owned() } else { en.to_owned() };
    let mut rows = vec![(
        name("BPMN · Keep current style", "BPMN · إبقاء النمط الحالي"),
        raw.to_owned(),
    )];
    if edge {
        for (en, ar, options) in [
            (
                "Sequence flow",
                "تدفق تسلسلي",
                "dashed=0;startArrow=none;endArrow=block;endFill=1;",
            ),
            (
                "Message flow",
                "تدفق رسائل",
                "dashed=1;dashPattern=8 4;startArrow=oval;startFill=0;startSize=4;endArrow=blockThin;endFill=0;endSize=6;",
            ),
            (
                "Association",
                "ارتباط",
                "dashed=1;dashPattern=1 4;startArrow=none;endArrow=none;",
            ),
            (
                "Directed association",
                "ارتباط موجّه",
                "dashed=1;dashPattern=1 4;startArrow=none;endArrow=openThin;endFill=0;",
            ),
            (
                "Bidirectional association",
                "ارتباط ثنائي الاتجاه",
                "dashed=1;dashPattern=1 4;startArrow=openThin;endArrow=openThin;startFill=0;endFill=0;",
            ),
        ] {
            let mut line = format!("{};", raw.trim_end_matches(';'));
            for k in [
                "startArrow",
                "endArrow",
                "startFill",
                "endFill",
                "startSize",
                "endSize",
                "dashed",
                "dashPattern",
            ] {
                edit::set_style(&mut line, k, None);
            }
            line.push_str(options);
            rows.push((name(en, ar), line));
        }
        return rows;
    }
    let current = key(raw);
    if !current.starts_with("mxgraph.bpmn.") && current != "datastore" {
        return vec![];
    }
    let mut base = format!("{};", raw.trim_end_matches(';'));
    for k in [
        "shape",
        "rosoomBpmn",
        "symbol",
        "outline",
        "gwType",
        "taskMarker",
        "bpmnShapeType",
        "rectStyle",
        "size",
        "container",
        "collapsible",
        "perimeter",
        "verticalLabelPosition",
        "verticalAlign",
        "isLoopStandard",
        "isLoopMultiParallel",
        "isLoopMultiSeq",
        "isLoopComp",
        "isLoopSub",
        "isAdHoc",
        "isCollection",
        "bpmnTransferType",
        "whiteSpace",
    ] {
        edit::set_style(&mut base, k, None);
    }
    let get = |k: &str| crate::formats::drawio::said(raw, k).unwrap_or("");
    if current.ends_with(".event") {
        let symbol = get("symbol");
        let variants: &[&str] = match symbol {
            "general" | "" | "terminate2" => &["standard", "throwing", "end"],
            "timer" | "conditional" | "parallelMultiple" => &[
                "standard",
                "eventInt",
                "eventNonint",
                "catching",
                "boundInt",
                "boundNonint",
            ],
            "error" => &["eventInt", "boundInt", "end"],
            "escalation" => &[
                "eventInt",
                "eventNonint",
                "boundInt",
                "boundNonint",
                "throwing",
                "end",
            ],
            "compensation" => &["eventInt", "boundInt", "throwing", "end"],
            "cancel" => &["boundInt", "end"],
            "link" => &["catching", "throwing"],
            "terminate" => &["end"],
            _ => &[
                "standard",
                "eventInt",
                "eventNonint",
                "catching",
                "throwing",
                "boundInt",
                "boundNonint",
                "end",
            ],
        };
        for (outline, en, ar) in [
            ("standard", "Start", "بداية"),
            ("eventInt", "Interrupting start", "بداية مقاطعة"),
            ("eventNonint", "Non-interrupting start", "بداية غير مقاطعة"),
            ("catching", "Intermediate catch", "التقاط وسيط"),
            ("throwing", "Intermediate throw", "إطلاق وسيط"),
            ("boundInt", "Interrupting boundary", "حدّي مقاطع"),
            ("boundNonint", "Non-interrupting boundary", "حدّي غير مقاطع"),
            ("end", "End", "نهاية"),
        ] {
            if variants.contains(&outline) {
                let mut s = raw.to_owned();
                edit::set_style(&mut s, "outline", Some(outline));
                if matches!(symbol, "general" | "" | "terminate2") {
                    let role = match outline {
                        "standard" => "bpmnStart",
                        "end" => "bpmnEnd",
                        _ => "bpmnIntermediate",
                    };
                    edit::set_style(&mut s, "rosoomBpmn", Some(role));
                }
                rows.push((name(en, ar), s));
            }
        }
    }
    if current.contains(".task") {
        if get("bpmnShapeType") == "subprocess" {
            for (outline, en, ar) in [
                (
                    "eventInt",
                    "Interrupting event subprocess",
                    "عملية فرعية بحدث مقاطع",
                ),
                (
                    "eventNonint",
                    "Non-interrupting event subprocess",
                    "عملية فرعية بحدث غير مقاطع",
                ),
            ] {
                let mut s = raw.to_owned();
                edit::set_style(&mut s, "outline", Some(outline));
                rows.push((name(en, ar), s));
            }
            for e in LIBRARY.iter().filter(|e| e.group == "BPMN") {
                let Some(event) = style(e.key) else { continue };
                if key(&event) != "mxgraph.bpmn.event" {
                    continue;
                }
                let Some(symbol) = crate::formats::drawio::said(&event, "symbol") else {
                    continue;
                };
                if matches!(symbol, "general" | "cancel" | "terminate" | "link")
                    || e.key == "mxgraph.bpmn.event"
                {
                    continue;
                }
                let mut s = raw.to_owned();
                edit::set_style(&mut s, "symbol", Some(symbol));
                if matches!(symbol, "error" | "compensation") {
                    edit::set_style(&mut s, "outline", Some("eventInt"));
                }
                rows.push((
                    format!(
                        "{} · {}",
                        name("Subprocess", "عملية فرعية"),
                        name(e.en, e.ar)
                    ),
                    s,
                ));
            }
        }
        for (flag, en, ar) in [
            ("isLoopStandard", "Toggle loop", "تبديل التكرار"),
            (
                "isLoopMultiSeq",
                "Toggle sequential instances",
                "تبديل التكرار المتسلسل",
            ),
            (
                "isLoopMultiParallel",
                "Toggle parallel instances",
                "تبديل التكرار المتوازي",
            ),
            ("isLoopComp", "Toggle compensation", "تبديل التعويض"),
            (
                "isLoopSub",
                "Toggle collapsed subprocess",
                "تبديل طي العملية الفرعية",
            ),
            ("isAdHoc", "Toggle ad hoc", "تبديل الوضع المخصص"),
        ] {
            let mut s = raw.to_owned();
            let loops = ["isLoopStandard", "isLoopMultiSeq", "isLoopMultiParallel"];
            if loops.contains(&flag) {
                for k in loops {
                    edit::set_style(&mut s, k, None);
                }
            }
            edit::set_style(&mut s, flag, Some(if get(flag) == "1" { "0" } else { "1" }));
            rows.push((name(en, ar), s));
        }
        rows.push((name("Expanded subprocess","عملية فرعية موسعة"),format!("{base}shape=mxgraph.bpmn.task2;rectStyle=rounded;container=1;isLoopSub=0;verticalAlign=top;whiteSpace=wrap;")));
    }
    if current.ends_with(".data2") {
        let mut s = raw.to_owned();
        edit::set_style(
            &mut s,
            "isCollection",
            Some(if get("isCollection") == "1" { "0" } else { "1" }),
        );
        rows.push((name("Toggle collection", "تبديل مجموعة البيانات"), s));
    }
    for e in LIBRARY.iter().filter(|e| e.group == "BPMN") {
        if let Some(s) = style(e.key) {
            rows.push((name(e.en, e.ar), format!("{base}{s}")));
        }
    }
    rows.push((
        name("Data store", "مخزن بيانات"),
        format!("{base}shape=datastore;verticalLabelPosition=bottom;verticalAlign=top;"),
    ));
    rows
}
