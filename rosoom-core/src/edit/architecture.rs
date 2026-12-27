// SPDX-License-Identifier: MPL-2.0
//! Architecture templates use draw.io object attributes and editable placeholders.
use super::*;
use crate::panel::{Row, architecture};

impl DiagramSession {
    /// Attach the initial data before returning the inserted cell, so one undo
    /// removes the whole template and redo restores its values.
    pub fn insert_architecture(
        &mut self,
        page: usize,
        layer: usize,
        key: &str,
        b: Box2,
        rtl: bool,
    ) -> Result<Cell> {
        let spec = architecture(key).context("unknown architecture template")?;
        let entry = crate::shapes::LIBRARY
            .iter()
            .find(|e| e.key == key)
            .context("missing architecture entry")?;
        let (title, description) = if rtl {
            (entry.ar, spec.ar)
        } else {
            (entry.en, spec.en)
        };
        let mut entries = vec![
            ("architectureRole".into(), key.to_owned()),
            ("title".into(), title.to_owned()),
            ("description".into(), description.to_owned()),
        ];
        let label = if matches!(key, "c4Component" | "c4Container") {
            entries.push((
                "technology".into(),
                if key == "c4Container" { "HTTP" } else { "Rust" }.to_owned(),
            ));
            "%title%\n[%technology%]\n%description%"
        } else {
            "%title%\n%description%"
        };
        let data = Some(std::sync::Arc::new(CellData {
            fills: true,
            entries,
        }));
        if matches!(key, "c4Relation" | "dfdFlow") {
            let y = b.center().1;
            let left = Terminal::Point(b.x, y);
            let right = Terminal::Point(b.x + b.w, y);
            let (from, to) = if rtl { (right, left) } else { (left, right) };
            let id = self.connect(page, layer, from, to, RouteKind::Straight, label)?;
            let edge = self.pages[page].edges.last_mut().unwrap();
            edge.data = data;
            edge.rtl = Some(rtl);
            edge.hang = if rtl {
                "align=right;verticalAlign=bottom;"
            } else {
                "verticalAlign=bottom;"
            }
            .into();
            edge.hang
                .push_str("spacing=0;whiteSpace=wrap;labelWidth=200;");
            edge.stroke.end_arrow = true;
            edge.stroke.end_kind = crate::Arrow::BlockThin;
            edge.stroke.end_fill = true;
            if key == "c4Relation" {
                edge.stroke.dash = vec![6., 4.];
            }
            return Ok(Cell::Line(id));
        }
        let id = self.insert_panel_node(page, layer, &Row::Shape(entry), b, label)?;
        let node = self.pages[page].nodes.last_mut().unwrap();
        node.data = data;
        node.rtl = Some(rtl);
        if rtl {
            node.source_style = format!("{}align=right;", node.source_style).into();
        }
        match key {
            "c4Boundary" | "threatBoundary" => {
                node.fill = None;
                if key == "threatBoundary" {
                    node.stroke = [176, 42, 44, 255];
                }
            }
            "c4Person" | "c4System" | "c4Container" | "c4Component" => {
                node.fill = Some(match key {
                    "c4Person" => [8, 49, 87, 255],
                    "c4System" => [17, 103, 177, 255],
                    "c4Container" => [27, 111, 166, 255],
                    _ => [198, 229, 249, 255],
                });
                node.stroke = [8, 49, 87, 255];
                node.text_color = if matches!(key, "c4System" | "c4Container") {
                    [255; 4]
                } else {
                    [8, 49, 87, 255]
                };
                node.plain_ink = false;
            }
            _ => {}
        }
        Ok(Cell::Shape(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arabic_relation_wraps_above_the_line_after_reopening() {
        let mut s = DiagramSession::new_blank(800., 600.).unwrap();
        s.insert_architecture(0, 0, "c4Relation", Box2::new(200., 300., 250., 40.), true)
            .unwrap();
        let saved = crate::write::write_drawio(&s).unwrap();
        let again = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
        let mut edge = again.pages()[0].edges[0].clone();
        assert!(edge.from_point.unwrap().0 > edge.to_point.unwrap().0);
        assert!(!edge.stroke.dash.is_empty());
        edge.label = "يرسل تفاصيل طلب العميل إلى نظام إدارة الطلبات ".repeat(4);
        let text = edge.own_box((400., 320.));
        assert_eq!(text.align, Align::Right);
        assert!(!text.no_wrap);
        assert!((190.0..=200.0).contains(&text.bounds.w));
        assert_eq!(text.rtl, Some(true));
        assert_eq!(text.anchor, Anchor::Bottom);
        assert!(text.bounds.y + text.bounds.h <= 320.);

        // Web builds rely on the host for fonts. Probe a separate short
        // label so a shaping failure on the actual relation still fails.
        let probe = TextBox {
            text: "طلب".into(),
            font: text.font.clone(),
            bounds: Box2::new(0., 0., 100., 100.),
            ..Default::default()
        };
        if probe.shaped_lines().is_ok() {
            assert!(text.shaped_lines().unwrap().len() > 2);
            assert!(text.bounds.h > 40.);
        }
    }
}
