// SPDX-License-Identifier: MPL-2.0
use rosoom_core::edit::DiagramSession;
use std::time::Instant;
#[test]
#[ignore = "manual timing comparison of 100 moves on a 2000-node page"]
fn selection_move_cost() {
    for html in [false, true] {
        let mut x = String::from(
            r#"<mxGraphModel pageWidth="4000" pageHeight="4000"><root><mxCell id="0"/><mxCell id="1" parent="0"/>"#,
        );
        for i in 0..2000 {
            let label = if html {
                format!("&lt;b&gt;Node&lt;/b&gt; &lt;font color='#dd0000'&gt;{i}&lt;/font&gt;")
            } else {
                format!("Node {i}")
            };
            let st = if html {
                "rounded=1;html=1;"
            } else {
                "rounded=1;"
            };
            x += &format!(
                r#"<mxCell id="n{i}" value="{label}" vertex="1" style="{st}" parent="1"><mxGeometry x="{}" y="{}" width="64" height="36" as="geometry"/></mxCell>"#,
                i % 50 * 75,
                i / 50 * 50
            );
        }
        x += "</root></mxGraphModel>";

        let doc = DiagramSession::from_drawio(x.as_bytes()).unwrap();
        let id = doc.pages()[0].nodes[0].id;
        let mut samples = [Vec::new(), Vec::new()];
        for i in 0..101 {
            for selection in [i % 2 == 0, i % 2 != 0] {
                let mut s = doc.clone();
                let start = Instant::now();
                for _ in 0..100 {
                    if selection {
                        s.move_selection(0, &[id], 1., 0.5).unwrap();
                    } else {
                        s.move_node(0, id, 1., 0.5).unwrap();
                    }
                }
                samples[usize::from(selection)].push(start.elapsed().as_secs_f64() * 1000.);
                std::hint::black_box(s);
            }
        }
        for (selection, mut times) in samples.into_iter().enumerate() {
            times.sort_by(f64::total_cmp);
            println!(
                "BENCH html={html} selection={selection} median={} min={}",
                times[50], times[0]
            );
        }
    }
}
