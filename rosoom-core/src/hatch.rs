// SPDX-License-Identifier: MPL-2.0
//! Hatch patterns: small tiles of two colors that repeat over a shape.
use crate::Color;

/// The rows of a tile of 8 by 8 pixels, from the top. The highest bit is the
/// left pixel. Bits that are set have the color of the foreground.
pub type Tile = [u8; 8];

/// Lines that fall to the right, one pixel thick.
pub const FALLING: Tile = [0x80, 0x40, 0x20, 0x10, 0x08, 0x04, 0x02, 0x01];

/// The fill patterns 2 to 24 of Visio.
const VISIO: [Tile; 23] = [
    [0x80, 0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40],
    [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0xFF, 0x10],
    [0x11, 0x0A, 0x04, 0x0A, 0x11, 0xA0, 0x40, 0xA0],
    [0x10, 0x08, 0x04, 0x02, 0x01, 0x80, 0x40, 0x20],
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xFF, 0x00],
    [0x20, 0x20, 0x20, 0x20, 0x20, 0x20, 0x20, 0x20],
    [0xBB, 0xEE, 0xBB, 0xEE, 0xBB, 0xEE, 0xBB, 0xEE],
    [0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA],
    [0x22, 0x88, 0x22, 0x88, 0x22, 0x88, 0x22, 0x88],
    [0x88, 0x00, 0x22, 0x00, 0x88, 0x00, 0x22, 0x00],
    [0x20, 0x00, 0x02, 0x00, 0x20, 0x00, 0x02, 0x00],
    [0x00, 0x00, 0xFF, 0xFF, 0x00, 0x00, 0xFF, 0xFF],
    [0x99, 0x99, 0x99, 0x99, 0x99, 0x99, 0x99, 0x99],
    [0x99, 0xCC, 0x66, 0x33, 0x99, 0xCC, 0x66, 0x33],
    [0xCC, 0x99, 0x33, 0x66, 0xCC, 0x99, 0x33, 0x66],
    [0x33, 0xCC, 0xCC, 0x33, 0x33, 0xCC, 0xCC, 0x33],
    [0xFF, 0x66, 0xFF, 0x99, 0xFF, 0x66, 0xFF, 0x99],
    [0xFF, 0x00, 0x00, 0x00, 0xFF, 0x00, 0x00, 0x00],
    [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11],
    [0x11, 0x88, 0x44, 0x22, 0x11, 0x88, 0x44, 0x22],
    [0x11, 0x22, 0x44, 0x88, 0x11, 0x22, 0x44, 0x88],
    [0x22, 0x22, 0x22, 0xFF, 0x22, 0x22, 0x22, 0xFF],
    [0x55, 0xEE, 0x55, 0xBB, 0x55, 0xEE, 0x55, 0xBB],
];

/// The tile of a fill pattern of Visio. The other numbers are plain colors and
/// gradients.
pub(crate) fn visio(pattern: f64) -> Option<Tile> {
    VISIO.get((pattern as usize).checked_sub(2)?).copied()
}

/// Whether this pixel of the tile, repeated without end, is in the foreground.
pub fn is_set(tile: &Tile, x: usize, y: usize) -> bool {
    tile[y % 8] & (0x80 >> (x % 8)) != 0
}

/// A color seen through another one. Both can be seen through.
pub fn over(top: Color, under: Color) -> Color {
    blend(top, f32::from(top[3]) / 255., under)
}

/// The one color that a hatch has from far away.
pub fn mean(foreground: Color, background: Color, tile: &Tile) -> Color {
    let set: u32 = tile.iter().map(|row| row.count_ones()).sum();
    let (a, b) = (over(foreground, background), background);
    let part = set as f32 / 64.;
    let clear = |c: Color, part: f32| f32::from(c[3]) / 255. * part;
    let (one, other) = (clear(a, part), clear(b, 1. - part));
    weigh(a, one, b, other)
}

