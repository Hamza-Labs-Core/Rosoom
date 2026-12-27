// SPDX-License-Identifier: MPL-2.0
//! Story #119: ArchiMate 3/3.2 (and 4 search parity), SysML, and Lean Value Stream Mapping.
//! All styles use native draw.io `mxgraph.archimate3.*`, `mxgraph.sysml.*`, and
//! `mxgraph.lean_mapping.*` descriptors so `.drawio` files round-trip cleanly.

use super::bytecode::{
    A, D, DEFAULT_FILL, F, H, L, M, O, P, R, S, Z, apply_role_ink, emit, exec, push_oval,
    push_round_rect, sites_from_ratios,
};
use crate::{
    Box2, Color, FillRule, PathBuilder, PresetGeometry, PresetPathFill, Shape, Stroke, edit,
};
use anyhow::Result;

struct ArchSpec {
    key: &'static str,
    shape: &'static str,
    app: &'static str,
    archi: &'static str,
    fill: Color,
}

const fn arch_app(
    key: &'static str,
    app: &'static str,
    archi: &'static str,
    fill: Color,
) -> ArchSpec {
    ArchSpec {
        key,
        shape: "application",
        app,
        archi,
        fill,
    }
}

const STRATEGY_FILL: Color = [245, 222, 170, 255];
const BUSINESS_FILL: Color = [255, 255, 181, 255];
const APP_FILL: Color = [181, 255, 255, 255];
const TECH_FILL: Color = [201, 231, 183, 255];
const MOTIVATION_FILL: Color = [204, 204, 255, 255];
const IMPL_FILL: Color = [255, 224, 224, 255];
const PLATEAU_FILL: Color = [224, 255, 224, 255];
const LOCATION_FILL: Color = [255, 185, 115, 255];

const ARCHIMATE: &[ArchSpec] = &[
    // Strategy
    arch_app("archResource", "resource", "square", STRATEGY_FILL),
    arch_app("archCapability", "capability", "rounded", STRATEGY_FILL),
    arch_app("archValueStream", "valueStream", "rounded", STRATEGY_FILL),
    arch_app("archCourse", "course", "rounded", STRATEGY_FILL),
    // Business
    arch_app("archActor", "actor", "square", BUSINESS_FILL),
    arch_app("archRole", "role", "square", BUSINESS_FILL),
    arch_app("archCollab", "collab", "square", BUSINESS_FILL),
    arch_app("archInterface", "interface", "square", BUSINESS_FILL),
    arch_app("archProcess", "proc", "rounded", BUSINESS_FILL),
    arch_app("archFunction", "func", "rounded", BUSINESS_FILL),
    arch_app("archInteraction", "interaction", "rounded", BUSINESS_FILL),
    arch_app("archEvent", "event", "rounded", BUSINESS_FILL),
    arch_app("archService", "service", "rounded", BUSINESS_FILL),
    arch_app("archObject", "passive", "square", BUSINESS_FILL),
    ArchSpec {
        key: "archContract",
        shape: "contract",
        app: "contract",
        archi: "square",
        fill: BUSINESS_FILL,
    },
    ArchSpec {
        key: "archRepresentation",
        shape: "representation",
        app: "representation",
        archi: "square",
        fill: BUSINESS_FILL,
    },
    ArchSpec {
        key: "archProduct",
        shape: "product",
        app: "product",
        archi: "square",
        fill: BUSINESS_FILL,
    },
    // Application
    arch_app("archComponent", "comp", "square", APP_FILL),
    // Technology & Physical
    ArchSpec {
        key: "archNode",
        shape: "tech",
        app: "node",
        archi: "square",
        fill: TECH_FILL,
    },
    ArchSpec {
        key: "archDevice",
        shape: "tech",
        app: "device",
        archi: "square",
        fill: TECH_FILL,
    },
    arch_app("archSystemSoftware", "sysSw", "square", TECH_FILL),
    arch_app("archNetwork", "net", "square", TECH_FILL),
    arch_app("archPath", "commPath", "square", TECH_FILL),
    arch_app("archArtifact", "artifact", "square", TECH_FILL),
    ArchSpec {
        key: "archFacility",
        shape: "tech",
        app: "facility",
        archi: "square",
        fill: TECH_FILL,
    },
    ArchSpec {
        key: "archEquipment",
        shape: "tech",
        app: "equipment",
        archi: "square",
        fill: TECH_FILL,
    },
    arch_app("archMaterial", "material", "square", TECH_FILL),
    arch_app("archDistribution", "dist", "square", TECH_FILL),
    // Motivation
    arch_app("archStakeholder", "stakeholder", "oct", MOTIVATION_FILL),
    arch_app("archDriver", "driver", "oct", MOTIVATION_FILL),
    arch_app("archAssessment", "assessment", "oct", MOTIVATION_FILL),
    arch_app("archGoal", "goal", "oct", MOTIVATION_FILL),
    arch_app("archOutcome", "outcome", "oct", MOTIVATION_FILL),
    arch_app("archPrinciple", "principle", "oct", MOTIVATION_FILL),
    arch_app("archRequirement", "requirement", "oct", MOTIVATION_FILL),
    arch_app("archConstraint", "constraint", "oct", MOTIVATION_FILL),
    arch_app("archMeaning", "meaning", "oct", MOTIVATION_FILL),
    arch_app("archValue", "value", "oct", MOTIVATION_FILL),
    // Implementation, Migration & Composite
    arch_app("archWorkPackage", "workPackage", "rounded", IMPL_FILL),
    ArchSpec {
        key: "archDeliverable",
        shape: "deliverable",
        app: "deliverable",
        archi: "square",
        fill: IMPL_FILL,
    },
    ArchSpec {
        key: "archPlateau",
        shape: "tech",
        app: "plateau",
        archi: "square",
        fill: PLATEAU_FILL,
    },
    ArchSpec {
        key: "archGap",
        shape: "gap",
        app: "gap",
        archi: "square",
        fill: PLATEAU_FILL,
    },
    arch_app("archLocation", "location", "square", LOCATION_FILL),
    ArchSpec {
        key: "archGrouping",
        shape: "grouping",
        app: "grouping",
        archi: "square",
        fill: [255, 244, 214, 255],
    },
    ArchSpec {
        key: "archJunctionAnd",
        shape: "junction",
        app: "and",
        archi: "circle",
        fill: [20, 34, 55, 255],
    },
    ArchSpec {
        key: "archJunctionOr",
        shape: "junction",
        app: "or",
        archi: "circle",
        fill: [255, 255, 255, 255],
    },
];

