// SPDX-License-Identifier: MPL-2.0
//! Writes Visio drawings for the tests. Nothing in them comes from another
//! file: every value is written here, so a test can compare against it.
#![allow(dead_code)]
use std::io::{Cursor, Write};

const MAIN: &str = "http://schemas.microsoft.com/office/visio/2012/main";
const LINKS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

pub fn zip(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(vec![]));
    for (name, data) in parts {
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file(*name, options).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// `N=V` for each cell, with a formula after a `|`.
pub fn cells(list: &[(&str, &str)]) -> String {
    list.iter()
        .map(|(name, value)| match value.split_once('|') {
            Some((v, f)) => format!("<Cell N='{name}' V='{v}' F='{f}'/>"),
            None => format!("<Cell N='{name}' V='{value}'/>"),
        })
        .collect()
}

pub fn row(kind: &str, at: usize, list: &[(&str, &str)]) -> String {
    format!("<Row T='{kind}' IX='{at}'>{}</Row>", cells(list))
}

/// An outline. Each row is its kind and its values, in the order X Y A B C D E.
pub fn outline(at: usize, flags: &[(&str, &str)], rows: &[(&str, &[&str])]) -> String {
    let rows: String = rows
        .iter()
        .enumerate()
        .map(|(i, (kind, values))| {
            let names = ["X", "Y", "A", "B", "C", "D", "E"];
            let list: Vec<_> = names.into_iter().zip(values.iter().copied()).collect();
            row(kind, i + 1, &list)
        })
        .collect();
    format!(
        "<Section N='Geometry' IX='{at}'>{}{rows}</Section>",
        cells(flags)
    )
}

/// `at` is where the middle of the shape is, `size` its width and height.
pub fn shape(head: &str, at: (f64, f64), size: (f64, f64), inner: &str) -> String {
    let (x, y, w, h) = (at.0, at.1, size.0, size.1);
    format!(
        "<Shape {head}><Cell N='PinX' V='{x}'/><Cell N='PinY' V='{y}'/><Cell N='Width' V='{w}'/><Cell N='Height' V='{h}'/><Cell N='LocPinX' V='{}' F='Width*0.5'/><Cell N='LocPinY' V='{}' F='Height*0.5'/>{inner}</Shape>",
        w / 2.,
        h / 2.
    )
}

pub fn relations(list: &[(&str, &str)]) -> String {
    let list: String = list
        .iter()
        .map(|(id, target)| {
            format!("<Relationship Id='{id}' Type='{LINKS}/part' Target='{target}'/>")
        })
        .collect();
    format!(
        "<Relationships xmlns='http://schemas.openxmlformats.org/package/2006/relationships'>{list}</Relationships>"
    )
}

/// A file that is put together part by part.
#[derive(Default)]
pub struct Drawing {
    pages: Vec<(String, String, String)>,
    masters: Vec<(u32, String)>,
    /// Document colors and font names.
    pub resources: String,
    /// The style sheets.
    pub styles: String,
    /// The part of the theme.
    pub theme: String,
    media: Vec<(String, Vec<u8>)>,
}

impl Drawing {
    /// `head` are attributes of the page, `sheet` what its own sheet says.
    pub fn page(mut self, head: &str, sheet: &str, shapes: &str) -> Self {
        self.pages.push((head.into(), sheet.into(), shapes.into()));
        self
    }
    pub fn master(mut self, id: u32, shapes: &str) -> Self {
        self.masters.push((id, shapes.into()));
        self
    }
    /// Every page and master links to it as `rId1`, `rId2` and so on.
    pub fn media(mut self, name: &str, data: &[u8]) -> Self {
        self.media.push((name.into(), data.into()));
        self
    }
    pub fn write(&self) -> Vec<u8> {
        let head = format!("xmlns='{MAIN}' xmlns:r='{LINKS}'");
        let mut parts: Vec<(String, Vec<u8>)> = vec![(
            "visio/document.xml".into(),
            format!(
                "<VisioDocument {head}>{}<StyleSheets>{}</StyleSheets></VisioDocument>",
                self.resources, self.styles
            )
            .into(),
        )];
        let media: Vec<_> = (1..).map(|i| format!("rId{i}")).zip(&self.media).collect();
        let media: Vec<_> = media
            .iter()
            .map(|(id, (name, _))| (id.clone(), format!("../media/{name}")))
            .collect();
        let media: Vec<_> = media
            .iter()
            .map(|(id, target)| (id.as_str(), target.as_str()))
            .collect();
        let media = relations(&media);
        let mut list = String::new();
        let mut links = vec![];
        // The last page is in the first part, so only the links tell the order.
        let count = self.pages.len();
        for (i, (attributes, sheet, shapes)) in self.pages.iter().enumerate() {
            let part = count - i;
            list += &format!(
                "<Page {attributes}><PageSheet>{sheet}</PageSheet><Rel r:id='rId{i}'/></Page>"
            );
            links.push((format!("rId{i}"), format!("page{part}.xml")));
            parts.push((
                format!("visio/pages/page{part}.xml"),
                format!("<PageContents {head}><Shapes>{shapes}</Shapes></PageContents>").into(),
            ));
            parts.push((
                format!("visio/pages/_rels/page{part}.xml.rels"),
                media.clone().into(),
            ));
        }
        let mut add_list = |folder: &str, tag: &str, list: String, links: &[(String, String)]| {
            let links: Vec<_> = links
                .iter()
                .map(|(a, b)| (a.as_str(), b.as_str()))
                .collect();
            parts.push((
                format!("visio/{folder}/{folder}.xml"),
                format!("<{tag} {head}>{list}</{tag}>").into(),
            ));
            parts.push((
                format!("visio/{folder}/_rels/{folder}.xml.rels"),
                relations(&links).into(),
            ));
        };
        add_list("pages", "Pages", list, &links);
        let (mut list, mut links) = (String::new(), vec![]);
        for (id, _) in &self.masters {
            list += &format!("<Master ID='{id}'><PageSheet/><Rel r:id='rId{id}'/></Master>");
            links.push((format!("rId{id}"), format!("master{id}.xml")));
        }
        add_list("masters", "Masters", list, &links);
        for (id, shapes) in &self.masters {
            parts.push((
                format!("visio/masters/master{id}.xml"),
                format!("<MasterContents {head}><Shapes>{shapes}</Shapes></MasterContents>").into(),
            ));
            parts.push((
                format!("visio/masters/_rels/master{id}.xml.rels"),
                media.clone().into(),
            ));
        }
        if !self.theme.is_empty() {
            let theme = self.theme.clone().into();
            parts.push(("visio/theme/theme1.xml".into(), theme));
        }
        for (name, data) in &self.media {
            parts.push((format!("visio/media/{name}"), data.clone()));
        }
        let parts: Vec<_> = parts
            .iter()
            .map(|(name, data)| (name.as_str(), data.as_slice()))
            .collect();
        zip(&parts)
    }
}

pub const BOX: &[(&str, &[&str])] = &[
    ("RelMoveTo", &["0", "0"]),
    ("RelLineTo", &["1", "0"]),
    ("RelLineTo", &["1", "1"]),
    ("RelLineTo", &["0", "1"]),
    ("RelLineTo", &["0", "0"]),
];

/// A line through these points of the page.
pub fn connector(head: &str, points: &[(f64, f64)], look: &str) -> String {
    let (a, b) = (points[0], points[points.len() - 1]);
    let ends = [
        ("BeginX", a.0),
        ("BeginY", a.1),
        ("EndX", b.0),
        ("EndY", b.1),
    ];
    let ends: String = ends
        .iter()
        .map(|(n, v)| format!("<Cell N='{n}' V='{v}'/>"))
        .collect();
    let rows: String = points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let kind = if i == 0 { "MoveTo" } else { "LineTo" };
            let (x, y) = ((p.0 - a.0).to_string(), (p.1 - a.1).to_string());
            row(kind, i + 1, &[("X", &x), ("Y", &y)])
        })
        .collect();
    format!(
        "<Shape {head} Type='Shape'><Cell N='PinX' V='{}'/><Cell N='PinY' V='{}'/><Cell N='LocPinX' V='0'/><Cell N='LocPinY' V='0'/><Cell N='Width' V='{}'/><Cell N='Height' V='{}'/>{ends}{look}<Section N='Geometry' IX='0'><Cell N='NoFill' V='1'/>{rows}</Section></Shape>",
        a.0,
        a.1,
        b.0 - a.0,
        b.1 - a.1,
    )
}

