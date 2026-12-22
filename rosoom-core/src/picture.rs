// SPDX-License-Identifier: MPL-2.0
//! Export styling operates on a single detached page, never the saved document.
use crate::{Color, INK, edit::DiagramPage};

#[derive(Clone, Copy, Debug, Default)]
pub struct PictureOptions {
    /// False keeps the background transparent unless the diagram supplied a page color.
    pub white_background: bool,
    /// Select the editor's dark-paper ink for unfilled shapes and connectors.
    pub for_dark: bool,
}
impl PictureOptions {
    pub fn background(self, page: &DiagramPage) -> Option<Color> {
        page.background
            .or_else(|| self.white_background.then_some([255; 4]))
    }
    pub fn prepare(self, page: &DiagramPage) -> DiagramPage {
        let mut p = page.clone();
        let dark = self.background(page).map_or(self.for_dark, |[r, g, b, _]| {
            2126 * u32::from(r) + 7152 * u32::from(g) + 722 * u32::from(b) < 1280000
        });
        if dark {
            const LIGHT: Color = [233, 230, 223, 255];
            for n in &mut p.nodes {
                if n.text_color == INK
                    && (n.fill.is_none() || n.cloud_style.is_some() || n.frame.is_some())
                {
                    n.text_color = LIGHT;
                }
                if n.fill.is_none() && n.stroke == INK {
                    n.stroke = LIGHT;
                }
            }
            for e in &mut p.edges {
                if e.stroke.color == INK {
                    e.stroke.color = LIGHT;
                }
            }
        }
        p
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
        let opts = PictureOptions {
            for_dark: true,
            white_background: false,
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
}
