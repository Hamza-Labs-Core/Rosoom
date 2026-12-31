// SPDX-License-Identifier: MPL-2.0
//! The diagram that a PDF holds beside its pages, where Rosoom and draw.io put
//! it: as an attached file, or as the subject of the document. No page of the
//! PDF is read. This looks at a small number of places, follows no object but
//! the one with the subject, and unpacks no more than a file may have in all, so
//! a hostile one costs little.
use super::USUAL;
use super::drawio::metadata;
use crate::refusal::Refusal;
use anyhow::{Result, bail};
use flate2::read::ZlibDecoder;
use memchr::memmem::{find, find_iter, rfind, rfind_iter};
use std::io::Read;

/// The type of the attached file. The slash before it is written as `#2F`.
const KIND: &[u8] = b"vnd.jgraph.mxfile";
/// Places of each kind to look at.
const TRIES: usize = 8;
/// The most bytes of a dictionary before its stream.
const HEAD: usize = 2048;

pub(crate) fn is(bytes: &[u8]) -> bool {
    bytes.starts_with(b"%PDF-")
}

/// The XML of the diagram.
pub(crate) fn diagram(bytes: &[u8]) -> Result<String> {
    // What all streams together may still unpack to.
    let mut room = USUAL.file;
    let attached = find_iter(bytes, KIND)
        .take(TRIES)
        .find_map(|at| text(&stream(bytes, at, &mut room)?));
    let found = attached.or_else(|| subject(bytes, bytes)).or_else(|| {
        let packed = find_iter(bytes, b"/ObjStm").take(TRIES);
        packed
            .filter_map(|at| stream(bytes, at, &mut room))
            .find_map(|objects| subject(&objects, bytes))
    });
    match found {
        Some(xml) => Ok(xml),
        None => bail!(Refusal::NoDiagram),
    }
}

/// The stream whose dictionary has the word at `at`, if it fits in the `room`
/// that is left. Also what fails takes its part of that.
fn stream(bytes: &[u8], at: usize, room: &mut usize) -> Option<Vec<u8>> {
    let after = &bytes[at..bytes.len().min(at + HEAD)];
    let end = find(after, b"stream")?;
    // The word is in an object without a stream, and this is of a later one.
    if find(&after[..end], b"endobj").is_some() {
        return None;
    }
    let before = &bytes[at.saturating_sub(HEAD)..at];
    // Not the end of the object before this one.
    let before = &before[rfind(before, b"obj").unwrap_or(0)..];
    let data = &bytes[at + end + b"stream".len()..];
    let data = data.strip_prefix(b"\r").unwrap_or(data);
    let data = data.strip_prefix(b"\n").unwrap_or(data);
    let has = |word: &[u8]| find(before, word).is_some() || find(&after[..end], word).is_some();
    let mut out = Vec::new();
    let read = if has(b"FlateDecode") {
        let data = ZlibDecoder::new(data);
        data.take(*room as u64 + 1).read_to_end(&mut out).is_ok()
    } else if has(b"/Filter") {
        false
    } else {
        let data = &data[..find(data, b"endstream")?];
        data.take(*room as u64 + 1).read_to_end(&mut out).is_ok()
    };
    let fits = out.len() <= *room;
    *room = room.saturating_sub(out.len());
    (read && fits).then_some(out)
}

/// The diagram in the subject of the document. Some of `objects` say which
/// object of the `file` has it.
fn subject(objects: &[u8], file: &[u8]) -> Option<String> {
    const KEY: &[u8] = b"/Subject";
    find_iter(objects, KEY).take(TRIES).find_map(|at| {
        let value = objects[at + KEY.len()..].trim_ascii_start();
        text(&string(value).or_else(|| string(object(value, file)?))?)
    })
}

/// A string of any kind.
fn string(value: &[u8]) -> Option<Vec<u8>> {
    match value {
        [b'(', rest @ ..] => letters(rest),
        [b'<', rest @ ..] => hexadecimal(rest),
        _ => None,
    }
}

/// What the object has in it that a reference such as `7 0 R` means.
fn object<'a>(reference: &[u8], file: &'a [u8]) -> Option<&'a [u8]> {
    let head = &reference[..reference.len().min(32)];
    let mut words = head
        .split(|b| b.is_ascii_whitespace())
        .filter(|word| !word.is_empty());
    let mut number = || {
        let word = std::str::from_utf8(words.next()?).ok()?;
        word.parse::<u32>().ok()
    };
    let (id, version) = (number()?, number()?);
    if !words.next()?.starts_with(b"R") {
        return None;
    }
    let name = format!("{id} {version} obj");
    // The last one counts in a file that was changed. "17 0 obj" is another.
    let at = rfind_iter(file, name.as_bytes())
        .take(TRIES)
        .find(|at| *at == 0 || !file[at - 1].is_ascii_digit())?;
    Some(file[at + name.len()..].trim_ascii_start())
}

/// The XML of a diagram, which can be percent-encoded.
fn text(data: &[u8]) -> Option<String> {
    let xml = metadata(data).ok()?;
    let start = xml.trim_start();
    // A file of draw.io, and not another attachment or subject.
    (start.starts_with("<mxfile")
        || start.starts_with("<mxGraphModel")
        || start.starts_with("<?xml"))
    .then_some(xml)
}

/// A string in round brackets, after the first of them.
fn letters(raw: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut open = 0;
    let mut raw = raw.iter().copied().peekable();
    loop {
        let byte = raw.next()?;
        match byte {
            b'(' => open += 1,
            b')' if open == 0 => return unicode(out),
            b')' => open -= 1,
            b'\\' => {
                let escaped = match raw.next()? {
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    b'b' => 8,
                    b'f' => 12,
                    // The line goes on.
                    b'\n' => continue,
                    b'\r' => {
                        let _ = raw.next_if_eq(&b'\n');
                        continue;
                    }
                    digit @ b'0'..=b'7' => {
                        let mut value = u32::from(digit - b'0');
                        for _ in 0..2 {
                            let Some(next) = raw.next_if(|b| matches!(b, b'0'..=b'7')) else {
                                break;
                            };
                            value = value * 8 + u32::from(next - b'0');
                        }
                        value as u8
                    }
                    other => other,
                };
                out.push(escaped);
                continue;
            }
            _ => {}
        }
        out.push(byte);
    }
}

/// A string of hexadecimal digits, after its `<`.
fn hexadecimal(raw: &[u8]) -> Option<Vec<u8>> {
    let end = memchr::memchr(b'>', raw)?;
    let digit = |b: &u8| (*b as char).to_digit(16);
    let written = raw[..end].iter().filter(|b| !b.is_ascii_whitespace());
    let mut digits: Vec<u32> = written.map(digit).collect::<Option<_>>()?;
    if digits.len() % 2 == 1 {
        digits.push(0);
    }
    let bytes = digits.chunks(2).map(|pair| (pair[0] * 16 + pair[1]) as u8);
    unicode(bytes.collect())
}

/// The letters of a string, which are UTF-16 after this mark.
fn unicode(raw: Vec<u8>) -> Option<Vec<u8>> {
    let Some(wide) = raw.strip_prefix(&[0xFE, 0xFF]) else {
        return Some(raw);
    };
    let units = wide.chunks(2).map(|pair| match *pair {
        [high, low] => u16::from_be_bytes([high, low]),
        _ => 0xFFFD,
    });
    let text: Result<String, _> = char::decode_utf16(units).collect();
    text.ok().map(String::into_bytes)
}
