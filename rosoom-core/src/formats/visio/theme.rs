// SPDX-License-Identifier: MPL-2.0
//! The themes of a Visio file. A theme has colors and six looks for shapes and
//! for connectors. A shape says with its quick style which color and which look
//! it takes, some of them by way of the variant that its page has.
//! [MS-VSDX] 2.2.7.4 describes them.
use super::*;

/// More than the lists of any theme have.
pub(super) const LIST: usize = 32;
/// The value of a cell that leaves the choice to the page or the group.
const OUTSIDE: u32 = 65534;
/// Colors that are nearer to each other than this cannot be told apart.
const CONTRAST: f64 = 0.1666;

/// The themes that count for a shape, by their numbers. 0 is no theme.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Scope {
    colors: u32,
    shapes: u32,
    connectors: u32,
    fonts: u32,
    /// The variant of the colors, and of the looks.
    tint: usize,
    look: usize,
}
impl Scope {
    /// Whether the colors are those of a theme.
    pub fn has_colors(&self) -> bool {
        self.colors != 0
    }
    /// What a page, a group or a shape says, or else what is around it.
    pub fn new<'v>(outer: Scope, get: impl Fn(&str) -> Option<&'v str>) -> Self {
        let read = |key: &str, outer: u32| {
            let own = get(key).and_then(|v| v.trim().parse().ok());
            own.filter(|v| *v != OUTSIDE).unwrap_or(outer)
        };
        let variant = |key: &str, outer: usize| read(key, outer as u32) as usize;
        Self {
            colors: read("ColorSchemeIndex", outer.colors),
            shapes: read("EffectSchemeIndex", outer.shapes),
            connectors: read("ConnectorSchemeIndex", outer.connectors),
            fonts: read("FontSchemeIndex", outer.fonts),
            tint: variant("VariationColorIndex", outer.tint),
            look: variant("VariationStyleIndex", outer.look),
        }
    }
}

/// A color that can depend on the one that a shape picks.
#[derive(Clone, Debug)]
pub(super) struct Tone {
    base: Base,
    changes: Vec<(Change, f64)>,
    /// The other color of a hatch pattern. Both are seen as one between them
    /// when the theme does not say which pattern of Visio it is.
    with: Option<Box<Tone>>,
}
#[derive(Clone, Copy, Debug)]
enum Base {
    Fixed(Color),
    Picked,
    /// One of `Colors::named`.
    Named(usize),
}
#[derive(Clone, Copy, Debug)]
enum Change {
    Tint,
    Shade,
    Alpha,
    Times(usize),
    Plus(usize),
}

/// Where a gradient comes from: a direction in degrees, clockwise from the
/// right, or a point in parts of the width and height, from the top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Way {
    Along(f64),
    Around(f64, f64),
}

