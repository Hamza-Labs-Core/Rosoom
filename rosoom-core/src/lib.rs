// SPDX-License-Identifier: MPL-2.0
//! GUI-independent drawing primitives. Coordinates use CSS pixels, origin at top left.
pub mod arrow;
pub mod cloud;
pub mod compare;
mod crop;
pub mod edit;
mod effects;
mod embedded;
pub use embedded::ScreenPhoto;
mod figures;
mod formats;
pub mod hatch;
#[cfg(not(target_arch = "wasm32"))]
pub mod hub;
pub mod import;
pub mod label;
pub mod layout;
pub mod libraries;
pub mod math;
mod network;
#[cfg(not(target_arch = "wasm32"))]
mod new_name;
pub mod packs;
pub mod panel;
pub mod photo;
pub mod picture;
mod placeholders;
mod plain_ink;
pub mod policy;
mod preserve;
pub mod recovery;
pub mod refusal;
mod sections;
pub mod shapes;
pub mod templates;
mod text_layout;
pub mod write;
use anyhow::{Result, bail, ensure};
use betteroffice_drawingml::{self as dml, GeometryPathCommand as C};
pub use dml::PresetPathFill;
pub use formats::visio::{
    MAX_STENCIL_MASTERS, VisioLayer, VisioMaster, VisioPage, VisioShape, VisioStencil,
    read_visio_stencil, visio_has_macros,
};
pub use formats::{office::parse_drawingml, parse, parse_as, svg::max_scale};
pub use placeholders::{Now, Shown};
pub use usvg::tiny_skia_path::{LineCap, LineJoin};
mod geometry;
pub use geometry::{ConnectionSite, PresetGeometry, preset_geometry};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Arrow {
    #[default]
    Triangle,
    Open,
    Stealth,
    Diamond,
    Oval,
    Classic,
    ClassicThin,
    Block,
    BlockThin,
    OpenThin,
    Async,
    OpenAsync,
    DiamondThin,
    DoubleBlock,
    ErOne,
    ErMandOne,
    ErMany,
    ErOneToMany,
    ErZeroToOne,
    ErZeroToMany,
    Cross,
    Dash,
    CirclePlus,
    HalfCircle,
    Box,
    BaseDash,
    Circle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ConnectorCurve {
    #[default]
    Straight,
    Rounded {
        radius: f32,
    },
    /// draw.io quadratic B-spline through waypoints.
    Curved,
    /// Single smooth cubic Bezier curve (`[start, c1, c2, end]`).
    SmoothCubic,
}
/// draw.io's `jumpStyle` and `jumpSize`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Jump {
    pub kind: JumpKind,
    pub size: f32,
}
impl Jump {
    pub const SIZE: f32 = 6.;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JumpKind {
    Arc,
    Gap,
    Sharp,
    Line,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum FillRule {
    #[default]
    Winding,
    EvenOdd,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Anchor {
    Top,
    #[default]
    Middle,
    Bottom,
}
#[derive(Clone, Debug)]
pub struct SvgTree(pub Arc<usvg::Tree>);
impl std::ops::Deref for SvgTree {
    type Target = usvg::Tree;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl PartialEq for SvgTree {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
            || self.to_string(&Default::default()) == other.to_string(&Default::default())
    }
}

use std::sync::Arc;
pub use usvg;
pub use usvg::tiny_skia_path::{Path, PathBuilder, Transform};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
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
#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    Photo(Arc<ScreenPhoto>),
    Solid(Color),
    Radial {
        center: (f32, f32),
        radius: f32,
        stops: Vec<(f32, Color)>,
    },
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
    /// A tile of page pixels that repeats, laid from the corner of the page.
    /// The foreground is painted over the background.
    Hatch {
        foreground: Color,
        background: Color,
        tile: hatch::Tile,
    },
}
/// The profile of a draw.io edge, independent of its route.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineShape {
    #[default]
    Connector,
    Link,
    FlexArrow,
}
impl LineShape {
    pub fn default_width(self) -> f32 {
        if self == Self::Link { 4. } else { 10. }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub line_shape: LineShape,
    pub line_width: Option<f32>,
    /// Dash lengths are stored in pixels. Relative patterns scale with edits to width.
    pub fixed_dash: bool,
    pub cap: LineCap,
    pub join: LineJoin,
    pub miter: f32,
    pub dash_offset: f32,
    pub start_kind: Arrow,
    pub end_kind: Arrow,
    pub start_fill: bool,
    pub end_fill: bool,
    /// Optional explicit marker size in CSS px (draw.io `startSize`/`endSize`).
    pub start_size: Option<f32>,
    pub end_size: Option<f32>,
    /// Marker length in multiples of stroke width when explicit size is `None`.
    pub arrow_size: f32,
    /// Outward border inset at start/end so tips kiss the outside edge of shape borders.
    pub start_inset: f32,
    pub end_inset: f32,
    /// The room that draw.io's `sourcePerimeterSpacing` and
    /// `targetPerimeterSpacing` leave between a shape and the line.
    pub start_space: f32,
    pub end_space: f32,
    pub color: Color,
    pub width: f32,
    pub dash: Vec<f32>,
    pub start_arrow: bool,
    pub end_arrow: bool,
    /// Path smoothing mode for connectors (`Straight`, `Rounded`, `Curved`, `SmoothCubic`).
    pub curve: ConnectorCurve,
    /// Transparent cutout rectangle along the shaft behind a centered edge label.
    pub label_gap: Option<Box2>,
    /// The same behind labels that have a place of their own.
    pub gaps: Vec<Box2>,
    /// How this connector passes over the ones below it, and where it meets them.
    pub jump: Option<Jump>,
    pub crossings: Vec<(f32, f32)>,
    /// Use Rosoom's refined slim slightly-rounded arrowheads and fitted round-cap dashes.
    pub sleek: bool,
    /// Preserve fractional border coverage on imported shapes.
    pub preserve_border: bool,
    /// Deterministic displacement of connector shaft control points in page pixels.
    pub sketch: f32,
    /// Paint a shadow behind this connector, excluding its caption.
    pub shadow: bool,
    /// What fills the ring of draw.io's "zero" ends, at the start and at the end:
    /// white, and dark on a dark page.
    pub paper: [[u8; 3]; 2],
}
impl Stroke {
    /// Distance between the rails of a link or across the body of a flex arrow.
    pub fn body_width(&self) -> f32 {
        if self.line_shape == LineShape::Connector {
            return 0.;
        }
        self.line_width
            .unwrap_or_else(|| self.line_shape.default_width())
            + (self.width - 1.).max(0.)
    }
}

impl Default for Stroke {
    fn default() -> Self {
        Self {
            line_shape: LineShape::Connector,
            line_width: None,
            fixed_dash: true,
            color: INK,
            width: 1.5,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter: 4.,
            dash_offset: 0.,
            start_kind: Arrow::Triangle,
            end_kind: Arrow::Triangle,
            start_fill: true,
            end_fill: true,
            start_size: None,
            end_size: None,
            arrow_size: 7.,
            start_inset: 0.,
            end_inset: 0.,
            start_space: 0.,
            end_space: 0.,
            dash: vec![],
            start_arrow: false,
            end_arrow: false,
            curve: ConnectorCurve::Straight,
            label_gap: None,
            gaps: vec![],
            jump: None,
            crossings: vec![],
            sleek: false,
            preserve_border: false,
            sketch: 0.,
            shadow: false,
            paper: [[255; 3]; 2],
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub role: PresetPathFill,
    pub rule: FillRule,
    pub path: Path,
    pub fill: Option<Fill>,
    pub stroke: Option<Stroke>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct TextBox {
    pub runs: Vec<label::Run>,
    pub no_wrap: bool,
    /// Keep a frame heading on one line, marking overflow explicitly.
    pub ellipsize: bool,
    pub align: Align,
    pub anchor: Anchor,
    /// Left, top, right and bottom padding in page pixels.
    pub insets: [f32; 4],
    pub font: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub eastern_digits: bool,
    pub bounds: Box2,
    pub text: String,
    pub size: f32,
    pub color: Color,
    pub rtl: Option<bool>,
    /// Where paragraphs stand or are read in another way than `align` and `rtl`
    /// say, in the order of the text. Each one goes on to the next.
    pub paragraphs: Vec<Paragraph>,
    /// The file names no colour for it. Lowering a page settles this.
    pub plain_ink: bool,
    /// The colour of a line around its letters, where they lie on something
    /// dark and on something light. It is only shown, and never in a file.
    pub halo: Option<Color>,
    /// Render draw.io LaTeX and AsciiMath delimiters (`$$...$$`, `\(...\)`, `\[...\]`, `` `...` ``).
    pub math: bool,
}
impl TextBox {
    #[inline]
    pub fn has_math(&self) -> bool {
        self.math && math::may_contain_math(&self.text)
    }
}
/// How the lines of a part of a label stand, from the byte `start` on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paragraph {
    pub start: usize,
    pub align: Align,
    pub rtl: Option<bool>,
}
impl Default for TextBox {
    fn default() -> Self {
        Self {
            runs: vec![],
            no_wrap: false,
            ellipsize: false,
            align: Align::Center,
            anchor: Anchor::Middle,
            insets: [0.; 4],
            font: String::new(),
            bold: false,
            italic: false,
            underline: false,
            eastern_digits: false,
            bounds: Box2::default(),
            text: String::new(),
            size: 16.,
            color: INK,
            rtl: None,
            paragraphs: vec![],
            plain_ink: false,
            halo: None,
            math: false,
        }
    }
}
impl Fill {
    /// Linear gradient across the projected bounds, clockwise degrees from +x.
    pub fn angled(b: Box2, degrees: f32, stops: Vec<(f32, Color)>) -> Self {
        let (y, x) = degrees.to_radians().sin_cos();
        let len = (b.w * x.abs() + b.h * y.abs()) / 2.;
        let (a, c) = b.center();
        Self::Linear {
            start: (a - len * x, c - len * y),
            end: (a + len * x, c + len * y),
            stops,
        }
    }
}
impl Shape {
    pub fn recolor(&mut self, c: Color) {
        if self.fill.is_none() {
            return;
        }
        let k = match self.role {
            PresetPathFill::Lighten => 0.4,
            PresetPathFill::LightenLess => 0.2,
            PresetPathFill::Darken => -0.4,
            PresetPathFill::DarkenLess => -0.2,
            _ => 0.,
        };
        let mut rgb = c;
        for v in &mut rgb[..3] {
            let n = *v as f32;
            *v = (n + k * if k > 0. { 255. - n } else { n }).round() as u8
        }
        self.fill = Some(Fill::Solid(rgb))
    }
}
/// Return positioned glyph outlines or an equivalent vector subtree.
pub trait TextEngine {
    fn layout(&self, text: &TextBox) -> Result<Vec<Item>>;
}
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Shape(Shape),
    Connector {
        points: Vec<(f32, f32)>,
        stroke: Stroke,
    },
    Text(TextBox),
    Group {
        opacity: f32,
        transform: Transform,
        clip: Option<Path>,
        items: Vec<Item>,
    },
    Svg(SvgTree),
    /// The shadow of the shape after it. A page with too much to draw can go
    /// without it, so it never takes the room of a shape.
    Shadow(Vec<Item>),
    Placeholder {
        bounds: Box2,
        reference: String,
    },
}
/// Draw.io destinations and pointer targets retained in the read-only viewer.
#[derive(Clone, Debug, PartialEq)]
pub struct CellTarget {
    pub id: String,
    pub bounds: Box2,
    pub line: Vec<(f32, f32)>,
    pub link: String,
    pub hint: String,
}

impl CellTarget {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        if self.line.is_empty() {
            return self.bounds.contains(x, y);
        }
        self.line.windows(2).any(|pair| {
            let ((a, b), (c, d)) = (pair[0], pair[1]);
            let (u, v) = (c - a, d - b);
            let t = (((x - a) * u + (y - b) * v) / (u * u + v * v).max(f32::EPSILON)).clamp(0., 1.);
            (x - a - u * t).hypot(y - b - v * t) <= 5.
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub diagram_id: Option<String>,
    pub targets: Vec<CellTarget>,
    pub name: String,
    pub width: f32,
    pub height: f32,
    /// Canvas paint, excluded from content extents.
    pub background: Option<Color>,
    pub items: Vec<Item>,
    pub links: Vec<(Box2, String)>,
    /// Present only on imported Visio pages.
    pub visio: Option<std::sync::Arc<VisioPage>>,
    /// Read-only Visio notes, with optional shape number.
    pub comments: Vec<(Option<u32>, edit::comments::Message)>,
}
impl Page {
    pub fn new(name: &str, width: f32, height: f32) -> Self {
        Self {
            name: name.into(),
            width,
            height,
            background: None,
            items: vec![],
            links: vec![],
            diagram_id: None,
            targets: vec![],
            visio: None,
            comments: vec![],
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
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Document {
    pub pages: Vec<Page>,
    pub external: Vec<String>,
    /// What the pages leave out.
    pub unshown: Vec<Unshown>,
}
/// A part of a file that is not in the picture of its page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unshown {
    /// Counted from 0.
    pub page: usize,
    pub part: Part,
    /// What the file calls it, or nothing.
    pub name: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    VisioData,
    VisioLink,
    Background,
    /// A picture, with its format when the file says it.
    Picture(String),
    /// An object of another program.
    Object,
    Ink,
    /// A line or curve, with the kind that the file gives.
    Outline(String),
    /// A shape with values that cannot be used.
    Shape,
    /// What a shape would take from its master.
    Master,
    /// A page, which is empty or left out.
    Page,
    /// A page of more than 32 MB or 3 million nodes and attributes, or one after
    /// the first 256 MB or 12 million of a file.
    Large {
        together: bool,
    },
    /// The colors of a theme that the file names and does not have.
    Theme,
    /// The other shapes of a page that has too many.
    Rest,
    /// The other shadows of a page, or of a file, that has too many.
    Shadows,
    /// Embedded macros that were deliberately left unexecuted.
    Macros,
    /// 3D scenes or extruded objects.
    ThreeD,
    /// Animations, transitions or media elements.
    Animation,
    /// Interactive form controls.
    FormControl,
    /// External image links that are not fetched offline.
    ExternalPicture,
    /// Custom geometry equations that cannot be evaluated losslessly.
    CustomGeometry,
    /// Skew/shear transforms that editable boxes do not carry.
    SkewTransform,
    /// Unreadable or unsupported legacy binary records.
    BinaryRecord(String),
}

/// Resolve a DrawingML prstGeom into paintable layers. Adjustments use raw
/// DrawingML values (50000 = 50%, angles in 1/60000 degree).
pub fn preset(name: &str, b: Box2, adjustments: &[(&str, f64)]) -> Result<Vec<Shape>> {
    let layers = build_preset(name, b, adjustments)?;
    ensure!(
        layers.iter().all(|l| l
            .path
            .points()
            .iter()
            .all(|p| p.x.abs() <= 100000. && p.y.abs() <= 100000.)),
        "preset output bounds"
    );
    Ok(layers)
}
fn build_preset(name: &str, b: Box2, adjustments: &[(&str, f64)]) -> Result<Vec<Shape>> {
    let line = matches!(name, "line" | "lineInv" | "straightConnector1")
        || name.starts_with("bentConnector")
        || name.starts_with("curvedConnector");
    ensure!(
        b.w >= 0.
            && b.h >= 0.
            && (line || b.w > 0. && b.h > 0.)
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
    if let Some(layers) = geometry::override_paths(name, b, adjustments)? {
        return Ok(layers);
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
                role: layer.fill,
                rule: FillRule::Winding,
                path,
                fill,
                stroke: layer.stroke.then(Stroke::default),
            });
        }
    }
    ensure!(!shapes.is_empty(), "empty geometry");
    Ok(shapes)
}

pub use formats::svg::{
    MAX_SVG_FONT_BYTES, MAX_SVG_FONT_FACES, MAX_SVG_FONT_FILES, SvgFonts,
    options as local_svg_options,
};

/// Maximum source bytes, including pictures retained for lossless save.
pub const MAX_DOCUMENT_BYTES: usize = 80 * 1024 * 1024;
pub const FILE_TOO_LARGE: &str = "This file is larger than 80 MB, the most Rosoom can open. / حجم هذا الملف أكبر من 80 MB، وهو أقصى حجم يمكن لرسوم فتحه.";
pub const TOO_MANY_PARTS: &str = "This file has more than 20,000 parts, the most Rosoom can open. / في هذا الملف أكثر من 20,000 جزء، وهو أقصى عدد يمكن لرسوم فتحه.";

#[cfg(not(target_arch = "wasm32"))]
pub fn read_document(path: &std::path::Path) -> Result<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    ensure!(len <= MAX_DOCUMENT_BYTES as u64, FILE_TOO_LARGE);
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(MAX_DOCUMENT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_DOCUMENT_BYTES, FILE_TOO_LARGE);
    Ok(bytes)
}
