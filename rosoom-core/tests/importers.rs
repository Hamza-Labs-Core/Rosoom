// SPDX-License-Identifier: MPL-2.0
//! Tests for Story #123: Pure-Rust, offline, memory-bounded diagram importers
//! for Excalidraw, GraphML (yEd & standard with auto-layout), Gliffy,
//! Lucidchart (.lucid ZIP & JSON), and Miro (JSON, .rtb ZIP, SVG-with-metadata).

use rosoom_core::{
    edit::{DiagramSession, NodeKind},
    import::{ImportSource, import_diagram},
    parse,
    write::write_drawio,
};
use std::io::{Cursor, Write};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut zw = ZipWriter::new(&mut buf);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for &(name, data) in entries {
            zw.start_file(name, opts).unwrap();
            zw.write_all(data).unwrap();
        }
        zw.finish().unwrap();
    }
    buf.into_inner()
}

#[test]
fn native_drawio_and_plain_svg_are_not_intercepted_by_foreign_importers() {
    let drawio = br#"<mxfile><diagram id="p1" name="Page-1"><mxGraphModel pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/></root></mxGraphModel></diagram></mxfile>"#;
    assert!(
        import_diagram(drawio, Some("arch.drawio"))
            .unwrap()
            .is_none()
    );

    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="80"><rect width="80" height="40" fill="#cccccc"/></svg>"##;
    assert!(import_diagram(svg, Some("icon.svg")).unwrap().is_none());
}

