// SPDX-License-Identifier: MPL-2.0
//! Outlines of draw.io's general, flowchart and basic shapes that depend on
//! values in the style, or that have no ECMA counterpart. The proportions and
//! the meaning of those values follow draw.io (https://github.com/jgraph/drawio),
//! which is licensed under the Apache License 2.0; see packaging/KUBERNETES-LICENSE.txt.
use super::*;

type Point = (f32, f32);

/// Draws in units of the page, from the top left corner of the shape.
struct Pen {
    b: Box2,
    path: PathBuilder,
    at: Point,
    layers: Vec<Shape>,
}

impl Pen {
    fn new(b: Box2) -> Self {
        Self {
            b,
            path: PathBuilder::new(),
            at: (0., 0.),
            layers: Vec::new(),
        }
    }

    fn from(&mut self, x: f32, y: f32) -> &mut Self {
        self.path.move_to(self.b.x + x, self.b.y + y);
        self.at = (x, y);
        self
    }

    fn to(&mut self, x: f32, y: f32) -> &mut Self {
        self.path.line_to(self.b.x + x, self.b.y + y);
        self.at = (x, y);
        self
    }

    fn quad(&mut self, c: Point, x: f32, y: f32) -> &mut Self {
        let (ox, oy) = (self.b.x, self.b.y);
        self.path.quad_to(ox + c.0, oy + c.1, ox + x, oy + y);
        self.at = (x, y);
        self
    }

    fn cubic(&mut self, c: Point, d: Point, x: f32, y: f32) -> &mut Self {
        let (ox, oy) = (self.b.x, self.b.y);
        self.path
            .cubic_to(ox + c.0, oy + c.1, ox + d.0, oy + d.1, ox + x, oy + y);
        self.at = (x, y);
        self
    }

    /// A quarter of an ellipse whose tangents meet at `c`.
    fn turn(&mut self, c: Point, x: f32, y: f32) -> &mut Self {
        const K: f32 = 0.552_284_8;
        let (u, v) = self.at;
        self.cubic(
            (u + (c.0 - u) * K, v + (c.1 - v) * K),
            (x + (c.0 - x) * K, y + (c.1 - y) * K),
            x,
            y,
        )
    }

    /// A part of an ellipse. Angles are parts of a full turn from the top,
    /// clockwise when `to` is the larger one.
    fn arc(&mut self, c: Point, r: Point, from: f32, to: f32) -> &mut Self {
        use std::f32::consts::TAU;
        let steps = ((to - from).abs() * 4.).ceil().clamp(1., 8.);
        let step = (to - from) / steps * TAU;
        let k = 4. / 3. * (step / 4.).tan();
        for i in 0..steps as usize {
            let (s, t) = (
                from * TAU + step * i as f32,
                from * TAU + step * (i + 1) as f32,
            );
            let (ss, sc) = s.sin_cos();
            let (ts, tc) = t.sin_cos();
            self.cubic(
                (c.0 + r.0 * (ss + k * sc), c.1 - r.1 * (sc - k * ss)),
                (c.0 + r.0 * (ts - k * tc), c.1 - r.1 * (tc + k * ts)),
                c.0 + r.0 * ts,
                c.1 - r.1 * tc,
            );
        }
        self
    }

    fn close(&mut self) -> &mut Self {
        self.path.close();
        self
    }

    /// A closed outline with corners cut to curves.
    fn poly(&mut self, points: &[Point], radius: f32) -> &mut Self {
        self.trace(points, radius, true)
    }

    fn trace(&mut self, points: &[Point], radius: f32, closed: bool) -> &mut Self {
        let n = points.len();
        for (i, &(x, y)) in points.iter().enumerate() {
            if radius <= 0. || !closed && (i == 0 || i + 1 == n) {
                if i == 0 {
                    self.from(x, y);
                } else {
                    self.to(x, y);
                }
                continue;
            }
            let toward = |(u, v): Point| {
                let len = (u - x).hypot(v - y);
                let t = if len > 0. {
                    (radius / len).clamp(0., 0.5)
                } else {
                    0.
                };
                (x + (u - x) * t, y + (v - y) * t)
            };
            let start = toward(points[(i + n - 1) % n]);
            let end = toward(points[(i + 1) % n]);
            if i == 0 {
                self.from(start.0, start.1);
            } else {
                self.to(start.0, start.1);
            }
            self.quad((x, y), end.0, end.1);
        }
        if closed {
            self.close();
        }
        self
    }

    fn oval(&mut self, x: f32, y: f32, w: f32, h: f32) -> &mut Self {
        let (rx, ry) = (w / 2., h / 2.);
        self.from(x + rx, y)
            .arc((x + rx, y + ry), (rx, ry), 0., 1.)
            .close()
    }

    fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32) -> &mut Self {
        let r = r.clamp(0., (w / 2.).min(h / 2.).max(0.));
        if r == 0. {
            return self.poly(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)], 0.);
        }
        let (u, v) = (x + w, y + h);
        self.from(x + r, y)
            .to(u - r, y)
            .turn((u, y), u, y + r)
            .to(u, v - r)
            .turn((u, v), u - r, v)
            .to(x + r, v)
            .turn((x, v), x, v - r)
            .to(x, y + r)
            .turn((x, y), x + r, y)
            .close()
    }

    fn layer(&mut self, rule: FillRule, fill: bool, stroke: bool) {
        let path = std::mem::replace(&mut self.path, PathBuilder::new());
        // Nothing is left of a part when the shape is too small for it.
        if let Some(path) = path.finish() {
            self.layers.push(Shape {
                role: PresetPathFill::Normal,
                rule,
                path,
                fill: fill.then_some(Fill::Solid([213, 232, 250, 255])),
                stroke: stroke.then(Stroke::default),
            });
        }
    }

    fn fill(&mut self) {
        self.layer(FillRule::Winding, true, true);
    }

    /// With the inner outlines left open.
    fn fill_ring(&mut self) {
        self.layer(FillRule::EvenOdd, true, true);
    }

    fn face(&mut self) {
        self.layer(FillRule::Winding, true, false);
    }

    fn stroke(&mut self) {
        self.layer(FillRule::Winding, false, true);
    }

    fn preset(&mut self, name: &str, b: Box2) -> Result<()> {
        self.layers.extend(preset(name, b, &[])?);
        Ok(())
    }
}

/// The usual height of the head of a lifeline.
pub(crate) const LIFELINE_HEAD: f32 = 40.;

/// Shapes that are drawn here. Several names stand for the same shape.
pub(crate) const NAMES: &[&str] = &[
    "actor",
    "card",
    "collate",
    "corner",
    "cross",
    "crossbar",
    "cube",
    "curlyBracket",
    "dataStorage",
    "datastore",
    "delay",
    "display",
    "doubleArrow",
    "doubleEllipse",
    "ext",
    "internalStorage",
    "line",
    "lineEllipse",
    "loopLimit",
    "manualInput",
    "offPageConnector",
    "or",
    "orEllipse",
    "singleArrow",
    "sortShape",
    "step",
    "sumEllipse",
    "switch",
    "tape",
    "tapeData",
    "tee",
    "waypoint",
    "startState",
    "mxgraph.basic.indent",
    "seqDatabase",
    "umlLifeline",
    "wedgeCallout",
    "xor",
    "mxgraph.arrows2.twoWayArrow",
    "mxgraph.arrows2.stylisedArrow",
    "mxgraph.arrows2.sharpArrow",
    "mxgraph.infographic.ribbonSimple",
    "mxgraph.infographic.flag",
    "mxgraph.infographic.barCallout",
    "mxgraph.signs.safety.no_entry",
    "mxgraph.signs.safety.high_voltage_1",
    "mxgraph.signs.safety.store_right_up_1",
    "mxgraph.signs.safety.fragile",
    "mxgraph.arrows2.arrow",
    "mxgraph.flowchart.annotation_1",
    "mxgraph.flowchart.annotation_2",
    "mxgraph.flowchart.card",
    "mxgraph.flowchart.collate",
    "mxgraph.flowchart.database",
    "mxgraph.flowchart.direct_data",
    "mxgraph.flowchart.display",
    "mxgraph.flowchart.document",
    "mxgraph.flowchart.document2",
    "mxgraph.flowchart.extract_or_measurement",
    "mxgraph.flowchart.internal_storage",
    "mxgraph.flowchart.loop_limit",
    "mxgraph.flowchart.manual_operation",
    "mxgraph.flowchart.merge_or_storage",
    "mxgraph.flowchart.multi-document",
    "mxgraph.flowchart.off-page_reference",
    // What earlier versions of Rosoom called it.
    "mxgraph.flowchart.off_page_connector",
    "mxgraph.flowchart.on-page_reference",
    "mxgraph.flowchart.or",
    "mxgraph.flowchart.or_2",
    "mxgraph.flowchart.paper_tape",
    "mxgraph.flowchart.parallel_mode",
    "mxgraph.flowchart.predefined_process",
    "mxgraph.flowchart.process",
    "mxgraph.flowchart.sequential_data",
    "mxgraph.flowchart.sort",
    "mxgraph.flowchart.start_1",
    "mxgraph.flowchart.start_2",
    "mxgraph.flowchart.stored_data",
    "mxgraph.flowchart.summing_function",
    "mxgraph.flowchart.summing_junction",
    "mxgraph.flowchart.transfer",
    "mxgraph.basic.4_point_star",
    "mxgraph.basic.4_point_star_2",
    "mxgraph.basic.6_point_star",
    "mxgraph.basic.8_point_star",
    "mxgraph.basic.acute_triangle",
    "mxgraph.basic.arc",
    "mxgraph.basic.banner",
    "mxgraph.basic.cloud_callout",
    "mxgraph.basic.cloud_rect",
    "mxgraph.basic.cone",
    "mxgraph.basic.cone2",
    "mxgraph.basic.corner_round_rect",
    "mxgraph.basic.cross",
    "mxgraph.basic.cross2",
    "mxgraph.basic.diag_round_rect",
    "mxgraph.basic.diag_snip_rect",
    "mxgraph.basic.diag_stripe",
    "mxgraph.basic.document",
    "mxgraph.basic.donut",
    "mxgraph.basic.drop",
    "mxgraph.basic.flash",
    "mxgraph.basic.frame",
    "mxgraph.basic.frame_corner",
    "mxgraph.basic.half_circle",
    "mxgraph.basic.heart",
    "mxgraph.basic.isocube",
    "mxgraph.basic.layered_rect",
    "mxgraph.basic.loud_callout",
    "mxgraph.basic.moon",
    "mxgraph.basic.no_symbol",
    "mxgraph.basic.obtuse_triangle",
    "mxgraph.basic.octagon",
    "mxgraph.basic.octagon2",
    "mxgraph.basic.orthogonal_triangle",
    "mxgraph.basic.oval_callout",
    "mxgraph.basic.parallelepiped",
    "mxgraph.basic.partConcEllipse",
    "mxgraph.basic.pentagon",
    "mxgraph.basic.pie",
    "mxgraph.basic.plaque",
    "mxgraph.basic.plaque_frame",
    "mxgraph.basic.pointed_oval",
    "mxgraph.basic.polygon",
    "mxgraph.basic.pyramid",
    "mxgraph.basic.rectCallout",
    "mxgraph.basic.rectangular_callout",
    "mxgraph.basic.roundRectCallout",
    "mxgraph.basic.rounded_frame",
    "mxgraph.basic.rounded_rectangular_callout",
    "mxgraph.basic.smiley",
    "mxgraph.basic.sun",
    "mxgraph.basic.three_corner_round_rect",
    "mxgraph.basic.tick",
    "mxgraph.basic.trapezoid",
    "mxgraph.basic.wave",
    "mxgraph.basic.wave2",
    "mxgraph.basic.x",
];

