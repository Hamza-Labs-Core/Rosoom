// SPDX-License-Identifier: MPL-2.0
//! Visio drawings, compared with the numbers that are written in them.
use rosoom_core::*;

#[path = "support/vsdx.rs"]
mod vsdx;
use vsdx::{BOX, Drawing, cells, outline, relations, shape, zip};

type P = (f64, f64);
type Pose = &'static [(&'static str, &'static str)];
/// How a triangle is placed, and where its corners are then.
type Placed = (Pose, [P; 3]);

/// A page of 10 by 10 inches.
fn page(shapes: &str) -> Drawing {
    page_with("", shapes)
}
fn page_with(sheet: &str, shapes: &str) -> Drawing {
    let size = cells(&[("PageWidth", "10"), ("PageHeight", "10")]);
    Drawing::default().page("ID='0' Name='Plan'", &(size + sheet), shapes)
}
fn open(drawing: &Drawing) -> Document {
    parse(&drawing.write()).unwrap()
}
fn items(drawing: &Drawing) -> Vec<Item> {
    let doc = open(drawing);
    assert_eq!(doc.unshown, [], "something is left out");
    doc.pages[0].items.clone()
}
/// Back from the page to inches from its bottom left corner.
fn inches((x, y): (f32, f32)) -> P {
    (f64::from(x) / 96., 10. - f64::from(y) / 96.)
}
fn near(a: P, b: P) -> bool {
    (a.0 - b.0).hypot(a.1 - b.1) < 0.002
}
fn path(item: &Item) -> &Shape {
    match item {
        Item::Shape(shape) => shape,
        other => panic!("no shape: {other:?}"),
    }
}
fn words(items: &[Item]) -> Vec<&TextBox> {
    items
        .iter()
        .flat_map(|item| match item {
            Item::Text(text) => vec![text],
            Item::Group { items, .. } => words(items),
            _ => vec![],
        })
        .collect()
}
fn corners(item: &Item) -> Vec<P> {
    let points = path(item).path.points();
    points.iter().map(|p| inches((p.x, p.y))).collect()
}
/// Where a shape is: left, bottom, right, top.
fn sides(item: &Item) -> [f64; 4] {
    let b = path(item).path.bounds();
    let (left, bottom) = inches((b.left(), b.bottom()));
    let (right, top) = inches((b.right(), b.top()));
    [left, bottom, right, top]
}
fn assert_sides(item: &Item, wanted: [f64; 4]) {
    let sides = sides(item);
    let good = sides.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 0.002);
    assert!(good, "{sides:?} instead of {wanted:?}");
}
/// Points all along what is drawn.
fn along(item: &Item) -> Vec<P> {
    use usvg::tiny_skia_path::PathSegment::*;
    let shape = match item {
        Item::Connector { points, .. } => return points.iter().map(|p| inches(*p)).collect(),
        item => path(item),
    };
    let mut out: Vec<P> = vec![];
    let point = |p: usvg::tiny_skia_path::Point| inches((p.x, p.y));
    for segment in shape.path.segments() {
        let from = out.last().copied().unwrap_or_default();
        let (a, b, c) = match segment {
            MoveTo(p) => {
                out.push(point(p));
                continue;
            }
            LineTo(p) => (from, point(p), point(p)),
            CubicTo(a, b, c) => (point(a), point(b), point(c)),
            QuadTo(..) => panic!("not made here"),
            Close => continue,
        };
        out.extend((1..=20).map(|i| {
            let t = f64::from(i) / 20.;
            let mix = |p: f64, a: f64, b: f64, c: f64| {
                let s = 1. - t;
                p * s * s * s + 3. * a * s * s * t + 3. * b * s * t * t + c * t * t * t
            };
            (mix(from.0, a.0, b.0, c.0), mix(from.1, a.1, b.1, c.1))
        }));
    }
    out
}

/// One shape of 2 by 1 inches whose bottom left corner is at (4, 4.5), with
/// these rows. The points are inches from that corner.
fn drawn(rows: &[(&str, &[&str])]) -> Vec<P> {
    let shape = shape(
        "ID='1' Type='Shape'",
        (5., 5.),
        (2., 1.),
        &outline(0, &[], rows),
    );
    let items = items(&page(&shape));
    assert_eq!(items.len(), 1, "{items:?}");
    let points = along(&items[0]);
    points.iter().map(|p| (p.0 - 4., p.1 - 4.5)).collect()
}
fn assert_on(points: &[P], what: &str, distance: impl Fn(P) -> f64) {
    assert!(points.len() > 8, "{what}: {points:?}");
    for p in points {
        assert!(distance(*p).abs() < 0.003, "{what}: {p:?} is not on it");
    }
}
fn assert_passes(points: &[P], what: &str, through: P) {
    let nearest = points
        .iter()
        .map(|p| (p.0 - through.0).hypot(p.1 - through.1))
        .fold(f64::MAX, f64::min);
    assert!(nearest < 0.06, "{what} is {nearest} away from {through:?}");
}

#[test]
fn round_rows_follow_their_circle_or_ellipse() {
    let circle =
        |middle: P, radius: f64| move |p: P| (p.0 - middle.0).hypot(p.1 - middle.1) - radius;
    let ellipse = |p: P| (p.0 - 1.).hypot((p.1 - 0.5) * 2.) - 1.;
    let from: (&str, &[&str]) = ("MoveTo", &["0", "0"]);

    // A positive bow is on the right of the way, so it is below here.
    let down = drawn(&[from, ("ArcTo", &["2", "0", "1"])]);
    assert_on(&down, "ArcTo", circle((1., 0.), 1.));
    assert_passes(&down, "ArcTo", (1., -1.));
    let up = drawn(&[from, ("ArcTo", &["2", "0", "-1"])]);
    assert_passes(&up, "ArcTo, other way", (1., 1.));
    // More than half of a circle.
    let most = drawn(&[from, ("ArcTo", &["1", "0", "-2"])]);
    assert_on(&most, "large ArcTo", circle((0.5, 0.9375), 1.0625));
    assert_passes(&most, "large ArcTo", (0.5, 2.));

    let half = drawn(&[from, ("EllipticalArcTo", &["2", "0", "1", "1", "0", "1"])]);
    assert_on(&half, "EllipticalArcTo", circle((1., 0.), 1.));
    let left: (&str, &[&str]) = ("MoveTo", &["0", "0.5"]);
    let quarter = std::f64::consts::FRAC_PI_2.to_string();
    for (angle, ratio) in [("0", "2"), (quarter.as_str(), "0.5")] {
        let values = ["2", "0.5", "1", "1", angle, ratio];
        let half = drawn(&[left, ("EllipticalArcTo", &values)]);
        assert_on(&half, "pressed EllipticalArcTo", ellipse);
        assert_passes(&half, "pressed EllipticalArcTo", (1., 1.));
    }
    let half = drawn(&[
        ("RelMoveTo", &["0", "0.5"]),
        ("RelEllipticalArcTo", &["1", "0.5", "0.5", "1", "0", "2"]),
    ]);
    assert_on(&half, "RelEllipticalArcTo", ellipse);
    let whole = drawn(&[("Ellipse", &["1", "0.5", "2", "0.5", "1", "1"])]);
    assert_on(&whole, "Ellipse", ellipse);
    for side in [(0., 0.5), (2., 0.5), (1., 0.), (1., 1.)] {
        assert_passes(&whole, "Ellipse", side);
    }

    // A quarter of a circle is a rational curve. Its middle point is given in
    // inches, and then as a part of the width and height.
    for (kind, x) in [("1", "1"), ("0", "0.5")] {
        let curve = format!("NURBS(1, 2, {kind}, {kind}, {x}, 1, 0, 0.7071067811865476)");
        let values = ["0", "1", "0", "1", "0", "1", curve.as_str()];
        let quarter = drawn(&[("MoveTo", &["1", "0"]), ("NURBSTo", &values)]);
        assert_on(&quarter, "NURBSTo", circle((0., 0.), 1.));
        assert!(near(*quarter.last().unwrap(), (0., 1.)));
    }
}

#[test]
fn other_rows_go_where_their_numbers_say() {
    let from: (&str, &[&str]) = ("RelMoveTo", &["0", "0"]);
    let cubic = drawn(&[from, ("RelCubBezTo", &["1", "0", "0", "1", "1", "1"])]);
    assert_passes(&cubic, "RelCubBezTo", (1., 0.75));
    let quad = drawn(&[from, ("RelQuadBezTo", &["1", "0", "0.5", "1"])]);
    assert_passes(&quad, "RelQuadBezTo", (1., 0.5));
    // The same curve as the first one, as a spline.
    let spline = drawn(&[
        ("MoveTo", &["0", "0"]),
        ("SplineStart", &["0", "1", "0", "0", "1", "3"]),
        ("SplineKnot", &["2", "1", "0"]),
        ("SplineKnot", &["2", "0", "0"]),
    ]);
    assert_passes(&spline, "SplineStart", (1., 0.75));
    assert!(near(*spline.last().unwrap(), (2., 0.)));
    for p in &spline {
        // x = 6 t² (1 - t) + 2 t³ and y = 3 t (1 - t)
        let t = (0..=2000)
            .map(|i| f64::from(i) / 2000.)
            .min_by(|a, b| {
                let off = |t: f64| (6. * t * t * (1. - t) + 2. * t * t * t - p.0).abs();
                off(*a).total_cmp(&off(*b))
            })
            .unwrap();
        assert!((3. * t * (1. - t) - p.1).abs() < 0.03, "{p:?}");
    }

    for (kind, wide) in [("0", "1"), ("1", "2")] {
        let line = format!("POLYLINE({kind}, {kind}, {wide}, 0, {wide}, 1)");
        let values = ["0", "1", line.as_str()];
        let points = drawn(&[("MoveTo", &["0", "0"]), ("PolylineTo", &values)]);
        for corner in [(2., 0.), (2., 1.), (0., 1.)] {
            assert!(points.iter().any(|p| near(*p, corner)), "{corner:?}");
        }
    }

    // A line without end crosses the page at the height of the shape.
    let line = drawn(&[("InfiniteLine", &["0", "0", "1", "0"])]);
    let (first, last) = (line[0], line[1]);
    assert!(first.0 < -4. && last.0 > 6. && first.1.abs() + last.1.abs() < 0.002);
}

