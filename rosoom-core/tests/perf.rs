// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{edit::DiagramSession, write::write_drawio};
use std::time::Instant;

#[test]
#[ignore = "run explicitly in release mode"]
fn bench_typing_dragging() {
    let mut xml = String::from(
        r##"<?xml version="1.0" encoding="UTF-8"?><mxfile><diagram id="p1" name="Large"><mxGraphModel pageWidth="4000" pageHeight="4000"><root><mxCell id="0"/><mxCell id="1" parent="0"/>"##,
    );
    for i in 0..2000 {
        let x = (i % 50) * 75;
        let y = (i / 50) * 50;
        xml.push_str(&format!(
            r##"<mxCell id="v{i}" value="Node {i}" style="rounded=1;" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="64" height="36" as="geometry"/></mxCell>"##
        ));
    }
    xml.push_str("</root></mxGraphModel></diagram></mxfile>");

    let t0 = Instant::now();
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let open_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let id = s.pages()[0].nodes[0].id;

    let t1 = Instant::now();
    for k in 0..100 {
        s.set_node_label(0, id, format!("Typing Arabic طلب {k}"), None)
            .unwrap();
    }
    let type_ops_ms = t1.elapsed().as_secs_f64() * 1000.0;

    let t2 = Instant::now();
    for _ in 0..10 {
        let _ = s.pages()[0].lower().unwrap();
    }
    let lower_10_ms = t2.elapsed().as_secs_f64() * 1000.0;

    let t3 = Instant::now();
    for _ in 0..100 {
        s.move_node(0, id, 1.0, 1.0).unwrap();
    }
    let drag_ops_ms = t3.elapsed().as_secs_f64() * 1000.0;

    let t4 = Instant::now();
    let saved = write_drawio(&s).unwrap();
    let save_ms = t4.elapsed().as_secs_f64() * 1000.0;

    println!(
        "PERF(2000_shapes): open_ms={open_ms:.2} type_100_ms={type_ops_ms:.2} ({:.3}ms/op) drag_100_ms={drag_ops_ms:.2} ({:.3}ms/op) lower_10_ms={lower_10_ms:.2} ({:.2}ms/frame) save_ms={save_ms:.2} saved_kb={}",
        type_ops_ms / 100.0,
        drag_ops_ms / 100.0,
        lower_10_ms / 10.0,
        saved.len() / 1024
    );
}