#[test]
fn imports_excalidraw_shapes_bindings_freedraw_groups_rtl_and_unsupported_widgets() {
    let mut dense_pts = String::from("[");
    for i in 0..600 {
        if i > 0 {
            dense_pts.push(',');
        }
        dense_pts.push_str(&format!("[{},{}]", i as f32 * 0.5, (i % 7) as f32 * 2.0));
    }
    dense_pts.push(']');

    let raw = format!(
        r##"{{
  "type": "excalidraw",
  "version": 2,
  "source": "https://excalidraw.com",
  "appState": {{ "viewBackgroundColor": "#f8fafc" }},
  "elements": [
    {{
      "id": "frame-1",
      "type": "frame",
      "x": -500,
      "y": -320,
      "width": 720,
      "height": 420,
      "name": "طبقة الخدمات"
    }},
    {{
      "id": "rect-1",
      "type": "rectangle",
      "x": -440,
      "y": -240,
      "width": 180,
      "height": 80,
      "angle": 0.0,
      "strokeColor": "#1e3a8a",
      "backgroundColor": "#dbeafe",
      "strokeWidth": 2,
      "strokeStyle": "solid",
      "roundness": {{ "type": 3 }},
      "opacity": 100,
      "groupIds": ["grp-auth"],
      "frameId": "frame-1",
      "boundElements": [{{ "id": "txt-rect-1", "type": "text" }}, {{ "id": "arr-1", "type": "arrow" }}]
    }},
    {{
      "id": "txt-rect-1",
      "type": "text",
      "x": -420,
      "y": -215,
      "width": 140,
      "height": 30,
      "text": "بوابة الدفع",
      "fontSize": 18,
      "strokeColor": "#1e3a8a",
      "containerId": "rect-1"
    }},
    {{
      "id": "dia-1",
      "type": "diamond",
      "x": -120,
      "y": -250,
      "width": 150,
      "height": 100,
      "angle": 0.0,
      "strokeColor": "#92400e",
      "backgroundColor": "#fef3c7",
      "strokeWidth": 2,
      "strokeStyle": "dashed",
      "opacity": 90,
      "groupIds": ["grp-auth"],
      "frameId": "frame-1"
    }},
    {{
      "id": "txt-dia-1",
      "type": "text",
      "x": -90,
      "y": -215,
      "width": 90,
      "height": 25,
      "text": "تحقق؟",
      "fontSize": 16,
      "containerId": "dia-1"
    }},
    {{
      "id": "ell-1",
      "type": "ellipse",
      "x": -110,
      "y": -60,
      "width": 140,
      "height": 70,
      "angle": 0.5235988,
      "strokeColor": "#065f46",
      "backgroundColor": "transparent",
      "strokeWidth": 2,
      "frameId": "frame-1"
    }},
    {{
      "id": "note-standalone",
      "type": "text",
      "x": -440,
      "y": -80,
      "width": 160,
      "height": 32,
      "text": "Offline audit trail",
      "fontSize": 15,
      "strokeColor": "#334155"
    }},
    {{
      "id": "arr-1",
      "type": "arrow",
      "x": -260,
      "y": -200,
      "width": 140,
      "height": 0,
      "strokeColor": "#1e293b",
      "strokeWidth": 2,
      "points": [[0, 0], [70, 0], [140, 0]],
      "startBinding": {{ "elementId": "rect-1", "focus": 0, "gap": 1, "fixedPoint": [1.0, 0.5] }},
      "endBinding": {{ "elementId": "dia-1", "focus": 0, "gap": 1, "fixedPoint": [0.0, 0.5] }},
      "startArrowhead": null,
      "endArrowhead": "arrow"
    }},
    {{
      "id": "txt-arr-1",
      "type": "text",
      "x": -210,
      "y": -220,
      "width": 60,
      "height": 20,
      "text": "HTTPS",
      "containerId": "arr-1"
    }},
    {{
      "id": "free-1",
      "type": "freedraw",
      "x": -430,
      "y": -20,
      "width": 300,
      "height": 14,
      "strokeColor": "#64748b",
      "strokeWidth": 2,
      "points": {dense_pts}
    }},
    {{
      "id": "deleted-1",
      "type": "rectangle",
      "x": 0,
      "y": 0,
      "width": 100,
      "height": 100,
      "isDeleted": true
    }},
    {{
      "id": "embed-1",
      "type": "embeddable",
      "x": 280,
      "y": -200,
      "width": 300,
      "height": 200,
      "link": "https://video.example.invalid/watch"
    }},
    {{
      "id": "img-ext",
      "type": "image",
      "x": 280,
      "y": 40,
      "width": 120,
      "height": 90,
      "fileId": "missing-remote-file"
    }}
  ]
}}"##
    );

    let imported = import_diagram(raw.as_bytes(), Some("payments.excalidraw"))
        .unwrap()
        .expect("Excalidraw diagram must be recognized");
    assert_eq!(imported.source, ImportSource::Excalidraw);
    assert!(
        !imported.session.can_undo(),
        "import must not create undo history"
    );

    let page = &imported.session.pages()[0];
    // Deleted element and bound text helpers must not appear as separate nodes.
    assert!(
        page.nodes.iter().any(|n| n.kind == NodeKind::RoundedRect
            && n.label == "بوابة الدفع"
            && n.rtl == Some(true)),
        "Arabic bound text must attach to rounded rectangle with RTL: {:?}",
        page.nodes
    );
    assert!(
        page.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Diamond && n.label == "تحقق؟"),
        "bound text must attach to diamond"
    );
    assert!(
        page.nodes.iter().any(|n| n.kind == NodeKind::Ellipse
            && (n.rotation_deg - 30.0).abs() < 0.5
            && n.fill.is_none()),
        "ellipse radian rotation and transparent fill must convert cleanly"
    );
    assert!(
        page.nodes
            .iter()
            .any(|n| n.frame.is_some() && n.label == "طبقة الخدمات"),
        "Excalidraw frame must import as Rosoom frame"
    );
    assert!(
        page.nodes.iter().any(|n| n.group),
        "Excalidraw groupIds must synthesize a group node"
    );
    // Negative coordinates must be shifted onto positive canvas coordinates.
    assert!(
        page.nodes
            .iter()
            .all(|n| n.bounds.x >= 0.0 && n.bounds.y >= 0.0),
        "negative whiteboard coordinates must shift into positive canvas bounds"
    );
    // Arrow with bound text + bindings + freedraw outline.
    assert!(
        page.edges.iter().any(|e| e.label == "HTTPS"
            && e.from_node.is_some()
            && e.to_node.is_some()
            && e.stroke.end_arrow),
        "arrow must bind to endpoints and carry bound label"
    );
    assert!(
        page.edges
            .iter()
            .any(|e| e.from_node.is_none() && e.to_node.is_none() && e.waypoints.len() <= 256),
        "freedraw polyline must import as bounded unattached outline"
    );

    // Unsupported widgets honestly listed in EN & AR.
    assert_eq!(imported.unsupported.len(), 2, "{:?}", imported.unsupported);
    let en = imported.unsupported_notice(false);
    let ar = imported.unsupported_notice(true);
    assert!(en.contains("Excalidraw") && en.contains("embed"), "{en}");
    assert!(
        ar.contains("Excalidraw") && ar.contains("غير مدعومة"),
        "{ar}"
    );

    // Saves cleanly as .drawio that draw.io / Rosoom reopens!
    let drawio_xml = write_drawio(&imported.session).unwrap();
    assert!(drawio_xml.contains("textDirection=rtl;"));
    let reopened = DiagramSession::from_drawio(drawio_xml.as_bytes()).unwrap();
    assert_eq!(reopened.pages().len(), 1);
    assert!(
        reopened.pages()[0]
            .nodes
            .iter()
            .any(|n| n.label == "بوابة الدفع")
    );
    assert!(reopened.pages()[0].edges.iter().any(|e| e.label == "HTTPS"));

    // View/fuzz `parse()` also renders Excalidraw bytes directly!
    let parsed_doc = parse(raw.as_bytes()).unwrap();
    assert_eq!(parsed_doc.pages.len(), 1);
    assert!(!parsed_doc.pages[0].items.is_empty());
}

