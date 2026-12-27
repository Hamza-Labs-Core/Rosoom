// SPDX-License-Identifier: MPL-2.0
//! How connectors look: arrowheads, dashes, width, colour and opacity, for one
//! connector or for all that are selected. The next connector looks the same.
use super::*;
use rosoom_core::INK;
use rosoom_core::edit::{DiagramEdge, Restyle, RouteKind, Terminal};
use rosoom_core::{Jump, JumpKind, LineShape, Stroke};

/// An arrowhead and whether it is filled.
type Head = Option<(Arrow, bool)>;

/// Every arrowhead of draw.io, with its names in English and Arabic.
const HEADS: [(Head, &str, &str); 35] = [
    (None, "None", "بلا رأس"),
    (Some((Arrow::Classic, true)), "Classic", "كلاسيكي"),
    (
        Some((Arrow::ClassicThin, true)),
        "Thin classic",
        "كلاسيكي رفيع",
    ),
    (Some((Arrow::Triangle, true)), "Triangle", "مثلث"),
    (Some((Arrow::BlockThin, true)), "Thin triangle", "مثلث رفيع"),
    (Some((Arrow::Open, true)), "Open", "مفتوح"),
    (Some((Arrow::OpenThin, true)), "Thin open", "مفتوح رفيع"),
    (Some((Arrow::Async, true)), "Half triangle", "نصف مثلث"),
    (Some((Arrow::OpenAsync, true)), "Half open", "نصف مفتوح"),
    (
        Some((Arrow::DoubleBlock, true)),
        "Double triangle",
        "مثلث مزدوج",
    ),
    (Some((Arrow::Oval, true)), "Dot", "نقطة"),
    (Some((Arrow::Diamond, true)), "Diamond", "معيّن"),
    (
        Some((Arrow::DiamondThin, true)),
        "Thin diamond",
        "معيّن رفيع",
    ),
    (
        Some((Arrow::Classic, false)),
        "Hollow classic",
        "كلاسيكي مفرّغ",
    ),
    (
        Some((Arrow::ClassicThin, false)),
        "Hollow thin classic",
        "كلاسيكي رفيع مفرّغ",
    ),
    (
        Some((Arrow::Triangle, false)),
        "Hollow triangle",
        "مثلث مفرّغ",
    ),
    (
        Some((Arrow::BlockThin, false)),
        "Hollow thin triangle",
        "مثلث رفيع مفرّغ",
    ),
    (
        Some((Arrow::Async, false)),
        "Hollow half triangle",
        "نصف مثلث مفرّغ",
    ),
    (
        Some((Arrow::DoubleBlock, false)),
        "Hollow double triangle",
        "مثلث مزدوج مفرّغ",
    ),
    (Some((Arrow::Oval, false)), "Hollow dot", "نقطة مفرّغة"),
    (Some((Arrow::Diamond, false)), "Hollow diamond", "معيّن مفرّغ"),
    (
        Some((Arrow::DiamondThin, false)),
        "Hollow thin diamond",
        "معيّن رفيع مفرّغ",
    ),
    (Some((Arrow::Box, false)), "Square", "مربع"),
    (Some((Arrow::HalfCircle, false)), "Half circle", "نصف دائرة"),
    (Some((Arrow::Circle, false)), "Circle", "دائرة"),
    (
        Some((Arrow::CirclePlus, false)),
        "Circle with plus",
        "دائرة بعلامة زائد",
    ),
    (Some((Arrow::Cross, false)), "Cross", "علامة ضرب"),
    (Some((Arrow::Dash, false)), "Slash", "شرطة مائلة"),
    (Some((Arrow::BaseDash, false)), "Bar", "شرطة قائمة"),
    (Some((Arrow::ErOne, false)), "One", "واحد"),
    (Some((Arrow::ErMandOne, false)), "Exactly one", "واحد فقط"),
    (Some((Arrow::ErMany, false)), "Many", "متعدد"),
    (
        Some((Arrow::ErOneToMany, false)),
        "One or more",
        "واحد أو أكثر",
    ),
    (
        Some((Arrow::ErZeroToOne, false)),
        "Zero or one",
        "صفر أو واحد",
    ),
    (
        Some((Arrow::ErZeroToMany, false)),
        "Zero or more",
        "صفر أو أكثر",
    ),
];

fn head_of(stroke: &Stroke, start: bool) -> Head {
    let (on, kind, filled) = if start {
        (stroke.start_arrow, stroke.start_kind, stroke.start_fill)
    } else {
        (stroke.end_arrow, stroke.end_kind, stroke.end_fill)
    };
    on.then_some((kind, filled))
}

