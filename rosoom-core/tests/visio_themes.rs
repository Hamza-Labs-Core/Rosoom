// SPDX-License-Identifier: MPL-2.0
//! The colors and lines that shapes of a Visio drawing take from its theme.
//! The theme here is written for these tests. The last test compares with what
//! Visio itself saved.
use rosoom_core::*;

#[path = "support/vsdx.rs"]
mod vsdx;
use vsdx::{BOX, Drawing, cells, outline, shape};

type Cells<'a> = &'a [(&'a str, &'a str)];

/// Two variants of the colors. The second has one color for everything.
const THEME: &str = "<a:theme xmlns:a='a' xmlns:vt='vt'><a:themeElements>
<a:clrScheme name='Test'>
  <a:dk1><a:sysClr val='windowText' lastClr='101010'/></a:dk1>
  <a:lt1><a:srgbClr val='FEFFFF'/></a:lt1>
  <a:dk2><a:srgbClr val='202020'/></a:dk2><a:lt2><a:srgbClr val='E0E0E0'/></a:lt2>
  <a:accent1><a:srgbClr val='5B9BD5'/></a:accent1><a:accent2><a:srgbClr val='0F766E'/></a:accent2>
  <a:accent3><a:srgbClr val='A5A5A5'/></a:accent3><a:accent4><a:srgbClr val='B45309'/></a:accent4>
  <a:accent5><a:srgbClr val='1D4ED8'/></a:accent5><a:accent6><a:srgbClr val='15803D'/></a:accent6>
  <a:extLst>
    <a:ext><vt:bkgnd><a:srgbClr val='FFFFFF'/></vt:bkgnd></a:ext>
    <a:ext><vt:variationClrSchemeLst>
      <vt:variationClrScheme><vt:varColor1><a:srgbClr val='110000'/></vt:varColor1><vt:varColor2><a:srgbClr val='220000'/></vt:varColor2><vt:varColor3><a:srgbClr val='330000'/></vt:varColor3></vt:variationClrScheme>
      <vt:variationClrScheme monotone='1'><vt:varColor1><a:srgbClr val='001100'/></vt:varColor1><vt:varColor2><a:srgbClr val='002200'/></vt:varColor2></vt:variationClrScheme>
    </vt:variationClrSchemeLst></a:ext>
    <a:ext><vt:schemeID schemeEnum='33' schemeGUID='x'/></a:ext>
  </a:extLst>
</a:clrScheme>
<a:fontScheme name='Test'>
  <a:majorFont><a:latin typeface='Cambria'/><a:cs typeface='Cambria'/></a:majorFont>
  <a:minorFont><a:latin typeface='Arial'/><a:ea typeface=''/><a:cs typeface=''/><a:font script='Hebr' typeface='David'/><a:font script='Arab' typeface='Times New Roman'/></a:minorFont>
  <a:extLst><a:ext><vt:schemeID schemeEnum='33' schemeGUID='x'/></a:ext></a:extLst>
</a:fontScheme>
<a:fmtScheme name='Test'>
  <a:fillStyleLst>
    <a:solidFill><a:schemeClr val='phClr'/></a:solidFill>
    <a:gradFill><a:gsLst><a:gs pos='0'><a:schemeClr val='phClr'/></a:gs><a:gs pos='100000'><a:schemeClr val='phClr'><a:shade val='50000'/></a:schemeClr></a:gs></a:gsLst><a:lin ang='5400000' scaled='0'/></a:gradFill>
    <a:solidFill><a:schemeClr val='phClr'><a:shade val='75000'/></a:schemeClr></a:solidFill>
    <a:noFill/>
  </a:fillStyleLst>
  <a:lnStyleLst>
    <a:ln cap='rnd' w='12700'><a:solidFill><a:schemeClr val='phClr'><a:shade val='50000'/></a:schemeClr></a:solidFill><a:bevel/></a:ln>
    <a:ln w='25400'><a:solidFill><a:schemeClr val='phClr'/></a:solidFill></a:ln>
    <a:ln w='25400'><a:noFill/></a:ln>
  </a:lnStyleLst>
</a:fmtScheme>
<a:extLst>
  <a:ext><vt:fmtConnectorScheme><a:lnStyleLst><a:ln w='38100'><a:solidFill><a:schemeClr val='phClr'/></a:solidFill></a:ln></a:lnStyleLst></vt:fmtConnectorScheme></a:ext>
  <a:ext><vt:lineStyles>
    <vt:fmtConnectorSchemeLineStyles><vt:lineStyle/><vt:lineStyle><vt:lineEx rndg='0' start='0' startSize='2' end='5' endSize='4' pattern='1'/></vt:lineStyle></vt:fmtConnectorSchemeLineStyles>
    <vt:fmtSchemeLineStyles><vt:lineStyle/><vt:lineStyle><vt:lineEx rndg='0' pattern='1'/></vt:lineStyle><vt:lineStyle><vt:lineEx rndg='0.25' pattern='2'/></vt:lineStyle><vt:lineStyle/></vt:fmtSchemeLineStyles>
  </vt:lineStyles></a:ext>
  <a:ext><vt:fontStylesGroup>
    <vt:connectorFontStyles><vt:fontProps style='0'><vt:color><a:schemeClr val='dk1'/></vt:color></vt:fontProps></vt:connectorFontStyles>
    <vt:fontStyles><vt:fontProps style='0'><vt:color><a:schemeClr val='lt1'/></vt:color></vt:fontProps><vt:fontProps style='1'><vt:color><a:schemeClr val='phClr'/></vt:color></vt:fontProps></vt:fontStyles>
  </vt:fontStylesGroup></a:ext>
  <a:ext><vt:variationStyleSchemeLst>
    <vt:variationStyleScheme><vt:varStyle fillIdx='1' lineIdx='1' effectIdx='1' fontIdx='1'/><vt:varStyle fillIdx='3' lineIdx='2' effectIdx='1' fontIdx='2'/></vt:variationStyleScheme>
    <vt:variationStyleScheme><vt:varStyle fillIdx='3' lineIdx='2' effectIdx='1' fontIdx='2'/></vt:variationStyleScheme>
  </vt:variationStyleSchemeLst></a:ext>
  <a:ext><vt:fmtSchemeEx><vt:schemeID schemeEnum='33' schemeGUID='x'/></vt:fmtSchemeEx></a:ext>
  <a:ext><vt:fmtConnectorSchemeEx><vt:schemeID schemeEnum='33' schemeGUID='x'/></vt:fmtConnectorSchemeEx></a:ext>