#[test]
fn imports_yed_graphml_and_standard_unpositioned_graphml_with_auto_layout() {
    let yed = r##"<?xml version="1.0" encoding="UTF-8"?>
<graphml xmlns="http://graphml.graphdrawing.org/xmlns"
         xmlns:y="http://www.yworks.com/xml/graphml">
  <key id="d0" for="node" yfiles.type="nodegraphics"/>
  <key id="d1" for="edge" yfiles.type="edgegraphics"/>
  <graph id="G" edgedefault="directed">
    <node id="n0">
      <data key="d0">
        <y:ShapeNode>
          <y:Geometry height="60.0" width="150.0" x="80.0" y="100.0"/>
          <y:Fill color="#E0F2FE" transparent="false"/>
          <y:BorderStyle color="#0284C7" type="line" width="2.0"/>
          <y:NodeLabel fontSize="14" textColor="#0F172A">خدمة الهوية</y:NodeLabel>
          <y:Shape type="roundrectangle"/>
        </y:ShapeNode>
      </data>
    </node>
    <node id="n1">
      <data key="d0">
        <y:ShapeNode>
          <y:Geometry height="70.0" width="130.0" x="340.0" y="95.0"/>
          <y:Fill color="#FEF9C3" transparent="false"/>
          <y:BorderStyle color="#CA8A04" type="dashed" width="1.5"/>
          <y:NodeLabel fontSize="14" textColor="#0F172A">قاعدة البيانات</y:NodeLabel>
          <y:Shape type="cylinder"/>
        </y:ShapeNode>
      </data>
    </node>
    <edge id="e0" source="n0" target="n1">
      <data key="d1">
        <y:PolyLineEdge>
          <y:Path sx="0.0" sy="0.0" tx="0.0" ty="0.0">
            <y:Point x="275.0" y="130.0"/>
          </y:Path>
          <y:LineStyle color="#334155" type="line" width="1.5"/>
          <y:Arrows source="none" target="standard"/>
          <y:EdgeLabel>استعلام</y:EdgeLabel>
        </y:PolyLineEdge>
      </data>
    </edge>
  </graph>
</graphml>"##;

    let imported_yed = import_diagram(yed.as_bytes(), Some("service.graphml"))
        .unwrap()
        .expect("yEd GraphML must import");
    assert_eq!(imported_yed.source, ImportSource::GraphMl);
    let p = &imported_yed.session.pages()[0];
    assert_eq!(p.nodes.len(), 2);
    assert_eq!(p.edges.len(), 1);
    assert!(
        p.nodes
            .iter()
            .any(|n| n.kind == NodeKind::RoundedRect && n.label == "خدمة الهوية")
    );
    assert!(
        p.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Cylinder && n.label == "قاعدة البيانات")
    );
    assert_eq!(p.edges[0].label, "استعلام");

    let yed_drawio = write_drawio(&imported_yed.session).unwrap();
    let reopened = DiagramSession::from_drawio(yed_drawio.as_bytes()).unwrap();
    assert_eq!(reopened.pages()[0].nodes.len(), 2);
    assert_eq!(reopened.pages()[0].edges.len(), 1);

    // Standard GraphML WITHOUT coordinates -> must auto-layout cleanly without overlap!
    let plain_graphml = r#"<?xml version="1.0" encoding="UTF-8"?>