#[derive(Clone, Debug)]
pub(super) enum Fills {
    None,
    Plain(Tone),
    Blend(Way, Vec<(f32, Tone)>),
}
impl Fills {
    pub fn tone(&self) -> Option<&Tone> {
        match self {
            Self::None => None,
            Self::Plain(tone) => Some(tone),
            Self::Blend(_, stops) => stops.first().map(|(_, tone)| tone),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Line {
    pub paint: Fills,
    /// In inches.
    pub width: f64,
    /// The numbers that Visio has for them.
    pub pattern: f64,
    pub rounding: f64,
    pub cap: Option<LineCap>,
    pub join: Option<LineJoin>,
    /// The kind and the size of the arrowheads.
    pub ends: [[f64; 2]; 2],
}

#[derive(Clone, Debug)]
pub(super) struct Letters {
    pub tone: Tone,
    pub style: f64,
}

/// The shadow of a look.
#[derive(Clone, Debug)]
pub(super) struct Shade {
    pub tone: Tone,
    /// In inches on paper. Down is negative.
    pub offset: (f64, f64),
    pub blur: f64,
    pub scale: f64,
}
impl Shade {
    fn new(node: Node) -> Self {
        let length = |key| value(node, key).unwrap_or(0.) / 914_400.;
        let turn = value(node, "dir").unwrap_or(0.) / 60_000.;
        let (y, x) = turn.to_radians().sin_cos();
        let far = length("dist");
        Self {
            tone: Tone::read(node),
            offset: (far * x, -far * y),
            blur: length("blurRad"),
            scale: part(node, "sx").unwrap_or(1.),
        }
    }
}

/// How shapes or connectors can look.
#[derive(Clone, Debug, Default)]
pub(super) struct Looks {
    id: Option<u32>,
    pub fills: Vec<(Fills, f64)>,
    pub lines: Vec<Line>,
    pub letters: Vec<Letters>,
    /// `None` for a look without a shadow.
    pub shades: Vec<Option<Shade>>,
    /// The number of a line, a fill, a font and an effect for each choice of a
    /// variant.
    variants: Vec<Vec<[usize; 4]>>,
}

#[derive(Clone, Debug)]
pub(super) struct Colors {
    id: Option<u32>,
    /// Dark, light, six accents, the background, and the second dark and light.
    pub named: [Color; 11],
    variants: Vec<Vec<Color>>,
}
pub(super) const BACKGROUND: usize = 8;

/// The fonts of a theme.
#[derive(Clone, Debug)]
pub(super) struct Faces {
    id: Option<u32>,
    /// Minor (body) and major (heading) faces, in that order.
    latin: [Option<String>; 2],
    complex: [Option<String>; 2],
}

#[derive(Default)]
pub(super) struct Themes {
    fonts: Vec<Faces>,
    colors: Vec<Colors>,
    shapes: Vec<Looks>,
    connectors: Vec<Looks>,
}

fn child<'a, 'b>(node: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    node.children().find(|n| tag(*n) == name)
}
/// What Visio adds to a part of a theme.
fn extra<'a, 'b>(node: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    let list = child(node, "extLst")?;
    list.children().find_map(|n| child(n, name))
}
fn value(node: Node, key: &str) -> Option<f64> {
    let v: f64 = field(node, key)?.trim().parse().ok()?;
    v.is_finite().then_some(v)
}
/// The number of a theme.
fn id(node: Option<Node>) -> Option<u32> {
    let node = node?;
    let own = (tag(node) == "schemeID").then_some(node);
    field(own.or_else(|| child(node, "schemeID"))?, "schemeEnum")?
        .parse()
        .ok()
}

/// A part of the whole, written in thousandths of a percent or as `50%`.
fn part(node: Node, key: &str) -> Option<f64> {
    let v = field(node, key)?.trim();
    let (v, whole) = v.strip_suffix('%').map_or((v, 100_000.), |v| (v, 100.));
    let v: f64 = v.trim().parse().ok()?;
    v.is_finite().then_some(v / whole)
}
/// A color by its name. DrawingML shortens some of the names that CSS has.
fn by_name(name: &str) -> Option<Color> {
    let short = [("dk", "dark"), ("lt", "light"), ("med", "medium")];
    let long = short.iter().find_map(|(short, long)| {
        let rest = name.strip_prefix(short)?;
        let is_word = rest.starts_with(|c: char| c.is_ascii_uppercase());
        is_word.then(|| format!("{long}{rest}"))
    });
    let name = long.unwrap_or_else(|| name.to_owned()).to_ascii_lowercase();
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let c: svgtypes::Color = name.parse().ok()?;
    (c.alpha == 255).then_some([c.red, c.green, c.blue, 255])
}

impl Tone {
    /// The two colors of a hatch pattern.
    pub fn both(&self) -> Option<(Tone, Tone)> {
        let back = self.with.as_deref()?.clone();
        let front = Tone {
            with: None,
            ..self.clone()
        };
        Some((front, back))
    }
    fn plain(base: Base) -> Self {
        Self {
            base,
            changes: vec![],
            with: None,
        }
    }
    /// The color in `node`, or the one that the shape picks when it cannot be
    /// read: a shape without any color could not be seen.
    fn read(node: Node) -> Self {
        Self::new(node).unwrap_or_else(|| Self::plain(Base::Picked))
    }
    fn new(node: Node) -> Option<Self> {
        let kinds = [
            "srgbClr",
            "sysClr",
            "schemeClr",
            "prstClr",
            "scrgbClr",
            "hslClr",
        ];
        let node = node.children().find(|n| kinds.contains(&tag(*n)))?;
        let base = match tag(node) {
            "srgbClr" => Base::Fixed(color(field(node, "val")?)?),
            "sysClr" => Base::Fixed(color(field(node, "lastClr")?)?),
            "prstClr" => Base::Fixed(by_name(field(node, "val")?)?),
            "scrgbClr" => {
                let one = |key| part(node, key).map(from_light);
                Base::Fixed([one("r")?, one("g")?, one("b")?, 255])
            }
            "hslClr" => {
                // The hue is in 60,000ths of a degree.
                let hue = value(node, "hue")? / 60_000. / 60.;
                Base::Fixed(from_hsl([hue, part(node, "sat")?, part(node, "lum")?], 255))
            }
            _ => match field(node, "val")? {
                "phClr" => Base::Picked,
                "dk1" | "tx1" => Base::Named(0),
                "lt1" | "bg1" => Base::Named(1),
                "dk2" | "tx2" => Base::Named(9),
                "lt2" | "bg2" => Base::Named(10),
                name => {
                    let at = name.strip_prefix("accent")?.parse::<usize>().ok()?;
                    Base::Named((1..=6).contains(&at).then_some(at + 1)?)
                }
            },
        };
        let change = |n: Node| {
            let kind = match tag(n) {
                "tint" => Change::Tint,
                "shade" => Change::Shade,
                "alpha" => Change::Alpha,
                "satMod" => Change::Times(1),
                "satOff" => Change::Plus(1),
                "lumMod" => Change::Times(2),
                "lumOff" => Change::Plus(2),
                _ => return None,
            };
            Some((kind, part(n, "val")?))
        };
        Some(Self {
            base,
            changes: node.children().filter_map(change).take(LIST).collect(),
            with: None,
        })
    }

    pub fn color(&self, picked: Color, colors: &Colors) -> Color {
        let mut out = match self.base {
            Base::Fixed(color) => color,
            Base::Picked => picked,
            Base::Named(at) => colors.named[at],
        };
        for (change, by) in &self.changes {
            match change {
                // Visio mixes light, not the numbers of the color.
                Change::Tint => {
                    let by = by.clamp(0., 1.);
                    out = lit(out, |v| v * by + 1. - by);
                }
                Change::Shade => out = lit(out, |v| v * by),
                Change::Alpha => out[3] = (by.clamp(0., 1.) * 255.).round() as u8,
                Change::Times(at) => {
                    let mut hsl = hsl(out);
                    hsl[*at] *= by;
                    out = from_hsl(hsl, out[3]);
                }
                Change::Plus(at) => {
                    let mut hsl = hsl(out);
                    hsl[*at] += by;
                    out = from_hsl(hsl, out[3]);
                }
            }
        }
        if let Some(other) = &self.with {
            let other = other.color(picked, colors);
            for (a, b) in out.iter_mut().zip(other) {
                *a = u8::midpoint(*a, b);
            }
        }
        out
    }
}

/// Change the light of a color, and not its transparency.
fn lit([r, g, b, a]: Color, change: impl Fn(f64) -> f64) -> Color {
    let one = |v: u8| {
        let v = f64::from(v) / 255.;
        let light = if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        };
        from_light(change(light))
    };
    [one(r), one(g), one(b), a]
}
/// The number that a color has for an amount of light, from 0 to 1.
fn from_light(light: f64) -> u8 {
    let light = light.clamp(0., 1.);
    let v = if light <= 0.0031308 {
        light * 12.92
    } else {
        1.055 * light.powf(1. / 2.4) - 0.055
    };
    (v * 255.).round() as u8
}
/// Hue from 0 to 6, saturation and luminance.
fn hsl(color: Color) -> [f64; 3] {
    let [r, g, b] = [0, 1, 2].map(|at| f64::from(color[at]) / 255.);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let (wide, light) = (most - least, (most + least) / 2.);
    if wide == 0. {
        return [0., 0., light];
    }
    let hue = if most == r {
        ((g - b) / wide).rem_euclid(6.)
    } else if most == g {
        (b - r) / wide + 2.
    } else {
        (r - g) / wide + 4.
    };
    [hue, wide / (1. - (2. * light - 1.).abs()), light]
}
fn from_hsl([hue, saturation, light]: [f64; 3], alpha: u8) -> Color {
    let light = light.clamp(0., 1.);
    let wide = (1. - (2. * light - 1.).abs()) * saturation.clamp(0., 1.);
    let one = |turn: f64| {
        let at = (hue + turn).rem_euclid(6.);
        let part = (2. - (at - 3.).abs()).clamp(0., 1.);
        let v = light + wide * (0.5 - part);
        (v * 255.).round() as u8
    };
    [one(0.), one(4.), one(2.), alpha]
}
pub(super) fn luminance(color: Color) -> f64 {
    hsl(color)[2]
}

impl Fills {
    /// The color that a shape picks, for a fill that cannot be read. Only
    /// `noFill` says that there is nothing.
    fn unread() -> Self {
        Self::Plain(Tone::plain(Base::Picked))
    }
    /// The fill of a shape or a line, which stands in `node`. `None` when the
    /// node is something else.
    fn new(node: Node) -> Option<Self> {
        match tag(node) {
            "noFill" => Some(Self::None),
            "blipFill" | "grpFill" => Some(Self::unread()),
            "solidFill" => Some(Self::Plain(Tone::read(node))),
            "pattFill" => {
                let tone = |key| child(node, key).and_then(Tone::new);
                Some(match (tone("fgClr"), tone("bgClr")) {
                    (Some(front), Some(back)) => Self::Plain(Tone {
                        with: Some(Box::new(back)),
                        ..front
                    }),
                    (Some(one), None) | (None, Some(one)) => Self::Plain(one),
                    (None, None) => Self::unread(),
                })
            }
            "gradFill" => {
                let stop = |n: Node| {
                    let at = value(n, "pos")? / 100_000.;
                    Some((at.clamp(0., 1.) as f32, Tone::read(n)))
                };
                let list = child(node, "gsLst").into_iter();
                let list = list.flat_map(|n| n.children());
                let stops = in_order(list.filter_map(stop).collect());
                let way = match child(node, "path") {
                    Some(path) => {
                        let room = child(path, "fillToRect");
                        let side = |key: &str| {
                            let v = room.and_then(|n| value(n, key)).unwrap_or(0.);
                            v / 100_000.
                        };
                        let middle = |a: f64, b: f64| ((a + 1. - b) / 2.).clamp(0., 1.);
                        let x = middle(side("l"), side("r"));
                        Way::Around(x, middle(side("t"), side("b")))
                    }
                    None => {
                        let line = child(node, "lin").and_then(|n| value(n, "ang"));
                        Way::Along(line.unwrap_or(0.) / 60_000.)
                    }
                };
                Some(if stops.is_empty() {
                    Self::unread()
                } else {
                    Self::Blend(way, stops)
                })
            }
            _ => None,
        }
    }
}

/// The colors of a gradient from its start to its end. Of too many, the last one
/// stays: it is the color of a whole side.
pub(super) fn in_order<T>(mut stops: Vec<(f32, T)>) -> Vec<(f32, T)> {
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    if stops.len() > LIST {
        stops.drain(LIST - 1..stops.len() - 1);
    }
    stops
}

impl Looks {
    fn new(scheme: Node, theme: Node, connector: bool) -> Self {
        let pick = |a: &'static str, b: &'static str| if connector { b } else { a };
        let list = |node: Option<Node>, kind: &'static str| -> Vec<_> {
            let all = node.into_iter().flat_map(|n| n.children());
            let all = all.filter(|n| tag(*n) == kind).take(LIST);
            all.map(|n| n.id()).collect()
        };
        let node = |id| scheme.document().get_node(id);
        let own = extra(theme, "fillStyles").filter(|_| !connector);
        let patterns = list(own, "fillProps");
        let fills = child(scheme, "fillStyleLst").into_iter();
        let fills = fills.flat_map(|n| n.children()).filter(Node::is_element);
        let fills = fills.take(LIST).enumerate().map(|(at, n)| {
            let pattern = patterns.get(at).and_then(|id| value(node(*id)?, "pattern"));
            let fill = Fills::new(n).unwrap_or_else(Fills::unread);
            (fill, pattern.unwrap_or(1.))
        });
        let lines = list(child(scheme, "lnStyleLst"), "ln");
        let more = extra(theme, "lineStyles");
        let name = pick("fmtSchemeLineStyles", "fmtConnectorSchemeLineStyles");
        let more = list(more.and_then(|n| child(n, name)), "lineStyle");
        // The first one is for a shape without a look.
        let before = usize::from(more.len() > lines.len());
        let line = |(at, id): (usize, &roxmltree::NodeId)| {
            let line = node(*id)?;
            let more = more.get(at + before).and_then(|id| node(*id));
            let more = more.and_then(|n| child(n, "lineEx"));
            let get = |key: &str, or: f64| more.and_then(|n| value(n, key)).unwrap_or(or);
            let paint = line.children().find_map(Fills::new);
            let dash = child(line, "prstDash").and_then(|n| field(n, "val"));
            let dash = match dash {
                None | Some("solid") => 1.,
                Some("sysDot" | "dot") => 10.,
                Some("dashDot" | "sysDashDot") => 11.,
                Some("lgDashDotDot" | "sysDashDotDot") => 12.,
                Some("lgDash") => 2.,
                Some("lgDashDot") => 4.,
                Some(_) => 9.,
            };
            Some(Line {
                paint: paint.unwrap_or_else(Fills::unread),
                width: value(line, "w").unwrap_or(9525.) / 914_400.,
                pattern: get("pattern", dash),
                rounding: get("rndg", 0.),
                join: line.children().find_map(|n| match tag(n) {
                    "round" => Some(LineJoin::Round),
                    "bevel" => Some(LineJoin::Bevel),
                    "miter" => Some(LineJoin::Miter),
                    _ => None,
                }),
                cap: match field(line, "cap") {
                    Some("rnd") => Some(LineCap::Round),
                    Some("sq") => Some(LineCap::Square),
                    Some("flat") => Some(LineCap::Butt),
                    _ => None,
                },
                ends: [("start", "startSize"), ("end", "endSize")]
                    .map(|(kind, size)| [get(kind, 0.), get(size, 2.)]),
            })
        };
        let fonts = extra(theme, "fontStylesGroup");
        let fonts = fonts.and_then(|n| child(n, pick("fontStyles", "connectorFontStyles")));
        let letters = list(fonts, "fontProps");
        // Each keeps its place: the others are found by their number.
        let letters = letters.iter().filter_map(|id| {
            let n = node(*id)?;
            let tone = child(n, "color").and_then(Tone::new);
            Some(Letters {
                tone: tone.unwrap_or_else(|| Tone::plain(Base::Picked)),
                style: value(n, "style").unwrap_or(0.),
            })
        });
        let variant = |id: &roxmltree::NodeId| {
            let styles = node(*id).into_iter().flat_map(|n| n.children());
            let styles = styles.filter(|n| tag(*n) == "varStyle").take(LIST);
            let number = |n: Node, key: &str| value(n, key).unwrap_or(0.) as usize;
            styles
                .map(|n| ["lineIdx", "fillIdx", "fontIdx", "effectIdx"].map(|key| number(n, key)))
                .collect()
        };
        let variants = list(
            extra(theme, "variationStyleSchemeLst"),
            "variationStyleScheme",
        );
        let effects = child(scheme, "effectStyleLst").into_iter();
        let effects = effects.flat_map(|n| n.children());
        let effects = effects.filter(|n| tag(*n) == "effectStyle").take(LIST);
        let shades = effects.map(|n| {
            let shadow = child(child(n, "effectLst")?, "outerShdw")?;
            Some(Shade::new(shadow))
        });
        let name = pick("fmtSchemeEx", "fmtConnectorSchemeEx");
        Self {
            id: id(extra(theme, name)),
            fills: fills.collect(),
            lines: lines.iter().enumerate().filter_map(line).collect(),
            letters: letters.collect(),
            shades: shades.collect(),
            variants: variants.iter().map(variant).collect(),
        }
    }

    /// Which look a shape takes, counted from 0. `part` is 0 for its line, 1 for
    /// its fill, 2 for its text and 3 for its shadow.
    fn at(&self, matrix: u32, part: usize, variant: usize) -> Option<usize> {
        let at = match matrix {
            100..=103 => self.variants.get(variant)?.get(matrix as usize - 100)?[part],
            _ => matrix as usize,
        };
        at.checked_sub(1)
    }
}

impl Faces {
    fn new(node: Node) -> Self {
        let name = |n: Node| face(field(n, "typeface")?).map(str::to_owned);
        // The text of shapes has the font for text, not the one for titles.
        let sets = ["minorFont", "majorFont"].map(|set| child(node, set));
        let arabic = |set: Node| {
            let own = child(set, "cs").and_then(name);
            own.or_else(|| {
                let mut all = set.children().filter(|n| tag(*n) == "font");
                all.find(|n| field(*n, "script") == Some("Arab"))
                    .and_then(name)
            })
        };
        Self {
            id: id(extra(node, "schemeID")),
            latin: sets.map(|set| child(set?, "latin").and_then(name)),
            complex: sets.map(|set| set.and_then(arabic)),
        }
    }

