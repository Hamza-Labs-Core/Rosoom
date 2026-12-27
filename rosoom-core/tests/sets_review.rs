// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    Item,
    cloud::{Library, MAX_ART_BYTES, PRODUCTS, read_svg},
    edit::DiagramSession,
    write::{write_drawio, write_svg},
};
use std::io::{Cursor, Write};

fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in entries {
        w.start_file(*name, opts).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

const SIMPLE_SVG: &[u8] =
    br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="#123456"/></svg>"##;

#[test]
fn nested_effects_never_panic_or_silently_change_a_logo() {
    for tag in ["clipPath", "mask", "pattern", "marker"] {
        for depth in 0..8 {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><use href="#c">{}<{tag} id="c"><rect width="1" height="1"/></{tag}>{}</use></svg>"##,
                "<g>".repeat(depth),
                "</g>".repeat(depth)
            );
            assert!(rosoom_core::parse(svg.as_bytes()).is_err());
            assert!(read_svg(svg.as_bytes()).is_err());
        }
    }
}
#[test]
fn zip_index_and_stream_limits() {
    for path in ["C:/s3.svg", r"foo\s3.svg", "../s3.svg", "/s3.svg"] {
        assert!(Library::from_zip("aws", &make_zip(&[(path, SIMPLE_SVG)]), |_, _| true).is_err());
    }
    let bomb = make_zip(&[("s3.svg", &vec![b' '; MAX_ART_BYTES + 1])]);
    assert!(bomb.len() < 2048);
    assert!(Library::from_zip("aws", &bomb, |_, _| true).is_err());
    let bad = br#"<svg><mask/></svg>"#;
    for entries in [
        [("s3.svg", SIMPLE_SVG), ("S3.svg", bad), ("rds.svg", bad)],
        [("S3.svg", bad), ("s3.svg", SIMPLE_SVG), ("rds.svg", bad)],
    ] {
        let mut lib = Library::from_zip("aws", &make_zip(&entries), |_, _| true).unwrap();
        assert!(lib.lookup("shape=mxgraph.aws4.s3;").is_some());
        assert_eq!(
            lib.unsupported.into_iter().collect::<Vec<_>>(),
            ["Amazon RDS"]
        );
    }
}
#[test]
fn large_icon_and_forty_logos_reopen() {
    let mut big_svg =
        String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64">"#);
    let mut d = String::from("M0 0");
    for i in 0..6200 {
        d.push_str(&format!(" L{} {}", i % 64, (i / 64) % 64));
    }
    big_svg.push_str(&format!(
        r##"<path d="{d}" fill="none" stroke="#111111"/></svg>"##
    ));
    assert!(big_svg.len() > 32768 && big_svg.len() < MAX_ART_BYTES);
    read_svg(big_svg.as_bytes()).unwrap();
    let mut med_svg =
        String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64">"#);
    let mut d2 = String::from("M0 0");
    for i in 0..500 {
        d2.push_str(&format!(" L{} {}", i % 64, (i / 64) % 64));
    }
    med_svg.push_str(&format!(
        r##"<path d="{d2}" fill="none" stroke="#111111"/></svg>"##
    ));
    assert!(med_svg.len() < 10_000);
    let zip = make_zip(&[("icons/Arch_Amazon-S3_64.svg", med_svg.as_bytes())]);
    let mut lib = Library::from_zip("aws", &zip, |_, _| true).unwrap();
    let s3 = PRODUCTS.iter().find(|p| p.name == "Amazon S3").unwrap();
    let mut session = DiagramSession::new_blank(1000., 600.).unwrap();
    for i in 0..40 {
        session
            .drop_product(0, 0, s3, 80. * i as f32, 40., false)
            .unwrap();
    }
    session.apply_icons(&mut lib, false);
    // Screen/PNG/PDF lowering succeeds
    assert!(session.to_document().is_ok());
    let svg = write_svg(&session, 0).unwrap();
    assert_eq!(svg.matches("<path ").count(), 1);
    assert_eq!(svg.matches("<use ").count(), 40);
    rosoom_core::parse(svg.as_bytes()).unwrap();
}