pub(crate) fn archimate_style(key: &str) -> Option<String> {
    if !key.starts_with("arch") {
        return None;
    }
    let spec = ARCHIMATE.iter().find(|s| s.key == key)?;
    let body = match spec.shape {
        "application" => format!(
            "shape=mxgraph.archimate3.application;appType={};archiType={};",
            spec.app, spec.archi
        ),
        "tech" => format!("shape=mxgraph.archimate3.tech;techType={};", spec.app),
        "junction" => format!(
            "shape=mxgraph.archimate3.junction;junctionType={};perimeter=ellipsePerimeter;verticalLabelPosition=bottom;verticalAlign=top;",
            spec.app
        ),
        other => format!("shape=mxgraph.archimate3.{other};"),
    };
    Some(format!("{body}whiteSpace=wrap;rosoomArchimate={key};"))
}

pub(crate) fn default_fill(raw: &str) -> Option<Color> {
    if let Some(role) = crate::formats::drawio::said(raw, "rosoomArchimate")
        && let Some(spec) = ARCHIMATE.iter().find(|s| s.key == role)
    {
        return Some(spec.fill);
    }
    None
}

pub(crate) fn resolve_archimate_entry(raw: &str) -> Option<&'static str> {
    let k = super::key(raw);
    let suffix = k
        .strip_prefix("mxgraph.archimate3.")
        .or_else(|| k.strip_prefix("mxgraph.archimate."))?;
    if let Some(role) = crate::formats::drawio::said(raw, "rosoomArchimate")
        && ARCHIMATE.iter().any(|s| s.key == role)
    {
        return Some(ARCHIMATE.iter().find(|s| s.key == role)?.key);
    }
    let get = |name: &str| crate::formats::drawio::said(raw, name).unwrap_or("");
    let matched = match suffix {
        "application" => {
            let app = get("appType");
            ARCHIMATE
                .iter()
                .find(|s| s.shape == "application" && s.app == app)
                .map(|s| s.key)
                .unwrap_or("archComponent")
        }
        "tech" => match get("techType") {
            "device" => "archDevice",
            "facility" => "archFacility",
            "equipment" => "archEquipment",
            "plateau" => "archPlateau",
            _ => "archNode",
        },
        "junction" => {
            if get("junctionType") == "or" {
                "archJunctionOr"
            } else {
                "archJunctionAnd"
            }
        }
        "contract" => "archContract",
        "representation" => "archRepresentation",
        "product" => "archProduct",
        "deliverable" => "archDeliverable",
        "gap" => "archGap",
        "grouping" => "archGrouping",
        "location" => "archLocation",
        "actor" => "archActor",
        "role" => "archRole",
        "collaboration" => "archCollab",
        "interface" => "archInterface",
        "process" => "archProcess",
        "function" => "archFunction",
        "interaction" => "archInteraction",
        "event" => "archEvent",
        "service" => "archService",
        "businessObject" => "archObject",
        "component" => "archComponent",
        "node" => "archNode",
        "device" => "archDevice",
        "systemSoftware" => "archSystemSoftware",
        "network" | "communicationNetwork" => "archNetwork",
        "path" | "communicationPath" => "archPath",
        "artifact" => "archArtifact",
        "facility" => "archFacility",
        "equipment" => "archEquipment",
        "material" => "archMaterial",
        "distributionNetwork" => "archDistribution",
        "plateau" => "archPlateau",
        _ => "archComponent",
    };
    Some(matched)
}

pub(crate) fn is_known(k: &str) -> bool {
    if k.starts_with("mxgraph.") {
        k.starts_with("mxgraph.archimate3.")
            || k.starts_with("mxgraph.archimate.")
            || k.starts_with("mxgraph.sysml.")
            || k.starts_with("mxgraph.lean_mapping.")
    } else {
        k.starts_with("arch") && ARCHIMATE.iter().any(|s| s.key == k)
    }
}

pub(crate) fn size(key: &str) -> Option<(f32, f32)> {
    if matches!(key, "archJunctionAnd" | "archJunctionOr") {
        return Some((18., 18.));
    }
    if key == "archGrouping" {
        return Some((152., 104.));
    }
    if ARCHIMATE.iter().any(|s| s.key == key) {
        return Some((140., 68.));
    }
    Some(match key {
        "mxgraph.sysml.compDef" | "mxgraph.sysml.req" => (152., 92.),
        "mxgraph.sysml.package" => (156., 116.),
        "mxgraph.sysml.package2" => (152., 104.),
        "mxgraph.sysml.port1" | "mxgraph.sysml.port2" | "mxgraph.sysml.port3" => (32., 32.),
        "mxgraph.sysml.paramDgm" | "mxgraph.sysml.consProp" => (156., 84.),
        "mxgraph.sysml.itemFlow" => (44., 32.),
        "mxgraph.sysml.callBehAct" => (148., 64.),
        "mxgraph.sysml.sendSigAct" | "mxgraph.sysml.accEvent" => (148., 56.),
        "mxgraph.sysml.timeEvent" => (40., 52.),
        "mxgraph.sysml.useCaseExtPt" => (156., 84.),
        "mxgraph.sysml.submachineState" => (152., 68.),
        "mxgraph.lean_mapping.manufacturing_process" | "mxgraph.lean_mapping.shared_process" => {
            (132., 76.)
        }
        "mxgraph.lean_mapping.data_box" => (116., 96.),
        "mxgraph.lean_mapping.outside_sources" => (124., 80.),
        "mxgraph.lean_mapping.inventory_box" | "mxgraph.lean_mapping.signal_kanban" => (68., 64.),
        "mxgraph.lean_mapping.supermarket" => (76., 88.),
        "mxgraph.lean_mapping.buffer_or_safety_stock" => (44., 84.),
        "mxgraph.lean_mapping.fifo_sequence_flow" => (140., 40.),
        "mxgraph.lean_mapping.production_kanban" | "mxgraph.lean_mapping.withdrawal_kanban" => {
            (84., 58.)
        }
        "mxgraph.lean_mapping.kanban_post" => (56., 76.),
        "mxgraph.lean_mapping.push_arrow" => (136., 44.),
        "mxgraph.lean_mapping.physical_pull" => (64., 64.),
        "mxgraph.lean_mapping.electronic_info_flow_edge" => (140., 36.),
        "mxgraph.lean_mapping.timeline" => (156., 48.),
        "mxgraph.lean_mapping.operator" => (56., 52.),
        "mxgraph.lean_mapping.truck_shipment" => (116., 64.),
        "mxgraph.lean_mapping.kaizen_lightening_burst" => (124., 76.),
        "mxgraph.lean_mapping.load_leveling" => (128., 44.),
        _ => return None,
    })
}