    pub fn pick(&self, complex: bool, major: bool) -> Option<&str> {
        let pair = if complex { &self.complex } else { &self.latin };
        let at = usize::from(major);
        pair[at].as_deref().or(pair[1 - at].as_deref())
    }
}

/// The name of a font. A number stands for one that the file does not name,
/// and `+mn-lt` for one of a theme.
pub(super) fn face(name: &str) -> Option<&str> {
    let name = name.trim();
    let is_name = name.starts_with(|c: char| c.is_alphanumeric()) && name.parse::<f64>().is_err();
    (is_name && name.len() <= 96).then_some(name)
}

impl Colors {
    fn new(node: Node) -> Self {
        let fixed = |n: Node| {
            let tone = Tone::new(n)?;
            let Base::Fixed(color) = tone.base else {
                return None;
            };
            Some(color)
        };
        let named = |key: &str, or: Color| child(node, key).and_then(fixed).unwrap_or(or);
        let (black, white) = ([0, 0, 0, 255], [255; 4]);
        let (dark, light) = (named("dk1", black), named("lt1", white));
        let back = extra(node, "bkgnd").and_then(fixed);
        let variant = |n: Node| {
            let mut list: Vec<Color> = n.children().filter_map(fixed).take(7).collect();
            // A variant of one color: Visio takes the first for all of them.
            if matches!(field(n, "monotone"), Some("1" | "true"))
                && let Some(first) = list.first().copied()
            {
                list.fill(first);
            }
            list
        };
        let variants = extra(node, "variationClrSchemeLst").into_iter();
        let variants = variants.flat_map(|n| n.children()).filter(Node::is_element);
        Self {
            id: id(extra(node, "schemeID")),
            named: [
                dark,
                light,
                named("accent1", dark),
                named("accent2", dark),
                named("accent3", dark),
                named("accent4", dark),
                named("accent5", dark),
                named("accent6", dark),
                back.unwrap_or(white),
                named("dk2", dark),
                named("lt2", light),
            ],
            variants: variants.take(LIST).map(variant).collect(),
        }
    }

