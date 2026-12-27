// SPDX-License-Identifier: MPL-2.0
//! Story #125: Electrical (`mxgraph.electrical.*`), Pipes & P&ID (`mxgraph.pid.*`,
//! `mxgraph.pid2*`), and Fluid Power (`mxgraph.fluid_power.*`) shapes with exact
//! perimeter connection points (`ports`), right-angle routing defaults, and
//! solder / junction dots where lines join.

use super::bytecode::{
    A, D, F, H, L, M, O, P, Q, R, S, Z, apply_role_ink, emit, exec, format_points_style, push_oval,
    sites_from_ratios,
};
use crate::{
    Box2, Color, Fill, FillRule, PathBuilder, PresetGeometry, PresetPathFill, Shape, edit,
};
use anyhow::Result;

struct RoleAlias {
    role: &'static str,
    native: &'static str,
}

const ROLES: &[RoleAlias] = &[
    RoleAlias {
        role: "elSourceAc",
        native: "shape=mxgraph.electrical.signal_sources.source;elSignalType=ac;",
    },
    RoleAlias {
        role: "elSourceDc",
        native: "shape=mxgraph.electrical.signal_sources.source;elSignalType=dc1;",
    },
    RoleAlias {
        role: "elLogicAnd",
        native: "shape=mxgraph.electrical.logic_gates.logic_gate;operation=and;",
    },
    RoleAlias {
        role: "elLogicNand",
        native: "shape=mxgraph.electrical.logic_gates.logic_gate;operation=and;negating=1;",
    },
    RoleAlias {
        role: "elLogicOr",
        native: "shape=mxgraph.electrical.logic_gates.logic_gate;operation=or;",
    },
    RoleAlias {
        role: "elLogicNor",
        native: "shape=mxgraph.electrical.logic_gates.logic_gate;operation=or;negating=1;",
    },
    RoleAlias {
        role: "elLogicXor",
        native: "shape=mxgraph.electrical.logic_gates.logic_gate;operation=xor;",
    },
    RoleAlias {
        role: "pidGateValve",
        native: "shape=mxgraph.pid2valves.valve;valveType=gate;",
    },
    RoleAlias {
        role: "pidGlobeValve",
        native: "shape=mxgraph.pid2valves.valve;valveType=globe;",
    },
    RoleAlias {
        role: "pidBallValve",
        native: "shape=mxgraph.pid2valves.valve;valveType=ball;",
    },
    RoleAlias {
        role: "pidCheckValve",
        native: "shape=mxgraph.pid2valves.valve;valveType=check;",
    },
    RoleAlias {
        role: "pidControlValve",
        native: "shape=mxgraph.pid2valves.valve;valveType=gate;actuator=diaphragm;",
    },
    RoleAlias {
        role: "pidInstField",
        native: "shape=mxgraph.pid2inst.discInst;mounting=field;",
    },
    RoleAlias {
        role: "pidInstRoom",
        native: "shape=mxgraph.pid2inst.discInst;mounting=room;",
    },
];

pub(crate) fn is_known(k: &str) -> bool {
    if k.starts_with("mxgraph.") {
        k.starts_with("mxgraph.electrical.")
            || k.starts_with("mxgraph.pid.")
            || k.starts_with("mxgraph.pid2")
            || k.starts_with("mxgraph.fluid_power.")
    } else {
        (k.starts_with("el") || k.starts_with("pid")) && ROLES.iter().any(|r| r.role == k)
    }
}

pub(crate) fn is_schematic_style(raw: &str) -> bool {
    is_known(super::key(raw))
}