fn badge_ops(app: &str) -> &'static [i8] {
    match app {
        "actor" => &[
            O, 50, 20, 18, 18, S, P, 2, 50, 38, 50, 72, P, 2, 16, 52, 84, 52, P, 3, 20, 98, 50, 72,
            80, 98, S,
        ],
        "role" => &[
            P, 4, 76, 20, 22, 20, 22, 80, 76, 80, A, 22, 50, 16, 30, 12, 24, S, O, 76, 50, 16, 30,
            S,
        ],
        "collab" | "collaboration" => &[O, 36, 50, 28, 28, O, 64, 50, 28, 28, S],
        "interface" => &[P, 2, 8, 50, 52, 50, O, 74, 50, 22, 22, S],
        "proc" | "process" => &[Z, 7, 4, 28, 58, 28, 58, 6, 96, 50, 58, 94, 58, 72, 4, 72, S],
        "func" | "function" => &[Z, 6, 10, 34, 50, 6, 90, 34, 90, 94, 50, 68, 10, 94, S],
        "interaction" => &[
            A, 42, 50, 32, 38, 12, 24, P, 2, 42, 12, 42, 88, A, 58, 50, 32, 38, 0, 12, P, 2, 58,
            12, 58, 88, S,
        ],
        "event" => &[
            P, 4, 66, 16, 8, 16, 30, 50, 8, 84, L, 66, 84, A, 66, 50, 28, 34, 0, 12, S,
        ],
        "service" => &[
            P, 2, 30, 20, 70, 20, A, 70, 50, 26, 30, 0, 12, P, 2, 70, 80, 30, 80, A, 30, 50, 26,
            30, 12, 24, S,
        ],
        "passive" | "data" => &[R, 8, 14, 84, 72, P, 2, 8, 36, 92, 36, S],
        "contract" => &[
            R, 8, 14, 84, 72, P, 2, 8, 34, 92, 34, P, 2, 8, 68, 92, 68, S,
        ],
        "product" => &[R, 8, 14, 84, 72, P, 3, 8, 38, 54, 38, 54, 14, S],
        "comp" | "component" => &[
            R, 24, 10, 68, 80, S, R, 6, 24, 34, 18, F, R, 6, 58, 34, 18, F,
        ],
        "artifact" => &[
            Z, 5, 16, 6, 66, 6, 88, 28, 88, 94, 16, 94, P, 3, 66, 6, 66, 28, 88, 28, S,
        ],
        "node" => &[
            R, 8, 28, 64, 64, P, 4, 8, 28, 30, 8, 92, 8, 72, 28, P, 3, 92, 8, 92, 70, 72, 92, S,
        ],
        "device" => &[R, 12, 10, 76, 56, Z, 4, 26, 66, 74, 66, 90, 90, 10, 90, S],
        "sysSw" => &[O, 60, 40, 28, 28, S, O, 40, 60, 28, 28, F],
        "net" | "commNet" => &[
            Z, 4, 26, 24, 90, 24, 74, 76, 10, 76, S, O, 26, 24, 7, 7, O, 90, 24, 7, 7, O, 74, 76,
            7, 7, O, 10, 76, 7, 7, D,
        ],
        "commPath" | "path" => &[
            P, 3, 30, 26, 6, 50, 30, 74, P, 3, 70, 26, 94, 50, 70, 74, S, P, 2, 12, 50, 88, 50, H,
            3,
        ],
        "facility" => &[
            Z, 9, 8, 92, 8, 20, 24, 20, 24, 54, 46, 34, 46, 54, 68, 34, 68, 54, 92, 34, L, 92, 92,
            L, 8, 92, S,
        ],
        "equipment" => &[
            O, 50, 50, 20, 20, O, 50, 50, 36, 36, P, 2, 50, 4, 50, 16, P, 2, 50, 84, 50, 96, P, 2,
            4, 50, 16, 50, P, 2, 84, 50, 96, 50, P, 2, 18, 18, 26, 26, P, 2, 74, 74, 82, 82, P, 2,
            82, 18, 74, 26, P, 2, 26, 74, 18, 82, S,
        ],
        "material" => &[
            Z, 6, 26, 10, 74, 10, 96, 50, 74, 90, 26, 90, 4, 50, Z, 6, 36, 28, 64, 28, 78, 50, 64,
            72, 36, 72, 22, 50, S,
        ],
        "dist" => &[
            Z, 10, 6, 50, 28, 20, 28, 36, 72, 36, 72, 20, 94, 50, 72, 80, 72, 64, 28, 64, 28, 80, S,
        ],
        "stakeholder" => &[
            P, 4, 74, 22, 24, 22, 24, 78, 74, 78, A, 24, 50, 16, 28, 12, 24, O, 74, 50, 16, 28, S,
        ],
        "driver" => &[
            O, 50, 50, 30, 30, P, 2, 50, 6, 50, 94, P, 2, 6, 50, 94, 50, P, 2, 18, 18, 82, 82, P,
            2, 82, 18, 18, 82, S, O, 50, 50, 10, 10, F,
        ],
        "assessment" => &[O, 42, 42, 28, 28, P, 2, 62, 62, 92, 92, S],
        "goal" => &[O, 50, 50, 40, 40, O, 50, 50, 24, 24, S, O, 50, 50, 9, 9, D],
        "outcome" => &[
            O, 46, 54, 36, 36, O, 46, 54, 20, 20, P, 2, 46, 54, 94, 6, P, 3, 70, 6, 94, 6, 94, 30,
            S,
        ],
        "principle" => &[
            R, 12, 10, 76, 80, P, 2, 50, 26, 50, 58, S, O, 50, 74, 5, 5, D,
        ],
        "requirement" => &[Z, 4, 24, 20, 94, 20, 76, 80, 6, 80, S],
        "constraint" => &[Z, 4, 24, 20, 94, 20, 76, 80, 6, 80, P, 2, 38, 20, 20, 80, S],
        "meaning" => &[O, 34, 48, 22, 18, O, 62, 44, 24, 20, O, 50, 60, 26, 18, F],
        "value" => &[O, 50, 50, 42, 28, S],
        "resource" => &[
            R, 8, 22, 74, 56, R, 82, 38, 10, 24, P, 2, 26, 34, 26, 66, P, 2, 44, 34, 44, 66, P, 2,
            62, 34, 62, 66, S,
        ],
        "capability" => &[
            R, 62, 10, 26, 26, R, 36, 36, 26, 26, R, 62, 36, 26, 26, R, 10, 62, 26, 26, R, 36, 62,
            26, 26, R, 62, 62, 26, 26, S,
        ],
        "valueStream" => &[Z, 6, 6, 20, 66, 20, 92, 50, 66, 80, 6, 80, 30, 50, S],
        "course" => &[
            O, 70, 34, 22, 22, O, 70, 34, 8, 8, P, 4, 8, 88, 18, 52, 44, 38, 62, 36, P, 3, 46, 24,
            62, 36, 48, 50, S,
        ],
        "workPackage" => &[R, 12, 16, 76, 68, P, 3, 28, 52, 44, 68, 74, 34, S],
        "plateau" => &[R, 28, 16, 64, 16, R, 18, 42, 64, 16, R, 8, 68, 64, 16, D],
        "location" => &[
            Z, 5, 50, 94, 18, 46, 26, 16, 74, 16, 82, 46, S, O, 50, 36, 12, 12, D,
        ],
        _ => &[R, 14, 14, 72, 72, S],
    }
}

