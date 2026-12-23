// SPDX-License-Identifier: MPL-2.0
//! Read only embedded SVG and PNG payloads in a maker's draw.io library.
//! External images and executable stencil commands are never interpreted.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::io::Read;

fn root(xml: &str) -> Result<roxmltree::Document<'_>> {
    Ok(roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 4096,
            ..Default::default()
        },
    )?)
}
fn image(s: &str) -> Result<Option<Vec<u8>>> {
    let Some(encoded) = s
        .strip_prefix("data:image/svg+xml;base64,")
        .or_else(|| s.strip_prefix("data:image/svg+xml,"))
        .or_else(|| s.strip_prefix("data:image/png;base64,"))
        .or_else(|| s.strip_prefix("data:image/png,"))
    else {
        return Ok(None);
    };
    let bytes = if encoded.starts_with('%') || encoded.starts_with('<') {
        percent_encoding::percent_decode_str(encoded).collect()
    } else {
        STANDARD.decode(encoded)?
    };
    ensure!(bytes.len() <= MAX_ART_BYTES, "embedded image limit");
    Ok(Some(bytes))
}
pub(super) fn extract(
    set: &str,
    bytes: &[u8],
    budget: &mut usize,
) -> Result<Vec<(&'static Product, Vec<u8>)>> {
    let doc = root(std::str::from_utf8(bytes)?)?;
    let node = doc.root_element();
    if !node.has_tag_name("mxlibrary") {
        return Ok(Vec::new());
    }
    let items: Vec<serde_json::Value> = serde_json::from_str(node.text().unwrap_or("[]"))?;
    ensure!(items.len() <= 2048, "stencil count");
    let mut out = Vec::new();
    for entry in items {
        let Some(p) = entry["title"].as_str().and_then(|name| identify(set, name)) else {
            continue;
        };
        let data = if let Some(uri) = entry["data"].as_str() {
            image(uri)?
        } else if let Some(xml) = entry["xml"].as_str() {
            let expanded;
            let source = if xml.starts_with('<') {
                xml
            } else {
                let compressed = STANDARD.decode(xml)?;
                let limit = (*budget).min(524288).min(compressed.len() * 150);
                let mut buf = Vec::new();
                flate2::read::DeflateDecoder::new(&compressed[..])
                    .take(limit as u64 + 1)
                    .read_to_end(&mut buf)?;
                ensure!(buf.len() <= limit, "stencil expansion");
                *budget -= buf.len();
                expanded = percent_encoding::percent_decode(&buf)
                    .decode_utf8()?
                    .into_owned();
                &expanded
            };
            let graph = root(source)?;
            let mut found = None;
            for cell in graph.descendants().filter(|n| n.has_tag_name("mxCell")) {
                if let Some((_, tail)) = cell
                    .attribute("style")
                    .unwrap_or("")
                    .split_once("image=data:image/")
                {
                    let uri = format!("data:image/{tail}");
                    let payload = uri.split_once(',').map(|(prefix, rest)| {
                        format!("{prefix},{}", rest.split(';').next().unwrap_or_default())
                    });
                    if let Some(uri) = payload {
                        found = image(&uri)?;
                    }
                    if found.is_some() {
                        break;
                    }
                }
            }
            found
        } else {
            None
        };
        if let Some(bytes) = data {
            ensure!(bytes.len() <= *budget, "stencil image budget");
            *budget -= bytes.len();
            out.push((p, bytes));
        }
    }
    Ok(out)
}
#[test]
fn local_images_only() -> Result<()> {
    let svg=br#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"><rect width="1" height="1"/></svg>"#;
    let data = STANDARD.encode(svg);
    let xml = format!(
        r#"<mxlibrary>[{{"title":"Compute","data":"data:image/svg+xml;base64,{data}"}},{{"title":"Compute","data":"https://invalid.example/img"}}]</mxlibrary>"#
    );
    let mut budget = 4096;
    let found = extract("oci", xml.as_bytes(), &mut budget)?;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].1, svg);
    let mut empty = 0;
    assert!(extract("oci", xml.as_bytes(), &mut empty).is_err());
    Ok(())
}