</a:extLst>
</a:themeElements></a:theme>";

const BLUE: Color = [0x5B, 0x9B, 0xD5, 255];
/// Three quarters and half of its light. Visio writes the same numbers.
const DARKER: Color = [0x4F, 0x88, 0xBB, 255];
const DARKEST: Color = [0x41, 0x71, 0x9C, 255];

/// A page, a group or a shape with the theme.
const IN_THEME: Cells = &[
    ("ColorSchemeIndex", "33"),
    ("EffectSchemeIndex", "33"),
    ("ConnectorSchemeIndex", "33"),
    ("FontSchemeIndex", "33"),
];
/// The style sheets that everything here is based on, as Visio has them.
fn styles() -> String {
    let plain = cells(&[
        ("LineWeight", "0.01041666666666667"),
        ("LineColor", "0"),
        ("LinePattern", "1"),
        ("FillForegnd", "1"),
        ("FillPattern", "1"),
        ("FillGradientEnabled", "0"),
        ("BeginArrow", "0"),
        ("EndArrow", "0"),
    ]);
    let themed = [
        "LineWeight",
        "LineCap",
        "LineColor",
        "LinePattern",
        "Rounding",
        "BeginArrow",
        "EndArrow",
        "EndArrowSize",
        "FillForegnd",
        "FillPattern",
        "FillGradientEnabled",
        "FillGradientDir",
        "FillGradientAngle",
    ]
    .map(|name| (name, "Themed"));
    let stops: String = (0..10)
        .map(|at| {
            let stop = ["GradientStopColor", "GradientStopPosition"].map(|name| (name, "Themed"));
            format!("<Row IX='{at}'>{}</Row>", cells(&stop))
        })
        .collect();
    let letters = ["Color", "Style", "Font", "ComplexScriptFont"].map(|name| (name, "Themed"));
    let letters = cells(&letters);
    let base = "LineStyle='0' FillStyle='0' TextStyle='0'";
    let next = "LineStyle='6' FillStyle='6' TextStyle='6'";
    format!(
        "<StyleSheet ID='0' NameU='No Style'>{plain}</StyleSheet>
        <StyleSheet ID='6' NameU='Theme' {base}>{}<Section N='FillGradient'>{stops}</Section><Section N='Character'><Row IX='0'>{letters}</Row></Section></StyleSheet>
        <StyleSheet ID='7' NameU='Connector' {next}/>",
        cells(&themed)
    )
}
fn drawing(sheet: Cells, shapes: &str) -> Drawing {
    let size = cells(&[("PageWidth", "10"), ("PageHeight", "10")]);
    let sheet = size + &cells(sheet);
    let mut drawing = Drawing::default().page("ID='0' Name='Plan'", &sheet, shapes);
    drawing.styles = styles();
    drawing.theme = THEME.into();
    drawing
}
fn items(drawing: &Drawing) -> Vec<Item> {
    let doc = parse(&drawing.write()).unwrap();
    assert_eq!(doc.unshown, [], "something is left out");
    doc.pages[0].items.clone()
}
/// A box of 2 by 1 inches in the middle of the page, from pixel 384, 432 to
/// 576, 528.
fn themed_box(own: Cells, more: &str) -> String {
    shape(
        "ID='1' LineStyle='6' FillStyle='6' TextStyle='6'",
        (5., 5.),
        (2., 1.),
        &(cells(own) + &outline(0, &[], BOX) + more),
    )
}
fn first(items: &[Item]) -> &Shape {
    items
        .iter()
        .find_map(|item| match item {
            Item::Shape(shape) => Some(shape),
            _ => None,
        })
        .unwrap()
}
fn drawn(sheet: Cells, own: Cells) -> Shape {
    first(&items(&drawing(sheet, &themed_box(own, "")))).clone()
}
fn written(sheet: Cells, own: Cells) -> TextBox {
    let items = items(&drawing(sheet, &themed_box(own, "<Text>Order</Text>")));
    let found = items.iter().find_map(|item| match item {
        Item::Text(text) => Some(text.clone()),
        _ => None,
    });
    found.unwrap()
}
fn near(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).hypot(a.1 - b.1) < 0.05
}

#[test]
fn each_number_of_a_quick_style_has_its_color() {
    for (number, color) in [
        ("0", [16, 16, 16, 255]),
        ("1", [254, 255, 255, 255]),
        ("2", BLUE),
        ("3", [0x0F, 0x76, 0x6E, 255]),
        ("7", [0x15, 0x80, 0x3D, 255]),
        ("8", [255; 4]),
        ("100", [0x11, 0, 0, 255]),
        ("102", [0x33, 0, 0, 255]),
    ] {
        let own = [
            ("QuickStyleFillColor", number),
            ("QuickStyleFillMatrix", "1"),
        ];
        let fill = drawn(IN_THEME, &own).fill;
        assert_eq!(fill, Some(Fill::Solid(color)), "{number}");
    }
    // The second variant of the page has one color for all of them.
    let sheet = [IN_THEME, &[("VariationColorIndex", "1")]].concat();
    let own = [
        ("QuickStyleFillColor", "101"),
        ("QuickStyleFillMatrix", "1"),
    ];
    let fill = drawn(&sheet, &own).fill;
    assert_eq!(fill, Some(Fill::Solid([0, 0x11, 0, 255])));
}

