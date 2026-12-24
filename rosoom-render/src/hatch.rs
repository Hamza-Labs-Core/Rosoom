// SPDX-License-Identifier: MPL-2.0
//! Hatch patterns, as pixels for the screen and as lines for paper.
use super::*;
use rosoom_core::hatch::{Tile, is_set, mean, over};
use std::sync::{Arc, Mutex, PoisonError};

/// The largest number of pixels on the screen for one of a tile.
const LARGE: f32 = 16.;
/// So many dashes are as much work as one line on paper.
const DASHES: f32 = 32.;

/// How a hatch is painted where a page pixel is this many pixels wide.
pub(super) enum Look {
    /// The tile is too small to be seen, and would only flicker.
    Mean(Color),
    /// The tile, so many times as large, and whether its pixels fall on those of
    /// the screen.
    Tile(Arc<Pixmap>, f32, bool),
}

/// Colors, tile and how many times as large.
type Key = (Color, Color, Tile, u32);
/// The last pictures of tiles. A page is drawn again and again, on a thread
/// of its own each time, and many of its shapes have the same hatch.
static KEPT: Mutex<Vec<(Key, Arc<Pixmap>)>> = Mutex::new(Vec::new());
/// Together these are at most 4 MB.
const KEPT_MOST: usize = 64;

fn picture(key: Key) -> Option<Arc<Pixmap>> {
    let kept = || KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, pix)) = kept().iter().find(|(other, _)| *other == key) {
        return Some(pix.clone());
    }
    let (front, back, tile, times) = key;
    let mut pix = Pixmap::new(8 * times, 8 * times)?;
    let [set, clear] = [over(front, back), back].map(|c| rgba(c).premultiply().to_color_u8());
    for (at, pixel) in (0u32..).zip(pix.pixels_mut()) {
        let (x, y) = (at % (8 * times) / times, at / (8 * times) / times);
        *pixel = if is_set(&tile, x as usize, y as usize) {
            set
        } else {
            clear
        };
    }
    let pix = Arc::new(pix);
    let mut kept = kept();
    if kept.len() >= KEPT_MOST {
        kept.remove(0);
    }
    kept.push((key, pix.clone()));
    Some(pix)
}

pub(super) fn look(front: Color, back: Color, tile: &Tile, scale: f32) -> Option<Look> {
    if scale.is_nan() || scale < 0.5 {
        return Some(Look::Mean(mean(front, back, tile)));
    }
    let whole = scale.round();
    let exact = scale > LARGE || (scale - whole).abs() < 0.02;
    let times = if exact { whole } else { scale.ceil() }.clamp(1., LARGE);
    let pix = picture((front, back, *tile, times as u32))?;
    Some(Look::Tile(pix, times, exact))
}

/// Lines with one pen. A dash begins where each of them begins.
pub(super) struct Dashes {
    pub path: Path,
    pub width: f32,
    pub dash: Vec<f32>,
}
/// The foreground of a hatch over an area.
pub(super) enum Lines {
    /// To be filled. Its parts can lie over each other.
    Bars(Path),
    /// These do not touch each other.
    Dashes(Vec<Dashes>),
}

/// The parts of a row of 8 that are set, each with where it begins and how long
/// it is. One that goes on in the next 8 is one part.
fn parts(set: impl Fn(usize) -> bool) -> Vec<(usize, usize)> {
    if (0..8).all(&set) {
        return vec![(0, 8)];
    }
    let begins = (0..8).filter(|at| set(*at) && !set((at + 7) % 8));
    let long = |at: usize| (0..8).take_while(|i| set((at + i) % 8)).count();
    begins.map(|at| (at, long(at))).collect()
}