    /// The color with the number that a quick style has for it.
    fn pick(&self, number: u32, variant: usize) -> Option<Color> {
        match number {
            0..=8 => Some(self.named[number as usize]),
            100..=106 => {
                let colors = self.variants.get(variant)?;
                colors.get(number as usize - 100).copied()
            }
            _ => None,
        }
    }
}

/// What a shape takes from its themes for its line, its fill, its text or its
/// shadow.
#[derive(Clone, Copy)]
pub(super) struct Quick<'a> {
    pub colors: &'a Colors,
    picked: Color,
    looks: Option<&'a Looks>,
    /// `None` when only the color is from the theme.
    at: Option<usize>,
    /// The shape asks for the color alone, without a look.
    pub bare: bool,
}
impl<'a> Quick<'a> {
    pub fn fill(&self) -> Option<&'a (Fills, f64)> {
        self.looks?.fills.get(self.at?)
    }
    pub fn line(&self) -> Option<&'a Line> {
        self.looks?.lines.get(self.at?)
    }
    pub fn letters(&self) -> Option<&'a Letters> {
        self.looks?.letters.get(self.at?)
    }
    /// Its shadow, or `Some(None)` when it has none.
    pub fn shade(&self) -> Option<Option<&'a Shade>> {
        Some(self.looks?.shades.get(self.at?)?.as_ref())
    }
    pub fn color(&self, tone: Option<&Tone>) -> Color {
        tone.map_or(self.picked, |tone| tone.color(self.picked, self.colors))
    }
}

