// SPDX-License-Identifier: MPL-2.0
use rosoom_core::*;
use rosoom_render::*;

// ECMA guide coordinates for a 200 by 100 frame with independent adjustments.
fn drawing(name: &str) -> Page {
    let xml = format!(
        "<sp><spPr><xfrm><off x='0' y='0'/><ext cx='1905000' cy='952500'/></xfrm><prstGeom prst='{name}'><avLst><gd name='adj1' fmla='val 25000'/><gd name='adj2' fmla='val 40000'/><gd name='adj3' fmla='val 75000'/></avLst></prstGeom></spPr></sp>"
    );
    let page = parse(xml.as_bytes()).unwrap().pages.remove(0);
    let pix = render(&page, 320, 180, &LocalText).unwrap();
    assert!(pix.pixels().iter().any(|p| p.red() < 200), "{name}");
    page
}
fn pts(p: &Page, i: usize) -> Vec<(f32, f32)> {
    let Item::Shape(s) = &p.items[i] else {
        panic!()
    };
    s.path.points().iter().map(|p| (p.x, p.y)).collect()
}
#[test]
fn orthogonal() {
    for (n, expected) in [
        (2, vec![(0., 0.), (200., 0.), (200., 100.)]),
        (3, vec![(0., 0.), (50., 0.), (50., 100.), (200., 100.)]),
        (
            4,
            vec![(0., 0.), (50., 0.), (50., 40.), (200., 40.), (200., 100.)],
        ),
        (
            5,
            vec![
                (0., 0.),
                (50., 0.),
                (50., 40.),
                (150., 40.),
                (150., 100.),
                (200., 100.),
            ],
        ),
    ] {
        assert_eq!(pts(&drawing(&format!("bentConnector{n}")), 0), expected)
    }
}
#[test]
fn cubic_controls() {
    for n in 2..=5 {
        let p = pts(&drawing(&format!("curvedConnector{n}")), 0);
        assert_eq!(p.len(), 1 + 3 * (n - 1));
        assert_eq!(p[0], (0., 0.));
        assert_eq!(p.last(), Some(&(200., 100.)));
        if n >= 3 {
            assert_eq!(p[1], (25., 0.));
            assert_eq!(p[3].0, 50.)
        }
        if n >= 4 {
            assert_eq!(p[3].1, 20.)
        }
        if n == 5 {
            assert_eq!(p[9], (150., 70.))
        }
    }
}
#[test]
fn double_arrows() {
    let h = pts(&drawing("leftRightArrow"), 0);
    assert!(h.contains(&(40., 37.5)));
    assert!(h.contains(&(160., 62.5)));
    let v = pts(&drawing("upDownArrow"), 0);
    assert!(v.contains(&(75., 40.)));
    assert!(v.contains(&(125., 60.)));
}
#[test]
fn chart_sites() {
    for (name, layers, x, y) in [
        ("AlternateProcess", 1, 0., 100. / 6.),
        ("PredefinedProcess", 3, 25., 0.),
        ("InternalStorage", 3, 25., 0.),
        ("Preparation", 1, 0., 50.),
        ("MagneticTape", 1, 100., 100.),
        ("MagneticDisk", 3, 200., 100. / 6.),
        ("MagneticDrum", 3, 200. * 5. / 6., 100.),
        ("Display", 1, 0., 50.),
    ] {
        let p = drawing(&format!("flowChart{name}"));
        assert_eq!(p.items.len(), layers, "{name}");
        let pt = pts(&p, usize::from(layers == 3))[0];
        assert!(
            (pt.0 - x).abs() < 0.01 && (pt.1 - y).abs() < 0.01,
            "{name} {pt:?}"
        );
    }
}
#[test]
fn relationship() {
    let p=parse_drawingml(b"<sp><hlinkClick id='rId7'/><prstGeom prst='rect'/></sp>",b"<Relationships><Relationship Id='rId7' TargetMode='External' Target='https://example.test'/></Relationships>").unwrap();
    assert_eq!(p.pages[0].hit(30., 30.), Some("https://example.test"));
    render(&p.pages[0], 320, 180, &LocalText).unwrap();
}
#[test]
fn cancellation() {
    let p = drawing("cube");
    assert!(
        viewport_cancellable(&p, 320, 180, Transform::identity(), &LocalText, &|| true).is_err()
    );
}

