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
        "color" => run.color = crate::formats::color(v).or(run.color),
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
pub fn rich(t: &mut TextBox, raw: &str) {
    t.text.clear();
    t.runs.clear();
    let mut run = Run::default();
    let mut stack = Vec::new();
    let mut input = &raw[..raw.floor_char_boundary(16384)];
    let mut ordered = None;
    for _ in 0..512 {
        if input.is_empty() || t.text.len() == 4096 || t.runs.len() >= 128 {
            break;
        }
        let (head, tail) = input.split_once('<').unwrap_or((input, ""));
        let text = head
            .replace("&nbsp;", "\u{a0}")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&");
        push(t, &run, &text);
        let Some((tag, rest)) = tail.split_once('>') else {
            if !tail.is_empty() {
                push(t, &run, "<");
                push(t, &run, tail)
            }
            break;
        };
        input = rest;
        let (name, attrs) = tag
            .trim_end_matches('/')
            .split_once(char::is_whitespace)
            .unwrap_or((tag.trim_end_matches('/'), ""));
        let name = name.to_ascii_lowercase();
        if name == "br"
            || (matches!(name.as_str(), "div" | "/div" | "p" | "/p" | "li" | "/li")
                && !t.text.is_empty()
                && !t.text.ends_with('\n'))
        {
            push(t, &run, "\n");
        }
        if name == "ol" {
            ordered = Some(1)
        }
        if name == "/ol" {
            ordered = None
        }
        if name == "li" {
            if let Some(n) = &mut ordered {
                push(t, &run, &format!("{n}. "));
                *n += 1;
            } else {
                push(t, &run, "• ");
            }
        }
        if let Some(close) = name.strip_prefix('/') {
            if stack
                .last()
                .is_some_and(|(tag, _): &(String, Run)| tag == close)
            {
                run = stack.pop().unwrap().1;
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
            break;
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
                        apply(&mut run, prop, v)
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
#[cfg(test)]
mod tests {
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