fn draw_wavy_doc(b: Box2, layers: &mut Vec<Shape>, gap_lines: bool) {
    let (x, y, r, d) = (b.x, b.y, b.x + b.w, b.y + b.h);
    let wave = (b.h * 0.14).clamp(3., 16.);
    let mut pb = PathBuilder::new();
    pb.move_to(x, y);
    pb.line_to(r, y);
    pb.line_to(r, d - wave * 0.6);
    pb.cubic_to(
        x + b.w * 0.72,
        d - wave * 1.6,
        x + b.w * 0.28,
        d + wave * 0.6,
        x,
        d - wave * 0.5,
    );
    pb.close();
    emit(
        layers,
        &mut pb,
        PresetPathFill::Normal,
        FillRule::Winding,
        true,
        Some(Stroke::default()),
    );
    if gap_lines {
        exec(b, &[P, 2, 0, 36, 100, 36, P, 2, 0, 56, 100, 56, S], layers);
    }
}

fn draw_archimate(raw: &str, k: &str, b: Box2, g: &mut PresetGeometry) -> Result<()> {
    let resolved = if ARCHIMATE.iter().any(|s| s.key == k) {
        archimate_style(k)
    } else {
        None
    };
    let style = resolved.as_deref().unwrap_or(raw);
    let get = |name: &str| crate::formats::drawio::said(style, name).unwrap_or("");
    let shape_key = super::key(style);
    let suffix = shape_key
        .strip_prefix("mxgraph.archimate3.")
        .or_else(|| shape_key.strip_prefix("mxgraph.archimate."))
        .unwrap_or(shape_key);

    g.layers.clear();
    g.text_rect = Box2::new(b.x + 6., b.y + 6., (b.w - 30.).max(4.), (b.h - 12.).max(4.));

    match suffix {
        "junction" => {
            let mut pb = PathBuilder::new();
            push_oval(
                &mut pb,
                b.x + b.w * 0.5,
                b.y + b.h * 0.5,
                b.w * 0.5,
                b.h * 0.5,
            );
            let is_or = get("junctionType") == "or";
            emit(
                &mut g.layers,
                &mut pb,
                if is_or {
                    PresetPathFill::Normal
                } else {
                    PresetPathFill::Darken
                },
                FillRule::Winding,
                is_or,
                Some(Stroke::default()),
            );
            g.text_rect = Box2::new(b.x - b.w * 0.5, b.y + b.h + 2., b.w * 2., 24.);
            return Ok(());
        }
        "grouping" => {
            let tab_w = (b.w * 0.38).clamp(18., 80.);
            let tab_h = (b.h * 0.18).clamp(8., 22.);
            let mut pb = PathBuilder::new();
            pb.move_to(b.x, b.y);
            pb.line_to(b.x + tab_w, b.y);
            pb.line_to(b.x + tab_w, b.y + tab_h);
            pb.line_to(b.x + b.w, b.y + tab_h);
            pb.line_to(b.x + b.w, b.y + b.h);
            pb.line_to(b.x, b.y + b.h);
            pb.close();
            emit(
                &mut g.layers,
                &mut pb,
                PresetPathFill::Normal,
                FillRule::Winding,
                true,
                Some(Stroke {
                    dash: vec![5., 4.],
                    ..Stroke::default()
                }),
            );
            pb.move_to(b.x, b.y + tab_h);
            pb.line_to(b.x + tab_w, b.y + tab_h);
            emit(
                &mut g.layers,
                &mut pb,
                PresetPathFill::Normal,
                FillRule::Winding,
                false,
                Some(Stroke {
                    dash: vec![5., 4.],
                    ..Stroke::default()
                }),
            );
            g.text_rect = Box2::new(
                b.x + 6.,
                b.y + tab_h + 4.,
                (b.w - 12.).max(4.),
                (b.h - tab_h - 8.).max(4.),
            );
            return Ok(());
        }
        "tech" | "node" | "device" | "plateau" => {
            let d = (b.w.min(b.h) * 0.18).clamp(4., 16.);
            let mut pb = PathBuilder::new();
            // Front face
            pb.move_to(b.x, b.y + d);
            pb.line_to(b.x + b.w - d, b.y + d);
            pb.line_to(b.x + b.w - d, b.y + b.h);
            pb.line_to(b.x, b.y + b.h);
            pb.close();
            emit(
                &mut g.layers,
                &mut pb,
                PresetPathFill::Normal,
                FillRule::Winding,
                true,
                Some(Stroke::default()),
            );
            // Top face
            pb.move_to(b.x, b.y + d);
            pb.line_to(b.x + d, b.y);
            pb.line_to(b.x + b.w, b.y);
            pb.line_to(b.x + b.w - d, b.y + d);
            pb.close();
            emit(
                &mut g.layers,
                &mut pb,
                PresetPathFill::LightenLess,
                FillRule::Winding,
                true,
                Some(Stroke::default()),
            );
            // Right face
            pb.move_to(b.x + b.w - d, b.y + d);
            pb.line_to(b.x + b.w, b.y);
            pb.line_to(b.x + b.w, b.y + b.h - d);
            pb.line_to(b.x + b.w - d, b.y + b.h);
            pb.close();
            emit(
                &mut g.layers,
                &mut pb,
                PresetPathFill::DarkenLess,
                FillRule::Winding,
                true,
                Some(Stroke::default()),
            );
            let badge_kind = if suffix == "tech" {
                let t = get("techType");
                if t.is_empty() { "node" } else { t }
            } else {
                suffix
            };
            let s = (b.w.min(b.h) * 0.23).clamp(8., 16.);
            let icon_box = Box2::new((b.x + b.w - d - s - 5.).max(b.x + 2.), b.y + d + 5., s, s);
            exec(icon_box, badge_ops(badge_kind), &mut g.layers);
            g.text_rect = Box2::new(
                b.x + 6.,
                b.y + d + 4.,
                (b.w - d - s - 14.).max(4.),
                (b.h - d - 8.).max(4.),
            );
            return Ok(());
        }
        "representation" | "deliverable" | "gap" => {
            draw_wavy_doc(b, &mut g.layers, suffix == "gap");
            if suffix == "deliverable" {
                let s = (b.w.min(b.h) * 0.22).clamp(8., 15.);
                exec(
                    Box2::new(b.x + b.w - s - 6., b.y + 5., s, s),
                    &[
                        R, 10, 16, 80, 64, P, 2, 24, 42, 76, 42, P, 2, 24, 60, 60, 60, S,
                    ],
                    &mut g.layers,
                );
            }
            return Ok(());
        }
        "contract" | "businessObject" | "product" => {
            exec(b, &[R, 0, 0, 100, 100, F], &mut g.layers);
            let top = if b.h > 24. { 18 } else { 25 };
            if suffix == "product" {
                exec(b, &[P, 3, 0, top, 52, top, 52, 0, S], &mut g.layers);
            } else {
                exec(b, &[P, 2, 0, top, 100, top, S], &mut g.layers);
                if suffix == "contract" {
                    exec(b, &[P, 2, 0, 100 - top, 100, 100 - top, S], &mut g.layers);
                }
            }
            g.text_rect = Box2::new(
                b.x + 6.,
                b.y + b.h * 0.22,
                (b.w - 12.).max(4.),
                (b.h * if suffix == "contract" { 0.56 } else { 0.72 }).max(4.),
            );
            return Ok(());
        }
        "service" => {
            let mut pb = PathBuilder::new();
            push_round_rect(&mut pb, b, b.h * 0.5);
            emit(
                &mut g.layers,
                &mut pb,
                PresetPathFill::Normal,
                FillRule::Winding,
                true,
                Some(Stroke::default()),
            );
            return Ok(());
        }
        "event" => {
            exec(
                b,
                &[
                    M, 0, 0, L, 76, 0, A, 76, 50, 24, 50, 0, 12, L, 0, 100, L, 18, 50, L, 0, 0, F,
                ],
                &mut g.layers,
            );
            return Ok(());
        }
        "process" => {
            exec(
                b,
                &[
                    Z, 7, 0, 22, 72, 22, 72, 0, 100, 50, 72, 100, 72, 78, 0, 78, F,
                ],
                &mut g.layers,
            );
            return Ok(());
        }
        _ => {}
    }

    // Standard `mxgraph.archimate3.application` box (`square`, `rounded`, or `oct`) + top-right badge.
    let archi = match get("archiType") {
        "" => match suffix {
            "function" | "interaction" => "rounded",
            _ => "square",
        },
        other => other,
    };
    let mut pb = PathBuilder::new();
    match archi {
        "oct" => {
            let c = (b.w.min(b.h) * 0.16).clamp(3., 11.);
            let (x, y, r, d) = (b.x, b.y, b.x + b.w, b.y + b.h);
            pb.move_to(x + c, y);
            pb.line_to(r - c, y);
            pb.line_to(r, y + c);
            pb.line_to(r, d - c);
            pb.line_to(r - c, d);
            pb.line_to(x + c, d);
            pb.line_to(x, d - c);
            pb.line_to(x, y + c);
            pb.close();
        }
        "rounded" => push_round_rect(&mut pb, b, (b.w.min(b.h) * 0.16).clamp(4., 11.)),
        _ => push_round_rect(&mut pb, b, 0.),
    }
    emit(
        &mut g.layers,
        &mut pb,
        PresetPathFill::Normal,
        FillRule::Winding,
        true,
        Some(Stroke::default()),
    );
    let badge = match get("appType") {
        "" => suffix,
        other => other,
    };
    let s = (b.w.min(b.h) * 0.25).clamp(8., 16.);
    let icon_box = Box2::new((b.x + b.w - s - 6.).max(b.x + 2.), b.y + 5., s, s);
    exec(icon_box, badge_ops(badge), &mut g.layers);
    Ok(())
}