#[test]
fn shapes_are_turned_and_mirrored_as_the_file_says() {
    let triangle = outline(
        0,
        &[],
        &[
            ("MoveTo", &["0", "0"]),
            ("LineTo", &["2", "0"]),
            ("LineTo", &["0", "1"]),
            ("LineTo", &["0", "0"]),
        ],
    );
    const TURN: (&str, &str) = ("Angle", "1.5707963267948966");
    const ACROSS: (&str, &str) = ("FlipX", "1");
    const DOWN: (&str, &str) = ("FlipY", "1");
    let alone: [Placed; 5] = [
        (&[], [(4., 4.5), (6., 4.5), (4., 5.5)]),
        (&[TURN], [(5.5, 4.), (5.5, 6.), (4.5, 4.)]),
        (&[ACROSS], [(6., 4.5), (4., 4.5), (6., 5.5)]),
        (&[DOWN], [(4., 5.5), (6., 5.5), (4., 4.5)]),
        (&[ACROSS, TURN], [(5.5, 6.), (5.5, 4.), (4.5, 6.)]),
    ];
    let check = |xml: &str, wanted: [P; 3], what: &dyn std::fmt::Debug| {
        let items = items(&page(xml));
        let points = corners(&items[0]);
        for (point, wanted) in points.iter().zip(wanted) {
            assert!(near(*point, wanted), "{what:?}: {points:?}");
        }
    };
    for (pose, wanted) in alone {
        let inner = cells(pose) + &triangle;
        let xml = shape("ID='1' Type='Shape'", (5., 5.), (2., 1.), &inner);
        check(&xml, wanted, &pose);
    }
    // In a group of 4 by 2 inches, which is turned or mirrored itself.
    let grouped: [Placed; 3] = [
        (&[], [(5., 4.5), (7., 4.5), (5., 5.5)]),
        (&[TURN], [(5.5, 5.), (5.5, 7.), (4.5, 5.)]),
        (&[ACROSS], [(5., 4.5), (3., 4.5), (5., 5.5)]),
    ];
    for (pose, wanted) in grouped {
        let child = shape("ID='2' Type='Shape'", (3., 1.), (2., 1.), &triangle);
        let inner = format!("{}<Shapes>{child}</Shapes>", cells(pose));
        let group = shape("ID='1' Type='Group'", (5., 5.), (4., 2.), &inner);
        check(&group, wanted, &pose);
        // The same again, one group further out that changes nothing.
        let inner = format!("<Shapes>{group}</Shapes>");
        let outer = shape("ID='3' Type='Group'", (5., 5.), (10., 10.), &inner);
        check(&outer, wanted, &pose);
    }
}

#[test]
fn a_shape_takes_from_its_master_what_it_does_not_say() {
    let rows: [(&str, &[&str]); 5] = [
        ("MoveTo", &["0|Width*0", "0|Height*0"]),
        ("LineTo", &["2|Width*1", "0|Height*0"]),
        ("LineTo", &["2|Width*1", "1|Height*1"]),
        ("LineTo", &["0|Width*0", "1|Height*1"]),
        ("LineTo", &["0|Width*0", "0|Height*0"]),
    ];
    let look = cells(&[("FillForegnd", "#CFFAFE")]);
    let master = shape(
        "ID='5' Type='Shape'",
        (1., 0.5),
        (2., 1.),
        &format!("{look}{}<Text>Master</Text>", outline(0, &[], &rows)),
    );
    let place = |more: &str| {
        let pin = cells(&[("PinX", "5"), ("PinY", "5")]);
        let xml = format!("<Shape ID='1' Type='Shape' Master='7'>{pin}{more}</Shape>");
        items(&page(&xml).master(7, &master))
    };
    let same = place("");
    assert_sides(&same[0], [4., 4.5, 6., 5.5]);
    assert_eq!(
        path(&same[0]).fill,
        Some(Fill::Solid([0xCF, 0xFA, 0xFE, 255]))
    );
    assert_eq!(words(&same)[0].text, "Master");

    // Only the size is another one, as other programs write it.
    let large = place(&cells(&[("Width", "4"), ("Height", "2")]));
    assert_sides(&large[0], [3., 4., 7., 6.]);

    // One value of one row, and another row that is gone.
    let moved = "<Section N='Geometry' IX='0'><Row T='LineTo' IX='3'><Cell N='Y' V='1.5'/></Row><Row IX='4' T='LineTo' Del='1'/></Section>";
    let points = corners(&place(moved)[0]);
    assert_eq!(points.len(), 4);
    assert!(
        near(points[2], (6., 6.)) && near(points[3], (4., 4.5)),
        "{points:?}"
    );

    let bare = place("<Section N='Geometry' IX='0' Del='1'/>");
    assert!(matches!(&bare[..], [Item::Text(text)] if text.text == "Master"));
    assert_eq!(words(&place("<Text>Own</Text>"))[0].text, "Own");
    assert!(words(&place("<Text/>")).is_empty());
}

#[test]
fn a_group_takes_the_shapes_of_its_master() {
    let side = |id: u32, part: &str| {
        let place = cells(&[
            ("PinX", &format!("1|Sheet.1!Width*{part}")),
            ("PinY", "1|Sheet.1!Height*0.5"),
            ("Width", "1"),
            ("Height", "1"),
            ("LocPinX", "0.5|Width*0.5"),
            ("LocPinY", "0.5|Height*0.5"),
        ]);
        let outline = outline(0, &[], BOX);
        format!("<Shape ID='{id}' Type='Shape'>{place}{outline}</Shape>")
    };
    let inside = format!("<Shapes>{}{}</Shapes>", side(2, "0.25"), side(3, "0.75"));
    let master = shape("ID='1' Type='Group'", (2., 1.), (4., 2.), &inside);
    let place = |width: &str, more: &str| {
        let own = cells(&[("PinX", "5"), ("PinY", "5"), ("Width", width)]);
        let xml = format!("<Shape ID='9' Type='Group' Master='4'>{own}{more}</Shape>");
        items(&page(&xml).master(4, &master))
    };
    let all = place("4", "");
    assert_eq!(all.len(), 2);
    assert_sides(&all[0], [3.5, 4.5, 4.5, 5.5]);
    assert_sides(&all[1], [5.5, 4.5, 6.5, 5.5]);
    let wide = place("8", "");
    assert_sides(&wide[0], [2.5, 4.5, 3.5, 5.5]);
    assert_sides(&wide[1], [6.5, 4.5, 7.5, 5.5]);

    // One is moved, the other one deleted.
    let moved = "<Shapes><Shape ID='10' MasterShape='2'><Cell N='PinX' V='2'/></Shape><Shape ID='11' MasterShape='3' Del='1'/></Shapes>";
    let moved = place("4", moved);
    assert_eq!(moved.len(), 1);
    assert_sides(&moved[0], [4.5, 4.5, 5.5, 5.5]);
}

#[test]
fn outlines_that_overlap_leave_a_hole_and_open_ones_are_not_filled() {
    let hole: [(&str, &[&str]); 1] = [("Ellipse", &["1", "0.5", "1.5", "0.5", "1", "0.7"])];
    let open: [(&str, &[&str]); 3] = [
        ("MoveTo", &["0", "0"]),
        ("LineTo", &["2", "0"]),
        ("LineTo", &["2", "1"]),
    ];
    let put = |inner: String| {
        let xml = shape("ID='1' Type='Shape'", (5., 5.), (2., 1.), &inner);
        items(&page(&xml))
    };
    let ring = put(outline(0, &[], BOX) + &outline(1, &[], &hole));
    let [Item::Shape(ring)] = &ring[..] else {
        panic!("{ring:?}")
    };
    assert_eq!(ring.rule, FillRule::EvenOdd);
    assert!(ring.fill.is_some() && ring.stroke.is_some());

    let line = put(outline(0, &[], &open));
    assert!(matches!(&line[..], [Item::Shape(s)] if s.fill.is_none() && s.stroke.is_some()));
    let hidden = put(outline(0, &[], BOX) + &outline(1, &[("NoShow", "1")], &hole));
    assert_eq!(corners(&hidden[0]).len(), 5);
    let clear = put(cells(&[("FillPattern", "0"), ("LinePattern", "0")]) + &outline(0, &[], BOX));
    assert!(clear.is_empty());
}

#[test]
fn a_connector_runs_from_one_shape_to_the_other() {
    let part = |id: u32, x: f64| {
        let head = format!("ID='{id}' Type='Shape'");
        shape(&head, (x, 5.), (2., 1.), &outline(0, &[], BOX))
    };
    // From the right of the first one to the left of the second one.
    let ends = cells(&[
        ("BeginX", "3"),
        ("BeginY", "5"),
        ("EndX", "7"),
        ("EndY", "5"),
        ("LocPinX", "0"),
        ("LocPinY", "0"),
        ("Width", "4"),
        ("Height", "0"),
        ("PinX", "3"),
        ("PinY", "5"),
    ]);
    let way = outline(
        0,
        &[("NoFill", "1")],
        &[
            ("MoveTo", &["0", "0"]),
            ("LineTo", &["2", "0"]),
            ("LineTo", &["2", "1"]),
            ("LineTo", &["4", "0"]),
        ],
    );
    let line = |way: &str| format!("<Shape ID='3' Type='Shape' LineStyle='6'>{ends}{way}</Shape>");
    let connects = "</Shapes><Connects><Connect FromSheet='3' FromCell='BeginX' ToSheet='1' ToCell='PinX'/><Connect FromSheet='3' FromCell='EndX' ToSheet='2' ToCell='PinX'/></Connects><Shapes>";
    for (way, bends) in [(way.as_str(), 2), ("", 0)] {
        let mut drawing = page(&(part(1, 2.) + &part(2, 8.) + &line(way) + connects));
        // The arrow and the width come from a style that is based on another.
        drawing.styles = format!(
            "<StyleSheet ID='0'>{}</StyleSheet><StyleSheet ID='6' LineStyle='0'>{}</StyleSheet>",
            cells(&[("LineWeight", "0.03125"), ("EndArrow", "0")]),
            cells(&[("EndArrow", "4"), ("LineColor", "#475569")]),
        );
        let items = items(&drawing);
        let Item::Connector { points, stroke } = &items[2] else {
            panic!("{items:?}")
        };
        assert_eq!(points.len(), 2 + bends);
        let (first, last) = (inches(points[0]), inches(points[points.len() - 1]));
        assert!(near(first, (sides(&items[0])[2], 5.)), "{first:?}");
        assert!(near(last, (sides(&items[1])[0], 5.)), "{last:?}");
        assert!(stroke.end_arrow && !stroke.start_arrow);
        assert_eq!((stroke.width, stroke.color), (3., [0x47, 0x55, 0x69, 255]));
    }
}

