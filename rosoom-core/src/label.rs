// SPDX-License-Identifier: MPL-2.0
//! Bounded inline formatting. No DOM, external resources or script execution.
use crate::{Color, TextBox};
use std::ops::Range;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub range: Range<usize>,
    pub bold: bool,
    pub italic: bool,
    pub font: Option<String>,
    pub size: Option<f32>,
    pub color: Option<Color>,
    pub link: Option<String>,
}
fn attr<'a>(mut s: &'a str, key: &str) -> Option<&'a str> {
    while let Some((name, tail)) = s.split_once('=') {
        let tail = tail.trim_start();
        let (value, rest) = if let Some(c @ ('\'' | '"')) = tail.chars().next() {
            tail[1..].split_once(c)?
        } else {
            tail.split_once(char::is_whitespace).unwrap_or((tail, ""))
        };
        if name.trim().eq_ignore_ascii_case(key) {
            return Some(value);
        }
        s = rest;
    }
    None
}
fn apply(run: &mut Run, k: &str, v: &str) {
    let v = v.trim();
    match k.trim() {
        "font-weight" => run.bold = matches!(v, "bold" | "600" | "700" | "800" | "900"),
        "font-style" => run.italic = v == "italic",
        "color" => {
            run.color = v
                .parse::<svgtypes::Color>()
                .ok()
                .map(|c| [c.red, c.green, c.blue, c.alpha])
                .or_else(|| crate::formats::color(v))
                .or(run.color)
        }
        "font-family" if v.len() <= 96 => run.font = Some(v.trim_matches(['\'', '"']).into()),
        "font-size" => {
            if let Ok(n) = v.trim_end_matches("px").parse::<f32>()
                && n.is_finite()
            {
                run.size = Some(n.clamp(1., 512.))
            }
        }
        _ => {}
    }
}
fn push(t: &mut TextBox, run: &Run, value: &str) {
    let start = t.text.len();
    t.text
        .push_str(&value[..value.floor_char_boundary(4096 - start)]);
    if t.text.len() == start {
        return;
    }
    if t.runs.len() >= 128 {
        if let Some(last) = t.runs.last_mut() {
            last.range.end = t.text.len();
        }
        return;
    }
    if let Some(last) = t.runs.last_mut()
        && last.range.end == start
        && last.bold == run.bold
        && last.italic == run.italic
        && last.font == run.font
        && last.size == run.size
        && last.color == run.color
        && last.link == run.link
    {
        last.range.end = t.text.len();
    } else {
        t.runs.push(Run {
            range: start..t.text.len(),
            ..run.clone()
        });
    }
}
fn tag_parts(tag: &str) -> (&str, &str) {
    let tag = tag.trim_end_matches('/');
    tag.split_once(char::is_whitespace).unwrap_or((tag, ""))
}

