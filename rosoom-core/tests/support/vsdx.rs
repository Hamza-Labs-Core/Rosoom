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
                "<VisioDocument {head}><StyleSheets>{}</StyleSheets></VisioDocument>",
                self.styles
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
        shape(&head, at(x, y), (1.7, 0.9), &words(text))
    };
    let line = |id: u32, points: &[(f64, f64)]| {
        let points: Vec<_> = points.iter().map(|p| at(p.0, p.1)).collect();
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
            "<Shape ID='{id}' Type='Shape'><Cell N='PinX' V='{}'/><Cell N='PinY' V='{}'/><Cell N='LocPinX' V='0'/><Cell N='LocPinY' V='0'/><Cell N='Width' V='{}'/><Cell N='Height' V='{}'/>{ends}{}<Section N='Geometry' IX='0'><Cell N='NoFill' V='1'/>{rows}</Section></Shape>",
            a.0,
            a.1,
            b.0 - a.0,
            b.1 - a.1,
            cells(&[
                ("EndArrow", "4"),
                ("LineColor", "#475569"),
                ("LineWeight", "0.0167")
            ]),
        )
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
        let child = |id: u32, x: f64, fill: &str, angle: &str| {
            let place = (if arabic { 3. - x } else { x }, 0.6);
            let turn = cells(&[("Angle", angle)]);
            shape(
                &format!("ID='{id}' Type='Shape' Master='1'"),
                place,
                (0.8, 0.5),
                &(cells(&[("FillForegnd", fill)]) + &turn),
            )
        };
        let inside = child(21, 0.7, "#BAE6FD", "0") + &child(22, 2.2, "#99F6E4", "0.35");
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
    let shapes = [
        turned,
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