#[test]
fn a_look_changes_the_color_and_a_variant_picks_the_look() {
    let fill = |sheet: Cells, matrix: &str| {
        let own = [
            ("QuickStyleFillColor", "2"),
            ("QuickStyleFillMatrix", matrix),
        ];
        drawn(sheet, &own).fill
    };
    assert_eq!(fill(IN_THEME, "1"), Some(Fill::Solid(BLUE)));
    assert_eq!(fill(IN_THEME, "3"), Some(Fill::Solid(DARKER)));
    assert_eq!(fill(IN_THEME, "4"), None);
    assert_eq!(fill(IN_THEME, "100"), Some(Fill::Solid(BLUE)));
    assert_eq!(fill(IN_THEME, "101"), Some(Fill::Solid(DARKER)));
    let other = [IN_THEME, &[("VariationStyleIndex", "1")]].concat();
    assert_eq!(fill(&other, "100"), Some(Fill::Solid(DARKER)));
}

#[test]
fn a_text_has_the_font_of_its_theme() {
    let text = |sheet: Cells, own: &str, words: &str| {
        let more =
            format!("<Section N='Character'><Row IX='0'>{own}</Row></Section><Text>{words}</Text>");
        let items = items(&drawing(sheet, &themed_box(&[], &more)));
        let found = items.iter().find_map(|item| match item {
            Item::Text(text) => Some(text.clone()),
            _ => None,
        });
        found.unwrap()
    };
    assert_eq!(text(IN_THEME, "", "Order").font, "Arial");
    assert_eq!(text(IN_THEME, "", "طلب").font, "Times New Roman");
    let named = cells(&[("Font", "+mj-lt"), ("ComplexScriptFont", "+mn-cs")]);
    assert_eq!(text(IN_THEME, &named, "Order").font, "Cambria");
    assert_eq!(text(IN_THEME, &named, "طلب").font, "Times New Roman");
    let both = text(IN_THEME, "", "Order طلب");
    let fonts: Vec<_> = both.runs.iter().map(|r| r.font.as_deref()).collect();
    assert_eq!(both.font, "Arial");
    assert_eq!(fonts, [None, Some("Times New Roman")]);
    // A font of its own stays, and no theme has no font.
    let own = cells(&[("Font", "Cambria")]);
    assert_eq!(text(IN_THEME, &own, "Order").font, "Cambria");
    assert_eq!(text(&[], "", "Order").font, "");
}

#[test]
fn words_in_the_color_of_the_theme_stand_beside_others() {
    let rows = "<Section N='Character'><Row IX='0'><Cell N='Color' V='#123456'/></Row><Row IX='1'/></Section>";
    let more = format!("{rows}<Text><cp IX='0'/>One <cp IX='1'/>two</Text>");
    let own = [("QuickStyleFontColor", "2"), ("QuickStyleFontMatrix", "2")];
    let items = items(&drawing(IN_THEME, &themed_box(&own, &more)));
    let text = items.iter().find_map(|item| match item {
        Item::Text(text) => Some(text),
        _ => None,
    });
    let text = text.unwrap();
    assert_eq!(text.color, [0x12, 0x34, 0x56, 255]);
    let colors: Vec<_> = text.runs.iter().map(|r| r.color).collect();
    assert_eq!(colors.len(), 2);
    assert!(colors[0].is_none() && colors[1].is_some(), "{colors:?}");
}

#[test]
fn what_a_shape_says_itself_stays() {
    let own = [
        ("FillForegnd", "#123456"),
        ("LineColor", "2"),
        ("LineWeight", "0.03125"),
        ("QuickStyleFillColor", "2"),
        ("QuickStyleFillMatrix", "1"),
    ];
    let shape = drawn(IN_THEME, &own);
    assert_eq!(shape.fill, Some(Fill::Solid([0x12, 0x34, 0x56, 255])));
    let stroke = shape.stroke.unwrap();
    assert_eq!((stroke.color, stroke.width), ([255, 0, 0, 255], 3.));
}

#[test]
fn a_group_gives_its_theme_to_the_shapes_in_it() {
    let quick: Cells = &[("QuickStyleFillColor", "2"), ("QuickStyleFillMatrix", "1")];
    let fill = |page: Cells, group: Cells, own: Cells| {
        let inside = themed_box(&[quick, own].concat(), "");
        let group = shape(
            "ID='9' Type='Group'",
            (5., 5.),
            (10., 10.),
            &format!("{}<Shapes>{inside}</Shapes>", cells(group)),
        );
        let items = items(&drawing(page, &group));
        first(&items).fill.clone()
    };
    let outside: Cells = &[
        ("ColorSchemeIndex", "65534"),
        ("EffectSchemeIndex", "65534"),
    ];
    let none: Cells = &[("ColorSchemeIndex", "0"), ("EffectSchemeIndex", "0")];
    let (blue, white) = (Some(Fill::Solid(BLUE)), Some(Fill::Solid([255; 4])));
    assert_eq!(fill(&[], IN_THEME, &[]), blue);
    assert_eq!(fill(&[], IN_THEME, outside), blue);
    assert_eq!(fill(IN_THEME, outside, outside), blue);
    assert_eq!(fill(IN_THEME, &[], none), white);
    assert_eq!(fill(&[], &[], &[]), white);
}