<graphml xmlns="http://graphml.graphdrawing.org/xmlns">
  <key id="k_label" for="node" attr.name="label" attr.type="string"/>
  <key id="k_edge" for="edge" attr.name="relation" attr.type="string"/>
  <graph id="Pipeline" edgedefault="directed">
    <node id="ingest"><data key="k_label">Ingest Events</data></node>
    <node id="validate"><data key="k_label">Validate Schema</data></node>
    <node id="archive"><data key="k_label">Archive Parquet</data></node>
    <edge source="ingest" target="validate"><data key="k_edge">stream</data></edge>
    <edge source="validate" target="archive"><data key="k_edge">batch</data></edge>
  </graph>
</graphml>"#;

    let imported_plain = import_diagram(plain_graphml.as_bytes(), Some("pipeline.graphml"))
        .unwrap()
        .expect("standard GraphML must import");
    assert!(!imported_plain.session.can_undo());
    let pp = &imported_plain.session.pages()[0];
    assert_eq!(pp.nodes.len(), 3);
    assert_eq!(pp.edges.len(), 2);
    // Verify auto-layout gave distinct non-overlapping bounding boxes.
    for i in 0..pp.nodes.len() {
        for j in (i + 1)..pp.nodes.len() {
            let a = pp.nodes[i].bounds;
            let b = pp.nodes[j].bounds;
            assert!(
                (a.x - b.x).abs() > 1.0 || (a.y - b.y).abs() > 1.0,
                "auto-layout must separate unpositioned GraphML nodes: {a:?} vs {b:?}"
            );
        }
    }
    assert!(parse(plain_graphml.as_bytes()).is_ok());
}

#[test]
fn imports_gliffy_stage_layers_shapes_html_labels_and_constrained_lines() {
    let gliffy = r##"{
  "contentType": "application/gliffy+json",
  "version": "1.3",
  "stage": {
    "background": "#ffffff",
    "width": 1000,
    "height": 700,
    "layers": [
      { "guid": "L0", "name": "Architecture", "visible": true, "locked": false }
    ],
    "objects": [
      {
        "id": 10,
        "uid": "com.gliffy.shape.flowchart.flowchart_v1.default.process",
        "layerId": "L0",
        "x": 100,
        "y": 140,
        "width": 160,
        "height": 75,
        "rotation": 0,
        "graphic": {
          "type": "Shape",
          "Shape": {
            "tid": "com.gliffy.stencil.rectangle.basic_v1",
            "strokeWidth": 2,
            "strokeColor": "#1d4ed8",
            "fillColor": "#eff6ff",
            "dashStyle": null
          }
        },
        "children": [
          {
            "id": 11,
            "uid": null,
            "x": 0,
            "y": 0,
            "width": 160,
            "height": 75,
            "graphic": {
              "type": "Text",
              "Text": {
                "html": "<p style=\"text-align:center;\"><span style=\"font-size:15px;color:#0f172a;\"><b>استلام الطلب</b></span></p>"
              }
            }
          }
        ]
      },
      {
        "id": 20,
        "uid": "com.gliffy.shape.flowchart.flowchart_v1.default.decision",
        "layerId": "L0",
        "x": 380,
        "y": 130,
        "width": 130,
        "height": 95,
        "rotation": 0,
        "graphic": {
          "type": "Shape",
          "Shape": {
            "tid": "com.gliffy.stencil.diamond.basic_v1",
            "strokeWidth": 2,
            "strokeColor": "#b45309",
            "fillColor": "#fef3c7",
            "dashStyle": "dashed"
          }
        },
        "children": [
          {
            "id": 21,
            "x": 0,
            "y": 0,
            "width": 130,
            "height": 95,
            "graphic": {
              "type": "Text",
              "Text": { "html": "<p>مقبول؟</p>" }
            }
          }
        ]
      },
      {
        "id": 30,
        "uid": "com.gliffy.shape.basic.basic_v1.default.line",
        "layerId": "L0",
        "x": 0,
        "y": 0,
        "width": 100,
        "height": 100,
        "graphic": {
          "type": "Line",
          "Line": {
            "strokeWidth": 2,
            "strokeColor": "#334155",
            "fillColor": "none",
            "dashStyle": null,
            "startArrow": 0,
            "endArrow": 2,
            "interpolationType": "orthogonal",
            "controlPath": [[260, 177.5], [320, 177.5], [380, 177.5]]
          }
        },
        "constraints": {
          "constraints": [],
          "startConstraint": {
            "type": "StartPositionConstraint",
            "StartPositionConstraint": { "nodeId": 10, "px": 1.0, "py": 0.5 }
          },
          "endConstraint": {
            "type": "EndPositionConstraint",
            "EndPositionConstraint": { "nodeId": 20, "px": 0.0, "py": 0.5 }
          }
        },
        "children": [
          {
            "id": 31,
            "graphic": {
              "type": "Text",
              "Text": { "html": "<p>فحص</p>" }
            }
          }
        ]
      },
      {
        "id": 40,
        "uid": "com.gliffy.shape.external.widget",
        "x": 600,
        "y": 140,
        "width": 120,
        "height": 80,
        "graphic": {
          "type": "Image",
          "Image": { "url": "https://cdn.example.invalid/vendor.png" }
        }
      }
    ]
  }
}"##;

    let imported = import_diagram(gliffy.as_bytes(), Some("flow.gliffy"))
        .unwrap()
        .expect("Gliffy JSON must import");
    assert_eq!(imported.source, ImportSource::Gliffy);
    let p = &imported.session.pages()[0];
    assert_eq!(p.nodes.len(), 2);
    assert!(
        p.nodes
            .iter()
            .any(|n| n.label == "استلام الطلب" && n.rtl == Some(true))
    );
    assert!(
        p.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Diamond && n.label == "مقبول؟")
    );
    assert_eq!(p.edges.len(), 1);
    assert_eq!(p.edges[0].label, "فحص");
    assert!(p.edges[0].from_node.is_some() && p.edges[0].to_node.is_some());
    assert_eq!(imported.unsupported.len(), 1);

    let xml = write_drawio(&imported.session).unwrap();
    let reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(reopened.pages()[0].nodes.len(), 2);
    assert_eq!(reopened.pages()[0].edges.len(), 1);
    assert!(parse(gliffy.as_bytes()).is_ok());
}

