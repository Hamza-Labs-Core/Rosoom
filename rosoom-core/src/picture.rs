// SPDX-License-Identifier: MPL-2.0
//! Export styling operates on a detached page, never the saved document.
use crate::{Color, INK, edit::DiagramPage};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Background {
    #[default]
    Any,
    Light,
    Dark,
    White,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct PictureOptions {
    pub target: Background,
}

fn luminance([r, g, b, _]: Color) -> f64 {
    let linear = |v: u8| {
        let n = f64::from(v) / 255.;
        if n <= 0.04045 {
            n / 12.92
        } else {
            ((n + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}
/// Interpolate toward black or white in sRGB so the hue stays fixed.
/// Preserve colours that already pass on both design surfaces. Only newly
/// adjusted ink targets the narrower range that also reads on yellow.
pub fn balanced_ink(c: Color) -> Color {
    let y = luminance(c);
    let low = 3. * (luminance([27, 30, 37, 255]) + 0.05) - 0.05;
    let high = 1.05 / 3. - 0.05;
    if (low..=high).contains(&y) {
        return c;
    }
    let up = y < low;
    let mut lo = 0.;
    let mut hi = 1.;
    let mut result = c;
    for _ in 0..12 {
        let t = (lo + hi) * 0.5;
        for i in 0..3 {
            let v = f64::from(c[i]);
            result[i] = (v + t * (if up { 255. } else { 0. } - v)).round() as u8;
        }
        if (luminance(result) < 0.176) == up {
            lo = t;
        } else {
            hi = t;
        }
    }
    result
}
impl PictureOptions {
    pub fn background(self, page: &DiagramPage) -> Option<Color> {
        page.background
            .or_else(|| (self.target == Background::White).then_some([255; 4]))
    }
    pub fn prepare(self, page: &DiagramPage) -> DiagramPage {
        let mut p = page.clone();
        if self.background(page).is_some() || self.target == Background::Light {
            return p;
        }
        let dark = self.target == Background::Dark;
        if dark {
            crate::cloud::brighten_signs(&mut p);
        }
        let adapt = |c: Color| {
            if !dark {
                balanced_ink(c)
            } else if c == INK {
                [233, 230, 223, 255]
            } else {
                c
            }
        };
        for n in &mut p.nodes {
            if n.fill.is_none_or(|c| c[3] < 255) || n.cloud_style.is_some() {
                n.text_color = adapt(n.text_color);
                n.stroke = adapt(n.stroke);
            }
        }
        for e in &mut p.edges {
            e.stroke.color = adapt(e.stroke.color);
        }
        p
    }
}

impl PictureOptions {
    pub fn frame_ink(self, page: &DiagramPage) -> Color {
        if self.background(page).is_some() {
            return crate::cloud::SIGN_INK;
        }
        match self.target {
            Background::Any => balanced_ink(crate::cloud::SIGN_INK),
            Background::Dark => crate::cloud::DARK_SIGN_INK,
            _ => crate::cloud::SIGN_INK,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Box2,
        edit::{DiagramSession, NodeKind},
        write::*,
    };
    #[test]
    fn preserve_paper_and_filled_text() -> anyhow::Result<()> {
        let mut s = DiagramSession::new_blank(200., 100.)?;
        for (i, kind) in [NodeKind::Rectangle, NodeKind::TextBox]
            .into_iter()
            .enumerate()
        {
            s.add_node(0, kind, Box2::new(90. * i as f32, 10., 80., 60.), "test")?;
        }
        let before = write_drawio(&s)?;
        let mut test_page = s.pages()[0].clone();
        let near_black = [9, 10, 11, 255];
        test_page.nodes[1].text_color = near_black;
        assert_ne!(
            PictureOptions::default().prepare(&test_page).nodes[1].text_color,
            near_black
        );
        assert_eq!(
            PictureOptions {
                target: Background::White
            }
            .prepare(&test_page),
            test_page
        );
        let opts = PictureOptions {
            target: Background::Dark,
        };
        let page = opts.prepare(&s.pages()[0]);
        assert_eq!(page.nodes[0].text_color, INK);
        assert_ne!(page.nodes[1].text_color, INK);
        assert_eq!(write_drawio(&s)?, before);
        let xml = before.replace("<mxGraphModel ", r##"<mxGraphModel background="#112233" "##);
        let saved = DiagramSession::from_drawio(xml.as_bytes())?;
        assert_eq!(opts.background(&saved.pages()[0]), Some([17, 34, 51, 255]));
        assert!(write_svg(&saved, 0)?.contains("#112233"));
        Ok(())
    }

    #[test]
    fn five_backgrounds() -> anyhow::Result<()> {
        let blue = [38, 134, 235, 255];
        assert_eq!(balanced_ink(blue), blue);
        assert_ne!(balanced_ink(INK), INK);
        let check = |source: Color, c: Color| {
            let y = luminance(c) + 0.05;
            for bg in [
                [255; 4],
                [232, 236, 244, 255],
                [27, 30, 37, 255],
                [0, 0, 0, 255],
                [255, 203, 50, 255],
            ] {
                if source == c && !matches!(bg, [255, 255, 255, 255] | [27, 30, 37, 255]) {
                    continue;
                }
                let b = luminance(bg) + 0.05;
                assert!(b.max(y) / b.min(y) >= 3., "{c:?} on {bg:?}");
            }
        };
        for c in [
            [255; 4],
            [0, 0, 0, 255],
            [255, 0, 0, 255],
            [0, 0, 255, 255],
            crate::cloud::SIGN_INK,
        ] {
            check(c, balanced_ink(c));
        }
        let mut samples = vec![
            include_bytes!("../../docs/orders-en.drawio").to_vec(),
            include_bytes!("../../docs/orders-ar.drawio").to_vec(),
        ];
        for path in ["../docs/Contract_approval.drawio", "../contract.drawio"] {
            if std::path::Path::new(path).exists() {
                samples.push(std::fs::read(path)?);
            }
        }
        for input in samples {
            let s = DiagramSession::from_drawio(&input)?;
            let opts = PictureOptions::default();
            let page = opts.prepare(&s.pages()[0]);
            for (n, original) in page.nodes.iter().zip(&s.pages()[0].nodes) {
                if n.fill.is_none_or(|c| c[3] < 255) || n.cloud_style.is_some() {
                    check(original.text_color, n.text_color);
                    check(original.stroke, n.stroke);
                }
            }
            for (e, original) in page.edges.iter().zip(&s.pages()[0].edges) {
                check(original.stroke.color, e.stroke.color);
            }
            check(crate::cloud::SIGN_INK, opts.frame_ink(&page));
            assert_eq!(
                PictureOptions {
                    target: Background::White
                }
                .prepare(&s.pages()[0]),
                s.pages()[0]
            );
        }
        Ok(())
    }
}
