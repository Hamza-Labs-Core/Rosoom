// SPDX-License-Identifier: MPL-2.0
//! Original, vendor-neutral drawings. Both renderers use the same unit paths.
use crate::{Box2, edit::DiagramPage, shapes::key};

pub(crate) fn rack(k: &str) -> bool {
    matches!(k, "netRack" | "netRackAr")
}
pub(crate) fn builtin(k: &str) -> bool {
    rack(k)
        || matches!(
            k,
            "netSwitch" | "netRouter" | "netFirewall" | "netWireless" | "netPhone" | "netPrinter"
        )
}

pub(crate) fn lines(k: &str, line: &mut impl FnMut(&[(f32, f32)])) {
    let mut draw = |pts: &[(f32, f32)]| {
        let path: Vec<_> = pts.iter().map(|&(x, y)| (x / 100., y / 100.)).collect();
        line(&path);
    };
    match k {
        "netSwitch" => {
            for i in 0..6 {
                let x = 5. + 16. * i as f32;
                draw(&[(x, 35.), (x + 10., 35.), (x + 10., 75.), (x, 75.), (x, 35.)]);
                draw(&[(x, 18.), (x + 3., 18.)]);
            }
        }
        "netRouter" => {
            draw(&[(8., 32.), (70., 32.), (63., 12.)]);
            draw(&[(70., 32.), (63., 52.)]);
            draw(&[(92., 68.), (30., 68.), (37., 88.)]);
            draw(&[(30., 68.), (37., 48.)]);
        }
        "netFirewall" => {
            for i in 0..4 {
                let y = i as f32 * 25.;
                if i > 0 {
                    draw(&[(0., y), (100., y)]);
                }
                for x in (if i % 2 == 0 { 12 } else { 25 }..100).step_by(25) {
                    draw(&[(x as f32, y), (x as f32, y + 25.)]);
                }
            }
        }
        "netWireless" => {
            for r in [42., 29., 16.] {
                let arc: Vec<_> = (-6..=6)
                    .map(|i| {
                        let a = i as f32 * 0.16;
                        (50. + r * a.sin(), 70. - 1.3 * r * a.cos())
                    })
                    .collect();
                draw(&arc);
            }
            draw(&[(47., 74.), (53., 74.), (50., 80.), (47., 74.)]);
        }
        "netPhone" => {
            draw(&[(12., 12.), (88., 12.), (88., 72.), (12., 72.), (12., 12.)]);
            draw(&[(36., 86.), (64., 86.)]);
        }
        "netPrinter" => {
            draw(&[(0., 30.), (100., 30.)]);
            draw(&[(22., 30.), (22., 7.), (78., 7.), (78., 30.)]);
            draw(&[(14., 60.), (86., 60.)]);
            draw(&[(22., 60.), (22., 92.), (78., 92.), (78., 60.)]);
            draw(&[(30., 72.), (70., 72.)]);
            draw(&[(80., 44.), (88., 44.)]);
        }
        "netRack" | "netRackAr" => {
            // Stroke numerals keep the file independent of installed fonts.
            let ar = k == "netRackAr";
            let digits: [&[(u8, u8)]; 8] = if ar {
                [
                    &[(2, 0), (2, 8)],
                    &[(0, 8), (0, 0), (2, 2), (4, 0)],
                    &[(0, 8), (0, 0), (1, 2), (2, 0), (3, 2), (4, 0)],
                    &[(4, 0), (0, 3), (3, 4), (0, 6), (4, 8)],
                    &[(2, 1), (0, 5), (1, 7), (3, 7), (4, 5), (2, 1)],
                    &[(0, 0), (4, 0), (4, 8)],
                    &[(0, 0), (2, 8), (4, 0)],
                    &[(0, 8), (2, 0), (4, 8)],
                ]
            } else {
                [
                    &[(0, 2), (2, 0), (2, 8)],
                    &[(0, 1), (2, 0), (4, 1), (4, 3), (0, 8), (4, 8)],
                    &[(0, 0), (4, 0), (2, 4), (4, 5), (4, 7), (2, 8), (0, 7)],
                    &[(4, 5), (0, 5), (3, 0), (3, 8)],
                    &[(4, 0), (0, 0), (0, 4), (4, 4), (4, 8), (0, 8)],
                    &[(4, 0), (0, 4), (0, 8), (4, 8), (4, 4), (0, 4)],
                    &[(0, 0), (4, 0), (1, 8)],
                    &[(0, 4), (0, 0), (4, 0), (4, 8), (0, 8), (0, 4), (4, 4)],
                ]
            };
            let left = if ar { 88. } else { 0. };
            let rail = if ar { 88. } else { 12. };
            draw(&[(rail, 0.), (rail, 100.)]);
            for (i, digit) in digits.iter().enumerate() {
                let y = 100. - 12.5 * (i + 1) as f32;
                if i < 7 {
                    draw(&[(0., y), (100., y)]);
                }
                let pts: Vec<_> = digit
                    .iter()
                    .map(|&(x, v)| (left + 3. + 1.5 * f32::from(x), y + 2.25 + f32::from(v)))
                    .collect();
                draw(&pts);
            }
        }
        _ => {}
    }
}