#[test]
fn imports_lucidchart_zip_package_and_multi_page_json() {
    let doc_json = r##"{
  "version": 1,
  "pages": [
    {
      "id": "p-main",
      "title": "مسار الاعتماد",
      "shapes": [
        {
          "id": "s1",
          "type": "process",
          "boundingBox": { "x": 80, "y": 100, "w": 160, "h": 70, "rotation": 0 },
          "text": "تقديم الطلب",
          "style": {
            "fill": { "type": "color", "color": "#e0f2fe" },
            "stroke": { "color": "#0369a1", "width": 2, "style": "solid" },
            "rounding": 8
          }
        },
        {
          "id": "s2",
          "type": "decision",
          "boundingBox": { "x": 340, "y": 95, "w": 130, "h": 80 },
          "text": "مكتمل؟",
          "style": {
            "fill": "#fef9c3",
            "stroke": { "color": "#a16207", "width": 2, "style": "dashed" }
          }
        },
        {
          "id": "s3",
          "type": "jiraCard",
          "boundingBox": { "x": 540, "y": 95, "w": 180, "h": 90 }
        }
      ],
      "lines": [
        {
          "id": "l1",
          "lineType": "elbow",
          "endpoint1": {
            "type": "shapeEndpoint",
            "shapeId": "s1",
            "position": { "x": 1.0, "y": 0.5 },
            "style": "none"
          },
          "endpoint2": {
            "type": "shapeEndpoint",
            "shapeId": "s2",
            "position": { "x": 0.0, "y": 0.5 },
            "style": "arrow"
          },
          "stroke": { "color": "#1e293b", "width": 2, "style": "solid" },
          "text": [{ "text": "مراجعة", "position": 0.5 }]
        }
      ]
    },
    {
      "id": "p-notes",
      "title": "Notes",
      "shapes": [
        {
          "id": "n1",
          "type": "stickyNote",
          "boundingBox": { "x": 60, "y": 60, "w": 180, "h": 140 },
          "text": "Keep offline!",
          "style": { "fill": "#fef08a" }
        }
      ],
      "lines": []
    }
  ]
}"##
    .as_bytes();

    let lucid_zip = make_zip(&[("document.json", doc_json)]);
    let imported = import_diagram(&lucid_zip, Some("approval.lucid"))
        .unwrap()
        .expect(".lucid ZIP package must import");
    assert_eq!(imported.source, ImportSource::Lucidchart);
    assert_eq!(imported.session.pages().len(), 2);
    assert_eq!(imported.session.pages()[0].name, "مسار الاعتماد");
    assert_eq!(imported.session.pages()[0].nodes.len(), 2);
    assert_eq!(imported.session.pages()[0].edges.len(), 1);
    assert_eq!(imported.session.pages()[0].edges[0].label, "مراجعة");
    assert_eq!(imported.session.pages()[1].nodes.len(), 1);
    assert_eq!(imported.unsupported.len(), 1);

    let xml = write_drawio(&imported.session).unwrap();
    let reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(reopened.pages().len(), 2);
    assert!(parse(&lucid_zip).is_ok());
}