fn end_of_tag(input: &str) -> Option<usize> {
    let mut quoted = None;
    for (i, c) in input.char_indices() {
        if let Some(q) = quoted {
            if c == q {
                quoted = None;
            }
        } else if matches!(c, '\'' | '"') {
            quoted = Some(c);
        } else if c == '>' {
            return Some(i);
        }
    }
    None
}
pub fn rich(t: &mut TextBox, raw: &str) {
    t.text.clear();
    t.runs.clear();
    let mut run = Run::default();
    let mut stack = Vec::new();
    let mut input = &raw[..raw.floor_char_boundary(16384)];
    let mut lists: Vec<Option<usize>> = Vec::new();
    let mut ignored = 0usize;
    while !input.is_empty() && t.text.len() < 4096 {
        let Some((head, tail)) = input.split_once('<') else {
            push(t, &run, &html_escape::decode_html_entities(input));
            break;
        };
        push(t, &run, &html_escape::decode_html_entities(head));
        input = tail;
        if let Some(comment) = tail.strip_prefix("!--") {
            input = comment.split_once("-->").map_or("", |(_, rest)| rest);
            continue;
        }
        if !tail.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
            push(t, &run, "<");
            continue;
        }
        let Some(i) = end_of_tag(tail) else {
            push(t, &run, "<");
            push(t, &run, &html_escape::decode_html_entities(tail));
            break;
        };
        let tag = tail[..i].trim_end();
        input = &tail[i + 1..];
        let (name, attrs) = tag_parts(tag);
        let name = name.to_ascii_lowercase();
        if tag.ends_with('/') && name != "br" {
            continue;
        }
        if matches!(name.as_str(), "script" | "style") {
            let close = format!("</{name}");
            let Some(i) = input.to_ascii_lowercase().find(&close) else {
                break;
            };
            input = input[i..].split_once('>').map_or("", |(_, tail)| tail);
            continue;
        }
        if name == "br"
            || (matches!(
                name.as_str(),
                "div" | "/div" | "p" | "/p" | "li" | "/li" | "tr" | "/tr"
            ) && !t.text.is_empty()
                && !t.text.ends_with('\n'))
        {
            push(t, &run, "\n");
        }
        if matches!(name.as_str(), "td" | "th") && !t.text.is_empty() && !t.text.ends_with('\n') {
            push(t, &run, " ");
        }
        if matches!(name.as_str(), "ol" | "ul") {
            lists.push((name == "ol").then_some(1));
        } else if matches!(name.as_str(), "/ol" | "/ul") {
            lists.pop();
        }
        if name == "li" {
            if let Some(Some(n)) = lists.last_mut() {
                push(t, &run, &format!("{n}. "));
                *n += 1;
            } else {
                push(t, &run, "• ");
            }
        }
        if let Some(close) = name.strip_prefix('/') {
            if ignored > 0 {
                ignored -= 1;
            } else if let Some(pos) = stack
                .iter()
                .rposition(|(tag, _): &(String, Run)| tag == close)
            {
                run = stack[pos].1.clone();
                stack.truncate(pos);
            }
            continue;
        }
        if !matches!(
            name.as_str(),
            "b" | "strong" | "i" | "em" | "span" | "font" | "a" | "div" | "p" | "li"
        ) {
            continue;
        }
        if stack.len() >= 24 {
            ignored += 1;
            continue;
        }
        stack.push((name.clone(), run.clone()));
        match name.as_str() {
            "b" | "strong" => run.bold = true,
            "i" | "em" => run.italic = true,
            "a" => {
                if let Some(url) = attr(attrs, "href").filter(|v| {
                    v.len() <= 512 && (v.starts_with("https://") || v.starts_with("http://"))
                }) {
                    run.link = Some(url.replace("&amp;", "&"));
                    run.color = Some([0, 118, 174, 255]);
                }
            }
            "font" => {
                for (name, prop) in [
                    ("face", "font-family"),
                    ("color", "color"),
                    ("size", "font-size"),
                ] {
                    if let Some(v) = attr(attrs, name) {
                        if name == "size" {
                            if let Ok(level) = v.parse::<i16>() {
                                let level = if v.starts_with(['+', '-']) {
                                    level.saturating_add(3)
                                } else {
                                    level
                                };
                                run.size = Some(
                                    [10., 13., 16., 18., 24., 32., 48.]
                                        [level.clamp(1, 7) as usize - 1],
                                );
                            }
                        } else {
                            apply(&mut run, prop, v)
                        }
                    }
                }
            }
            _ => {}
        }
        if let Some(css) = attr(attrs, "style") {
            for (k, v) in css.split(';').filter_map(|s| s.split_once(':')) {
                apply(&mut run, k, v)
            }
        }
    }
    let end = t.text.trim_end_matches('\n').len();
    t.text.truncate(end);
    t.runs.retain(|r| r.range.start < end);
    if let Some(r) = t.runs.last_mut() {
        r.range.end = end;
    }
}
// Update only values consumed by the rich label parser. Keep original links,
// text, unrecognised attributes and the enclosing markup byte for byte.
pub(crate) fn recolor(html: &str, map: impl Fn(Color) -> Color) -> Option<std::sync::Arc<str>> {
    let mut out = String::new();
    let mut copied = 0;
    let mut rest = html;
    while let Some((_, after)) = rest.split_once('<') {
        let Some(end) = end_of_tag(after) else { break };
        let tag = &after[..end];
        rest = &after[end + 1..];
        let Some((name, attrs)) = tag.split_once(char::is_whitespace) else {
            continue;
        };
        let font = if name.eq_ignore_ascii_case("font") {
            attr(attrs, "color")
        } else {
            None
        };
        let css = attr(attrs, "style")
            .unwrap_or_default()
            .split(';')
            .filter_map(|s| s.split_once(':'))
            .filter(|(k, _)| k.trim() == "color")
            .map(|(_, v)| v);
        let mut values = font.into_iter().chain(css).collect::<Vec<_>>();
        values.sort_by_key(|v| v.as_ptr());
        for raw in values {
            let v = raw.trim();
            let mut run = Run::default();
            apply(&mut run, "color", v);
            let Some(c) = run.color else { continue };
            let next = map(c);
            if next == c {
                continue;
            }
            let i = v.as_ptr() as usize - html.as_ptr() as usize;
            out.push_str(&html[copied..i]);
            let [r, g, b, a] = next;
            out.push_str(&format!("#{r:02x}{g:02x}{b:02x}"));
            if a < 255 {
                out.push_str(&format!("{a:02x}"));
            }
            copied = i + v.len();
        }
    }
    if copied == 0 {
        return None;
    }
    out.push_str(&html[copied..]);
    Some(out.into())
}

