// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    Box2,
    edit::{DiagramSession, NodeKind, Port},
    parse,
    write::write_drawio,
};
use std::time::Instant;
fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

/// The one action that CI counts the instructions of, by its name in the report.
fn only() -> Option<String> {
    std::env::var("ROSOOM_ONLY").ok()
}

/// How often to do something to find its usual time. Its instructions are the
/// same each time.
fn rounds(times: usize) -> usize {
    if only().is_some() { 1 } else { times }
}

/// callgrind counts what happens in here and nothing else, by this name.
#[inline(never)]
fn only_this_action<T>(action: impl FnOnce() -> T) -> T {
    let result = action();
    // Without this the action could be left by a jump, not by a return.
    std::hint::black_box(&result);
    result
}

/// What an action gives, and its time in ms.
fn timed<T>(name: &str, action: impl FnOnce() -> T) -> (T, f64) {
    let counted = only().is_some_and(|only| only == name);
    let t = Instant::now();
    let result = if counted {
        only_this_action(action)
    } else {
        action()
    };
    (result, t.elapsed().as_secs_f64() * 1000.0)
}

fn make_flat_xml(n: usize) -> String {
    let mut xml = String::from(
        r##"<?xml version="1.0" encoding="UTF-8"?><mxfile><diagram id="p1" name="Large"><mxGraphModel pageWidth="4000" pageHeight="4000"><root><mxCell id="0"/><mxCell id="1" parent="0"/>"##,
    );
    for i in 0..n {
        let x = (i % 50) * 75;
        let y = (i / 50) * 50;
        xml.push_str(&format!(
            r##"<mxCell id="v{i}" value="Node {i}" style="rounded=1;" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="64" height="36" as="geometry"/></mxCell>"##
        ));
    }
    xml.push_str("</root></mxGraphModel></diagram></mxfile>");
    xml
}

#[test]
#[ignore = "run in release mode with --test-threads=1"]
fn large_drawing() {
    let only = only();
    let wanted = |group: &str| only.as_deref().is_none_or(|o| o.starts_with(group));
    // A connector between each shape and the next: of the three common kinds,
    // and then all with routes that Rosoom finds. An older version draws those
    // without looking for a way. These are first: the long drags below leave
    // memory in pieces, and that is not what this measures.
    let kinds = [
        "html=0;",
        "edgeStyle=orthogonalEdgeStyle;html=0;",
        "html=0;exitX=1;exitY=0.5;entryX=0;entryY=0.5;",
    ];
    let routed = ["edgeStyle=orthogonalEdgeStyle;html=0;rosoomRoute=0;"];
    if wanted("LINKED") {
        linked_speed("LINKED", &kinds);
    }
    if wanted("ROUTED") {
        linked_speed("ROUTED", &routed);
    }
    // The same on a page that is dark itself, with a label without a colour on
    // each connector. It becomes white or black by what lies under it.
    if wanted("DARK") {
        linked_speed("DARK", &kinds);
    }
    if wanted("LANES") {
        moved_among_lanes();
    }
    if only.is_none() {
        folded_speed();
    }
    // CI also runs this file against the previous reader, which may refuse the page.
    if wanted("LARGE ") && rosoom_core::edit::MAX_CELLS_PER_PAGE >= 20_000 {
        let xml = make_flat_xml(20_000);
        let (mut session, open) = timed("LARGE open", || {
            DiagramSession::from_drawio(xml.as_bytes()).unwrap()
        });
        let id = session.pages()[0].nodes.last().unwrap().id;
        let (_, typing) = timed("LARGE type", || {
            session.set_node_label(0, id, "Updated", None).unwrap()
        });
        let (_, moving) = timed("LARGE move", || session.move_node(0, id, 5., 0.).unwrap());
        println!("SPEED LARGE 20000 open={open:.2}ms type={typing:.2}ms move={moving:.2}ms");
    }
    if wanted("PR42 ") {
        flat_speed();
    }
    if wanted("PR42[") {
        save_speed();
    }
}