fn draw_sysml(raw: &str, k: &str, b: Box2, g: &mut PresetGeometry) -> Result<()> {
    let suffix = k.strip_prefix("mxgraph.sysml.").unwrap_or(k);
    let num = |name: &str, d: f32| {
        crate::formats::drawio::said(raw, name)
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(d)
    };
    g.layers.clear();
    match suffix {
        "package" => {
            exec(b, &[R, 0, 0, 100, 100, F], &mut g.layers);
            let w = num("xSize", b.w * 0.44).clamp(16., b.w * 0.85);
            let h = (b.h * 0.2).clamp(10., 26.).min(b.h);
            let cut = (h * 0.45).min(w * 0.3);
            let mut pb = PathBuilder::new();
            pb.move_to(b.x, b.y + h);
            pb.line_to(b.x + w - cut, b.y + h);
            pb.line_to(b.x + w, b.y + h - cut);
            pb.line_to(b.x + w, b.y);
            emit(
                &mut g.layers,
                &mut pb,
                PresetPathFill::Normal,
                FillRule::Winding,
                false,
                Some(Stroke::default()),
            );
            g.text_rect = Box2::new(
                b.x + 6.,
                b.y + h + 4.,
                (b.w - 12.).max(4.),
                (b.h - h - 8.).max(4.),
            );
        }
        "package2" => {
            exec(
                b,
                &[
                    Z, 6, 0, 0, 44, 0, 50, 20, 100, 20, 100, 100, 0, 100, F, P, 2, 0, 20, 50, 20, S,
                ],
                &mut g.layers,
            );
            g.text_rect = Box2::new(
                b.x + 6.,
                b.y + b.h * 0.24,
                (b.w - 12.).max(4.),
                (b.h * 0.72).max(4.),
            );
        }
        "compDef" | "block" => {
            exec(
                b,
                &[
                    R, 0, 0, 100, 100, F, P, 2, 0, 34, 100, 34, P, 2, 0, 68, 100, 68, R, 84, 7, 10,
                    18, S,
                ],
                &mut g.layers,
            );
            g.text_rect = Box2::new(
                b.x + 6.,
                b.y + 4.,
                (b.w - 12.).max(4.),
                (b.h * 0.32).max(4.),
            );
        }
        "req" | "requirement" => {
            exec(
                b,
                &[
                    R, 0, 0, 100, 100, F, P, 2, 0, 32, 100, 32, P, 2, 10, 52, 34, 52, P, 2, 10, 74,
                    56, 74, S,
                ],
                &mut g.layers,
            );
            g.text_rect = Box2::new(b.x + 6., b.y + 4., (b.w - 12.).max(4.), (b.h * 0.3).max(4.));
        }
        "port" | "port1" | "port2" | "port3" | "port4" | "nestedPort" => {
            exec(b, &[R, 0, 0, 100, 100, F], &mut g.layers);
            match suffix {
                "port2" => exec(
                    b,
                    &[P, 2, 82, 50, 18, 50, P, 3, 42, 26, 18, 50, 42, 74, S],
                    &mut g.layers,
                ),
                "port3" | "port4" => exec(
                    b,
                    &[
                        P, 2, 16, 50, 84, 50, P, 3, 36, 28, 16, 50, 36, 72, P, 3, 64, 28, 84, 50,
                        64, 72, S,
                    ],
                    &mut g.layers,
                ),
                "nestedPort" => exec(b, &[R, 14, 14, 72, 72, S], &mut g.layers),
                _ => exec(
                    b,
                    &[P, 2, 18, 50, 82, 50, P, 3, 58, 26, 82, 50, 58, 74, S],
                    &mut g.layers,
                ),
            }
            g.sites = sites_from_ratios(b, &[(0., 0.5), (1., 0.5), (0.5, 0.), (0.5, 1.)]);
            g.text_rect = Box2::new(b.x - b.w * 0.5, b.y + b.h + 2., b.w * 2., 24.);
        }
        "paramDgm" | "constraintBlock" => {
            let mut pb = PathBuilder::new();
            push_round_rect(&mut pb, b, (b.w.min(b.h) * 0.16).clamp(4., 12.));
            emit(
                &mut g.layers,
                &mut pb,
                PresetPathFill::Normal,
                FillRule::Winding,
                true,
                Some(Stroke::default()),
            );
            exec(
                b,
                &[P, 2, 0, 36, 100, 36, O, 88, 18, 5, 8, S],
                &mut g.layers,
            );
        }
        "consProp" => {
            let mut pb = PathBuilder::new();
            push_round_rect(
                &mut pb,
                Box2::new(b.x + b.w * 0.08, b.y, b.w * 0.92, b.h),
                (b.w.min(b.h) * 0.15).clamp(4., 11.),
            );
            emit(
                &mut g.layers,
                &mut pb,
                PresetPathFill::Normal,
                FillRule::Winding,
                true,
                Some(Stroke::default()),
            );
            exec(
                b,
                &[R, 0, 22, 14, 18, F, R, 0, 60, 14, 18, F],
                &mut g.layers,
            );
            g.sites = sites_from_ratios(
                b,
                &[(0., 0.31), (0., 0.69), (1., 0.5), (0.54, 0.), (0.54, 1.)],
            );
        }
        "itemFlow" => {
            exec(b, &[Z, 3, 8, 10, 92, 50, 8, 90, D], &mut g.layers);
            g.text_rect = Box2::new(b.x - b.w * 0.5, b.y + b.h + 2., b.w * 2., 24.);
        }
        "callBehAct" => {
            let mut pb = PathBuilder::new();
            push_round_rect(&mut pb, b, (b.w.min(b.h) * 0.18).clamp(4., 12.));
            emit(
                &mut g.layers,
                &mut pb,
                PresetPathFill::Normal,
                FillRule::Winding,
                true,
                Some(Stroke::default()),
            );
            exec(
                b,
                &[
                    P, 4, 80, 92, 80, 76, 94, 76, 94, 92, P, 2, 87, 66, 87, 92, S,
                ],
                &mut g.layers,
            );
        }
        "sendSigAct" => {
            exec(
                b,
                &[
                    Z, 5, 0, 0, 80, 0, 100, 50, 80, 100, 0, 100, F, P, 2, 10, 0, 10, 100, S,
                ],
                &mut g.layers,
            );
            g.text_rect = Box2::new(
                b.x + b.w * 0.12,
                b.y + 4.,
                (b.w * 0.7).max(4.),
                (b.h - 8.).max(4.),
            );
        }
        "accEvent" => {
            exec(
                b,
                &[
                    Z, 5, 0, 0, 100, 0, 100, 100, 0, 100, 18, 50, F, P, 2, 92, 14, 92, 86, S,
                ],
                &mut g.layers,
            );
            g.text_rect = Box2::new(
                b.x + b.w * 0.2,
                b.y + 4.,
                (b.w * 0.72).max(4.),
                (b.h - 8.).max(4.),
            );
        }
        "timeEvent" => {
            exec(
                b,
                &[
                    Z, 6, 8, 6, 92, 6, 50, 50, 92, 94, 8, 94, 50, 50, F, P, 2, 0, 6, 100, 6, P, 2,
                    0, 94, 100, 94, S,
                ],
                &mut g.layers,
            );
            g.text_rect = Box2::new(b.x - b.w * 0.5, b.y + b.h + 2., b.w * 2., 24.);
        }
        "useCaseExtPt" => {
            exec(
                b,
                &[O, 50, 50, 50, 50, F, P, 2, 6, 48, 94, 48, S],
                &mut g.layers,
            );
            g.text_rect = Box2::new(b.x + b.w * 0.14, b.y + 6., b.w * 0.72, b.h * 0.38);
        }
        "submachineState" => {
            let mut pb = PathBuilder::new();
            push_round_rect(&mut pb, b, (b.w.min(b.h) * 0.18).clamp(4., 12.));
            emit(
                &mut g.layers,
                &mut pb,
                PresetPathFill::Normal,
                FillRule::Winding,
                true,
                Some(Stroke::default()),
            );
            exec(
                b,
                &[O, 78, 80, 5, 8, O, 92, 80, 5, 8, P, 2, 83, 80, 87, 80, S],
                &mut g.layers,
            );
        }
        "region" => {
            let mut pb = PathBuilder::new();
            push_round_rect(&mut pb, b, (b.w.min(b.h) * 0.12).clamp(4., 12.));
            emit(
                &mut g.layers,
                &mut pb,
                PresetPathFill::Normal,
                FillRule::Winding,
                false,
                Some(Stroke {
                    dash: vec![6., 4.],
                    ..Stroke::default()
                }),
            );
        }
        "x" => {
            exec(
                b,
                &[P, 2, 0, 0, 100, 100, P, 2, 100, 0, 0, 100, S],
                &mut g.layers,
            );
        }
        _ => {
            exec(
                b,
                &[R, 0, 0, 100, 100, F, P, 2, 0, 28, 100, 28, S],
                &mut g.layers,
            );
        }
    }
    Ok(())
}