#[test]
fn edge_relative_label_and_offset() {
    let doc=parse(br#"<mxGraphModel><root><mxCell id="e" edge="1" value="edge"><mxGeometry><mxPoint x="100" y="100" as="sourcePoint"/><mxPoint x="300" y="100" as="targetPoint"/></mxGeometry></mxCell><mxCell parent="e" vertex="1" value="child" style="edgeLabel;align=center;verticalAlign=middle"><mxGeometry x="-0.5" y="10" relative="1"><mxPoint as="offset" x="5" y="4"/></mxGeometry></mxCell></root></mxGraphModel>"#).unwrap();
    let p = &doc.pages[0];
    let positions: Vec<_> = p
        .items
        .iter()
        .filter_map(|i| {
            if let Item::Text(t) = i {
                Some(t.bounds.center())
            } else {
                None
            }
        })
        .collect();
    assert_eq!(positions.len(), 2);
    for ((x, y), (a, b)) in positions.into_iter().zip([(200., 100.), (155., 94.)]) {
        assert!((x - a).abs() < 0.01 && (y - b).abs() < 0.01)
    }
    render(p, 320, 240, &LocalText).unwrap();
}
#[test]
fn cylinder_layers() {
    let p=parse(b"<mxGraphModel><mxCell vertex='1' style='cylinder;fillColor=#fff;strokeColor=#f00'><mxGeometry width='100' height='100'/></mxCell></mxGraphModel>").unwrap().pages.remove(0);
    // draw.io draws the front of the lid over a single closed body.
    let canonical = shapes::geometry("cylinder3", Box2::new(0., 0., 100., 100.))
        .unwrap()
        .layers;
    assert_eq!(canonical.len(), 2);
    assert!(canonical[0].fill.is_some() && canonical[1].fill.is_none());
    assert_eq!(canonical.len(), p.items.len());
    for (layer, item) in canonical.iter().zip(&p.items) {
        let Item::Shape(s) = item else { panic!() };
        assert_eq!(s.fill.is_some(), layer.fill.is_some());
        assert_eq!(s.stroke.is_some(), layer.stroke.is_some());
    }
    render(&p, 200, 200, &LocalText).unwrap();
}
#[cfg(feature = "bundled-fonts")]
#[test]
fn text_clip() {
    let p=parse(b"<mxGraphModel pageWidth='100' pageHeight='100'><mxCell vertex='1' style='text;align=left;verticalAlign=middle;fontSize=40;overflow=hidden' value='MMMMMMMM'><mxGeometry x='20' y='20' width='9' height='50'/></mxCell></mxGraphModel>").unwrap().pages.remove(0);
    let pix = render(&p, 100, 100, &LocalText).unwrap();
    for (index, c) in pix.pixels().iter().enumerate() {
        if c.red() != 255 {
            assert!((20..29).contains(&(index % 100)));
            assert!((20..70).contains(&(index / 100)));
        }
    }
}
#[test]
fn rotated_line_with_label() {
    let p=parse(b"<cxnSp><spPr><xfrm rot='5400000'><off x='1000125' y='952500'/><ext cx='952500' cy='0'/></xfrm><prstGeom prst='line'/></spPr><txBody><p><t>label</t></p></txBody></cxnSp>").unwrap().pages.remove(0);
    let Item::Connector { points, .. } = &p.items[0] else {
        panic!()
    };
    assert!((points[0].0 - points[1].0).abs() < 0.01);
    assert!(matches!(&p.items[1],Item::Group{items,..} if matches!(items[0],Item::Text(_))));
    render(&p, 320, 180, &LocalText).unwrap();
}