/// An order from the customer to the store: every kind of shape that a flow
/// chart has, a turned label, a group, a picture, and a part that is not shown.
pub fn sample(arabic: bool, photo: &[u8]) -> Vec<u8> {
    let word = |en: &'static str, ar: &'static str| if arabic { ar } else { en };
    let look = |fill: &str| {
        cells(&[
            ("FillForegnd", fill),
            ("LineColor", "#0E7490"),
            ("LineWeight", "0.0167"),
        ])
    };
    let fit = |inner: &str, fill: &str| {
        shape(
            "ID='5' Type='Shape'",
            (0.75, 0.5),
            (1.5, 1.),
            &(look(fill) + inner),
        )
    };
    let process = fit(&outline(0, &[], BOX), "#CFFAFE");
    let decision = fit(
        &outline(
            0,
            &[],
            &[
                ("RelMoveTo", &["0", "0.5"]),
                ("RelLineTo", &["0.5", "0"]),
                ("RelLineTo", &["1", "0.5"]),
                ("RelLineTo", &["0.5", "1"]),
                ("RelLineTo", &["0", "0.5"]),
            ],
        ),
        "#FEF9C3",
    );
    // A drum: its body, and the front edge of its lid.
    let store = fit(
        &(outline(
            0,
            &[],
            &[
                ("RelMoveTo", &["0", "0.85"]),
                ("RelLineTo", &["0", "0.15"]),
                ("RelEllipticalArcTo", &["1", "0.15", "0.5", "0", "0", "5"]),
                ("RelLineTo", &["1", "0.85"]),
                ("RelEllipticalArcTo", &["0", "0.85", "0.5", "1", "0", "5"]),
            ],
        ) + &outline(
            1,
            &[("NoFill", "1")],
            &[
                ("RelMoveTo", &["0", "0.85"]),
                ("RelEllipticalArcTo", &["1", "0.85", "0.5", "0.7", "0", "5"]),
            ],
        )),
        "#EDE9FE",
    );
    let paper = fit(
        &outline(
            0,
            &[],
            &[
                ("RelMoveTo", &["0", "0.12"]),
                ("RelCubBezTo", &["1", "0.12", "0.35", "-0.2", "0.65", "0.4"]),
                ("RelLineTo", &["1", "1"]),
                ("RelLineTo", &["0", "1"]),
                ("RelLineTo", &["0", "0.12"]),
            ],
        ),
        "#DCFCE7",
    );
    let direction = if arabic { "1" } else { "0" };
    let words = |text: &str| {
        format!(
            "<Section N='Character'><Row IX='0'>{}</Row></Section><Section N='Paragraph'><Row IX='0'>{}</Row></Section><Text>{text}\n</Text>",
            cells(&[("Size", "0.15"), ("Color", "#164E63")]),
            cells(&[("HorzAlign", "1"), ("Flags", direction)]),
        )
    };
    // Arabic drawings go from the right to the left.
    let across = |x: f64| if arabic { 10. - x } else { x };
    let at = |x: f64, y: f64| (across(x), y);
    let put = |id: u32, master: u32, x: f64, y: f64, text: &str| {
        let head = format!("ID='{id}' Type='Shape' Master='{master}'");
        let shadow = cells(&[
            ("ShdwPattern", "1"),
            ("ShdwForegnd", "#164E63"),
            ("ShdwForegndTrans", "0.65"),
            ("ShapeShdwType", "1"),
            ("ShapeShdwOffsetX", "0.03"),
            ("ShapeShdwOffsetY", "-0.05"),
            ("ShapeShdwBlur", "0.06"),
        ]);
        shape(&head, at(x, y), (1.7, 0.9), &(shadow + &words(text)))
    };
    let line = |id: u32, points: &[(f64, f64)]| {
        let points: Vec<_> = points.iter().map(|p| at(p.0, p.1)).collect();
        let look = cells(&[
            ("EndArrow", "4"),
            ("LineColor", "#475569"),
            ("LineWeight", "0.0167"),
        ]);
        connector(&format!("ID='{id}'"), &points, &look)
    };
    let picture = |head: &str, middle, size, data: &str| {
        let border = cells(&[("LineColor", "#0E7490"), ("LineWeight", "0.0104")]);
        let edge = outline(0, &[("NoFill", "1")], BOX);
        shape(head, middle, size, &(border + &edge + data))
    };
    let photo_data =
        "<ForeignData ForeignType='Bitmap' CompressionType='PNG'><Rel r:id='rId1'/></ForeignData>";
    let object = "<ForeignData ForeignType='Object'><Rel r:id='rId2'/></ForeignData>";
    let group = {
        let frame = look("#F0F9FF")
            + &outline(0, &[], BOX)
            + &cells(&[
                ("VerticalAlign", "0"),
                ("TopMargin", "0.08"),
                ("DisplayMode", "1"),
            ]);
        // Two parcels, one with rising lines and one with a wall of bricks.
        let child = |id: u32, x: f64, [front, back, pattern]: [&str; 3], angle: &str| {
            let place = (if arabic { 3. - x } else { x }, 0.6);
            let turn = cells(&[("Angle", angle)]);
            shape(
                &format!("ID='{id}' Type='Shape' Master='1'"),
                place,
                (0.8, 0.5),
                &(cells(&[
                    ("FillForegnd", front),
                    ("FillBkgnd", back),
                    ("FillPattern", pattern),
                ]) + &turn),
            )
        };
        let inside = child(21, 0.7, ["#38BDF8", "#E0F2FE", "22"], "0")
            + &child(22, 2.2, ["#0D9488", "#CCFBF1", "24"], "0.35");
        shape(
            "ID='20' Type='Group'",
            at(8., 1.6),
            (3., 1.5),
            &format!(
                "{frame}{}<Shapes>{inside}</Shapes>",
                words(word("Delivery", "التوصيل"))
            ),
        )
    };
    let turned = shape(
        "ID='30' Type='Shape'",
        at(0.45, 3.),
        (3., 0.4),
        &(cells(&[
            ("Angle", "1.5707963267948966"),
            ("LinePattern", "0"),
            ("FillPattern", "0"),
        ]) + &outline(0, &[], BOX)
            + &words(word("Orders this week", "طلبات هذا الأسبوع"))),
    );
    // Words with their own look, and a line that is read the other way.
    let note = {
        let (here, there) = if arabic { ("1", "0") } else { ("0", "1") };
        let letters = [
            [("Size", "0.17"), ("Color", "#155E75"), ("Style", "1")],
            [("Size", "0.13"), ("Color", "#164E63"), ("Style", "0")],
            [("Size", "0.13"), ("Color", "#0E7490"), ("Style", "5")],
        ];
        let lines = [
            [
                ("HorzAlign", if arabic { "2" } else { "0" }),
                ("Flags", here),
            ],
            [
                ("HorzAlign", if arabic { "0" } else { "2" }),
                ("Flags", there),
            ],
        ];
        let rows = |list: &[String]| -> String {
            let rows = list.iter().enumerate();
            rows.map(|(at, row)| format!("<Row IX='{at}'>{row}</Row>"))
                .collect()
        };
        let text = word(
            "<cp IX='0'/><pp IX='0'/>Paid orders\n<cp IX='1'/>leave the store <cp IX='2'/>the same day<cp IX='1'/>.\n<pp IX='1'/>التوصيل في اليوم نفسه",
            "<cp IX='0'/><pp IX='0'/>الطلبات المدفوعة\n<cp IX='1'/>تخرج من المستودع <cp IX='2'/>في اليوم نفسه<cp IX='1'/>.\n<pp IX='1'/>Same-day delivery",
        );
        let words = format!(
            "<Section N='Character'>{}</Section><Section N='Paragraph'>{}</Section><Text>{text}\n</Text>",
            rows(&letters.map(|row| cells(&row))),
            rows(&lines.map(|row| cells(&row))),
        );
        let room = cells(&[("LeftMargin", "0.12"), ("RightMargin", "0.12")]);
        let inner = look("#ECFEFF") + &room + &outline(0, &[], BOX) + &words;
        shape("ID='50' Type='Shape'", at(8., 3.4), (2.9, 0.95), &inner)
    };
    let shapes = [
        turned,
        note,
        put(1, 1, 2., 5., word("Order", "الطلب")),
        put(2, 2, 5., 5., word("Paid?", "مدفوع؟")),
        put(3, 4, 8., 5., word("Invoice", "الفاتورة")),
        put(4, 3, 5., 3., word("Store", "المستودع")),
        line(10, &[(2.85, 5.), (4.15, 5.)]),
        line(11, &[(5.85, 5.), (7.15, 5.)]),
        line(12, &[(5., 4.55), (5., 3.45)]),
        line(13, &[(5., 2.55), (5., 1.6), (6.5, 1.6)]),
        group,
        picture(
            "ID='40' Type='Foreign'",
            at(2.1, 2.9),
            (1.8, 1.2),
            photo_data,
        ),
        picture(
            &format!(
                "ID='41' Type='Foreign' Name='{}'",
                word("Budget", "الميزانية")
            ),
            at(2.1, 1.2),
            (1.8, 1.),
            object,
        ),
    ];
    Drawing::default()
        .master(1, &process)
        .master(2, &decision)
        .master(3, &store)
        .master(4, &paper)
        .media("photo.png", photo)
        .page(
            &format!("ID='0' Name='{}'", word("Orders", "الطلبات")),
            &cells(&[("PageWidth", "10"), ("PageHeight", "6")]),
            &shapes.concat(),
        )
        .write()
}