fn draw_lean_vsm(k: &str, b: Box2, g: &mut PresetGeometry) -> Result<()> {
    let suffix = k.strip_prefix("mxgraph.lean_mapping.").unwrap_or(k);
    g.layers.clear();
    match suffix {
        "manufacturing_process" | "production_control" => {
            exec(
                b,
                &[R, 0, 0, 100, 100, F, P, 2, 0, 28, 100, 28, S],
                &mut g.layers,
            );
            if suffix == "production_control" {
                exec(b, &[P, 2, 50, 28, 50, 100, S], &mut g.layers);
            }
            g.text_rect = Box2::new(
                b.x + 4.,
                b.y + b.h * 0.3,
                (b.w - 8.).max(4.),
                (b.h * 0.66).max(4.),
            );
        }
        "shared_process" | "Manufacturing_process_shared" => {
            exec(
                b,
                &[
                    R, 0, 0, 100, 100, F, R, 0, 0, 100, 28, P, 2, 0, 14, 100, 14, S,
                ],
                &mut g.layers,
            );
            if let Some(band) = g.layers.get_mut(1) {
                band.role = PresetPathFill::DarkenLess;
                band.fill = Some(DEFAULT_FILL);
            }
            g.text_rect = Box2::new(
                b.x + 4.,
                b.y + b.h * 0.3,
                (b.w - 8.).max(4.),
                (b.h * 0.66).max(4.),
            );
        }
        "data_box" => {
            exec(
                b,
                &[
                    R, 0, 0, 100, 100, F, P, 2, 0, 25, 100, 25, P, 2, 0, 50, 100, 50, P, 2, 0, 75,
                    100, 75, S,
                ],
                &mut g.layers,
            );
        }
        "outside_sources" | "warehouse" => {
            exec(
                b,
                &[
                    Z, 9, 0, 100, 0, 26, 33, 0, 33, 26, 66, 0, 66, 26, 100, 0, 100, 100, 0, 100, F,
                ],
                &mut g.layers,
            );
            g.text_rect = Box2::new(
                b.x + 4.,
                b.y + b.h * 0.28,
                (b.w - 8.).max(4.),
                (b.h * 0.68).max(4.),
            );
        }
        "inventory_box" => {
            exec(
                b,
                &[
                    Z, 3, 50, 0, 100, 100, 0, 100, F, P, 2, 50, 44, 50, 84, P, 2, 40, 44, 60, 44,
                    P, 2, 40, 84, 60, 84, S,
                ],
                &mut g.layers,
            );
            g.text_rect = Box2::new(b.x - b.w * 0.25, b.y + b.h + 2., b.w * 1.5, 24.);
        }
        "supermarket" => {
            exec(
                b,
                &[
                    P, 4, 0, 0, 100, 0, 100, 100, 0, 100, P, 2, 0, 33, 100, 33, P, 2, 0, 67, 100,
                    67, S,
                ],
                &mut g.layers,
            );
        }
        "buffer_or_safety_stock" => {
            exec(
                b,
                &[
                    R, 14, 0, 72, 100, F, P, 2, 14, 33, 86, 33, P, 2, 14, 67, 86, 67, S,
                ],
                &mut g.layers,
            );
        }
        "fifo_sequence_flow" | "fifo_lane" => {
            exec(
                b,
                &[
                    P, 2, 0, 8, 100, 8, P, 2, 0, 92, 100, 92, P, 2, 12, 50, 86, 50, P, 3, 68, 26,
                    88, 50, 68, 74, S,
                ],
                &mut g.layers,
            );
        }
        "production_kanban" => {
            exec(
                b,
                &[Z, 5, 0, 0, 78, 0, 100, 24, 100, 100, 0, 100, F],
                &mut g.layers,
            );
        }
        "withdrawal_kanban" => {
            exec(
                b,
                &[
                    Z, 5, 0, 0, 78, 0, 100, 24, 100, 100, 0, 100, F, P, 2, 8, 42, 42, 8, P, 2, 56,
                    92, 92, 56, H, 3,
                ],
                &mut g.layers,
            );
        }
        "signal_kanban" => {
            exec(
                b,
                &[
                    Z, 3, 0, 0, 100, 0, 50, 100, F, Z, 3, 16, 12, 84, 12, 50, 78, S,
                ],
                &mut g.layers,
            );
        }
        "kanban_post" => {
            exec(
                b,
                &[
                    Z, 4, 16, 0, 84, 0, 100, 42, 0, 42, F, P, 2, 50, 42, 50, 96, P, 2, 22, 96, 78,
                    96, S,
                ],
                &mut g.layers,
            );
        }
        "push_arrow" => {
            exec(
                b,
                &[
                    Z, 7, 0, 24, 68, 24, 68, 0, 100, 50, 68, 100, 68, 76, 0, 76, F, R, 10, 32, 16,
                    36, R, 38, 32, 16, 36, D,
                ],
                &mut g.layers,
            );
        }
        "physical_pull" => {
            exec(
                b,
                &[A, 50, 52, 38, 38, 4, 21, S, Z, 3, 66, 8, 92, 28, 62, 34, D],
                &mut g.layers,
            );
            g.text_rect = Box2::new(b.x - b.w * 0.25, b.y + b.h + 2., b.w * 1.5, 24.);
        }
        "electronic_info_flow_edge" | "electronic_information" => {
            exec(
                b,
                &[
                    P, 4, 0, 56, 52, 20, 44, 78, 94, 42, P, 3, 74, 30, 96, 40, 82, 64, S,
                ],
                &mut g.layers,
            );
        }
        "manual_info_flow_edge" | "manual_information" => {
            exec(
                b,
                &[P, 2, 0, 50, 94, 50, P, 3, 74, 24, 96, 50, 74, 76, S],
                &mut g.layers,
            );
        }
        "timeline" | "time_line" => {
            exec(
                b,
                &[
                    P, 10, 0, 16, 22, 16, 22, 84, 46, 84, 46, 16, 70, 16, 70, 84, 92, 84, 92, 16,
                    100, 16, S,
                ],
                &mut g.layers,
            );
        }
        "operator" => {
            exec(
                b,
                &[O, 50, 46, 18, 18, F, A, 50, 50, 42, 42, 6, 18, S],
                &mut g.layers,
            );
            g.text_rect = Box2::new(b.x - b.w * 0.25, b.y + b.h + 2., b.w * 1.5, 24.);
        }
        "truck_shipment" | "shipment" => {
            exec(
                b,
                &[
                    R, 0, 8, 68, 64, F, Z, 5, 68, 28, 88, 28, 100, 48, 100, 72, 68, 72, F, O, 22,
                    82, 11, 14, O, 82, 82, 11, 14, D,
                ],
                &mut g.layers,
            );
        }
        "kaizen_lightening_burst" => {
            exec(
                b,
                &[
                    Z, 12, 50, 0, 64, 22, 92, 10, 78, 38, 100, 54, 76, 66, 88, 94, 56, 78, 38, 100,
                    30, 74, 0, 82, 22, 52, L, 4, 20, L, 34, 26, L, 50, 0, F,
                ],
                &mut g.layers,
            );
        }
        "load_leveling" => {
            exec(
                b,
                &[
                    R, 0, 0, 100, 100, F, P, 2, 33, 0, 33, 100, P, 2, 67, 0, 67, 100, O, 16, 50, 9,
                    24, P, 2, 42, 26, 58, 74, P, 2, 58, 26, 42, 74, O, 84, 50, 9, 24, S,
                ],
                &mut g.layers,
            );
        }
        "go_see_production_scheduling" => {
            exec(
                b,
                &[
                    O, 28, 56, 18, 24, O, 72, 56, 18, 24, P, 2, 46, 52, 54, 52, P, 2, 10, 52, 2,
                    24, P, 2, 90, 52, 98, 24, S,
                ],
                &mut g.layers,
            );
        }
        "sequenced_pull_ball" => {
            exec(
                b,
                &[O, 50, 50, 46, 46, F, O, 50, 50, 32, 32, S],
                &mut g.layers,
            );
        }
        _ => {
            exec(
                b,
                &[R, 0, 0, 100, 100, F, P, 2, 0, 24, 100, 24, S],
                &mut g.layers,
            );
        }
    }
    Ok(())
}