#[test]
fn lines_take_their_look_too() {
    let own = [
        ("QuickStyleLineColor", "2"),
        ("QuickStyleLineMatrix", "1"),
        ("QuickStyleFillMatrix", "1"),
    ];
    let stroke = drawn(IN_THEME, &own).stroke.unwrap();
    assert_eq!(stroke.color, DARKEST);
    assert_eq!(stroke.cap, LineCap::Round);
    assert_eq!(stroke.join, LineJoin::Bevel);
    for (code, cap) in [
        ("0", LineCap::Round),
        ("1", LineCap::Butt),
        ("2", LineCap::Square),
    ] {
        let mut local = own.to_vec();
        local.push(("LineCap", code));
        assert_eq!(drawn(IN_THEME, &local).stroke.unwrap().cap, cap);
    }
    assert!((stroke.width - 4. / 3.).abs() < 0.001, "{}", stroke.width);
    assert!(stroke.dash.is_empty());

    let own = [("QuickStyleLineColor", "2"), ("QuickStyleLineMatrix", "2")];
    let shape = drawn(IN_THEME, &own);
    let stroke = shape.stroke.unwrap();
    assert_eq!(stroke.color, BLUE);
    assert_eq!(stroke.dash.len(), 2);
    assert!(stroke.dash[0] > stroke.dash[1]);
    // Its corners are round.
    let corner = usvg::tiny_skia_path::Point::from_xy(384., 432.);
    assert!(shape.path.points().iter().all(|p| *p != corner));

    let own = [("QuickStyleLineColor", "2"), ("QuickStyleLineMatrix", "3")];
    assert_eq!(drawn(IN_THEME, &own).stroke, None);
}

/// A line from one side of the page to the other.
fn line(style: u32, own: Cells) -> Stroke {
    let ends = cells(&[
        ("BeginX", "3"),
        ("BeginY", "5"),
        ("EndX", "7"),
        ("EndY", "5"),
        ("QuickStyleLineColor", "2"),
        ("QuickStyleLineMatrix", "1"),
    ]);
    let rows = [("MoveTo", &["0", "0"][..]), ("LineTo", &["4", "0"][..])];
    let xml = shape(
        &format!("ID='1' LineStyle='{style}' FillStyle='6' TextStyle='6'"),
        (5., 5.),
        (4., 0.),
        &(ends + &cells(own) + &outline(0, &[("NoFill", "1")], &rows)),
    );
    let items = items(&drawing(IN_THEME, &xml));
    let found = items.iter().find_map(|item| match item {
        Item::Connector { stroke, .. } => Some(stroke.clone()),
        _ => None,
    });
    found.unwrap()
}

#[test]
fn connectors_have_looks_of_their_own() {
    let connector = line(7, &[]);
    assert_eq!((connector.color, connector.width), (BLUE, 4.));
    assert!(connector.end_arrow && !connector.start_arrow);
    assert_eq!(connector.end_kind, Arrow::Classic);
    assert_eq!(connector.end_size, Some(12.));
    let shape = line(6, &[]);
    assert_eq!(shape.color, DARKEST);
    assert!(!shape.end_arrow);
    // The cell for it counts more than the style sheet.
    assert_eq!(line(6, &[("QuickStyleType", "3")]), connector);
    assert_eq!(line(7, &[("QuickStyleType", "2")]), shape);
}

#[test]
fn arrowheads_and_dashes_look_as_in_visio() {
    for (number, kind, fill) in [
        ("1", Arrow::Open, false),
        ("4", Arrow::Triangle, true),
        ("5", Arrow::Classic, true),
        ("10", Arrow::Oval, true),
        ("20", Arrow::Oval, false),
        ("22", Arrow::Diamond, false),
        ("29", Arrow::ErZeroToMany, true),
    ] {
        let own = [("BeginArrow", number), ("EndArrow", "0")];
        let stroke = line(7, &own);
        assert!(stroke.start_arrow && !stroke.end_arrow);
        assert_eq!((stroke.start_kind, stroke.start_fill), (kind, fill));
    }
    let dashes = |number: &str| line(7, &[("LinePattern", number)]).dash.len();
    assert_eq!(["1", "2", "3", "4", "5"].map(dashes), [0, 2, 2, 4, 6]);
}

#[test]
fn text_takes_its_color_and_stays_readable() {
    let text = |matrix: &str, more: Cells| {
        let own = [
            ("QuickStyleFontColor", "2"),
            ("QuickStyleFontMatrix", matrix),
            ("QuickStyleFillColor", "2"),
            ("QuickStyleFillMatrix", "3"),
        ];
        written(IN_THEME, &[&own[..], more].concat())
    };
    let light = text("1", &[]);
    assert_eq!((light.color, light.bold), ([254, 255, 255, 255], false));
    let bold = text("2", &[]);
    assert_eq!((bold.color, bold.bold), (BLUE, true));
    // White letters without a fill: the shape asks for a color that can be
    // read on the page, and its fill is the one that stands out most.
    let bare = [("FillPattern", "0"), ("QuickStyleVariation", "2")];
    let changed = text("1", &bare).color;
    assert_ne!(changed, light.color);
    let [r, g, b, _] = changed.map(u32::from);
    assert!(r + g + b < 3 * 200, "{changed:?}");
}

fn linear(shape: &Shape) -> ((f32, f32), (f32, f32), Vec<Color>) {
    match &shape.fill {
        Some(Fill::Linear { start, end, stops }) => (
            *start,
            *end,
            stops.iter().map(|(_, color)| *color).collect(),
        ),
        other => panic!("no gradient: {other:?}"),
    }
}