/// Something that formatting inside a label can say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Part {
    Bold,
    Italic,
    Underline,
    Font,
    Size,
    Color,
}

/// The markup without one kind of formatting, or None when it has none of it.
/// Everything else stays byte for byte. A `<b>` becomes a `<span>`, so that
/// its attributes and its end still fit.
pub(crate) fn without(html: &str, part: Part) -> Option<String> {
    let (tags, css, font): (&[&str], &str, Option<&str>) = match part {
        Part::Bold => (&["b", "strong"], "font-weight", None),
        Part::Italic => (&["i", "em"], "font-style", None),
        Part::Underline => (&["u"], "text-decoration", None),
        Part::Font => (&[], "font-family", Some("face")),
        Part::Size => (&[], "font-size", Some("size")),
        Part::Color => (&[], "color", Some("color")),
    };
    let at = |s: &str| s.as_ptr() as usize - html.as_ptr() as usize;
    let mut cuts: Vec<(Range<usize>, String)> = Vec::new();
    let mut rest = html;
    while let Some((_, after)) = rest.split_once('<') {
        if let Some(comment) = after.strip_prefix("!--") {
            rest = comment.split_once("-->").map_or("", |(_, tail)| tail);
            continue;
        }
        if !after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
            rest = after;
            continue;
        }
        let Some(end) = end_of_tag(after) else { break };
        let tag = &after[..end];
        rest = &after[end + 1..];
        let (name, attrs) = tag_parts(tag);
        let bare = name.strip_prefix('/').unwrap_or(name);
        if tags.iter().any(|t| bare.eq_ignore_ascii_case(t)) {
            cuts.push((at(bare)..at(bare) + bare.len(), "span".into()));
        }
        if let Some(key) = font.filter(|_| bare.eq_ignore_ascii_case("font"))
            && let Some(value) = attr(attrs, key)
        {
            // From the name of the attribute to the quote after its value.
            let start = at(value) - at(attrs);
            let head = attrs[..start].trim_end_matches(['\'', '"']);
            let head = head.trim_end().trim_end_matches('=').trim_end();
            let from = at(attrs) + head.len() - key.len();
            let mut to = at(value) + value.len();
            if attrs[..start].ends_with(['\'', '"']) {
                to += 1;
            }
            cuts.push((from..to, String::new()));
        }
        if let Some(style) = attr(attrs, "style") {
            let other = |d: &&str| {
                d.split_once(':')
                    .is_none_or(|(k, _)| !k.trim().eq_ignore_ascii_case(css))
            };
            if !style.split(';').all(|d| other(&d)) {
                let kept: Vec<_> = style.split(';').filter(other).collect();
                cuts.push((at(style)..at(style) + style.len(), kept.join(";")));
            }
        }
    }
    if cuts.is_empty() {
        return None;
    }
    cuts.sort_by_key(|(range, _)| range.start);
    let mut out = String::with_capacity(html.len());
    let mut copied = 0;
    for (range, new) in cuts {
        out.push_str(&html[copied..range.start]);
        out.push_str(&new);
        copied = range.end;
    }
    out.push_str(&html[copied..]);
    Some(out)
}