/// The place of an arrowhead in the list.
fn head_index(stroke: &Stroke, start: bool) -> usize {
    let Some((kind, filled)) = head_of(stroke, start) else {
        return 0;
    };
    let kind = match kind {
        Arrow::Stealth => Arrow::Classic,
        Arrow::Block => Arrow::Triangle,
        kind => kind,
    };
    let same = |exact: bool| {
        HEADS.iter().position(
            |(head, ..)| matches!(head, Some((k, f)) if *k == kind && (!exact || *f == filled)),
        )
    };
    // An open or a crossed head has nothing to fill.
    same(true).or_else(|| same(false)).unwrap_or(1)
}

/// Read the same cardinality as the arrowhead picker, including for imported lines.
pub(super) fn cardinality(stroke: &Stroke, start: bool, rtl: bool) -> Option<&'static str> {
    let (kind, _) = head_of(stroke, start)?;
    match kind {
        Arrow::ErOne
        | Arrow::ErMandOne
        | Arrow::ErMany
        | Arrow::ErOneToMany
        | Arrow::ErZeroToOne
        | Arrow::ErZeroToMany => {
            let (_, en, ar) = HEADS[head_index(stroke, start)];
            Some(if rtl { ar } else { en })
        }
        _ => None,
    }
}

/// The pattern of a dash button for a line of this width: whole, dashed,
/// dotted, long dashes, dash and dot.
fn dash(index: usize, width: f32) -> Result<Vec<f32>> {
    let part = |v: f32| (v * width.max(1.)).min(128.);
    Ok(match index {
        0 => vec![],
        1 => vec![part(3.), part(3.)],
        2 => vec![part(1.), part(2.)],
        3 => vec![part(8.), part(4.)],
        4 => vec![part(6.), part(2.), part(1.), part(2.)],
        _ => bail!("unknown dash"),
    })
}

fn dash_index(stroke: &Stroke) -> i32 {
    let Some(first) = stroke.dash.first() else {
        return 0;
    };
    let first = first / stroke.width.max(1.);
    if stroke.dash.len() > 2 {
        4
    } else if first < 2. {
        2
    } else if first < 7. {
        1
    } else {
        3
    }
}

/// A short line with the arrowhead at one end.
fn head_art(index: usize, start: bool, dark: bool) -> Result<Image> {
    thread_local! {
        static ART: RefCell<std::collections::HashMap<(usize, bool, bool), Image>> = RefCell::default();
    }
    if let Some(art) = ART.with_borrow(|all| all.get(&(index, start, dark)).cloned()) {
        return Ok(art);
    }
    let (w, h) = (48., 24.);
    let mut doc = DiagramSession::new_blank(w, h)?;
    let (from, to) = (Terminal::Point(6., 12.), Terminal::Point(42., 12.));
    let id = doc.connect(0, 0, from, to, RouteKind::Straight, "")?;
    let kind = HEADS.get(index).context("unknown arrowhead")?.0;
    let ink = if dark { [236, 241, 249, 255] } else { INK };
    let changes = [
        Restyle::Color(ink),
        Restyle::Width(1.5),
        Restyle::Head {
            start: !start,
            kind: None,
        },
        Restyle::Head { start, kind },
    ];
    doc.restyle(0, &[id], &changes)?;
    let frame = rosoom_render::render_surface(
        &doc.pages()[0].lower()?,
        96,
        48,
        rosoom_core::Transform::from_scale(2., 2.),
        &rosoom_render::LocalText,
        &|| false,
        true,
    )?;
    let art = Image::from_rgba8_premultiplied(SharedPixelBuffer::clone_from_slice(
        frame.pixmap.data(),
        96,
        48,
    ));
    ART.with_borrow_mut(|all| all.insert((index, start, dark), art.clone()));
    Ok(art)
}

fn size_text(size: Option<f32>, rtl: bool) -> slint::SharedString {
    match size {
        Some(size) => format!("{}", (size * 100.).round() / 100.).into(),
        None if rtl => "تلقائي".into(),
        None => "Auto".into(),
    }
}

impl Editor {
    /// The selected connectors. The first is the one the panel shows.
    pub(super) fn chosen(&self) -> Vec<u64> {
        let first = self.cursor.edge.into_iter();
        first.chain(self.cursor.more.iter().copied()).collect()
    }

    pub(super) fn chosen_edges(&self) -> Vec<&DiagramEdge> {
        let ids: std::collections::HashSet<_> = self.chosen().into_iter().collect();
        let mut edges: Vec<_> = self
            .active()
            .edges
            .iter()
            .filter(|e| ids.contains(&e.id))
            .collect();
        // A stable sort: only the first one moves.
        edges.sort_by_key(|e| Some(e.id) != self.cursor.edge);
        edges
    }

    /// Select connectors and nothing else.
    pub(super) fn choose(&mut self, ids: impl IntoIterator<Item = u64>) {
        let mut ids = ids.into_iter();
        self.cursor = Cursor {
            edge: ids.next(),
            more: ids.collect(),
            ..Default::default()
        };
    }