#[test]
fn gradients_go_the_way_that_the_file_says() {
    // From the theme: down, and half as light at the end.
    let own = [("QuickStyleFillColor", "2"), ("QuickStyleFillMatrix", "2")];
    let (start, end, colors) = linear(&drawn(IN_THEME, &own));
    assert!(near(start, (480., 432.)) && near(end, (480., 528.)));
    assert_eq!(colors, [BLUE, DARKEST]);

    let stops = "<Section N='FillGradient'>
        <Row IX='0'><Cell N='GradientStopColor' V='#110000'/><Cell N='GradientStopPosition' V='0'/></Row>
        <Row IX='1'><Cell N='GradientStopColor' V='#220000'/><Cell N='GradientStopPosition' V='0.25'/></Row>
        <Row IX='2'><Cell N='GradientStopColor' V='#330000'/><Cell N='GradientStopPosition' V='1'/></Row>
        </Section>";
    let own_stops = |way: Cells| {
        let on: Cells = &[("FillGradientEnabled", "1")];
        let xml = themed_box(&[on, way].concat(), stops);
        first(&items(&drawing(&[], &xml))).clone()
    };
    // To the right, and clockwise from there.
    let right = own_stops(&[("FillGradientDir", "0"), ("FillGradientAngle", "0")]);
    let (start, end, colors) = linear(&right);
    assert!(near(start, (384., 480.)) && near(end, (576., 480.)));
    assert_eq!(colors.len(), 3);
    let down = own_stops(&[
        ("FillGradientDir", "0"),
        ("FillGradientAngle", "1.5707963267949"),
    ]);
    let (start, end, _) = linear(&down);
    assert!(near(start, (480., 432.)) && near(end, (480., 528.)));
    // Around the middle, and around the top left corner.
    for (number, middle, wide) in [("3", (480., 480.), 107.33), ("7", (384., 432.), 214.66)] {
        let shape = own_stops(&[("FillGradientDir", number)]);
        let Some(Fill::Radial { center, radius, .. }) = shape.fill else {
            panic!("not round: {:?}", shape.fill);
        };
        assert!(near(center, middle), "{number}: {center:?}");
        assert!((radius - wide).abs() < 0.1, "{number}: {radius}");
    }
}

#[test]
fn old_fill_patterns_can_be_gradients() {
    let own = |pattern| {
        [
            ("FillPattern", pattern),
            ("FillGradientEnabled", "0"),
            ("FillForegnd", "#110000"),
            ("FillBkgnd", "#330000"),
        ]
    };
    let (front, back) = ([0x11, 0, 0, 255], [0x33, 0, 0, 255]);
    let (start, end, colors) = linear(&drawn(&[], &own("28")));
    assert!(near(start, (480., 432.)) && near(end, (480., 528.)));
    assert_eq!(colors, [front, back]);
    let (_, _, colors) = linear(&drawn(&[], &own("26")));
    assert_eq!(colors, [back, front, back]);
}

#[test]
fn a_theme_that_is_not_there_is_named_once() {
    let own = [("QuickStyleFillColor", "2"), ("QuickStyleFillMatrix", "1")];
    let two = themed_box(&own, "") + &themed_box(&own, "");
    let mut drawing = drawing(IN_THEME, &two);
    let missing = Unshown {
        page: 0,
        part: Part::Theme,
        name: String::new(),
    };
    let other = THEME.replace("schemeEnum='33'", "schemeEnum='34'");
    for theme in ["", "<a:theme", "<theme/>", other.as_str()] {
        drawing.theme = theme.into();
        let doc = parse(&drawing.write()).unwrap();
        assert_eq!(doc.unshown, std::slice::from_ref(&missing), "{theme:.40}");
        assert_eq!(doc.pages[0].items.len(), 2);
        let fill = &first(&doc.pages[0].items).fill;
        assert_eq!(*fill, Some(Fill::Solid([255; 4])));
    }
    // One without a number can only be the right one.
    drawing.theme = THEME.replace("schemeEnum='33'", "");
    assert_eq!(first(&items(&drawing)).fill, Some(Fill::Solid(BLUE)));
}

const FIRST_FILL: &str = "<a:solidFill><a:schemeClr val='phClr'/></a:solidFill>";
const FIRST_LINE: &str = "<a:ln cap='rnd' w='12700'><a:solidFill><a:schemeClr val='phClr'><a:shade val='50000'/></a:schemeClr></a:solidFill><a:bevel/></a:ln>";
/// The items of a drawing with one box, for another theme.
fn with_theme(theme: &str, own: Cells, more: &str) -> Document {
    let mut drawing = drawing(IN_THEME, &themed_box(own, more));
    assert_ne!(theme, THEME);
    drawing.theme = theme.into();
    parse(&drawing.write()).unwrap()
}
fn text_color(doc: &Document) -> Color {
    let found = doc.pages[0].items.iter().find_map(|item| match item {
        Item::Text(text) => Some(text.color),
        _ => None,
    });
    found.unwrap()
}

