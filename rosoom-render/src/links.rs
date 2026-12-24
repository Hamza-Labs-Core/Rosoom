// SPDX-License-Identifier: MPL-2.0
//! Where the linked words of a page are.
use super::*;

/// The words with a link, a box for every line they are on, in page pixels.
pub fn word_links(page: &Page) -> Vec<(Box2, String)> {
    let mut found = Vec::new();
    collect(&page.items, Transform::identity(), 0, &mut found);
    found
}

fn collect(items: &[Item], tr: Transform, depth: u8, found: &mut Vec<(Box2, String)>) {
    if depth > 64 {
        return;
    }
    for item in items {
        match item {
            Item::Group {
                opacity,
                transform,
                items,
                ..
            } if *opacity > 0. => collect(items, tr.pre_concat(*transform), depth + 1, found),
            Item::Text(t) if t.runs.iter().any(|run| run.link.is_some()) => words(t, tr, found),
            _ => {}
        }
    }
}

fn words(t: &TextBox, tr: Transform, found: &mut Vec<(Box2, String)>) {
    let Ok(lines) = t.shaped_lines() else { return };
    let (b, clip) = (t.content_box(), t.clip_box());
    let sizes = t.line_sizes(&lines);
    let mut baseline = t.first_baseline(&sizes);
    for (i, line) in lines.iter().enumerate() {
        let left = page::left(t, b, line);
        let size = sizes.get(i).copied().unwrap_or(t.size);
        for run in &t.runs {
            let Some(link) = &run.link else { continue };
            let glyphs = line.glyphs.iter();
            let place = glyphs
                .filter(|g| run.range.contains(&g.byte))
                .map(|g| (g.x, g.x + g.advance))
                .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
            let Some((from, to)) = place else { continue };
            let area = sk::Rect::from_ltrb(
                (left + from).max(clip.x),
                (baseline - size).max(clip.y),
                (left + to).min(clip.x + clip.w),
                (baseline + size * 0.3).min(clip.y + clip.h),
            );
            if let Some(r) = area.and_then(|r| r.transform(tr)) {
                let area = Box2::new(r.x(), r.y(), r.width(), r.height());
                found.push((area, link.clone()));
            }
        }
        baseline += sizes.get(i + 1).copied().unwrap_or(t.size) * 1.3;
    }
}