/// With how many lines that takes. `None` when these are more than `most`, or
/// there is nothing to draw.
pub(super) fn lines(tile: &Tile, area: sk::Rect, most: f32) -> Option<(Lines, f32)> {
    let set = |x: usize, y: usize| is_set(tile, x, y);
    let every = |check: &dyn Fn(usize, usize) -> bool| (0..64).all(|i| check(i % 8, i / 8));
    let row = |y: usize| (0..8).all(|x| set(x, y));
    let column = |x: usize| (0..8).all(|y| set(x, y));
    // The diagonal that a pixel is on, by where that crosses the first row.
    let down = |x: usize, y: usize| (x + 8 - y) % 8;
    let up = |x: usize, y: usize| (x + y) % 8;
    let falling = |d: usize| (0..8).all(|y| set((d + y) % 8, y));
    let rising = |d: usize| (0..8).all(|y| set((d + 8 - y) % 8, y));

    let straight = |x: usize, y: usize| !set(x, y) || row(y) || column(x);
    let falls = |x: usize, y: usize| straight(x, y) || falling(down(x, y));
    let rises = |x: usize, y: usize| straight(x, y) || rising(up(x, y));
    let both = |x: usize, y: usize| falls(x, y) || rises(x, y);
    let kinds = match (every(&falls), every(&rises)) {
        _ if every(&straight) => Some((false, false)),
        // A chessboard has lines both ways and does not look like either.
        (true, true) => None,
        (true, false) => Some((true, false)),
        (false, true) => Some((false, true)),
        _ => every(&both).then_some((true, true)),
    };
    let (left, top, right, bottom) = (area.left(), area.top(), area.right(), area.bottom());
    let Some((falls, rises)) = kinds else {
        return dashes(tile, area, most);
    };

    // Bands between two lines, by where they begin and end, and by the rule for
    // where a line is at the top and at the bottom of the area.
    let mut all = vec![];
    let mut bands = |list: Vec<(usize, usize)>, shift: f32, from: f32, to: f32, kind: Band| {
        for (begin, long) in list {
            let (begin, long) = (begin as f32 + shift, long as f32);
            let first = ((from - begin - long) / 8.).floor();
            let last = ((to - begin) / 8.).ceil();
            all.push((begin, long, first, last, kind));
        }
    };
    bands(parts(row), 0., top, bottom, Band::Row);
    bands(parts(column), 0., left, right, Band::Column);
    if falls {
        // The middle of a pixel lies on its diagonal.
        let (from, to) = (left - bottom, right - top);
        bands(parts(falling), -0.5, from, to, Band::Falling);
    }
    if rises {
        let (from, to) = (left + top, right + bottom);
        bands(parts(rising), 0.5, from, to, Band::Rising);
    }
    // Nothing is built before it is known to fit.
    let count: f32 = all
        .iter()
        .map(|(_, _, first, last, _)| last - first + 1.)
        .sum();
    if count.is_nan() || count > most {
        return None;
    }
    let mut path = PathBuilder::new();
    for (begin, long, first, last, kind) in all {
        for i in first as i32..=last as i32 {
            let a = begin + i as f32 * 8.;
            let b = a + long;
            // All go around the same way, so where two of them meet there is
            // no hole.
            let corners = match kind {
                Band::Row => [(left, a), (right, a), (right, b), (left, b)],
                Band::Column => [(a, top), (b, top), (b, bottom), (a, bottom)],
                Band::Falling => [
                    (a + top, top),
                    (b + top, top),
                    (b + bottom, bottom),
                    (a + bottom, bottom),
                ],
                Band::Rising => [
                    (a - top, top),
                    (b - top, top),
                    (b - bottom, bottom),
                    (a - bottom, bottom),
                ],
            };
            path.move_to(corners[0].0, corners[0].1);
            for (x, y) in &corners[1..] {
                path.line_to(*x, *y);
            }
            path.close();
        }
    }
    Some((Lines::Bars(path.finish()?), count))
}

#[derive(Clone, Copy)]
enum Band {
    Row,
    Column,
    Falling,
    Rising,
}