/// Exact normalized `(x, y)` perimeter connection points (`ports`) for each engineering shape.
pub(crate) fn ports_of(raw: &str) -> Option<&'static [(f32, f32)]> {
    let expanded = ROLES
        .iter()
        .find(|r| r.role == raw)
        .map(|r| r.native)
        .unwrap_or(raw);
    let k = super::key(expanded);
    if !is_known(k) {
        return None;
    }
    let get = |name: &str| crate::formats::drawio::said(expanded, name).unwrap_or("");
    Some(match k {
        "mxgraph.electrical.resistors.potentiometer_1"
        | "mxgraph.electrical.resistors.potentiometer_2" => &[(0., 0.5), (1., 0.5), (0.5, 0.)],
        "mxgraph.electrical.inductors.transformer_1"
        | "mxgraph.electrical.inductors.transformer_2" => {
            &[(0., 0.15), (0., 0.85), (1., 0.15), (1., 0.85)]
        }
        "mxgraph.electrical.transistors.npn_transistor_1"
        | "mxgraph.electrical.transistors.pnp_transistor_1"
        | "mxgraph.electrical.mosfets1.n-channel_mosfet_1"
        | "mxgraph.electrical.mosfets1.p-channel_mosfet_1" => &[(0., 0.5), (0.7, 0.), (0.7, 1.)],
        "mxgraph.electrical.abstract.operational_amp_1"
        | "mxgraph.electrical.abstract.operational_amp_2"
        | "mxgraph.electrical.logic_gates.logic_gate" => &[(0., 0.25), (0., 0.75), (1., 0.5)],
        "mxgraph.electrical.signal_sources.source" => &[(0.5, 0.), (0.5, 1.)],
        "mxgraph.electrical.signal_sources.protective_earth"
        | "mxgraph.electrical.signal_sources.chassis"
        | "mxgraph.electrical.signal_sources.signal_ground"
        | "mxgraph.fluid_power.x11450" => &[(0.5, 0.)],
        "mxgraph.fluid_power.x11490" | "mxgraph.fluid_power.x11390" => &[(0.5, 1.)],
        "mxgraph.electrical.electro-mechanical.spdt" => &[(0., 0.5), (1., 0.25), (1., 0.75)],
        "mxgraph.electrical.abstract.node"
        | "mxgraph.pid2inst.discInst"
        | "mxgraph.pid2inst.sharedCont"
        | "mxgraph.pid.heat_exchangers.shell_and_tube_heat_exchanger_1"
        | "mxgraph.pid.heat_exchangers.condenser"
        | "mxgraph.fluid_power.x11520" => &[(0.5, 0.), (1., 0.5), (0.5, 1.), (0., 0.5)],
        "mxgraph.pid2valves.valve" if !get("actuator").is_empty() => {
            &[(0., 0.72), (1., 0.72), (0.5, 0.)]
        }
        "mxgraph.pid.pumps.centrifugal_pump_1" => &[(0., 0.5), (1., 0.18)],
        "mxgraph.pid.vessels.pressurized_vessel" | "mxgraph.pid.vessels.tower" => &[
            (0.5, 0.),
            (0.5, 1.),
            (0., 0.25),
            (0., 0.5),
            (0., 0.75),
            (1., 0.25),
            (1., 0.5),
            (1., 0.75),
        ],
        "mxgraph.pid.vessels.storage_tank" => &[
            (0.5, 0.),
            (0., 0.35),
            (0., 0.8),
            (1., 0.35),
            (1., 0.8),
            (0.5, 1.),
        ],
        "mxgraph.fluid_power.x10020" => &[(0.25, 0.), (0.25, 1.), (0.75, 0.), (0.75, 1.)],
        "mxgraph.fluid_power.x10050" => &[
            (0.32, 0.),
            (0.24, 1.),
            (0.42, 1.),
            (0.72, 0.),
            (0.64, 1.),
            (0.82, 1.),
        ],
        "mxgraph.fluid_power.x10090" => &[
            (0.18, 0.),
            (0.36, 0.),
            (0.18, 1.),
            (0.36, 1.),
            (0.64, 0.),
            (0.82, 0.),
            (0.64, 1.),
            (0.82, 1.),
        ],
        "mxgraph.fluid_power.x10150" => &[(0.42, 0.), (0.58, 0.), (0.42, 1.), (0.58, 1.)],
        "mxgraph.fluid_power.x10450"
        | "mxgraph.fluid_power.x10850"
        | "mxgraph.fluid_power.x10870"
        | "mxgraph.fluid_power.x10910"
        | "mxgraph.fluid_power.x10940" => &[(0.5, 0.), (0.5, 1.)],
        "mxgraph.fluid_power.x11250" => &[(0.12, 1.), (1., 0.5)],
        "mxgraph.fluid_power.x11290" => &[(0.12, 1.), (0.72, 1.), (1., 0.5)],
        _ => &[(0., 0.5), (1., 0.5)],
    })
}

pub(crate) fn style(key: &str) -> Option<String> {
    if !is_known(key) {
        return None;
    }
    if let Some(alias) = ROLES.iter().find(|r| r.role == key) {
        let pts = ports_of(alias.native)
            .map(format_points_style)
            .unwrap_or_default();
        let label_pos = if key.starts_with("pidInst") {
            ""
        } else {
            "verticalLabelPosition=bottom;verticalAlign=top;"
        };
        return Some(format!(
            "{}{pts}{label_pos}whiteSpace=wrap;rosoomEng={key};",
            alias.native
        ));
    }
    if !is_known(key) {
        return None;
    }
    let pts = ports_of(key).map(format_points_style).unwrap_or_default();
    let label_pos = if matches!(
        key,
        "mxgraph.pid2inst.sharedCont"
            | "mxgraph.pid.vessels.pressurized_vessel"
            | "mxgraph.pid.vessels.storage_tank"
            | "mxgraph.pid.vessels.tower"
    ) {
        ""
    } else {
        "verticalLabelPosition=bottom;verticalAlign=top;"
    };
    Some(format!("shape={key};{pts}{label_pos}whiteSpace=wrap;"))
}

pub(crate) fn resolve_entry(raw: &str) -> Option<&'static str> {
    if let Some(role) = crate::formats::drawio::said(raw, "rosoomEng")
        && let Some(alias) = ROLES.iter().find(|r| r.role == role)
    {
        return Some(alias.role);
    }
    let k = super::key(raw);
    let get = |name: &str| crate::formats::drawio::said(raw, name).unwrap_or("");
    match k {
        "mxgraph.electrical.signal_sources.source" => Some(if get("elSignalType") == "dc1" {
            "elSourceDc"
        } else {
            "elSourceAc"
        }),
        "mxgraph.electrical.logic_gates.logic_gate" => {
            let neg = get("negating") == "1";
            Some(match (get("operation"), neg) {
                ("and", true) => "elLogicNand",
                ("or", false) => "elLogicOr",
                ("or", true) => "elLogicNor",
                ("xor", _) => "elLogicXor",
                _ => "elLogicAnd",
            })
        }
        "mxgraph.pid2valves.valve" => {
            if !get("actuator").is_empty() {
                return Some("pidControlValve");
            }
            Some(match get("valveType") {
                "globe" => "pidGlobeValve",
                "ball" => "pidBallValve",
                "check" => "pidCheckValve",
                _ => "pidGateValve",
            })
        }
        "mxgraph.pid2inst.discInst" => Some(if get("mounting") == "room" {
            "pidInstRoom"
        } else {
            "pidInstField"
        }),
        _ => None,
    }
}