fn photo() -> Vec<u8> {
    let picture =
        image::RgbaImage::from_fn(4, 2, |x, _| image::Rgba([x as u8 * 60, 120, 160, 255]));
    let mut out = std::io::Cursor::new(vec![]);
    picture.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}
fn picture(kind: &str, link: u32, more: &str) -> String {
    let data = format!("<ForeignData ForeignType='{kind}'><Rel r:id='rId{link}'/></ForeignData>");
    shape(
        "ID='1' Type='Foreign' Name='Logo'",
        (5., 5.),
        (2., 1.),
        &(more.to_owned() + &data),
    )
}

#[test]
fn pictures_are_shown_in_their_place() {
    let place = |more: &str| {
        let drawing = page(&picture("Bitmap", 1, more)).media("a.png", &photo());
        items(&drawing).remove(0)
    };
    let plain = place("");
    assert_sides(&plain, [4., 4.5, 6., 5.5]);
    let Some(Fill::Photo(photo)) = &path(&plain).fill else {
        panic!("{plain:?}")
    };
    assert_eq!(photo.size(), (4, 2));

    // Turned a quarter, its top left corner comes to the bottom left.
    let Item::Group {
        transform, items, ..
    } = place(&cells(&[("Angle", "1.5707963267948966")]))
    else {
        panic!("not turned")
    };
    let b = path(&items[0]).path.bounds();
    let mut corner = [usvg::tiny_skia_path::Point::from_xy(b.left(), b.top())];
    transform.map_points(&mut corner);
    let corner = inches((corner[0].x, corner[0].y));
    assert!(near(corner, (4.5, 4.)), "{corner:?}");

    // Twice as large as the shape, which shows its right half.
    let cut = place(&cells(&[
        ("ImgOffsetX", "-2"),
        ("ImgOffsetY", "0"),
        ("ImgWidth", "4"),
        ("ImgHeight", "1"),
    ]));
    let Item::Group {
        clip: Some(clip),
        items,
        ..
    } = &cut
    else {
        panic!("{cut:?}")
    };
    assert_sides(&items[0], [2., 4.5, 6., 5.5]);
    let window = clip.bounds();
    assert_eq!((window.left(), window.right()), (384., 576.));
}

#[test]
fn what_cannot_be_shown_is_named() {
    let named = |kind: &str| {
        let drawing = page(&picture(kind, 1, "")).media("a.emf", b"not a picture");
        let doc = open(&drawing);
        assert!(
            matches!(&doc.pages[0].items[..], [Item::Placeholder { bounds, .. }]
            if *bounds == Box2::new(384., 432., 192., 96.))
        );
        doc.unshown
    };
    let one = |part| Unshown {
        page: 0,
        part,
        name: "Logo".into(),
    };
    assert_eq!(named("Object"), [one(Part::Object)]);
    assert_eq!(named("EnhMetaFile"), [one(Part::Picture("EMF".into()))]);
    assert_eq!(named("Bitmap"), [one(Part::Picture("EMF".into()))]);
    assert_eq!(named("Ink"), [one(Part::Ink)]);
}

#[test]
fn text_stands_where_the_file_puts_it_and_can_be_read() {
    let text = |more: &[(&str, &str)], flags: &str| {
        let lines = cells(&[("HorzAlign", "2"), ("Flags", flags)]);
        let letters = cells(&[("Size", "0.25"), ("Style", "1")]);
        let inner = format!(
            "{}<Section N='Character'><Row IX='0'>{letters}</Row></Section><Section N='Paragraph'><Row IX='0'>{lines}</Row></Section><Text><cp IX='0'/><pp IX='0'/>طلب جديد\n</Text>",
            cells(more)
        );
        let xml = shape("ID='1' Type='Shape'", (5., 5.), (2., 1.), &inner);
        items(&page(&xml)).remove(0)
    };
    let inside = Box2::new(384., 432., 192., 96.);
    let Item::Text(plain) = text(&[], "1") else {
        panic!("not flat")
    };
    assert_eq!((plain.bounds, plain.text.as_str()), (inside, "طلب جديد"));
    assert_eq!((plain.rtl, plain.align), (Some(true), Align::Right));
    assert_eq!((plain.size, plain.bold), (24., true));
    assert!(matches!(text(&[], "0"), Item::Text(t) if t.rtl == Some(false)));
    // Mirrored from side to side, it is still written the right way.
    assert_eq!(text(&[("FlipX", "1")], "1"), Item::Text(plain));

    let below = [
        ("TxtPinX", "1"),
        ("TxtPinY", "-0.5"),
        ("TxtWidth", "3"),
        ("TxtHeight", "0.5"),
        ("TxtLocPinX", "1.5"),
        ("TxtLocPinY", "0.25"),
    ];
    let Item::Text(below) = text(&below, "1") else {
        panic!("not flat")
    };
    assert_eq!(below.bounds, Box2::new(336., 552., 288., 48.));

    // Turned counterclockwise it goes up, and mirrored from top to bottom it
    // is upside down, as in Visio.
    for (pose, way) in [
        (("Angle", "1.5707963267948966"), (0., -1.)),
        (("TxtAngle", "1.5707963267948966"), (0., -1.)),
        (("FlipY", "1"), (-1., 0.)),
    ] {
        let Item::Group { transform: t, .. } = text(&[pose], "1") else {
            panic!("not turned")
        };
        assert!((t.sx - way.0).abs() + (t.ky - way.1).abs() < 0.001, "{t:?}");
        assert!(t.sx * t.sy - t.kx * t.ky > 0., "mirrored: {t:?}");
    }
}

/// A box with these rows for its letters and its lines.
fn worded(letters: &[&[(&str, &str)]], lines: &[&[(&str, &str)]], text: &str) -> TextBox {
    let section = |name: &str, list: &[&[(&str, &str)]]| {
        let rows = list.iter().enumerate();
        let rows: String = rows
            .map(|(at, row)| format!("<Row IX='{at}'>{}</Row>", cells(row)))
            .collect();
        format!("<Section N='{name}'>{rows}</Section>")
    };
    let inner = section("Character", letters) + &section("Paragraph", lines);
    let xml = shape(
        "ID='1' Type='Shape'",
        (5., 5.),
        (4., 2.),
        &format!("{inner}<Text>{text}</Text>"),
    );
    match items(&page(&xml)).remove(0) {
        Item::Text(text) => text,
        other => panic!("{other:?}"),
    }
}

#[test]
fn words_of_one_text_keep_their_own_look() {
    let letters: &[&[_]] = &[
        &[("Size", "0.125"), ("Color", "#164E63"), ("Font", "Arial")],
        &[("Size", "0.25"), ("Color", "#0E7490"), ("Style", "5")],
        &[("Size", "0.125"), ("Color", "#164E63"), ("Style", "2")],
    ];
    let text = "<cp IX='0'/>Send <cp IX='1'/>today<cp IX='0'/> to <cp IX='2'/>Ali\n";
    let label = worded(letters, &[], text);
    assert_eq!(label.text, "Send today to Ali");
    assert_eq!((label.size, label.font.as_str()), (12., "Arial"));
    assert_eq!(label.color, [0x16, 0x4E, 0x63, 255]);
    assert!(!label.bold && !label.italic && !label.underline);
    assert_eq!(label.paragraphs, []);
    let looks: Vec<_> = label
        .runs
        .iter()
        .map(|r| {
            let style = (r.bold, r.italic, r.underline);
            (&label.text[r.range.clone()], style, r.size, r.color)
        })
        .collect();
    let plain = (false, false, false);
    assert_eq!(
        looks,
        [
            ("Send ", plain, None, None),
            (
                "today",
                (true, false, true),
                Some(24.),
                Some([0x0E, 0x74, 0x90, 255])
            ),
            (" to ", plain, None, None),
            ("Ali", (false, true, false), None, None),
        ]
    );
    // What all of the words have is said for the whole text, and rows that say
    // the same are one.
    let bold: &[(&str, &str)] = &[("Style", "1")];
    let label = worded(&[bold, bold], &[], "<cp IX='0'/>One<cp IX='1'/> and two");
    assert!(label.bold && label.runs.is_empty());
    let text = "<cp IX='0'/>One<cp IX='1'/> and two";
    let label = worded(&[bold, &[("Style", "3")]], &[], text);
    assert!(label.bold && !label.italic);
    assert!(!label.runs[0].italic && label.runs[1].italic);
}

#[test]
fn each_paragraph_stands_and_is_read_its_own_way() {
    let lines: &[&[_]] = &[
        &[("HorzAlign", "1"), ("Flags", "0")],
        &[("HorzAlign", "0"), ("Flags", "0")],
        &[("HorzAlign", "2"), ("Flags", "1")],
        &[("HorzAlign", "3"), ("Flags", "0")],
        &[("HorzAlign", "3"), ("Flags", "1")],
    ];
    let text = "<pp IX='0'/>Title\n<pp IX='1'/>First\nsecond\n<pp IX='2'/>ثالث\n<pp IX='3'/>fourth\n<pp IX='4'/>خامس\n";
    let label = worded(&[&[]], lines, text);
    assert_eq!((label.align, label.rtl), (Align::Center, Some(false)));
    let found: Vec<_> = label
        .paragraphs
        .iter()
        .map(|p| {
            let line = label.text[p.start..].lines().next().unwrap();
            (line, p.align, p.rtl)
        })
        .collect();
    assert_eq!(
        found,
        [
            ("Title", Align::Center, Some(false)),
            ("First", Align::Left, Some(false)),
            ("ثالث", Align::Right, Some(true)),
            // Spread over the whole width, a line begins where it is read from.
            ("fourth", Align::Left, Some(false)),
            ("خامس", Align::Right, Some(true)),
        ]
    );
    // The same for all of them is said once.
    let text = "<pp IX='1'/>First\n<pp IX='1'/>second";
    let label = worded(&[&[]], lines, text);
    assert_eq!((label.align, label.paragraphs.len()), (Align::Left, 0));
}

