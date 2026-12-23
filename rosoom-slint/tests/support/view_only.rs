// SPDX-License-Identifier: MPL-2.0
//! A drawing Rosoom can show but not edit: the name of a layer is longer than
//! the editor allows.
#![allow(dead_code)]

pub const LINK: &str = "https://example.com/orders?id=7";

/// Three pages. The first shape of the first page is a link to `link`.
pub fn drawing(arabic: bool, link: &str) -> String {
    let words = if arabic {
        [
            "الطلب",
            "الدفع",
            "الشحن",
            "مدفوع؟",
            "المستودع",
            "نظرة عامة",
            "التوصيل",
            "ملاحظات",
        ]
    } else {
        [
            "Order",
            "Payment",
            "Shipping",
            "Paid?",
            "Warehouse",
            "Overview",
            "Delivery",
            "Notes",
        ]
    };
    let shape = |id: usize, text: &str, style: &str, x: usize, y: usize, link: &str| {
        let link = if link.is_empty() {
            String::new()
        } else {
            format!(r#" link="{}""#, link.replace('&', "&amp;"))
        };
        format!(
            r#"<UserObject id="n{id}" label="{text}"{link}><mxCell style="{style}strokeColor=#0E7490;fontSize=16;" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="160" height="80" as="geometry"/></mxCell></UserObject>"#
        )
    };
    let edge = |id: usize, from: usize, to: usize| {
        format!(
            r##"<mxCell id="e{id}" style="edgeStyle=orthogonalEdgeStyle;strokeColor=#475569;" edge="1" parent="1" source="n{from}" target="n{to}"><mxGeometry relative="1" as="geometry"/></mxCell>"##
        )
    };
    let page = |name: &str, size: (usize, usize), cells: String| {
        format!(
            r#"<diagram name="{name}"><mxGraphModel pageWidth="{}" pageHeight="{}"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel></diagram>"#,
            size.0, size.1
        )
    };
    let [
        order,
        payment,
        shipping,
        paid,
        stock,
        overview,
        delivery,
        notes,
    ] = words;
    let first = [
        shape(1, order, "rounded=1;fillColor=#CFFAFE;", 60, 60, link),
        shape(2, payment, "rounded=1;fillColor=#E0F2FE;", 340, 60, ""),
        shape(3, paid, "rhombus;fillColor=#FEF9C3;", 340, 220, ""),
        shape(4, shipping, "rounded=1;fillColor=#DCFCE7;", 620, 220, ""),
        shape(5, stock, "ellipse;fillColor=#EDE9FE;", 620, 380, ""),
        edge(1, 1, 2),
        edge(2, 2, 3),
        edge(3, 3, 4),
        edge(4, 4, 5),
    ];
    let second = shape(1, shipping, "rounded=1;fillColor=#DCFCE7;", 40, 40, "");
    let third = [
        shape(1, stock, "rounded=1;fillColor=#EDE9FE;", 40, 60, ""),
        shape(2, shipping, "rounded=1;fillColor=#DCFCE7;", 420, 60, ""),
        edge(1, 1, 2),
        format!(
            r#"<mxCell id="long" value="{}" parent="0"/>"#,
            "long name ".repeat(20)
        ),
    ];
    format!(
        "<mxfile>{}{}{}</mxfile>",
        page(overview, (840, 520), first.concat()),
        page(delivery, (400, 300), second),
        page(notes, (640, 240), third.concat()),
    )
}
