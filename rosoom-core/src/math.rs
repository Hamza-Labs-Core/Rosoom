// SPDX-License-Identifier: MPL-2.0
//! Portable LaTeX and AsciiMath layout for diagram labels (`math=1`).
//!
//! Zero external JS runtimes, zero network fetches, `wasm32-unknown-unknown`-clean.
//! Parses draw.io's four math delimiter forms (`$$...$$`, `\[...\]`, `\(...\)`,
//! `` `...` ``) into a bounded math box tree with a typographical math axis,
//! placing inline equations inside `nosos-text` bidi paragraphs via U+FFFC
//! (`Style::object_width`) so surrounding Arabic right-to-left text keeps its
//! natural reading and visual order.

use crate::text_layout::face;
use crate::{Align, Anchor, Box2, Color, Paragraph, TextBox};
use nosos_text::{Font, Glyph, Line, Options, Span, Style};
use std::ops::Range;

const MAX_MATH_DEPTH: usize = 32;
const MAX_MATH_NODES: usize = 512;
const MAX_MATRIX_CELLS: usize = 64;
const MAX_EQUATION_COST: usize = 1536;
/// Height of the math axis (fraction bar / minus sign center) above the text baseline, in ems.
pub const AXIS_OFFSET_EM: f32 = 0.28;