/// Each row of the tile as a dashed line. Rows that are the same are one line.
fn dashes(tile: &Tile, area: sk::Rect, most: f32) -> Option<(Lines, f32)> {
    let rows = (area.height() / 8. + 2.).ceil();
    let first = (area.top() / 8.).floor() - 1.;
    let mut out = vec![];
    let mut count = 0.;
    let mut done = 0;
    while done < 8 {
        let long = tile[done..]
            .iter()
            .take_while(|r| **r == tile[done])
            .count();
        let row = parts(|x| is_set(tile, x, done));
        if let Some((begin, _)) = row.first().copied() {
            let mut dash = vec![];
            for (at, (from, long)) in row.iter().enumerate() {
                let next = row.get(at + 1).map_or(begin + 8, |next| next.0);
                dash.extend([*long as f32, (next - from - long) as f32]);
            }
            if row[0].1 == 8 {
                dash.clear();
            }
            let across = (area.width() / 8. + 1.) * row.len() as f32;
            count += (rows + 1.) * (1. + across / DASHES);
            if count.is_nan() || count > most {
                return None;
            }
            let x = begin as f32 + ((area.left() - begin as f32) / 8.).floor() * 8.;
            let mut path = PathBuilder::new();
            for i in 0..=rows as i32 {
                let y = (first + i as f32) * 8. + done as f32 + long as f32 / 2.;
                path.move_to(x, y);
                path.line_to(area.right() + 1., y);
            }
            out.push(Dashes {
                path: path.finish()?,
                width: long as f32,
                dash,
            });
        }
        done += long;
    }
    (!out.is_empty()).then_some((Lines::Dashes(out), count))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rosoom_core::hatch::FALLING;

    /// All pixels of the tile, drawn as lines, are those of the tile.
    fn assert_same(tile: Tile) {
        // Away from the corner of the page, also to the left of it.
        for (x, y) in [(0., 0.), (-13., 5.), (3., -21.)] {
            let area = sk::Rect::from_xywh(x, y, 40., 40.).unwrap();
            let mut pix = Pixmap::new(40, 40).unwrap();
            let there = Transform::from_translate(-x, -y);
            let mut paint = Paint {
                anti_alias: false,
                ..Default::default()
            };
            paint.set_color(rgba([0, 0, 0, 255]));
            match lines(&tile, area, 16384.).unwrap().0 {
                Lines::Bars(path) => {
                    pix.fill_path(&path, &paint, FillRule::Winding, there, None);
                }
                Lines::Dashes(list) => {
                    for Dashes { path, width, dash } in list {
                        let stroke = sk::Stroke {
                            width,
                            dash: sk::StrokeDash::new(dash, 0.),
                            ..Default::default()
                        };
                        pix.stroke_path(&path, &paint, &stroke, there, None);
                    }
                }
            }
            for (i, pixel) in pix.pixels().iter().enumerate() {
                let at = |v: usize, from: f32| (v as i32 + from as i32).rem_euclid(8) as usize;
                let (px, py) = (at(i % 40, x), at(i / 40, y));
                let here = is_set(&tile, px, py);
                assert_eq!(pixel.alpha() > 0, here, "{tile:02X?} {px} {py}");
            }
        }
    }

    #[test]
    fn lines_cover_the_pixels_of_the_tile() {
        for tile in [
            FALLING,
            // Rising lines, a grid, crossing lines and thick lines.
            [0x80, 0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40],
            [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0xFF, 0x10],
            [0x11, 0x0A, 0x04, 0x0A, 0x11, 0xA0, 0x40, 0xA0],
            [0x99, 0xCC, 0x66, 0x33, 0x99, 0xCC, 0x66, 0x33],
            [0x00, 0x00, 0xFF, 0xFF, 0x00, 0x00, 0xFF, 0xFF],
            // Dots, a chessboard, waves and a wall.
            [0x20, 0x00, 0x02, 0x00, 0x20, 0x00, 0x02, 0x00],
            [0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA],
            [0x33, 0xCC, 0xCC, 0x33, 0x33, 0xCC, 0xCC, 0x33],
            [0x55, 0xEE, 0x55, 0xBB, 0x55, 0xEE, 0x55, 0xBB],
        ] {
            assert_same(tile);
        }
        let area = sk::Rect::from_xywh(0., 0., 400., 400.).unwrap();
        assert!(lines(&FALLING, area, 10.).is_none());
        assert!(lines(&[0; 8], area, 16384.).is_none());
        assert!(lines(&[0x55; 8], area, 16384.).is_some());
        // Dashes count too, 32 of them as one line.
        let dots = [0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA];
        let (_, count) = lines(&dots, area, 16384.).unwrap();
        assert!((2_000. ..4_000.).contains(&count), "{count}");
        assert!(lines(&dots, area, count - 1.).is_none());
    }

    #[test]
    fn the_pictures_of_tiles_are_kept_up_to_a_limit() {
        let one = ([1, 2, 3, 255], [4, 5, 6, 255], FALLING, 2);
        let first = picture(one).unwrap();
        assert!(Arc::ptr_eq(&first, &picture(one).unwrap()));
        for red in 0..=255 {
            picture(([red, 2, 3, 255], [7, 8, 9, 255], FALLING, 1)).unwrap();
        }
        assert!(KEPT.lock().unwrap().len() <= KEPT_MOST);
        let again = picture(one).unwrap();
        assert!(!Arc::ptr_eq(&first, &again));
        assert_eq!(first.data(), again.data());
    }

    #[test]
    fn a_tile_grows_with_the_page_and_ends_as_one_color() {
        let (black, white) = ([0, 0, 0, 255], [255; 4]);
        let at = |scale: f32| look(black, white, &FALLING, scale).unwrap();
        assert!(matches!(at(0.3), Look::Mean([223, 223, 223, 255])));
        for (scale, times, whole) in [(1., 1., true), (1.5, 2., false), (3., 3., true)] {
            let Look::Tile(pix, large, exact) = at(scale) else {
                panic!("one color at {scale}")
            };
            assert_eq!((large, exact), (times, whole), "{scale}");
            assert_eq!(pix.width(), 8 * times as u32);
            let dark = pix.pixels().iter().filter(|p| p.red() == 0).count();
            assert_eq!(dark, 8 * (times * times) as usize);
        }
        let Look::Tile(pix, ..) = at(400.) else {
            panic!("one color")
        };
        assert_eq!(pix.width(), 128);
    }
}
