// SPDX-License-Identifier: MPL-2.0
//! The visible part of a picture, as draw.io's `clipPath` style describes it.
use crate::{Box2, Path};
use tiny_skia::PathBuilder;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Corners {
    /// The radius, in parts of the whole picture.
    Round(f32),
    Oval,
}

/// Position and size in parts of the whole picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Crop {
    pub part: Box2,
    pub corners: Corners,
}

impl Crop {
    /// None for a style that shows the whole picture, or that is not one of
    /// the rectangles, circles and ellipses that the crop tools write.
    pub fn read(style: &str) -> Option<Self> {
        let (kind, rest) = style.trim().split_once('(')?;
        let values: Vec<&str> = rest
            .split_once(')')?
            .0
            .split([' ', ','])
            .filter(|v| !v.is_empty())
            .collect();
        let value = |i: usize| match *values.get(i).or(values.last())? {
            "center" => Some(0.5),
            "top" | "left" => Some(0.),
            "bottom" | "right" => Some(1.),
            v => {
                let v = v.trim_end_matches('%').parse::<f32>().ok()?;
                v.is_finite().then(|| (v / 100.).clamp(0., 1.))
            }
        };
        let (part, corners) = match kind.trim() {
            "inset" => {
                let round = values.iter().position(|v| *v == "round");
                let sides = round.unwrap_or(values.len());
                // One to four sides, as in CSS.
                let side = |i: usize| match (sides, i) {
                    (1, _) => value(0),
                    (2, i) => value(i % 2),
                    (3, 3) => value(1),
                    (4, i) | (3, i) => value(i),
                    _ => None,
                };
                let (top, right, bottom, left) = (side(0)?, side(1)?, side(2)?, side(3)?);
                let part = Box2::new(left, top, 1. - left - right, 1. - top - bottom);
                let radius = round.map_or(Some(0.), |at| value(at + 1))?;
                (part, Corners::Round(radius))
            }
            "circle" => {
                let (r, x, y) = (value(0)?, value(2)?, value(3)?);
                (Box2::new(x - r, y - r, 2. * r, 2. * r), Corners::Oval)
            }
            "ellipse" => {
                let (rx, ry, x, y) = (value(0)?, value(1)?, value(3)?, value(4)?);
                (Box2::new(x - rx, y - ry, 2. * rx, 2. * ry), Corners::Oval)
            }
            _ => return None,
        };
        let crop = Self { part, corners };
        (part.w >= 0.001 && part.h >= 0.001 && !crop.is_whole()).then_some(crop)
    }

    pub fn is_whole(&self) -> bool {
        let b = self.part;
        self.corners == Corners::Round(0.)
            && [b.x, b.y, 1. - b.w, 1. - b.h]
                .iter()
                .all(|v| v.abs() < 0.0005)
    }

    pub fn style(&self) -> String {
        let b = self.part;
        let percent = |v: f32| {
            let v = (v.clamp(0., 1.) * 10000.).round() / 100.;
            format!("{v}%")
        };
        let round = match self.corners {
            Corners::Round(0.) => String::new(),
            Corners::Round(r) => format!(" round {}", percent(r)),
            Corners::Oval => " round 50%".into(),
        };
        format!(
            "inset({} {} {} {}{round})",
            percent(b.y),
            percent(1. - b.x - b.w),
            percent(1. - b.y - b.h),
            percent(b.x)
        )
    }

    /// Where the whole picture would be when this part of it fills `b`.
    pub fn whole(&self, b: Box2) -> Box2 {
        let (w, h) = (b.w / self.part.w, b.h / self.part.h);
        Box2::new(b.x - self.part.x * w, b.y - self.part.y * h, w, h)
    }

    /// The outline of the part, which fills `b`.
    pub fn outline(&self, b: Box2) -> Option<Path> {
        let rect = tiny_skia::Rect::from_xywh(b.x, b.y, b.w, b.h)?;
        let whole = self.whole(b);
        let (rx, ry) = match self.corners {
            Corners::Oval => (b.w / 2., b.h / 2.),
            Corners::Round(r) => ((r * whole.w).min(b.w / 2.), (r * whole.h).min(b.h / 2.)),
        };
        if rx <= 0. || ry <= 0. {
            return Some(PathBuilder::from_rect(rect));
        }
        // Control points of a quarter of an ellipse.
        let (kx, ky) = (rx * 0.447_715_3, ry * 0.447_715_3);
        let (l, t, r, d) = (b.x, b.y, b.x + b.w, b.y + b.h);
        let mut p = PathBuilder::new();
        p.move_to(l + rx, t);
        p.line_to(r - rx, t);
        p.cubic_to(r - kx, t, r, t + ky, r, t + ry);
        p.line_to(r, d - ry);
        p.cubic_to(r, d - ky, r - kx, d, r - rx, d);
        p.line_to(l + rx, d);
        p.cubic_to(l + kx, d, l, d - ky, l, d - ry);
        p.line_to(l, t + ry);
        p.cubic_to(l, t + ky, l + kx, t, l + rx, t);
        p.close();
        p.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_are_read_and_written() {
        let crop = Crop::read("inset(10% 20% 30% 40%)").unwrap();
        for (got, want) in [
            (crop.part.x, 0.4),
            (crop.part.y, 0.1),
            (crop.part.w, 0.4),
            (crop.part.h, 0.6),
        ] {
            assert!((got - want).abs() < 1e-5, "{crop:?}");
        }
        assert_eq!(crop.style(), "inset(10% 20% 30% 40%)");
        for same in [
            "inset(12.5% 0% 0% 3.25% round 5%)",
            "inset(0% 0% 0% 0% round 50%)",
        ] {
            assert_eq!(Crop::read(same).unwrap().style(), same);
        }
        let circle = Crop::read("circle(25% at 50% 50%)").unwrap();
        assert_eq!(circle.style(), "inset(25% 25% 25% 25% round 50%)");
        let oval = Crop::read("ellipse(25% 50% at center center)").unwrap();
        assert_eq!(oval.style(), "inset(0% 25% 0% 25% round 50%)");
        assert_eq!(
            Crop::read("inset(10%)").unwrap().style(),
            "inset(10% 10% 10% 10%)"
        );
    }

    #[test]
    fn nothing_to_crop() {
        for style in [
            "",
            "none",
            "inset(",
            "inset()",
            "inset(0% 0% 0% 0%)",
            "inset(60% 0% 60% 0%)",
            "inset(a b c d)",
            "inset(NaN% 0% 0% 0%)",
            "circle(0% at 50% 50%)",
            "polygon(0% 0%, 100% 0%, 50% 100%)",
        ] {
            assert_eq!(Crop::read(style), None, "{style}");
        }
    }

    #[test]
    fn the_part_fills_its_box() {
        let crop = Crop::read("inset(25% 50% 25% 0% round 10%)").unwrap();
        let b = Box2::new(100., 50., 80., 40.);
        assert_eq!(crop.whole(b), Box2::new(100., 30., 160., 80.));
        let path = crop.outline(b).unwrap().bounds();
        assert_eq!((path.left(), path.top()), (100., 50.));
        assert_eq!((path.right(), path.bottom()), (180., 90.));
    }
}
