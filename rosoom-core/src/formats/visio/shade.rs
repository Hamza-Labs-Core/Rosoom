// SPDX-License-Identifier: MPL-2.0
//! The shadows of shapes. One is the outline of the shape, or of all that is in
//! a group, moved and in one color. A soft edge is made of a few of them, each
//! a little larger than the one before.
use super::*;

/// Shadows of a page, and what those of a file can have together. They are not
/// counted with the shapes, so a shape is never left out for a shadow.
pub(super) const SHADES: usize = 2_000;
pub(super) const SHADE_COST: usize = 400_000;
/// How many outlines a soft shadow is made of.
const SOFT: usize = 4;
/// The farthest and the softest that Visio has, in inches.
const FAR: f64 = 200. / 72.;
const BLUR: f64 = 100. / 72.;

/// Where a shadow falls.
#[derive(Clone, Copy, Debug)]
pub(super) struct Cast {
    /// 1 is a plain one and 2 one that leans, which is drawn as a plain one. 3
    /// is inside the shape.
    pub kind: f64,
    /// In inches on paper, whatever way the shape is turned. Up is positive.
    pub offset: P,
    pub scale: f64,
}
impl Default for Cast {
    fn default() -> Self {
        Self {
            kind: 1.,
            offset: (0.125, -0.125),
            scale: 1.,
        }
    }
}
impl Cast {
    /// What the sheet of a page says for all shapes that do not say it.
    pub fn of_page(cell: impl Fn(&str) -> Option<f64>) -> Self {
        let plain = Self::default();
        Self {
            kind: cell("ShdwType").unwrap_or(plain.kind),
            offset: (
                cell("ShdwOffsetX").unwrap_or(plain.offset.0),
                cell("ShdwOffsetY").unwrap_or(plain.offset.1),
            ),
            scale: cell("ShdwScaleFactor").unwrap_or(plain.scale),
        }
    }
}

pub(super) struct Shadow {
    pub color: Color,
    pub cast: Cast,
    /// In inches.
    pub blur: f64,
    /// The shapes in a group have none of their own.
    pub alone: bool,
}

impl Reader<'_, '_, '_> {
    /// Put the shadow of what was drawn since `start` behind it.
    pub(super) fn shade(&mut self, start: usize, shadow: &Shadow) {
        if self.state.shades >= SHADES {
            let items = &self.state.items[start..];
            if !self.state.unshaded && items.iter().any(casts) {
                self.say_unshaded();
            }
            return;
        }
        let [r, g, b, alpha] = shadow.color;
        let mut parts = vec![];
        outlines(&self.state.items[start..], [r, g, b, 255], &mut parts);
        let Some([left, top, right, bottom]) = bounds(&parts) else {
            return;
        };
        let cost = scene_cost(&parts);
        let blur = (shadow.blur.clamp(0., BLUR) * DPI) as f32;
        // When there is less room, the edges are hard.
        let soft = blur >= 1. && self.state.shade_cost + cost * SOFT <= SHADE_COST / 2;
        let count = if soft { SOFT } else { 1 };
        let cost = self.state.shade_cost + cost * count;
        if cost > SHADE_COST {
            self.say_unshaded();
            return;
        }

        let (x, y) = shadow.cast.offset;
        let (x, y) = (x.clamp(-FAR, FAR) * DPI, y.clamp(-FAR, FAR) * DPI);
        let scale = shadow.cast.scale;
        let scale = if scale > 0. { scale.min(2.) as f32 } else { 1. };
        let middle = ((left + right) / 2., (top + bottom) / 2.);
        let there = Transform::from_translate(middle.0 + x as f32, middle.1 - y as f32)
            .pre_scale(scale, scale)
            .pre_translate(-middle.0, -middle.1);
        let layer = |at: usize| {
            // Half of the soft edge is inside the outline.
            let parts = if soft {
                let more = blur * (0.5 - at as f32 / (SOFT - 1) as f32);
                parts.iter().filter_map(|part| wider(part, more)).collect()
            } else {
                parts.clone()
            };
            // Each adds as much as the others where all lie over each other, and
            // together they have the color of the shadow.
            let step = f32::from(alpha) / 255. / count as f32;
            one(parts, there, step / (1. - step * at as f32))
        };
        let layers: Vec<Item> = (0..count).filter_map(layer).collect();
        if !layers.is_empty() {
            self.state.shade_cost = cost;
            self.state.shades += 1;
            self.state.items.insert(start, Item::Shadow(layers));
        }
    }

    fn say_unshaded(&mut self) {
        if !self.state.unshaded {
            self.state.unshaded = true;
            self.state.name(Part::Shadows, "");
        }
    }
}

/// Whether it has an outline for a shadow.
fn casts(item: &Item) -> bool {
    match item {
        Item::Shape(shape) => is_filled(shape) || shape.stroke.is_some(),
        Item::Connector { .. } => true,
        _ => false,
    }
}

fn is_filled(shape: &Shape) -> bool {
    match shape.fill {
        None | Some(Fill::Image { .. } | Fill::Photo(_)) => false,
        Some(Fill::Solid(c)) => c[3] > 0,
        Some(_) => true,
    }
}