/// 2,000 shapes with no connectors, or with one.
fn flat_speed() {
    let xml2k = make_flat_xml(2000);
    let mut open_v = vec![];
    let mut type_v = vec![];
    let mut drag_flat_v = vec![];
    let mut drag_conn_v = vec![];
    let mut drag_grp_v = vec![];
    let mut drag_frm_v = vec![];
    let mut lower_v = vec![];

    for _ in 0..rounds(5) {
        let open = || DiagramSession::from_drawio(xml2k.as_bytes()).unwrap();
        let (mut s, ms) = timed("PR42 open", open);
        open_v.push(ms);
        let id0 = s.pages()[0].nodes[0].id;

        let ((), ms) = timed("PR42 type100", || {
            for k in 0..100 {
                s.set_node_label(0, id0, format!("Typing Arabic طلب {k}"), None)
                    .unwrap();
            }
        });
        type_v.push(ms);

        drag_flat_v.push(drags("PR42 drag_flat100", &mut s, id0, 1.0));

        let ((), ms) = timed("PR42 lower1", || {
            for _ in 0..10 {
                let _ = s.pages()[0].lower().unwrap();
            }
        });
        lower_v.push(ms / 10.0);

        // Connected shape on 2,000-shape diagram
        let mut sc = DiagramSession::from_drawio(xml2k.as_bytes()).unwrap();
        let a = sc.pages()[0].nodes[0].id;
        let b = sc.pages()[0].nodes[1].id;
        sc.add_edge(0, (a, Port::East), (b, Port::West), true, "link")
            .unwrap();
        drag_conn_v.push(drags("PR42 drag_conn100", &mut sc, a, 1.0));

        // Shape in a group/container on 2,000-shape diagram
        let grp_xml = xml2k.replace(
            "</root>",
            r##"<mxCell id="grp" style="container=1;" vertex="1" parent="1"><mxGeometry x="3600" y="3600" width="300" height="200" as="geometry"/></mxCell><mxCell id="in_grp" value="G" style="rounded=1;" vertex="1" parent="grp"><mxGeometry x="20" y="30" width="80" height="40" as="geometry"/></mxCell></root>"##,
        );
        let mut sg = DiagramSession::from_drawio(grp_xml.as_bytes()).unwrap();
        let gchild = sg.pages()[0]
            .nodes
            .iter()
            .find(|n| n.label == "G")
            .unwrap()
            .id;
        drag_grp_v.push(drags("PR42 drag_grp100", &mut sg, gchild, 0.5));

        // Shape in a cloud frame on 2,000-shape diagram
        let mut sf = DiagramSession::from_drawio(xml2k.as_bytes()).unwrap();
        let _fr = sf
            .add_frame(0, Box2::new(3500., 3500., 400., 300.), "North region")
            .unwrap();
        let fchild = sf
            .add_node(
                0,
                NodeKind::RoundedRect,
                Box2::new(3550., 3560., 80., 40.),
                "InFrame",
            )
            .unwrap();
        drag_frm_v.push(drags("PR42 drag_frm100", &mut sf, fchild, 0.5));
    }

    println!(
        "SPEED_PR42: open={:.2} type100={:.2} drag_flat100={:.2} drag_conn100={:.2} drag_grp100={:.2} drag_frm100={:.2} lower1={:.2}",
        median(open_v),
        median(type_v),
        median(drag_flat_v),
        median(drag_conn_v),
        median(drag_grp_v),
        median(drag_frm_v),
        median(lower_v)
    );
}

fn save_speed() {
    for n in [500usize, 2000, 4000] {
        let xml = make_flat_xml(n);
        let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let id = s.pages()[0].nodes[0].id;
        s.move_node(0, id, 5.0, 5.0).unwrap();
        let mut sv = vec![];
        let mut pv = vec![];
        for _ in 0..rounds(5) {
            let name = format!("PR42[{n}] save_ms");
            let (out, ms) = timed(&name, || write_drawio(&s).unwrap());
            sv.push(ms);
            let name = format!("PR42[{n}] parse_only_ms");
            let ((), ms) = timed(&name, || drop(parse(out.as_bytes()).unwrap()));
            pv.push(ms);
        }
        println!(
            "SAVE_PR42[{n}]: save_ms={:.2} parse_only_ms={:.2}",
            median(sv),
            median(pv)
        );
    }
}