/// The colors and the looks of the network below. They are written for it.
const NETWORK_THEME: &str = "<a:theme xmlns:a='a' xmlns:vt='vt'><a:themeElements>
<a:clrScheme name='Network'>
  <a:dk1><a:srgbClr val='1E293B'/></a:dk1><a:lt1><a:srgbClr val='FFFFFF'/></a:lt1>
  <a:dk2><a:srgbClr val='164E63'/></a:dk2><a:lt2><a:srgbClr val='E2E8F0'/></a:lt2>
  <a:accent1><a:srgbClr val='0E7490'/></a:accent1><a:accent2><a:srgbClr val='155E75'/></a:accent2>
  <a:accent3><a:srgbClr val='0F766E'/></a:accent3><a:accent4><a:srgbClr val='475569'/></a:accent4>
  <a:accent5><a:srgbClr val='115E59'/></a:accent5><a:accent6><a:srgbClr val='334155'/></a:accent6>
  <a:extLst>
    <a:ext><vt:bkgnd><a:srgbClr val='FFFFFF'/></vt:bkgnd></a:ext>
    <a:ext><vt:schemeID schemeEnum='60' schemeGUID='network'/></a:ext>
  </a:extLst>
</a:clrScheme>
<a:fmtScheme name='Network'>
  <a:fillStyleLst>
    <a:solidFill><a:schemeClr val='phClr'/></a:solidFill>
    <a:gradFill><a:gsLst><a:gs pos='0'><a:schemeClr val='phClr'/></a:gs><a:gs pos='100000'><a:schemeClr val='phClr'><a:shade val='55000'/></a:schemeClr></a:gs></a:gsLst><a:lin ang='5400000' scaled='0'/></a:gradFill>
  </a:fillStyleLst>
  <a:lnStyleLst>
    <a:ln w='13970'><a:solidFill><a:schemeClr val='lt1'/></a:solidFill></a:ln>
    <a:ln w='12700'><a:solidFill><a:schemeClr val='phClr'/></a:solidFill><a:prstDash val='dash'/></a:ln>
  </a:lnStyleLst>