#[test]
fn a_look_that_cannot_be_read_leaves_the_shape_its_color() {
    let own = [
        ("QuickStyleFillColor", "2"),
        ("QuickStyleFillMatrix", "1"),
        ("QuickStyleLineColor", "2"),
        ("QuickStyleLineMatrix", "1"),
    ];
    let black = [0, 0, 0, 255];
    for (look, color) in [
        ("<a:blipFill/>", BLUE),
        ("<a:gradFill/>", BLUE),
        ("<a:gradFill><a:gsLst/></a:gradFill>", BLUE),
        ("<a:solidFill/>", BLUE),
        ("<a:solidFill><a:srgbClr val='?'/></a:solidFill>", BLUE),
        ("<a:solidFill><a:prstClr val='black'/></a:solidFill>", black),
        (
            "<a:solidFill><a:scrgbClr r='0' g='0' b='0'/></a:solidFill>",
            black,
        ),
        (
            "<a:solidFill><a:hslClr hue='0' sat='0' lum='0'/></a:solidFill>",
            black,
        ),
    ] {
        let line = format!("<a:ln w='12700'>{look}</a:ln>");
        let theme = THEME.replacen(FIRST_FILL, look, 1);
        let theme = theme.replacen(FIRST_LINE, &line, 1);
        assert!(theme.contains(&line) && theme.matches(look).count() >= 2);
        let doc = with_theme(&theme, &own, "");
        let shape = first(&doc.pages[0].items);
        assert_eq!(shape.fill, Some(Fill::Solid(color)), "{look}");
        let stroke = shape.stroke.as_ref().map(|stroke| stroke.color);
        assert_eq!(stroke, Some(color), "{look}");
        assert_eq!(doc.unshown, [], "{look}");
    }
    // A line that does not say how it is filled, and a theme without looks.
    for theme in [
        THEME.replacen(FIRST_LINE, "<a:ln w='12700'/>", 1),
        THEME.replace("a:fmtScheme", "a:other"),
    ] {
        let doc = with_theme(&theme, &own, "");
        let shape = first(&doc.pages[0].items);
        assert_eq!(shape.fill, Some(Fill::Solid(BLUE)));
        assert_eq!(shape.stroke.as_ref().unwrap().color, BLUE);
    }
}

#[test]
fn a_hatched_look_is_between_its_colors() {
    let look = "<a:pattFill prst='pct50'><a:fgClr><a:prstClr val='black'/></a:fgClr><a:bgClr><a:prstClr val='white'/></a:bgClr></a:pattFill>";
    let own = [("QuickStyleFillColor", "2"), ("QuickStyleFillMatrix", "1")];
    let doc = with_theme(&THEME.replacen(FIRST_FILL, look, 1), &own, "");
    let fill = &first(&doc.pages[0].items).fill;
    assert_eq!(*fill, Some(Fill::Solid([127, 127, 127, 255])));
}

#[test]
fn a_hatched_look_with_a_number_has_that_pattern() {
    let look = "<a:pattFill prst='ltDnDiag'><a:fgClr><a:prstClr val='black'/></a:fgClr><a:bgClr><a:prstClr val='white'/></a:bgClr></a:pattFill>";
    let first = "<a:ext><vt:fmtConnectorScheme>";
    let pattern = "<a:ext><vt:fillStyles><vt:fillProps pattern='5'/></vt:fillStyles></a:ext>";
    let theme = THEME.replacen(FIRST_FILL, look, 1);
    let theme = theme.replacen(first, &format!("{pattern}{first}"), 1);
    let own = [
        ("QuickStyleFillColor", "2"),
        ("QuickStyleFillMatrix", "1"),
        ("FillBkgnd", "Themed"),
    ];
    let fill = |theme: &str| first_fill(&with_theme(theme, &own, ""));
    let hatch = |foreground| {
        Some(Fill::Hatch {
            foreground,
            background: [255; 4],
            tile: [0x10, 0x08, 0x04, 0x02, 0x01, 0x80, 0x40, 0x20],
        })
    };
    assert_eq!(fill(&theme), hatch([0, 0, 0, 255]));
    // A look with one color says nothing about the other one.
    assert_eq!(fill(&theme.replacen(look, FIRST_FILL, 1)), hatch(BLUE));
}
fn first_fill(doc: &Document) -> Option<Fill> {
    first(&doc.pages[0].items).fill.clone()
}

#[test]
fn a_shadow_comes_from_the_look_of_the_theme() {
    let end = "</a:lnStyleLst>\n</a:fmtScheme>";
    assert_eq!(THEME.matches(end).count(), 1);
    // A tenth of an inch down.
    let looks = "<a:effectStyleLst>
        <a:effectStyle><a:effectLst><a:outerShdw blurRad='0' dist='91440' dir='5400000'><a:schemeClr val='phClr'><a:alpha val='25000'/></a:schemeClr></a:outerShdw></a:effectLst></a:effectStyle>
        <a:effectStyle><a:effectLst/></a:effectStyle>
        </a:effectStyleLst>";
    let theme = THEME.replacen(end, &format!("</a:lnStyleLst>{looks}</a:fmtScheme>"), 1);
    let themed = [
        "ShdwPattern",
        "ShdwForegnd",
        "ShdwForegndTrans",
        "ShapeShdwType",
        "ShapeShdwOffsetX",
        "ShapeShdwOffsetY",
        "ShapeShdwScaleFactor",
        "ShapeShdwBlur",
    ]
    .map(|name| (name, "Themed"));
    let look = |theme: &str, matrix: &str, own: &[(&str, &str)]| {
        let quick = [
            ("QuickStyleShadowColor", "2"),
            ("QuickStyleEffectsMatrix", matrix),
        ];
        let themed = themed.iter().copied();
        let themed: Vec<_> = themed
            .filter(|(name, _)| own.iter().all(|(other, _)| name != other))
            .collect();
        let doc = with_theme(theme, &[&themed[..], &quick, own].concat(), "");
        doc.pages[0].items.clone()
    };
    let items = |theme: &str, matrix: &str| look(theme, matrix, &[]);
    // The first choice of the variant is this look too.
    for matrix in ["1", "100"] {
        let all = items(&theme, matrix);
        let [Item::Shadow(layers), Item::Shape(shape)] = &all[..] else {
            panic!("{matrix}: {all:?}")
        };
        let [Item::Shape(layer)] = &layers[..] else {
            panic!("{matrix}: {layers:?}")
        };
        let [r, g, b, _] = BLUE;
        assert_eq!(layer.fill, Some(Fill::Solid([r, g, b, 64])));
        let (a, b) = (layer.path.bounds(), shape.path.bounds());
        assert!(near((a.x(), a.y()), (b.x(), b.y() + 9.6)), "{a:?}");
    }
    assert_eq!(items(&theme, "2").len(), 1);
    assert_eq!(items(&theme, "0").len(), 1);
    // A shape can have one of its own and leave the other to the theme.
    let [r, g, b, _] = BLUE;
    for (own, color) in [
        (("ShdwForegnd", "#102030"), [0x10, 0x20, 0x30, 64]),
        (("ShdwForegndTrans", "0.2"), [r, g, b, 204]),
    ] {
        let all = look(&theme, "1", &[own]);
        let Item::Shadow(layers) = &all[0] else {
            panic!("{own:?}: {all:?}")
        };
        let Item::Shape(layer) = &layers[0] else {
            panic!("{own:?}: {layers:?}")
        };
        assert_eq!(layer.fill, Some(Fill::Solid(color)), "{own:?}");
    }
    // A theme that says nothing about shadows.
    let other = THEME.replace("Cambria", "Georgia");
    assert_eq!(items(&other, "1").len(), 1);
}