/// The time of 100 steps of a drag, in ms. That is so short that one slow moment
/// shows, so this is the middle one of many drags, there and back.
fn drags(name: &str, s: &mut DiagramSession, id: u64, dx: f32) -> f64 {
    let mut times = vec![];
    for turn in 0..rounds(41) {
        let way = if turn % 2 == 0 { 1. } else { -1. };
        let ((), ms) = timed(name, || {
            for _ in 0..100 {
                s.move_node(0, id, dx * way, 0.5 * way).unwrap();
            }
        });
        times.push(ms);
    }
    median(times)
}

/// One number for where every shape and connector is, and what it is in. It is
/// the same on main when a move does the same there.
fn result(s: &DiagramSession) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    let mut add = |point: (f32, f32)| (point.0.to_bits(), point.1.to_bits()).hash(&mut hash);
    let page = &s.pages()[0];
    for n in &page.nodes {
        add((n.bounds.x, n.bounds.y));
        add((n.bounds.w, n.bounds.h));
    }
    for e in &page.edges {
        for point in e.from_point.iter().chain(&e.to_point).chain(&e.waypoints) {
            add(*point);
        }
    }
    let held = page.nodes.iter().map(|n| (n.id, n.group_id));
    let lines = page.edges.iter().map(|e| (e.id, e.group_id));
    for ids in held.chain(lines) {
        ids.hash(&mut hash);
    }
    hash.finish()
}