#[test]
fn product_styles_and_bundled_pod() {
    for style in [
        "shape=mxgraph.gcp2.doubleRect;prIcon=compute_engine;",
        "shape=mxgraph.cisco19.rect;prIcon=router;",
        "shape=mxgraph.oci.id;prIcon=compute;",
    ] {
        let xml = format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" vertex="1" parent="1" style="{style}"><mxGeometry x="10" y="10" width="64" height="64" as="geometry"/></mxCell></root></mxGraphModel>"#
        );
        assert!(
            DiagramSession::from_drawio(xml.as_bytes()).is_ok(),
            "expected from_drawio to load {style}"
        );
    }

    // img/lib/kubernetes/pod.svg is treated as generic Service fallback with no service name
    let k8s_xml = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" vertex="1" parent="1" value="MyPod" style="shape=image;image=img/lib/kubernetes/pod.svg;"><mxGeometry x="10" y="10" width="64" height="64" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let s = DiagramSession::from_drawio(k8s_xml.as_bytes()).unwrap();
    let svg = write_svg(&s, 0).unwrap();
    assert!(svg.contains("#326ce5"));
}

#[test]
fn captions_follow_art_availability() {
    let xml = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" vertex="1" parent="1" value="Orders bucket" style="shape=mxgraph.aws4.s3;verticalLabelPosition=top;verticalAlign=bottom;fontSize=16;"><mxGeometry x="100" y="100" width="64" height="64" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let zip = make_zip(&[("icons/Arch_Amazon-S3_64.svg", SIMPLE_SVG)]);
    let mut lib = Library::from_zip("aws", &zip, |_, _| true).unwrap();
    let doc = s.to_document().unwrap();
    let labels: Vec<_> = doc.pages[0]
        .items
        .iter()
        .filter_map(|i| if let Item::Text(t) = i { Some(t) } else { None })
        .collect();
    assert_eq!(labels.len(), 2);
    assert!(labels.iter().all(|t| t.bounds.y + t.bounds.h <= 100.));
    assert_ne!(labels[0].bounds.y, labels[1].bounds.y);
    s.apply_icons(&mut lib, false);
    assert!(!write_svg(&s, 0).unwrap().contains("Amazon S3"));
    let html = xml
        .replace("Orders bucket", "My &lt;b&gt;Amazon S3&lt;/b&gt;")
        .replace("fontSize=16", "html=1;fontSize=16");
    let s = DiagramSession::from_drawio(html.as_bytes()).unwrap();
    let svg = write_svg(&s, 0).unwrap();
    let doc = roxmltree::Document::parse(&svg).unwrap();
    // The accessible title repeats the caption without painting a second label.
    let visible = doc
        .descendants()
        .filter(|n| n.is_text() && n.ancestors().any(|a| a.has_tag_name("text")))
        .filter_map(|n| n.text())
        .collect::<String>();
    assert_eq!(visible, "My Amazon S3");
}