/// The outline and the room for the label, or None for a shape that is drawn
/// elsewhere or not known at all.
pub(crate) fn draw<'a>(
    key: &str,
    raw: &str,
    get: &dyn Fn(&str) -> Option<&'a str>,
    b: Box2,
) -> Result<Option<PresetGeometry>> {
    let (w, h) = (b.w, b.h);
    let short = w.min(h);
    let on = |name: &str| get(name).is_some_and(|v| v != "0");
    let num = |name: &str, d: f32| {
        get(name)
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|x| x.is_finite())
            .unwrap_or(d)
    };
    let part = |name: &str, d: f32| num(name, d).clamp(0., 1.);
    // Corners of outlines and those of a rectangle have their own defaults.
    let bend = if on("rounded") {
        (num("arcSize", 20.) / 2.).max(0.)
    } else {
        0.
    };
    let corner = |w: f32, h: f32, d: f32| {
        if get("absoluteArcSize") == Some("1") {
            num("arcSize", 20.) / 2.
        } else {
            w.min(h) * num("arcSize", d) / 100.
        }
    };
    let bounded = on("boundedLbl");
    let line_width = num("strokeWidth", 1.).clamp(0., 512.);
    let mut text = b;
    let mut p = Pen::new(b);
    let name = key
        .strip_prefix("mxgraph.flowchart.")
        .or_else(|| key.strip_prefix("mxgraph.basic."));
    // The same word can be a different shape in another library.
    match (key, name.unwrap_or("")) {
        ("internalStorage", _) | (_, "internal_storage") => {
            let stencil = name.is_some();
            let r = if stencil {
                short * 0.07
            } else if bend > 0. {
                corner(w, h, 15.).clamp(0., short / 2.)
            } else {
                0.
            };
            let (dx, dy) = if stencil {
                (w * 0.214, h * 0.214)
            } else {
                (num("dx", 20.), num("dy", 20.))
            };
            let (dx, dy) = (dx.min(w).max(r), dy.min(h).max(r));
            p.round_rect(0., 0., w, h, r).fill();
            p.from(0., dy).to(w, dy).from(dx, 0.).to(dx, h).stroke();
        }
        ("startState", _) => p.oval(0., 0., w, h).fill(),
        ("providedRequiredInterface", _) => {
            p.from(0., h / 2.).to(w / 2., h / 2.).stroke();
            p.oval(w * 0.32, h * 0.2, w * 0.36, h * 0.6).fill();
            p.from(w / 2., 0.)
                .arc((w / 2., h / 2.), (w * 0.3, h / 2.), 0., 0.5)
                .stroke();
            p.from(w * 0.8, h / 2.).to(w, h / 2.).stroke();
        }
        ("component", _) => {
            p.round_rect(0., 0., w, h, 0.).fill();
            let d = short * 0.22;
            p.round_rect(w - 1.35 * d, d * 0.25, d, d, 0.).fill();
            for y in [0.45, 0.85] {
                p.round_rect(w - 1.5 * d, d * y, d * 0.4, d * 0.2, 0.)
                    .fill();
            }
        }
        ("module", _) => {
            let dx = num("jettyWidth", 20.).clamp(0., w * 0.45);
            let dy = num("jettyHeight", 10.).clamp(0., h * 0.3);
            p.round_rect(dx / 2., 0., w - dx / 2., h, 0.).fill();
            for y in [h * 0.3, h * 0.7] {
                p.round_rect(0., y - dy / 2., dx, dy, 0.).fill();
            }
            text = Box2::new(b.x + dx, b.y, w - dx, h);
        }
        ("folder", _) => {
            let dx = num("tabWidth", 60.).clamp(0., w * 0.8);
            let dy = num("tabHeight", 20.).clamp(0., h / 2.);
            p.poly(
                &[(0., 0.), (dx, 0.), (dx, dy), (w, dy), (w, h), (0., h)],
                0.,
            )
            .fill();
            p.from(0., dy).to(dx, dy).stroke();
            text = Box2::new(b.x, b.y + dy, w, h - dy);
        }
        ("requiredInterface", _) => {
            p.from(w, 0.)
                .arc((w, h / 2.), (w, h / 2.), 0., -0.5)
                .stroke();
        }
        ("umlDestroy", _) => {
            p.from(0., 0.).to(w, h).from(w, 0.).to(0., h).stroke();
        }
        ("endState", _) => {
            p.oval(0., 0., w, h).stroke();
            p.oval(w * 0.17, h * 0.17, w * 0.66, h * 0.66).fill();
        }
        ("process2", _) => {
            let d = num("size", 5.).clamp(0., w / 3.);
            p.round_rect(0., 0., w, h, 0.).fill();
            p.from(d, 0.).to(d, h).from(w - d, 0.).to(w - d, h).stroke();
            text = Box2::new(b.x + d, b.y, w - 2. * d, h);
        }
        ("mxgraph.basic.indent", _) => {
            let d = short * 0.3;
            p.poly(&[(0., 0.), (w, 0.), (w, h), (0., h), (d, h / 2.)], 0.)
                .fill();
            text = Box2::new(b.x + d, b.y, w - d, h);
        }
        ("mxgraph.uml25.inputPin", _) => {
            p.round_rect(0., 0., w, h, 0.).fill();
            p.from(w * 0.15, h / 2.)
                .to(w * 0.85, h / 2.)
                .from(w * 0.55, h / 4.)
                .to(w * 0.85, h / 2.)
                .to(w * 0.55, h * 0.75)
                .stroke();
        }
        (
            "umlState"
            | "mxgraph.uml25.action"
            | "mxgraph.uml25.actionParams"
            | "mxgraph.uml25.behaviorAction",
            _,
        ) => {
            let r = corner(w, h, 15.).clamp(0., short / 2.);
            let d = short * 0.14;
            let inset = if key == "mxgraph.uml25.actionParams" {
                d / 2.
            } else {
                0.
            };
            p.round_rect(inset, 0., w - 2. * inset, h, r).fill();
            if inset > 0. {
                for x in [0., w - d] {
                    p.round_rect(x, (h - d) / 2., d, d, 0.).fill();
                }
            }
            if key == "mxgraph.uml25.behaviorAction"
                || get("umlStateSymbol") == Some("collapseState")
            {
                let y = h - 1.5 * d;
                p.oval(w - 4. * d, y, d, d).fill();
                p.oval(w - 2. * d, y, d, d).fill();
                p.from(w - 3. * d, h - d).to(w - 2. * d, h - d).stroke();
            }
        }
        ("seqDatabase", _) => {
            // Mermaid's icon is a square one third of the participant width.
            let side = w / 3.;
            let rx = side / 2.;
            let ry = rx / (2.5 + side / 50.);
            let bottom = side - ry;
            p.from(side, ry)
                .arc((w / 2., ry), (rx, ry), 0.75, -0.25)
                .to(side, bottom)
                .arc((w / 2., bottom), (rx, ry), 0.75, 0.25)
                .to(side * 2., ry)
                .fill();
        }
        ("umlLifeline" | "umlBoundary" | "umlEntity" | "umlControl", _) => {
            let life = key == "umlLifeline";
            // A head at the top, on request also at the bottom, and a line.
            let twice = life && get("lifelineMirror") == Some("1");
            let most = if twice { h / 2. } else { h };
            let head = if life {
                num("size", LIFELINE_HEAD).clamp(0., most)
            } else {
                h
            };
            if life {
                p.from(w / 2., head)
                    .to(w / 2., if twice { h - head } else { h })
                    .stroke();
            }
            let r = if on("rounded") {
                corner(w, head, 15.)
            } else {
                0.
            };
            for y in [0., h - head].into_iter().take(1 + usize::from(twice)) {
                match if life { get("participant") } else { Some(key) } {
                    Some("umlActor") => {
                        p.oval(w / 4., y, w / 2., head / 4.).fill();
                        p.from(w / 2., y + head / 4.).to(w / 2., y + head * 2. / 3.);
                        p.from(0., y + head / 3.).to(w, y + head / 3.);
                        p.from(0., y + head)
                            .to(w / 2., y + head * 2. / 3.)
                            .to(w, y + head)
                            .stroke();
                    }
                    Some("umlBoundary") => {
                        p.oval(w / 6., y, w * 5. / 6., head).fill();
                        p.from(0., y + head / 4.).to(0., y + head * 0.75);
                        p.from(0., y + head / 2.).to(w / 6., y + head / 2.).stroke();
                    }
                    Some("umlEntity") => {
                        p.oval(0., y, w, head).fill();
                        p.from(w / 8., y + head).to(w * 7. / 8., y + head).stroke();
                    }
                    Some("umlControl") => {
                        p.oval(0., y + head / 8., w, head * 7. / 8.).fill();
                        p.from(w * 5. / 8., y)
                            .to(w * 3. / 8., y + head / 8.)
                            .to(w * 5. / 8., y + head / 4.)
                            .stroke();
                    }
                    Some(participant) if head > 0. && participant != "umlLifeline" => {
                        // The child inherits the cell style, including size. Override
                        // its shape and let the parent orient the whole lifeline once.
                        let style =
                            format!("{raw};shape={participant};flipH=0;flipV=0;direction=east;");
                        let bounds = Box2::new(b.x, b.y + y, w, head);
                        if shapes::unknown(&style).is_none()
                            && let Ok(g) = shapes::geometry(&style, bounds)
                        {
                            p.layers.extend(g.layers);
                        } else {
                            p.round_rect(0., y, w, head, r).fill();
                        }
                    }
                    _ => p.round_rect(0., y, w, head, r).fill(),
                }
            }
            text.h = head.max(0.01);
        }
        ("cube", _) => {
            let s = num("size", 20.).clamp(0., short);
            let body = [(0., 0.), (w - s, 0.), (w, s), (w, h), (s, h), (0., h - s)];
            p.poly(&body, 0.).fill();
            // setFillAlpha replaces fillOpacity, but the canvas still applies opacity.
            let opacity = num("opacity", 100.).clamp(0., 100.) / 100.;
            for (name, points) in [
                ("darkOpacity", [(0., 0.), (w - s, 0.), (w, s), (s, s)]),
                ("darkOpacity2", [(0., 0.), (s, s), (s, h), (0., h - s)]),
            ] {
                let shade = num(name, 0.).clamp(-1., 1.);
                if shade != 0. {
                    let channel = if shade < 0. { 255 } else { 0 };
                    let alpha = (255. * opacity * shade.abs()).round() as u8;
                    p.poly(&points, 0.).face();
                    if let Some(face) = p.layers.last_mut() {
                        face.role = if shade < 0. {
                            PresetPathFill::Lighten
                        } else {
                            PresetPathFill::Darken
                        };
                        face.fill = Some(Fill::Solid([channel, channel, channel, alpha]));
                    }
                }
            }
            p.from(s, h).to(s, s).to(0., 0.);
            p.from(s, s).to(w, s).stroke();
            if bounded {
                text = Box2::new(b.x + s, b.y + s, w - s, h - s);
            }
        }
        ("step", _) => {
            let s = if on("fixedSize") {
                num("size", 20.).clamp(0., w)
            } else {
                w * part("size", 0.2)
            };
            let points = [
                (0., 0.),
                (w - s, 0.),
                (w, h / 2.),
                (w - s, h),
                (0., h),
                (s, h / 2.),
            ];
            p.poly(&points, bend).fill();
            text.x += s / 2.;
            text.w -= s;
        }
        ("tape", _) | (_, "paper_tape") => {
            let d = h * part("size", if name.is_some() { 0.19 } else { 0.4 });
            let (up, down) = (d * 1.4, d * -0.4);
            p.from(0., d / 2.)
                .quad((w / 4., up), w / 2., d / 2.)
                .quad((w * 0.75, down), w, d / 2.)
                .to(w, h - d / 2.)
                .quad((w * 0.75, h - up), w / 2., h - d / 2.)
                .quad((w / 4., h - down), 0., h - d / 2.)
                .close()
                .fill();
        }
        ("card", _) => {
            let s = num("size", 30.).clamp(0., short);
            p.poly(&[(s, 0.), (w, 0.), (w, h), (0., h), (0., s)], bend)
                .fill();
        }
        (_, "card") => {
            let (u, v) = (w * 0.194, h / 3.);
            p.poly(&[(u, 0.), (w, 0.), (w, h), (0., h), (0., v)], 0.)
                .fill();
        }
        ("wedgeCallout", _) => {
            // The tip is given from the middle, in parts of the size.
            let (tx, ty) = (num("tipX", -0.25), num("tipY", 1.));
            let (tx, ty) = (tx.clamp(-100., 100.) * w, ty.clamp(-100., 100.) * h);
            let tip = (w / 2. + tx, h / 2. + ty);
            let mut points = vec![(0., 0.), (w, 0.), (w, h), (0., h)];
            let base = num("base", 20.).max(0.);
            // Where the tail starts: around this place on a side that long.
            let foot = |middle: f32, len: f32| {
                let r = bend.min(len / 2.);
                let half = base.min(len - 2. * r) / 2.;
                let at = middle.clamp(r + half, (len - r - half).max(r + half));
                (at - half, at + half)
            };
            if tx.abs() > w / 2. || ty.abs() > h / 2. {
                if tx.abs() * h >= ty.abs() * w {
                    let (a, z) = foot(h / 2. + w / 2. * ty / tx.abs(), h);
                    if tx > 0. {
                        points.splice(2..2, [(w, a), tip, (w, z)]);
                    } else {
                        points.extend([(0., z), tip, (0., a)]);
                    }
                } else {
                    let (a, z) = foot(w / 2. + h / 2. * tx / ty.abs(), w);
                    if ty > 0. {
                        points.splice(3..3, [(z, h), tip, (a, h)]);
                    } else {
                        points.splice(1..1, [(a, 0.), tip, (z, 0.)]);
                    }
                }
            }
            if bend > 0. {
                // Only the corners are round, the tail stays sharp.
                let r = bend.min(short / 2.);
                let corners = [(0., 0.), (w, 0.), (w, h), (0., h)];
                for (i, q) in points.iter().enumerate() {
                    let Some(c) = corners.iter().position(|c| c == q) else {
                        p.to(q.0, q.1);
                        continue;
                    };
                    let (from, to) = [
                        ((0., r), (r, 0.)),
                        ((w - r, 0.), (w, r)),
                        ((w, h - r), (w - r, h)),
                        ((r, h), (0., h - r)),
                    ][c];
                    if i == 0 {
                        p.from(from.0, from.1);
                    } else {
                        p.to(from.0, from.1);
                    }
                    p.turn(*q, to.0, to.1);
                }
                p.close().fill();
            } else {
                p.poly(&points, 0.).fill();
            }
        }
        ("xor", _) => {
            p.from(0., 0.)
                .quad((w, 0.), w, h / 2.)
                .quad((w, h), 0., h)
                .quad((w / 2., h / 2.), 0., 0.)
                .close()
                .fill();
        }
        // The one of the general library is a logic gate.
        ("or", _) => {
            p.from(0., 0.)
                .quad((w, 0.), w, h / 2.)
                .quad((w, h), 0., h)
                .close()
                .fill();
        }
        ("dataStorage", _) => {
            let s = if on("fixedSize") {
                num("size", 20.).clamp(0., w)
            } else {
                w * part("size", 0.1)
            };
            p.from(s, 0.)
                .to(w, 0.)
                .quad((w - 2. * s, h / 2.), w, h)
                .to(s, h)
                .quad((-s, h / 2.), s, 0.)
                .close()
                .fill();
        }
        ("doubleEllipse", _) => {
            let usual = (3. + line_width).min(w / 5.).min(h / 5.);
            let m = num("margin", usual).clamp(0., short / 2.);
            p.oval(0., 0., w, h).fill();
            p.oval(m, m, w - 2. * m, h - 2. * m).stroke();
        }
        ("ext", _) => {
            let round = |w: f32, h: f32| {
                if bend > 0. { corner(w, h, 15.) } else { 0. }
            };
            p.round_rect(0., 0., w, h, round(w, h)).fill();
            if on("double") || get("shape") == Some("mxgraph.er.weak_entity") {
                let m = (line_width + 1.).max(2.) + num("margin", 0.);
                let (u, v) = (w - 2. * m, h - 2. * m);
                if m >= 0. && u > 0. && v > 0. {
                    p.round_rect(m, m, u, v, round(u, v)).fill();
                    text = Box2::new(b.x + m, b.y + m, u, v);
                }
            }
        }
        ("tapeData", _) | (_, "sequential_data") => {
            p.oval(0., 0., w, h).fill();
            p.from(w / 2., h).to(w, h).stroke();
        }
        ("manualInput", _) => {
            let s = num("size", 30.).clamp(0., h);
            p.poly(&[(0., h), (0., s), (w, 0.), (w, h)], bend).fill();
            if bounded {
                text.y += s;
                text.h -= s;
            }
        }
        ("loopLimit", _) | (_, "loop_limit") => {
            let (s, t) = if name.is_some() {
                (w * 0.194, h / 3.)
            } else {
                let s = num("size", 20.).clamp(0., h.min(w / 2.));
                (s, s * 0.8)
            };
            let points = [(s, 0.), (w - s, 0.), (w, t), (w, h), (0., h), (0., t)];
            p.poly(&points, bend).fill();
        }
        ("offPageConnector", _) | (_, "off-page_reference" | "off_page_connector") => {
            let usual = match name {
                None => 0.375,
                Some("off_page_connector") => 0.2,
                _ => 0.5,
            };
            let s = h * part("size", usual);
            let points = [(0., 0.), (w, 0.), (w, h - s), (w / 2., h), (0., h - s)];
            p.poly(&points, bend).fill();
        }
        ("delay", _) => {
            let r = w.min(h / 2.);
            p.from(0., 0.)
                .to(w - r, 0.)
                .quad((w, 0.), w, h / 2.)
                .quad((w, h), w - r, h)
                .to(0., h)
                .close()
                .fill();
        }
        ("display", _) | (_, "display") => {
            let r = w.min(h / 2.);
            let s = w * num("size", if name.is_some() { 0.4 } else { 0.25 }).max(0.);
            let s = s.min(w - r);
            if name.is_some() {
                p.from(0., h / 2.).quad((s * 0.4, h * 0.13), s, 0.);
            } else {
                p.from(0., h / 2.).to(s, 0.);
            }
            p.to(w - r, 0.)
                .quad((w, 0.), w, h / 2.)
                .quad((w, h), w - r, h)
                .to(s, h);
            if name.is_some() {
                p.quad((s * 0.4, h * 0.87), 0., h / 2.);
            }
            p.close().fill();
        }
        ("singleArrow" | "doubleArrow", _) => {
            let a = h * (1. - part("arrowWidth", 0.3)) / 2.;
            let z = h - a;
            let s = w * part("arrowSize", 0.2);
            let head = [(w - s, a), (w - s, 0.), (w, h / 2.), (w - s, h), (w - s, z)];
            let mut points = head.to_vec();
            if key == "singleArrow" {
                points.extend([(0., z), (0., a)]);
            } else {
                points.extend([(s, z), (s, h), (0., h / 2.), (s, 0.), (s, a)]);
            }
            p.poly(&points, bend).fill();
        }
        ("mxgraph.signs.safety.no_entry", _) => {
            p.oval(0., 0., w, h)
                .round_rect(w * 0.097, h * 0.417, w * 0.807, h * 0.165, 0.)
                .fill_ring();
        }
        ("mxgraph.signs.safety.store_right_up_1", _) => {
            for x in [w * 0.26, w * 0.74] {
                let a = w * 0.09;
                let y = h * 0.235;
                p.poly(
                    &[
                        (x, 0.),
                        (x + 0.2 * w, y),
                        (x + a, y),
                        (x + a, 0.826 * h),
                        (x - a, 0.826 * h),
                        (x - a, y),
                        (x - 0.2 * w, y),
                    ],
                    0.,
                )
                .fill();
            }
            p.round_rect(0., 0.873 * h, w, 0.127 * h, 0.).fill();
        }
        ("mxgraph.signs.safety.high_voltage_1", _) => {
            p.poly(
                &[
                    (0.51 * w, 0.),
                    (0., 0.63 * h),
                    (0.716 * w, 0.51 * h),
                    (0.53 * w, 0.855 * h),
                    (0.41 * w, 0.806 * h),
                    (0.47 * w, h),
                    (0.75 * w, 0.838 * h),
                    (0.58 * w, 0.858 * h),
                    (w, 0.403 * h),
                    (0.236 * w, 0.522 * h),
                    (0.79 * w, 0.),
                ],
                0.,
            )
            .fill();
        }
        ("mxgraph.signs.safety.fragile", _) => {
            p.from(0.05 * w, 0.)
                .to(0.95 * w, 0.)
                .to(w, 0.37 * h)
                .quad((w, 0.68 * h), 0.56 * w, 0.71 * h)
                .to(0.56 * w, 0.905 * h)
                .to(0.94 * w, 0.905 * h)
                .to(0.94 * w, h)
                .to(0.05 * w, h)
                .to(0.05 * w, 0.905 * h)
                .to(0.44 * w, 0.905 * h)
                .to(0.44 * w, 0.71 * h)
                .quad((0., 0.68 * h), 0., 0.37 * h)
                .close()
                .fill();
        }
        ("mxgraph.infographic.flag" | "mxgraph.infographic.barCallout", _) => {
            let flag = key.ends_with(".flag");
            let x = num("dx", if flag { 30. } else { 100. }).clamp(0., w);
            let d = num("dy", if flag { 20. } else { 30. }).clamp(0., h);
            let (l, m, r) = if flag {
                (0., x / 2., x)
            } else {
                ((x - d * 0.35).max(0.), x, (x + d * 0.35).min(w))
            };
            p.poly(
                &[
                    (0., 0.),
                    (w, 0.),
                    (w, h - d),
                    (r, h - d),
                    (m, h),
                    (l, h - d),
                    (0., h - d),
                ],
                0.,
            )
            .fill();
            if flag {
                p.poly(&[(0., 0.), (x, 0.), (x, h - d), (m, h), (0., h - d)], 0.)
                    .face();
            }
        }
        ("mxgraph.infographic.ribbonSimple", _) => {
            let tail = num("notch1", 20.).clamp(0., w);
            let tip = w - num("notch2", 20.).clamp(0., w);
            p.poly(
                &[
                    (0., h),
                    (tail, h / 2.),
                    (0., 0.),
                    (tip, 0.),
                    (w, h / 2.),
                    (tip, h),
                ],
                0.,
            )
            .fill();
        }
        ("mxgraph.arrows2.twoWayArrow", _) => {
            let a = h / 2. * part("dy", 0.5);
            let s = num("dx", 0.5).clamp(0., w / 2.);
            p.poly(
                &[
                    (s, a),
                    (w - s, a),
                    (w - s, 0.),
                    (w, h / 2.),
                    (w - s, h),
                    (w - s, h - a),
                    (s, h - a),
                    (s, h),
                    (0., h / 2.),
                    (s, 0.),
                ],
                0.,
            )
            .fill();
        }
        ("mxgraph.arrows2.stylisedArrow" | "mxgraph.arrows2.sharpArrow", _) => {
            let sharp = key.ends_with(".sharpArrow");
            let x = w - num(if sharp { "dx1" } else { "dx" }, 0.5).clamp(0., w);
            let gap = part(if sharp { "dy1" } else { "dy" }, 0.5);
            let y = h / 2. * gap;
            let tail = if sharp {
                y
            } else {
                h / 2. * part("feather", 0.5)
            };
            let notch = num("notch", 0.).clamp(0., w);
            let edge = num("dx2", 0.5).clamp(0., w);
            let inner = (x - if sharp { edge * gap } else { 10. }).max(0.);
            let outer = if sharp { w - edge } else { inner };
            p.poly(
                &[
                    (0., tail),
                    (x, y),
                    (inner, 0.),
                    (outer, 0.),
                    (w, h / 2.),
                    (outer, h),
                    (inner, h),
                    (x, h - y),
                    (0., h - tail),
                    (notch, h / 2.),
                ],
                0.,
            )
            .fill();
        }
        ("mxgraph.arrows2.arrow", _) | (_, "transfer") => {
            let stencil = name.is_some();
            let a = h / 2. * part("dy", if stencil { 0.572 } else { 0.6 });
            let s = num("dx", if stencil { w * 0.395 } else { 40. }).clamp(0., w);
            let notch = num("notch", 0.).clamp(0., w);
            let points = [
                (0., a),
                (w - s, a),
                (w - s, 0.),
                (w, h / 2.),
                (w - s, h),
                (w - s, h - a),
                (0., h - a),
                (notch, h / 2.),
            ];
            let count = if notch > 0. { 8 } else { 7 };
            p.poly(&points[..count], 0.).fill();
        }
        ("actor", _) => {
            // A head on shoulders.
            let (neck, half) = (h * 0.4, w / 3.);
            p.from(0., h)
                .cubic((0., h * 0.6), (0., neck), w / 2., neck)
                .cubic((w / 2. - half, neck), (w / 2. - half, 0.), w / 2., 0.)
                .cubic((w / 2. + half, 0.), (w / 2. + half, neck), w / 2., neck)
                .cubic((w, neck), (w, h * 0.6), w, h)
                .close()
                .fill();
        }
        ("cross", _) | (_, "cross" | "cross2") => {
            // Half the width of its bars.
            let (u, v) = match name {
                None => [short * part("size", 0.2) / 2.; 2].into(),
                Some("cross") => (w * 0.153, h * 0.153),
                _ => [num("dx", 15.).clamp(0., short / 2.); 2].into(),
            };
            let (l, r) = (w / 2. - u, w / 2. + u);
            let (t, d) = (h / 2. - v, h / 2. + v);
            let points = [
                (0., t),
                (l, t),
                (l, 0.),
                (r, 0.),
                (r, t),
                (w, t),
                (w, d),
                (r, d),
                (r, h),
                (l, h),
                (l, d),
                (0., d),
            ];
            p.poly(&points, 0.).fill();
        }
        ("corner" | "tee", _) => {
            let s = num("dx", 20.).clamp(0., w);
            let t = num("dy", 20.).clamp(0., h);
            let mut points = vec![(0., 0.), (w, 0.), (w, t)];
            if key == "corner" {
                points.extend([(s, t), (s, h), (0., h)]);
            } else {
                let (l, r) = ((w - s) / 2., (w + s) / 2.);
                points.extend([(r, t), (r, h), (l, h), (l, t), (0., t)]);
            }
            p.poly(&points, bend).fill();
        }
        ("datastore", _) => {
            // Thicker lines need more room between the disks.
            let t = ((h / 8.).round() + line_width - 1.).clamp(0., h / 2.);
            p.from(0., t)
                .cubic((0., -t / 3.), (w, -t / 3.), w, t)
                .to(w, h - t)
                .cubic((w, h + t / 3.), (0., h + t / 3.), 0., h - t)
                .close()
                .fill();
            for y in [t, t * 1.5, t * 2.] {
                p.from(0., y).cubic((0., y + t), (w, y + t), w, y);
            }
            p.stroke();
            let top = (2.5 * t).min(h * 0.9);
            text.y += top;
            text.h -= top;
        }
        (_, "database") => {
            let r = h / 6.;
            let c = (w / 2., r);
            p.from(0., r)
                .arc(c, (w / 2., r), -0.25, 0.25)
                .to(w, h - r)
                .arc((w / 2., h - r), (w / 2., r), 0.25, 0.75)
                .close()
                .fill();
            p.from(0., r).arc(c, (w / 2., r), 0.75, 0.25).stroke();
        }
        ("orEllipse", _) | (_, "or_2" | "summing_function") => {
            p.oval(0., 0., w, h).fill();
            p.from(0., h / 2.).to(w, h / 2.);
            p.from(w / 2., 0.).to(w / 2., h).stroke();
        }
        ("sumEllipse", _) | (_, "or" | "summing_junction") => {
            let (u, v) = (w * 0.145, h * 0.145);
            p.oval(0., 0., w, h).fill();
            p.from(u, v).to(w - u, h - v);
            p.from(w - u, v).to(u, h - v).stroke();
        }
        ("lineEllipse", _) => {
            p.oval(0., 0., w, h).fill();
            if get("line") == Some("vertical") {
                p.from(w / 2., 0.).to(w / 2., h).stroke();
            } else {
                p.from(0., h / 2.).to(w, h / 2.).stroke();
            }
        }
        ("sortShape", _) | (_, "sort") => {
            let r = if name.is_some() { short * 0.03 } else { 0. };
            p.poly(&[(w / 2., 0.), (w, h / 2.), (w / 2., h), (0., h / 2.)], r)
                .fill();
            p.from(0., h / 2.).to(w, h / 2.).stroke();
        }
        ("collate", _) | (_, "collate") => {
            p.poly(&[(0., 0.), (w, 0.), (w / 2., h / 2.)], 0.);
            p.poly(&[(0., h), (w, h), (w / 2., h / 2.)], 0.).fill();
        }
        ("switch", _) => {
            let c = (w / 2., h / 2.);
            p.from(0., 0.)
                .quad(c, w, 0.)
                .quad(c, w, h)
                .quad(c, 0., h)
                .quad(c, 0., 0.)
                .close()
                .fill();
        }
        ("curlyBracket", _) => {
            let s = w * part("size", 0.5);
            let m = h / 2.;
            let points = [(w, 0.), (s, 0.), (s, m), (0., m), (s, m), (s, h), (w, h)];
            p.trace(&points, bend, false).stroke();
        }
        ("line", _) => p.from(0., h / 2.).to(w, h / 2.).stroke(),
        ("crossbar", _) => {
            p.from(0., 0.).to(0., h).from(w, 0.).to(w, h);
            p.from(0., h / 2.).to(w, h / 2.).stroke();
        }
        ("waypoint", _) => {
            let s = (num("size", 6.) - 2.).clamp(0.1, short.max(0.1));
            p.oval((w - s) / 2., (h - s) / 2., s, s).fill();
        }
        (_, "annotation_1") => {
            p.trace(&[(w, 0.), (0., 0.), (0., h), (w, h)], 0., false)
                .stroke();
        }
        (_, "annotation_2") => {
            let m = w / 2.;
            p.trace(&[(w, 0.), (m, 0.), (m, h), (w, h)], 0., false);
            p.from(0., h / 2.).to(m, h / 2.).stroke();
        }
        (_, "direct_data") => {
            let r = w * 0.092;
            let (c, d) = ((r, h / 2.), (w - r, h / 2.));
            p.from(r, 0.)
                .to(w - r, 0.)
                .arc(d, (r, h / 2.), 0., 0.5)
                .to(r, h)
                .arc(c, (r, h / 2.), 0.5, 1.)
                .close()
                .fill();
            p.from(w - r, 0.).arc(d, (r, h / 2.), 0., -0.5).stroke();
            text.x += r;
            text.w -= 3. * r;
        }
        (_, "document") if key.starts_with("mxgraph.flowchart.") => {
            page(&mut p, (0., 0.), w, h, h * 0.19);
        }
        (_, "document2") => {
            let wave = h * part("size", 0.25);
            page(&mut p, (0., 0.), w, h, wave);
            if bounded {
                text.h -= wave;
            }
        }
        (_, "multi-document") => {
            // Only what the sheets in front leave visible of those behind.
            let (dx, dy) = (w * 0.057, h * 0.083);
            let (sw, sh) = (w - 2. * dx, h - 2. * dy);
            let wave = sh * 0.23;
            page(&mut p, (0., 2. * dy), sw, sh, wave);
            for i in [1., 2.] {
                let (x, y) = (dx * i, dy * (2. - i));
                let end = y + sh - wave / 2.;
                p.poly(
                    &[
                        (x, y + dy),
                        (x, y),
                        (x + sw, y),
                        (x + sw, end),
                        (x + sw - dx, end),
                        (x + sw - dx, y + dy),
                    ],
                    0.,
                )
                .fill();
            }
            if bounded {
                text = Box2::new(b.x, b.y + 2. * dy, sw, sh - wave / 2.);
            }
        }
        (_, "extract_or_measurement") => {
            p.poly(&[(0., h), (w / 2., 0.), (w, h)], short * 0.06)
                .fill();
        }
        (_, "merge_or_storage") => {
            p.poly(&[(0., 0.), (w, 0.), (w / 2., h)], short * 0.06)
                .fill();
        }
        (_, "manual_operation") => {
            let s = w * 0.194;
            p.poly(&[(0., 0.), (w, 0.), (w - s, h), (s, h)], short * 0.08)
                .fill();
            text.x += s / 2.;
            text.w -= s;
        }
        (_, "on-page_reference" | "start_1" | "start_2") => p.oval(0., 0., w, h).fill(),
        (_, "parallel_mode") => {
            for x in [0.287, 0.5, 0.713] {
                let (x, y, r, s) = (w * x, h / 2., w * 0.053, h * 0.125);
                p.poly(&[(x, y - s), (x + r, y), (x, y + s), (x - r, y)], 0.);
            }
            p.fill();
            p.from(0., 0.).to(w, 0.).from(0., h).to(w, h).stroke();
        }
        (_, "process" | "predefined_process") => {
            p.round_rect(0., 0., w, h, short * 0.06).fill();
            if name == Some("predefined_process") {
                let s = w * 0.143;
                p.from(s, 0.).to(s, h).from(w - s, 0.).to(w - s, h).stroke();
                text.x += s;
                text.w -= 2. * s;
            }
        }
        (_, "stored_data") => {
            let r = w * 0.104;
            p.from(r, 0.)
                .to(w, 0.)
                .arc((w, h / 2.), (r, h / 2.), 0., -0.5)
                .to(r, h)
                .arc((r, h / 2.), (r, h / 2.), 0.5, 1.)
                .close()
                .fill();
        }
        (_, "4_point_star" | "4_point_star_2") => {
            let d = part("dx", 0.8) / 2.;
            star(&mut p, w, h, &[(0.5, 0.), (1. - d, d)]);
        }
        (_, "6_point_star") => {
            let points = [
                (0.24, 0.342),
                (0.24, 0.),
                (0.5, 0.17),
                (0.76, 0.),
                (0.76, 0.342),
                (1., 0.5),
                (0.76, 0.658),
                (0.76, 1.),
                (0.5, 0.83),
                (0.24, 1.),
                (0.24, 0.658),
                (0., 0.5),
            ];
            p.poly(&points.map(|(x, y)| (x * w, y * h)), 0.).fill();
        }
        (_, "8_point_star") => {
            let (a, c) = (7. / 24., 5. / 24.);
            star(
                &mut p,
                w,
                h,
                &[(0.5, c), (1. - a, 0.), (1. - a, a), (1., a)],
            );
        }
        (_, "banner") => {
            // A ribbon folded behind its middle part.
            let left = [
                (0.5, 0.),
                (0.266, 0.),
                (0.266, 0.2),
                (0., 0.2),
                (0.135, 0.6),
                (0., 1.),
                (0.42, 1.),
                (0.42, 0.8),
            ];
            let mut points = left.map(|(x, y)| (x * w, y * h)).to_vec();
            points.extend(left[1..].iter().rev().map(|(x, y)| (w - x * w, y * h)));
            p.poly(&points, 0.).fill();
            for side in [1., -1.] {
                let x = |v: f32| w / 2. + side * v * w;
                p.from(x(0.234), h * 0.2)
                    .to(x(0.234), h * 0.8)
                    .to(x(0.08), h * 0.8);
                p.from(x(0.234), h * 0.8).to(x(0.08), h);
            }
            p.stroke();
            text.x += w * 0.266;
            text.w *= 0.468;
            text.h *= 0.8;
        }
        (_, "cloud_callout") => {
            p.preset("cloud", Box2::new(b.x, b.y, w, h * 0.78))?;
            for (x, y, u, v) in [
                (0.1, 0.78, 0.12, 0.09),
                (0.05, 0.88, 0.08, 0.06),
                (0., 0.95, 0.05, 0.05),
            ] {
                p.oval(x * w, y * h, u * w, v * h).fill();
            }
            text.h *= 0.78;
        }
        (_, "cloud_rect") => {
            let size = (short / 7.).min(18.);
            let depth = size * 0.45;
            let (l, t) = (depth, depth);
            let (r, d) = (w - depth, h - depth);
            p.from(l, t);
            // Around it, with the bows to the outside.
            for (from, to, out) in [
                ((l, t), (r, t), (0., -1.)),
                ((r, t), (r, d), (1., 0.)),
                ((r, d), (l, d), (0., 1.)),
                ((l, d), (l, t), (-1., 0.)),
            ] {
                let (dx, dy) = (to.0 - from.0, to.1 - from.1);
                let count = (dx.hypot(dy) / size).round().clamp(1., 400.);
                for i in 0..count as usize {
                    let at = |i: f32| (from.0 + dx * i / count, from.1 + dy * i / count);
                    let (a, z) = (at(i as f32), at(i as f32 + 1.));
                    let lift = depth * 4. / 3.;
                    let (u, v) = (out.0 * lift, out.1 * lift);
                    p.cubic((a.0 + u, a.1 + v), (z.0 + u, z.1 + v), z.0, z.1);
                }
            }
            p.close().fill();
        }
        (_, "cone" | "cone2") => {
            let x = w * part("dx", 0.5);
            let y = h * part("dy", if name == Some("cone") { 0.908 } else { 0.9 });
            let r = (w / 2., h - y);
            p.from(x, 0.)
                .to(w, y)
                .arc((w / 2., y), r, 0.25, 0.75)
                .close()
                .fill();
            if name == Some("cone") {
                p.from(0., y).arc((w / 2., y), r, 0.75, 1.25).stroke();
            }
        }
        (_, "donut") => {
            let d = num("dx", 25.).clamp(0., short / 2.);
            p.oval(0., 0., w, h);
            if d < short / 2. {
                p.oval(d, d, w - 2. * d, h - 2. * d);
            }
            p.fill_ring();
        }
        (_, "drop") => {
            let m = h * 0.65;
            p.from(w / 2., 0.)
                .cubic((w * 0.62, h * 0.22), (w, h * 0.42), w, m)
                .turn((w, h), w / 2., h)
                .turn((0., h), 0., m)
                .cubic((0., h * 0.42), (w * 0.38, h * 0.22), w / 2., 0.)
                .close()
                .fill();
        }
        (_, "flash") => {
            p.preset("lightningBolt", b)?;
            // draw.io's one strikes to the left.
            let mirror = Transform::from_row(-1., 0., 0., 1., 2. * b.x + w, 0.);
            for layer in &mut p.layers {
                if let Some(path) = layer.path.clone().transform(mirror) {
                    layer.path = path;
                }
            }
        }
        (_, "half_circle") => {
            p.from(w, 0.)
                .arc((w / 2., 0.), (w / 2., h), 0.25, 0.75)
                .close()
                .fill();
        }
        (_, "heart") => p.preset("heart", b)?,
        (_, "moon") => p.preset("moon", b)?,
        (_, "no_symbol") => p.preset("noSmoking", b)?,
        (_, "isocube") => {
            let angle = num("isoAngle", 15.).clamp(0.01, 94.) * std::f32::consts::PI / 200.;
            let d = (w * angle.tan()).min(h / 2.);
            let m = w / 2.;
            let points = [(m, 0.), (w, d), (w, h - d), (m, h), (0., h - d), (0., d)];
            p.poly(&points, 0.).fill();
            p.from(0., d).to(m, 2. * d).to(w, d);
            p.from(m, 2. * d).to(m, h).stroke();
        }
        (_, "loud_callout") => {
            // Spikes all around, and a longer one to the speaker.
            let (cx, cy) = (w * 0.52, h * 0.45);
            let points: Vec<_> = (0..56)
                .map(|i| {
                    if i == 34 {
                        return (0., h);
                    }
                    let r = if i % 2 == 0 { 1. } else { 0.84 };
                    let (s, c) = (i as f32 / 56. * std::f32::consts::TAU).sin_cos();
                    (cx + w * 0.48 * r * s, cy - h * 0.45 * r * c)
                })
                .collect();
            p.poly(&points, 0.).fill();
            text.h *= 0.9;
        }
        (_, "octagon" | "octagon2") => {
            let (u, v) = if name == Some("octagon") {
                (w * 0.296, h * 0.296)
            } else {
                [(num("dx", 15.) * 2.).clamp(0., short / 2.); 2].into()
            };
            let points = [
                (u, 0.),
                (w - u, 0.),
                (w, v),
                (w, h - v),
                (w - u, h),
                (u, h),
                (0., h - v),
                (0., v),
            ];
            p.poly(&points, 0.).fill();
        }
        (_, "orthogonal_triangle") => p.poly(&[(0., 0.), (w, h), (0., h)], 0.).fill(),
        (_, "acute_triangle") => {
            let x = w * part("dx", 0.5);
            p.poly(&[(0., h), (x, 0.), (w, h)], 0.).fill();
        }
        (_, "obtuse_triangle") => {
            let x = w * part("dx", 0.25);
            p.poly(&[(x, h), (0., 0.), (w, h)], 0.).fill();
        }
        (_, "oval_callout") => {
            let (c, r) = ((w / 2., h * 0.42), (w / 2., h * 0.42));
            let (s, t) = (0.65 * std::f32::consts::TAU).sin_cos();
            p.from(c.0 + r.0 * s, c.1 - r.1 * t)
                .arc(c, r, 0.65, 1.57)
                .to(w * 0.08, h)
                .close()
                .fill();
            text.h *= 0.84;
        }
        (_, "parallelepiped") => {
            let s = w * 0.242;
            p.poly(&[(0., h), (s, 0.), (w, 0.), (w - s, h)], 0.).fill();
        }
        (_, "trapezoid") => {
            let s = w * 0.242;
            p.poly(&[(0., h), (s, 0.), (w - s, 0.), (w, h)], 0.).fill();
        }
        (_, "pentagon") => {
            let points = [
                (w / 2., 0.),
                (w, h * 0.367),
                (w * 0.81, h),
                (w * 0.19, h),
                (0., h * 0.367),
            ];
            p.poly(&points, 0.).fill();
        }
        (_, "pointed_oval") => {
            p.from(w / 2., 0.)
                .quad((w * 1.5, h / 2.), w / 2., h)
                .quad((w * -0.5, h / 2.), w / 2., 0.)
                .close()
                .fill();
        }
        (_, "polygon") => {
            let points = coordinates(get("polyCoords").unwrap_or(""));
            if points.len() > 1 {
                // mxBasic indexes controls by outgoing side, including the
                // optional closing side. Null and non-Q entries are straight.
                let curves = get("polyCurves")
                    .and_then(|raw| serde_json::from_str::<Vec<serde_json::Value>>(raw).ok())
                    .unwrap_or_default();
                let control = |i: usize| {
                    let entry = curves.get(i)?.as_array()?;
                    if entry.first()?.as_str()? != "Q" {
                        return None;
                    }
                    let x = entry.get(1)?.as_f64()? as f32;
                    let y = entry.get(2)?.as_f64()? as f32;
                    (x.abs() <= 100. && y.abs() <= 100.).then_some((x * w, y * h))
                };
                let first = (points[0].0 * w, points[0].1 * h);
                p.from(first.0, first.1);
                for (i, &(x, y)) in points[1..].iter().enumerate() {
                    if let Some(c) = control(i) {
                        p.quad(c, x * w, y * h);
                    } else {
                        p.to(x * w, y * h);
                    }
                }
                if !on("polyline") {
                    if let Some(c) = control(points.len() - 1) {
                        p.quad(c, first.0, first.1);
                    }
                    p.close();
                }
                p.fill();
            }
        }
        (_, "pyramid") => {
            let (top, foot) = (w * part("dx1", 0.5), w * part("dx2", 0.6));
            let (left, right) = (h * part("dy1", 0.9), h * part("dy2", 0.8));
            p.poly(&[(top, 0.), (w, right), (foot, h), (0., left)], 0.)
                .fill();
            p.from(top, 0.).to(foot, h).stroke();
        }
        (_, "diag_snip_rect") => {
            let d = (num("dx", 6.) * 2.).clamp(0., short / 2.);
            let points = [(d, 0.), (w, 0.), (w, h - d), (w - d, h), (0., h), (0., d)];
            p.poly(&points, 0.).fill();
        }
        (_, "corner_round_rect" | "diag_round_rect" | "three_corner_round_rect") => {
            let d = (num("dx", 6.) * 2.).clamp(0., short / 2.);
            p.from(d, 0.);
            if name == Some("three_corner_round_rect") {
                p.to(w - d, 0.).turn((w, 0.), w, d);
            } else {
                p.to(w, 0.);
            }
            if name == Some("corner_round_rect") {
                p.to(w, h);
            } else {
                p.to(w, h - d).turn((w, h), w - d, h);
            }
            p.to(0., h).to(0., d).turn((0., 0.), d, 0.).close().fill();
        }
        (_, "plaque" | "plaque_frame") => {
            let framed = name == Some("plaque_frame");
            let d = if framed {
                num("dx", 10.).clamp(0., short / 4.)
            } else {
                (num("dx", 6.) * 2.).clamp(0., short / 2.)
            };
            // Each corner is a bite of this size, `i` from the border.
            let mut bites = |i: f32, r: f32, c: f32| {
                p.from(w - r, i)
                    .turn((w - c, c), w - i, r)
                    .to(w - i, h - r)
                    .turn((w - c, h - c), w - r, h - i)
                    .to(r, h - i)
                    .turn((c, h - c), i, h - r)
                    .to(i, r)
                    .turn((c, c), r, i)
                    .close();
            };
            bites(0., d, d);
            if framed {
                bites(d, 2. * d, 1.9 * d);
            }
            p.fill_ring();
        }
        (_, "frame" | "rounded_frame") => {
            let round = name == Some("rounded_frame");
            let limit = short / if round { 4. } else { 2. };
            let d = num("dx", 10.).clamp(0., limit);
            let r = if round { d } else { 0. };
            p.round_rect(0., 0., w, h, 2. * r);
            if d < short / 2. {
                p.round_rect(d, d, w - 2. * d, h - 2. * d, r);
            }
            p.fill_ring();
            if d < short * 0.45 {
                text = Box2::new(b.x + d, b.y + d, w - 2. * d, h - 2. * d);
            }
        }
        (_, "frame_corner") => {
            let d = num("dx", 10.).clamp(0., short / 2.);
            let points = [(0., 0.), (w, 0.), (w - d, d), (d, d), (d, h - d), (0., h)];
            p.poly(&points, 0.).fill();
        }
        (_, "diag_stripe") => {
            let d = num("dx", 10.).clamp(0., short) * 100.;
            p.poly(
                &[(0., h), (w, 0.), (w, (d / w).min(h)), ((d / h).min(w), h)],
                0.,
            )
            .fill();
        }
        (_, "rectCallout" | "rectangular_callout") => {
            let (x, d) = if name == Some("rectCallout") {
                (num("dx", 30.).clamp(0., w), num("dy", 15.).clamp(0., h))
            } else {
                (w * 0.224, h * 0.283)
            };
            let (y, half) = (h - d, d / 2.);
            let points = [
                ((x - half).max(0.), y),
                (0., y),
                (0., 0.),
                (w, 0.),
                (w, y),
                ((x + half).min(w), y),
                ((x - d).max(0.), h),
            ];
            p.poly(&points, 0.).fill();
            if bounded && y > 0. {
                text.h = y;
            }
        }
        (_, "roundRectCallout" | "rounded_rectangular_callout") => {
            let (x, d) = if name == Some("roundRectCallout") {
                (num("dx", 30.).clamp(0., w), num("dy", 15.).clamp(0., h))
            } else {
                (w * 0.224, h * 0.283)
            };
            let y = h - d;
            let r = num("size", 5.).clamp(0., (y / 2.).min(w / 2.));
            let half = (d / 2.).min(w / 2. - r);
            let x = x.min(w - r - half).max(r + half);
            let tip = (x - d).max(0.);
            p.from(x - half, y)
                .to(r, y)
                .turn((0., y), 0., y - r)
                .to(0., r)
                .turn((0., 0.), r, 0.)
                .to(w - r, 0.)
                .turn((w, 0.), w, r)
                .to(w, y - r)
                .turn((w, y), w - r, y)
                .to(x + half, y)
                .quad((x, h - d * 0.15), tip, h)
                .quad((x - half, h - d * 0.4), x - half, y)
                .close()
                .fill();
            if bounded && y > 0. {
                text.h = y;
            }
        }
        (_, "smiley") => {
            p.oval(0., 0., w, h).fill();
            for x in [0.255, 0.7] {
                p.oval(x * w, 0.26 * h, 0.05 * w, 0.17 * h);
            }
            p.fill();
            p.from(0.11 * w, 0.55 * h).cubic(
                (0.17 * w, 0.95 * h),
                (0.83 * w, 0.95 * h),
                0.89 * w,
                0.55 * h,
            );
            p.stroke();
        }
        (_, "sun") => {
            p.oval(w * 0.184, h * 0.184, w * 0.632, h * 0.632).fill();
            for i in 0..8 {
                let (s, c) = (i as f32 / 8. * std::f32::consts::TAU).sin_cos();
                let at = |out: f32, side: f32| {
                    (
                        w * (0.5 + out * s + side * c),
                        h * (0.5 - out * c + side * s),
                    )
                };
                p.poly(&[at(0.345, -0.055), at(0.5, 0.), at(0.345, 0.055)], 0.);
            }
            p.fill();
        }
        (_, "tick") => {
            let points = [
                (0., 0.68),
                (0.17, 0.58),
                (0.33, 0.76),
                (0.82, 0.),
                (1., 0.05),
                (0.42, 1.),
                (0.2, 0.98),
            ];
            p.poly(&points.map(|(x, y)| (x * w, y * h)), short * 0.05)
                .fill();
        }
        (_, "x") => {
            let half = [
                (0.5, 0.3),
                (0.71, 0.),
                (1., 0.),
                (0.66, 0.5),
                (1., 1.),
                (0.71, 1.),
            ];
            let mut points = half.map(|(x, y)| (x * w, y * h)).to_vec();
            points.extend(half.map(|(x, y)| ((1. - x) * w, (1. - y) * h)));
            p.poly(&points, 0.).fill();
        }
        (_, "wave" | "wave2") => {
            let d = h * part("dy", 0.3);
            let (up, down) = (d * -0.4, d * 1.4);
            let y = d / 2.;
            p.from(0., y);
            for (i, c) in [up, down, up].into_iter().enumerate() {
                let i = i as f32;
                p.quad((w * (i + 0.5) / 3., c), w * (i + 1.) / 3., y);
            }
            p.to(w, h - y);
            for (i, c) in [down, up, down].into_iter().enumerate() {
                let i = 3. - i as f32;
                p.quad((w * (i - 0.5) / 3., h - c), w * (i - 1.) / 3., h - y);
            }
            p.close().fill();
        }
        (_, "document") => {
            // A sheet with its corner turned over.
            let (u, v) = (w * 0.86, h * 0.143);
            p.poly(&[(0., 0.), (u, 0.), (w, v), (w, h), (0., h)], 0.)
                .fill();
            p.from(u, 0.)
                .quad((u, h * 0.06), w * 0.81, h * 0.092)
                .quad((w * 0.93, h * 0.09), w, v)
                .stroke();
        }
        (_, "layered_rect") => {
            let d = num("dx", 10.).clamp(0., short / 2.);
            let m = d / 2.;
            let (r, t) = (w - d, h - d);
            p.poly(&[(0., 0.), (r, 0.), (r, t), (0., t)], 0.).fill();
            for i in [m, d] {
                let (x, y) = (r + i, t + i);
                p.poly(
                    &[
                        (x - m, i),
                        (x, i),
                        (x, y),
                        (i, y),
                        (i, y - m),
                        (x - m, y - m),
                    ],
                    0.,
                )
                .fill();
            }
            text.w = r.max(0.1);
            text.h = t.max(0.1);
        }
        (_, "pie" | "arc" | "partConcEllipse") => {
            let (start, end) = match name {
                Some("pie") => (part("startAngle", 0.2), part("endAngle", 0.9)),
                Some("arc") => (part("startAngle", 0.3), part("endAngle", 0.1)),
                _ => (part("startAngle", 0.25), part("endAngle", 0.5)),
            };
            let end = if end < start { end + 1. } else { end };
            let (c, r) = ((w / 2., h / 2.), (w / 2., h / 2.));
            let at = |turn: f32, k: f32| {
                let (s, t) = (turn * std::f32::consts::TAU).sin_cos();
                (c.0 + r.0 * k * s, c.1 - r.1 * k * t)
            };
            let first = at(start, 1.);
            match name {
                Some("pie") => {
                    p.from(c.0, c.1).to(first.0, first.1).arc(c, r, start, end);
                    p.close().fill();
                }
                Some("arc") => {
                    p.from(first.0, first.1).arc(c, r, start, end).stroke();
                }
                _ => {
                    let k = 1. - part("arcWidth", 0.5);
                    let back = at(end, k);
                    p.from(first.0, first.1).arc(c, r, start, end);
                    p.to(back.0, back.1);
                    p.arc(c, (r.0 * k, r.1 * k), end, start).close().fill();
                }
            }
        }
        _ => return Ok(None),
    }
    if p.layers.is_empty() {
        // Too small or without points: at least its place stays visible.
        p.poly(&[(0., 0.), (w, 0.), (w, h), (0., h)], 0.).fill();
    }
    ensure!(!p.layers.is_empty(), "empty outline");
    let beside = |name: &str| get(name).is_some_and(|v| v != "middle" && v != "center");
    if beside("verticalLabelPosition") || beside("labelPosition") {
        text = b;
    }
    text.w = text.w.max(0.1);
    text.h = text.h.max(0.1);
    Ok(Some(PresetGeometry {
        layers: p.layers,
        text_rect: text,
        sites: Vec::new(),
    }))
}