/// Replace a single visible text fragment only when it maps unambiguously
/// to one text node. Never edit tag attributes (in particular link targets).
pub(crate) fn replace_text(
    raw: &str,
    old: &str,
    new: &str,
) -> Option<(std::sync::Arc<str>, Vec<Run>)> {
    let start = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let tail = old[start..]
        .chars()
        .rev()
        .zip(new[start..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let mut input = raw;
    let mut offset = 0;
    while !input.is_empty() {
        if let Some(rest) = input.strip_prefix('<') {
            let end = end_of_tag(rest)?;
            // rich() emits a newline for every break, including adjacent ones.
            if tag_parts(rest[..end].trim_end())
                .0
                .eq_ignore_ascii_case("br")
            {
                offset += 1;
            }
            input = &rest[end + 1..];
            continue;
        }
        let end = input.find('<').unwrap_or(input.len());
        let text = html_escape::decode_html_entities(&input[..end]);
        if start >= offset
            && old.len() - tail <= offset + text.len()
            && old.get(offset..offset + text.len()) == Some(text.as_ref())
        {
            let mut updated = text.into_owned();
            updated.replace_range(
                start - offset..old.len() - tail - offset,
                &new[start..new.len() - tail],
            );
            let pos = raw.len() - input.len();
            let mut html = raw.to_owned();
            html.replace_range(
                pos..pos + end,
                &html_escape::encode_text(&updated).replace('\n', "<br>"),
            );
            if html.len() > 16384 {
                return None;
            }
            let mut parsed = TextBox::default();
            rich(&mut parsed, &html);
            return (parsed.text == new).then(|| (html.into(), parsed.runs));
        }
        offset += text.len();
        input = &input[end..];
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn one_kind_of_formatting_goes_and_the_rest_stays() {
        use super::{Part::*, without};
        let src = r#"<b class="x">A</b> <font face='Arial' size="5" color=red>1 &lt; 2</font><!-- <b> --><span style="font-size:18px; color: red">ب</span>"#;
        let mut plain = src.to_owned();
        for (part, want) in [
            (
                Bold,
                r#"<span class="x">A</span> <font face='Arial' size="5" color=red>1 &lt; 2</font><!-- <b> --><span style="font-size:18px; color: red">ب</span>"#,
            ),
            (
                Size,
                r#"<span class="x">A</span> <font face='Arial'  color=red>1 &lt; 2</font><!-- <b> --><span style=" color: red">ب</span>"#,
            ),
            (
                Color,
                r#"<span class="x">A</span> <font face='Arial'  >1 &lt; 2</font><!-- <b> --><span style="">ب</span>"#,
            ),
            (
                Font,
                r#"<span class="x">A</span> <font   >1 &lt; 2</font><!-- <b> --><span style="">ب</span>"#,
            ),
        ] {
            plain = without(&plain, part).unwrap();
            assert_eq!(plain, want, "{part:?}");
            assert!(without(&plain, part).is_none());
        }
        assert!(without(src, Italic).is_none());
        for odd in [
            "<",
            "<b",
            "<font size",
            "<font size=",
            "<font size='",
            "a < b",
            "</b>",
            "<b/>",
        ] {
            let _ = [Bold, Size].map(|p| without(odd, p));
        }
    }
    #[test]
    fn recolor_inline_ink_only() {
        let src = r##"<a href="https://example.org/#000000"><font color="#000000"><span style="font-size:18px; color: black">#000000</span></font></a>"##;
        let changed = super::recolor(src, |_| [120, 120, 120, 255]).unwrap();
        assert_eq!(
            &*changed,
            r##"<a href="https://example.org/#000000"><font color="#787878"><span style="font-size:18px; color: #787878">#000000</span></font></a>"##
        );
    }
    use super::*;
    #[test]
    fn mixed() {
        let mut t = TextBox::default();
        rich(
            &mut t,
            "<b>الطلب 123</b><br><span style='color:#08c;font-size:14px'>Review</span>",
        );
        assert_eq!(t.text, "الطلب 123\nReview");
        assert!(t.runs[0].bold);
        assert_eq!(t.runs.last().unwrap().color, Some([0, 136, 204, 255]));
    }
    #[test]
    fn bounded() {
        let mut t = TextBox::default();
        for input in [
            "<b>".repeat(20000),
            "ض".repeat(20000),
            "<a href='javascript:void(0)'>X</a>".repeat(5000),
        ] {
            rich(&mut t, &input);
            assert!(
                t.text.len() <= 4096
                    && t.runs.len() <= 132
                    && t.runs.iter().all(|r| r.link.is_none())
            );
        }
    }
}