#[test]
fn product_names_stay_ltr() {
    let s3 = PRODUCTS.iter().find(|p| p.name == "Amazon S3").unwrap();
    let mut s = DiagramSession::new_blank(400., 300.).unwrap();
    s.drop_product(0, 0, s3, 40., 40., true).unwrap();
    let svg_before = write_svg(&s, 0).unwrap();
    let xml = write_drawio(&s).unwrap();
    let reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let svg_after = write_svg(&reopened, 0).unwrap();
    assert!(!svg_before.contains(r#"direction="rtl""#));
    assert!(!svg_after.contains(r#"direction="rtl""#));
}

#[test]
fn png_variants_use_largest_before_spending_budget() {
    let png = |side: u32| {
        let mut bytes = vec![];
        let mut encoder = png::Encoder::new(&mut bytes, side, side);
        encoder.set_color(png::ColorType::Rgba);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&vec![180; side as usize * side as usize * 4])
            .unwrap();
        bytes
    };
    let mut small = png(8);
    small.resize(245000, 0);
    let big = png(64);
    let paths: Vec<_> = (0..70).map(|i| format!("folder{i}/s3_16.png")).collect();
    let mut entries: Vec<_> = paths
        .iter()
        .map(|name| (name.as_str(), small.as_slice()))
        .collect();
    entries.push(("z/s3_64.png", &big));
    let mut library = Library::from_zip("aws", &make_zip(&entries), |_, _| true).unwrap();
    let style = "shape=mxgraph.aws4.s3;";
    assert_eq!(
        library.lookup_png(style, false).unwrap(),
        rosoom_core::cloud::Raster::decode(&big).unwrap()
    );
    assert_eq!(library.missing_label(style, false), None);
    let input = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" vertex="1" parent="1" value="Archive" style="shape=mxgraph.aws4.s3;"><mxGeometry x="32" y="20" width="64" height="64" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let mut doc = DiagramSession::from_drawio(input.as_bytes()).unwrap();
    doc.apply_icons(&mut library, false);
    let export = write_svg(&doc, 0).unwrap();
    assert!(!export.contains("Amazon S3"));
    assert!(export.contains("data:image/png;base64,"));
    assert!(
        rosoom_core::parse(export.as_bytes())
            .unwrap()
            .external
            .is_empty()
    );
}

#[test]
fn portable_product_does_not_require_an_installed_set() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    const MARK:&[u8]=br##"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="40"><path fill="#ce3755" d="M0 0H40L20 40Z"/><circle fill="#1487be" cx="60" cy="20" r="20"/></svg>"##;
    let archive = make_zip(&[("s3.svg", MARK)]);
    let mut set = Library::from_zip("aws", &archive, |_, _| true).unwrap();
    let mut session = DiagramSession::new_blank(240., 160.).unwrap();
    session
        .drop_product(0, 0, &PRODUCTS[0], 80., 32., false)
        .unwrap();
    let fallback = write_drawio(&session).unwrap();
    assert!(fallback.contains("rosoomFallback=1;"));
    let mut session = DiagramSession::from_drawio(fallback.as_bytes()).unwrap();
    session.apply_icons(&mut set, false);
    drop(set);
    let xml = write_drawio(&session).unwrap();
    let document = roxmltree::Document::parse(&xml).unwrap();
    let cell = document
        .descendants()
        .find(|c| c.attribute("vertex") == Some("1"))
        .unwrap();
    let style: std::collections::HashMap<_, _> = cell
        .attribute("style")
        .unwrap()
        .split(';')
        .filter_map(|s| s.split_once('='))
        .collect();
    assert_eq!(style["shape"], "image");
    assert_eq!(style["aspect"], "fixed");
    assert_eq!(style["imageAspect"], "1");
    let geom = cell.first_element_child().unwrap();
    assert_eq!(geom.attribute("width"), Some("80"));
    assert_eq!(geom.attribute("height"), Some("40"));
    assert_eq!(
        STANDARD
            .decode(style["image"].strip_prefix("data:image/svg+xml,").unwrap())
            .unwrap(),
        MARK
    );
    assert!(!xml.contains("mxgraph."));
    let reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(xml, write_drawio(&reopened).unwrap());
    assert_eq!(reopened.pages()[0].nodes[0].bounds.h, 64.);
    let svg = write_svg(&reopened, 0).unwrap();
    assert!(svg.contains("#ce3755") && svg.contains("#1487be"));
    let doc = rosoom_core::parse(xml.as_bytes()).unwrap();
    assert!(doc.pages[0].items.iter().any(|i|matches!(i,Item::Group { items,.. } if matches!(items.as_slice(),[Item::Svg(tree)] if tree.to_string(&Default::default()).contains("#ce3755")))));
    if let Some(path) = std::env::var_os("ROSOOM_COMPARE_LOGO") {
        std::fs::write(path, xml).unwrap();
    }
}

#[test]
fn repeated_art_uses_one_svg_definition_and_compressed_diagram() {
    let mut session = DiagramSession::new_blank(1200., 1200.).unwrap();
    for i in 0..100 {
        session
            .drop_product(
                0,
                0,
                &PRODUCTS[0],
                (i % 10) as f32 * 110.,
                (i / 10) as f32 * 110.,
                false,
            )
            .unwrap();
    }
    let mut mark = String::from_utf8(SIMPLE_SVG.to_vec()).unwrap();
    mark = mark.replace("</svg>", &format!("<!--{}--></svg>", "x".repeat(35 * 1024)));
    let zip = make_zip(&[("s3.svg", mark.as_bytes())]);
    session.apply_icons(
        &mut Library::from_zip("aws", &zip, |_, _| true).unwrap(),
        false,
    );
    let xml = write_drawio(&session).unwrap();
    assert!(!xml.contains("<mxGraphModel"));
    assert!(xml.len() < 512 * 1024);
    let again = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(again.pages()[0].nodes.len(), 100);
    assert_eq!(xml, write_drawio(&again).unwrap());
    let svg = write_svg(&again, 0).unwrap();
    assert_eq!(svg.matches("<use ").count(), 100);
    assert_eq!(svg.matches("<path ").count(), 1);
    rosoom_core::parse(svg.as_bytes()).unwrap();
}

#[test]
fn artwork_variants_and_active_content() {
    let blue = String::from_utf8(SIMPLE_SVG.to_vec())
        .unwrap()
        .replace("#123456", "#0044ee");
    for prefix in ["dark/s3.svg", "s3-dark-64.svg", "s3_Dark_64.svg"] {
        let zip = make_zip(&[
            (prefix, blue.as_bytes()),
            ("s3_Light_16.svg", blue.as_bytes()),
            ("s3_Light_64.svg", SIMPLE_SVG),
        ]);
        let mut set = Library::from_zip("aws", &zip, |_, _| true).unwrap();
        for (dark, color) in [(false, "#123456"), (true, "#0044ee")] {
            assert!(
                set.lookup_variant(PRODUCTS[0].style, dark)
                    .unwrap()
                    .to_string(&Default::default())
                    .contains(color)
            );
        }
    }
    let mut xml = br#"<?xml-stylesheet href="https://example.invalid/style.css"?>"#.to_vec();
    xml.extend_from_slice(SIMPLE_SVG);
    assert!(read_svg(&xml).is_err());
    for p in PRODUCTS {
        assert_eq!(
            rosoom_core::cloud::display_name(p.style).as_deref(),
            Some(p.name)
        );
    }
}

#[test]
fn hundred_distinct_large_images_reopen_without_library() {
    use rosoom_core::cloud::Artwork;
    let mut session = DiagramSession::new_blank(1200., 1200.).unwrap();
    let archive = make_zip(&[("s3.svg", SIMPLE_SVG)]);
    let set = Library::from_zip("aws", &archive, |_, _| true).unwrap();
    let mut icon = set.registry.icons().next().unwrap().clone();
    for i in 0..100 {
        let data = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><!--{}--><rect width="16" height="16" fill="#4020{i:02x}"/></svg>"##,
            "a".repeat(35 * 1024)
        );
        icon.light = Artwork::Bytes(data.into_bytes().into());
        session
            .drop_icon(
                0,
                0,
                &icon,
                (i % 10) as f32 * 110.,
                (i / 10) as f32 * 110.,
                true,
            )
            .unwrap();
    }
    let xml = write_drawio(&session).unwrap();
    let reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(reopened.pages()[0].nodes.len(), 100);
    for (i, node) in reopened.pages()[0].nodes.iter().enumerate() {
        assert_eq!(node.rtl, Some(false));
        assert!(
            node.art
                .as_ref()
                .unwrap()
                .to_string(&Default::default())
                .contains(&format!("#4020{i:02x}"))
        );
    }
}

#[test]
fn damaged_picture_does_not_hide_an_installed_product() {
    let mut session = DiagramSession::new_blank(640., 320.).unwrap();
    let zip = make_zip(&[("s3.svg", SIMPLE_SVG)]);
    let mut library = Library::from_zip("aws", &zip, |_, _| true).unwrap();
    session
        .drop_product(0, 0, &PRODUCTS[0], 24., 40., false)
        .unwrap();
    session.apply_icons(&mut library, false);
    let official = &rosoom_core::cloud::RESOURCES[0];
    session.drop_icon(0, 0, official, 480., 40., false).unwrap();
    let damaged = r#"<mxCell id="broken" vertex="1" parent="1" style="shape=image;image=data:image/png,BROKEN!;"><mxGeometry x="250" y="40" width="180" height="90" as="geometry"/></mxCell>"#;
    let xml = write_drawio(&session)
        .unwrap()
        .replace("</root>", &format!("{damaged}</root>"));
    let mut reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(reopened.pages()[0].nodes.len(), 3);
    let id = reopened.pages()[0].nodes[0].id;
    reopened.move_node(0, id, 8., 0.).unwrap();
    let output = write_drawio(&reopened).unwrap();
    assert!(output.contains(damaged));
    assert!(output.contains("rosoomKube="));
    assert!(output.contains(&*official.en));
    let svg = write_svg(&reopened, 0).unwrap();
    assert!(svg.contains("#123456") && svg.contains("Damaged image"));
    let doc = rosoom_core::parse(output.as_bytes()).unwrap();
    assert!(
        doc.pages[0]
            .items
            .iter()
            .any(|i| matches!(i,Item::Text(t) if t.text.contains("Damaged image")))
    );
}

#[test]
fn fitted_art_keeps_its_position_inside_a_moved_frame() {
    let mut s = DiagramSession::new_blank(640., 320.).unwrap();
    let zip = make_zip(&[("s3.svg", SIMPLE_SVG)]);
    s.drop_product(0, 0, &PRODUCTS[0], 110., 95., false)
        .unwrap();
    s.apply_icons(
        &mut Library::from_zip("aws", &zip, |_, _| true).unwrap(),
        false,
    );
    let frame = s
        .add_frame(0, rosoom_core::Box2::new(40., 25., 360., 230.), "Network")
        .unwrap();
    s.move_node(0, frame, 15., 12.).unwrap();
    let bounds = s.pages()[0]
        .nodes
        .iter()
        .find(|n| n.art.is_some())
        .unwrap()
        .bounds;
    let xml = write_drawio(&s).unwrap();
    let again = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let logo = again.pages()[0]
        .nodes
        .iter()
        .find(|n| n.art.is_some())
        .unwrap();
    assert!(logo.group_id.is_some());
    assert_eq!(logo.bounds, bounds);
}

fn edited_fallback() -> (String, Library) {
    let mut session = DiagramSession::new_blank(400., 240.).unwrap();
    session
        .drop_product(0, 0, &PRODUCTS[0], 70., 80., false)
        .unwrap();
    let xml = write_drawio(&session).unwrap();
    let zip = make_zip(&[("s3.svg", SIMPLE_SVG)]);
    (xml, Library::from_zip("aws", &zip, |_, _| true).unwrap())
}

#[test]
fn replacement_with_stale_fallback_marker_belongs_to_user() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let (xml, mut set) = edited_fallback();
    let data = STANDARD.encode(
        String::from_utf8(SIMPLE_SVG.to_vec())
            .unwrap()
            .replace("#123456", "#ed1435"),
    );
    let (_, tail) = xml.split_once("image=data:image/svg+xml,").unwrap();
    let changed = xml.replace(tail.split(';').next().unwrap(), &data);
    let mut session = DiagramSession::from_drawio(changed.as_bytes()).unwrap();
    session.apply_icons(&mut set, false);
    assert!(write_svg(&session, 0).unwrap().contains("#ed1435"));
    assert!(write_drawio(&session).unwrap().contains(&data));
}