/// Shapes in 40 lanes that all move at once, half of them to another lane.
fn moved_among_lanes() {
    let mut xml =
        String::from(r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>"#);
    for i in 0..40 {
        let (x, y) = (i % 8 * 500, i / 8 * 400);
        xml.push_str(&format!(
            r#"<mxCell id="h{i}" style="swimlane;" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="460" height="360" as="geometry"/></mxCell>"#
        ));
    }
    for i in 0..1000 {
        let (x, y) = (20 + i % 5 * 90, 30 + i / 5 % 5 * 60);
        xml.push_str(&format!(
            r#"<mxCell id="v{i}" style="rounded=1;" vertex="1" parent="h{}"><mxGeometry x="{x}" y="{y}" width="60" height="30" as="geometry"/></mxCell>"#,
            i / 25
        ));
        if i > 0 {
            xml.push_str(&format!(
                r#"<mxCell id="e{i}" style="edgeStyle=orthogonalEdgeStyle;" edge="1" parent="1" source="v{}" target="v{i}"><mxGeometry relative="1" as="geometry"/></mxCell>"#,
                i - 1
            ));
        }
    }
    xml.push_str("</root></mxGraphModel>");
    let opened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let shapes = opened.pages()[0].nodes[40..].iter().map(|n| n.id);
    let shapes: Vec<u64> = shapes.collect();
    // A few milliseconds: one slow moment of the computer would show in one run.
    let mut times = vec![];
    for turn in 0..rounds(41) {
        let mut s = opened.clone();
        let ((), ms) = timed("LANES moveall3", || {
            for _ in 0..3 {
                s.move_selection(0, &shapes, 80., 50.).unwrap();
            }
        });
        times.push(ms);
        if turn == 0 {
            println!("MOVED_LANES: {:016x}", result(&s));
        }
    }
    println!("SPEED_LANES: moveall3={:.2}", median(times));
}

/// Drawing 100 lines into 10 lanes among 600 other shapes, with the lanes open
/// and folded. The name keeps it out of the comparison with older versions, some
/// of which do not open such a file.
fn folded_speed() {
    let cell = |id: &str, parent: &str, more: &str, style: &str, [x, y, w, h]: [usize; 4]| {
        format!(
            r##"<mxCell id="{id}" value="{id}" style="{style}html=0;" vertex="1" parent="{parent}" {more}><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"##
        )
    };
    for folded in [false, true] {
        let mut cells = String::new();
        let (more, high) = if folded {
            (r#"collapsed="1""#, 30)
        } else {
            ("", 110)
        };
        for i in 0..600 {
            let at = [40 + i % 30 * 100, 40 + i / 30 * 200, 60, 40];
            cells += &cell(&format!("s{i}"), "1", "", "", at);
        }
        for i in 0..10 {
            let at = [40 + i % 5 * 600, 100 + i / 5 * 2000, 500, high];
            cells += &cell(&format!("lane{i}"), "1", more, "swimlane;startSize=30;", at);
            for j in 0..10 {
                let (id, from) = (format!("in{i}-{j}"), (i * 61 + j * 37) % 600);
                let at = [5 + j * 49, 50, 40, 30];
                cells += &cell(&id, &format!("lane{i}"), "", "", at);
                cells += &format!(
                    r##"<mxCell id="l{i}-{j}" style="edgeStyle=orthogonalEdgeStyle;html=0;rosoomRoute=0;exitX=1;exitY=0.5;" edge="1" parent="1" source="s{from}" target="{id}"><mxGeometry relative="1" as="geometry"/></mxCell>"##
                );
            }
        }
        let xml = format!(
            r##"<mxGraphModel pageWidth="3200" pageHeight="4200"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"##
        );
        let Ok(s) = DiagramSession::from_drawio(xml.as_bytes()) else {
            println!("LANES_SPEED: folded={folded}, not opened by this version");
            continue;
        };
        let mut times = vec![];
        for _ in 0..15 {
            let t = Instant::now();
            let _ = s.pages()[0].lower().unwrap();
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        // The first draw finds the routes, the others can use them again.
        let first = times[0];
        // Between two draws a shape without a line moves, or one with a line.
        let moved = |label: &str| {
            let mut s = s.clone();
            let step = s.pages()[0].nodes.iter().find(|n| n.label == label);
            let step = step.unwrap().id;
            let mut times = vec![];
            for _ in 0..15 {
                s.move_node(0, step, 1., 0.).unwrap();
                let t = Instant::now();
                let _ = s.pages()[0].lower().unwrap();
                times.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            median(times)
        };
        let (beside, at) = (moved("s2"), moved("s0"));
        println!(
            "LANES_SPEED: folded={folded}, first_ms={first:.2}, draw_ms={:.2}, beside_ms={beside:.2}, at_line_ms={at:.2}",
            median(times)
        );
    }
}

/// 2,000 shapes with a connector from each to the next, in these styles.
fn linked_speed(name: &str, styles: &[&str]) {
    let mut linked = make_flat_xml(2000);
    let mut edges = String::new();
    for i in 1..2000 {
        let style = styles[i % styles.len()];
        edges.push_str(&format!(
            r##"<mxCell id="e{i}" style="{style}" edge="1" parent="1" source="v{}" target="v{i}"><mxGeometry relative="1" as="geometry"/></mxCell>"##,
            i - 1
        ));
    }
    linked.insert_str(linked.find("</root>").unwrap(), &edges);
    if name == "DARK" {
        linked = linked
            .replace("<mxGraphModel ", r##"<mxGraphModel background="#1C1F24" "##)
            .replace(r##"" edge="1""##, r##"" value="Yes" edge="1""##);
    }
    let (mut open_v, mut move_v, mut all_v) = (vec![], vec![], vec![]);
    let (mut lower_v, mut save_v) = (vec![], vec![]);
    let mut last = None;
    let named = |action: &str| format!("{name} {action}");
    for _ in 0..rounds(7) {
        let open = || DiagramSession::from_drawio(linked.as_bytes()).unwrap();
        let (mut s, ms) = timed(&named("open"), open);
        open_v.push(ms);
        let id = s.pages()[0].nodes[1000].id;
        let ((), ms) = timed(&named("move100"), || {
            for _ in 0..100 {
                s.move_node(0, id, 1.0, 0.5).unwrap();
            }
        });
        move_v.push(ms);
        let all: Vec<u64> = s.pages()[0].nodes.iter().map(|n| n.id).collect();
        let ((), ms) = timed(&named("moveall10"), || {
            for _ in 0..10 {
                s.move_selection(0, &all, 1.0, 0.5).unwrap();
            }
        });
        all_v.push(ms);
        let ((), ms) = timed(&named("frame"), || {
            for _ in 0..5 {
                let _ = s.pages()[0].lower().unwrap();
            }
        });
        lower_v.push(ms / 5.);
        let ((), ms) = timed(&named("save"), || drop(write_drawio(&s).unwrap()));
        save_v.push(ms);
        last = Some(s);
    }
    println!("MOVED_{name}: {:016x}", result(&last.unwrap()));
    println!(
        "SPEED_{name}: open={:.2} move100={:.2} moveall10={:.2} frame={:.2} save={:.2}",
        median(open_v),
        median(move_v),
        median(all_v),
        median(lower_v),
        median(save_v)
    );
}