/// A sheet that ends in a wave.
fn page(p: &mut Pen, (x, y): Point, w: f32, h: f32, wave: f32) {
    let end = y + h - wave / 2.;
    p.from(x, y)
        .to(x + w, y)
        .to(x + w, end)
        .quad((x + w * 0.75, end - wave * 0.9), x + w / 2., end)
        .quad((x + w * 0.25, end + wave * 0.9), x, end)
        .close()
        .fill();
}

/// An outline that looks the same from all four sides. `quarter` has its
/// points in parts of the size, from the top on, clockwise.
fn star(p: &mut Pen, w: f32, h: f32, quarter: &[Point]) {
    let mut points = Vec::with_capacity(quarter.len() * 4);
    let mut part = quarter.to_vec();
    for _ in 0..4 {
        points.extend(part.iter().map(|(x, y)| (x * w, y * h)));
        for q in &mut part {
            *q = (1. - q.1, q.0);
        }
    }
    p.poly(&points, 0.).fill();
}

/// Read `[[0.25,0],[0.75,1]]`. Anything else gives no points.
fn coordinates(raw: &str) -> Vec<Point> {
    let numbers: Option<Vec<f32>> = raw
        .split(|c: char| "[], ".contains(c))
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().ok().filter(|v: &f32| v.abs() <= 100.))
        .collect();
    let numbers = numbers.unwrap_or_default();
    if !numbers.len().is_multiple_of(2) || numbers.len() > 2048 {
        return Vec::new();
    }
    numbers
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[x, y]| (*x, *y))
        .collect()
}