impl Themes {
    pub fn add(&mut self, theme: Node) {
        let Some(theme) = child(theme, "themeElements") else {
            return;
        };
        self.fonts
            .extend(child(theme, "fontScheme").map(Faces::new));
        self.colors
            .extend(child(theme, "clrScheme").map(Colors::new));
        self.shapes
            .extend(child(theme, "fmtScheme").map(|n| Looks::new(n, theme, false)));
        self.connectors
            .extend(extra(theme, "fmtConnectorScheme").map(|n| Looks::new(n, theme, true)));
    }
    pub fn is_empty(&self) -> bool {
        self.colors.is_empty()
    }
    pub fn faces(&self, scope: Scope) -> Option<&Faces> {
        find(&self.fonts, scope.fonts, |f| f.id)
    }
    /// `color` and `matrix` are the numbers of the quick style, and `part` is 0
    /// for a line, 1 for a fill, 2 for a text and 3 for a shadow.
    pub fn quick(
        &self,
        scope: Scope,
        connector: bool,
        part: usize,
        (color, matrix): (u32, u32),
    ) -> Option<Quick<'_>> {
        let colors = find(&self.colors, scope.colors, |c| c.id)?;
        let own = connector.then(|| find(&self.connectors, scope.connectors, |l| l.id));
        let looks = own.flatten();
        let looks = looks.or_else(|| find(&self.shapes, scope.shapes, |l| l.id));
        Some(Quick {
            colors,
            picked: colors.pick(color, scope.tint)?,
            looks,
            at: looks.and_then(|looks| looks.at(matrix, part, scope.look)),
            bare: matrix == 0,
        })
    }
}