#[test]
fn arabic_words_have_a_font_and_a_size_of_their_own() {
    let row: &[(&str, &str)] = &[
        ("Font", "Arial"),
        ("Size", "0.125"),
        ("ComplexScriptFont", "Times New Roman"),
        ("ComplexScriptSize", "0.25"),
    ];
    let label = worded(&[row], &[], "Order 7: طلب جديد 7 (new)");
    let looks: Vec<_> = label
        .runs
        .iter()
        .map(|r| (&label.text[r.range.clone()], r.font.as_deref(), r.size))
        .collect();
    assert_eq!((label.font.as_str(), label.size), ("Arial", 12.));
    assert_eq!(
        looks,
        [
            ("Order 7: ", None, None),
            ("طلب جديد 7 (", Some("Times New Roman"), Some(24.)),
            ("new)", None, None),
        ]
    );
    let label = worded(&[row], &[], "7 طلبات");
    assert_eq!(label.runs, []);
    assert_eq!((label.font.as_str(), label.size), ("Times New Roman", 24.));
    // -1 is the size of the other letters, and a number is not a font.
    let row: &[(&str, &str)] = &[
        ("Font", "0"),
        ("ComplexScriptFont", "0"),
        ("Size", "0.125"),
        ("ComplexScriptSize", "-1"),
    ];
    let label = worded(&[row], &[], "Order طلب");
    assert_eq!((label.font.as_str(), label.size), ("", 12.));
    assert_eq!(label.runs, []);
}

#[test]
fn damaged_marks_in_a_text_only_lose_their_look() {
    let bold: &[(&str, &str)] = &[("Style", "1"), ("Size", "x")];
    let text = "a<cp IX='99'/>b<cp/>c<cp IX='-4'/>d<cp IX='1'/>e<pp IX='77'/>f";
    let label = worded(&[&[], bold], &[], text);
    assert_eq!(label.text, "abcde\nf");
    let bold = label.runs.iter().find(|r| r.bold).unwrap();
    assert_eq!(&label.text[bold.range.clone()], "e\nf");
    // More than any text needs. The last look goes on to the end.
    let many: String = (0..5_000)
        .map(|at| format!("<cp IX='{}'/><pp IX='{}'/>w", at % 2, at % 2))
        .collect();
    let lines: &[&[_]] = &[&[("HorzAlign", "0")], &[("HorzAlign", "2")]];
    let label = worded(&[&[], &[("Style", "1")]], lines, &many);
    assert!(label.text.len() >= 4_000);
    assert_eq!((label.runs.len(), label.paragraphs.len()), (128, 128));
    assert_eq!(label.runs[127].range.end, label.text.len());
    if has_fonts() {
        label.shaped_lines().unwrap();
    }
}

/// Not in the tests for the web, where the host gives them.
fn has_fonts() -> bool {
    let text = TextBox {
        bounds: Box2::new(0., 0., 100., 100.),
        text: "a".into(),
        ..Default::default()
    };
    text.shaped_lines().is_ok()
}
fn assert_whole(label: &TextBox, count: usize) {
    let lines = label.shaped_lines().unwrap();
    let last = lines.last().unwrap();
    assert_eq!(lines.len(), count, "{label:?}");
    assert!(last.range.end == label.text.len() && !last.truncated);
}

#[test]
fn a_text_that_is_higher_than_its_box_keeps_its_last_word() {
    if !has_fonts() {
        return;
    }
    let look = cells(&[("Font", "Arial"), ("Size", "0.138889")]);
    let margins = ["LeftMargin", "TopMargin", "RightMargin", "BottomMargin"];
    let label_in = |high: f64, margin: &str, more: &[(&str, &str)]| {
        let room = cells(&margins.map(|m| (m, margin))) + &cells(more);
        let xml = shape(
            "ID='1' Type='Shape'",
            (5., 5.),
            (1.05, high),
            &format!(
                "{room}<Section N='Character'><Row IX='0'>{look}</Row></Section><Text>Check the stock</Text>"
            ),
        );
        let items = items(&page(&xml));
        words(&items)[0].clone()
    };
    let label = |margin: &str, more: &[(&str, &str)]| label_in(0.25, margin, more);
    // The box is from 468 to 492. It grows from where the text stands.
    let near = |a: f32, b: f32| assert!((a - b).abs() < 0.01, "{a} {b}");
    let middle = label("0.0556", &[]);
    assert_whole(&middle, 2);
    near(middle.bounds.center().1, 480.);
    let top = label("0.0556", &[("VerticalAlign", "0")]);
    assert_whole(&top, 2);
    near(top.bounds.y, 468.);
    let bottom = label("0.0556", &[("VerticalAlign", "2")]);
    assert_whole(&bottom, 2);
    near(bottom.bounds.y + bottom.bounds.h, 492.);
    let turned = label("0.0556", &[("VerticalAlign", "0"), ("TxtAngle", "1")]);
    assert_whole(&turned, 2);
    near(turned.bounds.y, 0.);
    // Room for one line and a little more.
    for anchor in ["0", "1", "2"] {
        let t = label_in(0.3, "0.0556", &[("VerticalAlign", anchor)]);
        assert_whole(&t, 2);
        assert!(t.content_box().h >= 2. * t.size * 1.3 - 0.01, "{t:?}");
    }
    // Margins that leave no room at all.
    let tight = label("0.0556", &[("TopMargin", "0.2"), ("BottomMargin", "0.2")]);
    assert_whole(&tight, 2);
    // With room for it, the box stays as it is.
    near(label("0", &[]).bounds.h, 24.);
}

#[test]
fn margins_wider_than_the_shape_leave_the_text() {
    if !has_fonts() {
        return;
    }
    let look = cells(&[("Font", "Arial"), ("Size", "0.138889")]);
    for words_in in ["Check the stock", "راجع المخزون"] {
        let room = cells(&[("LeftMargin", "0.3"), ("RightMargin", "0.3")]);
        let xml = shape(
            "ID='1' Type='Shape'",
            (5., 5.),
            (0.5, 0.75),
            &format!(
                "{room}<Section N='Character'><Row IX='0'>{look}</Row></Section><Text>{words_in}</Text>"
            ),
        );
        let items = items(&page(&xml));
        let label = words(&items)[0].clone();
        assert_whole(&label, 1);
        assert!((label.bounds.center().0 - 480.).abs() < 0.1, "{label:?}");
    }
}

#[test]
fn the_label_of_a_line_that_just_fits_is_not_broken() {
    if !has_fonts() {
        return;
    }
    let label = |width: f32| {
        let (wide, high) = (format!("{width:.3}"), "0.181");
        let more = cells(&[
            ("BeginX", "3"),
            ("BeginY", "5"),
            ("EndX", "7"),
            ("EndY", "5"),
            ("TxtWidth", &wide),
            ("TxtHeight", high),
        ]);
        let look = cells(&[("Font", "Arial"), ("Size", "0.138889")]);
        let xml = shape(
            "ID='1' Type='Shape'",
            (5., 5.),
            (4., 0.),
            &format!(
                "{more}<Section N='Character'><Row IX='0'>{look}</Row></Section><Text>Check the stock</Text>"
            ),
        );
        let items = items(&page(&xml));
        words(&items)[0].clone()
    };
    let width = label(3.).shaped_lines().unwrap()[0].width;
    // A little too narrow, as after rounding, and much too narrow.
    let near = label(width / 96. - 0.002);
    assert_whole(&near, 1);
    assert!((near.bounds.center().0 - 480.).abs() < 0.1, "{near:?}");
    assert_whole(&label(width / 96. - 0.1), 2);
}

#[test]
fn pages_follow_their_links_and_show_their_background() {
    let part = |id: u32, x: f64, more: &str| {
        let head = format!("ID='{id}' Type='Shape'");
        shape(
            &head,
            (x, 5.),
            (1., 1.),
            &(more.to_owned() + &outline(0, &[], BOX)),
        )
    };
    let size = cells(&[("PageWidth", "10"), ("PageHeight", "10")]);
    let layers = "<Section N='Layer'><Row IX='0'><Cell N='Visible' V='0'/></Row><Row IX='1'><Cell N='Visible' V='1'/></Row></Section>";
    let on = |layer| cells(&[("LayerMember", layer)]);
    let first = part(1, 2., &on("0")) + &part(2, 4., &on("0;1")) + &part(3, 6., "");
    // 480 inches of the drawing are 10 inches on paper.
    let scaled = cells(&[
        ("PageWidth", "480"),
        ("PageHeight", "480"),
        ("PageScale", "0.25"),
        ("DrawingScale", "12"),
    ]);
    let house_shape = shape(
        "ID='1' Type='Shape'",
        (240., 240.),
        (96., 48.),
        &(cells(&[("LineWeight", "0.03125")]) + &outline(0, &[], BOX)),
    );
    let doc = open(
        &Drawing::default()
            .page(
                "ID='0' Name='أولى' BackPage='8'",
                &(size.clone() + layers),
                &first,
            )
            .page("ID='4' Name='House'", &scaled, &house_shape)
            .page("ID='8' Name='Back' Background='1'", &size, &part(1, 9., "")),
    );
    let names: Vec<_> = doc.pages.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["أولى", "House"]);
    let first = &doc.pages[0].items;
    assert_eq!(first.len(), 3);
    assert_sides(&first[0], [8.5, 4.5, 9.5, 5.5]);
    assert_sides(&first[1], [3.5, 4.5, 4.5, 5.5]);
    assert_sides(&first[2], [5.5, 4.5, 6.5, 5.5]);
    let house = &doc.pages[1];
    assert_eq!((house.width, house.height), (960., 960.));
    assert_sides(&house.items[0], [4., 4.5, 6., 5.5]);
    // A sheet of 36 by 24 inches with a plan at 1/4" = 1', in inches of the
    // house. Only its size on paper has to fit.
    let plan = |width: &str, height: &str| {
        let sheet = cells(&[
            ("PageWidth", width),
            ("PageHeight", height),
            ("PageScale", "0.25"),
            ("DrawingScale", "12"),
        ]);
        let doc = open(&Drawing::default().page("ID='0'", &sheet, &house_shape));
        (doc.pages[0].width, doc.pages[0].height)
    };
    assert_eq!(plan("1728", "1152"), (3456., 2304.));
    assert_eq!(plan("900000", "1152"), (816., 1056.));
    // Lines are as wide as on paper.
    assert_eq!(path(&house.items[0]).stroke.as_ref().unwrap().width, 3.);
}