/// A part whose sides are so much farther out, or nothing when none is left.
fn wider(part: &Item, more: f32) -> Option<Item> {
    let [left, top, right, bottom] = bounds(std::slice::from_ref(part))?;
    let by = |size: f32| {
        if size > 1. {
            (size + 2. * more) / size
        } else {
            1.
        }
    };
    let (x, y) = (by(right - left), by(bottom - top));
    if x <= 0. || y <= 0. {
        return None;
    }
    let middle = ((left + right) / 2., (top + bottom) / 2.);
    let grow = Transform::from_translate(middle.0, middle.1)
        .pre_scale(x, y)
        .pre_translate(-middle.0, -middle.1);
    Some(match part {
        Item::Shape(shape) => Item::Shape(Shape {
            path: shape.path.clone().transform(grow)?,
            ..shape.clone()
        }),
        Item::Connector { points, stroke } => {
            let place = |(px, py): &(f32, f32)| {
                (
                    middle.0 + (px - middle.0) * x,
                    middle.1 + (py - middle.1) * y,
                )
            };
            Item::Connector {
                points: points.iter().map(place).collect(),
                stroke: stroke.clone(),
            }
        }
        other => other.clone(),
    })
}

/// All parts together, so that none is seen through another one.
fn one(parts: Vec<Item>, there: Transform, opacity: f32) -> Option<Item> {
    // A width of nothing cannot be turned back.
    if parts.is_empty() || there.sx <= 0. || there.sy <= 0. {
        return None;
    }
    if let [Item::Shape(shape)] = &parts[..]
        && let Some(Fill::Solid([r, g, b, _])) = shape.fill
    {
        let alpha = (opacity * 255.).round() as u8;
        return Some(Item::Shape(Shape {
            path: shape.path.clone().transform(there)?,
            fill: Some(Fill::Solid([r, g, b, alpha])),
            ..shape.clone()
        }));
    }
    Some(Item::Group {
        opacity,
        transform: there,
        clip: None,
        items: parts,
    })
}

/// What casts a shadow, in one color. Pictures and texts cast none.
fn outlines(items: &[Item], color: Color, out: &mut Vec<Item>) {
    // The last one that is filled. Lines on it add nothing.
    let mut filled = None;
    for item in items {
        match item {
            Item::Shape(shape) => {
                let has_fill = is_filled(shape);
                let b = shape.path.bounds();
                if has_fill {
                    filled = Some(b);
                } else if shape.stroke.is_none()
                    || filled.is_some_and(|f| {
                        b.left() >= f.left() - 1.
                            && b.top() >= f.top() - 1.
                            && b.right() <= f.right() + 1.
                            && b.bottom() <= f.bottom() + 1.
                    })
                {
                    continue;
                }
                out.push(Item::Shape(Shape {
                    role: PresetPathFill::Normal,
                    rule: shape.rule,
                    path: shape.path.clone(),
                    fill: has_fill.then_some(Fill::Solid(color)),
                    stroke: shape
                        .stroke
                        .clone()
                        .filter(|_| !has_fill)
                        .map(|s| Stroke { color, ..s }),
                }));
            }
            Item::Connector { points, stroke } => {
                let [r, g, b, _] = color;
                out.push(Item::Connector {
                    points: points.clone(),
                    stroke: Stroke {
                        color,
                        // The room for a label is a hole in the line only.
                        gaps: vec![],
                        paper: [[r, g, b]; 2],
                        ..stroke.clone()
                    },
                });
            }
            _ => {}
        }
    }
}

/// Left, top, right and bottom.
fn bounds(parts: &[Item]) -> Option<[f32; 4]> {
    let mut all: Option<[f32; 4]> = None;
    let mut add = |[left, top, right, bottom]: [f32; 4]| {
        let [a, b, c, d] = all.unwrap_or([left, top, right, bottom]);
        all = Some([a.min(left), b.min(top), c.max(right), d.max(bottom)]);
    };
    for part in parts {
        match part {
            Item::Shape(shape) => {
                let b = shape.path.bounds();
                add([b.left(), b.top(), b.right(), b.bottom()]);
            }
            Item::Connector { points, .. } => {
                points.iter().for_each(|(x, y)| add([*x, *y, *x, *y]));
            }
            _ => {}
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_seen_casts_a_shadow() {
        let shape = |fill, stroke| {
            let place = Box2::new(0., 0., 40., 20.);
            let shape = crate::preset("rect", place, &[]).unwrap().remove(0);
            Item::Shape(Shape {
                fill,
                stroke,
                ..shape
            })
        };
        let picture = Fill::Image {
            width: 1,
            height: 1,
            rgba: vec![0; 4].into(),
            repeat: false,
        };
        let line = || Some(Stroke::default());
        for (item, wanted) in [
            (shape(None, None), false),
            (shape(Some(picture.clone()), None), false),
            (shape(Some(Fill::Solid([9, 9, 9, 0])), None), false),
            (shape(Some(Fill::Solid([9, 9, 9, 9])), None), true),
            (shape(None, line()), true),
            (shape(Some(picture), line()), true),
        ] {
            let mut parts = vec![];
            outlines(std::slice::from_ref(&item), [0, 0, 0, 255], &mut parts);
            assert_eq!((casts(&item), !parts.is_empty()), (wanted, wanted));
        }
    }
}