</a:fmtScheme>
<a:extLst>
  <a:ext><vt:fmtConnectorScheme><a:lnStyleLst>
    <a:ln w='19050'><a:solidFill><a:schemeClr val='phClr'/></a:solidFill></a:ln>
    <a:ln w='19050'><a:solidFill><a:schemeClr val='phClr'/></a:solidFill><a:prstDash val='dash'/></a:ln>
  </a:lnStyleLst></vt:fmtConnectorScheme></a:ext>
  <a:ext><vt:fmtSchemeEx><vt:schemeID schemeEnum='60' schemeGUID='network'/></vt:fmtSchemeEx></a:ext>
  <a:ext><vt:fmtConnectorSchemeEx><vt:schemeID schemeEnum='60' schemeGUID='network'/></vt:fmtConnectorSchemeEx></a:ext>
</a:extLst>
</a:themeElements></a:theme>";

type Point = (f64, f64);

/// The lines of a small sign, in a square from 0 to 1 with 0 at its bottom.
fn sign(kind: &str) -> Vec<Vec<Point>> {
    // A part of an ellipse, from one angle to another in degrees.
    let arc = |(x, y): Point, (w, h): Point, from: f64, to: f64| -> Vec<Point> {
        let at = |step: i32| (from + (to - from) * f64::from(step) / 32.).to_radians();
        let points = (0..=32).map(at);
        points.map(|a| (x + w * a.cos(), y + h * a.sin())).collect()
    };
    let frame = |a: Point, b: Point| vec![a, (b.0, a.1), b, (a.0, b.1), a];
    match kind {
        "wall" => vec![
            frame((0., 0.), (1., 1.)),
            vec![(0., 0.33), (1., 0.33)],
            vec![(0., 0.67), (1., 0.67)],
            vec![(0.5, 0.), (0.5, 0.33)],
            vec![(0.25, 0.33), (0.25, 0.67)],
            vec![(0.75, 0.33), (0.75, 0.67)],
            vec![(0.5, 0.67), (0.5, 1.)],
        ],
        "switch" => vec![
            vec![(0., 0.7), (1., 0.7)],
            vec![(0.78, 0.9), (1., 0.7), (0.78, 0.5)],
            vec![(1., 0.25), (0., 0.25)],
            vec![(0.22, 0.45), (0., 0.25), (0.22, 0.05)],
        ],
        "globe" => vec![
            arc((0.5, 0.5), (0.5, 0.5), 0., 360.),
            arc((0.5, 0.5), (0.2, 0.5), 0., 360.),
            vec![(0., 0.5), (1., 0.5)],
        ],
        "letter" => vec![
            frame((0., 0.14), (1., 0.86)),
            vec![(0., 0.86), (0.5, 0.42), (1., 0.86)],
        ],
        "folder" => vec![vec![
            (0., 0.1),
            (0., 0.88),
            (0.38, 0.88),
            (0.5, 0.72),
            (1., 0.72),
            (1., 0.1),
            (0., 0.1),
        ]],
        "drum" => {
            let mut body = vec![(0.08, 0.82)];
            body.extend(arc((0.5, 0.18), (0.42, 0.16), 180., 360.));
            body.push((0.92, 0.82));
            vec![arc((0.5, 0.82), (0.42, 0.16), 0., 360.), body]
        }
        "key" => vec![
            arc((0.24, 0.5), (0.24, 0.24), 0., 360.),
            vec![(0.48, 0.5), (1., 0.5), (1., 0.28)],
            vec![(0.78, 0.5), (0.78, 0.32)],
        ],
        "server" => vec![
            frame((0., 0.54), (1., 0.94)),
            frame((0., 0.06), (1., 0.46)),
            vec![(0.16, 0.74), (0.44, 0.74)],
            vec![(0.16, 0.26), (0.44, 0.26)],
        ],
        "screen" => vec![
            frame((0., 0.3), (1., 0.96)),
            vec![(0.5, 0.3), (0.5, 0.06)],
            vec![(0.24, 0.06), (0.76, 0.06)],
        ],
        "waves" => vec![
            arc((0.5, 0.12), (0.72, 0.72), 45., 135.),
            arc((0.5, 0.12), (0.46, 0.46), 45., 135.),
            arc((0.5, 0.12), (0.2, 0.2), 45., 135.),
            arc((0.5, 0.12), (0.03, 0.03), 0., 360.),
        ],
        "person" => {
            let mut body = arc((0.5, 0.04), (0.44, 0.4), 0., 180.);
            body.push(body[0]);
            vec![arc((0.5, 0.74), (0.21, 0.21), 0., 360.), body]
        }
        "building" => vec![
            frame((0.14, 0.), (0.86, 1.)),
            vec![(0.4, 0.), (0.4, 0.24), (0.6, 0.24), (0.6, 0.)],
            vec![(0.3, 0.78), (0.42, 0.78)],
            vec![(0.58, 0.78), (0.7, 0.78)],
            vec![(0.3, 0.5), (0.42, 0.5)],
            vec![(0.58, 0.5), (0.7, 0.5)],
        ],
        _ => panic!("no sign {kind}"),
    }
}