#[test]
fn a_bad_part_never_stops_the_file() {
    let good = shape(
        "ID='9' Type='Shape'",
        (5., 5.),
        (2., 1.),
        &outline(0, &[], BOX),
    );
    let check = |bad: &str, wanted: &[Part]| {
        let doc = open(&page(&(bad.to_owned() + &good)));
        let parts: Vec<_> = doc.unshown.iter().map(|u| u.part.clone()).collect();
        assert_eq!(parts, wanted, "{bad:.200}");
        assert_sides(doc.pages[0].items.last().unwrap(), [4., 4.5, 6., 5.5]);
    };
    let far = shape("ID='1'", (900_000., 5.), (2., 1.), &outline(0, &[], BOX));
    check(&far, &[Part::Shape]);
    let odd =
        |rows: &[(&str, &[&str])]| shape("ID='1'", (2., 2.), (2., 1.), &outline(0, &[], rows));
    let new = odd(&[("MoveTo", &["0", "0"]), ("FancyTo", &["1", "1"])]);
    check(&new, &[Part::Outline("FancyTo".into())]);
    let unreadable: [(&str, &[&str]); 7] = [
        ("ArcTo", &["1", "1"]),
        ("LineTo", &["1", "NaN"]),
        ("EllipticalArcTo", &["1", "1", "0", "1", "0", "-2"]),
        ("NURBSTo", &["1", "1", "0", "1", "0", "1", "NURBS(1, 3, 1"]),
        (
            "NURBSTo",
            &["1", "1", "0", "0", "0", "0", "NURBS(1,3,1,1,0,0,0,0)"],
        ),
        ("PolylineTo", &["1", "1", "Inh"]),
        ("SplineKnot", &["1", "1", "0"]),
    ];
    for (kind, values) in unreadable {
        check(
            &odd(&[("MoveTo", &["0", "0"]), (kind, values)]),
            &[Part::Outline(kind.into())],
        );
    }
    let lost = "<Shape ID='1' Type='Shape' Master='77'/>";
    check(lost, &[Part::Master]);
    // A box stands where the shape is, as large as it is.
    let boxed = |xml: &str| assert_sides(&open(&page(xml)).pages[0].items[0], [1., 1.5, 3., 2.5]);
    boxed(&shape("ID='1' Master='77'", (2., 2.), (2., 1.), ""));
    boxed(&odd(&[("FancyTo", &["1", "1"])]));

    let mut deep = String::new();
    for id in 100..140 {
        let inner = format!("<Shapes>{deep}</Shapes>");
        deep = shape(
            &format!("ID='{id}' Type='Group'"),
            (1., 1.),
            (2., 2.),
            &inner,
        );
    }
    check(&deep, &[Part::Shape]);

    // A page that cannot be read at all, and one after it.
    let list = "<Pages xmlns:r='r'><Page ID='0' Name='A'><Rel r:id='a'/></Page><Page ID='1' Name='B'><Rel r:id='b'/></Page></Pages>";
    let fine = format!("<PageContents><Shapes>{good}</Shapes></PageContents>");
    let links = relations(&[("a", "page1.xml"), ("b", "/visio/pages/page2.xml")]);
    let file = zip(&[
        ("visio/document.xml", b"<VisioDocument/>"),
        ("visio/pages/pages.xml", list.as_bytes()),
        ("visio/pages/_rels/pages.xml.rels", links.as_bytes()),
        ("visio/pages/page1.xml", b"<PageContents><Shapes>"),
        ("visio/pages/page2.xml", fine.as_bytes()),
    ]);
    let doc = parse(&file).unwrap();
    assert!(doc.pages[0].items.is_empty() && doc.pages[1].items.len() == 1);
    assert_eq!(
        (doc.unshown[0].page, &doc.unshown[0].part),
        (0, &Part::Page)
    );
    assert_eq!((doc.unshown.len(), doc.unshown[0].name.as_str()), (1, "A"));
}

#[test]
fn a_file_cannot_grow_without_end() {
    // A master with itself in it, twice.
    let again = |id: u32| {
        let head = format!("ID='{id}' Type='Group' Master='1'");
        shape(&head, (1., 1.), (2., 2.), "")
    };
    let inner = format!("<Shapes>{}{}</Shapes>", again(2), again(3));
    let endless = shape("ID='1' Type='Group'", (1., 1.), (2., 2.), &inner);
    let doc = open(&page(&again(1)).master(1, &endless));
    assert!(doc.unshown.iter().any(|u| u.part == Part::Rest));
    assert!(doc.unshown.len() <= 513);

    // More shapes than a page can show. The next page is still there.
    let many: String = (0..12_000)
        .map(|i| {
            let (x, y) = (f64::from(i % 97) / 10., f64::from(i % 89) / 10.);
            shape(
                &format!("ID='{i}'"),
                (x, y),
                (0.1, 0.1),
                &outline(0, &[], &BOX[..2]),
            )
        })
        .collect();
    let size = cells(&[("PageWidth", "10"), ("PageHeight", "10")]);
    let good = shape("ID='1'", (5., 5.), (2., 1.), &outline(0, &[], BOX));
    let doc = open(&page(&many).page("ID='1' Name='Next'", &size, &good));
    assert_eq!(doc.unshown.len(), 1);
    assert_eq!(
        (doc.unshown[0].page, &doc.unshown[0].part),
        (0, &Part::Rest)
    );
    assert!(doc.pages[0].items.len() >= 9_000);
    assert_sides(&doc.pages[1].items[0], [4., 4.5, 6., 5.5]);
}

#[test]
fn the_sample_shows_all_but_the_object() {
    for arabic in [false, true] {
        let doc = parse(&vsdx::sample(arabic, &photo())).unwrap();
        let name = if arabic {
            "الميزانية"
        } else {
            "Budget"
        };
        assert_eq!(doc.unshown.len(), 1);
        assert_eq!(
            (&doc.unshown[0].part, doc.unshown[0].name.as_str()),
            (&Part::Object, name)
        );
        let items = &doc.pages[0].items;
        let texts = words(items);
        assert_eq!(texts.len(), 7);
        assert!(texts.iter().all(|t| t.rtl == Some(arabic)));
        // The note has words with their own look and a line in the other
        // language.
        let note = texts.iter().find(|t| !t.paragraphs.is_empty()).unwrap();
        assert!(note.runs.iter().any(|r| r.bold) && note.runs.iter().any(|r| !r.bold));
        assert_eq!(note.paragraphs.last().unwrap().rtl, Some(!arabic));
        let lines = items.iter().filter(|i| matches!(i, Item::Connector { .. }));
        assert_eq!(lines.count(), 4);
        // The four steps have a shadow, and the parcels a pattern.
        let shadows = items.iter().filter(|i| matches!(i, Item::Shadow(_)));
        assert_eq!(shadows.count(), 4);
        let hatched = items
            .iter()
            .filter(|i| matches!(i, Item::Shape(s) if matches!(s.fill, Some(Fill::Hatch { .. }))));
        assert_eq!(hatched.count(), 2);
    }
}

#[test]
fn the_network_shows_everything() {
    for arabic in [false, true] {
        let doc = parse(&vsdx::network(arabic)).unwrap();
        assert_eq!(doc.unshown, []);
        let items = &doc.pages[0].items;
        let texts = words(items);
        // Ten devices in three zones, three beside them, the cloud, the title
        // of the page and two notes.
        assert_eq!(texts.len(), 10 + 3 + 3 + 1 + 1 + 2);
        assert!(texts.iter().all(|t| t.rtl == Some(arabic)));
        let lines = items.iter().filter_map(|i| match i {
            Item::Connector { stroke, .. } => Some(stroke),
            _ => None,
        });
        let lines: Vec<_> = lines.collect();
        assert_eq!(lines.len(), 9);
        assert!(lines.iter().all(|line| line.end_arrow));
        let dashed = lines.iter().filter(|line| !line.dash.is_empty());
        assert_eq!(dashed.count(), 3);
        // The colors come from the theme.
        let fills: Vec<_> = items
            .iter()
            .filter_map(|i| match i {
                Item::Shape(s) => s.fill.as_ref(),
                _ => None,
            })
            .collect();
        let solid = Fill::Solid([0x15, 0x5E, 0x75, 255]);
        assert_eq!(fills.iter().filter(|f| ***f == solid).count(), 6);
        let blends = fills.iter().filter(|f| matches!(f, Fill::Linear { .. }));
        assert_eq!(blends.count(), 4);
    }
}

#[test]
fn fill_patterns_are_hatches_in_both_colors() {
    let fill = |own: &[(&str, &str)]| {
        let inner = cells(own) + &outline(0, &[], BOX);
        let items = items(&page(&shape("ID='1'", (5., 5.), (2., 1.), &inner)));
        path(&items[0]).fill.clone()
    };
    let front = ("FillForegnd", "#123456");
    let back = ("FillBkgnd", "#FEDCBA");
    let trans = ("FillBkgndTrans", "0.5");
    // Lines from the top to the bottom.
    let tile = [0x20; 8];
    let foreground = [0x12, 0x34, 0x56, 255];
    let hatch = |background| {
        Some(Fill::Hatch {
            foreground,
            background,
            tile,
        })
    };
    let lines = ("FillPattern", "7");
    let both = fill(&[front, back, trans, lines]);
    assert_eq!(both, hatch([0xFE, 0xDC, 0xBA, 128]));
    assert_eq!(fill(&[front, lines]), hatch([255; 4]));
    for number in ["1", "41", "99"] {
        let plain = fill(&[front, back, ("FillPattern", number)]);
        assert_eq!(plain, Some(Fill::Solid(foreground)), "{number}");
    }
    let old = fill(&[front, back, ("FillPattern", "25")]);
    assert!(matches!(old, Some(Fill::Linear { .. })));
    // Nothing of it can be seen.
    let clear = [front, back, lines, ("FillForegndTrans", "1")];
    let clear = [&clear[..], &[("FillBkgndTrans", "1")]].concat();
    assert_eq!(fill(&clear), None);
}