#[test]
fn installed_art_does_not_inherit_placeholder_transforms() {
    let (xml, mut set) = edited_fallback();
    let flipped = xml.replace(
        "rosoomFallback=1;",
        "rosoomFallback=1;flipH=1;flipV=1;rotation=90;",
    );
    let mut session = DiagramSession::from_drawio(flipped.as_bytes()).unwrap();
    session.apply_icons(&mut set, false);
    let saved = write_drawio(&session).unwrap();
    assert!(
        !saved.contains("flipH=1") && !saved.contains("flipV=1") && !saved.contains("rotation=90")
    );
    let reopened = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    assert_eq!(reopened.pages()[0].nodes[0].rotation_deg, 0.);
    assert!(write_svg(&reopened, 0).unwrap().contains("#123456"));
}

#[test]
fn imported_rotation_is_only_suppressed_for_display() {
    let raw = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" vertex="1" parent="1" style="shape=mxgraph.aws4.s3;rotation=90;flipH=1;"><mxGeometry x="80" y="60" width="64" height="64" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let mut s = DiagramSession::from_drawio(raw.as_bytes()).unwrap();
    let (_, mut set) = edited_fallback();
    s.apply_icons(&mut set, false);
    let n = &s.pages()[0].nodes[0];
    assert!(n.is_official_logo());
    assert_eq!(n.rotation_deg, 0.);
    assert!(write_drawio(&s).unwrap().contains(raw));
    assert!(!write_svg(&s, 0).unwrap().contains("rotate("));
}
#[test]
fn azure_logo_keeps_orientation_while_other_nodes_rotate() {
    let mut s = DiagramSession::new_blank(500., 300.).unwrap();
    let product = PRODUCTS
        .iter()
        .find(|p| p.style.contains("azure.virtual_machines;"))
        .unwrap();
    let logo = s.drop_product(0, 0, product, 40., 40., true).unwrap();
    let sign = s.drop_symbol(0, "Database", 220., 40., false).unwrap();
    let zip = make_zip(&[("virtual_machines.svg", SIMPLE_SVG)]);
    s.apply_icons(
        &mut Library::from_zip("azure", &zip, |_, _| true).unwrap(),
        false,
    );
    for id in [logo, sign] {
        s.rotate_node(0, id, 90.).unwrap();
    }
    assert!(s.pages()[0].nodes[0].is_official_logo());
    assert_eq!(s.pages()[0].nodes[0].rotation_deg, 0.);
    assert_eq!(s.pages()[0].nodes[1].rotation_deg, 90.);
    assert_eq!(write_svg(&s, 0).unwrap().matches("rotate(").count(), 1);
    let saved = write_drawio(&s).unwrap();
    assert_eq!(saved.matches("rotation=90;").count(), 1);
}
#[test]
fn invalid_optional_hints_do_not_block_a_picture() {
    let (xml, _) = edited_fallback();
    for value in ["bad", "NaN", "inf", "-1", "1e30"] {
        let xml = xml.replace(
            "rosoomPadX=8;",
            &format!("rosoomPadX={value};rosoomStroke=bad;rosoomAutoCurve=bad;"),
        );
        assert!(xml.contains("rosoomStroke=bad"));
        rosoom_core::parse(xml.as_bytes()).unwrap();
        let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        assert_eq!(s.pages()[0].nodes[0].bounds.w, 64.);
        assert!(
            write_drawio(&s)
                .unwrap()
                .contains(&format!("rosoomPadX={value};"))
        );
    }
}
#[test]
fn a_replaced_kubernetes_picture_wins_over_its_old_marker() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let mut s = DiagramSession::new_blank(500., 300.).unwrap();
    s.drop_icon(0, 0, &rosoom_core::cloud::RESOURCES[0], 80., 60., false)
        .unwrap();
    let xml = write_drawio(&s).unwrap();
    let old = xml
        .split_once("image=data:image/svg+xml,")
        .unwrap()
        .1
        .split(';')
        .next()
        .unwrap();
    let xml = xml.replace(old, &STANDARD.encode(SIMPLE_SVG));
    assert!(xml.contains("rosoomKube=pod;"));
    let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert!(!s.pages()[0].nodes[0].is_official_logo());
    assert!(write_svg(&s, 0).unwrap().contains("#123456"));
}
#[test]
fn renamed_placeholder_includes_service_in_drawio() {
    let (xml, _) = edited_fallback();
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let id = s.pages()[0].nodes[0].id;
    s.set_node_label(0, id, "Archive", None).unwrap();
    let xml = write_drawio(&s).unwrap();
    assert!(xml.contains("Archive&#10;Amazon S3"));
    let again = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(again.pages()[0].nodes[0].label, "Archive");
    assert_eq!(
        write_svg(&again, 0).unwrap().matches("Amazon S3").count(),
        1
    );
}

