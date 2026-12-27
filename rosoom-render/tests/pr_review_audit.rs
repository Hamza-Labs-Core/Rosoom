// SPDX-License-Identifier: MPL-2.0
//! Regression cases adapted from the independent PR audit.
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, write::DeflateEncoder};
use rosoom_core::{
    Box2,
    edit::{DiagramSession, NodeKind},
    write::{write_drawio, write_svg},
};
use std::io::Write;
fn deflate_b64(xml: &str) -> String {
    let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
    enc.write_all(xml.as_bytes()).unwrap();
    STANDARD.encode(enc.finish().unwrap())
}

// =========================================================================
// CHECK 1: Round-trip .drawio preservation (open -> edit one shape -> save)
// =========================================================================
#[test]
fn check1_roundtrip_preservation() {
    println!("\n=== CHECK 1: ROUND-TRIP .drawio ===");

    // 1A: Unknown style keys, custom attributes (<object>), layers, compressed page,
    // HTML labels (bold, color, br, links, entities, nested), unknown stencils, edge HTML & style.
    let inner_page2 = r#"<mxGraphModel dx="900" dy="600" grid="1" gridSize="10" pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0" value="LayerComp"/><mxCell id="c1" value="Compressed Node" style="shape=mxgraph.vendor.custom;myKey=myVal;fillColor=#ffffff;strokeColor=#000000;fontSize=12;" vertex="1" parent="1"><mxGeometry x="20" y="20" width="120" height="60" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let compressed = deflate_b64(inner_page2);

    let original_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<mxfile host="app.diagrams.net">
  <diagram id="d-custom-1" name="Main">
    <mxGraphModel dx="1000" dy="700" grid="1" gridSize="10" pageWidth="1000" pageHeight="700">
      <root>
        <mxCell id="0"/>
        <mxCell id="L1" value="BaseLayer" parent="0" style="locked=0;customLayerKey=keepMe;"/>
        <mxCell id="L2" value="Overlay" parent="0" visible="0" style="locked=1;"/>
        <object id="obj1" label="&lt;b&gt;Bold &lt;font color=&quot;#cc0000&quot;&gt;Red&lt;/font&gt;&lt;/b&gt;&lt;br&gt;&lt;a href=&quot;https://example.org/a?x=1&amp;amp;y=2&quot;&gt;Link &amp;amp; &amp;lt;tag&amp;gt;&lt;/a&gt;" tooltip="Keep this tooltip" customAttr="secret-42">
          <mxCell style="rounded=1;whiteSpace=wrap;html=1;customStyle=foo123;opacity=50;textOpacity=100;fillColor=#ffffff;strokeColor=#000000;fontSize=12;" vertex="1" parent="L1">
            <mxGeometry x="40" y="40" width="200" height="80" as="geometry"/>
          </mxCell>
        </object>
        <mxCell id="default_styled" value="Default DrawIO Box" style="whiteSpace=wrap;html=0;" vertex="1" parent="L1">
          <mxGeometry x="300" y="40" width="120" height="60" as="geometry"/>
        </mxCell>
        <mxCell id="stencil_node" value="" style="shape=mxgraph.unknown.widget;vendorFlag=99;fillColor=#eeeeee;strokeColor=#333333;fontSize=12;" vertex="1" parent="L1">
          <mxGeometry x="40" y="160" width="120" height="60" as="geometry"/>
        </mxCell>
        <mxCell id="edit_me" value="Before Edit" style="rounded=0;whiteSpace=wrap;html=0;fillColor=#ffffff;strokeColor=#000000;fontSize=12;" vertex="1" parent="L1">
          <mxGeometry x="300" y="160" width="120" height="60" as="geometry"/>
        </mxCell>
        <mxCell id="swim1" value="Lane" style="swimlane;startSize=23;fillColor=#ffffff;strokeColor=#000000;fontSize=12;" vertex="1" parent="L1">
          <mxGeometry x="500" y="40" width="220" height="180" as="geometry"/>
        </mxCell>
        <mxCell id="child_in_swim" value="Child" style="rounded=0;whiteSpace=wrap;fillColor=#ffffff;strokeColor=#000000;fontSize=12;" vertex="1" parent="swim1">
          <mxGeometry x="20" y="40" width="100" height="40" as="geometry"/>
        </mxCell>
        <mxCell id="edge1" value="&lt;b&gt;Edge Bold&lt;/b&gt;&lt;br&gt;&lt;font color=&quot;#008800&quot;&gt;Green&lt;/font&gt;" style="edgeStyle=orthogonalEdgeStyle;html=1;jumpStyle=arc;jumpSize=8;customEdgeKey=keepEdge;strokeColor=#000000;fontSize=12;" edge="1" parent="L1" source="obj1" target="edit_me">
          <mxGeometry relative="1" as="geometry"/>
        </mxCell>
        <mxCell id="textbox_bg" value="Tinted Text" style="text;html=0;fillColor=#ffeeaa;strokeColor=#aa8800;fontSize=12;" vertex="1" parent="L1">
          <mxGeometry x="40" y="260" width="120" height="40" as="geometry"/>
        </mxCell>
      </root>
    </mxGraphModel>
  </diagram>
  <diagram id="d-comp-2" name="CompressedPage">{compressed}</diagram>
</mxfile>"#
    );

    let mut session = DiagramSession::from_drawio(original_xml.as_bytes()).expect("from_drawio");
    println!("import_simplified = {}", session.import_simplified());

    // Edit ONE shape ("Before Edit")
    let target_id = session.pages()[0]
        .nodes
        .iter()
        .find(|n| n.label == "Before Edit")
        .unwrap()
        .id;
    session.move_node(0, target_id, 15., 10.).unwrap();

    let saved = write_drawio(&session).expect("write_drawio");

    let expected = original_xml
        .split("<mxGraphModel")
        .nth(1)
        .unwrap()
        .split("</mxGraphModel>")
        .next()
        .unwrap()
        .replace("x=\"300\" y=\"160\"", "x=\"315\" y=\"170\"");
    assert!(saved.contains(&expected), "{saved}");
    let untouched =
        format!(r#"<diagram id="d-comp-2" name="CompressedPage">{compressed}</diagram>"#);
    assert!(saved.contains(&untouched));
    let mut edited = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    edited
        .move_node(1, edited.pages()[1].nodes[0].id, 5., 7.)
        .unwrap();
    let changed = write_drawio(&edited).unwrap();
    assert!(changed.contains(&inner_page2.replace(r#"x="20" y="20""#, r#"x="25" y="27""#)));
    if let Some(dir) = std::env::var_os("ROSOOM_COMPARE_PAGES") {
        let dir = std::path::Path::new(&dir);
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("original-compression.drawio"), &saved).unwrap();
        std::fs::write(dir.join("after-edit.drawio"), changed).unwrap();
    }
    let again = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    let child = &again.pages()[0]
        .nodes
        .iter()
        .find(|n| n.label == "Child")
        .unwrap();
    assert!(child.group_id.is_some());
    assert_eq!((child.bounds.x, child.bounds.y), (520., 80.));
    let non_cardinal = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" vertex="1" parent="1"><mxGeometry x="0" y="0" width="100" height="60" as="geometry"/></mxCell><mxCell id="b" vertex="1" parent="1"><mxGeometry x="200" y="0" width="100" height="60" as="geometry"/></mxCell><mxCell id="e" edge="1" parent="1" source="a" target="b" style="exitX=0.25;exitY=1;entryX=0.75;entryY=0;"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let with_link = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><object id="a" label="Go" link="https://example.org"><mxCell vertex="1" parent="1"><mxGeometry x="0" y="0" width="100" height="60" as="geometry"/></mxCell></object></root></mxGraphModel>"#;
    for input in [non_cardinal, with_link] {
        let mut doc = DiagramSession::from_drawio(input.as_bytes()).unwrap();
        assert!(write_drawio(&doc).unwrap().contains(input));
        let id = doc.pages()[0].nodes[0].id;
        doc.set_node_label(0, id, "Changed & saved", None).unwrap();
        let result = write_drawio(&doc).unwrap();
        assert!(result.contains("Changed &amp; saved"));
        assert!(result.contains("https://example.org") || result.contains("exitX=0.25;exitY=1"));
    }
}
#[test]
fn panel_triangle_is_not_a_rectangle() {
    let s=DiagramSession::from_drawio(br#"<mxGraphModel><root><mxCell id="t" vertex="1" style="shape=triangle;"><mxGeometry width="80" height="80"/></mxCell></root></mxGraphModel>"#).unwrap();
    let svg = write_svg(&s, 0).unwrap();
    assert!(svg.contains("<polygon ") || svg.contains("<path "));
}
#[test]
fn reject_unrenderable_aspect_before_insertion() {
    let mut s = DiagramSession::new_blank(800., 600.).unwrap();
    assert!(
        s.add_node(0, NodeKind::Rectangle, Box2::new(0., 0., 0.0001, 100.), "")
            .is_err()
    );
}

#[test]
fn comparison_files_survive_editing() -> anyhow::Result<()> {
    let dir = std::env::var_os("ROSOOM_COMPARE_FIXTURES")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../tests/drawio-compare/fixtures")
        });
    for f in std::fs::read_dir(dir)? {
        let path = f?.path();
        if path.extension().and_then(|s| s.to_str()) != Some("drawio") {
            continue;
        }
        eprintln!("checking {}", path.display());
        let bytes = std::fs::read(&path)?;
        let mut doc = DiagramSession::from_drawio(&bytes)?;
        let original = write_drawio(&doc)?;
        // Inserting inside a swimlane can intentionally raise its connectors.
        // Exercise a plain append outside all existing containers instead.
        let right = doc.pages()[0]
            .nodes
            .iter()
            .map(|node| node.bounds.x + node.bounds.w)
            .fold(0.0, f32::max);
        let id = doc.add_node(
            0,
            NodeKind::Rectangle,
            Box2::new(right + 10., 10., 60., 30.),
            "New",
        )?;
        let saved = write_drawio(&doc)?;
        if let Some(output) = std::env::var_os("ROSOOM_COMPARE_SAVED") {
            let output = std::path::PathBuf::from(output);
            std::fs::create_dir_all(&output)?;
            std::fs::write(output.join(path.file_name().unwrap()), &saved)?;
        }
        for cell in roxmltree::Document::parse(&original)?
            .descendants()
            .filter(|n| n.has_tag_name("mxCell"))
        {
            assert!(
                saved.contains(&original[cell.range()]),
                "{}",
                path.display()
            );
        }
        let reopened = DiagramSession::from_drawio(saved.as_bytes())?;
        assert_eq!(reopened.pages()[0].nodes.len(), doc.pages()[0].nodes.len());
        doc.delete_node(0, id)?;
        assert_eq!(write_drawio(&doc)?, original);
    }
    Ok(())
}

#[test]
fn geometry_matches_catalog_controls() {
    use rosoom_core::shapes::{LIBRARY, geometry, handles};
    let b = Box2::new(0., 0., 120., 80.);
    let draw = |key: &str| geometry(key, b).unwrap();
    assert_eq!(draw("note"), draw("note;size=30"));
    assert_eq!(
        draw("rounded=1;absoluteArcSize=1"),
        draw("rounded=1;absoluteArcSize=1;arcSize=20")
    );
    assert_eq!(draw("rounded=1"), draw("rounded=1;arcSize=15"));
    assert!(draw("callout").layers[0].path.bounds().bottom() <= 80.);
    assert_ne!(draw("umlFrame"), draw("swimlane"));
    for (key, options) in [
        ("callout", "size=10;position=0.2;position2=0.8;base=40"),
        ("cylinder3", "size=30;lid=0"),
        ("parallelogram", "size=0.4;rounded=1"),
        ("trapezoid", "size=0.4;rounded=1"),
        ("hexagon", "size=0.4;fixedSize=1;rounded=1"),
        ("document", "size=0.5;rounded=1"),
        ("process", "size=0.25;rounded=1"),
        ("umlFrame", "width=90;height=40"),
    ] {
        assert_ne!(draw(key), draw(&format!("shape={key};{options}")), "{key}");
        assert!(!handles(key).is_empty());
    }
    for (key, option) in [
        ("triangle", "flipH=1"),
        ("triangle", "direction=north"),
        ("parallelogram", "flipH=1"),
        ("trapezoid", "flipV=1"),
        ("callout", "flipH=1;flipV=1"),
    ] {
        assert_ne!(draw(key), draw(&format!("{key};{option}")));
    }
    // As they are inserted: each with its own style and size.
    let fresh = |e: &'static rosoom_core::shapes::Entry| {
        let style = rosoom_core::panel::Row::Shape(e).style().unwrap();
        let (w, h) = rosoom_core::panel::size(e.key).unwrap_or((120., 80.));
        geometry(&style, Box2::new(0., 0., w, h)).unwrap().layers
    };
    for (i, a) in LIBRARY.iter().enumerate() {
        let layers = fresh(a);
        for other in &LIBRARY[..i] {
            assert_ne!(layers, fresh(other), "{} duplicates {}", a.key, other.key);
        }
    }
}