const SHADOW: &[(&str, &str)] = &[
    ("ShdwPattern", "1"),
    ("ShdwForegnd", "#102030"),
    ("ShdwForegndTrans", "0.5"),
    ("ShapeShdwType", "1"),
    ("ShapeShdwOffsetX", "0.1"),
    ("ShapeShdwOffsetY", "-0.2"),
];
fn shadow(item: &Item) -> &[Item] {
    match item {
        Item::Shadow(layers) => layers,
        other => panic!("no shadow: {other:?}"),
    }
}

#[test]
fn a_shadow_lies_behind_its_shape_where_the_file_says() {
    let drawn = |sheet: &str, own: &[(&str, &str)]| {
        let inner = cells(own) + &outline(0, &[], BOX);
        items(&page_with(
            sheet,
            &shape("ID='1'", (5., 5.), (2., 1.), &inner),
        ))
    };
    fn with<'a>(more: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
        [SHADOW, more].concat()
    }
    let plain = drawn("", SHADOW);
    assert_eq!(plain.len(), 2);
    let layers = shadow(&plain[0]);
    assert_eq!(layers.len(), 1);
    assert_sides(&layers[0], [4.1, 4.3, 6.1, 5.3]);
    let color = Some(Fill::Solid([0x10, 0x20, 0x30, 128]));
    assert_eq!(path(&layers[0]).fill, color);
    assert_eq!(path(&layers[0]).stroke, None);
    assert_sides(&plain[1], [4., 4.5, 6., 5.5]);

    // A shape that is turned still has it at the same side of the page.
    let turned = drawn("", &with(&[("Angle", "1.5707963267948966")]));
    assert_sides(&shadow(&turned[0])[0], [4.6, 3.8, 5.6, 5.8]);
    // One that is half as large is in the middle.
    let small = drawn("", &with(&[("ShapeShdwScaleFactor", "0.5")]));
    assert_sides(&shadow(&small[0])[0], [4.6, 4.55, 5.6, 5.05]);

    // The page says it for shapes that leave it to the page.
    let sheet = cells(&[("ShdwOffsetX", "-0.3"), ("ShdwOffsetY", "0.4")]);
    let of_page = with(&[("ShapeShdwType", "0")]);
    let of_page = drawn(&sheet, &of_page[of_page.len() - 1..]);
    assert_eq!(of_page.len(), 1, "a type alone is no shadow");
    let own = [("ShdwPattern", "1")];
    let of_page = drawn(&sheet, &own);
    assert_sides(&shadow(&of_page[0])[0], [3.7, 4.9, 5.7, 5.9]);
    let black = Some(Fill::Solid([0, 0, 0, 255]));
    assert_eq!(path(&shadow(&of_page[0])[0]).fill, black);

    for none in [
        ("ShdwPattern", "0"),
        ("ShapeShdwType", "3"),
        ("ShdwForegndTrans", "1"),
    ] {
        let own: Vec<_> = SHADOW.iter().copied().filter(|c| c.0 != none.0).collect();
        let items = drawn("", &[&own[..], &[none]].concat());
        assert_eq!(items.len(), 1, "{none:?}");
    }
}

#[test]
fn a_soft_shadow_is_darkest_in_its_middle() {
    let own = [SHADOW, &[("ShapeShdwBlur", "0.1")]].concat();
    let inner = cells(&own) + &outline(0, &[], BOX);
    let items = items(&page(&shape("ID='1'", (5., 5.), (2., 1.), &inner)));
    let layers = shadow(&items[0]);
    assert_eq!(layers.len(), 4);
    assert_sides(&layers[0], [4.05, 4.25, 6.15, 5.35]);
    assert_sides(&layers[3], [4.15, 4.35, 6.05, 5.25]);
    let mut seen = 0.;
    for layer in layers {
        let Some(Fill::Solid([.., alpha])) = path(layer).fill else {
            panic!("no color")
        };
        let more = f32::from(alpha) / 255.;
        seen += more * (1. - seen);
    }
    assert!((seen - 0.5).abs() < 0.02, "{seen}");
}

#[test]
fn a_group_has_one_shadow_for_all_that_is_in_it() {
    let child = |id: u32, x: f64, own: &[(&str, &str)]| {
        let inner = cells(own) + &outline(0, &[], BOX);
        shape(&format!("ID='{id}'"), (x, 0.5), (0.5, 0.5), &inner)
    };
    let count = |group: &[(&str, &str)], own: &[(&str, &str)]| {
        let inside = child(2, 0.5, own) + &child(3, 1.5, own);
        let inner = cells(group) + &format!("<Shapes>{inside}</Shapes>");
        let items = items(&page(&shape(
            "ID='1' Type='Group'",
            (5., 5.),
            (2., 1.),
            &inner,
        )));
        let kinds: String = items
            .iter()
            .map(|i| {
                if matches!(i, Item::Shadow(_)) {
                    's'
                } else {
                    'x'
                }
            })
            .collect();
        (kinds, items)
    };
    let (kinds, items) = count(SHADOW, SHADOW);
    assert_eq!(kinds, "sxx");
    // Both shapes are drawn together, so their shadow has one color.
    let [Item::Group { opacity, items, .. }] = shadow(&items[0]) else {
        panic!("not together")
    };
    assert!((opacity - 0.5).abs() < 0.01 && items.len() == 2);
    // A soft edge is as wide around each of them.
    let soft = [SHADOW, &[("ShapeShdwBlur", "0.1")]].concat();
    let (_, items) = count(&soft, &[]);
    let layers = shadow(&items[0]);
    assert_eq!(layers.len(), 4);
    for (at, more) in [(0, 0.05), (3, -0.05)] {
        let Item::Group { items, .. } = &layers[at] else {
            panic!("not together")
        };
        for (item, x) in items.iter().zip([4.25, 5.25]) {
            let (left, top) = (x - more, 4.75 - more);
            let (right, bottom) = (x + 0.5 + more, 5.25 + more);
            assert_sides(item, [left, top, right, bottom]);
        }
    }

    assert_eq!(count(&[], SHADOW).0, "sxsx");
    let all = [SHADOW, &[("ShapeShdwShow", "2")]].concat();
    assert_eq!(count(&all, SHADOW).0, "ssxsx");
    // Only a shape in no group has one.
    let top = [SHADOW, &[("ShapeShdwShow", "1")]].concat();
    assert_eq!(count(&[], &top).0, "xx");
    assert_eq!(count(&top, &[]).0, "sxx");
}

#[test]
fn a_group_writes_over_the_shapes_in_it() {
    let words = |text: &str| format!("<Text>{text}</Text>");
    let inner = outline(0, &[], BOX) + &words("inside");
    let child = shape("ID='2' Type='Shape'", (1., 1.), (1., 1.), &inner);
    let order = |mode: &str| {
        let own = format!(
            "{mode}{}{}<Shapes>{child}</Shapes>",
            outline(0, &[("NoFill", "1")], BOX),
            words("group")
        );
        let group = shape("ID='1' Type='Group'", (5., 5.), (2., 2.), &own);
        let items = items(&page(&group));
        let texts = self::words(&items);
        texts.iter().map(|t| t.text.clone()).collect::<Vec<_>>()
    };
    assert_eq!(order(""), ["inside", "group"]);
    assert_eq!(order("<Cell N='DisplayMode' V='2'/>"), ["inside", "group"]);
    assert_eq!(order("<Cell N='DisplayMode' V='1'/>"), ["group", "inside"]);
    assert_eq!(order("<Cell N='DisplayMode' V='0'/>"), ["inside"]);
}

#[test]
fn a_line_stops_at_its_label() {
    let gaps = |behind: &str| {
        let more = cells(&[
            ("BeginX", "3"),
            ("BeginY", "5"),
            ("EndX", "7"),
            ("EndY", "5"),
            ("TextBkgnd", behind),
        ]);
        let rows = outline(
            0,
            &[("NoFill", "1")],
            &[("MoveTo", &["0", "0"]), ("LineTo", &["4", "0"])],
        );
        let xml = shape(
            "ID='1' Type='Shape'",
            (5., 5.),
            (4., 0.),
            &(more + &rows + "<Text>yes</Text>"),
        );
        let items = items(&page(&xml));
        let stroke = items.iter().find_map(|item| match item {
            Item::Connector { stroke, .. } => Some(stroke.clone()),
            _ => None,
        });
        stroke.unwrap().gaps
    };
    assert_eq!(gaps("0"), []);
    let covered = gaps("#ffffff");
    assert_eq!(covered.len(), 1);
    // The middle of the line is at 480, 480. The word is short.
    assert!(covered[0].contains(480., 480.), "{covered:?}");
    assert!((10. ..100.).contains(&covered[0].w), "{covered:?}");
}

#[test]
fn light_letters_on_a_theme_color_can_be_read() {
    let color = |fill: &str| {
        let inner = format!(
            "{}{}<Section N='Character'><Row IX='0'><Cell N='Color' V='#FEFFFF'/></Row></Section><Text>Order</Text>",
            cells(&[("FillForegnd", fill)]),
            outline(0, &[], BOX)
        );
        let items = items(&page(&shape("ID='1'", (5., 5.), (2., 1.), &inner)));
        words(&items)[0].color
    };
    assert_eq!(color("#1E3A8A"), [254, 255, 255, 255]);
    assert_eq!(color("Themed"), INK);
}

#[test]
fn a_large_file_opens_and_a_page_that_is_too_large_is_named() {
    let good = shape("ID='1'", (5., 5.), (2., 1.), &outline(0, &[], BOX));
    let shown = |doc: &Document, page: usize| {
        assert_sides(&doc.pages[page].items[0], [4., 4.5, 6., 5.5]);
    };
    // More than 8 MB of pictures in more than 512 parts. No page shows them.
    let mut seed = 1_u32;
    let noise: Vec<u8> = (0..16 * 1024)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 24) as u8
        })
        .collect();
    let mut drawing = page(&good);
    for i in 0..600 {
        drawing = drawing.media(&format!("photo{i}.jpeg"), &noise);
    }
    let bytes = drawing.write();
    assert!(bytes.len() > 8 * 1024 * 1024);
    let doc = parse(&bytes).unwrap();
    assert_eq!(doc.unshown, []);
    shown(&doc, 0);

    let size = cells(&[("PageWidth", "10"), ("PageHeight", "10")]);
    let long = format!("<!--{}-->{good}", " ".repeat(32 * 1024 * 1024));
    let doc = open(&page(&long).page("ID='1' Name='Next'", &size, &good));
    let left = Unshown {
        page: 0,
        part: Part::Large { together: false },
        name: "Plan".into(),
    };
    assert_eq!(doc.unshown, [left]);
    shown(&doc, 1);

    let names: Vec<_> = (0..20_001).map(|i| format!("{i}.txt")).collect();
    let parts: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b""[..])).collect();
    let error = parse(&zip(&parts)).unwrap_err();
    assert_eq!(error.to_string(), TOO_MANY_PARTS);
}