/// Cube faces already have their final paint, independent of the body fill.
pub(crate) fn cube_overlay(key: &str, raw: &str, layer: &Shape) -> bool {
    matches!(layer.role, PresetPathFill::Darken | PresetPathFill::Lighten)
        && (key == "cube"
            || (key == "umlLifeline"
                && crate::formats::drawio::said(raw, "participant") == Some("cube")))
}

/// Colours of single parts, once the shape has its fill. `key` is the one of
/// the style `raw`.
pub(crate) fn tint(key: &str, raw: &str, index: usize, layer: &mut Shape) {
    let value = |name: &str| {
        raw.rsplit(';')
            .filter_map(|s| s.split_once('='))
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v)
    };
    match (key, index) {
        ("mxgraph.infographic.flag", 1) => {
            if let Some(Fill::Solid(c)) = &mut layer.fill {
                for channel in &mut c[..3] {
                    *channel += (255 - *channel) / 5;
                }
            }
        }
        ("mxgraph.flowchart.parallel_mode", 0) => {
            let accent = value("accentColor").unwrap_or("#ffff00");
            if let Some(color) = crate::formats::color(accent) {
                layer.fill = Some(Fill::Solid(color));
            }
        }
        // The first layer is the body, when it has a color. The outline that
        // follows the title has no fill.
        ("swimlane" | "table", 0) => {
            if let Some(color) = shapes::body_fill(raw) {
                layer.fill = Some(Fill::Solid(color));
            }
        }
        _ => {}
    }
}