#[test]
fn rich_text_survives_unusual_markup() {
    use rosoom_core::{TextBox, label::rich};
    let mut t = TextBox::default();
    for (input, expected) in [
        (
            "<script>alert(1)</script>Hello<style>body{color:red}</style>",
            "Hello",
        ),
        (
            "It&#39;s &#x200F;A &mdash; B &amp; C &lt; D",
            "It's \u{200f}A — B & C < D",
        ),
        ("a &amp; b < c &amp; d", "a & b < c & d"),
        (
            "<span title='x > y' style='color:rgb(255,0,0)'>Hi</span>",
            "Hi",
        ),
    ] {
        rich(&mut t, input);
        assert_eq!(t.text, expected);
    }
    assert_eq!(t.runs[0].color, Some([255, 0, 0, 255]));
    rich(
        &mut t,
        &format!("{}VISIBLE{}", "<span>".repeat(25), "</span>".repeat(25)),
    );
    assert_eq!(t.text, "VISIBLE");
    rich(&mut t, "<b><i>A</b> B</i>");
    assert_eq!(t.runs.len(), 2);
    assert!(!t.runs[1].bold && !t.runs[1].italic);
    rich(
        &mut t,
        "<font size='3' color='red'>a</font><font size='5'>b</font>",
    );
    assert_eq!(t.runs[0].color, Some([255, 0, 0, 255]));
    assert_eq!((t.runs[0].size, t.runs[1].size), (Some(16.), Some(24.)));
}
#[test]
fn markup_and_visible_text_have_separate_limits() {
    use rosoom_core::{edit::MAX_SESSION_TEXT_BYTES, refusal::Refusal};

    const LABEL: usize = 3500;
    let count = MAX_SESSION_TEXT_BYTES / LABEL;
    let drawing = |cells: usize, title_bytes: usize, text_bytes: usize| {
        let title = "x".repeat(title_bytes);
        let text = "y".repeat(text_bytes);
        let mut xml = String::from("<mxGraphModel><root>");
        for id in 0..cells {
            xml.push_str(&format!(r#"<mxCell id="v{id}" vertex="1" style="html=1;" value="&lt;span title='{title}'&gt;{text}&lt;/span&gt;"><mxGeometry width="90" height="70"/></mxCell>"#));
        }
        xml.push_str("</root></mxGraphModel>");
        xml
    };
    // Markup alone exceeds the text budget but fits the structural XML limit.
    let markup = drawing(count, 14_000, 0);
    let session = DiagramSession::from_drawio(markup.as_bytes()).unwrap();
    assert_eq!(session.pages()[0].nodes.len(), count);
    assert!(session.pages()[0].nodes.iter().all(|n| n.label.is_empty()));
    drop(session);

    // One more legal label crosses the aggregate visible text budget.
    let below = drawing(count, 1, LABEL);
    assert!(DiagramSession::from_drawio(below.as_bytes()).is_ok());
    let above = drawing(count + 1, 1, LABEL);
    let error = DiagramSession::from_drawio(above.as_bytes()).err().unwrap();
    assert_eq!(Refusal::of(&error), Some(Refusal::Large));

    // Empty labels still cannot bypass the 16 MiB XML limit.
    let oversized = drawing(300, 60_000, 0);
    assert!(DiagramSession::from_drawio(oversized.as_bytes()).is_err());
}

#[test]
fn panel_queries() {
    use rosoom_core::panel::search;
    for q in [
        "اطار",
        "إِطَار",
        "سحابه",
        "قاعده",
        "عمليه",
        "ملاحظه",
        "بوابه",
        "مهمه",
        "ٱطار",
        "  مستطيل  ",
        "box",
        "square",
        "circle",
        "oval",
        "db",
        "storage",
        "user",
        "stickman",
        "speech",
        "bubble",
        "sticky",
        "pool",
        "rounded",
        "erd",
        "uml actor",
        "flowchart decision",
    ] {
        assert!(!search(q, None, &[], &[]).is_empty(), "{q}");
    }
}

#[test]
fn large_layouts_preserve_fixed_ports() -> anyhow::Result<()> {
    use rosoom_core::{
        edit::Port,
        layout::{Layout, initial_bounds},
    };
    let star = initial_bounds("star", 0., 0.);
    assert_eq!(star.w, star.h);
    for chain in [false, true] {
        let mut s = DiagramSession::new_blank(800., 600.)?;
        let mut prev = None;
        for _ in 0..1000 {
            let id = s.add_node(0, NodeKind::Rectangle, initial_bounds("", 0., 0.), "")?;
            if chain && let Some(p) = prev {
                s.add_edge(0, (p, Port::South), (id, Port::North), false, "")?;
            }
            prev = Some(id);
        }
        let before = s.pages().to_vec();
        s.auto_layout(0, Layout::RightToLeft)?;
        let p = &s.pages()[0];
        let coords: std::collections::HashSet<_> = p
            .nodes
            .iter()
            .map(|n| (n.bounds.x.to_bits(), n.bounds.y.to_bits()))
            .collect();
        assert_eq!(coords.len(), 1000);
        assert_eq!(p.edges, before[0].edges);
        let xml = write_drawio(&s)?;
        DiagramSession::from_drawio(xml.as_bytes())?;
        assert!(s.undo());
        assert_eq!(s.pages(), before);
    }
    Ok(())
}
#[test]
fn hidden_background_and_dark_heading() -> anyhow::Result<()> {
    use rosoom_core::{
        edit::Layer,
        layout::{Layout, Theme},
    };
    let mut s = DiagramSession::new_blank(800., 600.)?;
    let frame = Box2::new(0., 0., 800., 600.);
    s.add_node(0, NodeKind::Rectangle, frame, "Frame")?;
    s.change_layer(
        0,
        1,
        Layer {
            name: "Title".into(),
            hidden: false,
            locked: false,
        },
    )?;
    s.insert_node(
        0,
        1,
        NodeKind::TextBox,
        Box2::new(10., 10., 120., 40.),
        "Heading",
    )?;
    s.change_layer(
        0,
        0,
        Layer {
            name: "Hidden".into(),
            hidden: true,
            locked: false,
        },
    )?;
    s.auto_layout(0, Layout::Tree)?;
    assert_eq!(s.pages()[0].nodes[0].bounds, frame);
    s.apply_theme(0, Theme::Cyan, true)?;
    assert_eq!(s.pages()[0].background.as_deref(), Some("#101820"));
    Ok(())
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn short_caption_and_vertical_lane_fit() -> anyhow::Result<()> {
    use rosoom_core::{Item, parse};
    use rosoom_render::{LocalText, ink_bounds};
    for (style, label, w, h, vertical) in [
        (
            "rhombus;fontStyle=1;fontFamily=Alexandria;fontSize=18;",
            "Approve?",
            164,
            136,
            false,
        ),
        (
            "swimlane;horizontal=0;startSize=23;spacing=6;",
            "Approval Process",
            300,
            240,
            true,
        ),
    ] {
        let xml = format!(
            r#"<mxGraphModel><root><mxCell id="a" vertex="1" style="{style}fillColor=none;strokeColor=none;" value="{label}"><mxGeometry width="{w}" height="{h}"/></mxCell></root></mxGraphModel>"#
        );
        let mut page = parse(xml.as_bytes())?.pages.remove(0);
        page.items
            .retain(|i| matches!(i, Item::Text(_) | Item::Group { .. }));
        let b = ink_bounds(&page, &LocalText).unwrap();
        if vertical {
            assert!(b.width() <= 23. && b.height() > 50., "{b:?}");
        } else {
            assert!(b.height() < 27. && b.width() > 50., "{b:?}");
        }
    }
    Ok(())
}