#[test]
fn imports_miro_board_json_rtb_zip_and_svg_with_metadata() {
    let miro_json = r##"{
  "type": "miro",
  "board": { "name": "خريطة المنتج" },
  "items": [
    {
      "id": "frm-1",
      "type": "frame",
      "data": { "title": "الربع الأول" },
      "position": { "x": 400, "y": 300, "origin": "center" },
      "geometry": { "width": 700, "height": 440 }
    },
    {
      "id": "stk-1",
      "type": "sticky_note",
      "parent": { "id": "frm-1" },
      "data": { "content": "<p>مقابلات المستخدمين</p>", "shape": "square" },
      "style": { "fillColor": "light_yellow" },
      "position": { "x": 160, "y": 180, "origin": "center", "relativeTo": "parent_top_left" },
      "geometry": { "width": 180, "height": 160 }
    },
    {
      "id": "crd-1",
      "type": "card",
      "parent": { "id": "frm-1" },
      "data": { "title": "إطلاق النسخة", "description": "<p>اختبار شامل دون اتصال</p>" },
      "style": { "cardTheme": "#2563eb" },
      "position": { "x": 500, "y": 180, "origin": "center", "relativeTo": "parent_top_left" },
      "geometry": { "width": 220, "height": 140 }
    },
    {
      "id": "conn-1",
      "type": "connector",
      "shape": "elbowed",
      "startItem": { "id": "stk-1", "snapTo": "right" },
      "endItem": { "id": "crd-1", "snapTo": "left" },
      "captions": [{ "content": "يؤدي إلى", "position": "50%" }],
      "style": { "strokeColor": "#1e293b", "strokeWidth": "2.0", "endStrokeCap": "stealth" }
    },
    {
      "id": "vid-1",
      "type": "embed",
      "data": { "url": "https://miro.example.invalid/embed/1" },
      "position": { "x": 900, "y": 300, "origin": "center" },
      "geometry": { "width": 320, "height": 200 }
    }
  ]
}"##
    .as_bytes();

    // 1. Direct Miro JSON
    let imported = import_diagram(miro_json, Some("roadmap.json"))
        .unwrap()
        .expect("Miro board JSON must import");
    assert_eq!(imported.source, ImportSource::Miro);
    let p = &imported.session.pages()[0];
    assert_eq!(p.name, "خريطة المنتج");
    assert_eq!(p.nodes.len(), 3);
    assert!(
        p.nodes
            .iter()
            .any(|n| n.frame.is_some() && n.label == "الربع الأول")
    );
    assert!(
        p.nodes
            .iter()
            .any(|n| n.label == "مقابلات المستخدمين" && n.source_style.contains("shape=note"))
    );
    assert!(
        p.nodes
            .iter()
            .any(|n| n.label.contains("إطلاق النسخة") && n.label.contains("اختبار شامل دون اتصال"))
    );
    assert_eq!(p.edges.len(), 1);
    assert_eq!(p.edges[0].label, "يؤدي إلى");
    assert_eq!(imported.unsupported.len(), 1);

    // 2. Miro .rtb backup ZIP
    let rtb_zip = make_zip(&[("board.json", miro_json)]);
    let imported_rtb = import_diagram(&rtb_zip, Some("backup.rtb"))
        .unwrap()
        .expect(".rtb backup must import");
    assert_eq!(imported_rtb.source, ImportSource::Miro);
    assert_eq!(imported_rtb.session.pages()[0].nodes.len(), 3);
    assert!(parse(&rtb_zip).is_ok());

    // 3. Miro SVG-with-metadata (both inline HTML inside <metadata> and <![CDATA[...]]>)
    let miro_svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="600"><metadata id="miro-board-data">{}</metadata><rect width="10" height="10"/></svg>"#,
        std::str::from_utf8(miro_json).unwrap()
    );
    let imported_svg = import_diagram(miro_svg.as_bytes(), Some("board.svg"))
        .unwrap()
        .expect("Miro SVG-with-metadata must import as editable Miro session");
    assert_eq!(imported_svg.source, ImportSource::Miro);
    assert_eq!(imported_svg.session.pages()[0].nodes.len(), 3);

    let miro_cdata_svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="600"><metadata id="miro-board-data"><![CDATA[{}]]></metadata><rect width="10" height="10"/></svg>"#,
        std::str::from_utf8(miro_json).unwrap()
    );
    let imported_cdata = import_diagram(miro_cdata_svg.as_bytes(), Some("board-cdata.svg"))
        .unwrap()
        .expect("Miro CDATA SVG-with-metadata must import as editable Miro session");
    assert_eq!(imported_cdata.session.pages()[0].nodes.len(), 3);

    // Clean .drawio round-trip
    let xml = write_drawio(&imported.session).unwrap();
    let reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(reopened.pages()[0].nodes.len(), 3);
    assert_eq!(reopened.pages()[0].edges.len(), 1);
}