#[test]
fn corners_are_rounded_as_the_file_says() {
    let box_with = |radius: &str, styles: &str| {
        let inner = cells(&[("Rounding", radius)]) + &outline(0, &[], BOX);
        let inner = if radius.is_empty() {
            outline(0, &[], BOX)
        } else {
            inner
        };
        let xml = shape("ID='1' LineStyle='1'", (5., 5.), (2., 1.), &inner);
        let mut drawing = page(&xml);
        drawing.styles = styles.into();
        items(&drawing).remove(0)
    };
    let style = "<StyleSheet ID='1'><Cell N='Rounding' V='0.25'/></StyleSheet>";
    for item in [box_with("0.25", ""), box_with("", style)] {
        assert_sides(&item, [4., 4.5, 6., 5.5]);
        let points = along(&item);
        let from = |c: P| {
            let all = points.iter().map(|p| (p.0 - c.0).hypot(p.1 - c.1));
            all.fold(f64::MAX, f64::min)
        };
        for (x, y) in [(4., 4.5), (6., 4.5), (6., 5.5), (4., 5.5)] {
            // The arc is around a point 0.25 inside of the corner.
            let (cx, cy) = (x + (5. - x) * 0.25, y + (5. - y) * 0.5);
            assert!((from((cx, cy)) - 0.25).abs() < 0.002, "{points:?}");
            assert!(from((x, y)) > 0.1, "{points:?}");
        }
    }
    // Larger than there is room for: the short sides become half circles.
    let points = along(&box_with("5", ""));
    let ends = points.iter().filter(|p| p.0 < 4.5 || p.0 > 5.5);
    let mut count = 0;
    for p in ends {
        let x = if p.0 < 5. { 4.5 } else { 5.5 };
        let radius = (p.0 - x).hypot(p.1 - 5.);
        assert!((radius - 0.5).abs() < 0.003, "{p:?}");
        count += 1;
    }
    assert!(count > 20);
    let sharp = corners(&box_with("0", ""));
    assert!(sharp.iter().any(|p| near(*p, (4., 4.5))));
}

#[test]
fn colors_can_be_numbers() {
    let fill = |v: &str| {
        let inner = cells(&[("FillForegnd", v)]) + &outline(0, &[], BOX);
        let items = items(&page(&shape("ID='1'", (5., 5.), (2., 1.), &inner)));
        path(&items[0]).fill.clone()
    };
    assert_eq!(fill("2"), Some(Fill::Solid([255, 0, 0, 255])));
    assert_eq!(fill("23"), Some(Fill::Solid([26, 26, 26, 255])));
    assert_eq!(fill("#123456"), Some(Fill::Solid([18, 52, 86, 255])));
}

#[test]
fn a_group_out_of_shape_still_shows_what_is_in_it() {
    let child = shape("ID='2'", (1., 1.), (2., 1.), &outline(0, &[], BOX));
    let far = [
        ("MoveTo", &["0", "0"][..]),
        ("LineTo", &["900000", "0"][..]),
    ];
    for mode in ["1", "2"] {
        let own = cells(&[("DisplayMode", mode)]) + &outline(0, &[], &far);
        let inner = format!("{own}<Shapes>{child}</Shapes>");
        let group = shape(
            "ID='1' Type='Group' Name='Hall'",
            (5., 5.),
            (2., 2.),
            &inner,
        );
        let doc = open(&page(&group));
        assert_sides(&doc.pages[0].items[0], [4., 4.5, 6., 5.5]);
        let named: Vec<_> = doc
            .unshown
            .iter()
            .map(|u| (&u.part, u.name.as_str()))
            .collect();
        assert_eq!(named, [(&Part::Shape, "Hall")]);
    }
}

#[test]
fn a_standalone_page_keeps_its_border_even_without_geometry() {
    let xml = "<PageContents><Shapes><Shape ID='1' NameU='Decision'>
        <Cell N='LineColor' V='#FF8800'/><Cell N='LineWeight' V='0.125'/>
        <Cell N='LinePattern' V='2'/><Cell N='FillPattern' V='0'/>
        </Shape></Shapes></PageContents>";
    let doc = parse(xml.as_bytes()).unwrap();
    let shape = path(&doc.pages[0].items[0]);
    assert!(shape.fill.is_none());
    let stroke = shape.stroke.as_ref().unwrap();
    assert_eq!(stroke.color, [255, 136, 0, 255]);
    assert_eq!(stroke.width, 12.);
    assert!(!stroke.dash.is_empty());
}

#[test]
fn document_colors_and_faces_follow_the_style_chain() {
    let inner = outline(0, &[], BOX)
        + "<Text>Order <cp IX='1'/>طلب</Text>
        <Section N='Character'><Row IX='1'><Cell N='ColorTrans' V='0.5'/></Row></Section>";
    let mut drawing = page(&shape(
        "ID='1' LineStyle='7' FillStyle='7' TextStyle='7'",
        (5., 5.),
        (4., 1.),
        &inner,
    ));
    drawing.resources = "<Colors><ColorEntry IX='24' RGB='#106080'/>
        <ColorEntry IX='42' RGB='#EFAB09'/><ColorEntry IX='2' RGB='bad color'/></Colors>
        <FaceNames><FaceName NameU='Arial'/><FaceName ID='9' NameU='Amiri'/></FaceNames>"
        .into();
    drawing.styles = "<StyleSheet ID='7' LineStyle='3' FillStyle='3' TextStyle='3'/>
        <StyleSheet ID='3'><Cell N='FillForegnd' V='24'/><Cell N='LineColor' V='42'/>
        <Cell N='LineCap' V='2'/><Cell N='LineWeight' V='0.0625'/>
        <Section N='Character'><Row IX='0'><Cell N='Font' V='0'/>
        <Cell N='ComplexScriptFont' V='9'/><Cell N='Style' V='7'/>
        <Cell N='Color' V='42'/><Cell N='Size' V='0.125'/></Row></Section></StyleSheet>"
        .into();
    let shown = items(&drawing);
    let shape = path(&shown[0]);
    assert_eq!(shape.fill, Some(Fill::Solid([16, 96, 128, 255])));
    let stroke = shape.stroke.as_ref().unwrap();
    assert_eq!(
        (stroke.width, stroke.cap, stroke.color),
        (6., LineCap::Square, [239, 171, 9, 255])
    );
    let label = words(&shown)[0];
    assert!(label.bold && label.italic && label.underline);
    assert_eq!((label.font.as_str(), label.size), ("Arial", 12.));
    assert_eq!(label.color, stroke.color);
    let arabic = &label.runs[1];
    assert_eq!(&label.text[arabic.range.clone()], "طلب");
    assert_eq!(arabic.font.as_deref(), Some("Amiri"));
    assert_eq!(arabic.color, Some([239, 171, 9, 128]));
}

#[test]
fn gradient_stops_mix_palette_rgb_and_standard_colors() {
    let inner = outline(0, &[], BOX) + "<Cell N='FillGradientEnabled' V='1'/>
        <Section N='FillGradient'>
        <Row IX='0'><Cell N='GradientStopColor' V='27'/><Cell N='GradientStopPosition' V='0'/></Row>
        <Row IX='1'><Cell N='GradientStopColor' V='RGB(17, 34, 51)'/><Cell N='GradientStopPosition' V='0.5'/></Row>
        <Row IX='2'><Cell N='GradientStopColor' V='2'/><Cell N='GradientStopPosition' V='1'/></Row>
        </Section>";
    let mut drawing = page(&shape("ID='1'", (5., 5.), (2., 1.), &inner));
    drawing.resources =
        "<Colors><ColorEntry IX='27' RGB='#102030'/><ColorEntry IX='2' RGB='#oops'/></Colors>"
            .into();
    let shown = items(&drawing);
    let Some(Fill::Linear { stops, .. }) = &path(&shown[0]).fill else {
        panic!("missing gradient")
    };
    assert_eq!(
        stops.as_slice(),
        &[
            (0., [16, 32, 48, 255]),
            (0.5, [17, 34, 51, 255]),
            (1., [255, 0, 0, 255])
        ]
    );
}

#[test]
fn short_text_blocks_keep_their_anchor_margins_and_field_runs() {
    for (vertical, anchor) in [("0", Anchor::Top), ("2", Anchor::Bottom)] {
        let inner = cells(&[("TxtHeight","0.125"), ("VerticalAlign",vertical),
            ("LeftMargin","0.125"), ("RightMargin","0.25"), ("TopMargin","0.03125"), ("BottomMargin","0.0625")])
            + "<Section N='Paragraph'><Row IX='0'><Cell N='Flags' V='1'/><Cell N='HorzAlign' V='2'/></Row></Section>
            <Section N='Field'><Row IX='3'><Cell N='Value' V='طلب' F='Ignored()'/></Row>
            <Row IX='4'><Cell N='Value' V='7'/></Row></Section>
            <Section N='Character'><Row IX='1'><Cell N='Style' V='1'/></Row></Section>
            <Text><fld IX='3'/> <cp IX='1'/><fld IX='4'>007</fld><fld IX='99'/></Text>";
        let shown = items(&page(&shape("ID='1'", (5., 5.), (3., 1.), &inner)));
        let label = words(&shown)[0];
        assert_eq!(label.text, "طلب 007");
        assert!(label.runs[1].bold);
        assert_eq!(&label.text[label.runs[1].range.clone()], "007");
        assert_eq!(
            (label.anchor, label.align, label.rtl),
            (anchor, Align::Right, Some(true))
        );
        assert_eq!(label.insets, [12., 3., 24., 6.]);
        if anchor == Anchor::Top {
            assert!((label.bounds.y - 474.).abs() < 0.01);
        } else {
            assert!((label.bounds.y + label.bounds.h - 486.).abs() < 0.01);
        }
    }
}

