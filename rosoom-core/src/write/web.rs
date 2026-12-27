// SPDX-License-Identifier: MPL-2.0
use super::*;
use serde_json::json;

/// Serialize drawing data only into inert HTML attributes, never executable source.
pub fn interactive_html(
    session: &DiagramSession,
    engine: &dyn crate::TextEngine,
    rtl: bool,
) -> Result<String> {
    let mut out = include_str!("viewer.html").replace("LANG", if rtl { "ar" } else { "en" });
    out.push_str(r#"<div class="mxgraph" data-mxgraph=""#);
    escape_xml_attr(
        &serde_json::to_string(&json!({"xml":write_drawio(session)?}))?,
        &mut out,
    );
    out.push_str(r#"" hidden></div>"#);
    for i in 0..session.pages().len() {
        let mut page = session.shown_page(i).into_owned();
        let layers: Vec<_> = page
            .layers
            .iter()
            .map(|l| json!([l.name, l.hidden]))
            .collect();
        let hidden = std::mem::take(&mut page.hidden_tags);
        for l in &mut page.layers {
            l.hidden = false;
        }
        let view = page.picture_bounds();
        let mut painted = std::collections::HashSet::new();
        let svg = svg_view(
            &page,
            view,
            Default::default(),
            Some(Portable {
                size: (view.w.ceil() as u32, view.h.ceil() as u32),
                engine,
                diagram: None,
            }),
            Some(&mut painted),
        )?;
        // The SVG omits individually hidden and folded children. Avoid search
        // results with no painted location, while retaining them in the XML.
        let mut cells = serde_json::Map::new();
        let mut add = |id: u64,
                       layer: usize,
                       label: &str,
                       data: Option<&crate::edit::CellData>,
                       deps: Vec<u64>| {
            if !painted.contains(&id) {
                return;
            }
            let entries = data.map(|d| &d.entries);
            let deps: Vec<_> = deps.iter().map(u64::to_string).collect();
            cells.insert(
                id.to_string(),
                json!({"layer":layer,"label":label,"data":entries,"deps":deps}),
            );
        };
        for n in &page.nodes {
            add(
                n.id,
                n.layer,
                &n.label,
                n.data.as_deref(),
                n.group_id.into_iter().collect(),
            );
        }
        for e in &page.edges {
            let label = std::iter::once(e.label.as_str())
                .chain(e.labels.iter().map(|l| l.text.as_str()))
                .collect::<Vec<_>>()
                .join("\n");
            add(
                e.id,
                e.layer,
                &label,
                e.data.as_deref(),
                [e.group_id, e.from_node.map(|a| a.0), e.to_node.map(|a| a.0)]
                    .into_iter()
                    .flatten()
                    .collect(),
            );
        }
        out.push_str(r#"<div hidden data-page=""#);
        escape_xml_attr(
            &serde_json::to_string(
                &json!({"name":page.name,"layers":layers,"hidden":hidden,"cells":cells,"svg":svg,"paper":page.background_color()}),
            )?,
            &mut out,
        );
        out.push_str(r#""></div>"#);
        ensure!(
            out.len() + 64 <= crate::MAX_DOCUMENT_BYTES,
            "HTML export budget"
        );
    }
    out.push_str("</body></html>");
    Ok(out)
}