pub(crate) fn draw(raw: &str, k: &str, b: Box2, g: &mut PresetGeometry) -> Result<bool> {
    if !is_known(k) {
        return Ok(false);
    }
    if k.starts_with("mxgraph.archimate3.")
        || k.starts_with("mxgraph.archimate.")
        || ARCHIMATE.iter().any(|s| s.key == k)
    {
        draw_archimate(raw, k, b, g)?;
        return Ok(true);
    }
    if k.starts_with("mxgraph.sysml.") {
        draw_sysml(raw, k, b, g)?;
        return Ok(true);
    }
    if k.starts_with("mxgraph.lean_mapping.") {
        draw_lean_vsm(k, b, g)?;
        return Ok(true);
    }
    Ok(false)
}

pub(crate) fn ink(k: &str, i: usize, s: &mut Shape) {
    if is_known(k) {
        let dashed = if k.ends_with("grouping") || k == "archGrouping" {
            &[0usize, 1][..]
        } else if k == "mxgraph.sysml.region" {
            &[0][..]
        } else {
            &[]
        };
        apply_role_ink(s, dashed, i);
    }
}

/// Connector relationship & specialist element choices for `Ctrl+E` Edit Style.
pub(crate) fn edge_choices(raw: &str, rtl: bool) -> Vec<(String, String)> {
    let name = |en: &str, ar: &str| if rtl { ar.to_owned() } else { en.to_owned() };
    let mut rows = Vec::new();
    for (en, ar, options) in [
        (
            "ArchiMate · Composition",
            "أرشيميت · تركيب",
            "dashed=0;startArrow=diamondThin;startFill=1;endArrow=none;",
        ),
        (
            "ArchiMate · Aggregation",
            "أرشيميت · تجميع",
            "dashed=0;startArrow=diamondThin;startFill=0;endArrow=none;",
        ),
        (
            "ArchiMate · Assignment",
            "أرشيميت · إسناد",
            "dashed=0;startArrow=oval;startFill=1;endArrow=block;endFill=1;",
        ),
        (
            "ArchiMate · Realization",
            "أرشيميت · تحقيق",
            "dashed=1;dashPattern=6 4;startArrow=none;endArrow=block;endFill=0;",
        ),
        (
            "ArchiMate · Serving",
            "أرشيميت · خدمة",
            "dashed=0;startArrow=none;endArrow=open;endFill=0;",
        ),
        (
            "ArchiMate · Access",
            "أرشيميت · وصول",
            "dashed=1;dashPattern=2 3;startArrow=none;endArrow=open;endFill=0;",
        ),
        (
            "ArchiMate · Influence",
            "أرشيميت · تأثير",
            "dashed=1;dashPattern=6 4;startArrow=none;endArrow=open;endFill=0;",
        ),
        (
            "ArchiMate · Triggering",
            "أرشيميت · قدح",
            "dashed=0;startArrow=none;endArrow=block;endFill=1;",
        ),
        (
            "ArchiMate · Flow",
            "أرشيميت · تدفق",
            "dashed=1;dashPattern=6 4;startArrow=none;endArrow=block;endFill=1;",
        ),
        (
            "ArchiMate · Specialization",
            "أرشيميت · تخصيص",
            "dashed=0;startArrow=none;endArrow=block;endFill=0;",
        ),
        (
            "SysML · Containment",
            "SysML · احتواء",
            "dashed=0;startArrow=circlePlus;startFill=0;endArrow=none;",
        ),
        (
            "SysML · Satisfy / Verify / Allocate",
            "SysML · استيفاء أو تحقق أو تخصيص",
            "dashed=1;dashPattern=6 4;startArrow=none;endArrow=open;endFill=0;",
        ),
        (
            "Schematic · Right-angle wire or pipe",
            "مخطط هندسي · خط قائم الزوايا",
            "edgeStyle=orthogonalEdgeStyle;rounded=0;dashed=0;startArrow=none;endArrow=none;",
        ),
        (
            "Schematic · T-junction dot at end",
            "مخطط هندسي · نقطة تفرع عند النهاية",
            "edgeStyle=orthogonalEdgeStyle;rounded=0;dashed=0;startArrow=none;endArrow=oval;endFill=1;endSize=5;",
        ),
    ] {
        let mut line = format!("{};", raw.trim_end_matches(';'));
        for key in [
            "startArrow",
            "endArrow",
            "startFill",
            "endFill",
            "startSize",
            "endSize",
            "dashed",
            "dashPattern",
        ] {
            edit::set_style(&mut line, key, None);
        }
        line.push_str(options);
        rows.push((name(en, ar), line));
    }
    rows
}