// draw.io's inline stencil format is URI-escaped XML, raw DEFLATE and base64.
// Only emit fixed drawings. No stencil instructions are executed on import.
pub(crate) fn stencil(k: &str) -> anyhow::Result<String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use flate2::{Compression, write::DeflateEncoder};
    use std::{fmt::Write as _, io::Write as _};
    let mut xml = String::from(
        r#"<shape w="100" h="100" aspect="variable" strokewidth="inherit"><background><rect x="0" y="0" w="100" h="100"/></background><foreground><fillstroke/><path>"#,
    );
    lines(k, &mut |pts| {
        for (i, &(x, y)) in pts.iter().enumerate() {
            let op = if i == 0 { "move" } else { "line" };
            write!(xml, r#"<{op} x="{:.3}" y="{:.3}"/>"#, x * 100., y * 100.).unwrap();
        }
    });
    xml.push_str("</path><stroke/></foreground></shape>");
    let mut stream = DeflateEncoder::new(Vec::new(), Compression::default());
    write!(
        stream,
        "{}",
        percent_encoding::utf8_percent_encode(&xml, percent_encoding::NON_ALPHANUMERIC)
    )?;
    Ok(format!(
        "shape=stencil({});rosoomNetwork={k};",
        STANDARD.encode(stream.finish()?)
    ))
}

impl DiagramPage {
    /// Unit one is at the bottom, regardless of the numbering script.
    pub fn rack_unit(&self, id: u64) -> Option<u8> {
        let n = self.nodes.iter().find(|n| n.id == id)?;
        let parent = n.group_id?;
        let frame = self
            .nodes
            .iter()
            .find(|p| p.id == parent && rack(key(&p.source_style)))?;
        let row = ((n.bounds.center().1 - frame.bounds.y) * 8. / frame.bounds.h).floor();
        if (0.0..8.).contains(&row) {
            Some(8 - row as u8)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::io::Read;

    #[test]
    fn inline_drawings_decode_to_matching_paths() {
        for e in crate::shapes::LIBRARY.iter().filter(|e| builtin(e.key)) {
            let style = stencil(e.key).unwrap();
            assert_eq!(key(&style), e.key);
            let data = style
                .strip_prefix("shape=stencil(")
                .unwrap()
                .split_once(')')
                .unwrap()
                .0;
            let compressed = STANDARD.decode(data).unwrap();
            let mut escaped = String::new();
            flate2::read::DeflateDecoder::new(&compressed[..])
                .read_to_string(&mut escaped)
                .unwrap();
            let xml = percent_encoding::percent_decode_str(&escaped)
                .decode_utf8()
                .unwrap();
            let doc = roxmltree::Document::parse(&xml).unwrap();
            let mut count = 0;
            lines(e.key, &mut |_| count += 1);
            assert!(count > 0);
            assert_eq!(
                doc.descendants().filter(|n| n.has_tag_name("move")).count(),
                count
            );
        }
    }
}