/// A waypoint is a dot in the colour of its line, whatever its fill is. The
/// line goes around it twice as wide, as in draw.io.
pub(crate) fn dot(key: &str, raw: &str, index: usize, layer: &mut Shape) {
    if key == "startState"
        || (key == "endState" && layer.fill.is_some())
        || matches!(
            crate::edit::style_value(raw, "rosoomUml"),
            Some("umlInitial" | "umlJunction" | "umlFork" | "umlJoin")
        )
    {
        layer.fill = layer.stroke.as_ref().map(|s| Fill::Solid(s.color));
    }
    if key == "waypoint" {
        layer.fill = layer.stroke.as_ref().map(|s| Fill::Solid(s.color));
        if let Some(line) = &mut layer.stroke {
            line.width *= 2.;
        }
    }
    // The stem precedes both heads, which may have straight details of their own.
    if key == "umlLifeline"
        && index == 0
        && layer.fill.is_none()
        && let Some(line) = &mut layer.stroke
    {
        let value = |name: &str| crate::edit::style_value(raw, name);
        if value("lifelineDashed").is_none_or(|v| v == "1") {
            line.dash = vec![(3. * line.width).max(0.5); 2];
        }
        if let Some(color) = value("lifelineColor").and_then(crate::formats::color) {
            line.color = color;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(key: &str, b: Box2) -> PresetGeometry {
        draw(key, "", &|_| None, b).unwrap().expect(key)
    }

    #[test]
    fn every_name_is_drawn_in_its_place_at_any_size() {
        for key in NAMES {
            assert_eq!(shapes::unknown(&format!("shape={key};")), None, "{key}");
            for (w, h) in [(120., 80.), (30., 200.), (300., 12.), (2., 2.), (0.5, 40.)] {
                let b = Box2::new(-40., 25., w, h);
                let g = plain(key, b);
                assert!(!g.layers.is_empty(), "{key}");
                assert!(g.text_rect.w > 0. && g.text_rect.h > 0., "{key}");
                for layer in &g.layers {
                    let r = layer.path.compute_tight_bounds().unwrap();
                    let (u, v) = (0.1 + w * 0.01, 0.1 + h * 0.01);
                    let inside = r.left() >= b.x - u
                        && r.top() >= b.y - v
                        && r.right() <= b.x + w + u
                        && r.bottom() <= b.y + h + v;
                    // The callout tail and width-sized database icon can extend outside.
                    assert!(
                        inside || matches!(*key, "wedgeCallout" | "seqDatabase"),
                        "{key} {w}x{h}: {r:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn wrong_values_draw_something() {
        for key in NAMES {
            for value in ["NaN", "-5", "1e30", "", "[[0,0],[1", "[[2,3]]"] {
                let get = |_: &str| Some(value);
                let g = draw(key, "", &get, Box2::new(0., 0., 90., 60.)).unwrap();
                assert!(!g.expect(key).layers.is_empty(), "{key} {value}");
            }
        }
    }

    #[test]
    fn values_in_the_style_change_the_outline() {
        let b = Box2::new(0., 0., 120., 80.);
        for (key, option) in [
            ("cube", "size=40"),
            ("step", "size=0.4"),
            ("step", "fixedSize=1"),
            ("tape", "size=0.1"),
            ("card", "size=10"),
            ("card", "rounded=1"),
            ("wedgeCallout", "tipX=1;tipY=0"),
            ("wedgeCallout", "tipX=-1;tipY=0"),
            ("wedgeCallout", "tipX=0;tipY=-1"),
            ("wedgeCallout", "rounded=1"),
            ("ext", "double=1"),
            ("ext", "rounded=1"),
            ("doubleEllipse", "margin=12"),
            ("internalStorage", "dx=40"),
            ("singleArrow", "arrowSize=0.5"),
            ("doubleArrow", "arrowWidth=0.6"),
            ("mxgraph.arrows2.arrow", "notch=20"),
            ("corner", "dy=40"),
            ("tee", "dx=60"),
            ("lineEllipse", "line=vertical"),
            ("curlyBracket", "rounded=1"),
            ("mxgraph.basic.donut", "dx=10"),
            ("mxgraph.basic.pie", "endAngle=0.4"),
            ("mxgraph.basic.partConcEllipse", "arcWidth=0.2"),
            ("mxgraph.basic.plaque", "dx=12"),
            ("mxgraph.basic.wave2", "dy=0.6"),
            ("mxgraph.basic.polygon", "polyCoords=[[0,0],[1,0],[0.5,1]]"),
        ] {
            let usual = shapes::geometry(&format!("shape={key};"), b).unwrap();
            let other = shapes::geometry(&format!("shape={key};{option};"), b).unwrap();
            assert_ne!(usual.layers, other.layers, "{key} {option}");
        }
    }

    #[test]
    fn a_callout_points_where_its_style_says() {
        let b = Box2::new(100., 100., 120., 80.);
        for (x, y) in [(-0.25_f32, 1_f32), (1., 0.), (-1., 0.2), (0.3, -1.)] {
            let style = format!("shape=wedgeCallout;tipX={x};tipY={y};");
            let r = shapes::geometry(&style, b).unwrap().layers[0].path.bounds();
            let tip = (160. + 120. * x, 140. + 80. * y);
            let near = |a: f32, b: f32| (a - b).abs() < 0.1;
            assert!(near(r.left(), tip.0.min(100.)) && near(r.right(), tip.0.max(220.)));
            assert!(near(r.top(), tip.1.min(100.)) && near(r.bottom(), tip.1.max(180.)));
        }
    }

    #[test]
    fn a_cube_has_darker_sides() {
        let xml = br##"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" vertex="1" parent="1" style="shape=cube;darkOpacity=0.05;darkOpacity2=0.1;fillColor=#C8C8C8;"><mxGeometry width="120" height="80" as="geometry"/></mxCell></root></mxGraphModel>"##;
        let session = edit::DiagramSession::from_drawio(xml).unwrap();
        let fills: Vec<_> = session.pages()[0].nodes[0]
            .outline()
            .unwrap()
            .layers
            .into_iter()
            .filter_map(|l| l.fill)
            .collect();

        assert_eq!(
            fills,
            [
                Fill::Solid([200, 200, 200, 255]),
                Fill::Solid([0, 0, 0, 13]),
                Fill::Solid([0, 0, 0, 26])
            ]
        );
    }

    #[test]
    fn cube_overlays_replace_fill_alpha_and_clamp_both_signs() {
        let style = "shape=cube;opacity=40;fillOpacity=5;darkOpacity=-2;darkOpacity2=2;";
        let g = shapes::geometry(style, Box2::new(0., 0., 100., 80.)).unwrap();
        assert_eq!(g.layers[1].fill, Some(Fill::Solid([255, 255, 255, 102])));
        assert_eq!(g.layers[2].fill, Some(Fill::Solid([0, 0, 0, 102])));
        assert_eq!(plain("cube", Box2::new(0., 0., 100., 80.)).layers.len(), 2);
    }

    #[test]
    fn open_polygon_ignores_the_closing_control_and_preserves_xml() {
        let style = "shape=mxgraph.basic.polygon;polyline=1;polyCoords=[[0,0],[1,0],[1,1]];polyCurves=[null,[&quot;Q&quot;,0.25,0.5],[&quot;Q&quot;,0,1]];";
        let xml = format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" vertex="1" parent="1" style="{style}"><mxGeometry width="120" height="80" as="geometry"/></mxCell></root></mxGraphModel>"#
        );
        let session = edit::DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let g = session.pages()[0].nodes[0].outline().unwrap();
        let points: Vec<_> = g.layers[0]
            .path
            .points()
            .iter()
            .map(|p| (p.x, p.y))
            .collect();
        assert_eq!(points, [(0., 0.), (120., 0.), (30., 40.), (120., 80.)]);
        assert!(
            crate::write::write_drawio(&session)
                .unwrap()
                .contains(style)
        );
    }
}