pub(crate) fn size(key: &str) -> Option<(f32, f32)> {
    Some(match key {
        "mxgraph.electrical.resistors.resistor_1" | "mxgraph.electrical.resistors.resistor_2" => {
            (80., 28.)
        }
        "mxgraph.electrical.resistors.potentiometer_1" => (80., 36.),
        "mxgraph.electrical.capacitors.capacitor_1"
        | "mxgraph.electrical.capacitors.capacitor_2"
        | "mxgraph.electrical.miscellaneous.monocell_battery" => (64., 36.),
        "mxgraph.electrical.inductors.inductor_3" => (84., 28.),
        "mxgraph.electrical.inductors.transformer_1" => (68., 72.),
        "mxgraph.electrical.diodes.diode" | "mxgraph.electrical.diodes.zener_diode_2" => (72., 32.),
        "mxgraph.electrical.opto_electronics.led_2" => (72., 40.),
        "mxgraph.electrical.transistors.npn_transistor_1"
        | "mxgraph.electrical.transistors.pnp_transistor_1"
        | "mxgraph.electrical.mosfets1.n-channel_mosfet_1" => (64., 68.),
        "mxgraph.electrical.abstract.operational_amp_1" => (80., 64.),
        "elSourceAc" | "elSourceDc" => (48., 48.),
        "mxgraph.electrical.signal_sources.protective_earth"
        | "mxgraph.electrical.signal_sources.chassis" => (28., 32.),
        "mxgraph.electrical.electro-mechanical.simple_switch"
        | "mxgraph.electrical.miscellaneous.fuse_2" => (72., 28.),
        "mxgraph.electrical.electro-mechanical.spdt" => (72., 40.),
        "elLogicAnd" | "elLogicOr" => (76., 48.),
        "elLogicNand" | "elLogicNor" | "elLogicXor" => (80., 48.),
        "mxgraph.electrical.logic_gates.inverter_2" => (72., 44.),
        "mxgraph.electrical.abstract.node" => (14., 14.),
        "mxgraph.pid.piping.double_flange" => (96., 28.),
        "mxgraph.pid.piping.concentric_reducer" => (56., 36.),
        "pidGateValve" | "pidGlobeValve" | "pidBallValve" | "pidCheckValve" => (60., 32.),
        "pidControlValve" => (60., 52.),
        "mxgraph.pid.pumps.centrifugal_pump_1"
        | "mxgraph.pid.compressors.centrifugal_compressor" => (64., 56.),
        "mxgraph.pid.pumps.gear_pump" => (56., 64.),
        "mxgraph.pid.vessels.pressurized_vessel" => (64., 124.),
        "mxgraph.pid.vessels.storage_tank" => (88., 96.),
        "mxgraph.pid.vessels.tower" => (58., 148.),
        "mxgraph.pid.heat_exchangers.shell_and_tube_heat_exchanger_1" => (68., 68.),
        "mxgraph.pid.heat_exchangers.condenser" => (64., 64.),
        "pidInstField" | "pidInstRoom" | "mxgraph.pid2inst.sharedCont" => (48., 48.),
        "mxgraph.fluid_power.x10020" => (76., 44.),
        "mxgraph.fluid_power.x10050" => (96., 44.),
        "mxgraph.fluid_power.x10090" => (84., 44.),
        "mxgraph.fluid_power.x10150" => (124., 44.),
        "mxgraph.fluid_power.x10380" | "mxgraph.fluid_power.x10580" => (64., 32.),
        "mxgraph.fluid_power.x10450" => (52., 56.),
        "mxgraph.fluid_power.x11250" | "mxgraph.fluid_power.x11290" => (100., 44.),
        "mxgraph.fluid_power.x10850"
        | "mxgraph.fluid_power.x10910"
        | "mxgraph.fluid_power.x10940"
        | "mxgraph.fluid_power.x11520" => (52., 52.),
        "mxgraph.fluid_power.x10870" => (56., 56.),
        "mxgraph.fluid_power.x11450" => (56., 40.),
        "mxgraph.fluid_power.x11490" => (36., 68.),
        _ => return None,
    })
}