/// The network of a small office, as a drawing with a theme: the way in, the
/// public servers, the server room, the offices, and a branch that is reached
/// through a tunnel. The names and the addresses are made up. Most of it is dark
/// or empty, so it also makes a good picture on the dark page.
pub fn network(arabic: bool) -> Vec<u8> {
    // Half an inch is free on every side.
    const PAGE: Point = (12.8, 7.2);
    const CARD: Point = (1.7, 0.8);
    let word = |en: &'static str, ar: &'static str| if arabic { ar } else { en };
    // Arabic drawings go from the right to the left.
    let across = |x: f64, wide: f64| if arabic { wide - x } else { x };
    let at = |x: f64, y: f64| (across(x, PAGE.0), y);
    let (direction, side) = if arabic { ("1", "2") } else { ("0", "0") };
    let aligned = |text: &str, size: &str, color: &str, align: &str| {
        format!(
            "<Section N='Character'><Row IX='0'>{}</Row></Section><Section N='Paragraph'><Row IX='0'>{}</Row></Section><Text>{text}\n</Text>",
            cells(&[("Size", size), ("Color", color)]),
            cells(&[("HorzAlign", align), ("Flags", direction)]),
        )
    };
    let written = |text: &str, size: &str, color: &str| aligned(text, size, color, "1");
    let quick = |fill: &str, look: &str, line: &str, edge: &str| {
        cells(&[
            ("QuickStyleFillColor", fill),
            ("QuickStyleFillMatrix", look),
            ("QuickStyleLineColor", line),
            ("QuickStyleLineMatrix", edge),
        ])
    };
    let themed = "LineStyle='6' FillStyle='6' TextStyle='6'";
    // Straight lines from point to point, in parts of the shape.
    let lines = |section: usize, points: &[Point]| {
        let rows: Vec<_> = points
            .iter()
            .map(|p| [p.0, p.1].map(|v| format!("{v:.4}")))
            .collect();
        let rows: Vec<_> = rows
            .iter()
            .map(|p| [p[0].as_str(), p[1].as_str()])
            .collect();
        let rows: Vec<(&str, &[&str])> = rows
            .iter()
            .enumerate()
            .map(|(i, p)| (if i == 0 { "RelMoveTo" } else { "RelLineTo" }, &p[..]))
            .collect();
        outline(section, &[("NoFill", "1")], &rows)
    };
    let (rx, ry) = (0.09 / CARD.0, 0.09 / CARD.1);
    let [rx1, ry1, far_x, far_y] = [rx, ry, 1. - rx, 1. - ry].map(|v| format!("{v:.4}"));
    let (rx1, ry1, far_x, far_y) = (&*rx1, &*ry1, &*far_x, &*far_y);
    let body = outline(
        0,
        &[("NoLine", "1")],
        &[
            ("RelMoveTo", &[rx1, "0"]),
            ("RelLineTo", &[far_x, "0"]),
            ("RelQuadBezTo", &["1", ry1, "1", "0"]),
            ("RelLineTo", &["1", far_y]),
            ("RelQuadBezTo", &[far_x, "1", "1", "1"]),
            ("RelLineTo", &[rx1, "1"]),
            ("RelQuadBezTo", &["0", far_y, "0", "1"]),
            ("RelLineTo", &["0", ry1]),
            ("RelQuadBezTo", &[rx1, "0", "0", "0"]),
        ],
    );
    let middle = across(1.13, CARD.0).to_string();
    let room = cells(&[
        ("TxtPinX", &middle),
        ("TxtPinY", "0.4"),
        ("TxtWidth", "1.06"),
        ("TxtHeight", "0.8"),
        ("TxtLocPinX", "0.53"),
        ("TxtLocPinY", "0.4"),
    ]);
    let signs = [
        "wall", "switch", "globe", "letter", "folder", "drum", "key", "server", "screen", "waves",
        "person", "building",
    ];
    // A device: its sign beside its name and its address.
    let device = |kind: &str| {
        let sign: String = sign(kind)
            .iter()
            .enumerate()
            .map(|(i, line)| {
                let place = |p: &Point| {
                    let x = across(0.15 + p.0 * 0.38, CARD.0) / CARD.0;
                    (x, (0.21 + p.1 * 0.38) / CARD.1)
                };
                lines(i + 1, &line.iter().map(place).collect::<Vec<_>>())
            })
            .collect();
        let head = format!("ID='5' Type='Shape' {themed}");
        let inner = room.clone() + &body + &sign;
        shape(&head, (CARD.0 / 2., CARD.1 / 2.), CARD, &inner)
    };
    let mut drawing = Drawing::default();
    for (i, kind) in signs.iter().enumerate() {
        drawing = drawing.master(i as u32 + 1, &device(kind));
    }
    let master = |kind: &str| signs.iter().position(|sign| *sign == kind).unwrap() + 1;
    // Its color is one of the theme, and `look` 2 is the gradient.
    let card = |id: u32, kind: &str, place: Point, (color, look): (&str, &str), text: String| {
        let head = format!("ID='{id}' Type='Shape' Master='{}' {themed}", master(kind));
        let inner = quick(color, look, "1", "1") + &written(&text, "0.13", "#FFFFFF");
        shape(&head, place, CARD, &inner)
    };
    // A dashed frame with a title and devices in two columns.
    let zone = |id: u32, place: Point, size: Point, title: &str, inside: &[(&str, &str, &str)]| {
        let rows = inside.len().div_ceil(2);
        let cards: String = inside
            .iter()
            .enumerate()
            .map(|(i, (kind, name, address))| {
                let x = across(size.0 / 2. + [-0.92, 0.92][i % 2], size.0);
                let y = 0.62 + (rows - 1 - i / 2) as f64 * 1.15;
                let color = if id == 40 { "4" } else { "3" };
                let text = format!("{name}\n{address}");
                card(id + 1 + i as u32, kind, (x, y), (color, "1"), text)
            })
            .collect();
        let frame = quick("1", "1", "2", "2")
            + &outline(0, &[], BOX)
            + &cells(&[
                ("VerticalAlign", "0"),
                ("TopMargin", "0.09"),
                ("DisplayMode", "1"),
            ])
            + &written(title, "0.15", "#164E63");
        let head = format!("ID='{id}' Type='Group' {themed}");
        shape(
            &head,
            place,
            size,
            &format!("{frame}<Shapes>{cards}</Shapes>"),
        )
    };
    let link = |id: u32, points: &[Point], is_dashed: bool, both: bool| {
        let points: Vec<_> = points.iter().map(|p| at(p.0, p.1)).collect();
        let look = cells(&[
            ("QuickStyleLineColor", if is_dashed { "2" } else { "5" }),
            ("QuickStyleLineMatrix", if is_dashed { "2" } else { "1" }),
            ("BeginArrow", if both { "4" } else { "0" }),
            ("EndArrow", "4"),
        ]);
        let styles = "LineStyle='7' FillStyle='7' TextStyle='7'";
        connector(&format!("ID='{id}' {styles}"), &points, &look)
    };
    // A text that starts at a point: at its left, or at its right in Arabic.
    let note = |id: u32, start: Point, letters: &str, text: &str| {
        let size = (1.7, 0.36);
        let inner = cells(&[
            ("LinePattern", "0"),
            ("FillPattern", "0"),
            ("LeftMargin", "0"),
            ("RightMargin", "0"),
        ]) + &outline(0, &[], BOX)
            + &aligned(text, letters, "#164E63", side);
        let place = at(start.0 + size.0 / 2., start.1);
        shape(&format!("ID='{id}' Type='Shape'"), place, size, &inner)
    };
    let cloud = shape(
        &format!("ID='1' Type='Shape' {themed}"),
        at(1.41, 3.6),
        (1.9, 1.2),
        &(quick("5", "2", "1", "1")
            + &outline(
                0,
                &[("NoLine", "1")],
                &[
                    ("RelMoveTo", &["0.2", "0.12"]),
                    ("RelLineTo", &["0.8", "0.12"]),
                    (
                        "RelCubBezTo",
                        &["0.83", "0.62", "1.04", "0.12", "1.04", "0.6"],
                    ),
                    (
                        "RelCubBezTo",
                        &["0.58", "0.84", "0.84", "0.82", "0.7", "0.93"],
                    ),
                    (
                        "RelCubBezTo",
                        &["0.2", "0.64", "0.48", "1.06", "0.22", "0.98"],
                    ),
                    (
                        "RelCubBezTo",
                        &["0.2", "0.12", "-0.04", "0.64", "-0.04", "0.12"],
                    ),
                ],
            )
            + &written(word("Internet", "الإنترنت"), "0.15", "#FFFFFF")),
    );
    let strong = ("2", "2");
    let shapes = [
        note(
            2,
            (0.5, 6.62),
            "0.22",
            word("Office network", "شبكة المكتب"),
        ),
        link(10, &[(2.28, 3.6), (3.35, 3.6)], false, true),
        link(11, &[(5.05, 3.6), (6., 3.6)], false, true),
        link(12, &[(4.2, 4.), (4.2, 5.1)], false, false),
        link(13, &[(4.2, 3.2), (4.2, 1.3)], true, true),
        link(14, &[(6.85, 4.), (6.85, 5.325), (8.5, 5.325)], false, false),
        link(
            15,
            &[(6.85, 3.2), (6.85, 1.875), (8.5, 1.875)],
            false,
            false,
        ),
        cloud,
        card(
            3,
            "wall",
            at(4.2, 3.6),
            strong,
            word("Firewall\n10.0.0.1", "جدار الحماية\n10.0.0.1").into(),
        ),
        card(
            4,
            "switch",
            at(6.85, 3.6),
            strong,
            word("Core switch\n10.0.0.2", "المحوّل الرئيسي\n10.0.0.2").into(),
        ),
        card(
            6,
            "building",
            at(4.2, 0.9),
            ("4", "2"),
            word("Branch office\n10.1.0.0", "مكتب الفرع\n10.1.0.0").into(),
        ),
        zone(
            20,
            at(4.2, 5.9),
            (3.8, 1.6),
            word("Public servers", "الخوادم العامة"),
            &[
                ("globe", word("Website", "الموقع"), "10.0.10.10"),
                ("letter", word("Email", "البريد"), "10.0.10.11"),
            ],
        ),
        zone(
            30,
            at(10.4, 5.325),
            (3.8, 2.75),
            word("Server room", "غرفة الخوادم"),
            &[
                ("folder", word("Files", "الملفات"), "10.0.20.11"),
                ("drum", word("Database", "قاعدة البيانات"), "10.0.20.12"),
                ("key", word("Sign-in", "تسجيل الدخول"), "10.0.20.10"),
                ("server", word("Backup", "النسخ الاحتياطي"), "10.0.20.20"),
            ],
        ),
        zone(
            40,
            at(10.4, 1.875),
            (3.8, 2.75),
            word("Offices", "المكاتب"),
            &[
                ("screen", word("Floor 1", "الطابق الأول"), "VLAN 30"),
                ("screen", word("Floor 2", "الطابق الثاني"), "VLAN 40"),
                ("waves", word("Wi-Fi", "الشبكة اللاسلكية"), "VLAN 50"),
                ("person", word("Guests", "الضيوف"), "VLAN 60"),
            ],
        ),
        // Every night, from the database to the backup.
        link(16, &[(11.32, 5.32), (11.32, 4.97)], true, false),
        link(17, &[(0.5, 0.98), (1.2, 0.98)], false, false),
        note(7, (1.32, 0.98), "0.13", word("Wired link", "وصلة سلكية")),
        link(18, &[(0.5, 0.58), (1.2, 0.58)], true, false),
        note(
            8,
            (1.32, 0.58),
            "0.13",
            word("Tunnel, backup", "نفق أو نسخ احتياطي"),
        ),
    ];
    let looks = [
        "LineWeight",
        "LineColor",
        "LinePattern",
        "FillForegnd",
        "FillPattern",
        "FillGradientEnabled",
        "FillGradientDir",
        "FillGradientAngle",
    ]
    .map(|name| (name, "Themed"));
    let stops: String = (0..2)
        .map(|at| {
            let stop = ["GradientStopColor", "GradientStopPosition"].map(|name| (name, "Themed"));
            format!("<Row IX='{at}'>{}</Row>", cells(&stop))
        })
        .collect();
    drawing.styles = format!(
        "<StyleSheet ID='0' NameU='No Style'>{}</StyleSheet><StyleSheet ID='6' NameU='Theme' LineStyle='0' FillStyle='0' TextStyle='0'>{}<Section N='FillGradient'>{stops}</Section></StyleSheet><StyleSheet ID='7' NameU='Connector' {themed}/>",
        cells(&[
            ("LineWeight", "0.0104"),
            ("LineColor", "0"),
            ("LinePattern", "1"),
            ("FillForegnd", "1"),
            ("FillPattern", "1"),
            ("FillGradientEnabled", "0"),
        ]),
        cells(&looks),
    );
    drawing.theme = NETWORK_THEME.into();
    drawing
        .page(
            &format!("ID='0' Name='{}'", word("Office network", "شبكة المكتب")),
            &cells(&[
                ("PageWidth", &PAGE.0.to_string()),
                ("PageHeight", &PAGE.1.to_string()),
                ("ColorSchemeIndex", "60"),
                ("EffectSchemeIndex", "60"),
                ("ConnectorSchemeIndex", "60"),
            ]),
            &shapes.concat(),
        )
        .write()
}