#[test]
fn panel_embeds_installed_art_for_cloud_svg_roundtrips() -> anyhow::Result<()> {
    use rosoom_core::{
        Box2,
        panel::Row,
        picture::{Background, PictureOptions},
        write::write_svg_with_options,
    };
    let mark = br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><path fill="#ce3755" d="M0 0H40L20 40Z"/></svg>"##;
    let set = Library::from_zip("aws", &make_zip(&[("s3.svg", mark)]), |_, _| true)?;
    let icon = set.registry.icons().next().unwrap();
    for (caption, dir) in [("Files", "ltr"), ("ملفات", "rtl")] {
        let mut session = DiagramSession::new_blank(400., 240.)?;
        session.add_panel_node(
            0,
            &Row::Cloud(icon),
            Box2::new(100., 60., 64., 64.),
            caption,
        )?;
        let xml = write_drawio(&session)?;
        assert!(xml.contains("data:image/svg+xml"));
        let reopened = DiagramSession::from_drawio(xml.as_bytes())?;
        assert!(reopened.pages()[0].nodes[0].is_official_logo());
        for target in [Background::Light, Background::Dark] {
            let svg = write_svg_with_options(&reopened, 0, PictureOptions { target })?;
            assert!(svg.contains("#ce3755"), "{svg}");
            let doc = roxmltree::Document::parse(&svg)?;
            let label = doc
                .descendants()
                .find(|n| n.has_tag_name("text") && n.text() == Some(caption))
                .unwrap();
            assert_eq!(label.attribute("direction"), Some(dir));
        }
    }
    Ok(())
}

#[test]
fn logos_reject_active_elements_even_beside_valid_geometry() {
    for payload in [
        r#"<script>alert(1)</script>"#,
        r#"<set attributeName="href" to="https://example.invalid"/>"#,
        r#"<image href="https://example.invalid"/>"#,
        r#"<foreignObject/>"#,
    ] {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16"/>{payload}</svg>"#
        );
        assert!(read_svg(svg.as_bytes()).is_err());
    }
}