#[test]
fn a_text_without_a_color_fits_the_fill_of_the_theme() {
    let theme = THEME.replace("fontStylesGroup", "other");
    for (fill, light) in [("0", true), ("100", true), ("1", false), ("8", false)] {
        let own = [
            ("QuickStyleFillColor", fill),
            ("QuickStyleFillMatrix", "1"),
            ("QuickStyleFontMatrix", "1"),
        ];
        let doc = with_theme(&theme, &own, "<Text>Order</Text>");
        let sum: u32 = text_color(&doc)[..3].iter().map(|v| u32::from(*v)).sum();
        assert_eq!(sum > 3 * 128, light, "{fill}: {sum}");
        // Its own color is not known, and that is said.
        assert_eq!(doc.unshown.len(), 1);
        assert_eq!(doc.unshown[0].part, Part::Theme);
    }
}

#[test]
fn a_letter_look_that_cannot_be_read_keeps_its_place() {
    let first = "<vt:color><a:schemeClr val='lt1'/></vt:color>";
    let theme = THEME.replacen(first, "<vt:color><a:nothing/></vt:color>", 1);
    let color = |matrix: &str, number: &str| {
        let own = [
            ("QuickStyleFontColor", number),
            ("QuickStyleFontMatrix", matrix),
            ("FillForegnd", "#FFFFFF"),
        ];
        text_color(&with_theme(&theme, &own, "<Text>Order</Text>"))
    };
    assert_eq!(color("1", "3"), [0x0F, 0x76, 0x6E, 255]);
    assert_eq!(color("2", "2"), BLUE);
}

#[test]
fn a_text_that_gives_way_does_not_vanish_in_its_fill() {
    // The letters are as light as the page, and the fill stands out most.
    let own = [
        ("QuickStyleFontColor", "2"),
        ("QuickStyleFontMatrix", "1"),
        ("QuickStyleFillColor", "2"),
        ("QuickStyleFillMatrix", "3"),
        ("QuickStyleLineColor", "2"),
        ("QuickStyleLineMatrix", "2"),
        ("QuickStyleVariation", "2"),
    ];
    assert_eq!(drawn(IN_THEME, &own).fill, Some(Fill::Solid(DARKER)));
    let color = written(IN_THEME, &own).color;
    assert!(color[..3].iter().all(|v| *v < 64), "{color:?}");
    // Without the fill, its color is a good one.
    let bare = [&own[..], &[("FillPattern", "0")]].concat();
    assert_eq!(written(IN_THEME, &bare).color, DARKER);
}

#[test]
fn a_text_beside_its_shape_is_read_on_the_page() {
    let own = [
        ("QuickStyleFontColor", "2"),
        ("QuickStyleFontMatrix", "1"),
        ("QuickStyleFillColor", "3"),
        ("QuickStyleFillMatrix", "1"),
        ("QuickStyleLineColor", "3"),
        ("QuickStyleLineMatrix", "3"),
        ("QuickStyleVariation", "2"),
    ];
    let below = [&own[..], &[("TxtPinY", "-0.3"), ("TxtHeight", "0.4")]].concat();
    let teal = [0x0F, 0x76, 0x6E, 255];
    assert_eq!(written(IN_THEME, &below).color, teal);
    assert_eq!(written(IN_THEME, &own).color, [255; 4]);
    // The theme does not say how letters look.
    let theme = THEME.replace("fontStylesGroup", "other");
    let color = |own: Cells| text_color(&with_theme(&theme, own, "<Text>Order</Text>"));
    assert_eq!(color(&below), INK);
    assert_eq!(color(&own), [255; 4]);
}

#[test]
fn the_label_of_a_connector_is_read_on_the_page() {
    let own = cells(&[
        ("BeginX", "3"),
        ("BeginY", "5"),
        ("EndX", "7"),
        ("EndY", "5"),
        ("QuickStyleFillColor", "0"),
        ("QuickStyleFillMatrix", "1"),
        ("QuickStyleFontMatrix", "1"),
    ]);
    let color = |rows: &[(&str, &[&str])], size: (f64, f64)| {
        // Nothing says that it has no fill.
        let inner = own.clone() + &outline(0, &[], rows) + "<Text>Order</Text>";
        let head = "ID='1' LineStyle='7' FillStyle='7' TextStyle='7'";
        let mut drawing = drawing(IN_THEME, &shape(head, (5., 5.), size, &inner));
        drawing.theme = THEME.replace("fontStylesGroup", "other");
        text_color(&parse(&drawing.write()).unwrap())
    };
    let open = [("MoveTo", &["0", "0"][..]), ("LineTo", &["4", "0"][..])];
    assert_eq!(color(&open, (4., 0.)), INK);
    // An arrow that is a shape has a dark fill below its text.
    assert_eq!(color(BOX, (4., 1.)), [255; 4]);
}