pub(crate) fn node_choices(raw: &str, rtl: bool) -> Vec<(String, String)> {
    let name = |en: &str, ar: &str| if rtl { ar.to_owned() } else { en.to_owned() };
    let k = super::key(raw);
    if k.starts_with("mxgraph.archimate") || ARCHIMATE.iter().any(|s| s.key == k) {
        let mut base = format!("{};", raw.trim_end_matches(';'));
        for key in [
            "shape",
            "appType",
            "archiType",
            "techType",
            "junctionType",
            "rosoomArchimate",
            "perimeter",
            "verticalLabelPosition",
            "verticalAlign",
            "whiteSpace",
        ] {
            edit::set_style(&mut base, key, None);
        }
        let mut rows = vec![(
            name(
                "ArchiMate · Keep current style",
                "أرشيميت · إبقاء النمط الحالي",
            ),
            raw.to_owned(),
        )];
        for e in super::LIBRARY.iter().filter(|e| e.group == "ArchiMate") {
            if let Some(s) = archimate_style(e.key) {
                rows.push((name(e.en, e.ar), format!("{base}{s}")));
            }
        }
        return rows;
    }
    if k.starts_with("mxgraph.sysml.port") {
        let mut base = format!("{};", raw.trim_end_matches(';'));
        edit::set_style(&mut base, "shape", None);
        return vec![
            (
                name("SysML · Keep current port", "SysML · إبقاء المنفذ الحالي"),
                raw.to_owned(),
            ),
            (
                name("Flow port (in)", "منفذ تدفق داخلي"),
                format!("{base}shape=mxgraph.sysml.port1;"),
            ),
            (
                name("Flow port (out)", "منفذ تدفق خارجي"),
                format!("{base}shape=mxgraph.sysml.port2;"),
            ),
            (
                name("Flow port (inout)", "منفذ تدفق ثنائي"),
                format!("{base}shape=mxgraph.sysml.port3;"),
            ),
        ];
    }
    Vec::new()
}