/// Fast O(n) check before allocating or parsing. Returns `false` for ordinary labels.
#[inline]
pub fn may_contain_math(text: &str) -> bool {
    let bytes = text.as_bytes();
    if memchr::memchr3(b'`', b'$', b'\\', bytes).is_none() {
        return false;
    }
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'`' => return true,
            b'$' if bytes.get(i + 1) == Some(&b'$') => return true,
            b'\\' if matches!(bytes.get(i + 1), Some(b'(' | b'[')) => return true,
            _ => {}
        }
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathFlavor {
    Latex,
    AsciiMath,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MathSpan {
    /// Byte range in the original label text, including delimiters.
    pub outer: Range<usize>,
    /// Byte range of the inner math source, excluding delimiters.
    pub inner: Range<usize>,
    pub flavor: MathFlavor,
    pub display: bool,
}

/// Find all non-empty closed draw.io math spans (`$$...$$`, `\[...\]`, `\(...\)`, `` `...` ``).
/// Unclosed delimiters are left as ordinary text.
pub fn scan_math_spans(text: &str) -> Vec<MathSpan> {
    if !may_contain_math(text) {
        return Vec::new();
    }
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            match bytes.get(i + 1).copied() {
                Some(b'(') => {
                    if let Some(end) = find_escaped_close(bytes, i + 2, b')') {
                        if !text[i + 2..end].trim().is_empty() {
                            out.push(MathSpan {
                                outer: i..end + 2,
                                inner: i + 2..end,
                                flavor: MathFlavor::Latex,
                                display: false,
                            });
                            i = end + 2;
                            continue;
                        }
                    }
                    i += 2;
                    continue;
                }
                Some(b'[') => {
                    if let Some(end) = find_escaped_close(bytes, i + 2, b']') {
                        if !text[i + 2..end].trim().is_empty() {
                            out.push(MathSpan {
                                outer: i..end + 2,
                                inner: i + 2..end,
                                flavor: MathFlavor::Latex,
                                display: true,
                            });
                            i = end + 2;
                            continue;
                        }
                    }
                    i += 2;
                    continue;
                }
                Some(b'$' | b'`' | b'\\') => {
                    i += 2;
                    continue;
                }
                _ => {}
            }
        } else if bytes[i] == b'$' && bytes.get(i + 1) == Some(&b'$') {
            if let Some(end) = find_double_dollar_close(bytes, i + 2) {
                if !text[i + 2..end].trim().is_empty() {
                    out.push(MathSpan {
                        outer: i..end + 2,
                        inner: i + 2..end,
                        flavor: MathFlavor::Latex,
                        display: true,
                    });
                    i = end + 2;
                    continue;
                }
            }
            i += 2;
            continue;
        } else if bytes[i] == b'`' {
            if let Some(end) = find_backtick_close(bytes, i + 1) {
                if !text[i + 1..end].trim().is_empty() {
                    out.push(MathSpan {
                        outer: i..end + 1,
                        inner: i + 1..end,
                        flavor: MathFlavor::AsciiMath,
                        display: false,
                    });
                    i = end + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

/// Byte ranges of math formulas in `text`, used by spellchecking to skip formula tokens.
pub fn math_ranges(text: &str) -> Vec<Range<usize>> {
    scan_math_spans(text).into_iter().map(|s| s.outer).collect()
}

/// Whether `text` contains at least one closed draw.io math formula.
pub fn has_math(text: &str) -> bool {
    !scan_math_spans(text).is_empty()
}

/// Natural spoken text of a label with formulas expanded to English or Arabic speech.
pub fn spoken_label(text: &str, arabic: bool) -> String {
    let spans = scan_math_spans(text);
    if spans.is_empty() {
        return text.to_owned();
    }
    let ctx = BuildCtx {
        font_name: "",
        bold: false,
        eastern: false,
        em: 14.,
        display: false,
    };
    let mut out = String::with_capacity(text.len() + 32);
    let mut cursor = 0;
    for span in spans {
        out.push_str(&text[cursor..span.outer.start]);
        let eq = build_equation(&text[span.inner], span.flavor, span.display, ctx);
        let said = eq.speech(arabic);
        if !said.is_empty() {
            if !out.is_empty() && !out.ends_with(char::is_whitespace) {
                out.push(' ');
            }
            out.push_str(said);
            if text[span.outer.end..]
                .chars()
                .next()
                .is_some_and(|c| !c.is_whitespace())
            {
                out.push(' ');
            }
        }
        cursor = span.outer.end;
    }
    out.push_str(&text[cursor..]);
    out
}

fn find_escaped_close(bytes: &[u8], mut i: usize, close: u8) -> Option<usize> {
    while i + 1 < bytes.len() {
        if bytes[i] == b'\\' {
            if bytes[i + 1] == close {
                return Some(i);
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    None
}

fn find_double_dollar_close(bytes: &[u8], mut i: usize) -> Option<usize> {
    while i + 1 < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
        } else if bytes[i] == b'$' && bytes[i + 1] == b'$' {
            return Some(i);
        } else {
            i += 1;
        }
    }
    None
}

fn find_backtick_close(bytes: &[u8], mut i: usize) -> Option<usize> {
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
        } else if bytes[i] == b'`' {
            return Some(i);
        } else {
            i += 1;
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq)]
pub struct MathGlyph {
    pub font: Font,
    pub id: u16,
    pub size: f32,
    pub x: f32,
    /// Baseline y offset from the top of the `Equation` box.
    pub y: f32,
    pub advance: f32,
    /// Valid UTF-8 byte offset inside `Equation::pdf_text`.
    pub pdf_byte: usize,
    pub italic: bool,
    pub bold: bool,
    pub color: Option<Color>,
}

/// Fallback text atom for SVG `<text>` export when no font faces are loaded.
#[derive(Clone, Debug, PartialEq)]
pub struct MathTextAtom {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub size: f32,
    pub italic: bool,
    pub bold: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MathPath {
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
    Stroke {
        points: Vec<[f32; 2]>,
        curved: bool,
        width: f32,
    },
}

impl MathPath {
    /// Build a `tiny_skia_path::Path` positioned at `(ox, oy)` and scaled by `scale`.
    /// Returns `(path, None)` for a filled rule/bar, or `(path, Some(stroke_width))` for a stroked symbol.
    pub fn to_path(&self, ox: f32, oy: f32, scale: f32) -> Option<(crate::Path, Option<f32>)> {
        let mut pb = crate::PathBuilder::new();
        match self {
            Self::Rect { x, y, w, h } => {
                let rx = ox + x * scale;
                let ry = oy + y * scale;
                let rw = (w * scale).max(0.5);
                let rh = (h * scale).max(0.5);
                let rect = crate::usvg::tiny_skia_path::Rect::from_xywh(rx, ry, rw, rh)?;
                Some((crate::PathBuilder::from_rect(rect), None))
            }
            Self::Stroke {
                points,
                curved,
                width,
            } => {
                if points.len() < 2 {
                    return None;
                }
                let pt = |p: [f32; 2]| (ox + p[0] * scale, oy + p[1] * scale);
                let (x0, y0) = pt(points[0]);
                pb.move_to(x0, y0);
                if *curved && points.len() >= 3 && points.len() % 2 == 1 {
                    for pair in points[1..].as_chunks::<2>().0 {
                        let (cx, cy) = pt(pair[0]);
                        let (ex, ey) = pt(pair[1]);
                        pb.quad_to(cx, cy, ex, ey);
                    }
                } else if *curved && points.len() == 4 {
                    let (c1x, c1y) = pt(points[1]);
                    let (c2x, c2y) = pt(points[2]);
                    let (ex, ey) = pt(points[3]);
                    pb.cubic_to(c1x, c1y, c2x, c2y, ex, ey);
                } else {
                    for &p in &points[1..] {
                        let (px, py) = pt(p);
                        pb.line_to(px, py);
                    }
                }
                Some((pb.finish()?, Some((width * scale).max(0.6))))
            }
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Equation {
    pub width: f32,
    pub height: f32,
    /// Vertical distance from top of box to the math axis.
    pub axis: f32,
    pub em: f32,
    pub glyphs: Vec<MathGlyph>,
    pub atoms: Vec<MathTextAtom>,
    pub paths: Vec<MathPath>,
    pub pdf_text: String,
    words: [String; 2],
}

impl Equation {
    pub fn speech(&self, arabic: bool) -> &str {
        self.words[usize::from(arabic)].trim()
    }

    fn cost(&self) -> usize {
        self.glyphs.len() + self.paths.len() + self.atoms.len()
    }

    fn sized(width: f32, height: f32, axis: f32, em: f32) -> Self {
        Self {
            width,
            height,
            axis,
            em,
            ..Self::default()
        }
    }

    fn say(&mut self, en: &str, ar: &str) {
        for (dst, src) in self.words.iter_mut().zip([en, ar]) {
            if !src.is_empty() {
                if !dst.is_empty() && !dst.ends_with(' ') {
                    dst.push(' ');
                }
                dst.push_str(src);
            }
        }
    }

    fn put(&mut self, mut child: Self, dx: f32, dy: f32) {
        if self.cost() + child.cost() > MAX_EQUATION_COST {
            return;
        }
        let byte_base = self.pdf_text.len();
        self.pdf_text.push_str(&child.pdf_text);
        for g in &mut child.glyphs {
            g.x += dx;
            g.y += dy;
            g.pdf_byte += byte_base;
        }
        for a in &mut child.atoms {
            a.x += dx;
            a.y += dy;
        }
        for p in &mut child.paths {
            match p {
                MathPath::Rect { x, y, .. } => {
                    *x += dx;
                    *y += dy;
                }
                MathPath::Stroke { points, .. } => {
                    for pt in points {
                        pt[0] += dx;
                        pt[1] += dy;
                    }
                }
            }
        }
        self.glyphs.append(&mut child.glyphs);
        self.atoms.append(&mut child.atoms);
        self.paths.append(&mut child.paths);
        for (dst, src) in self.words.iter_mut().zip(&child.words) {
            let trimmed = src.trim();
            if !trimmed.is_empty() {
                if !dst.is_empty() && !dst.ends_with(' ') {
                    dst.push(' ');
                }
                dst.push_str(trimmed);
            }
        }
    }

    /// Convert this equation's glyphs into a `nosos_text::Line` backed by `&self.pdf_text`
    /// with local coordinates offset by `(dx, top_minus_baseline)`.
    /// Each returned `Glyph::span` holds its index into `self.glyphs`.
    pub fn to_pdf_line(&self, dx: f32, top_minus_baseline: f32, scale: f32) -> Line {
        let glyphs = self
            .glyphs
            .iter()
            .enumerate()
            .map(|(idx, g)| {
                let gy = top_minus_baseline + g.y * scale;
                let lean = if g.italic && g.font.try_face().is_none_or(|f| !f.is_italic()) {
                    0.2
                } else {
                    0.0
                };
                Glyph {
                    font: g.font,
                    size: g.size * scale,
                    id: g.id,
                    byte: g.pdf_byte,
                    x: dx + g.x * scale + lean * gy,
                    y: gy,
                    advance: g.advance * scale,
                    span: Some(idx),
                }
            })
            .collect();
        Line {
            range: 0..self.pdf_text.len(),
            width: self.width * scale,
            glyphs,
            ..Line::default()
        }
    }
}

#[derive(Clone, Copy)]
struct BuildCtx<'a> {
    font_name: &'a str,
    bold: bool,
    eastern: bool,
    em: f32,
    display: bool,
}

impl BuildCtx<'_> {
    fn script(self) -> Self {
        Self {
            em: (self.em * 0.70).max(4.5),
            display: false,
            ..self
        }
    }

    fn frac_part(self) -> Self {
        let factor = if self.display { 0.88 } else { 0.76 };
        Self {
            em: (self.em * factor).max(5.0),
            display: false,
            ..self
        }
    }

    fn stroke_w(self) -> f32 {
        (self.em * 0.068).clamp(0.75, 4.0)
    }

    fn atom(self, text: &str, italic: bool, bold: bool) -> Equation {
        let bold = self.bold || bold;
        let mut eq = Equation {
            em: self.em,
            ..Equation::default()
        };
        if text.is_empty() {
            return eq;
        }
        let font = face(self.font_name, bold, italic);
        let span = Span {
            range: 0..text.len(),
            style: Style {
                font,
                size: self.em,
                rtl: is_rtl_text(text),
                ..Style::default()
            },
        };
        eq.height = self.em * 1.18;
        eq.axis = eq.height * 0.50;
        let baseline = eq.axis + self.em * AXIS_OFFSET_EM;
        eq.pdf_text.push_str(text);
        if let Ok(line) = nosos_text::measure(
            text,
            &[span],
            Options {
                width: 1e6,
                rtl: Some(is_rtl_text(text)),
                eastern_digits: self.eastern,
                ..Options::default()
            },
        ) {
            eq.width = line.width.max(0.1);
            for g in line.glyphs {
                eq.glyphs.push(MathGlyph {
                    font: g.font,
                    id: g.id,
                    size: g.size,
                    x: g.x,
                    y: baseline + g.y,
                    advance: g.advance,
                    pdf_byte: g.byte.min(text.len().saturating_sub(1)),
                    italic,
                    bold,
                    color: None,
                });
            }
        } else {
            let count = text.chars().count() as f32;
            eq.width = (count * self.em * 0.56).max(self.em * 0.35);
        }
        eq.atoms.push(MathTextAtom {
            text: text.to_owned(),
            x: 0.,
            y: baseline,
            width: eq.width,
            size: self.em,
            italic,
            bold,
        });
        let (en, ar) = speak_token(text);
        eq.say(&en, &ar);
        eq
    }
}

fn is_rtl_text(s: &str) -> bool {
    s.chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(|c| matches!(c as u32, 0x0590..=0x08ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff))
}

fn speak_token(s: &str) -> (String, String) {
    match s {
        "=" => ("equals".into(), "يساوي".into()),
        "+" => ("plus".into(), "زائد".into()),
        "−" | "-" => ("minus".into(), "ناقص".into()),
        "±" => ("plus or minus".into(), "موجب أو سالب".into()),
        "∓" => ("minus or plus".into(), "سالب أو موجب".into()),
        "×" => ("times".into(), "ضرب".into()),
        "÷" => ("divided by".into(), "قسمة".into()),
        "·" => ("dot".into(), "ضرب نقطي".into()),
        "≠" => ("not equal to".into(), "لا يساوي".into()),
        "≤" => ("less than or equal to".into(), "أصغر من أو يساوي".into()),
        "≥" => ("greater than or equal to".into(), "أكبر من أو يساوي".into()),
        "<" => ("less than".into(), "أصغر من".into()),
        ">" => ("greater than".into(), "أكبر من".into()),
        "≈" => ("approximately".into(), "يساوي تقريبًا".into()),
        "≡" => ("equivalent to".into(), "يكافئ".into()),
        "∞" => ("infinity".into(), "ما لا نهاية".into()),
        "∑" => ("sum".into(), "مجموع".into()),
        "∏" => ("product".into(), "جداء".into()),
        "∫" => ("integral".into(), "تكامل".into()),
        "∮" => ("contour integral".into(), "تكامل مغلق".into()),
        "∂" => ("partial".into(), "مشتقة جزئية".into()),
        "∇" => ("nabla".into(), "نابلا".into()),
        "∈" => ("in".into(), "ينتمي إلى".into()),
        "∉" => ("not in".into(), "لا ينتمي إلى".into()),
        "⊂" | "⊆" => ("subset of".into(), "مجموعة جزئية من".into()),
        "∪" => ("union".into(), "اتحاد".into()),
        "∩" => ("intersection".into(), "تقاطع".into()),
        "∅" => ("empty set".into(), "مجموعة خالية".into()),
        "∀" => ("for all".into(), "لكل".into()),
        "∃" => ("there exists".into(), "يوجد".into()),
        "→" => ("to".into(), "إلى".into()),
        "⇒" => ("implies".into(), "يقتضي".into()),
        "⇔" => ("if and only if".into(), "إذا وفقط إذا".into()),
        "π" => ("pi".into(), "باي".into()),
        "θ" => ("theta".into(), "ثيتا".into()),
        "α" => ("alpha".into(), "ألفا".into()),
        "β" => ("beta".into(), "بيتا".into()),
        "γ" => ("gamma".into(), "غاما".into()),
        "λ" => ("lambda".into(), "لامدا".into()),
        "σ" => ("sigma".into(), "سيغما".into()),
        "ω" => ("omega".into(), "أوميغا".into()),
        "Δ" => ("Delta".into(), "دلتا".into()),
        "Σ" => ("Sigma".into(), "سيغما".into()),
        "Ω" => ("Omega".into(), "أوميغا".into()),
        _ => (s.to_owned(), s.to_owned()),
    }
}

// ============================================================================
// Unified Math AST (shared by LaTeX and AsciiMath parsers)
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AccentKind {
    Bar,
    Underline,
    Hat,
    WideHat,
    Tilde,
    VecArrow,
    Dot,
    Ddot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Delim {
    None,
    ParenL,
    ParenR,
    BracketL,
    BracketR,
    BraceL,
    BraceR,
    Bar,
    DoubleBar,
    AngleL,
    AngleR,
    FloorL,
    FloorR,
    CeilL,
    CeilR,
}

#[derive(Clone, Debug)]
enum Expr {
    Row(Vec<Expr>),
    Sym {
        text: String,
        italic: bool,
        bold: bool,
        op_space: bool,
        big_op: bool,
    },
    Space(f32),
    Style {
        display: Option<bool>,
        bold: bool,
        italic: Option<bool>,
        inner: Box<Expr>,
    },
    Frac {
        num: Box<Expr>,
        den: Box<Expr>,
        bar: bool,
        display: Option<bool>,
    },
    Sqrt {
        index: Option<Box<Expr>>,
        body: Box<Expr>,
    },
    Script {
        base: Box<Expr>,
        sub: Option<Box<Expr>>,
        sup: Option<Box<Expr>>,
        limits: Option<bool>,
    },
    Delimited {
        left: Delim,
        right: Delim,
        body: Box<Expr>,
    },
    Accent {
        kind: AccentKind,
        body: Box<Expr>,
    },
    Matrix {
        left: Delim,
        right: Delim,
        rows: Vec<Vec<Expr>>,
        align_left: bool,
    },
}

impl Expr {
    fn is_big_op(&self) -> bool {
        match self {
            Self::Sym { big_op, .. } => *big_op,
            Self::Style { inner, .. } => inner.is_big_op(),
            _ => false,
        }
    }
}

fn build_equation(src: &str, flavor: MathFlavor, display: bool, mut ctx: BuildCtx<'_>) -> Equation {
    ctx.display = display;
    let ast = match flavor {
        MathFlavor::Latex => LatexParser::new(src).parse_expr(0, None),
        MathFlavor::AsciiMath => AsciiParser::new(src).parse_list(0, None),
    };
    let mut eq = layout_expr(&ast, ctx, 0);
    if eq.width <= 0. {
        eq = ctx.atom(src.trim(), false, false);
    }
    let en = eq.words[0].trim().to_owned();
    let ar = eq.words[1].trim().to_owned();
    eq.words[0] = if en.is_empty() {
        "Equation".into()
    } else {
        format!("Equation {en}")
    };
    eq.words[1] = if ar.is_empty() {
        "معادلة".into()
    } else {
        format!("معادلة {ar}")
    };
    eq
}

fn layout_expr(expr: &Expr, ctx: BuildCtx<'_>, depth: usize) -> Equation {
    if depth > MAX_MATH_DEPTH {
        return Equation::sized(0., ctx.em, ctx.em * 0.5, ctx.em);
    }
    let em = ctx.em;
    match expr {
        Expr::Row(items) => layout_row(items, ctx, depth),
        Expr::Sym {
            text,
            italic,
            bold,
            big_op,
            ..
        } => {
            let sym_ctx = if *big_op {
                BuildCtx {
                    em: em * if ctx.display { 1.45 } else { 1.18 },
                    ..ctx
                }
            } else {
                ctx
            };
            sym_ctx.atom(text, *italic, *bold)
        }
        Expr::Space(ems) => Equation::sized((ems * em).max(0.), em, em * 0.5, em),
        Expr::Style {
            display,
            bold,
            italic,
            inner,
        } => {
            let sub_ctx = BuildCtx {
                display: display.unwrap_or(ctx.display),
                bold: ctx.bold || *bold,
                ..ctx
            };
            if let Some(force_italic) = italic {
                layout_forced_style(inner, sub_ctx, *force_italic, depth + 1)
            } else {
                layout_expr(inner, sub_ctx, depth + 1)
            }
        }
        Expr::Frac {
            num,
            den,
            bar,
            display,
        } => {
            let fctx = BuildCtx {
                display: display.unwrap_or(ctx.display),
                ..ctx
            }
            .frac_part();
            let top = layout_expr(num, fctx, depth + 1);
            let bot = layout_expr(den, fctx, depth + 1);
            let tw = top.width;
            let bw = bot.width;
            let pad = if *bar { em * 0.16 } else { em * 0.08 };
            let w = tw.max(bw) + pad * 2.;
            let gap = em * if ctx.display { 0.16 } else { 0.11 };
            let rule_h = ctx.stroke_w();
            let axis = top.height + gap + rule_h * 0.5;
            let h = axis + rule_h * 0.5 + gap + bot.height;
            let mut out = Equation::sized(w, h, axis, em);
            if !*bar {
                out.say("binomial", "معامل ثنائي");
            }
            out.put(top, (w - tw) * 0.5, 0.);
            if *bar {
                out.paths.push(MathPath::Rect {
                    x: em * 0.04,
                    y: axis - rule_h * 0.5,
                    w: (w - em * 0.08).max(1.),
                    h: rule_h,
                });
                out.say("over", "على");
            } else {
                out.say("choose", "فوق");
            }
            out.put(bot, (w - bw) * 0.5, axis + rule_h * 0.5 + gap);
            if !*bar {
                return wrap_delimiters(Delim::ParenL, Delim::ParenR, out, ctx);
            }
            out
        }
        Expr::Sqrt { index, body } => {
            let inner = layout_expr(body, ctx, depth + 1);
            let rule_h = ctx.stroke_w();
            let top_pad = em * 0.14 + rule_h;
            let hook_w = (em * 0.52).max(5.);
            let idx_box = index
                .as_ref()
                .map(|idx| layout_expr(idx, ctx.script().script(), depth + 1));
            let lead = idx_box
                .as_ref()
                .map_or(0., |b| (b.width - hook_w * 0.45).max(0.));
            let w = lead + hook_w + inner.width + em * 0.12;
            let h = inner.height + top_pad + em * 0.06;
            let axis = inner.axis + top_pad;
            let mut out = Equation::sized(w, h, axis, em);
            if let Some(idx) = idx_box {
                out.say("root", "جذر");
                let iy = (axis - idx.height - em * 0.05).max(0.);
                out.put(idx, 0., iy);
                out.say("of", "لـ");
            } else {
                out.say("square root of", "الجذر التربيعي لـ");
            }
            let x0 = lead;
            let y_top = rule_h * 0.5 + em * 0.04;
            let y_bot = h - em * 0.04;
            let y_mid = y_top + (y_bot - y_top) * 0.56;
            out.paths.push(MathPath::Stroke {
                points: vec![
                    [x0 + em * 0.04, y_mid + em * 0.08],
                    [x0 + hook_w * 0.24, y_mid],
                    [x0 + hook_w * 0.52, y_bot],
                    [x0 + hook_w, y_top],
                    [w - em * 0.04, y_top],
                ],
                curved: false,
                width: rule_h,
            });
            out.put(inner, lead + hook_w + em * 0.04, top_pad);
            out.say("end root", "نهاية الجذر");
            out
        }
        Expr::Script {
            base,
            sub,
            sup,
            limits,
        } => {
            let b = layout_expr(base, ctx, depth + 1);
            let sctx = ctx.script();
            let sub_b = sub.as_ref().map(|s| layout_expr(s, sctx, depth + 1));
            let sup_b = sup.as_ref().map(|s| layout_expr(s, sctx, depth + 1));
            let under_over = limits.unwrap_or_else(|| ctx.display && base.is_big_op());
            if under_over {
                let mut w = b.width;
                if let Some(sb) = &sub_b {
                    w = w.max(sb.width);
                }
                if let Some(sp) = &sup_b {
                    w = w.max(sp.width);
                }
                let gap = em * 0.08;
                let top_h = sup_b.as_ref().map_or(0., |sp| sp.height + gap);
                let bot_h = sub_b.as_ref().map_or(0., |sb| sb.height + gap);
                let h = top_h + b.height + bot_h;
                let axis = top_h + b.axis;
                let bw = b.width;
                let bh = b.height;
                let mut out = Equation::sized(w, h, axis, em);
                out.put(b, (w - bw) * 0.5, top_h);
                if let Some(sb) = sub_b {
                    out.say("from", "من");
                    let sw = sb.width;
                    out.put(sb, (w - sw) * 0.5, top_h + bh + gap);
                }
                if let Some(sp) = sup_b {
                    out.say("to", "إلى");
                    let sw = sp.width;
                    out.put(sp, (w - sw) * 0.5, 0.);
                }
                return out;
            }
            // Side scripts:
            let base_top_to_axis = b.axis;
            let base_axis_to_bot = b.height - b.axis;
            let mut above = base_top_to_axis;
            let mut below = base_axis_to_bot;
            let sup_shift = if let Some(sp) = &sup_b {
                let shift = (base_top_to_axis * 0.55).max(em * 0.36);
                let reach = shift + sp.height * 0.65;
                above = above.max(reach);
                shift
            } else {
                0.
            };
            let sub_shift = if let Some(sb) = &sub_b {
                let shift = (base_axis_to_bot * 0.55).max(em * 0.24);
                let reach = shift + sb.height * 0.70;
                below = below.max(reach);
                shift
            } else {
                0.
            };
            // Prevent simultaneous sub & sup collision:
            let (mut sup_top, mut sub_top) = (0., 0.);
            let mut axis = above;
            if let Some(sp) = &sup_b {
                sup_top = axis - sup_shift - sp.height * 0.65;
                if sup_top < 0. {
                    axis -= sup_top;
                    sup_top = 0.;
                }
            }
            if let Some(sb) = &sub_b {
                sub_top = axis + sub_shift - sb.height * 0.30;
                if let Some(sp) = &sup_b {
                    let min_sub = sup_top + sp.height + em * 0.08;
                    if sub_top < min_sub {
                        sub_top = min_sub;
                    }
                }
                below = below.max(sub_top + sb.height - axis);
            }
            let script_w = sup_b
                .as_ref()
                .map_or(0., |s| s.width)
                .max(sub_b.as_ref().map_or(0., |s| s.width));
            let kern = em * 0.04;
            let w = b.width + kern + script_w + em * 0.03;
            let h = axis + below;
            let bw = b.width;
            let b_axis = b.axis;
            let mut out = Equation::sized(w, h, axis, em);
            out.put(b, 0., axis - b_axis);
            if let Some(sb) = sub_b {
                out.say("subscript", "دليل سفلي");
                out.put(sb, bw + kern, sub_top);
            }
            if let Some(sp) = sup_b {
                if sp.pdf_text == "2" {
                    out.say("squared", "تربيع");
                } else if sp.pdf_text == "3" {
                    out.say("cubed", "تكعيب");
                } else {
                    out.say("to the power of", "أس");
                    out.put(sp, bw + kern, sup_top);
                    return out;
                }
                // Put glyph/atoms without duplicating "2"/"3" speech word:
                let mut quiet = sp;
                quiet.words = [String::new(), String::new()];
                out.put(quiet, bw + kern, sup_top);
            }
            out
        }
        Expr::Delimited { left, right, body } => {
            let inner = layout_expr(body, ctx, depth + 1);
            wrap_delimiters(*left, *right, inner, ctx)
        }
        Expr::Accent { kind, body } => {
            let inner = layout_expr(body, ctx, depth + 1);
            layout_accent(*kind, inner, ctx)
        }
        Expr::Matrix {
            left,
            right,
            rows,
            align_left,
        } => {
            let cell_ctx = BuildCtx {
                display: false,
                em: (em * 0.90).max(5.0),
                ..ctx
            };
            let mut built_rows: Vec<Vec<Equation>> = Vec::with_capacity(rows.len());
            let mut cols = 0usize;
            let mut total_cells = 0usize;
            for r in rows {
                if total_cells >= MAX_MATRIX_CELLS {
                    break;
                }
                let mut row_boxes = Vec::with_capacity(r.len());
                for c in r {
                    if total_cells >= MAX_MATRIX_CELLS {
                        break;
                    }
                    total_cells += 1;
                    row_boxes.push(layout_expr(c, cell_ctx, depth + 1));
                }
                cols = cols.max(row_boxes.len());
                built_rows.push(row_boxes);
            }
            let col_gap = em * 0.55;
            let row_gap = em * 0.24;
            let mut col_widths = vec![0f32; cols];
            for r in &built_rows {
                for (j, b) in r.iter().enumerate() {
                    col_widths[j] = col_widths[j].max(b.width);
                }
            }
            let inner_w: f32 =
                col_widths.iter().sum::<f32>() + col_gap * (cols.saturating_sub(1) as f32);
            let mut y = em * 0.08;
            let mut row_metrics = Vec::with_capacity(built_rows.len());
            for (ri, r) in built_rows.iter().enumerate() {
                let up = r.iter().map(|b| b.axis).fold(em * 0.4, f32::max);
                let down = r.iter().map(|b| b.height - b.axis).fold(em * 0.4, f32::max);
                row_metrics.push((y + up, up + down));
                y += up + down;
                if ri + 1 < built_rows.len() {
                    y += row_gap;
                }
            }
            let inner_h = (y + em * 0.08).max(em);
            let mut mat = Equation::sized(inner_w.max(em * 0.4), inner_h, inner_h * 0.5, em);
            mat.say("matrix", "مصفوفة");
            for (r, (row_axis, _)) in built_rows.into_iter().zip(row_metrics) {
                mat.say("row", "صف");
                let mut x = 0.;
                for (j, b) in r.into_iter().enumerate() {
                    let cw = col_widths[j];
                    let bx = if *align_left {
                        x
                    } else {
                        x + (cw - b.width) * 0.5
                    };
                    let by = row_axis - b.axis;
                    mat.put(b, bx, by);
                    x += cw + col_gap;
                }
            }
            mat.say("end matrix", "نهاية المصفوفة");
            wrap_delimiters(*left, *right, mat, ctx)
        }
    }
}

fn layout_forced_style(expr: &Expr, ctx: BuildCtx<'_>, italic: bool, depth: usize) -> Equation {
    if depth > MAX_MATH_DEPTH {
        return Equation::sized(0., ctx.em, ctx.em * 0.5, ctx.em);
    }
    match expr {
        Expr::Sym {
            text, bold, big_op, ..
        } => {
            let sym = Expr::Sym {
                text: text.clone(),
                italic,
                bold: *bold,
                op_space: false,
                big_op: *big_op,
            };
            layout_expr(&sym, ctx, depth)
        }
        Expr::Row(items) => {
            let mapped: Vec<Expr> = items
                .iter()
                .map(|item| match item {
                    Expr::Sym {
                        text,
                        bold,
                        op_space,
                        big_op,
                        ..
                    } => Expr::Sym {
                        text: text.clone(),
                        italic,
                        bold: *bold,
                        op_space: *op_space,
                        big_op: *big_op,
                    },
                    other => other.clone(),
                })
                .collect();
            layout_row(&mapped, ctx, depth)
        }
        other => layout_expr(other, ctx, depth),
    }
}

fn layout_row(items: &[Expr], ctx: BuildCtx<'_>, depth: usize) -> Equation {
    let em = ctx.em;
    if items.is_empty() {
        return Equation::sized(0., em, em * 0.5, em);
    }
    let mut boxes = Vec::with_capacity(items.len());
    let mut is_op = Vec::with_capacity(items.len());
    for item in items {
        let op = matches!(item, Expr::Sym { op_space: true, .. });
        boxes.push(layout_expr(item, ctx, depth + 1));
        is_op.push(op);
    }
    let above = boxes.iter().map(|b| b.axis).fold(em * 0.45, f32::max);
    let below = boxes
        .iter()
        .map(|b| b.height - b.axis)
        .fold(em * 0.45, f32::max);
    let mut total_w = 0f32;
    let mut xs = Vec::with_capacity(boxes.len());
    for i in 0..boxes.len() {
        if i > 0 {
            // Add medium math space around binary operators/relations (unless unary at start).
            let binary_here = is_op[i] && i > 0 && i + 1 < boxes.len();
            let binary_prev = is_op[i - 1] && (i - 1) > 0;
            if binary_here || binary_prev {
                total_w += em * 0.20;
            }
        }
        xs.push(total_w);
        total_w += boxes[i].width;
    }
    let mut out = Equation::sized(total_w, above + below, above, em);
    for (b, x) in boxes.into_iter().zip(xs) {
        let y = above - b.axis;
        out.put(b, x, y);
    }
    out
}

fn wrap_delimiters(left: Delim, right: Delim, inner: Equation, ctx: BuildCtx<'_>) -> Equation {
    let em = ctx.em;
    let sw = ctx.stroke_w();
    let inner_axis = inner.axis;
    let reach = inner_axis.max(inner.height - inner_axis) + em * 0.08;
    let h = (reach * 2.).max(em * 1.1);
    let axis = h * 0.5;
    let lw = delim_width(left, em, h);
    let rw = delim_width(right, em, h);
    let lpad = if lw > 0. { em * 0.06 } else { 0. };
    let rpad = if rw > 0. { em * 0.06 } else { 0. };
    let total_w = lw + lpad + inner.width + rpad + rw;
    let mut out = Equation::sized(total_w, h, axis, em);
    draw_delim(&mut out, left, 0., lw, h, sw);
    out.put(inner, lw + lpad, axis - inner_axis);
    draw_delim(&mut out, right, total_w - rw, rw, h, sw);
    out
}

fn delim_width(d: Delim, em: f32, h: f32) -> f32 {
    match d {
        Delim::None => 0.,
        Delim::Bar => (em * 0.18).max(2.5),
        Delim::DoubleBar => (em * 0.30).max(4.0),
        Delim::BraceL | Delim::BraceR => (em * 0.34 + h * 0.04).min(em * 0.65),
        _ => (em * 0.28 + h * 0.035).min(em * 0.58),
    }
}

fn draw_delim(out: &mut Equation, d: Delim, x: f32, w: f32, h: f32, sw: f32) {
    let top = sw;
    let bot = (h - sw).max(top + 1.);
    let mid = h * 0.5;
    match d {
        Delim::None => {}
        Delim::ParenL => {
            out.say("open parenthesis", "قوس مفتوح");
            out.paths.push(MathPath::Stroke {
                points: vec![
                    [x + w * 0.88, top],
                    [x + w * 0.08, mid],
                    [x + w * 0.88, bot],
                ],
                curved: true,
                width: sw,
            });
        }
        Delim::ParenR => {
            out.say("close parenthesis", "قوس مغلق");
            out.paths.push(MathPath::Stroke {
                points: vec![
                    [x + w * 0.12, top],
                    [x + w * 0.92, mid],
                    [x + w * 0.12, bot],
                ],
                curved: true,
                width: sw,
            });
        }
        Delim::BracketL => {
            out.say("open bracket", "معقوفة مفتوحة");
            out.paths.push(MathPath::Stroke {
                points: vec![
                    [x + w * 0.88, top],
                    [x + w * 0.20, top],
                    [x + w * 0.20, bot],
                    [x + w * 0.88, bot],
                ],
                curved: false,
                width: sw,
            });
        }
        Delim::BracketR => {
            out.say("close bracket", "معقوفة مغلقة");
            out.paths.push(MathPath::Stroke {
                points: vec![
                    [x + w * 0.12, top],
                    [x + w * 0.80, top],
                    [x + w * 0.80, bot],
                    [x + w * 0.12, bot],
                ],
                curved: false,
                width: sw,
            });
        }
        Delim::BraceL => {
            out.say("open brace", "حاصرة مفتوحة");
            let q1 = top + (mid - top) * 0.5;
            let q3 = mid + (bot - mid) * 0.5;
            out.paths.push(MathPath::Stroke {
                points: vec![
                    [x + w * 0.88, top],
                    [x + w * 0.46, top + sw * 1.2],
                    [x + w * 0.46, q1],
                    [x + w * 0.46, mid - sw * 1.2],
                    [x + w * 0.10, mid],
                    [x + w * 0.46, mid + sw * 1.2],
                    [x + w * 0.46, q3],
                    [x + w * 0.46, bot - sw * 1.2],
                    [x + w * 0.88, bot],
                ],
                curved: false,
                width: sw,
            });
        }
        Delim::BraceR => {
            out.say("close brace", "حاصرة مغلقة");
            let q1 = top + (mid - top) * 0.5;
            let q3 = mid + (bot - mid) * 0.5;
            out.paths.push(MathPath::Stroke {
                points: vec![
                    [x + w * 0.12, top],
                    [x + w * 0.54, top + sw * 1.2],
                    [x + w * 0.54, q1],
                    [x + w * 0.54, mid - sw * 1.2],
                    [x + w * 0.90, mid],
                    [x + w * 0.54, mid + sw * 1.2],
                    [x + w * 0.54, q3],
                    [x + w * 0.54, bot - sw * 1.2],
                    [x + w * 0.12, bot],
                ],
                curved: false,
                width: sw,
            });
        }
        Delim::Bar => {
            out.say("bar", "خط عمودي");
            let cx = x + w * 0.5;
            out.paths.push(MathPath::Stroke {
                points: vec![[cx, top], [cx, bot]],
                curved: false,
                width: sw,
            });
        }
        Delim::DoubleBar => {
            out.say("norm", "معيار");
            let a = x + w * 0.30;
            let b = x + w * 0.70;
            for cx in [a, b] {
                out.paths.push(MathPath::Stroke {
                    points: vec![[cx, top], [cx, bot]],
                    curved: false,
                    width: sw,
                });
            }
        }
        Delim::AngleL => {
            out.paths.push(MathPath::Stroke {
                points: vec![
                    [x + w * 0.85, top],
                    [x + w * 0.15, mid],
                    [x + w * 0.85, bot],
                ],
                curved: false,
                width: sw,
            });
        }
        Delim::AngleR => {
            out.paths.push(MathPath::Stroke {
                points: vec![
                    [x + w * 0.15, top],
                    [x + w * 0.85, mid],
                    [x + w * 0.15, bot],
                ],
                curved: false,
                width: sw,
            });
        }
        Delim::FloorL => {
            out.paths.push(MathPath::Stroke {
                points: vec![
                    [x + w * 0.22, top],
                    [x + w * 0.22, bot],
                    [x + w * 0.88, bot],
                ],
                curved: false,
                width: sw,
            });
        }
        Delim::FloorR => {
            out.paths.push(MathPath::Stroke {
                points: vec![
                    [x + w * 0.78, top],
                    [x + w * 0.78, bot],
                    [x + w * 0.12, bot],
                ],
                curved: false,
                width: sw,
            });
        }
        Delim::CeilL => {
            out.paths.push(MathPath::Stroke {
                points: vec![
                    [x + w * 0.88, top],
                    [x + w * 0.22, top],
                    [x + w * 0.22, bot],
                ],
                curved: false,
                width: sw,
            });
        }
        Delim::CeilR => {
            out.paths.push(MathPath::Stroke {
                points: vec![
                    [x + w * 0.12, top],
                    [x + w * 0.78, top],
                    [x + w * 0.78, bot],
                ],
                curved: false,
                width: sw,
            });
        }
    }
}

fn layout_accent(kind: AccentKind, inner: Equation, ctx: BuildCtx<'_>) -> Equation {
    let em = ctx.em;
    let sw = ctx.stroke_w();
    if kind == AccentKind::Underline {
        let gap = em * 0.10;
        let w = inner.width;
        let h = inner.height + gap + sw;
        let axis = inner.axis;
        let mut out = Equation::sized(w, h, axis, em);
        out.put(inner, 0., 0.);
        out.paths.push(MathPath::Rect {
            x: 0.,
            y: h - sw,
            w: w.max(1.),
            h: sw,
        });
        return out;
    }
    let head = em * 0.24;
    let w = inner.width.max(em * 0.35);
    let h = inner.height + head;
    let axis = inner.axis + head;
    let iw = inner.width;
    let mut out = Equation::sized(w, h, axis, em);
    out.put(inner, (w - iw) * 0.5, head);
    let y = head * 0.55;
    match kind {
        AccentKind::Bar => {
            out.say("bar", "خط علوي");
            out.paths.push(MathPath::Rect {
                x: em * 0.03,
                y: y - sw * 0.5,
                w: (w - em * 0.06).max(1.),
                h: sw,
            });
        }
        AccentKind::Hat | AccentKind::WideHat => {
            out.say("hat", "قبعة");
            let span = if kind == AccentKind::WideHat {
                (w * 0.90).max(em * 0.36)
            } else {
                (em * 0.44).min(w * 0.95)
            };
            let cx = w * 0.5;
            out.paths.push(MathPath::Stroke {
                points: vec![
                    [cx - span * 0.5, y + head * 0.28],
                    [cx, y - head * 0.32],
                    [cx + span * 0.5, y + head * 0.28],
                ],
                curved: false,
                width: sw,
            });
        }
        AccentKind::Tilde => {
            out.say("tilde", "مدة");
            let span = (w * 0.85).clamp(em * 0.36, w);
            let x0 = (w - span) * 0.5;
            out.paths.push(MathPath::Stroke {
                points: vec![
                    [x0, y + head * 0.16],
                    [x0 + span * 0.33, y - head * 0.24],
                    [x0 + span * 0.66, y + head * 0.24],
                    [x0 + span, y - head * 0.16],
                ],
                curved: false,
                width: sw,
            });
        }
        AccentKind::VecArrow => {
            out.say("vector", "متجه");
            let x0 = em * 0.04;
            let x1 = (w - em * 0.04).max(x0 + em * 0.25);
            let tip = (em * 0.16).min((x1 - x0) * 0.45);
            out.paths.push(MathPath::Stroke {
                points: vec![[x0, y], [x1, y]],
                curved: false,
                width: sw,
            });
            out.paths.push(MathPath::Stroke {
                points: vec![
                    [x1 - tip, y - tip * 0.7],
                    [x1, y],
                    [x1 - tip, y + tip * 0.7],
                ],
                curved: false,
                width: sw,
            });
        }
        AccentKind::Dot => {
            let r = (sw * 1.3).max(1.2);
            out.paths.push(MathPath::Rect {
                x: w * 0.5 - r * 0.5,
                y: y - r * 0.5,
                w: r,
                h: r,
            });
        }
        AccentKind::Ddot => {
            let r = (sw * 1.3).max(1.2);
            let gap = (em * 0.12).max(r * 1.6);
            for dx in [-gap * 0.5, gap * 0.5] {
                out.paths.push(MathPath::Rect {
                    x: w * 0.5 + dx - r * 0.5,
                    y: y - r * 0.5,
                    w: r,
                    h: r,
                });
            }
        }
        AccentKind::Underline => {}
    }
    out
}

// ============================================================================
// Symbol Lookup (shared by LaTeX and AsciiMath)
// ============================================================================

struct SymDef {
    glyph: &'static str,
    italic: bool,
    op_space: bool,
    big_op: bool,
}

impl SymDef {
    const fn plain(glyph: &'static str) -> Self {
        Self {
            glyph,
            italic: false,
            op_space: false,
            big_op: false,
        }
    }
    const fn italic(glyph: &'static str) -> Self {
        Self {
            glyph,
            italic: true,
            op_space: false,
            big_op: false,
        }
    }
    const fn op(glyph: &'static str) -> Self {
        Self {
            glyph,
            italic: false,
            op_space: true,
            big_op: false,
        }
    }
    const fn big(glyph: &'static str) -> Self {
        Self {
            glyph,
            italic: false,
            op_space: false,
            big_op: true,
        }
    }
}

fn lookup_symbol(name: &str) -> Option<SymDef> {
    Some(match name {
        // Lowercase Greek
        "alpha" => SymDef::italic("α"),
        "beta" => SymDef::italic("β"),
        "gamma" => SymDef::italic("γ"),
        "delta" => SymDef::italic("δ"),
        "epsilon" | "varepsilon" => SymDef::italic("ε"),
        "zeta" => SymDef::italic("ζ"),
        "eta" => SymDef::italic("η"),
        "theta" | "vartheta" => SymDef::italic("θ"),
        "iota" => SymDef::italic("ι"),
        "kappa" => SymDef::italic("κ"),
        "lambda" => SymDef::italic("λ"),
        "mu" => SymDef::italic("μ"),
        "nu" => SymDef::italic("ν"),
        "xi" => SymDef::italic("ξ"),
        "pi" | "varpi" => SymDef::italic("π"),
        "rho" | "varrho" => SymDef::italic("ρ"),
        "sigma" | "varsigma" => SymDef::italic("σ"),
        "tau" => SymDef::italic("τ"),
        "upsilon" => SymDef::italic("υ"),
        "phi" | "varphi" => SymDef::italic("φ"),
        "chi" => SymDef::italic("χ"),
        "psi" => SymDef::italic("ψ"),
        "omega" => SymDef::italic("ω"),
        // Uppercase Greek
        "Gamma" => SymDef::plain("Γ"),
        "Delta" => SymDef::plain("Δ"),
        "Theta" => SymDef::plain("Θ"),
        "Lambda" => SymDef::plain("Λ"),
        "Xi" => SymDef::plain("Ξ"),
        "Pi" => SymDef::plain("Π"),
        "Sigma" => SymDef::plain("Σ"),
        "Upsilon" => SymDef::plain("Υ"),
        "Phi" => SymDef::plain("Φ"),
        "Psi" => SymDef::plain("Ψ"),
        "Omega" => SymDef::plain("Ω"),
        // Big operators
        "sum" => SymDef::big("∑"),
        "prod" => SymDef::big("∏"),
        "coprod" => SymDef::big("∐"),
        "int" => SymDef::big("∫"),
        "iint" => SymDef::big("∬"),
        "iiint" => SymDef::big("∭"),
        "oint" => SymDef::big("∮"),
        "bigcup" | "uuu" => SymDef::big("⋃"),
        "bigcap" | "nnn" => SymDef::big("⋂"),
        "bigoplus" => SymDef::big("⨁"),
        "bigotimes" => SymDef::big("⨂"),
        "bigsqcup" => SymDef::big("⨆"),
        "bigvee" => SymDef::big("⋁"),
        "bigwedge" => SymDef::big("⋀"),
        // Upright functions (with limits on lim/max/min/sup/inf)
        "lim" => SymDef::big("lim"),
        "limsup" => SymDef::big("lim sup"),
        "liminf" => SymDef::big("lim inf"),
        "max" => SymDef::big("max"),
        "min" => SymDef::big("min"),
        "sup" => SymDef::big("sup"),
        "inf" => SymDef::big("inf"),
        "det" => SymDef::big("det"),
        "gcd" => SymDef::big("gcd"),
        "Pr" => SymDef::big("Pr"),
        "sin" => SymDef::plain("sin"),
        "cos" => SymDef::plain("cos"),
        "tan" => SymDef::plain("tan"),
        "cot" => SymDef::plain("cot"),
        "sec" => SymDef::plain("sec"),
        "csc" => SymDef::plain("csc"),
        "arcsin" => SymDef::plain("arcsin"),
        "arccos" => SymDef::plain("arccos"),
        "arctan" => SymDef::plain("arctan"),
        "sinh" => SymDef::plain("sinh"),
        "cosh" => SymDef::plain("cosh"),
        "tanh" => SymDef::plain("tanh"),
        "coth" => SymDef::plain("coth"),
        "log" => SymDef::plain("log"),
        "ln" => SymDef::plain("ln"),
        "lg" => SymDef::plain("lg"),
        "exp" => SymDef::plain("exp"),
        "dim" => SymDef::plain("dim"),
        "ker" => SymDef::plain("ker"),
        "hom" => SymDef::plain("hom"),
        "arg" => SymDef::plain("arg"),
        "deg" => SymDef::plain("deg"),
        "mod" | "bmod" => SymDef::op("mod"),
        // Binary operators & relations
        "pm" => SymDef::op("±"),
        "mp" => SymDef::op("∓"),
        "times" | "xx" => SymDef::op("×"),
        "div" => SymDef::op("÷"),
        "cdot" => SymDef::op("·"),
        "ast" => SymDef::op("∗"),
        "star" => SymDef::op("⋆"),
        "circ" => SymDef::op("∘"),
        "bullet" => SymDef::op("∙"),
        "oplus" => SymDef::op("⊕"),
        "ominus" => SymDef::op("⊖"),
        "otimes" => SymDef::op("⊗"),
        "leq" | "le" => SymDef::op("≤"),
        "geq" | "ge" => SymDef::op("≥"),
        "neq" | "ne" => SymDef::op("≠"),
        "approx" => SymDef::op("≈"),
        "equiv" => SymDef::op("≡"),
        "sim" => SymDef::op("∼"),
        "simeq" => SymDef::op("≃"),
        "cong" => SymDef::op("≅"),
        "propto" | "prop" => SymDef::op("∝"),
        "ll" => SymDef::op("≪"),
        "gg" => SymDef::op("≫"),
        "prec" => SymDef::op("≺"),
        "succ" => SymDef::op("≻"),
        "in" => SymDef::op("∈"),
        "notin" => SymDef::op("∉"),
        "ni" | "owns" => SymDef::op("∋"),
        "subset" | "sub" => SymDef::op("⊂"),
        "supset" => SymDef::op("⊃"),
        "subseteq" | "sube" => SymDef::op("⊆"),
        "supseteq" | "supe" => SymDef::op("⊇"),
        "cup" | "uu" => SymDef::op("∪"),
        "cap" | "nn" => SymDef::op("∩"),
        "setminus" => SymDef::op("∖"),
        "land" | "wedge" => SymDef::op("∧"),
        "lor" | "vee" => SymDef::op("∨"),
        "vdash" => SymDef::op("⊢"),
        "models" => SymDef::op("⊨"),
        "perp" => SymDef::op("⊥"),
        "parallel" | "mid" => SymDef::op("∣"),
        // Arrows
        "to" | "rightarrow" | "rarr" => SymDef::op("→"),
        "leftarrow" | "gets" | "larr" => SymDef::op("←"),
        "leftrightarrow" | "harr" => SymDef::op("↔"),
        "Rightarrow" | "implies" | "rArr" => SymDef::op("⇒"),
        "Leftarrow" | "impliedby" | "lArr" => SymDef::op("⇐"),
        "Leftrightarrow" | "iff" | "hArr" => SymDef::op("⇔"),
        "mapsto" => SymDef::op("↦"),
        "uparrow" | "uarr" => SymDef::op("↑"),
        "downarrow" | "darr" => SymDef::op("↓"),
        "longrightarrow" => SymDef::op("⟶"),
        "Longrightarrow" => SymDef::op("⟹"),
        "longleftarrow" => SymDef::op("⟵"),
        "Longleftarrow" => SymDef::op("⟸"),
        // Miscellaneous symbols
        "infty" | "oo" => SymDef::plain("∞"),
        "partial" | "del" => SymDef::plain("∂"),
        "nabla" | "grad" => SymDef::plain("∇"),
        "emptyset" | "varnothing" => SymDef::plain("∅"),
        "forall" | "AA" => SymDef::plain("∀"),
        "exists" | "EE" => SymDef::plain("∃"),
        "nexists" => SymDef::plain("∄"),
        "neg" | "lnot" | "not" => SymDef::plain("¬"),
        "top" => SymDef::plain("⊤"),
        "bot" => SymDef::plain("⊥"),
        "hbar" => SymDef::italic("ℏ"),
        "ell" => SymDef::italic("ℓ"),
        "Re" => SymDef::plain("ℜ"),
        "Im" => SymDef::plain("ℑ"),
        "aleph" => SymDef::plain("ℵ"),
        "wp" => SymDef::plain("℘"),
        "angle" => SymDef::plain("∠"),
        "triangle" => SymDef::plain("△"),
        "ldots" | "dots" => SymDef::plain("…"),
        "cdots" => SymDef::plain("⋯"),
        "vdots" => SymDef::plain("⋮"),
        "ddots" => SymDef::plain("⋱"),
        "prime" => SymDef::plain("′"),
        "degree" => SymDef::plain("°"),
        "CC" => SymDef::plain("ℂ"),
        "NN" => SymDef::plain("ℕ"),
        "QQ" => SymDef::plain("ℚ"),
        "RR" => SymDef::plain("ℝ"),
        "ZZ" => SymDef::plain("ℤ"),
        _ => return None,
    })
}

fn to_blackboard(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'C' => 'ℂ',
            'H' => 'ℍ',
            'N' => 'ℕ',
            'P' => 'ℙ',
            'Q' => 'ℚ',
            'R' => 'ℝ',
            'Z' => 'ℤ',
            'A'..='Z' => char::from_u32(0x1D538 + (c as u32 - 'A' as u32)).unwrap_or(c),
            'a'..='z' => char::from_u32(0x1D552 + (c as u32 - 'a' as u32)).unwrap_or(c),
            '0'..='9' => char::from_u32(0x1D7D8 + (c as u32 - '0' as u32)).unwrap_or(c),
            _ => c,
        })
        .collect()
}

fn expr_to_plain(e: &Expr) -> String {
    match e {
        Expr::Sym { text, .. } => text.clone(),
        Expr::Row(items) => items.iter().map(expr_to_plain).collect(),
        Expr::Style { inner, .. } => expr_to_plain(inner),
        _ => String::new(),
    }
}

// ============================================================================
// LaTeX Parser
// ============================================================================

struct LatexParser<'a> {
    src: &'a str,
    pos: usize,
    nodes: usize,
}

impl<'a> LatexParser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            pos: 0,
            nodes: 0,
        }
    }

    fn skip_ws(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.pos += c.len_utf8();
            } else if c == '%' {
                // LaTeX comment to end of line
                while let Some(ch) = self.peek() {
                    self.pos += ch.len_utf8();
                    if ch == '\n' {
                        break;
                    }
                }
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn starts_with(&self, s: &str) -> bool {
        self.src[self.pos..].starts_with(s)
    }

    fn parse_expr(&mut self, depth: usize, stop_cmd: Option<&str>) -> Expr {
        if depth > MAX_MATH_DEPTH || self.nodes >= MAX_MATH_NODES {
            return Expr::Row(Vec::new());
        }
        let mut items: Vec<Expr> = Vec::new();
        let mut infix_split: Option<(usize, bool)> = None; // (index, has_bar) for \over / \choose
        let mut display_override: Option<bool> = None;

        while self.pos < self.src.len() && self.nodes < MAX_MATH_NODES {
            self.skip_ws();
            let Some(c) = self.peek() else { break };
            if c == '}' || c == '&' {
                break;
            }
            if let Some(stop) = stop_cmd
                && self.starts_with(stop)
            {
                break;
            }
            if self.starts_with("\\\\") && stop_cmd == Some("\\end") {
                break;
            }
            // Check \over or \choose before consuming atom
            if let Some(cmd) = self.peek_command() {
                match cmd {
                    "right" if stop_cmd == Some("\\right") => break,
                    "end" if stop_cmd == Some("\\end") => break,
                    "over" => {
                        self.read_command();
                        infix_split = Some((items.len(), true));
                        continue;
                    }
                    "choose" => {
                        self.read_command();
                        infix_split = Some((items.len(), false));
                        continue;
                    }
                    "displaystyle" => {
                        self.read_command();
                        display_override = Some(true);
                        continue;
                    }
                    "textstyle" | "scriptstyle" => {
                        self.read_command();
                        display_override = Some(false);
                        continue;
                    }
                    _ => {}
                }
            }
            let Some(atom) = self.parse_scripted_atom(depth + 1) else {
                break;
            };
            items.push(atom);
        }

        let mut out = if let Some((at, bar)) = infix_split {
            let right = items.split_off(at);
            Expr::Frac {
                num: Box::new(collapse_row(items)),
                den: Box::new(collapse_row(right)),
                bar,
                display: display_override,
            }
        } else {
            collapse_row(items)
        };
        if let Some(disp) = display_override {
            out = Expr::Style {
                display: Some(disp),
                bold: false,
                italic: None,
                inner: Box::new(out),
            };
        }
        out
    }

    fn parse_scripted_atom(&mut self, depth: usize) -> Option<Expr> {
        let base = self.parse_primary(depth)?;
        let mut sub: Option<Box<Expr>> = None;
        let mut sup: Option<Box<Expr>> = None;
        let mut limits: Option<bool> = None;
        loop {
            self.skip_ws();
            if let Some(cmd) = self.peek_command() {
                if cmd == "limits" {
                    self.read_command();
                    limits = Some(true);
                    continue;
                } else if cmd == "nolimits" {
                    self.read_command();
                    limits = Some(false);
                    continue;
                }
            }
            match self.peek() {
                Some('_') if sub.is_none() => {
                    self.pos += 1;
                    let arg = self.parse_arg(depth + 1);
                    sub = Some(Box::new(arg));
                }
                Some('^') if sup.is_none() => {
                    self.pos += 1;
                    let arg = self.parse_arg(depth + 1);
                    sup = Some(Box::new(arg));
                }
                Some('\'') => {
                    let mut primes = String::new();
                    while self.peek() == Some('\'') {
                        self.pos += 1;
                        primes.push('′');
                    }
                    let prime_sym = Expr::Sym {
                        text: primes,
                        italic: false,
                        bold: false,
                        op_space: false,
                        big_op: false,
                    };
                    sup = Some(Box::new(match sup.take() {
                        Some(prev) => Expr::Row(vec![prime_sym, *prev]),
                        None => prime_sym,
                    }));
                }
                _ => break,
            }
        }
        if sub.is_some() || sup.is_some() {
            self.nodes += 1;
            Some(Expr::Script {
                base: Box::new(base),
                sub,
                sup,
                limits,
            })
        } else {
            Some(base)
        }
    }

    fn parse_arg(&mut self, depth: usize) -> Expr {
        if depth > MAX_MATH_DEPTH || self.nodes >= MAX_MATH_NODES {
            return Expr::Row(Vec::new());
        }
        self.skip_ws();
        if self.peek() == Some('{') {
            self.pos += 1;
            let inner = self.parse_expr(depth + 1, None);
            if self.peek() == Some('}') {
                self.pos += 1;
            }
            inner
        } else {
            self.parse_primary(depth + 1)
                .unwrap_or_else(|| Expr::Row(Vec::new()))
        }
    }

    fn parse_bracket_opt(&mut self, depth: usize) -> Option<Expr> {
        self.skip_ws();
        if self.peek() != Some('[') {
            return None;
        }
        self.pos += 1;
        let mut items = Vec::new();
        while self.pos < self.src.len() && self.nodes < MAX_MATH_NODES {
            self.skip_ws();
            if matches!(self.peek(), Some(']') | None) {
                break;
            }
            if let Some(a) = self.parse_scripted_atom(depth + 1) {
                items.push(a);
            } else {
                break;
            }
        }
        if self.peek() == Some(']') {
            self.pos += 1;
        }
        Some(collapse_row(items))
    }

    fn read_verbatim_brace(&mut self) -> String {
        self.skip_ws();
        if self.peek() != Some('{') {
            return String::new();
        }
        self.pos += 1;
        let start = self.pos;
        let mut depth = 1usize;
        while let Some(c) = self.peek() {
            if c == '\\' {
                self.pos += 1;
                if let Some(next) = self.peek() {
                    self.pos += next.len_utf8();
                }
                continue;
            }
            if c == '{' {
                depth += 1;
            } else if c == '}' {
                depth -= 1;
                if depth == 0 {
                    let text = self.src[start..self.pos].to_owned();
                    self.pos += 1;
                    return text;
                }
            }
            self.pos += c.len_utf8();
        }
        self.src[start..].to_owned()
    }

    fn peek_command(&self) -> Option<&'a str> {
        let rest = &self.src[self.pos..];
        let after = rest.strip_prefix('\\')?;
        let len = after
            .bytes()
            .take_while(|b| b.is_ascii_alphabetic())
            .count();
        (len > 0).then(|| &after[..len])
    }

    fn read_command(&mut self) -> &'a str {
        self.pos += 1; // skip '\'
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c.is_ascii_alphabetic() {
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == start
            && let Some(c) = self.peek()
        {
            self.pos += c.len_utf8();
        }
        &self.src[start..self.pos]
    }

    fn read_delim(&mut self) -> Delim {
        self.skip_ws();
        let Some(c) = self.peek() else {
            return Delim::None;
        };
        if c == '\\' {
            let cmd = self.read_command();
            return match cmd {
                "{" | "lbrace" => Delim::BraceL,
                "}" | "rbrace" => Delim::BraceR,
                "|" | "Vert" | "lVert" | "rVert" => Delim::DoubleBar,
                "vert" => Delim::Bar,
                "langle" => Delim::AngleL,
                "rangle" => Delim::AngleR,
                "lfloor" => Delim::FloorL,
                "rfloor" => Delim::FloorR,
                "lceil" => Delim::CeilL,
                "rceil" => Delim::CeilR,
                _ => Delim::None,
            };
        }
        self.pos += c.len_utf8();
        match c {
            '(' => Delim::ParenL,
            ')' => Delim::ParenR,
            '[' => Delim::BracketL,
            ']' => Delim::BracketR,
            '|' => Delim::Bar,
            '<' | '⟨' => Delim::AngleL,
            '>' | '⟩' => Delim::AngleR,
            '.' => Delim::None,
            _ => Delim::None,
        }
    }

    fn parse_primary(&mut self, depth: usize) -> Option<Expr> {
        if depth > MAX_MATH_DEPTH || self.nodes >= MAX_MATH_NODES {
            return None;
        }
        self.skip_ws();
        let c = self.peek()?;
        self.nodes += 1;
        match c {
            '{' => {
                self.pos += 1;
                let e = self.parse_expr(depth + 1, None);
                if self.peek() == Some('}') {
                    self.pos += 1;
                }
                Some(e)
            }
            '}' | '&' => None,
            '\\' => {
                let cmd = self.read_command();
                Some(self.parse_command(cmd, depth + 1))
            }
            '+' => {
                self.pos += 1;
                Some(sym("+", false, true))
            }
            '-' => {
                self.pos += 1;
                Some(sym("−", false, true))
            }
            '=' => {
                self.pos += 1;
                Some(sym("=", false, true))
            }
            '<' | '>' => {
                self.pos += 1;
                Some(sym(&c.to_string(), false, true))
            }
            '*' => {
                self.pos += 1;
                Some(sym("∗", false, true))
            }
            '0'..='9' => {
                let start = self.pos;
                while let Some(d) = self.peek() {
                    if d.is_ascii_digit()
                        || (d == '.'
                            && self.src[self.pos + 1..]
                                .chars()
                                .next()
                                .is_some_and(|n| n.is_ascii_digit()))
                    {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                Some(sym(&self.src[start..self.pos], false, false))
            }
            'a'..='z' | 'A'..='Z' => {
                self.pos += 1;
                Some(sym(&c.to_string(), true, false))
            }
            _ => {
                self.pos += c.len_utf8();
                let op = matches!(
                    c,
                    '±' | '×' | '÷' | '≤' | '≥' | '≠' | '≈' | '≡' | '∈' | '→' | '⇒'
                );
                Some(sym(&c.to_string(), false, op))
            }
        }
    }

    fn parse_command(&mut self, cmd: &str, depth: usize) -> Expr {
        match cmd {
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                let disp = match cmd {
                    "dfrac" | "cfrac" => Some(true),
                    "tfrac" => Some(false),
                    _ => None,
                };
                let num = self.parse_arg(depth);
                let den = self.parse_arg(depth);
                Expr::Frac {
                    num: Box::new(num),
                    den: Box::new(den),
                    bar: true,
                    display: disp,
                }
            }
            "binom" | "dbinom" | "tbinom" => {
                let disp = match cmd {
                    "dbinom" => Some(true),
                    "tbinom" => Some(false),
                    _ => None,
                };
                let num = self.parse_arg(depth);
                let den = self.parse_arg(depth);
                Expr::Frac {
                    num: Box::new(num),
                    den: Box::new(den),
                    bar: false,
                    display: disp,
                }
            }
            "sqrt" => {
                let index = self.parse_bracket_opt(depth).map(Box::new);
                let body = self.parse_arg(depth);
                Expr::Sqrt {
                    index,
                    body: Box::new(body),
                }
            }
            "left" => {
                let left = self.read_delim();
                let body = self.parse_expr(depth, Some("\\right"));
                if self.peek_command() == Some("right") {
                    self.read_command();
                }
                let right = self.read_delim();
                Expr::Delimited {
                    left,
                    right,
                    body: Box::new(body),
                }
            }
            "bigl" | "Bigl" | "biggl" | "Biggl" | "bigr" | "Bigr" | "biggr" | "Biggr" | "big"
            | "Big" | "bigg" | "Bigg" => {
                let d = self.read_delim();
                let s = match d {
                    Delim::ParenL => "(",
                    Delim::ParenR => ")",
                    Delim::BracketL => "[",
                    Delim::BracketR => "]",
                    Delim::BraceL => "{",
                    Delim::BraceR => "}",
                    Delim::Bar => "|",
                    Delim::DoubleBar => "‖",
                    Delim::AngleL => "⟨",
                    Delim::AngleR => "⟩",
                    Delim::FloorL => "⌊",
                    Delim::FloorR => "⌋",
                    Delim::CeilL => "⌈",
                    Delim::CeilR => "⌉",
                    Delim::None => "",
                };
                sym(s, false, false)
            }
            "overline" | "bar" => Expr::Accent {
                kind: AccentKind::Bar,
                body: Box::new(self.parse_arg(depth)),
            },
            "underline" => Expr::Accent {
                kind: AccentKind::Underline,
                body: Box::new(self.parse_arg(depth)),
            },
            "hat" => Expr::Accent {
                kind: AccentKind::Hat,
                body: Box::new(self.parse_arg(depth)),
            },
            "widehat" => Expr::Accent {
                kind: AccentKind::WideHat,
                body: Box::new(self.parse_arg(depth)),
            },
            "tilde" | "widetilde" => Expr::Accent {
                kind: AccentKind::Tilde,
                body: Box::new(self.parse_arg(depth)),
            },
            "vec" | "overrightarrow" => Expr::Accent {
                kind: AccentKind::VecArrow,
                body: Box::new(self.parse_arg(depth)),
            },
            "dot" => Expr::Accent {
                kind: AccentKind::Dot,
                body: Box::new(self.parse_arg(depth)),
            },
            "ddot" => Expr::Accent {
                kind: AccentKind::Ddot,
                body: Box::new(self.parse_arg(depth)),
            },
            "text" | "textrm" | "textup" | "mbox" | "hbox" | "texttt" => {
                let raw = self.read_verbatim_brace();
                sym(&raw, false, false)
            }
            "textbf" => {
                let raw = self.read_verbatim_brace();
                Expr::Sym {
                    text: raw,
                    italic: false,
                    bold: true,
                    op_space: false,
                    big_op: false,
                }
            }
            "textit" => {
                let raw = self.read_verbatim_brace();
                sym(&raw, true, false)
            }
            "mathrm" | "operatorname" => Expr::Style {
                display: None,
                bold: false,
                italic: Some(false),
                inner: Box::new(self.parse_arg(depth)),
            },
            "mathbf" | "boldsymbol" | "bm" => Expr::Style {
                display: None,
                bold: true,
                italic: Some(false),
                inner: Box::new(self.parse_arg(depth)),
            },
            "mathit" => Expr::Style {
                display: None,
                bold: false,
                italic: Some(true),
                inner: Box::new(self.parse_arg(depth)),
            },
            "mathbb" => {
                let arg = self.parse_arg(depth);
                let bb = to_blackboard(&expr_to_plain(&arg));
                sym(&bb, false, false)
            }
            "mathcal" => self.parse_arg(depth),
            "pmod" => {
                let arg = self.parse_arg(depth);
                Expr::Row(vec![
                    Expr::Space(0.35),
                    sym("(", false, false),
                    sym("mod", false, false),
                    Expr::Space(0.22),
                    arg,
                    sym(")", false, false),
                ])
            }
            "begin" => {
                let env = self.read_verbatim_brace();
                self.parse_environment(env.trim(), depth)
            }
            "," => Expr::Space(0.17),
            ":" | ">" => Expr::Space(0.22),
            ";" => Expr::Space(0.28),
            "!" => Expr::Space(0.0),
            " " => Expr::Space(0.33),
            "quad" => Expr::Space(1.0),
            "qquad" => Expr::Space(2.0),
            "{" | "lbrace" => sym("{", false, false),
            "}" | "rbrace" => sym("}", false, false),
            "|" | "Vert" => sym("‖", false, false),
            "%" | "$" | "#" | "&" | "_" => sym(cmd, false, false),
            "backslash" => sym("\\", false, false),
            "langle" => sym("⟨", false, false),
            "rangle" => sym("⟩", false, false),
            "lfloor" => sym("⌊", false, false),
            "rfloor" => sym("⌋", false, false),
            "lceil" => sym("⌈", false, false),
            "rceil" => sym("⌉", false, false),
            _ => {
                if let Some(def) = lookup_symbol(cmd) {
                    Expr::Sym {
                        text: def.glyph.into(),
                        italic: def.italic,
                        bold: false,
                        op_space: def.op_space,
                        big_op: def.big_op,
                    }
                } else {
                    sym(cmd, false, false)
                }
            }
        }
    }

    fn parse_environment(&mut self, env: &str, depth: usize) -> Expr {
        if env == "array" {
            // Skip optional column alignment spec `{ccc}`
            let _ = self.read_verbatim_brace();
        }
        let (left, right, align_left) = match env {
            "pmatrix" => (Delim::ParenL, Delim::ParenR, false),
            "bmatrix" => (Delim::BracketL, Delim::BracketR, false),
            "Bmatrix" => (Delim::BraceL, Delim::BraceR, false),
            "vmatrix" => (Delim::Bar, Delim::Bar, false),
            "Vmatrix" => (Delim::DoubleBar, Delim::DoubleBar, false),
            "cases" => (Delim::BraceL, Delim::None, true),
            "aligned" | "align" | "align*" | "gathered" => (Delim::None, Delim::None, true),
            _ => (Delim::None, Delim::None, false),
        };
        let mut rows: Vec<Vec<Expr>> = Vec::new();
        let mut current_row: Vec<Expr> = Vec::new();
        let mut cells = 0usize;
        while self.pos < self.src.len() && self.nodes < MAX_MATH_NODES && cells < MAX_MATRIX_CELLS {
            self.skip_ws();
            if self.peek_command() == Some("end") {
                self.read_command();
                let _ = self.read_verbatim_brace();
                break;
            }
            let cell = self.parse_expr(depth + 1, Some("\\end"));
            current_row.push(cell);
            cells += 1;
            self.skip_ws();
            if self.peek() == Some('&') {
                self.pos += 1;
            } else if self.starts_with("\\\\") {
                self.pos += 2;
                let _ = self.parse_bracket_opt(depth + 1); // optional `\\[4pt]`
                rows.push(std::mem::take(&mut current_row));
            } else if self.peek_command() == Some("end") {
                continue;
            } else {
                break;
            }
        }
        if !current_row.is_empty()
            && !(current_row.len() == 1 && matches!(&current_row[0], Expr::Row(v) if v.is_empty()))
        {
            rows.push(current_row);
        }
        if rows.is_empty() {
            rows.push(vec![Expr::Row(Vec::new())]);
        }
        Expr::Matrix {
            left,
            right,
            rows,
            align_left,
        }
    }
}

// ============================================================================
// AsciiMath Parser
// ============================================================================

struct AsciiParser<'a> {
    src: &'a str,
    pos: usize,
    nodes: usize,
}

impl<'a> AsciiParser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            pos: 0,
            nodes: 0,
        }
    }

    fn skip_ws(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn starts_with(&self, s: &str) -> bool {
        self.src[self.pos..].starts_with(s)
    }

    fn parse_list(&mut self, depth: usize, close: Option<&str>) -> Expr {
        if depth > MAX_MATH_DEPTH || self.nodes >= MAX_MATH_NODES {
            return Expr::Row(Vec::new());
        }
        let mut items = Vec::new();
        while self.pos < self.src.len() && self.nodes < MAX_MATH_NODES {
            self.skip_ws();
            if self.pos >= self.src.len() {
                break;
            }
            if let Some(cl) = close
                && self.starts_with(cl)
            {
                break;
            }
            if matches!(self.peek(), Some(')' | ']' | '}')) && close.is_some() {
                break;
            }
            let Some(item) = self.parse_frac(depth + 1) else {
                break;
            };
            items.push(item);
        }
        collapse_row(items)
    }

    fn parse_frac(&mut self, depth: usize) -> Option<Expr> {
        let first = self.parse_script(depth)?;
        self.skip_ws();
        // `//` in AsciiMath is literal `/`, while single `/` (not `/_`) is a fraction!
        if self.starts_with("/") && !self.starts_with("//") && !self.starts_with("/_") {
            self.pos += 1;
            let den = self
                .parse_script(depth + 1)
                .unwrap_or_else(|| Expr::Row(Vec::new()));
            self.nodes += 1;
            return Some(Expr::Frac {
                num: Box::new(unwrap_ascii_parens(first)),
                den: Box::new(unwrap_ascii_parens(den)),
                bar: true,
                display: None,
            });
        }
        Some(first)
    }

    fn parse_script(&mut self, depth: usize) -> Option<Expr> {
        let base = self.parse_simple(depth)?;
        let mut sub: Option<Box<Expr>> = None;
        let mut sup: Option<Box<Expr>> = None;
        loop {
            self.skip_ws();
            match self.peek() {
                Some('_') if sub.is_none() => {
                    self.pos += 1;
                    let s = self
                        .parse_simple(depth + 1)
                        .map(unwrap_ascii_parens)
                        .unwrap_or_else(|| Expr::Row(Vec::new()));
                    sub = Some(Box::new(s));
                }
                Some('^') if sup.is_none() => {
                    self.pos += 1;
                    let s = self
                        .parse_simple(depth + 1)
                        .map(unwrap_ascii_parens)
                        .unwrap_or_else(|| Expr::Row(Vec::new()));
                    sup = Some(Box::new(s));
                }
                _ => break,
            }
        }
        if sub.is_some() || sup.is_some() {
            self.nodes += 1;
            Some(Expr::Script {
                base: Box::new(base),
                sub,
                sup,
                limits: None,
            })
        } else {
            Some(base)
        }
    }

    fn try_parse_matrix(&mut self, open: char, close: char, depth: usize) -> Option<Expr> {
        // Look ahead for `[[a, b], [c, d]]` or `((a, b), (c, d))`
        let save = (self.pos, self.nodes);
        self.pos += 1; // consume outer open
        self.skip_ws();
        if self.peek() != Some(open) {
            (self.pos, self.nodes) = save;
            return None;
        }
        let mut rows: Vec<Vec<Expr>> = Vec::new();
        while self.pos < self.src.len() && rows.len() < MAX_MATRIX_CELLS {
            self.skip_ws();
            if self.peek() != Some(open) {
                (self.pos, self.nodes) = save;
                return None;
            }
            self.pos += 1; // consume row open
            let mut row = Vec::new();
            loop {
                let mut cell_items = Vec::new();
                while self.pos < self.src.len() && self.nodes < MAX_MATH_NODES {
                    self.skip_ws();
                    match self.peek() {
                        Some(c) if c == ',' || c == close => break,
                        None => break,
                        _ => {
                            if let Some(item) = self.parse_frac(depth + 1) {
                                cell_items.push(item);
                            } else {
                                break;
                            }
                        }
                    }
                }
                row.push(collapse_row(cell_items));
                self.skip_ws();
                if self.peek() == Some(',') {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            if self.peek() != Some(close) {
                (self.pos, self.nodes) = save;
                return None;
            }
            self.pos += 1; // consume row close
            rows.push(row);
            self.skip_ws();
            if self.peek() == Some(',') {
                self.pos += 1;
            } else {
                break;
            }
        }
        self.skip_ws();
        if self.peek() != Some(close) || rows.len() < 2 {
            (self.pos, self.nodes) = save;
            return None;
        }
        self.pos += 1; // consume outer close
        let (left, right) = if open == '[' {
            (Delim::BracketL, Delim::BracketR)
        } else {
            (Delim::ParenL, Delim::ParenR)
        };
        Some(Expr::Matrix {
            left,
            right,
            rows,
            align_left: false,
        })
    }

    fn parse_simple(&mut self, depth: usize) -> Option<Expr> {
        if depth > MAX_MATH_DEPTH || self.nodes >= MAX_MATH_NODES {
            return None;
        }
        self.skip_ws();
        let c = self.peek()?;
        self.nodes += 1;

        // Multi-character AsciiMath operator & bracket tokens (longest first):
        for &(tok, glyph, op) in &[
            ("<=>", "⇔", true),
            ("|->", "↦", true),
            ("|--", "⊢", true),
            ("|==", "⊨", true),
            ("!in", "∉", true),
            ("***", "⋆", true),
            ("...", "…", false),
            ("|__", "⌊", false),
            ("__|", "⌋", false),
            ("+-", "±", true),
            ("-+", "∓", true),
            ("xx", "×", true),
            ("-:", "÷", true),
            ("**", "∗", true),
            ("//", "/", false),
            ("!=", "≠", true),
            ("<=", "≤", true),
            (">=", "≥", true),
            ("~=", "≅", true),
            ("~~", "≈", true),
            ("-=", "≡", true),
            ("->", "→", true),
            ("<-", "←", true),
            ("=>", "⇒", true),
            ("^^", "∧", true),
            ("vv", "∨", true),
            ("O/", "∅", false),
            ("/_", "∠", false),
            ("|~", "⌈", false),
            ("~|", "⌉", false),
        ] {
            if self.starts_with(tok) {
                // Ensure alphabetic token prefixes like `!in` or `xx` don't split longer words:
                let tail = &self.src[self.pos + tok.len()..];
                let alpha_end = tok.as_bytes().last().is_some_and(u8::is_ascii_alphabetic);
                if alpha_end
                    && tail
                        .chars()
                        .next()
                        .is_some_and(|ch| ch.is_ascii_alphabetic())
                {
                    continue;
                }
                self.pos += tok.len();
                return Some(sym(glyph, false, op));
            }
        }

        if self.starts_with("(:") {
            self.pos += 2;
            let body = self.parse_list(depth + 1, Some(":)"));
            if self.starts_with(":)") {
                self.pos += 2;
            }
            return Some(Expr::Delimited {
                left: Delim::AngleL,
                right: Delim::AngleR,
                body: Box::new(body),
            });
        }

        match c {
            '"' => {
                self.pos += 1;
                let start = self.pos;
                while let Some(ch) = self.peek() {
                    if ch == '"' {
                        let s = &self.src[start..self.pos];
                        self.pos += 1;
                        return Some(sym(s, false, false));
                    }
                    self.pos += ch.len_utf8();
                }
                Some(sym(&self.src[start..], false, false))
            }
            '(' => {
                if let Some(mat) = self.try_parse_matrix('(', ')', depth + 1) {
                    return Some(mat);
                }
                self.pos += 1;
                let body = self.parse_list(depth + 1, Some(")"));
                if self.peek() == Some(')') {
                    self.pos += 1;
                }
                Some(Expr::Delimited {
                    left: Delim::ParenL,
                    right: Delim::ParenR,
                    body: Box::new(body),
                })
            }
            '[' => {
                if let Some(mat) = self.try_parse_matrix('[', ']', depth + 1) {
                    return Some(mat);
                }
                self.pos += 1;
                let body = self.parse_list(depth + 1, Some("]"));
                if self.peek() == Some(']') {
                    self.pos += 1;
                }
                Some(Expr::Delimited {
                    left: Delim::BracketL,
                    right: Delim::BracketR,
                    body: Box::new(body),
                })
            }
            '{' => {
                self.pos += 1;
                let body = self.parse_list(depth + 1, Some("}"));
                if self.peek() == Some('}') {
                    self.pos += 1;
                }
                Some(Expr::Delimited {
                    left: Delim::BraceL,
                    right: Delim::BraceR,
                    body: Box::new(body),
                })
            }
            '\\' => {
                // Allow LaTeX commands inside backticks for forgiveness
                let mut lp = LatexParser {
                    src: self.src,
                    pos: self.pos,
                    nodes: self.nodes,
                };
                let cmd = lp.read_command();
                let res = lp.parse_command(cmd, depth + 1);
                self.pos = lp.pos;
                self.nodes = lp.nodes;
                Some(res)
            }
            '0'..='9' => {
                let start = self.pos;
                while let Some(d) = self.peek() {
                    if d.is_ascii_digit()
                        || (d == '.'
                            && self.src[self.pos + 1..]
                                .chars()
                                .next()
                                .is_some_and(|n| n.is_ascii_digit()))
                    {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                Some(sym(&self.src[start..self.pos], false, false))
            }
            'a'..='z' | 'A'..='Z' => {
                let start = self.pos;
                while let Some(ch) = self.peek() {
                    if ch.is_ascii_alphabetic() {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                let word = &self.src[start..self.pos];
                Some(self.resolve_ascii_word(word, depth + 1))
            }
            '+' => {
                self.pos += 1;
                Some(sym("+", false, true))
            }
            '-' => {
                self.pos += 1;
                Some(sym("−", false, true))
            }
            '=' | '<' | '>' => {
                self.pos += 1;
                Some(sym(&c.to_string(), false, true))
            }
            '*' => {
                self.pos += 1;
                Some(sym("·", false, true))
            }
            _ => {
                self.pos += c.len_utf8();
                Some(sym(&c.to_string(), false, false))
            }
        }
    }

    fn resolve_ascii_word(&mut self, word: &str, depth: usize) -> Expr {
        match word {
            "sqrt" => {
                let arg = self
                    .parse_simple(depth)
                    .map(unwrap_ascii_parens)
                    .unwrap_or_else(|| Expr::Row(Vec::new()));
                Expr::Sqrt {
                    index: None,
                    body: Box::new(arg),
                }
            }
            "root" => {
                let idx = self
                    .parse_simple(depth)
                    .map(unwrap_ascii_parens)
                    .unwrap_or_else(|| Expr::Row(Vec::new()));
                let body = self
                    .parse_simple(depth)
                    .map(unwrap_ascii_parens)
                    .unwrap_or_else(|| Expr::Row(Vec::new()));
                Expr::Sqrt {
                    index: Some(Box::new(idx)),
                    body: Box::new(body),
                }
            }
            "frac" => {
                let n = self
                    .parse_simple(depth)
                    .map(unwrap_ascii_parens)
                    .unwrap_or_else(|| Expr::Row(Vec::new()));
                let d = self
                    .parse_simple(depth)
                    .map(unwrap_ascii_parens)
                    .unwrap_or_else(|| Expr::Row(Vec::new()));
                Expr::Frac {
                    num: Box::new(n),
                    den: Box::new(d),
                    bar: true,
                    display: None,
                }
            }
            "hat" => self.unary_accent(AccentKind::Hat, depth),
            "bar" | "overline" => self.unary_accent(AccentKind::Bar, depth),
            "ul" | "underline" => self.unary_accent(AccentKind::Underline, depth),
            "vec" => self.unary_accent(AccentKind::VecArrow, depth),
            "dot" => self.unary_accent(AccentKind::Dot, depth),
            "ddot" => self.unary_accent(AccentKind::Ddot, depth),
            "tilde" => self.unary_accent(AccentKind::Tilde, depth),
            "abs" => {
                let arg = self
                    .parse_simple(depth)
                    .map(unwrap_ascii_parens)
                    .unwrap_or_else(|| Expr::Row(Vec::new()));
                Expr::Delimited {
                    left: Delim::Bar,
                    right: Delim::Bar,
                    body: Box::new(arg),
                }
            }
            "norm" => {
                let arg = self
                    .parse_simple(depth)
                    .map(unwrap_ascii_parens)
                    .unwrap_or_else(|| Expr::Row(Vec::new()));
                Expr::Delimited {
                    left: Delim::DoubleBar,
                    right: Delim::DoubleBar,
                    body: Box::new(arg),
                }
            }
            "floor" => {
                let arg = self
                    .parse_simple(depth)
                    .map(unwrap_ascii_parens)
                    .unwrap_or_else(|| Expr::Row(Vec::new()));
                Expr::Delimited {
                    left: Delim::FloorL,
                    right: Delim::FloorR,
                    body: Box::new(arg),
                }
            }
            "ceil" => {
                let arg = self
                    .parse_simple(depth)
                    .map(unwrap_ascii_parens)
                    .unwrap_or_else(|| Expr::Row(Vec::new()));
                Expr::Delimited {
                    left: Delim::CeilL,
                    right: Delim::CeilR,
                    body: Box::new(arg),
                }
            }
            "text" => {
                let arg = self
                    .parse_simple(depth)
                    .map(unwrap_ascii_parens)
                    .unwrap_or_else(|| Expr::Row(Vec::new()));
                sym(&expr_to_plain(&arg), false, false)
            }
            "bb" => {
                let arg = self
                    .parse_simple(depth)
                    .map(unwrap_ascii_parens)
                    .unwrap_or_else(|| Expr::Row(Vec::new()));
                sym(&to_blackboard(&expr_to_plain(&arg)), false, false)
            }
            "bbb" => {
                let arg = self
                    .parse_simple(depth)
                    .map(unwrap_ascii_parens)
                    .unwrap_or_else(|| Expr::Row(Vec::new()));
                sym(&to_blackboard(&expr_to_plain(&arg)), false, false)
            }
            "bf" => {
                let arg = self
                    .parse_simple(depth)
                    .map(unwrap_ascii_parens)
                    .unwrap_or_else(|| Expr::Row(Vec::new()));
                Expr::Style {
                    display: None,
                    bold: true,
                    italic: Some(false),
                    inner: Box::new(arg),
                }
            }
            "quad" => Expr::Space(1.0),
            "qquad" => Expr::Space(2.0),
            _ => {
                if let Some(def) = lookup_symbol(word) {
                    return Expr::Sym {
                        text: def.glyph.into(),
                        italic: def.italic,
                        bold: false,
                        op_space: def.op_space,
                        big_op: def.big_op,
                    };
                }
                // In AsciiMath, unknown multi-letter identifiers like `mc` split into
                // italic individual variable letters `m`, `c`!
                if word.len() == 1 {
                    sym(word, true, false)
                } else {
                    Expr::Row(
                        word.chars()
                            .map(|ch| sym(&ch.to_string(), true, false))
                            .collect(),
                    )
                }
            }
        }
    }

    fn unary_accent(&mut self, kind: AccentKind, depth: usize) -> Expr {
        let arg = self
            .parse_simple(depth)
            .map(unwrap_ascii_parens)
            .unwrap_or_else(|| Expr::Row(Vec::new()));
        Expr::Accent {
            kind,
            body: Box::new(arg),
        }
    }
}

fn unwrap_ascii_parens(e: Expr) -> Expr {
    match e {
        Expr::Delimited {
            left: Delim::ParenL,
            right: Delim::ParenR,
            body,
        }
        | Expr::Delimited {
            left: Delim::BraceL,
            right: Delim::BraceR,
            body,
        } => *body,
        other => other,
    }
}

fn sym(text: &str, italic: bool, op_space: bool) -> Expr {
    Expr::Sym {
        text: text.to_owned(),
        italic,
        bold: false,
        op_space,
        big_op: false,
    }
}

fn collapse_row(mut items: Vec<Expr>) -> Expr {
    if items.len() == 1 {
        items.pop().unwrap()
    } else {
        Expr::Row(items)
    }
}

// ============================================================================
// Bidi Mixed Text + Math Layout for TextBox
// ============================================================================

/// A placed equation on one visual line of a `TextBox`.
#[derive(Clone, Debug)]
pub struct PlacedEquation {
    /// Horizontal offset from the left edge of the line (`0..line.width`).
    pub x: f32,
    /// Horizontal scale factor (`<= 1.0` if shrunk to fit narrow wrap width).
    pub scale: f32,
    pub color: Color,
    pub equation: Equation,
}

/// One laid-out visual line of a `TextBox` containing math formulas.
#[derive(Clone, Debug)]
pub struct MathLine {
    /// Synthesized paragraph text for this paragraph (`synth_text`), matching `text_line.glyphs` bytes!
    pub synth_text: String,
    /// Source byte start in `TextBox::text` for paragraph alignment lookup (`t.left_at(source_start, width)`).
    pub source_start: usize,
    pub width: f32,
    /// Ascent above baseline (positive, page px).
    pub ascent: f32,
    /// Descent below baseline (positive, page px).
    pub descent: f32,
    /// Ordinary non-math glyphs on this line (with U+FFFC placeholder glyphs removed!).
    pub text_line: Line,
    /// Original run index in `TextBox::runs` for each span in `text_line`.
    pub span_runs: Vec<Option<usize>>,
    /// Placed equations on this line.
    pub equations: Vec<PlacedEquation>,
}

#[derive(Clone, Debug)]
pub struct MathBoxLayout {
    pub lines: Vec<MathLine>,
    pub max_width: f32,
    pub total_height: f32,
}

impl MathBoxLayout {
    pub fn first_baseline(&self, t: &TextBox) -> f32 {
        let b = t.content_box();
        let first_ascent = self.lines.first().map_or(t.size, |l| l.ascent);
        match t.anchor {
            Anchor::Top => b.y + first_ascent,
            Anchor::Middle => b.center().1 - self.total_height * 0.5 + first_ascent,
            Anchor::Bottom => b.y + b.h - self.total_height + first_ascent,
        }
    }
}

/// Lay out a `TextBox` that has `t.math == true` and at least one closed math formula.
/// Returns `None` if `t` has no closed math formulas or invalid dimensions.
pub fn layout_math_box(t: &TextBox) -> Option<MathBoxLayout> {
    if !t.math || !t.size.is_finite() || t.size < 1. {
        return None;
    }
    let b = t.content_box();
    if b.w <= 0. || b.h <= 0. {
        return None;
    }
    let source = &t.text[..t.text.floor_char_boundary(4096)];
    let all_spans = scan_math_spans(source);
    if all_spans.is_empty() {
        return None;
    }

    // Partition into paragraphs respecting `t.paragraphs`, ensuring we never split inside a math span.
    let mut cuts: Vec<usize> = vec![0];
    for Paragraph { start, .. } in &t.paragraphs {
        let at = (*start).min(source.len());
        if at > *cuts.last().unwrap()
            && !all_spans
                .iter()
                .any(|ms| ms.outer.start < at && at < ms.outer.end)
        {
            cuts.push(at);
        }
    }
    if *cuts.last().unwrap() < source.len() {
        cuts.push(source.len());
    }

    let wrap_width = if t.no_wrap && !t.ellipsize {
        100_000.
    } else {
        b.w
    };
    let max_lines = if t.ellipsize {
        1
    } else {
        (b.h / (t.size * 1.1)).ceil().clamp(1., 128.) as usize
    };

    let mut out_lines: Vec<MathLine> = Vec::new();
    for pair in cuts.windows(2) {
        let (p_from, p_to) = (pair[0], pair[1]);
        if p_to <= p_from || out_lines.len() >= max_lines {
            break;
        }
        let room = max_lines - out_lines.len();
        lay_out_math_paragraph(
            t,
            source,
            p_from..p_to,
            &all_spans,
            wrap_width,
            room,
            &mut out_lines,
        );
    }

    if out_lines.is_empty() {
        return None;
    }
    let max_width = out_lines.iter().map(|l| l.width).fold(0., f32::max);
    let total_height: f32 = out_lines.iter().map(|l| l.ascent + l.descent).sum();
    Some(MathBoxLayout {
        lines: out_lines,
        max_width,
        total_height,
    })
}

fn run_at(t: &TextBox, byte: usize) -> Option<usize> {
    t.runs
        .iter()
        .take(132)
        .position(|r| r.range.start <= byte && byte < r.range.end)
}

fn style_for_run(t: &TextBox, run_idx: Option<usize>) -> (f32, &str, bool, bool, Color) {
    if let Some(r) = run_idx.and_then(|i| t.runs.get(i)) {
        let mut c = r.color.unwrap_or(t.color);
        c[3] = t.color[3];
        (
            r.size.unwrap_or(t.size),
            r.font.as_deref().unwrap_or(&t.font),
            t.bold || r.bold,
            t.italic || r.italic,
            c,
        )
    } else {
        (t.size, &t.font, t.bold, t.italic, t.color)
    }
}

fn lay_out_math_paragraph(
    t: &TextBox,
    source: &str,
    para: Range<usize>,
    all_math: &[MathSpan],
    wrap_width: f32,
    max_lines: usize,
    out_lines: &mut Vec<MathLine>,
) {
    // Collect math spans inside `para`
    let p_math: Vec<&MathSpan> = all_math
        .iter()
        .filter(|ms| ms.outer.start >= para.start && ms.outer.end <= para.end)
        .collect();

    // Determine paragraph RTL from explicit setting or from SURROUNDING non-math text!
    let mut non_math_sample = String::new();
    let mut cur = para.start;
    for ms in &p_math {
        non_math_sample.push_str(&source[cur..ms.outer.start]);
        cur = ms.outer.end;
    }
    non_math_sample.push_str(&source[cur..para.end]);
    let para_rtl = t.rtl_at(para.start).unwrap_or_else(|| {
        if non_math_sample.chars().any(char::is_alphabetic) {
            is_rtl_text(&non_math_sample)
        } else {
            false
        }
    });

    // Build `synth_text`, `synth_spans`, `span_runs`, and `span_equations`
    let mut synth_text = String::with_capacity(para.len());
    let mut synth_spans: Vec<Span> = Vec::new();
    let mut span_runs: Vec<Option<usize>> = Vec::new();
    let mut span_eqs: Vec<Option<(Equation, Color)>> = Vec::new();

    let push_plain = |range: Range<usize>,
                      synth_text: &mut String,
                      synth_spans: &mut Vec<Span>,
                      span_runs: &mut Vec<Option<usize>>,
                      span_eqs: &mut Vec<Option<(Equation, Color)>>| {
        if range.start >= range.end {
            return;
        }
        if t.runs.is_empty() {
            let s_start = synth_text.len();
            synth_text.push_str(&source[range]);
            let s_end = synth_text.len();
            synth_spans.push(Span {
                range: s_start..s_end,
                style: Style {
                    size: t.size,
                    font: face(&t.font, t.bold, t.italic),
                    ..Style::default()
                },
            });
            span_runs.push(None);
            span_eqs.push(None);
            return;
        }
        let mut pos = range.start;
        while pos < range.end {
            let r_idx = run_at(t, pos);
            let next_boundary = t
                .runs
                .iter()
                .take(132)
                .flat_map(|r| [r.range.start, r.range.end])
                .filter(|&b| b > pos && b < range.end)
                .min()
                .unwrap_or(range.end);
            let (sz, fname, bold, italic, _) = style_for_run(t, r_idx);
            let s_start = synth_text.len();
            synth_text.push_str(&source[pos..next_boundary]);
            let s_end = synth_text.len();
            synth_spans.push(Span {
                range: s_start..s_end,
                style: Style {
                    size: sz,
                    font: face(fname, bold, italic),
                    ..Style::default()
                },
            });
            span_runs.push(r_idx);
            span_eqs.push(None);
            pos = next_boundary;
        }
    };

    let mut pos = para.start;
    for ms in &p_math {
        push_plain(
            pos..ms.outer.start,
            &mut synth_text,
            &mut synth_spans,
            &mut span_runs,
            &mut span_eqs,
        );
        let r_idx = run_at(t, ms.outer.start);
        let (sz, fname, bold, _, color) = style_for_run(t, r_idx);
        let eq = build_equation(
            &source[ms.inner.clone()],
            ms.flavor,
            ms.display,
            BuildCtx {
                font_name: fname,
                bold,
                eastern: t.eastern_digits,
                em: sz,
                display: ms.display,
            },
        );
        let obj_w = eq.width.min(wrap_width.max(sz)).max(0.5);
        let s_start = synth_text.len();
        synth_text.push('\u{fffc}');
        let s_end = synth_text.len();
        synth_spans.push(Span {
            range: s_start..s_end,
            style: Style {
                size: sz,
                font: face(fname, bold, false),
                object_width: obj_w,
                ..Style::default()
            },
        });
        span_runs.push(r_idx);
        span_eqs.push(Some((eq, color)));
        pos = ms.outer.end;
    }
    push_plain(
        pos..para.end,
        &mut synth_text,
        &mut synth_spans,
        &mut span_runs,
        &mut span_eqs,
    );

    let options = Options {
        max_lines,
        ellipsis: t.ellipsize,
        width: wrap_width,
        eastern_digits: t.eastern_digits,
        rtl: Some(para_rtl),
        ..Options::default()
    };

    if let Ok(shaped_lines) = nosos_text::layout(&synth_text, &synth_spans, options) {
        let clean_synth = synth_text.replace('\u{fffc}', "\u{200b}");
        for mut line in shaped_lines {
            let mut equations = Vec::new();
            let mut base_size = t.size;
            let mut max_up = 0f32;
            let mut max_down = 0f32;
            let mut kept_glyphs = Vec::with_capacity(line.glyphs.len());
            for mut g in line.glyphs {
                base_size = base_size.max(g.size);
                if let Some(Some((eq, color))) = g.span.and_then(|s| span_eqs.get(s)) {
                    let scale = if eq.width > 0. {
                        (g.advance / eq.width).min(1.0)
                    } else {
                        1.0
                    };
                    let axis_above = eq.em * AXIS_OFFSET_EM;
                    let up = eq.axis * scale + axis_above;
                    let down = ((eq.height - eq.axis) * scale - axis_above).max(0.);
                    max_up = max_up.max(up + 2.0);
                    max_down = max_down.max(down + 2.0);
                    equations.push(PlacedEquation {
                        x: g.x,
                        scale,
                        color: *color,
                        equation: eq.clone(),
                    });
                } else {
                    g.span = g.span.and_then(|s| span_runs.get(s).copied().flatten());
                    kept_glyphs.push(g);
                }
            }
            line.glyphs = kept_glyphs;
            let ascent = (base_size * 0.96).max(max_up);
            let descent = (base_size * 0.34).max(max_down);
            out_lines.push(MathLine {
                synth_text: clean_synth.clone(),
                source_start: para.start,
                width: line.width,
                ascent,
                descent,
                text_line: line,
                span_runs: span_runs.clone(),
                equations,
            });
        }
        return;
    }

    // Fontless fallback (`--no-default-features` without registered font faces):
    // Lay out line-by-line deterministically so SVG export & unit tests still succeed!
    for raw_line in synth_text.split('\n').take(max_lines) {
        let mut x = 0f32;
        let mut equations = Vec::new();
        let mut max_up = t.size * 0.96;
        let mut max_down = t.size * 0.34;
        // Walk spans intersecting this line
        let line_offset = raw_line.as_ptr() as usize - synth_text.as_ptr() as usize;
        let line_range = line_offset..line_offset + raw_line.len();
        let mut order: Vec<usize> = (0..synth_spans.len())
            .filter(|&i| {
                synth_spans[i].range.start < line_range.end
                    && synth_spans[i].range.end > line_range.start
            })
            .collect();
        if para_rtl {
            order.reverse();
        }
        for idx in order {
            if let Some((eq, color)) = &span_eqs[idx] {
                let axis_above = eq.em * AXIS_OFFSET_EM;
                max_up = max_up.max(eq.axis + axis_above + 2.0);
                max_down = max_down.max(((eq.height - eq.axis) - axis_above).max(0.) + 2.0);
                equations.push(PlacedEquation {
                    x,
                    scale: 1.0,
                    color: *color,
                    equation: eq.clone(),
                });
                x += eq.width;
            } else {
                let lo = synth_spans[idx].range.start.max(line_range.start);
                let hi = synth_spans[idx].range.end.min(line_range.end);
                let slice = &synth_text[lo..hi];
                x += slice.chars().count() as f32 * synth_spans[idx].style.size * 0.56;
            }
        }
        out_lines.push(MathLine {
            synth_text: synth_text.clone(),
            source_start: para.start,
            width: x,
            ascent: max_up,
            descent: max_down,
            text_line: Line {
                range: line_range,
                width: x,
                rtl: para_rtl,
                ..Line::default()
            },
            span_runs: span_runs.clone(),
            equations,
        });
    }
}

/// Write standalone SVG `<text>` and `<path>` elements for a math-enabled `TextBox`
/// (used by `write_svg` when no `TextEngine` glyph outliner is attached).
pub(crate) fn write_svg_math(out: &mut String, t: &TextBox, angle: f32) -> anyhow::Result<bool> {
    use std::fmt::Write as _;
    let Some(layout) = layout_math_box(t) else {
        return Ok(false);
    };
    if angle != 0. {
        let (cx, cy) = t.bounds.center();
        write!(out, r#"<g transform="rotate({angle} {cx} {cy})">"#)?;
    }
    let Box2 { x, y, w, h } = t.clip_box();
    let id = out.len();
    write!(
        out,
        r#"<defs><clipPath id="math{id}"><rect x="{x}" y="{y}" width="{w}" height="{h}"/></clipPath></defs><g clip-path="url(#math{id})"><title>"#
    )?;
    for ch in t.text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if (c as u32) >= 0x20 || matches!(c, '\t' | '\n') => out.push(c),
            _ => {}
        }
    }
    out.push_str("</title>");

    let hex = |c: Color| {
        (
            format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]),
            f32::from(c[3]) / 255.0,
        )
    };
    let mut baseline = layout.first_baseline(t);
    for (li, mline) in layout.lines.iter().enumerate() {
        if li > 0 {
            baseline += layout.lines[li - 1].descent + mline.ascent;
        }
        let left = t.left_at(mline.source_start, mline.width);
        // Emit surrounding non-math text segments using their shaped x positions (or line fallback)
        if !mline.text_line.glyphs.is_empty() {
            for chunk in mline.text_line.glyphs.chunk_by(|a, b| a.span == b.span) {
                let g0 = &chunk[0];
                let r_idx = g0.span;
                let (sz, _, bold, italic, color) = style_for_run(t, r_idx);
                let (ink, alpha) = hex(color);
                let lo = chunk.iter().map(|g| g.byte).min().unwrap_or(0);
                let hi_start = chunk.iter().map(|g| g.byte).max().unwrap_or(lo);
                let hi = mline.synth_text[hi_start..]
                    .chars()
                    .next()
                    .map_or(hi_start, |c| hi_start + c.len_utf8());
                let seg = mline
                    .synth_text
                    .get(lo..hi)
                    .unwrap_or("")
                    .trim_end_matches(['\r', '\n']);
                if seg.is_empty() || seg == "\u{fffc}" || seg == "\u{200b}" {
                    continue;
                }
                let gx = left + chunk.iter().map(|g| g.x).fold(f32::INFINITY, f32::min);
                let gw: f32 = chunk.iter().map(|g| g.advance).sum();
                let dir = if is_rtl_text(seg) { "rtl" } else { "ltr" };
                let tx = if dir == "rtl" { gx + gw * 0.5 } else { gx };
                let anchor = if dir == "rtl" { "middle" } else { "start" };
                write!(
                    out,
                    r#"<text x="{tx:.2}" y="{baseline:.2}" direction="{dir}" text-anchor="{anchor}" xml:space="preserve" font-size="{sz}" fill="{ink}" fill-opacity="{alpha:.3}" font-family="Carlito, Calibri, Arial, sans-serif""#
                )?;
                if bold {
                    out.push_str(r#" font-weight="700""#);
                }
                if italic {
                    out.push_str(r#" font-style="italic""#);
                }
                out.push('>');
                for ch in seg.chars().filter(|&c| c != '\u{fffc}' && c != '\u{200b}') {
                    match ch {
                        '&' => out.push_str("&amp;"),
                        '<' => out.push_str("&lt;"),
                        '>' => out.push_str("&gt;"),
                        _ => out.push(ch),
                    }
                }
                out.push_str("</text>");
            }
        } else {
            let plain = mline
                .synth_text
                .get(mline.text_line.range.clone())
                .unwrap_or("")
                .replace('\u{fffc}', "");
            let trimmed = plain.trim();
            if !trimmed.is_empty() {
                let (ink, alpha) = hex(t.color);
                let tx = match t.align_at(mline.source_start) {
                    Align::Left => left,
                    Align::Center => t.content_box().center().0,
                    Align::Right => left + mline.width,
                };
                write!(
                    out,
                    r#"<text x="{tx:.2}" y="{baseline:.2}" font-size="{}" fill="{ink}" fill-opacity="{alpha:.3}" font-family="Carlito, Calibri, Arial, sans-serif">"#,
                    t.size
                )?;
                for ch in trimmed.chars() {
                    match ch {
                        '&' => out.push_str("&amp;"),
                        '<' => out.push_str("&lt;"),
                        '>' => out.push_str("&gt;"),
                        _ => out.push(ch),
                    }
                }
                out.push_str("</text>");
            }
        }

        // Emit each placed Equation's atoms and vector rules/delimiters!
        for pe in &mline.equations {
            let eq = &pe.equation;
            let k = pe.scale;
            let (ink, alpha) = hex(pe.color);
            let ex = left + pe.x;
            let ey = baseline - eq.em * AXIS_OFFSET_EM - eq.axis * k;
            for atom in &eq.atoms {
                let ax = ex + atom.x * k;
                let ay = ey + atom.y * k;
                let asz = atom.size * k;
                write!(
                    out,
                    r#"<text x="{ax:.2}" y="{ay:.2}" font-size="{asz:.2}" fill="{ink}" fill-opacity="{alpha:.3}" font-family="Carlito, Calibri, Arial, sans-serif""#
                )?;
                if atom.bold {
                    out.push_str(r#" font-weight="700""#);
                }
                if atom.italic {
                    out.push_str(r#" font-style="italic""#);
                }
                out.push('>');
                for ch in atom.text.chars() {
                    match ch {
                        '&' => out.push_str("&amp;"),
                        '<' => out.push_str("&lt;"),
                        '>' => out.push_str("&gt;"),
                        _ => out.push(ch),
                    }
                }
                out.push_str("</text>");
            }
            for p in &eq.paths {
                match p {
                    MathPath::Rect { x, y, w, h } => {
                        write!(
                            out,
                            r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" fill="{ink}" fill-opacity="{alpha:.3}"/>"#,
                            ex + x * k,
                            ey + y * k,
                            (w * k).max(0.5),
                            (h * k).max(0.5)
                        )?;
                    }
                    MathPath::Stroke {
                        points,
                        curved,
                        width,
                    } => {
                        if points.len() < 2 {
                            continue;
                        }
                        out.push_str(r#"<path d=""#);
                        let p0 = points[0];
                        write!(out, "M{:.2} {:.2}", ex + p0[0] * k, ey + p0[1] * k)?;
                        if *curved && points.len() >= 3 && points.len() % 2 == 1 {
                            for pair in points[1..].as_chunks::<2>().0 {
                                let (p1, p2) = (pair[0], pair[1]);
                                write!(
                                    out,
                                    "Q{:.2} {:.2} {:.2} {:.2}",
                                    ex + p1[0] * k,
                                    ey + p1[1] * k,
                                    ex + p2[0] * k,
                                    ey + p2[1] * k
                                )?;
                            }
                        } else {
                            for pt in &points[1..] {
                                write!(out, "L{:.2} {:.2}", ex + pt[0] * k, ey + pt[1] * k)?;
                            }
                        }
                        write!(
                            out,
                            r#"" fill="none" stroke="{ink}" stroke-opacity="{alpha:.3}" stroke-width="{:.2}" stroke-linecap="round" stroke-linejoin="round"/>"#,
                            (width * k).max(0.6)
                        )?;
                    }
                }
            }
        }
    }
    out.push_str("</g>");
    if angle != 0. {
        out.push_str("</g>");
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> BuildCtx<'static> {
        BuildCtx {
            font_name: "",
            bold: false,
            eastern: false,
            em: 16.,
            display: true,
        }
    }

    #[test]
    fn scans_all_four_drawio_delimiters_and_leaves_currency_dollars_alone() {
        let text = r"Price $10-$20, inline \(a^2 + b^2\), display $$\frac{1}{2}$$, block \[x_i\], ascii `sqrt(x+1)` and unclosed $$abc";
        let spans = scan_math_spans(text);
        assert_eq!(spans.len(), 4);
        assert_eq!(&text[spans[0].inner.clone()], "a^2 + b^2");
        assert_eq!(
            (spans[0].flavor, spans[0].display),
            (MathFlavor::Latex, false)
        );
        assert_eq!(&text[spans[1].inner.clone()], r"\frac{1}{2}");
        assert_eq!(
            (spans[1].flavor, spans[1].display),
            (MathFlavor::Latex, true)
        );
        assert_eq!(&text[spans[2].inner.clone()], "x_i");
        assert_eq!(
            (spans[2].flavor, spans[2].display),
            (MathFlavor::Latex, true)
        );
        assert_eq!(&text[spans[3].inner.clone()], "sqrt(x+1)");
        assert_eq!(
            (spans[3].flavor, spans[3].display),
            (MathFlavor::AsciiMath, false)
        );
    }

    #[test]
    fn latex_fraction_root_power_and_matrix_build_geometry_and_bilingual_speech() {
        let eq = build_equation(
            r"\frac{\sqrt{x^2 + 1}}{2\pi}",
            MathFlavor::Latex,
            true,
            ctx(),
        );
        assert!(eq.width > 16. && eq.height > 20.);
        // Fraction bar Rect + Radical Stroke
        assert!(eq.paths.iter().any(|p| matches!(p, MathPath::Rect { .. })));
        assert!(
            eq.paths
                .iter()
                .any(|p| matches!(p, MathPath::Stroke { .. }))
        );
        // Numerator atoms lie above the axis, denominator atoms below the axis
        let pi_atom = eq.atoms.iter().find(|a| a.text == "π").unwrap();
        let x_atom = eq.atoms.iter().find(|a| a.text == "x").unwrap();
        assert!(x_atom.y < eq.axis && pi_atom.y > eq.axis);
        assert!(eq.speech(false).contains("square root of"));
        assert!(eq.speech(false).contains("over"));
        assert!(eq.speech(true).contains("الجذر التربيعي"));
        assert!(eq.speech(true).contains("على"));

        let mat = build_equation(
            r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}",
            MathFlavor::Latex,
            true,
            ctx(),
        );
        assert_eq!(mat.atoms.len(), 4);
        assert!(mat.paths.len() >= 2);
        assert!(mat.speech(false).contains("matrix"));
        assert!(mat.speech(true).contains("مصفوفة"));
    }

    #[test]
    fn asciimath_fractions_powers_roots_and_matrices_match_latex_structure() {
        let eq = build_equation(
            "(x+1)/(x-1) + sqrt(n^2) <= oo",
            MathFlavor::AsciiMath,
            false,
            ctx(),
        );
        assert!(eq.paths.iter().any(|p| matches!(p, MathPath::Rect { .. })));
        assert!(
            eq.paths
                .iter()
                .any(|p| matches!(p, MathPath::Stroke { .. }))
        );
        assert!(eq.atoms.iter().any(|a| a.text == "≤"));
        assert!(eq.atoms.iter().any(|a| a.text == "∞"));

        let mat = build_equation("[[1, 2], [3, 4]]", MathFlavor::AsciiMath, false, ctx());
        assert_eq!(mat.atoms.len(), 4);
        assert!(mat.speech(false).contains("open bracket"));
    }

    #[test]
    fn deeply_nested_adversarial_math_stays_bounded() {
        let deep = format!("{}{}", r"\frac{1}{".repeat(80), "x}".repeat(80));
        let eq = build_equation(&deep, MathFlavor::Latex, true, ctx());
        assert!(eq.width.is_finite() && eq.height.is_finite());
        assert!(eq.cost() <= MAX_EQUATION_COST);
    }
}