#[test]
fn only_a_gradient_that_needs_the_missing_theme_names_it() {
    let line = ("LineColor", "#110000");
    let count = |own: Cells, more: &str| with_theme("", own, more).unshown.len();
    let stops = |last: &str| {
        format!(
            "<Section N='FillGradient'>
            <Row IX='0'><Cell N='GradientStopColor' V='#110000'/><Cell N='GradientStopPosition' V='0'/></Row>
            <Row IX='1'><Cell N='GradientStopColor' V='#220000'/><Cell N='GradientStopPosition' V='0.5'/></Row>
            <Row IX='2'><Cell N='GradientStopColor' V='{last}'/><Cell N='GradientStopPosition' V='1'/></Row>
            </Section>"
        )
    };
    let graded = [line, ("FillGradientEnabled", "1")];
    assert_eq!(count(&graded, &stops("#330000")), 0);
    assert_eq!(count(&graded, &stops("Themed")), 1);
    // The second color of an old gradient.
    let old = [line, ("FillPattern", "28"), ("FillForegnd", "#110000")];
    let own = [&old[..], &[("FillBkgnd", "#330000")]].concat();
    let themed = [&old[..], &[("FillBkgnd", "Themed")]].concat();
    assert_eq!(count(&own, ""), 0);
    assert_eq!(count(&themed, ""), 1);
}

#[test]
fn a_missing_theme_is_not_named_when_no_color_needs_it() {
    let own = [("FillForegnd", "#123456"), ("LineColor", "#110000")];
    let shape = |own: Cells, more: &str| with_theme("", own, more).unshown.len();
    assert_eq!(shape(&own, ""), 0);
    assert_eq!(shape(&own, "<Text> </Text>"), 0);
    assert_eq!(shape(&own, "<Text>Order</Text>"), 1);
    assert_eq!(shape(&own[..1], ""), 1);
    assert_eq!(shape(&own[1..], ""), 1);
    // What is not drawn needs no color.
    let line = [("FillForegnd", "#123456"), ("LinePattern", "0")];
    assert_eq!(shape(&line, ""), 0);
    let fill = [("FillPattern", "0"), ("LineColor", "#110000")];
    assert_eq!(shape(&fill, ""), 0);
}

#[test]
fn a_long_gradient_keeps_its_last_color() {
    let stop = |at: u32| (at, at * 100_000 / 11);
    let own_rows: String = (0..12)
        .map(stop)
        .map(|(at, place)| {
            let place = f64::from(place) / 100_000.;
            format!("<Row IX='{at}'><Cell N='GradientStopColor' V='#{at:02X}0000'/><Cell N='GradientStopPosition' V='{place}'/></Row>")
        })
        .collect();
    let section = format!("<Section N='FillGradient'>{own_rows}</Section>");
    let xml = themed_box(&[("FillGradientEnabled", "1")], &section);
    let (_, _, colors) = linear(first(&items(&drawing(&[], &xml))));
    assert_eq!((colors.len(), colors[11]), (12, [11, 0, 0, 255]));

    let theme_rows: String = (0..12)
        .map(stop)
        .map(|(at, place)| format!("<a:gs pos='{place}'><a:srgbClr val='{at:02X}0000'/></a:gs>"))
        .collect();
    let look = format!("<a:gradFill><a:gsLst>{theme_rows}</a:gsLst></a:gradFill>");
    let theme = THEME.replacen(FIRST_FILL, &look, 1);
    let own = [("QuickStyleFillColor", "2"), ("QuickStyleFillMatrix", "1")];
    let (_, _, colors) = linear(first(&with_theme(&theme, &own, "").pages[0].items));
    assert_eq!((colors.len(), colors[11]), (12, [11, 0, 0, 255]));
}

/// The colors that Visio has written into the file or shows in its preview.
#[test]
fn a_drawing_from_visio_has_the_colors_of_its_theme() {
    fn add(items: &[Item], shapes: &mut Vec<Shape>, texts: &mut Vec<(String, Color)>) {
        for item in items {
            match item {
                Item::Shape(shape) => shapes.push(shape.clone()),
                Item::Text(text) => texts.push((text.text.trim().into(), text.color)),
                Item::Group { items, .. } => add(items, shapes, texts),
                _ => {}
            }
        }
    }
    let doc = parse(include_bytes!("data/visio/title-and-star.vsdx")).unwrap();
    let (mut shapes, mut texts) = (vec![], vec![]);
    add(&doc.pages[0].items, &mut shapes, &mut texts);
    let looks: Vec<_> = shapes
        .iter()
        .map(|s| (s.fill.clone(), s.stroke.as_ref().map(|s| s.color)))
        .collect();
    let has = |fill: Color, line: Color| looks.contains(&(Some(Fill::Solid(fill)), Some(line)));
    assert!(has(BLUE, [0xC8, 0xC8, 0xC8, 255]), "the star: {looks:?}");
    assert!(has([255; 4], DARKEST), "the frame: {looks:?}");
    let headed = looks.iter().any(|l| l.0 == Some(Fill::Solid(DARKER)));
    assert!(headed, "the heading: {looks:?}");
    let color = |words: &str| texts.iter().find(|t| t.0.starts_with(words)).unwrap().1;
    assert_eq!(color("test"), [254, 255, 255, 255]);
    assert_eq!(color("This is a test"), BLUE);
    assert_eq!(color("Nothing fancy"), BLUE);
}
