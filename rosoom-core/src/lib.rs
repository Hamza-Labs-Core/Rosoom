//! GUI-independent drawing primitives. Coordinates use CSS pixels, origin at top left.
mod formats;
use anyhow::{Result, bail, ensure};
use betteroffice_drawingml::{self as dml, GeometryPathCommand as C, PresetPathFill};
pub use formats::parse;
use std::sync::Arc;
pub use usvg;
pub use usvg::tiny_skia_path::{Path, PathBuilder, Transform};

#[derive(Debug, Clone, Copy)]
pub struct Box2 {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Box2 {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn center(self) -> (f32, f32) {
        (self.x + self.w / 2., self.y + self.h / 2.)
    }
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x <= self.x + self.w && y <= self.y + self.h
    }
}
/// Straight RGBA in sRGB.
pub type Color = [u8; 4];
pub const INK: Color = [35, 57, 82, 255];
#[derive(Clone, Debug)]
pub enum Fill {
    Solid(Color),
    Linear {
        start: (f32, f32),
        end: (f32, f32),
        stops: Vec<(f32, Color)>,
    },
    /// Premultiplied RGBA, tiled at native size or stretched over the path bounds.
    Image {
        width: u32,
        height: u32,
        rgba: Arc<[u8]>,
        repeat: bool,
    },
    Hatch {
        foreground: Color,
        background: Color,
    },
}
#[derive(Clone, Debug)]
pub struct Stroke {
    pub color: Color,
    pub width: f32,
    pub dash: Vec<f32>,
    pub start_arrow: bool,
    pub end_arrow: bool,
}
impl Default for Stroke {
    fn default() -> Self {
        Self {
            color: INK,
            width: 1.5,
            dash: vec![],
            start_arrow: false,
            end_arrow: false,
        }
    }
}
#[derive(Clone, Debug)]
pub struct Shape {
    pub path: Path,
    pub fill: Option<Fill>,
    pub stroke: Option<Stroke>,
}
#[derive(Clone, Debug)]
pub struct TextBox {
    pub bounds: Box2,
    pub text: String,
    pub size: f32,
    pub color: Color,
    pub rtl: Option<bool>,
}
/// Return positioned glyph outlines or an equivalent vector subtree.
pub trait TextEngine {
    fn layout(&self, text: &TextBox) -> Result<Vec<Item>>;
}
#[derive(Clone, Debug)]
pub enum Item {
    Shape(Shape),
    Connector {
        points: Vec<(f32, f32)>,
        stroke: Stroke,
    },
    Text(TextBox),
    Group {
        transform: Transform,
        clip: Option<Path>,
        items: Vec<Item>,
    },
    Svg(Arc<usvg::Tree>),
    Placeholder {
        bounds: Box2,
        reference: String,
    },
}
#[derive(Clone, Debug)]
pub struct Page {
    pub name: String,
    pub width: f32,
    pub height: f32,
    pub items: Vec<Item>,
    pub links: Vec<(Box2, String)>,
}
impl Page {
    pub fn new(name: &str, width: f32, height: f32) -> Self {
        Self {
            name: name.into(),
            width,
            height,
            items: vec![],
            links: vec![],
        }
    }
    pub fn hit(&self, x: f32, y: f32) -> Option<&str> {
        self.links
            .iter()
            .rev()
            .find(|(b, _)| b.contains(x, y))
            .map(|(_, s)| s.as_str())
    }
}
#[derive(Default, Clone, Debug)]
pub struct Document {
    pub pages: Vec<Page>,
    pub external: Vec<String>,
}

/// Resolve a DrawingML prstGeom into paintable layers. Adjustments use raw
/// DrawingML values (50000 = 50%, angles in 1/60000 degree).
pub fn preset(name: &str, b: Box2, adjustments: &[(&str, f64)]) -> Result<Vec<Shape>> {
    ensure!(
        b.w > 0.
            && b.h > 0.
            && [b.x, b.y, b.w, b.h]
                .iter()
                .all(|n| n.is_finite() && n.abs() <= 100000.)
            && adjustments.len() <= 32,
        "invalid preset frame"
    );
    let mut adj = std::collections::HashMap::new();
    for &(k, v) in adjustments {
        ensure!(v.is_finite() && v.abs() <= 21600000., "invalid adjustment");
        adj.insert(k.to_owned(), v / 100000.);
    }
    let ratio = f64::from(b.w) / f64::from(b.h);
    ensure!((0.00001..=100000.).contains(&ratio), "extreme aspect");
    let layers = if let Some(paths) = dml::preset_geometry_layers(name, &adj, ratio) {
        paths
    } else if let Some(commands) = dml::preset_geometry_to_path(name, &adj, ratio) {
        vec![dml::PresetGeometryPath {
            commands,
            stroke: true,
            fill: PresetPathFill::Normal,
        }]
    } else {
        bail!("unknown preset {name}")
    };
    let x0 = |v: f64| b.x + b.w * v as f32;
    let y0 = |v: f64| b.y + b.h * v as f32;
    let mut shapes = vec![];
    for layer in layers {
        let mut p = PathBuilder::new();
        for c in layer.commands {
            match c {
                C::Move { x, y } => p.move_to(x0(x), y0(y)),
                C::Line { x, y } => p.line_to(x0(x), y0(y)),
                C::Quad { cpx, cpy, x, y } => p.quad_to(x0(cpx), y0(cpy), x0(x), y0(y)),
                C::Cubic {
                    cp1x,
                    cp1y,
                    cp2x,
                    cp2y,
                    x,
                    y,
                } => p.cubic_to(x0(cp1x), y0(cp1y), x0(cp2x), y0(cp2y), x0(x), y0(y)),
                C::Close => p.close(),
            }
        }
        if let Some(path) = p.finish() {
            let fill = match layer.fill {
                PresetPathFill::None => None,
                PresetPathFill::Darken | PresetPathFill::DarkenLess => {
                    Some(Fill::Solid([151, 188, 222, 255]))
                }
                PresetPathFill::Lighten | PresetPathFill::LightenLess => {
                    Some(Fill::Solid([236, 246, 255, 255]))
                }
                _ => Some(Fill::Solid([213, 232, 250, 255])),
            };
            shapes.push(Shape {
                path,
                fill,
                stroke: layer.stroke.then(Stroke::default),
            });
        }
    }
    ensure!(!shapes.is_empty(), "empty geometry");
    Ok(shapes)
}

pub use formats::svg::options as local_svg_options;