    /// Shift and a click: take a connector into the selection, or out of it.
    pub(super) fn toggle_line(&mut self, id: u64) {
        let mut ids = self.chosen();
        if let Some(at) = ids.iter().position(|other| *other == id) {
            ids.remove(at);
        } else {
            ids.push(id);
        }
        self.choose(ids);
    }

    /// Every connector that is seen and can be changed.
    pub(super) fn open_edges(&self) -> Vec<u64> {
        self.active().open_lines()
    }

    /// Change the look of all selected connectors, and of the next one.
    pub(super) fn wear(&mut self, changes: &[Restyle]) -> Result<()> {
        self.session.restyle(self.page, &self.chosen(), changes)?;
        let look = self.chosen_edges().first().map(|e| e.look());
        self.session.draw_like(look);
        Ok(())
    }

    /// A field of the panel that belongs to connectors.
    pub(super) fn edit_look(&mut self, field: Field, value: &str) -> Result<()> {
        let value = value.trim();
        let number = || -> Result<f32> {
            let number = value.trim_end_matches(['%', '٪']).trim().parse::<f32>()?;
            ensure!(number.is_finite(), "finite number required");
            Ok(number)
        };
        let change = match field {
            Field::Dash => {
                let edges = self.chosen_edges();
                let width = edges.first().context("select a connector")?.stroke.width;
                Restyle::Dash(dash(value.parse()?, width)?)
            }
            Field::LineShape => Restyle::LineShape(match value {
                "0" => LineShape::Connector,
                "1" => LineShape::Link,
                "2" => LineShape::FlexArrow,
                _ => bail!("invalid line shape"),
            }),
            Field::LineWidth => Restyle::LineWidth(number()?),
            Field::JumpKind => Restyle::JumpKind(match value {
                "0" => None,
                "1" => Some(JumpKind::Arc),
                "2" => Some(JumpKind::Gap),
                "3" => Some(JumpKind::Sharp),
                "4" => Some(JumpKind::Line),
                _ => bail!("invalid jump style"),
            }),
            Field::JumpSize => Restyle::JumpSize(number()?),
            Field::StartSpace | Field::EndSpace => Restyle::Spacing {
                start: field == Field::StartSpace,
                distance: number()?,
            },
            Field::StartFill | Field::EndFill => Restyle::HeadFill {
                start: field == Field::StartFill,
                filled: value == "1",
            },
            Field::FixedDash => Restyle::FixedDash(value == "1"),
            Field::Pattern => Restyle::Pattern(
                value
                    .split_whitespace()
                    .map(str::parse)
                    .collect::<Result<Vec<f32>, _>>()?,
            ),
            Field::Weight => Restyle::Width(number()?),
            Field::Opacity => {
                let part = number()?;
                ensure!((0.0..=100.).contains(&part), "invalid opacity");
                Restyle::Opacity(part / 100.)
            }
            Field::StartSize | Field::EndSize => Restyle::HeadSize {
                start: field == Field::StartSize,
                size: if matches!(value, "" | "تلقائي") || value.eq_ignore_ascii_case("auto")
                {
                    None
                } else {
                    Some(number()?)
                },
            },
            _ => bail!("invalid edge property"),
        };
        self.wear(&[change])
    }

    pub(super) fn apply_uml(&mut self, line: rosoom_core::edit::UmlLine) -> Result<()> {
        self.wear(&line.style())?;
        tracing::debug!(?line, "applied UML relationship");
        Ok(())
    }

    /// The commands of the route buttons.
    pub(super) fn route_command(&mut self, cmd: Command) -> Result<()> {
        let edges = self.chosen_edges();
        let first = edges.first().context("select a connector")?;
        let rounded = first.rounded.unwrap_or(true);
        let jumps = first.stroke.jump.is_some();
        self.cursor.grip = None;
        let change = match cmd {
            Command::RouteRounded => Restyle::Rounded(!rounded),
            Command::RouteJumps => Restyle::Jump((!jumps).then_some(Jump {
                kind: JumpKind::Arc,
                size: Jump::SIZE,
            })),
            Command::RouteReset => Restyle::Straighten,
            _ => {
                let kind = match cmd {
                    Command::RouteStraight => RouteKind::Straight,
                    Command::RouteAngled => RouteKind::RightAngled,
                    _ => RouteKind::Curved,
                };
                // The next connector is of the kind chosen last.
                self.kind = kind;
                Restyle::Route(kind)
            }
        };
        self.wear(&[change])
    }