fn blend(top: Color, much: f32, under: Color) -> Color {
    weigh(top, much, under, f32::from(under[3]) / 255. * (1. - much))
}
/// Two colors with how much there is of each. Together that is not over 1.
fn weigh(a: Color, one: f32, b: Color, other: f32) -> Color {
    let all = one + other;
    if all <= 0. {
        return [0; 4];
    }
    let mix = |at: usize| {
        let v = (f32::from(a[at]) * one + f32::from(b[at]) * other) / all;
        v.round() as u8
    };
    [mix(0), mix(1), mix(2), (all * 255.).round() as u8]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_number_has_its_pattern() {
        assert_eq!([0., 1., 25., 40., 999.].map(visio), [None; 5]);
        assert_eq!(visio(-3.), None);
        let set = |number: f64| -> u32 {
            let tile = visio(number).unwrap();
            tile.iter().map(|row| row.count_ones()).sum()
        };
        // One line in eight rows or columns, or along the diagonal.
        for number in [2., 5., 6., 7.] {
            assert_eq!(set(number), 8, "{number}");
        }
        for number in [9., 13., 14., 15., 16., 17.] {
            assert_eq!(set(number), 32, "{number}");
        }
        let down = |number: f64, step: usize| {
            let tile = visio(number).unwrap();
            (0..64).all(|i| {
                let (x, y) = (i % 8, i / 8);
                is_set(&tile, x, y) == is_set(&tile, x + step, y + 1)
            })
        };
        // Falling lines go to the right with each row, rising ones to the left.
        assert!([5., 15., 21.].iter().all(|n| down(*n, 1)));
        assert!([2., 16., 22.].iter().all(|n| down(*n, 7)));
        assert!([7., 14., 20.].iter().all(|n| down(*n, 0)));
    }

    /// All tiles as they look, up to six side by side, with the number of the
    /// first one. Those that are not lines are close to what Visio draws.
    #[test]
    fn the_tiles_look_like_this() {
        let mut seen = 0;
        for (first, picture) in [
            (
                2,
                "#....... ...#.... ...#...# ...#.... ........ ..#.....
                 .......# ...#.... ....#.#. ....#... ........ ..#.....
                 ......#. ...#.... .....#.. .....#.. ........ ..#.....
                 .....#.. ...#.... ....#.#. ......#. ........ ..#.....
                 ....#... ...#.... ...#...# .......# ........ ..#.....
                 ...#.... ...#.... #.#..... #....... ........ ..#.....
                 ..#..... ######## .#...... .#...... ######## ..#.....
                 .#...... ...#.... #.#..... ..#..... ........ ..#.....",
            ),
            (
                8,
                "#.###.## .#.#.#.# ..#...#. #...#... ..#..... ........
                 ###.###. #.#.#.#. #...#... ........ ........ ........
                 #.###.## .#.#.#.# ..#...#. ..#...#. ......#. ########
                 ###.###. #.#.#.#. #...#... ........ ........ ########
                 #.###.## .#.#.#.# ..#...#. #...#... ..#..... ........
                 ###.###. #.#.#.#. #...#... ........ ........ ........
                 #.###.## .#.#.#.# ..#...#. ..#...#. ......#. ########
                 ###.###. #.#.#.#. #...#... ........ ........ ########",
            ),
            (
                14,
                "#..##..# #..##..# ##..##.. ..##..## ######## ########
                 #..##..# ##..##.. #..##..# ##..##.. .##..##. ........
                 #..##..# .##..##. ..##..## ##..##.. ######## ........
                 #..##..# ..##..## .##..##. ..##..## #..##..# ........
                 #..##..# #..##..# ##..##.. ..##..## ######## ########
                 #..##..# ##..##.. #..##..# ##..##.. .##..##. ........
                 #..##..# .##..##. ..##..## ##..##.. ######## ........
                 #..##..# ..##..## .##..##. ..##..## #..##..# ........",
            ),
            (
                20,
                "...#...# ...#...# ...#...# ..#...#. .#.#.#.#
                 ...#...# #...#... ..#...#. ..#...#. ###.###.
                 ...#...# .#...#.. .#...#.. ..#...#. .#.#.#.#
                 ...#...# ..#...#. #...#... ######## #.###.##
                 ...#...# ...#...# ...#...# ..#...#. .#.#.#.#
                 ...#...# #...#... ..#...#. ..#...#. ###.###.
                 ...#...# .#...#.. .#...#.. ..#...#. .#.#.#.#
                 ...#...# ..#...#. #...#... ######## #.###.##",
            ),
        ] {
            let rows: Vec<Vec<&str>> = picture
                .lines()
                .map(|line| line.split_whitespace().collect())
                .collect();
            assert_eq!(rows.len(), 8);
            for at in 0..rows[0].len() {
                let tile = visio(f64::from(first) + at as f64).unwrap();
                for (y, row) in rows.iter().enumerate() {
                    let drawn: String = (0..8)
                        .map(|x| if is_set(&tile, x, y) { '#' } else { '.' })
                        .collect();
                    assert_eq!(drawn, row[at], "{} in row {y}", first + at as i32);
                }
                seen += 1;
            }
        }
        assert_eq!(seen, VISIO.len());
    }

    #[test]
    fn a_hatch_from_far_away_counts_its_pixels() {
        let (black, white) = ([0, 0, 0, 255], [255; 4]);
        assert_eq!(mean(black, white, &FALLING), [223, 223, 223, 255]);
        assert_eq!(mean(black, white, &[0xFF; 8]), black);
        assert_eq!(mean(black, white, &[0; 8]), white);
        // Clear parts have no color.
        assert_eq!(mean(black, [255, 255, 255, 0], &FALLING), [0, 0, 0, 32]);
        assert_eq!(mean([0; 4], [0; 4], &FALLING), [0; 4]);
        assert_eq!(over([0, 0, 0, 51], white), [204, 204, 204, 255]);
    }
}