pub(crate) fn draw(raw: &str, k: &str, b: Box2, g: &mut PresetGeometry) -> Result<bool> {
    if !is_known(k) {
        return Ok(false);
    }
    if let Some(alias) = ROLES.iter().find(|r| r.role == k) {
        return draw(alias.native, super::key(alias.native), b, g);
    }
    let get = |name: &str| crate::formats::drawio::said(raw, name).unwrap_or("");
    g.layers.clear();

    if let Some(el) = k.strip_prefix("mxgraph.electrical.") {
        match el {
            "resistors.resistor_1" => {
                exec(
                    b,
                    &[
                        R, 18, 22, 64, 56, F, P, 2, 0, 50, 18, 50, P, 2, 82, 50, 100, 50, S,
                    ],
                    &mut g.layers,
                );
            }
            "resistors.resistor_2" => {
                exec(
                    b,
                    &[
                        P, 10, 0, 50, 16, 50, 22, 18, 34, 82, 46, 18, 58, 82, 70, 18, 78, 82, 84,
                        50, 100, 50, S,
                    ],
                    &mut g.layers,
                );
            }
            "resistors.potentiometer_1" | "resistors.potentiometer_2" => {
                exec(
                    b,
                    &[
                        R, 18, 28, 64, 44, F, P, 2, 0, 50, 18, 50, P, 2, 82, 50, 100, 50, P, 2, 50,
                        0, 50, 28, P, 3, 40, 16, 50, 28, 60, 16, S,
                    ],
                    &mut g.layers,
                );
            }
            "capacitors.capacitor_1" => {
                exec(
                    b,
                    &[
                        P, 2, 0, 50, 44, 50, P, 2, 56, 50, 100, 50, P, 2, 44, 12, 44, 88, P, 2, 56,
                        12, 56, 88, S,
                    ],
                    &mut g.layers,
                );
            }
            "capacitors.capacitor_2" => {
                exec(
                    b,
                    &[
                        P, 2, 0, 50, 44, 50, P, 2, 56, 50, 100, 50, P, 2, 44, 12, 44, 88, M, 64,
                        12, Q, 48, 50, 64, 88, P, 2, 22, 22, 34, 22, P, 2, 28, 14, 28, 30, S,
                    ],
                    &mut g.layers,
                );
            }
            "inductors.inductor_3" | "inductors.inductor_1" | "inductors.inductor_5" => {
                exec(
                    b,
                    &[
                        P, 2, 0, 50, 14, 50, A, 23, 50, 9, 34, 18, 6, A, 41, 50, 9, 34, 18, 6, A,
                        59, 50, 9, 34, 18, 6, A, 77, 50, 9, 34, 18, 6, P, 2, 86, 50, 100, 50, S,
                    ],
                    &mut g.layers,
                );
            }
            "inductors.transformer_1" | "inductors.transformer_2" => {
                exec(
                    b,
                    &[
                        P, 2, 0, 15, 30, 15, A, 30, 27, 10, 12, 0, 12, A, 30, 50, 10, 11, 0, 12, A,
                        30, 73, 10, 12, 0, 12, P, 2, 30, 85, 0, 85, P, 2, 46, 12, 46, 88, P, 2, 54,
                        12, 54, 88, P, 2, 100, 15, 70, 15, A, 70, 27, 10, 12, 12, 24, A, 70, 50,
                        10, 11, 12, 24, A, 70, 73, 10, 12, 12, 24, P, 2, 70, 85, 100, 85, S,
                    ],
                    &mut g.layers,
                );
            }
            "diodes.diode" => {
                exec(
                    b,
                    &[
                        Z, 3, 28, 16, 72, 50, 28, 84, F, P, 2, 0, 50, 28, 50, P, 2, 72, 50, 100,
                        50, P, 2, 72, 16, 72, 84, S,
                    ],
                    &mut g.layers,
                );
            }
            "diodes.zener_diode_2" | "diodes.zener_diode_1" => {
                exec(
                    b,
                    &[
                        Z, 3, 28, 18, 70, 50, 28, 82, F, P, 2, 0, 50, 28, 50, P, 2, 70, 50, 100,
                        50, P, 4, 62, 14, 70, 22, 70, 78, 78, 86, S,
                    ],
                    &mut g.layers,
                );
            }
            "opto_electronics.led_2" | "opto_electronics.led_1" => {
                exec(
                    b,
                    &[
                        Z, 3, 26, 20, 68, 50, 26, 80, F, P, 2, 0, 50, 26, 50, P, 2, 68, 50, 100,
                        50, P, 2, 68, 20, 68, 80, P, 2, 46, 18, 62, 2, P, 3, 52, 2, 62, 2, 62, 14,
                        P, 2, 62, 22, 78, 6, P, 3, 68, 6, 78, 6, 78, 18, S,
                    ],
                    &mut g.layers,
                );
            }
            "transistors.npn_transistor_1" | "transistors.pnp_transistor_1" => {
                let pnp = el.starts_with("transistors.pnp");
                exec(
                    b,
                    &[
                        O, 54, 50, 40, 40, F, P, 2, 0, 50, 34, 50, P, 2, 34, 24, 34, 76, P, 3, 34,
                        36, 70, 16, 70, 0, P, 3, 34, 64, 70, 84, 70, 100, S,
                    ],
                    &mut g.layers,
                );
                if pnp {
                    exec(b, &[Z, 3, 40, 67, 56, 68, 49, 80, D], &mut g.layers);
                } else {
                    exec(b, &[Z, 3, 66, 82, 50, 81, 57, 69, D], &mut g.layers);
                }
            }
            "mosfets1.n-channel_mosfet_1" | "mosfets1.p-channel_mosfet_1" => {
                exec(
                    b,
                    &[
                        O, 54, 50, 40, 40, F, P, 3, 0, 50, 30, 50, 30, 74, P, 2, 30, 26, 30, 74, P,
                        2, 40, 22, 40, 36, P, 2, 40, 43, 40, 57, P, 2, 40, 64, 40, 78, P, 3, 40,
                        28, 70, 28, 70, 0, P, 3, 40, 72, 70, 72, 70, 100, P, 3, 40, 50, 70, 50, 70,
                        72, S, Z, 3, 42, 50, 56, 44, 56, 56, D,
                    ],
                    &mut g.layers,
                );
            }
            "abstract.operational_amp_1" | "abstract.operational_amp_2" => {
                exec(
                    b,
                    &[
                        Z, 3, 14, 6, 88, 50, 14, 94, F, P, 2, 0, 25, 14, 25, P, 2, 0, 75, 14, 75,
                        P, 2, 88, 50, 100, 50, P, 2, 22, 25, 34, 25, P, 2, 22, 70, 34, 70, P, 2,
                        28, 62, 28, 78, S,
                    ],
                    &mut g.layers,
                );
            }
            "miscellaneous.monocell_battery" | "miscellaneous.batteryStack" => {
                exec(
                    b,
                    &[
                        P, 2, 0, 50, 44, 50, P, 2, 44, 10, 44, 90, P, 2, 56, 50, 100, 50, S, R, 54,
                        26, 6, 48, D,
                    ],
                    &mut g.layers,
                );
            }
            "signal_sources.source" => {
                exec(
                    b,
                    &[
                        O, 50, 50, 36, 36, F, P, 2, 50, 0, 50, 14, P, 2, 50, 86, 50, 100, S,
                    ],
                    &mut g.layers,
                );
                if get("elSignalType") == "dc1" {
                    exec(
                        b,
                        &[
                            P, 2, 42, 34, 58, 34, P, 2, 50, 26, 50, 42, P, 2, 42, 68, 58, 68, S,
                        ],
                        &mut g.layers,
                    );
                } else {
                    exec(
                        b,
                        &[M, 28, 50, Q, 39, 26, 50, 50, Q, 61, 74, 72, 50, S],
                        &mut g.layers,
                    );
                }
            }
            "signal_sources.protective_earth" | "signal_sources.signal_ground" => {
                exec(
                    b,
                    &[
                        P, 2, 50, 0, 50, 52, P, 2, 6, 52, 94, 52, P, 2, 22, 72, 78, 72, P, 2, 38,
                        92, 62, 92, S,
                    ],
                    &mut g.layers,
                );
            }
            "signal_sources.chassis" => {
                exec(
                    b,
                    &[
                        P, 2, 50, 0, 50, 54, P, 2, 10, 54, 90, 54, P, 2, 26, 54, 10, 92, P, 2, 56,
                        54, 40, 92, P, 2, 86, 54, 70, 92, S,
                    ],
                    &mut g.layers,
                );
            }
            "electro-mechanical.simple_switch" => {
                exec(
                    b,
                    &[
                        P, 2, 0, 50, 22, 50, P, 2, 78, 50, 100, 50, P, 2, 28, 45, 74, 10, O, 25,
                        50, 5, 10, O, 75, 50, 5, 10, F,
                    ],
                    &mut g.layers,
                );
            }
            "electro-mechanical.spdt" => {
                exec(
                    b,
                    &[
                        P, 2, 0, 50, 22, 50, P, 2, 78, 25, 100, 25, P, 2, 78, 75, 100, 75, P, 2,
                        28, 48, 72, 26, O, 25, 50, 5, 8, O, 75, 25, 5, 8, O, 75, 75, 5, 8, F,
                    ],
                    &mut g.layers,
                );
            }
            "miscellaneous.fuse_2" | "miscellaneous.fuse_1" => {
                exec(
                    b,
                    &[R, 18, 22, 64, 56, F, P, 2, 0, 50, 100, 50, S],
                    &mut g.layers,
                );
            }
            "logic_gates.logic_gate" => {
                let neg = get("negating") == "1";
                let op = get("operation");
                let right = if neg { 78 } else { 86 };
                match op {
                    "or" | "xor" => {
                        let left = if op == "xor" { 20 } else { 14 };
                        exec(
                            b,
                            &[
                                M,
                                left,
                                8,
                                L,
                                46,
                                8,
                                Q,
                                right,
                                16,
                                right,
                                50,
                                Q,
                                right,
                                84,
                                46,
                                92,
                                L,
                                left,
                                92,
                                Q,
                                left + 16,
                                50,
                                left,
                                8,
                                F,
                            ],
                            &mut g.layers,
                        );
                        if op == "xor" {
                            exec(b, &[M, 10, 8, Q, 26, 50, 10, 92, S], &mut g.layers);
                        }
                        let in_x = if op == "xor" { 16 } else { 20 };
                        exec(
                            b,
                            &[
                                P,
                                2,
                                0,
                                25,
                                in_x,
                                25,
                                P,
                                2,
                                0,
                                75,
                                in_x,
                                75,
                                P,
                                2,
                                if neg { 90 } else { 86 },
                                50,
                                100,
                                50,
                                S,
                            ],
                            &mut g.layers,
                        );
                    }
                    _ => {
                        exec(
                            b,
                            &[
                                M,
                                14,
                                8,
                                L,
                                50,
                                8,
                                A,
                                50,
                                50,
                                right - 50,
                                42,
                                0,
                                12,
                                L,
                                14,
                                92,
                                L,
                                14,
                                8,
                                F,
                                P,
                                2,
                                0,
                                25,
                                14,
                                25,
                                P,
                                2,
                                0,
                                75,
                                14,
                                75,
                                P,
                                2,
                                if neg { 90 } else { 86 },
                                50,
                                100,
                                50,
                                S,
                            ],
                            &mut g.layers,
                        );
                    }
                }
                if neg {
                    exec(b, &[O, 84, 50, 6, 9, F], &mut g.layers);
                }
            }
            "logic_gates.inverter_2" | "logic_gates.buffer_2" => {
                let inv = el.contains("inverter");
                let tip = if inv { 76 } else { 86 };
                exec(
                    b,
                    &[
                        Z,
                        3,
                        14,
                        8,
                        tip,
                        50,
                        14,
                        92,
                        F,
                        P,
                        2,
                        0,
                        50,
                        14,
                        50,
                        P,
                        2,
                        if inv { 90 } else { 86 },
                        50,
                        100,
                        50,
                        S,
                    ],
                    &mut g.layers,
                );
                if inv {
                    exec(b, &[O, 83, 50, 7, 11, F], &mut g.layers);
                }
            }
            "abstract.node" => {
                exec(b, &[O, 50, 50, 46, 46, D], &mut g.layers);
            }
            _ => {
                exec(
                    b,
                    &[
                        R, 14, 16, 72, 68, F, P, 2, 0, 50, 14, 50, P, 2, 86, 50, 100, 50, S,
                    ],
                    &mut g.layers,
                );
            }
        }
    } else if k.starts_with("mxgraph.pid") {
        let sub = k
            .strip_prefix("mxgraph.pid.")
            .or_else(|| k.strip_prefix("mxgraph.pid2"))
            .unwrap_or(k);
        match sub {
            "piping.double_flange" | "piping.flanged_pipe" => {
                exec(
                    b,
                    &[
                        R, 6, 26, 88, 48, F, P, 2, 0, 8, 0, 92, P, 2, 6, 8, 6, 92, P, 2, 94, 8, 94,
                        92, P, 2, 100, 8, 100, 92, S,
                    ],
                    &mut g.layers,
                );
            }
            "piping.concentric_reducer" => {
                exec(b, &[Z, 4, 0, 10, 100, 30, 100, 70, 0, 90, F], &mut g.layers);
            }
            "valves.valve"
            | "valves.gate_valve"
            | "valves.globe_valve"
            | "valves.ball_valve"
            | "valves.check_valve"
            | "valves.control_valve" => {
                let has_act = !get("actuator").is_empty() || sub.ends_with("control_valve");
                let cy = if has_act { 72 } else { 50 };
                let top = if has_act { 48 } else { 10 };
                let bot = if has_act { 96 } else { 90 };
                let vtype = if sub.ends_with("globe_valve") {
                    "globe"
                } else if sub.ends_with("ball_valve") {
                    "ball"
                } else if sub.ends_with("check_valve") {
                    "check"
                } else {
                    get("valveType")
                };
                if vtype == "check" {
                    exec(
                        b,
                        &[
                            P, 2, 0, 10, 0, 90, P, 2, 100, 10, 100, 90, P, 2, 0, 10, 100, 90, S, Z,
                            3, 100, 90, 76, 88, 88, 66, D,
                        ],
                        &mut g.layers,
                    );
                } else {
                    exec(
                        b,
                        &[
                            Z, 3, 0, top, 50, cy, 0, bot, Z, 3, 100, top, 50, cy, 100, bot, F,
                        ],
                        &mut g.layers,
                    );
                    if vtype == "globe" {
                        exec(b, &[O, 50, cy, 11, 18, D], &mut g.layers);
                    } else if vtype == "ball" {
                        exec(b, &[O, 50, cy, 13, 22, F], &mut g.layers);
                    }
                    if has_act {
                        exec(
                            b,
                            &[
                                P, 2, 50, cy, 50, 24, S, A, 50, 24, 30, 22, 18, 6, L, 20, 24, F,
                            ],
                            &mut g.layers,
                        );
                    }
                }
            }
            "pumps.centrifugal_pump_1" | "pumps.pump" => {
                exec(
                    b,
                    &[
                        Z, 4, 24, 72, 76, 72, 92, 98, 8, 98, F, R, 50, 8, 50, 20, F, O, 50, 50, 38,
                        42, F, P, 2, 0, 50, 26, 50, S,
                    ],
                    &mut g.layers,
                );
            }
            "pumps.gear_pump" => {
                exec(
                    b,
                    &[
                        R, 14, 6, 72, 88, F, O, 50, 32, 20, 18, O, 50, 68, 20, 18, P, 2, 0, 50, 14,
                        50, P, 2, 86, 50, 100, 50, S,
                    ],
                    &mut g.layers,
                );
            }
            "compressors.centrifugal_compressor" => {
                exec(
                    b,
                    &[
                        Z, 4, 8, 6, 92, 24, 92, 76, 8, 94, F, P, 2, 0, 50, 8, 50, P, 2, 92, 50,
                        100, 50, S,
                    ],
                    &mut g.layers,
                );
            }
            "vessels.pressurized_vessel" | "vessels.vessel" => {
                exec(
                    b,
                    &[
                        M, 6, 14, A, 50, 14, 44, 14, 18, 6, L, 94, 86, A, 50, 86, 44, 14, 6, 18, L,
                        6, 14, F, P, 2, 6, 16, 94, 16, P, 2, 6, 84, 94, 84, S,
                    ],
                    &mut g.layers,
                );
            }
            "vessels.storage_tank" | "vessels.tank" => {
                exec(
                    b,
                    &[
                        Z, 5, 4, 22, 50, 2, 96, 22, 96, 98, 4, 98, F, P, 2, 4, 22, 96, 22, S,
                    ],
                    &mut g.layers,
                );
            }
            "vessels.tower" => {
                exec(
                    b,
                    &[
                        M, 8, 10, A, 50, 10, 42, 10, 18, 6, L, 92, 90, A, 50, 90, 42, 10, 6, 18, L,
                        8, 10, F, P, 2, 8, 28, 92, 28, P, 2, 8, 50, 92, 50, P, 2, 8, 72, 92, 72, H,
                        4,
                    ],
                    &mut g.layers,
                );
            }
            "heat_exchangers.shell_and_tube_heat_exchanger_1"
            | "heat_exchangers.heat_exchanger" => {
                exec(
                    b,
                    &[
                        O, 50, 50, 42, 42, F, P, 6, 0, 50, 24, 50, 38, 24, 62, 76, 76, 50, 100, 50,
                        P, 2, 50, 0, 50, 8, P, 2, 50, 92, 50, 100, S,
                    ],
                    &mut g.layers,
                );
            }
            "heat_exchangers.condenser" => {
                exec(
                    b,
                    &[
                        O, 50, 50, 42, 42, F, P, 5, 16, 68, 38, 36, 56, 62, 84, 26, 84, 42, P, 2,
                        68, 26, 84, 26, P, 2, 0, 50, 8, 50, P, 2, 92, 50, 100, 50, S,
                    ],
                    &mut g.layers,
                );
            }
            "inst.discInst" | "instruments.discrete_instrument" => {
                exec(b, &[O, 50, 50, 46, 46, F], &mut g.layers);
                if get("mounting") == "room" {
                    exec(b, &[P, 2, 4, 50, 96, 50, S], &mut g.layers);
                }
            }
            "inst.sharedCont" => {
                exec(
                    b,
                    &[
                        R, 4, 4, 92, 92, F, O, 50, 50, 44, 44, P, 2, 6, 50, 94, 50, S,
                    ],
                    &mut g.layers,
                );
            }
            _ => {
                exec(
                    b,
                    &[
                        R, 10, 16, 80, 68, F, P, 2, 0, 50, 10, 50, P, 2, 90, 50, 100, 50, S,
                    ],
                    &mut g.layers,
                );
            }
        }
    } else if let Some(fp) = k.strip_prefix("mxgraph.fluid_power.") {
        match fp {
            "x10020" => {
                exec(
                    b,
                    &[
                        R, 4, 12, 92, 76, F, P, 2, 50, 12, 50, 88, P, 2, 25, 88, 25, 70, P, 2, 17,
                        70, 33, 70, P, 2, 25, 12, 25, 30, P, 2, 17, 30, 33, 30, P, 2, 75, 88, 75,
                        18, P, 3, 67, 32, 75, 16, 83, 32, S,
                    ],
                    &mut g.layers,
                );
            }
            "x10050" => {
                exec(
                    b,
                    &[
                        R, 14, 12, 72, 76, F, P, 2, 50, 12, 50, 88, P, 4, 86, 36, 92, 24, 96, 56,
                        100, 44, P, 2, 0, 36, 0, 64, P, 2, 0, 50, 14, 50, P, 2, 32, 88, 32, 18, P,
                        3, 25, 32, 32, 16, 39, 32, P, 2, 66, 12, 78, 88, P, 2, 64, 88, 64, 70, P,
                        2, 58, 70, 70, 70, S,
                    ],
                    &mut g.layers,
                );
            }
            "x10090" => {
                exec(
                    b,
                    &[
                        R, 4, 10, 92, 80, F, P, 2, 50, 10, 50, 90, P, 2, 18, 90, 18, 16, P, 3, 12,
                        28, 18, 14, 24, 28, P, 2, 36, 10, 36, 84, P, 3, 30, 72, 36, 86, 42, 72, P,
                        2, 64, 90, 82, 16, P, 2, 82, 90, 64, 16, S,
                    ],
                    &mut g.layers,
                );
            }
            "x10150" => {
                exec(
                    b,
                    &[
                        R, 10, 12, 80, 76, F, P, 2, 36, 12, 36, 88, P, 2, 64, 12, 64, 88, P, 3, 0,
                        44, 5, 28, 10, 56, P, 3, 90, 44, 95, 28, 100, 56, P, 2, 20, 88, 20, 18, P,
                        2, 44, 88, 44, 72, P, 2, 40, 72, 48, 72, P, 2, 56, 88, 56, 72, P, 2, 52,
                        72, 60, 72, P, 2, 72, 88, 84, 18, P, 2, 84, 88, 72, 18, S,
                    ],
                    &mut g.layers,
                );
            }
            "x10380" => {
                exec(
                    b,
                    &[
                        P, 2, 0, 50, 34, 50, P, 3, 56, 16, 34, 50, 56, 84, P, 2, 64, 50, 100, 50,
                        S, O, 52, 50, 12, 20, F,
                    ],
                    &mut g.layers,
                );
            }
            "x10450" => {
                exec(
                    b,
                    &[
                        R, 12, 16, 76, 68, F, P, 2, 50, 0, 50, 16, P, 2, 50, 84, 50, 100, P, 2, 50,
                        84, 50, 26, P, 3, 38, 42, 50, 24, 62, 42, P, 4, 88, 36, 94, 24, 98, 52,
                        100, 42, S,
                    ],
                    &mut g.layers,
                );
            }
            "x10580" => {
                exec(
                    b,
                    &[
                        P, 2, 0, 50, 100, 50, M, 22, 14, Q, 50, 42, 78, 14, M, 22, 86, Q, 50, 58,
                        78, 86, S,
                    ],
                    &mut g.layers,
                );
            }
            "x11250" => {
                exec(
                    b,
                    &[
                        R, 4, 14, 72, 72, F, P, 2, 30, 14, 30, 86, P, 2, 30, 50, 100, 50, P, 2, 12,
                        86, 12, 100, P, 5, 36, 68, 46, 32, 56, 68, 66, 32, 72, 68, S,
                    ],
                    &mut g.layers,
                );
            }
            "x11290" => {
                exec(
                    b,
                    &[
                        R, 4, 14, 76, 72, F, R, 34, 14, 8, 72, D, P, 2, 42, 50, 100, 50, P, 2, 12,
                        86, 12, 100, P, 2, 72, 86, 72, 100, S,
                    ],
                    &mut g.layers,
                );
            }
            "x10850" => {
                exec(
                    b,
                    &[
                        O, 50, 50, 40, 40, F, P, 2, 50, 0, 50, 10, P, 2, 50, 90, 50, 100, S, Z, 3,
                        50, 10, 36, 28, 64, 28, D,
                    ],
                    &mut g.layers,
                );
            }
            "x10870" => {
                exec(
                    b,
                    &[
                        O, 50, 50, 38, 38, F, P, 2, 50, 0, 50, 12, P, 2, 50, 88, 50, 100, P, 2, 10,
                        90, 90, 10, P, 3, 72, 10, 90, 10, 90, 28, S, Z, 3, 50, 12, 38, 28, 62, 28,
                        D,
                    ],
                    &mut g.layers,
                );
            }
            "x10910" => {
                exec(
                    b,
                    &[
                        O, 50, 50, 40, 40, F, P, 2, 50, 0, 50, 10, P, 2, 50, 90, 50, 100, Z, 3, 50,
                        10, 36, 28, 64, 28, S,
                    ],
                    &mut g.layers,
                );
            }
            "x10940" => {
                exec(
                    b,
                    &[
                        O, 50, 50, 40, 40, F, P, 2, 50, 0, 50, 10, P, 2, 50, 90, 50, 100, S, Z, 3,
                        50, 30, 36, 12, 64, 12, D,
                    ],
                    &mut g.layers,
                );
            }
            "x11520" => {
                exec(
                    b,
                    &[
                        Z, 4, 50, 6, 94, 50, 50, 94, 6, 50, F, P, 2, 50, 0, 50, 6, P, 2, 50, 94,
                        50, 100, S, P, 2, 10, 50, 90, 50, H, 3,
                    ],
                    &mut g.layers,
                );
            }
            "x11450" => {
                exec(
                    b,
                    &[P, 4, 8, 26, 8, 94, 92, 94, 92, 26, P, 2, 50, 0, 50, 74, S],
                    &mut g.layers,
                );
            }
            "x11490" => {
                exec(
                    b,
                    &[
                        M, 14, 22, A, 50, 22, 36, 18, 18, 6, L, 86, 72, A, 50, 72, 36, 18, 6, 18,
                        L, 14, 22, F, P, 2, 14, 46, 86, 46, P, 2, 50, 90, 50, 100, S,
                    ],
                    &mut g.layers,
                );
            }
            _ => {
                exec(
                    b,
                    &[
                        R, 10, 14, 80, 72, F, P, 2, 50, 0, 50, 14, P, 2, 50, 86, 50, 100, S,
                    ],
                    &mut g.layers,
                );
            }
        }
    }

    if let Some(pts) = ports_of(raw) {
        g.sites = sites_from_ratios(b, pts);
    }
    if crate::formats::drawio::said(raw, "verticalLabelPosition") == Some("bottom") {
        g.text_rect = Box2::new(b.x - b.w * 0.25, b.y + b.h + 2., b.w * 1.5, 24.);
    }
    Ok(true)
}

