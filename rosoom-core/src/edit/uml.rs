// SPDX-License-Identifier: MPL-2.0
//! UML templates are native cells. Paste the whole graph in one history step.
use super::*;

/// Native draw.io line ends, changed together in one edit.
#[derive(Clone, Copy, Debug)]
pub enum UmlLine {
    Association,
    Directed,
    Aggregation,
    Composition,
    Generalization,
    Realization,
    Dependency,
    Call,
    Async,
    Reply,
    Transition,
    Flow,
    Link,
    Containment,
}
impl UmlLine {
    pub fn style(self) -> [Restyle; 3] {
        use crate::Arrow::{BlockThin, CirclePlus, DiamondThin, Open, Triangle};
        let open = Some((Open, false));
        let (start, end, dashed) = match self {
            Self::Association => (None, None, false),
            Self::Directed => (None, open, false),
            Self::Aggregation => (Some((DiamondThin, false)), None, false),
            Self::Composition => (Some((DiamondThin, true)), None, false),
            Self::Generalization => (None, Some((BlockThin, false)), false),
            Self::Realization => (None, Some((BlockThin, false)), true),
            Self::Dependency => (None, open, true),
            Self::Call => (None, Some((Triangle, true)), false),
            Self::Async => (None, open, false),
            Self::Reply => (None, open, true),
            Self::Transition => (None, open, false),
            Self::Flow => (None, open, false),
            Self::Link => (None, None, false),
            Self::Containment => (Some((CirclePlus, false)), None, false),
        };
        [
            Restyle::Head {
                start: true,
                kind: start,
            },
            Restyle::Head {
                start: false,
                kind: end,
            },
            Restyle::Dash(if dashed { vec![6., 4.] } else { vec![] }),
        ]
    }
}
impl DiagramSession {
    pub fn insert_uml(
        &mut self,
        page: usize,
        layer: usize,
        key: &str,
        b: Box2,
        rtl: bool,
    ) -> Result<u64> {
        let entry = crate::shapes::LIBRARY
            .iter()
            .find(|e| e.key == key && e.group == "UML")
            .context("unknown UML shape")?;
        let name = if rtl { entry.ar } else { entry.en };
        macro_rules! words {
            ($en:expr,$ar:expr) => {
                if rtl { $ar } else { $en }
            };
        }
        let class = matches!(key, "umlClass" | "umlInterface" | "umlEnumeration");
        if !class
            && !matches!(
                key,
                "umlSequence"
                    | "umlLifeline"
                    | "umlActorLife"
                    | "umlControlLife"
                    | "umlBoundaryLife"
                    | "umlEntityLife"
            )
        {
            let label = match key {
                "umlStereotype" => "«stereotype»",
                "umlStructured" => "«structured»",
                "umlHistory" => "H",
                "umlDeepHistory" => "H*",
                "umlSpecification" => "«deployment spec»",
                "note2" => "«artifact»",
                "umlNode" => "«device»",
                "umlUseCase" | "umlState" | "module" | "folder" | "mxgraph.uml25.action" => name,
                _ => "",
            };
            return self.insert_panel_node(page, layer, &crate::panel::Row::Shape(entry), b, label);
        }
        let mut xml =
            String::from(r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>"#);
        let mut cell = |id: &str, parent: &str, label: &str, style: &str, r: Box2| {
            xml.push_str(&format!(
                r#"<mxCell id="{id}" parent="{parent}" vertex="1" value=""#
            ));
            crate::write::escape_xml_attr(label, &mut xml);
            xml.push_str(&format!(r#"" style="{style}"><mxGeometry x="{}" y="{}" width="{}" height="{}" as="geometry"/></mxCell>"#,r.x,r.y,r.w,r.h));
        };
        let style = crate::panel::uml_style(key).context("missing UML style")?;
        if class {
            let h = b.h / 3.;
            let style = style.replace("startSize=30;", &format!("startSize={h};"));
            let title = match key {
                "umlInterface" => "«interface»",
                "umlEnumeration" => "«enumeration»",
                _ => name,
            };
            cell("c", "1", title, &style, Box2::new(0., 0., b.w, b.h));
            let align = words!("align=left;spacingLeft=6;", "align=right;spacingRight=6;");
            let rows = match key {
                "umlEnumeration" => words!(["First", "Second"], ["الأول", "الثاني"]),
                "umlInterface" => words!(["+ open()", "+ close()"], ["+ فتح()", "+ إغلاق()"]),
                _ => words!(["- id: int", "+ save()"], ["- معرّف: عدد", "+ حفظ()"]),
            };
            for (i, label) in rows.iter().enumerate() {
                let style = format!(
                    "shape=partialRectangle;top=0;left=0;right=0;bottom=1;fillColor=none;whiteSpace=wrap;{align}"
                );
                cell(
                    &format!("r{i}"),
                    "c",
                    label,
                    &style,
                    Box2::new(0., (i + 1) as f32 * h, b.w, h),
                );
            }
        } else {
            let pair = key == "umlSequence";
            let width = if pair { b.w * 0.32 } else { b.w };
            let style = style.replace("size=40;", &format!("size={};", 40_f32.min(b.h * 0.2)));
            for (i, (owner, bar)) in [("a", "p"), ("b", "q")]
                .into_iter()
                .take(if pair { 2 } else { 1 })
                .enumerate()
            {
                let right = pair && ((i == 0) == rtl);
                let x = if right { b.w - width } else { 0. };
                let label = if !pair {
                    name
                } else if i == 0 {
                    words!("Client", "العميل")
                } else {
                    words!("Service", "الخدمة")
                };
                cell(owner, "1", label, &style, Box2::new(x, 0., width, b.h));
                let w = width * 0.12;
                let (top, height) = if i == 0 { (0.25, 0.6) } else { (0.35, 0.4) };
                cell(
                    bar,
                    owner,
                    "",
                    "points=[];perimeter=orthogonalPerimeter;fillColor=#ffffff;",
                    Box2::new((width - w) / 2., top * b.h, w, height * b.h),
                );
            }
            if pair {
                for (id, from, to, arrow, y, label) in [
                    (
                        "call",
                        "p",
                        "q",
                        "endArrow=block;endFill=1;",
                        0.4,
                        words!("Call", "طلب"),
                    ),
                    (
                        "reply",
                        "q",
                        "p",
                        "endArrow=open;dashed=1;",
                        0.7,
                        words!("Return", "رد"),
                    ),
                ] {
                    xml.push_str(&format!(r#"<mxCell id="{id}" parent="1" edge="1" source="{from}" target="{to}" value="{label}" style="verticalAlign=bottom;{arrow}"><mxGeometry relative="1" as="geometry"><Array as="points"><mxPoint x="{}" y="{}"/></Array></mxGeometry></mxCell>"#,b.w/2.,b.h*y));
                }
            }
        }
        xml.push_str("</root></mxGraphModel>");
        let made = Self::from_drawio(xml.as_bytes())?;
        self.paste_page(page, layer, &made.pages[0], b.x, b.y)?
            .first()
            .copied()
            .context("empty UML template")
    }
}
