use super::*;
/// Local Unicode bidi and OpenType shaping via usvg.
pub struct LocalText;
impl TextEngine for LocalText {
    fn layout(&self, t: &TextBox) -> Result<Vec<Item>> {
        let (x, y) = t.bounds.center();
        let size = t.size;
        let [r, g, b, _] = t.color;
        let text = t
            .text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let rtl = t.rtl.unwrap_or_else(|| {
            t.text
                .chars()
                .find(|c| c.is_alphabetic())
                .is_some_and(|c| ('\u{590}'..='\u{8ff}').contains(&c))
        });
        let embedding = if rtl { "\u{202b}" } else { "\u{202a}" };
        let src = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100000" height="100000"><text x="{x}" y="{}" text-anchor="middle" font-size="{size}" fill="rgb({r},{g},{b})">{embedding}{text}&#x202c;</text></svg>"#,
            y + size * 0.3
        );
        let tree = usvg::Tree::from_str(&src, &local_svg_options())?;
        Ok(vec![Item::Svg(std::sync::Arc::new(tree))])
    }
}