pub(crate) fn ink(k: &str, i: usize, s: &mut Shape) {
    if is_known(k) {
        apply_role_ink(s, &[], i);
    }
}

pub(crate) struct WireSegment<'a> {
    pub pts: &'a [(f32, f32)],
    pub free: [bool; 2],
    pub oval: [bool; 2],
    pub color: Color,
    pub width: f32,
}

/// Detect solder / junction dots where schematic lines join (T-junctions where a free
/// endpoint touches another wire segment or interior bend, or 3+ wire ends meeting at one point).
/// Crossings (`+`) without an endpoint at the intersection do NOT produce a dot.
pub(crate) fn detect_junctions(lines: &[WireSegment<'_>]) -> Vec<(f32, f32, f32, Color)> {
    let mut found: Vec<(f32, f32, f32, Color)> = Vec::new();
    let mut push_unique = |pt: (f32, f32), r: f32, color: Color| {
        if !found
            .iter()
            .any(|&(x, y, ..)| (x - pt.0).hypot(y - pt.1) <= 2.0)
        {
            found.push((pt.0, pt.1, r, color));
        }
    };

    for (idx, line) in lines.iter().enumerate() {
        if line.pts.len() < 2 || line.width <= 0. {
            continue;
        }
        let radius = (line.width * 1.9).clamp(3.0, 9.0);
        for (end_i, endpoint) in [(0usize, line.pts[0]), (1usize, *line.pts.last().unwrap())] {
            if line.oval[end_i] {
                push_unique(endpoint, radius, line.color);
                continue;
            }
            if !line.free[end_i] {
                continue;
            }
            let mut touches_interior = false;
            let mut shared_ends = 1usize;
            for (other_idx, other) in lines.iter().enumerate() {
                if other_idx == idx || other.pts.len() < 2 || other.width <= 0. {
                    continue;
                }
                let o_first = other.pts[0];
                let o_last = *other.pts.last().unwrap();
                if (endpoint.0 - o_first.0).hypot(endpoint.1 - o_first.1) <= 1.5
                    || (endpoint.0 - o_last.0).hypot(endpoint.1 - o_last.1) <= 1.5
                {
                    shared_ends += 1;
                    continue;
                }
                for seg in other.pts.windows(2) {
                    let (a, b) = (seg[0], seg[1]);
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    let len_sq = (dx * dx + dy * dy).max(1e-6);
                    let t = (((endpoint.0 - a.0) * dx + (endpoint.1 - a.1) * dy) / len_sq)
                        .clamp(0., 1.);
                    let dist = (endpoint.0 - (a.0 + dx * t)).hypot(endpoint.1 - (a.1 + dy * t));
                    if dist <= 1.5 {
                        touches_interior = true;
                        break;
                    }
                }
                if touches_interior {
                    break;
                }
            }
            if touches_interior || shared_ends >= 3 {
                push_unique(endpoint, radius, line.color);
            }
        }
    }
    found
}

pub(crate) fn junction_shapes(dots: &[(f32, f32, f32, Color)]) -> Vec<Shape> {
    let mut out = Vec::with_capacity(dots.len());
    for &(x, y, r, color) in dots {
        let mut pb = PathBuilder::new();
        push_oval(&mut pb, x, y, r, r);
        emit(
            &mut out,
            &mut pb,
            PresetPathFill::Darken,
            FillRule::Winding,
            false,
            None,
        );
        if let Some(last) = out.last_mut() {
            last.fill = Some(Fill::Solid(color));
        }
    }
    out
}

pub(crate) fn node_choices(raw: &str, rtl: bool) -> Vec<(String, String)> {
    let name = |en: &str, ar: &str| if rtl { ar.to_owned() } else { en.to_owned() };
    let k = super::key(raw);
    if k == "mxgraph.electrical.logic_gates.logic_gate" {
        let mut base = format!("{};", raw.trim_end_matches(';'));
        for key in ["operation", "negating", "rosoomEng"] {
            edit::set_style(&mut base, key, None);
        }
        return vec![
            (
                name("Logic gate · Keep current", "بوابة منطقية · إبقاء الحالي"),
                raw.to_owned(),
            ),
            (
                name("Logic AND gate", "بوابة منطقية AND"),
                format!("{base}operation=and;rosoomEng=elLogicAnd;"),
            ),
            (
                name("Logic NAND gate", "بوابة منطقية NAND"),
                format!("{base}operation=and;negating=1;rosoomEng=elLogicNand;"),
            ),
            (
                name("Logic OR gate", "بوابة منطقية OR"),
                format!("{base}operation=or;rosoomEng=elLogicOr;"),
            ),
            (
                name("Logic NOR gate", "بوابة منطقية NOR"),
                format!("{base}operation=or;negating=1;rosoomEng=elLogicNor;"),
            ),
            (
                name("Logic XOR gate", "بوابة منطقية XOR"),
                format!("{base}operation=xor;rosoomEng=elLogicXor;"),
            ),
        ];
    }
    if k == "mxgraph.pid2valves.valve" {
        let mut base = format!("{};", raw.trim_end_matches(';'));
        for key in ["valveType", "actuator", "rosoomEng"] {
            edit::set_style(&mut base, key, None);
        }
        return vec![
            (
                name("Valve · Keep current", "صمام · إبقاء الحالي"),
                raw.to_owned(),
            ),
            (
                name("Gate valve", "صمام بوابة"),
                format!("{base}valveType=gate;rosoomEng=pidGateValve;"),
            ),
            (
                name("Globe valve", "صمام كروي السدادة"),
                format!("{base}valveType=globe;rosoomEng=pidGlobeValve;"),
            ),
            (
                name("Ball valve", "صمام كرة"),
                format!("{base}valveType=ball;rosoomEng=pidBallValve;"),
            ),
            (
                name("P&ID check valve", "صمام عدم رجوع للأنابيب"),
                format!("{base}valveType=check;rosoomEng=pidCheckValve;"),
            ),
            (
                name("Diaphragm control valve", "صمام تحكم بغشاء"),
                format!("{base}valveType=gate;actuator=diaphragm;rosoomEng=pidControlValve;"),
            ),
        ];
    }
    Vec::new()
}