/// The part of the theme with this number. A file of another program can have
/// one theme and no number for it.
fn find<T>(list: &[T], number: u32, id: impl Fn(&T) -> Option<u32>) -> Option<&T> {
    if number == 0 {
        return None;
    }
    let own = list.iter().find(|one| id(one) == Some(number));
    own.or_else(|| match list {
        [only] if id(only).is_none() => Some(only),
        _ => None,
    })
}

/// A color of a theme that can be told from the background, when a shape asks
/// for that: itself, or white on a dark background, or the one of `others` that
/// stands out most.
pub(super) fn readable(own: Color, background: Color, others: &[Color]) -> Color {
    let back = luminance(background);
    let apart = |color: &Color| (luminance(*color) - back).abs();
    if apart(&own) >= CONTRAST {
        own
    } else if back <= 0.7292 {
        [255; 4]
    } else {
        // The first one wins when two are the same.
        let most = others.iter().rev();
        most.max_by(|a, b| apart(a).total_cmp(&apart(b)))
            .copied()
            .unwrap_or(own)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRAY: Color = [165, 165, 165, 255];

    fn tone(xml: &str) -> Tone {
        let doc = Xml::parse(xml).unwrap();
        Tone::new(doc.root_element()).unwrap()
    }
    fn colors() -> Colors {
        let doc = Xml::parse("<clrScheme/>").unwrap();
        Colors::new(doc.root_element())
    }

    /// Visio has written these results into the drawing `title-and-star`.
    #[test]
    fn a_darker_color_is_the_one_that_visio_makes() {
        let blue = [0x5B, 0x9B, 0xD5, 255];
        let shade = |by: u32| {
            let xml = format!("<a><schemeClr val='phClr'><shade val='{by}'/></schemeClr></a>");
            tone(&xml).color(blue, &colors())
        };
        assert_eq!(shade(75_000), [0x4F, 0x88, 0xBB, 255]);
        assert_eq!(shade(50_000), [0x41, 0x71, 0x9C, 255]);
        assert_eq!(shade(100_000), blue);
    }

    #[test]
    fn other_changes_go_the_right_way() {
        let change = |name: &str, by: u32| {
            let xml = format!("<a><schemeClr val='phClr'><{name} val='{by}'/></schemeClr></a>");
            tone(&xml).color([200, 100, 50, 255], &colors())
        };
        for name in ["tint", "satMod", "lumMod", "alpha"] {
            assert_eq!(change(name, 100_000), [200, 100, 50, 255], "{name}");
        }
        assert_eq!(change("tint", 0), [255; 4]);
        assert_eq!(change("satMod", 0), [125, 125, 125, 255]);
        assert_eq!(change("lumMod", 0), [0, 0, 0, 255]);
        assert_eq!(change("lumOff", 100_000), [255; 4]);
        assert_eq!(change("alpha", 50_000), [200, 100, 50, 128]);
        // Half of the light of a color, with the same hue.
        assert_eq!(change("lumMod", 50_000), [100, 50, 25, 255]);
    }

    #[test]
    fn every_hue_comes_back() {
        for color in [
            [255, 0, 0, 255],
            [250, 240, 10, 9],
            [20, 200, 30, 255],
            [0, 180, 190, 255],
            [30, 40, 220, 255],
            [210, 20, 190, 255],
            GRAY,
            [0, 0, 0, 0],
        ] {
            assert_eq!(from_hsl(hsl(color), color[3]), color);
        }
    }

    #[test]
    fn every_kind_of_color_is_read() {
        for (xml, color) in [
            ("<prstClr val='black'/>", [0, 0, 0, 255]),
            ("<prstClr val='dkBlue'/>", [0, 0, 139, 255]),
            ("<prstClr val='ltGray'/>", [211, 211, 211, 255]),
            ("<prstClr val='medOrchid'/>", [186, 85, 211, 255]),
            ("<prstClr val='mediumOrchid'/>", [186, 85, 211, 255]),
            ("<scrgbClr r='100000' g='0' b='21586'/>", [255, 0, 128, 255]),
            ("<scrgbClr r='100%' g='0%' b='0%'/>", [255, 0, 0, 255]),
            (
                "<hslClr hue='7200000' sat='100000' lum='50000'/>",
                [0, 255, 0, 255],
            ),
        ] {
            let read = tone(&format!("<a>{xml}</a>"));
            assert_eq!(read.color(GRAY, &colors()), color, "{xml}");
        }
        for xml in ["", "<prstClr val='nothing'/>", "<srgbClr/>", "<b/>"] {
            let doc = format!("<a>{xml}</a>");
            let doc = Xml::parse(&doc).unwrap();
            let read = Tone::read(doc.root_element());
            assert_eq!(read.color(GRAY, &colors()), GRAY, "{xml}");
        }
    }

    #[test]
    fn the_last_color_of_a_long_gradient_stays() {
        let stops = (0..100u8).map(|at| (f32::from(at) / 99., at)).collect();
        let short = in_order(stops);
        assert_eq!(short.len(), LIST);
        assert_eq!((short[0].1, short[LIST - 1]), (0, (1., 99)));
    }

    #[test]
    fn a_color_near_the_background_gives_way() {
        let (white, blue) = ([255; 4], [0x5B, 0x9B, 0xD5, 255]);
        let near = [254, 255, 255, 255];
        assert_eq!(readable(blue, white, &[GRAY]), blue);
        assert_eq!(readable(near, white, &[near, blue, GRAY]), blue);
        assert_eq!(readable(blue, blue, &[GRAY]), white);
    }

    #[test]
    fn a_damaged_theme_is_only_empty() {
        for xml in [
            "<a/>",
            "<a><themeElements/></a>",
            "<a><themeElements><clrScheme/><fmtScheme/></themeElements></a>",
            "<a><themeElements><clrScheme><dk1/><extLst><ext><variationClrSchemeLst><b/></variationClrSchemeLst></ext></extLst></clrScheme><fmtScheme><fillStyleLst><gradFill/><solidFill/></fillStyleLst><lnStyleLst><ln w='x'/></lnStyleLst><effectStyleLst><effectStyle/><effectStyle><effectLst><outerShdw dist='x' sx=''/></effectLst></effectStyle></effectStyleLst></fmtScheme></themeElements></a>",
        ] {
            let doc = Xml::parse(xml).unwrap();
            let mut themes = Themes::default();
            themes.add(doc.root_element());
            let scope = Scope::new(Scope::default(), |_| Some("3"));
            for part in 0..4 {
                for number in [0, 1, 100, 103, 7_000] {
                    let quick = themes.quick(scope, false, part, (number, number));
                    let shade = quick.and_then(|quick| quick.shade()).flatten();
                    assert!(shade.is_none_or(|shade| shade.offset == (0., 0.)));
                }
            }
        }
    }
}