#[test]
fn comments_use_page_ids_and_keep_author_time_and_shape() {
    let list = "<Pages xmlns:r='r'><Page ID='9'><Rel r:id='a'/></Page><Page ID='3'><Rel r:id='b'/></Page></Pages>";
    let links = relations(&[("a", "page1.xml"), ("b", "page2.xml")]);
    let notes = "<Comments><AuthorList><AuthorEntry ID='4' Name='منى'/></AuthorList><CommentList><CommentEntry AuthorID='4' PageID='3' ShapeID='7' Date='2026-12-26T08:00:00Z'>نعم &amp; لا</CommentEntry><CommentEntry AuthorID='4' PageID='9'>Page note</CommentEntry></CommentList></Comments>";
    let file = zip(&[
        ("visio/document.xml", b"<VisioDocument/>"),
        ("visio/pages/pages.xml", list.as_bytes()),
        ("visio/pages/_rels/pages.xml.rels", links.as_bytes()),
        ("visio/pages/page1.xml", b"<PageContents/>"),
        ("visio/pages/page2.xml", b"<PageContents/>"),
        ("visio/comments.xml", notes.as_bytes()),
    ]);
    let doc = parse(&file).unwrap();
    assert_eq!(
        doc.pages[0].comments,
        vec![(None, ("منى".into(), String::new(), "Page note".into()))]
    );
    assert_eq!(
        doc.pages[1].comments,
        vec![(
            Some(7),
            (
                "منى".into(),
                "2026-12-26T08:00:00Z".into(),
                "نعم & لا".into()
            )
        )]
    );
}

#[test]
fn background_chain_layers_and_shape_records_survive_a_copy() {
    let pages = r#"<Pages><Page ID="1" Name="أولى" BackPage="8"><PageSheet>
    <Cell N="PageWidth" V="20"/><Cell N="PageHeight" V="12"/><Cell N="PageScale" V="1"/><Cell N="DrawingScale" V="2"/>
    <Section N="Layer"><Row IX="0"><Cell N="Name" V="مخفية"/><Cell N="Visible" V="0"/><Cell N="Print" V="0"/></Row>
    <Row IX="3"><Cell N="Name" V="Lines"/><Cell N="Lock" V="1"/></Row></Section></PageSheet></Page>
    <Page ID="2" Name="ثانية" NameU="Next"/><Page ID="8" Name="Frame" Background="1" BackPage="9"/>
    <Page ID="9" Name="Base" Background="1" BackPage="8"/></Pages>"#;
    let part = |id, x, body: &str| {
        shape(
            &format!("ID='{id}'"),
            (x, 3.),
            (1., 1.),
            &(outline(0, &[], BOX) + body),
        )
    };
    let first = part(1, 2., "<Cell N='LayerMember' V='0'/>")
        + &part(
            2,
            4.,
            "<Cell N='LayerMember' V='0;3'/><Section N='Hyperlink'><Row><Cell N='Description' V='انتقل'/><Cell N='SubAddress' V='Next'/></Row></Section><Section N='Property'><Row N='Cost'><Cell N='Label' V='السعر الإجمالي'/><Cell N='Prompt' V='عملة'/><Cell N='Value' V='خمسة &amp; ستة'/></Row></Section>",
        )
        + &part(
            3,
            6.,
            "<Hyperlinks><Hyperlink Address='https://example.org/' Description='افتح'/></Hyperlinks>",
        );
    let wrap = |s: &str| format!("<PageContents><Shapes>{s}</Shapes></PageContents>");
    let notes = "<Comments><CommentEntry PageID='9' ShapeID='2'>خلفية</CommentEntry><CommentEntry PageID='1'>صفحة</CommentEntry><CommentEntry PageID='1' ShapeID='2'>شكل</CommentEntry></Comments>";
    let doc = parse(&zip(&[
        ("visio/pages/pages.xml", pages.as_bytes()),
        ("visio/pages/page1.xml", wrap(&first).as_bytes()),
        ("visio/pages/page2.xml", wrap("").as_bytes()),
        ("visio/pages/page3.xml", wrap(&part(4, 1., "")).as_bytes()),
        ("visio/pages/page4.xml", wrap(&part(2, 2., "")).as_bytes()),
        ("visio/comments.xml", notes.as_bytes()),
    ]))
    .unwrap();
    assert_eq!(doc.pages.len(), 2);
    let page = &doc.pages[0];
    assert_eq!((page.width, page.height), (960., 576.));
    assert_eq!(page.items.len(), 4);
    let info = page.visio.as_ref().unwrap();
    assert_eq!(info.backgrounds, ["Base", "Frame"]);
    assert_eq!(
        doc.unshown
            .iter()
            .filter(|u| u.part == Part::Background)
            .count(),
        1
    );
    assert!(
        !doc.unshown
            .iter()
            .any(|u| matches!(u.part, Part::VisioData | Part::VisioLink))
    );
    assert_eq!(page.targets[0].hint, "انتقل");
    assert_eq!(
        page.targets[0].link,
        format!("data:page/id,{}", doc.pages[1].diagram_id.as_ref().unwrap())
    );
    assert_eq!(page.targets[1].link, "https://example.org/");
    let session =
        edit::DiagramSession::from_visio(doc.pages.iter(), |_, bounds| Ok((bounds, vec![])))
            .unwrap();
    let xml = write::write_drawio(&session).unwrap();
    for s in [
        "السعر الإجمالي",
        "خمسة &amp; ستة",
        "عملة",
        "0;3",
        "visioPrint=\"0\"",
        "انتقل",
        "https://example.org/",
    ] {
        assert!(xml.contains(s), "{s}");
    }
    let mut copy = edit::DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let p = &copy.pages()[0];
    assert!(p.layers.iter().any(|l| l.name == "Lines" && l.locked));
    let at = p.layers.iter().position(|l| l.name == "مخفية").unwrap();
    assert!(p.layers[at].hidden);
    assert_eq!(p.visible_nodes().count(), 4);
    assert_eq!(copy.comments(0, None).unwrap()[0].1[0].2, "صفحة");
    assert_eq!(
        copy.comments(0, Some(p.nodes[0].id)).unwrap()[0].1[0].2,
        "خلفية"
    );
    let links = p.links();
    assert!(links.iter().any(|(_, url)| url == "https://example.org/"));
    assert!(links.iter().any(|(_, url)| url == "data:page/id,visio-1"));
    assert!(p.nodes.iter().any(|n| {
        copy.comments(0, Some(n.id))
            .unwrap()
            .iter()
            .any(|t| t.1[0].2 == "شكل")
    }));
    let mut layer = p.layers[at].clone();
    layer.hidden = false;
    copy.change_layer(0, at, layer).unwrap();
    assert_eq!(copy.pages()[0].visible_nodes().count(), 5);
}

#[test]
fn orphan_background_and_unresolved_link_are_distinguished() {
    let part = shape(
        "ID='3'",
        (2., 2.),
        (1., 1.),
        &(outline(0, &[], BOX)
            + "<Hyperlinks><Hyperlink><SubAddress>Missing</SubAddress><Description>مفقود</Description></Hyperlink></Hyperlinks>"),
    );
    let d = open(&Drawing::default().page(
        "ID='7' Background='true' Name='خلفية'",
        "<Layer IX='2' Name='ملاحظات' Print='0' Lock='true'/>",
        &part,
    ));
    let info = d.pages[0].visio.as_ref().unwrap();
    assert!(info.background);
    assert!(info.layers[1].locked && !info.layers[1].print);
    assert_eq!(d.pages[0].targets[0].hint, "مفقود");
    assert!(d.pages[0].targets[0].link.is_empty());
    assert_eq!(
        d.unshown
            .iter()
            .filter(|u| u.part == Part::VisioLink)
            .count(),
        1
    );
}

#[test]
fn editable_visio_round_trip_preserves_arabic_glue_and_data() {
    let body = outline(0, &[], BOX)
        + "<Text>طلب</Text><Section N='Property'><Row N='Owner'><Cell N='Value' V='سارة'/></Row></Section>";
    let a = shape("ID='1'", (2., 2.), (2., 1.), &body);
    let b = shape("ID='2'", (6., 2.), (2., 1.), &body);
    let line = vsdx::connector(
        "ID='3'",
        &[(3., 2.), (4., 3.), (5., 2.)],
        "<Cell N='EndArrow' V='4'/><Cell N='LinePattern' V='2'/>",
    );
    let drawing = page(&(a + &b + &line));
    let doc = open(&drawing);
    let live = |d: &Document| {
        edit::DiagramSession::convert_visio(d.pages.iter(), true, |_, _| {
            panic!("basic shapes must be native")
        })
        .unwrap()
    };
    let mut session = live(&doc);
    let first = session.pages()[0].nodes[0].id;
    session
        .set_node_label(0, first, "مراجعة & قبول", Some(true))
        .unwrap();
    session.move_node(0, first, 12., -8.).unwrap();
    let pos = session.pages()[0].nodes[0].bounds;
    session
        .comment(
            0,
            Some(first),
            edit::comments::Action::Add((
                "سارة".into(),
                "2026-01-01T00:00:00Z".into(),
                "تم".into(),
            )),
        )
        .unwrap();
    let second = session.pages()[0].nodes[1].id;
    session
        .add_edge(
            0,
            (first, edit::Port::East),
            (second, edit::Port::West),
            false,
            "linked",
        )
        .unwrap();
    let bytes = session.write_vsdx(Some(&drawing.write())).unwrap();
    let reopened = live(&parse(&bytes).unwrap());
    let p = &reopened.pages()[0];
    assert_eq!(p.nodes.len(), 2);
    let n = &p.nodes[0];
    assert_eq!(n.label, "مراجعة & قبول");
    assert_eq!(n.rtl, Some(true));
    assert!((n.bounds.x - pos.x).abs() < 0.01);
    assert!(
        reopened
            .cell_data(0, n.id)
            .unwrap()
            .entries
            .iter()
            .any(|(_, v)| v == "سارة")
    );
    assert_eq!(reopened.comments(0, Some(n.id)).unwrap()[0].1[0].2, "تم");
    assert_eq!(p.edges.len(), 2);
    assert_eq!(p.edges[1].from_node.unwrap().0, n.id);
    assert_eq!(p.edges[1].to_node.unwrap().0, p.nodes[1].id);
    assert!(p.edges[0].stroke.end_arrow);
    assert!(!p.edges[0].stroke.dash.is_empty());
    assert_eq!(p.edges[0].waypoints.len(), 1);
}
