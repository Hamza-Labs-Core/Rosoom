// SPDX-License-Identifier: MPL-2.0
//! One set of normalized strokes for the canvas, SVG and draw.io stencil.
//! Keep the middle clear for the ordinary editable cell value.
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, write::DeflateEncoder};
use std::io::Write;

type Stroke = &'static [(f32, f32)];
pub(crate) fn lines(key: &str) -> Option<&'static [Stroke]> {
    Some(match key {
        "mxgraph.mockup.buttons.button" => &[
            &[
                (0.03, 0.12),
                (0.03, 0.88),
                (0.97, 0.88),
                (0.97, 0.12),
                (0.03, 0.12),
            ],
            &[(0.86, 0.38), (0.90, 0.50), (0.86, 0.62)],
        ],
        "mxgraph.mockup.text.textBox" => &[
            &[(0.07, 0.22), (0.07, 0.78)],
            &[(0.05, 0.22), (0.09, 0.22)],
            &[(0.05, 0.78), (0.09, 0.78)],
        ],
        "mxgraph.mockup.forms.comboBox" => &[
            &[(0.83, 0.), (0.83, 1.)],
            &[(0.87, 0.40), (0.915, 0.60), (0.96, 0.40)],
        ],
        "mxgraph.mockup.text.bulletedList" => &[
            &[(0., 0.33), (1., 0.33)],
            &[(0., 0.67), (1., 0.67)],
            &[(0.05, 0.16), (0.10, 0.16)],
            &[(0.05, 0.50), (0.10, 0.50)],
            &[(0.05, 0.84), (0.10, 0.84)],
            &[(0.16, 0.16), (0.74, 0.16)],
            &[(0.16, 0.84), (0.56, 0.84)],
        ],
        "mockupTabs" => &[
            &[
                (0., 0.88),
                (0.33, 0.88),
                (0.33, 0.12),
                (0.67, 0.12),
                (0.67, 0.88),
                (1., 0.88),
            ],
            &[(0.05, 0.50), (0.25, 0.50)],
            &[(0.74, 0.50), (0.88, 0.50)],
        ],
        "mockupTable" => &[
            &[(0., 0.22), (1., 0.22)],
            &[(0., 0.28), (1., 0.28)],
            &[(0., 0.68), (1., 0.68)],
            &[(0.20, 0.), (0.20, 1.)],
            &[(0.77, 0.), (0.77, 1.)],
            &[(0.04, 0.11), (0.16, 0.11)],
        ],
        "mockupMenu" => &[
            &[(0.04, 0.3), (0.13, 0.3)],
            &[(0.04, 0.5), (0.13, 0.5)],
            &[(0.04, 0.7), (0.13, 0.7)],
            &[(0.18, 0.), (0.18, 1.)],
            &[(0.90, 0.42), (0.93, 0.58), (0.96, 0.42)],
        ],
        "mxgraph.mockup.containers.window" => &[
            &[(0., 0.14), (1., 0.14)],
            &[(0.76, 0.09), (0.80, 0.09)],
            &[
                (0.84, 0.04),
                (0.88, 0.04),
                (0.88, 0.10),
                (0.84, 0.10),
                (0.84, 0.04),
            ],
            &[(0.92, 0.04), (0.96, 0.10)],
            &[(0.92, 0.10), (0.96, 0.04)],
        ],
        "mxgraph.mockup.containers.browserWindow" => &[
            &[(0., 0.18), (1., 0.18)],
            &[(0.08, 0.05), (0.05, 0.09), (0.08, 0.13)],
            &[(0.05, 0.09), (0.13, 0.09)],
            &[
                (0.17, 0.04),
                (0.95, 0.04),
                (0.95, 0.14),
                (0.17, 0.14),
                (0.17, 0.04),
            ],
        ],
        "mockupPhone" => &[
            &[
                (0.05, 0.09),
                (0.95, 0.09),
                (0.95, 0.90),
                (0.05, 0.90),
                (0.05, 0.09),
            ],
            &[(0.40, 0.045), (0.60, 0.045)],
            &[(0.70, 0.045), (0.74, 0.045)],
            &[(0.34, 0.95), (0.66, 0.95)],
        ],
        _ => return None,
    })
}

// draw.io's inline stencil format is URI-encoded XML, raw DEFLATE, then Base64.
// Only fixed catalog strokes enter the payload. User text remains on the cell.
pub(crate) fn style(key: &str) -> Option<String> {
    let strokes = lines(key)?;
    let mut xml = String::from(
        r#"<shape w="100" h="100" aspect="variable" strokewidth="inherit"><background><rect x="0" y="0" w="100" h="100"/></background><foreground><fillstroke/><path>"#,
    );
    for stroke in strokes {
        for (i, (x, y)) in stroke.iter().enumerate() {
            let op = if i == 0 { "move" } else { "line" };
            xml.push_str(&format!(
                r#"<{op} x="{:.1}" y="{:.1}"/>"#,
                x * 100.,
                y * 100.
            ));
        }
    }
    xml.push_str("</path><stroke/></foreground></shape>");
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    let encoded =
        percent_encoding::utf8_percent_encode(&xml, percent_encoding::NON_ALPHANUMERIC).to_string();
    encoder
        .write_all(encoded.as_bytes())
        .expect("in-memory stencil");
    let payload = STANDARD.encode(encoder.finish().expect("in-memory stencil"));
    Some(format!(
        "shape=stencil({payload});rosoomMockup={key};whiteSpace=wrap;"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn portable_stencils_contain_the_catalog_strokes() {
        for e in super::super::LIBRARY
            .iter()
            .filter(|e| e.group == "Mockups")
        {
            let style = style(e.key).unwrap();
            let payload = style
                .strip_prefix("shape=stencil(")
                .unwrap()
                .split_once(");")
                .unwrap()
                .0;
            let bytes = STANDARD.decode(payload).unwrap();
            let mut encoded = String::new();
            flate2::read::DeflateDecoder::new(bytes.as_slice())
                .read_to_string(&mut encoded)
                .unwrap();
            let xml = percent_encoding::percent_decode_str(&encoded)
                .decode_utf8()
                .unwrap();
            let tree = roxmltree::Document::parse(&xml).unwrap();
            let root = tree.root_element();
            assert!(root.has_tag_name("shape"));
            assert!(root.descendants().any(|n| n.has_tag_name("fillstroke")));
            let mut points = root
                .descendants()
                .filter(|n| n.has_tag_name("move") || n.has_tag_name("line"));
            for stroke in lines(e.key).unwrap() {
                for (i, (x, y)) in stroke.iter().enumerate() {
                    let node = points.next().unwrap();
                    assert!(node.has_tag_name(if i == 0 { "move" } else { "line" }));
                    for (attr, value) in [("x", x), ("y", y)] {
                        assert!(
                            (node.attribute(attr).unwrap().parse::<f32>().unwrap() - value * 100.)
                                .abs()
                                < 0.001
                        );
                    }
                }
            }
            assert!(points.next().is_none());
        }
    }
}