#[test]
fn importers_reject_or_survive_hostile_and_malformed_inputs_without_panicking() {
    // Deeply nested JSON (>64 levels) rejected cleanly before stack exhaustion.
    let mut deep = String::new();
    for _ in 0..100 {
        deep.push_str(r#"{"a":"#);
    }
    deep.push('1');
    for _ in 0..100 {
        deep.push('}');
    }
    assert!(import_diagram(deep.as_bytes(), Some("deep.excalidraw")).is_err());
    assert!(parse(deep.as_bytes()).is_err());

    // Cyclic groups/frames and dangling bindings in Excalidraw never hang or panic.
    let cyclic = br#"{
      "type": "excalidraw",
      "elements": [
        { "id": "f1", "type": "frame", "x": 0, "y": 0, "width": 200, "height": 200, "frameId": "f2", "name": "A" },
        { "id": "f2", "type": "frame", "x": 10, "y": 10, "width": 150, "height": 150, "frameId": "f1", "name": "B" },
        { "id": "a1", "type": "arrow", "x": 20, "y": 20, "points": [[0,0],[80,40]],
          "startBinding": { "elementId": "missing-1" },
          "endBinding": { "elementId": "missing-2" } }
      ]
    }"#;
    let res = import_diagram(cyclic, Some("cyclic.excalidraw"))
        .unwrap()
        .expect("cyclic frameIds must break cycle cleanly");
    assert_eq!(res.session.pages()[0].nodes.len(), 2);
    assert_eq!(res.session.pages()[0].edges.len(), 1);

    // UTF-8 BOM prefix on Excalidraw JSON works seamlessly.
    let mut with_bom = vec![0xEF, 0xBB, 0xBF];
    with_bom.extend_from_slice(cyclic);
    assert!(
        import_diagram(&with_bom, Some("bom.excalidraw"))
            .unwrap()
            .is_some()
    );

    // Truncated / garbage bytes with every foreign extension never panic.
    for ext in [
        "excalidraw",
        "graphml",
        "gliffy",
        "gon",
        "lucid",
        "rtb",
        "json",
    ] {
        for bad in [
            &b""[..],
            &b"{"[..],
            &b"<graphml"[..],
            &b"PK\x03\x04broken"[..],
            &b"\xff\xfe\x00\x01"[..],
        ] {
            let name = format!("hostile.{ext}");
            let _ = import_diagram(bad, Some(&name));
            let _ = parse(bad);
        }
    }
}
