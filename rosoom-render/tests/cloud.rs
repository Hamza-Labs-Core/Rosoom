// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    cloud::{RESOURCES, SIGNS, symbol},
    *,
};
use rosoom_render::{LocalText, render};
#[cfg(feature = "bundled-fonts")]
mod support;
fn backdrop(page: &mut Page, x: f32, w: f32, c: Color) -> anyhow::Result<()> {
    let mut bg = preset("rect", Box2::new(x, 0., w, page.height), &[])?.remove(0);
    bg.recolor(c);
    bg.stroke = None;
    page.items.insert(0, Item::Shape(bg));
    Ok(())
}
#[test]
fn symbol_sheet() -> anyhow::Result<()> {
    let mut page = Page::new("Signs", 1600., 960.);
    let mut art = SIGNS
        .iter()
        .map(|(n, _)| symbol(n, false))
        .collect::<anyhow::Result<Vec<_>>>()?;
    for icon in RESOURCES.iter() {
        art.push(icon.preview(false)?);
    }
    for (idx, color) in [
        [255; 4],
        [232, 237, 244, 255],
        [57, 58, 60, 255],
        [0, 0, 0, 255],
        [255, 204, 52, 255],
    ]
    .into_iter()
    .enumerate()
    {
        let x = idx as f32 * 320.;
        backdrop(&mut page, x, 320., color)?;
        for (i, tree) in art.iter().enumerate() {
            let size = tree.size();
            let scale = 40. / size.width().max(size.height());
            let dx = x + (i % 5) as f32 * 64. + 32. - size.width() * scale / 2.;
            let dy = (i / 5) as f32 * 64. + 32. - size.height() * scale / 2.;
            page.items.push(Item::Group {
                opacity: 1.,
                clip: None,
                transform: Transform::from_row(scale, 0., 0., scale, dx, dy),
                items: vec![Item::Svg(tree.clone())],
            });
        }
    }
    let pix = render(&page, 1600, 960, &LocalText)?;
    if let Ok(path) = std::env::var("ROSOOM_SHEET") {
        std::fs::write(path, pix.encode_png()?)?;
    }
    Ok(())
}
#[cfg(feature = "bundled-fonts")]
#[test]
fn regional_service() -> anyhow::Result<()> {
    for (lang, input) in [
        (
            "en",
            include_bytes!("../../docs/orders-en.drawio").as_slice(),
        ),
        (
            "ar",
            include_bytes!("../../docs/orders-ar.drawio").as_slice(),
        ),
    ] {
        use rosoom_core::edit::DiagramSession;
        for (provider, database, storage) in [
            (
                "region",
                "shape=mxgraph.rosoom.Database;",
                "shape=mxgraph.rosoom.Storage;",
            ),
            (
                "aws",
                "shape=mxgraph.aws4.resourceIcon;resIcon=mxgraph.aws4.rds;",
                "shape=mxgraph.aws4.resourceIcon;resIcon=mxgraph.aws4.s3;",
            ),
            (
                "azure",
                "shape=mxgraph.azure.sql_database;",
                "shape=image;image=img/lib/azure2/storage/10086-icon-service-Storage-Accounts.svg;",
            ),
        ] {
            let mut xml = std::str::from_utf8(input)?.to_owned();
            if provider != "region" {
                for (key, style) in [
                    ("rosoomSign=Database;", database),
                    ("rosoomSign=Storage;", storage),
                ] {
                    while let Some(marker) = xml.find(key) {
                        let start = xml[..marker].rfind("shape=image;").unwrap();
                        let end = marker + xml[marker..].find("verticalLabelPosition=").unwrap();
                        xml.replace_range(start..end, style);
                    }
                }
            }
            let mut s = DiagramSession::from_drawio(xml.as_bytes())?;
            let xml = write::write_drawio(&s)?;
            let saved = DiagramSession::from_drawio(xml.as_bytes())?;
            assert_eq!(xml, write::write_drawio(&saved)?);
            let page = &saved.pages()[0];
            assert_eq!(page.edges.len(), 12);
            for edge in &page.edges {
                assert!(edge.from_node.is_some() && edge.to_node.is_some());
                if !edge.stroke.dash.is_empty() {
                    let points = saved.resolve_edge_points(0, edge.id).unwrap();
                    assert!(
                        points
                            .windows(2)
                            .all(|w| w[0].0 == w[1].0 || w[0].1 == w[1].1)
                    );
                }
            }
            if provider != "region" {
                let service = if provider == "aws" {
                    "Amazon RDS"
                } else {
                    "Azure SQL Database"
                };
                assert!(write::write_svg(&saved, 0)?.contains(service));
                assert!(!xml.contains(service));
            }
            let e = &page.edges[0];
            let before = s.resolve_edge_points(0, e.id).unwrap();
            s.move_node(0, e.from_node.unwrap().0, 12., 0.)?;
            let after = s.resolve_edge_points(0, e.id).unwrap();
            assert_eq!(after[0].0, before[0].0 + 12.);
            assert_eq!(after.last(), before.last());
            for dark in [false, true] {
                use picture::{Background, PictureOptions};
                let target = if dark {
                    Background::Dark
                } else {
                    Background::Light
                };
                let svg = write::write_svg_with_options(&saved, 0, PictureOptions { target })?;
                let doc = roxmltree::Document::parse(&svg)?;
                let texts: Vec<_> = doc
                    .descendants()
                    .filter(|n| n.has_tag_name("text"))
                    .collect();
                assert!(texts.iter().any(|n| {
                    n.attribute("font-family")
                        .is_some_and(|f| f.starts_with("Alexandria,"))
                        && n.attribute("direction")
                            == Some(if lang == "ar" { "rtl" } else { "ltr" })
                }));
                assert!(texts.iter().all(|n| {
                    n.attribute(("http://www.w3.org/XML/1998/namespace", "space"))
                        == Some("preserve")
                }));
                if provider != "region" {
                    let name = if provider == "aws" {
                        "Amazon RDS"
                    } else {
                        "Azure SQL Database"
                    };
                    let service = texts
                        .iter()
                        .find(|n| n.text() == Some(name))
                        .expect("service caption");
                    assert_eq!(service.attribute("direction"), Some("ltr"));
                    assert_eq!(service.attribute("text-anchor"), Some("middle"));
                }
                let refs: Vec<_> = doc
                    .descendants()
                    .filter(|n| n.has_tag_name("use"))
                    .collect();
                assert!(!refs.is_empty());
                for instance in refs {
                    let id = instance
                        .attribute(("http://www.w3.org/1999/xlink", "href"))
                        .unwrap()
                        .strip_prefix('#')
                        .unwrap();
                    assert!(doc.descendants().any(|n| n.attribute("id") == Some(id)
                        && n.descendants().any(|p| p.has_tag_name("path"))));
                }
                let mut model = page.clone();
                if dark {
                    cloud::brighten_signs(&mut model);
                    assert!(model.nodes.iter().any(|n| n.stroke == cloud::DARK_SIGN_INK));
                    for n in &mut model.nodes {
                        n.text_color = [235, 242, 255, 255];
                    }
                    for e in &mut model.edges {
                        e.stroke.color = if e.stroke.dash.is_empty() {
                            [40, 207, 222, 255]
                        } else {
                            [180, 180, 255, 255]
                        };
                    }
                }
                let mut p = model.lower_with_frame_ink(dark.then_some(cloud::DARK_SIGN_INK))?;
                if dark {
                    backdrop(&mut p, 0., 1440., [27, 30, 36, 255])?;
                }
                let pix = render(&p, 2880, 1600, &LocalText)?;
                if let Ok(path) = std::env::var("ROSOOM_SHEET") {
                    let name = format!(
                        "{provider}-{lang}-{}.png",
                        if dark { "dark" } else { "light" }
                    );
                    let base = std::path::Path::new(&path).with_file_name(&name);
                    let view = page.picture_bounds();
                    let (w, h) = (view.w.ceil() as u32, view.h.ceil() as u32);
                    let raster = support::render_svg(&svg, w, h)?;
                    let picture =
                        rosoom_render::picture(page, PictureOptions { target }, w, h, &LocalText)?;
                    raster.save_png(base.with_extension("svg.png"))?;
                    picture.save_png(base.with_extension("picture.png"))?;
                    std::fs::write(
                        std::path::Path::new(&path)
                            .with_file_name(&name)
                            .with_extension("svg"),
                        &svg,
                    )?;
                    std::fs::write(
                        std::path::Path::new(&path).with_file_name(name),
                        pix.encode_png()?,
                    )?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(feature = "bundled-fonts")]
#[path = "../../rosoom-core/tests/support/labels.rs"]
mod labels;

#[cfg(feature = "bundled-fonts")]
#[test]
fn orders_labels_fit_and_clear_routes() {
    let mut issues = vec![];
    for bytes in [
        include_bytes!("../../docs/orders-en.drawio").as_slice(),
        include_bytes!("../../docs/orders-ar.drawio").as_slice(),
    ] {
        let doc = edit::DiagramSession::from_drawio(bytes).unwrap();
        issues.extend(labels::label_issues(&doc));
    }
    assert!(issues.is_empty(), "{}", issues.join("\n"));
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn narrow_frame_marks_overflow_without_changing_the_saved_title() {
    for title in [
        "Public subnet with a very long name",
        "شبكة فرعية عامة ذات اسم طويل",
    ] {
        let mut doc = edit::DiagramSession::new_blank(400., 250.).unwrap();
        doc.add_frame(0, Box2::new(20., 20., 140., 160.), title)
            .unwrap();
        let page = doc.pages()[0].lower().unwrap();
        let label = page
            .items
            .iter()
            .find_map(|i| if let Item::Text(t) = i { Some(t) } else { None })
            .unwrap();
        assert!(label.ellipsize && label.shaped_lines().unwrap()[0].truncated);
        assert!(!LocalText.layout(label).unwrap().is_empty());
        assert!(
            labels::label_issues(&doc)
                .iter()
                .any(|issue| issue.contains("missing words"))
        );
        assert!(write::write_svg(&doc, 0).unwrap().contains('…'));
        let xml = write::write_drawio(&doc).unwrap();
        let saved = edit::DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        assert_eq!(saved.pages()[0].nodes[0].label, title);
    }
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn offline_templates_at_double_size() -> anyhow::Result<()> {
    use cloud::Starter;
    let Some(path) = std::env::var_os("ROSOOM_SHEET") else {
        return Ok(());
    };
    for (name, kind) in [
        ("web", Starter::Web),
        ("hybrid", Starter::Hybrid),
        ("events", Starter::Events),
        ("pipeline", Starter::Pipeline),
    ] {
        for (ar, lang) in [(true, "ar"), (false, "en")] {
            let s = kind.create(ar)?;
            for (theme, color) in [("dark", [27, 30, 36, 255]), ("light", [255; 4])] {
                let mut model = s.pages()[0].clone();
                let dark = theme == "dark";
                if dark {
                    cloud::brighten_signs(&mut model);
                    for node in &mut model.nodes {
                        node.text_color = [235, 242, 255, 255];
                    }
                    for edge in &mut model.edges {
                        edge.stroke.color = if edge.stroke.dash.is_empty() {
                            [40, 207, 222, 255]
                        } else {
                            [180, 180, 255, 255]
                        };
                        edge.label_color = Some(edge.stroke.color);
                    }
                }
                let mut page = model.lower_with_frame_ink(dark.then_some(cloud::DARK_SIGN_INK))?;
                let width = page.width;
                backdrop(&mut page, 0., width, color)?;
                let pix = render(
                    &page,
                    (2. * width) as u32,
                    (2. * page.height) as u32,
                    &LocalText,
                )?;
                let file = format!("template-{name}-{lang}-{theme}.png");
                std::fs::write(
                    std::path::Path::new(&path).with_file_name(file),
                    pix.encode_png()?,
                )?;
            }
        }
    }
    Ok(())
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn starter_routes_clear_captions_and_do_not_share_segments() -> anyhow::Result<()> {
    let mut collisions = Vec::new();
    use cloud::Starter;
    for kind in [
        Starter::Web,
        Starter::Hybrid,
        Starter::Pipeline,
        Starter::Events,
    ] {
        for ar in [false, true] {
            let session = kind.create(ar)?;
            let model = &session.pages()[0];
            assert!(
                model
                    .edges
                    .iter()
                    .all(|e| e.rounded == Some(true) && !e.curved)
            );
            let page = model.lower()?;
            let mut segments = Vec::new();
            for (i, item) in page.items.iter().enumerate() {
                if let Item::Connector { points, .. } = item {
                    for pair in points.windows(2) {
                        let [a, b] = [pair[0], pair[1]];
                        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                        let length = dx.hypot(dy);
                        if length < 0.01 {
                            continue;
                        }
                        let along = |(x, y): (f32, f32)| ((x - a.0) * dx + (y - a.1) * dy) / length;
                        let distance =
                            |(x, y): (f32, f32)| ((x - a.0) * dy - (y - a.1) * dx).abs() / length;
                        for &(j, c, d) in &segments {
                            if i == j || distance(c) > 0.1 || distance(d) > 0.1 {
                                continue;
                            }
                            let (u, v) = (along(c), along(d));
                            assert!(
                                u.max(v).min(length) - u.min(v).max(0.) < 0.1,
                                "{} shared line {a:?} to {b:?} with {c:?} to {d:?}",
                                model.name
                            );
                        }
                        segments.push((i, a, b));
                    }
                }
            }
            collisions.extend(labels::label_issues(&session));
        }
    }
    assert!(collisions.is_empty(), "{}", collisions.join("\n"));
    Ok(())
}

// These templates use a single block arrow at the target of every route.
#[cfg(feature = "bundled-fonts")]
fn shaft_distance((x, y): (f32, f32), (a, b): (f32, f32), (c, d): (f32, f32)) -> f32 {
    let (dx, dy) = (c - a, d - b);
    let squared = dx * dx + dy * dy;
    if squared == 0. {
        return (x - a).hypot(y - b);
    }
    let t = (((x - a) * dx + (y - b) * dy) / squared).clamp(0., 1.);
    (x - a - t * dx).hypot(y - b - t * dy)
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn arrow_clearance_includes_diagonal_shafts_and_their_endpoints() {
    let a = (10., 10.);
    let b = (30., 30.);
    assert_eq!(shaft_distance(a, a, b), 0.);
    assert!(shaft_distance((15., 25.), a, b) < 8.);
    assert_eq!(shaft_distance((38., 30.), a, b), 8.);
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn starter_arrows_clear_other_routes() -> anyhow::Result<()> {
    use cloud::Starter;
    for kind in [
        Starter::Web,
        Starter::Events,
        Starter::Hybrid,
        Starter::Pipeline,
    ] {
        for ar in [false, true] {
            let session = kind.create(ar)?;
            let model = &session.pages()[0];
            let page = model.lower()?;
            let routes: Vec<_> = page
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Connector { points, .. } => Some(points),
                    _ => None,
                })
                .collect();
            assert_eq!(routes.len(), model.edges.len());
            for (i, route) in routes.iter().enumerate() {
                for pair in route.windows(2) {
                    let [a, b] = [pair[0], pair[1]];
                    assert!(
                        a.0 == b.0 || a.1 == b.1,
                        "{} diagonal {a:?} to {b:?}",
                        model.name
                    );
                    for (j, other) in routes.iter().enumerate() {
                        if i == j {
                            continue;
                        }
                        let tip = *other.last().unwrap();
                        assert!(
                            shaft_distance(tip, a, b) >= 8.,
                            "{} head {tip:?} near {a:?} to {b:?}",
                            model.name
                        );
                    }
                }
            }
        }
    }
    Ok(())
}
