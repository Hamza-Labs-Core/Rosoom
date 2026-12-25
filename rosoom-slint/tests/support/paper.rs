/// The pixels of the page by their row and column.
type Paper = std::collections::HashMap<(i32, i32), slint::Rgba8Pixel>;

/// The page itself as the stage shows it now, without any marks on it.
fn paper(ui: &EditorWindow) -> Paper {
    let live = ui.get_live_tiles();
    let mut parts: Vec<_> = live
        .iter()
        .map(|t| ((t.left, t.top, t.w, t.h), (t.clip_x, t.clip_y), t.art))
        .collect();
    if parts.is_empty() {
        let tiles = ui.get_tiles();
        let whole = tiles.iter().map(|t| {
            let size = t.art.size();
            let (w, h) = (size.width as i32, size.height as i32);
            ((t.left, t.top, w, h), (0, 0), t.art)
        });
        parts = whole.collect();
    }
    let mut paper = Paper::new();
    for ((left, top, w, h), (x, y), art) in parts {
        let pixels = art.to_rgba8_premultiplied().expect("pixels");
        for row in 0..h {
            let from = ((y + row) as u32 * pixels.width()) as usize + x as usize;
            let line = &pixels.as_slice()[from..from + w as usize];
            paper.extend((left..).zip(line).map(|(x, p)| ((top + row, x), *p)));
        }
    }
    paper
}
