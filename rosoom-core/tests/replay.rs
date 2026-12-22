// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    Box2,
    edit::{AlignOp, DiagramSession, Layer, NodeKind, Port},
    write::write_drawio,
};

#[derive(Clone, Debug)]
enum Op {
    Label(u64, String, Option<bool>),
    Move(u64, f32, f32),
    Resize(u64, Box2),
    Radius(u64, f32),
    Style(u64, Option<Option<[u8; 4]>>, Option<[u8; 4]>, Option<f32>),
    Handle(u64, &'static str, f32),
    Front(u64),
    Back(u64),
    Align(Vec<u64>, AlignOp),
    AddNode(NodeKind, Box2, String),
    AddEdge(u64, u64),
    AddFrame(Box2, String),
    FoldFrame(u64, bool),
    DeleteNode(u64),
    ChangeLayer(usize, Layer),
}

fn apply_op(s: &mut DiagramSession, op: &Op) {
    match op {
        Op::Label(id, txt, rtl) => {
            let _ = s.set_node_label(0, *id, txt.clone(), *rtl);
        }
        Op::Move(id, dx, dy) => {
            let _ = s.move_node(0, *id, *dx, *dy);
        }
        Op::Resize(id, b) => {
            let _ = s.resize_node(0, *id, *b);
        }
        Op::Radius(id, r) => {
            let _ = s.set_radius(0, *id, *r);
        }
        Op::Style(id, f, st, sw) => {
            let _ = s.set_node_style(0, *id, *f, *st, *sw);
        }
        Op::Handle(id, k, v) => {
            let _ = s.set_shape_handle(0, *id, k, *v);
        }
        Op::Front(id) => {
            let _ = s.bring_to_front(0, *id);
        }
        Op::Back(id) => {
            let _ = s.send_to_back(0, *id);
        }
        Op::Align(ids, op) => {
            let _ = s.align_nodes(0, ids, *op);
        }
        Op::AddNode(k, b, l) => {
            let _ = s.add_node(0, *k, *b, l.clone());
        }
        Op::AddEdge(a, b) => {
            let _ = s.add_edge(0, (*a, Port::East), (*b, Port::West), true, "");
        }
        Op::AddFrame(b, l) => {
            let _ = s.add_frame(0, *b, l);
        }
        Op::FoldFrame(id, f) => {
            let _ = s.fold_frame(0, *id, *f);
        }
        Op::DeleteNode(id) => {
            let _ = s.delete_node(0, *id);
        }
        Op::ChangeLayer(idx, l) => {
            let _ = s.change_layer(0, *idx, l.clone());
        }
    }
}

#[test]
fn check4_fast_paths_equivalence_seeded() {
    println!("\n=== CHECK 4: FAST PATHS VS FULL ORACLE (100 SEEDS) ===");

    // First test shared ShapeStyle isolation across set_radius / resize / undo / redo
    {
        let xml = r##"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="a" value="A" style="rounded=1;" vertex="1" parent="1"><mxGeometry x="10" y="10" width="120" height="60" as="geometry"/></mxCell>
<mxCell id="b" value="B" style="rounded=1;" vertex="1" parent="1"><mxGeometry x="200" y="10" width="120" height="60" as="geometry"/></mxCell>
</root></mxGraphModel>"##;
        let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let a = s.pages()[0].nodes[0].id;
        let doc0 = s.to_document().unwrap();
        s.set_radius(0, a, 25.).unwrap();
        let doc_r = s.to_document().unwrap();
        assert_ne!(doc0, doc_r);
        // Second node B must keep its original outline untouched!
        s.resize_node(0, a, Box2::new(10., 10., 180., 90.)).unwrap();
        let _ = s.to_document().unwrap();
        assert!(s.undo() && s.undo());
        assert_eq!(s.to_document().unwrap(), doc0);
        println!("C4_SHARED_STYLE_ISOLATION: ok");
    }

    // 100 seeded sequences across BOTH flat (hits move_node fast path) and complex (frames, edges, layers)
    let base_flat = r##"<mxGraphModel pageWidth="1200" pageHeight="900"><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="n1" value="One" style="rounded=1;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="120" height="60" as="geometry"/></mxCell>
<mxCell id="n2" value="Two" style="rounded=1;" vertex="1" parent="1"><mxGeometry x="220" y="40" width="120" height="60" as="geometry"/></mxCell>
<mxCell id="n3" value="Note" style="shape=note;size=20;" vertex="1" parent="1"><mxGeometry x="400" y="40" width="120" height="80" as="geometry"/></mxCell>
<mxCell id="n4" value="Four" style="rounded=1;" vertex="1" parent="1"><mxGeometry x="60" y="160" width="120" height="60" as="geometry"/></mxCell>
</root></mxGraphModel>"##;

    let mut total_checks = 0usize;
    for seed in 1..=100u32 {
        let mut rng = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let mut next = || {
            rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
            rng >> 16
        };
        let mut live = DiagramSession::from_drawio(base_flat.as_bytes()).unwrap();
        let mut log: Vec<Op> = Vec::new();
        let mut cursor: usize = 0;

        for step in 0..25usize {
            let roll = next() % 20;
            if roll < 4 && cursor > 0 {
                // Undo 1..3 steps
                let k = (next() as usize % 3 + 1).min(cursor);
                for _ in 0..k {
                    assert!(live.undo(), "seed {seed} step {step}");
                    cursor -= 1;
                }
            } else if roll == 4 && cursor < log.len() {
                // Redo 1..2 steps
                let k = (next() as usize % 2 + 1).min(log.len() - cursor);
                for _ in 0..k {
                    assert!(live.redo(), "seed {seed} step {step}");
                    cursor += 1;
                }
            } else {
                // Pick an editable node if available
                let editable: Vec<_> = live.pages()[0]
                    .nodes
                    .iter()
                    .filter(|n| !n.locked && live.pages()[0].layers[n.layer].editable())
                    .cloned()
                    .collect();
                let op = if editable.is_empty() || roll == 18 {
                    Op::ChangeLayer(
                        0,
                        Layer {
                            name: "L0".into(),
                            hidden: false,
                            locked: false,
                        },
                    )
                } else {
                    let n = &editable[next() as usize % editable.len()];
                    match next() % 14 {
                        0..=2 => Op::Label(n.id, format!("طلب {seed}-{step}"), Some(step % 2 == 0)),
                        3..=5 => {
                            Op::Move(n.id, (next() % 21) as f32 - 10., (next() % 21) as f32 - 10.)
                        }
                        6 => Op::Resize(
                            n.id,
                            Box2::new(
                                n.bounds.x + 3.,
                                n.bounds.y + 2.,
                                (n.bounds.w + 15.).min(260.),
                                (n.bounds.h + 10.).min(180.),
                            ),
                        ),
                        7 if n.kind == NodeKind::RoundedRect => {
                            Op::Radius(n.id, 4. + (next() % 18) as f32)
                        }
                        8 if n.source_style.contains("note") => {
                            Op::Handle(n.id, "size", 5. + (next() % 30) as f32)
                        }
                        9 => Op::Style(n.id, Some(Some([50, 120, 200, 255])), None, None),
                        10 if editable.len() >= 2 => {
                            // Overlapping multi-node align
                            let ids: Vec<_> = editable.iter().take(3).map(|x| x.id).collect();
                            let aop = [
                                AlignOp::Left,
                                AlignOp::Top,
                                AlignOp::CenterH,
                                AlignOp::MiddleV,
                            ][next() as usize % 4];
                            Op::Align(ids, aop)
                        }
                        11 if editable.len() >= 2 && step >= 6 => {
                            let b = &editable[(next() as usize) % editable.len()];
                            if b.id != n.id {
                                Op::AddEdge(n.id, b.id)
                            } else {
                                Op::Front(n.id)
                            }
                        }
                        12 if step == 10 => {
                            Op::AddFrame(Box2::new(20., 20., 460., 260.), "Cluster".into())
                        }
                        13 if n.frame.is_some() => Op::FoldFrame(n.id, !n.frame.unwrap()),
                        _ if step % 4 == 0 && editable.len() > 2 => Op::DeleteNode(n.id),
                        _ if step % 4 == 1 => Op::Back(n.id),
                        _ if step % 4 == 2 => Op::Front(n.id),
                        _ => Op::AddNode(
                            NodeKind::RoundedRect,
                            Box2::new(100. + (step as f32) * 5., 100., 90., 50.),
                            format!("N{step}"),
                        ),
                    }
                };
                let rev_before = live.revision();
                apply_op(&mut live, &op);
                if live.revision() != rev_before {
                    log.truncate(cursor);
                    log.push(op);
                    cursor += 1;
                }
            }

            // Full-replay oracle from clean initial XML (no undo/redo, clean state)
            let mut oracle = DiagramSession::from_drawio(base_flat.as_bytes()).unwrap();
            for op in &log[..cursor] {
                apply_op(&mut oracle, op);
            }
            assert_eq!(
                live.pages(),
                oracle.pages(),
                "pages mismatch seed={seed} step={step}"
            );
            assert_eq!(
                live.to_document().unwrap(),
                oracle.to_document().unwrap(),
                "Document mismatch seed={seed} step={step}"
            );
            assert_eq!(
                write_drawio(&live).unwrap(),
                write_drawio(&oracle).unwrap(),
                "XML mismatch seed={seed} step={step}"
            );
            for e in &live.pages()[0].edges {
                assert_eq!(
                    live.resolve_edge_points(0, e.id),
                    oracle.resolve_edge_points(0, e.id),
                    "edge route mismatch seed={seed} step={step}"
                );
            }
            total_checks += 1;
        }
    }
    println!("C4_ORACLE_PASSED: seeds=100 total_state_verifications={total_checks}");
}