    /// Open the list of arrowheads for one end.
    pub(super) fn show_heads(&self, ui: &EditorWindow, start: bool) -> Result<()> {
        let edges = self.chosen_edges();
        let first = edges.first().context("select a connector")?;
        let (rtl, dark) = (ui.get_rtl(), ui.get_dark());
        let mut tiles = Vec::with_capacity(HEADS.len());
        for (i, (_, en, ar)) in HEADS.iter().enumerate() {
            tiles.push(HeadTile {
                name: (if rtl { *ar } else { *en }).into(),
                art: head_art(i, start != rtl, dark)?,
            });
        }
        ui.set_heads(model(tiles.into_iter()));
        ui.set_head_row(head_index(&first.stroke, start) as i32);
        ui.set_heads_open(if start { 1 } else { 2 });
        Ok(())
    }

    pub(super) fn choose_head(&mut self, start: bool, index: i32) -> Result<()> {
        let (kind, ..) = *usize::try_from(index)
            .ok()
            .and_then(|i| HEADS.get(i))
            .context("unknown arrowhead")?;
        self.wear(&[Restyle::Head { start, kind }])
    }

    /// What the panel shows about the selected connectors. What differs
    /// between them stays blank.
    pub(super) fn look_selection(&self, ui: &EditorWindow, s: &mut Selection) {
        let edges = self.chosen_edges();
        let Some(first) = edges.first() else { return };
        let all = |same: &dyn Fn(&DiagramEdge) -> bool| edges.iter().all(|e| same(e));
        let (rtl, dark) = (ui.get_rtl(), ui.get_dark());
        let stroke = &first.stroke;
        s.lines = edges.len() as i32;
        s.line_shape = if all(&|e| e.stroke.line_shape == stroke.line_shape) {
            match stroke.line_shape {
                LineShape::Connector => 0,
                LineShape::Link => 1,
                LineShape::FlexArrow => 2,
            }
        } else {
            -1
        };
        let width = |s: &Stroke| s.line_width.unwrap_or_else(|| s.line_shape.default_width());
        if all(&|e| width(&e.stroke) == width(stroke)) {
            s.line_width = width(stroke).to_string().into();
        }
        let jump = stroke.jump.map(|j| j.kind);
        s.jump_kind = if all(&|e| e.stroke.jump.map(|j| j.kind) == jump) {
            match jump {
                None => 0,
                Some(JumpKind::Arc) => 1,
                Some(JumpKind::Gap) => 2,
                Some(JumpKind::Sharp) => 3,
                Some(JumpKind::Line) => 4,
            }
        } else {
            -1
        };
        if let Some(j) = stroke.jump
            && all(&|e| e.stroke.jump.is_some_and(|other| other.size == j.size))
        {
            s.jump_size = j.size.to_string().into();
        }
        if all(&|e| e.stroke.start_space == stroke.start_space) {
            s.start_space = stroke.start_space.to_string().into();
        }
        if all(&|e| e.stroke.end_space == stroke.end_space) {
            s.end_space = stroke.end_space.to_string().into();
        }
        s.start_fill = all(&|e| e.stroke.start_fill);
        s.end_fill = all(&|e| e.stroke.end_fill);
        s.fixed_dash = all(&|e| e.stroke.fixed_dash);
        let pattern = |s: &Stroke| {
            let scale = if s.fixed_dash { 1. } else { s.width.max(1.) };
            s.dash
                .iter()
                .map(|v| (v / scale).to_string())
                .collect::<Vec<_>>()
                .join(" ")
        };
        let current = pattern(stroke);
        if all(&|e| pattern(&e.stroke) == current) {
            s.pattern = current.into();
        }
        if !all(&|e| e.route_kind() == first.route_kind()) {
            s.route = -1;
        }
        s.bent = edges.iter().any(|e| e.bent_by_hand());
        s.dash = if all(&|e| dash_index(&e.stroke) == dash_index(stroke)) {
            dash_index(stroke)
        } else {
            -1
        };
        if !all(&|e| e.stroke.color[..3] == stroke.color[..3]) {
            s.outline = Default::default();
            s.stroke = Default::default();
        }
        s.mixed_weight = !all(&|e| e.stroke.width == stroke.width);
        if all(&|e| e.stroke.color[3] == stroke.color[3]) {
            let part = (f32::from(stroke.color[3]) / 2.55).round();
            s.opacity = format!("{part}").into();
        }
        if all(&|e| e.stroke.start_size == stroke.start_size) {
            s.start_size = size_text(stroke.start_size, rtl);
        }
        if all(&|e| e.stroke.end_size == stroke.end_size) {
            s.end_size = size_text(stroke.end_size, rtl);
        }
        for start in [true, false] {
            let index = head_index(stroke, start);
            let same = all(&|e| head_index(&e.stroke, start) == index);
            let art = if same {
                head_art(index, start != rtl, dark).unwrap_or_default()
            } else {
                Image::default()
            };
            if start {
                s.start_art = art;
            } else {
                s.end_art = art;
            }
        }
    }
}
