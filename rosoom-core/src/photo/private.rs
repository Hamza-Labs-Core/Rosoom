// SPDX-License-Identifier: MPL-2.0
//! What a picture file says besides its picture: the place where it was taken,
//! names, folders, notes. A diagram is shared more widely than a photo album,
//! so only the picture, its colours and its movement stay.
use image::ImageFormat;

/// The same picture without the rest. None for a file that is not built as
/// expected.
pub(super) fn strip(bytes: &[u8], format: ImageFormat) -> Option<Vec<u8>> {
    match format {
        ImageFormat::Jpeg => jpeg(bytes),
        ImageFormat::Png => png(bytes),
        ImageFormat::Gif => gif(bytes),
        ImageFormat::WebP => webp(bytes),
        _ => None,
    }
}

fn jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut rest = bytes.strip_prefix(b"\xff\xd8")?;
    let mut out = Vec::with_capacity(bytes.len());
    out.extend_from_slice(b"\xff\xd8");
    loop {
        // Any number of 0xff may stand before a marker.
        while let [0xff, 0xff, ..] = *rest {
            rest = &rest[1..];
        }
        let [0xff, kind, ..] = *rest else { return None };
        if kind == 0xd9 {
            // What stands behind the end is not part of the picture.
            out.extend_from_slice(b"\xff\xd9");
            return Some(out);
        }
        let len = 2 + usize::from(u16::from_be_bytes([*rest.get(2)?, *rest.get(3)?]));
        let segment = rest.get(..len).filter(|s| s.len() >= 4)?;
        rest = &rest[len..];
        let body = &segment[4..];
        match kind {
            // The preview in it can show more than the picture does.
            0xe0 if body.starts_with(b"JFIF\0") && body.len() >= 14 => {
                out.extend_from_slice(b"\xff\xe0\0\x10");
                out.extend_from_slice(&body[..12]);
                out.extend_from_slice(b"\0\0");
            }
            0xe2 if body.starts_with(b"ICC_PROFILE\0") => out.extend_from_slice(segment),
            // How the colours are kept.
            0xee if body.starts_with(b"Adobe") => out.extend_from_slice(segment),
            0xe0..=0xef | 0xfe => {}
            _ => out.extend_from_slice(segment),
        }
        if kind == 0xda {
            let end = scan(rest);
            out.extend_from_slice(&rest[..end]);
            rest = &rest[end..];
            if rest.is_empty() {
                // Cut off, which most programs still show.
                return Some(out);
            }
        }
    }
}

/// The end of the packed data after a scan header: the next real marker.
fn scan(data: &[u8]) -> usize {
    data.windows(2)
        .position(|w| w[0] == 0xff && !matches!(w[1], 0 | 0xd0..=0xd7 | 0xff))
        .unwrap_or(data.len())
}

fn png(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut rest = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    let mut out = Vec::with_capacity(bytes.len());
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    loop {
        let len = u32::from_be_bytes(rest.get(..4)?.try_into().ok()?) as usize;
        let chunk = rest.get(..len.checked_add(12)?)?;
        rest = &rest[chunk.len()..];
        let kind = &chunk[4..8];
        if matches!(
            kind,
            b"IHDR"
                | b"PLTE"
                | b"IDAT"
                | b"IEND"
                | b"tRNS"
                | b"gAMA"
                | b"cHRM"
                | b"sRGB"
                | b"iCCP"
                | b"cICP"
                | b"sBIT"
                | b"bKGD"
                | b"pHYs"
                | b"acTL"
                | b"fcTL"
                | b"fdAT"
        ) {
            out.extend_from_slice(chunk);
        }
        if kind == b"IEND" {
            return Some(out);
        }
    }
}

fn gif(bytes: &[u8]) -> Option<Vec<u8>> {
    if !bytes.starts_with(b"GIF8") {
        return None;
    }
    let table = |flags: u8| {
        if flags & 0x80 == 0 {
            0
        } else {
            3 * (2usize << (flags & 7))
        }
    };
    // Blocks with their length before them, up to an empty one.
    let blocks = |mut at: usize| {
        loop {
            let len = usize::from(*bytes.get(at)?);
            at += 1 + len;
            if len == 0 {
                return Some(at);
            }
        }
    };
    let mut at = 13 + table(*bytes.get(10)?);
    let mut out = bytes.get(..at)?.to_vec();
    loop {
        let start = at;
        match *bytes.get(at)? {
            0x2c => {
                at = blocks(at + 11 + table(*bytes.get(at + 9)?))?;
                out.extend_from_slice(bytes.get(start..at)?);
            }
            0x21 => {
                let kind = *bytes.get(at + 1)?;
                at = blocks(at + 2)?;
                let block = bytes.get(start..at)?;
                let name = block.get(3..14).unwrap_or_default();
                let known = matches!(name, b"NETSCAPE2.0" | b"ANIMEXTS1.0" | b"ICCRGBG1012");
                // How it moves, letters in the picture, and its colours.
                if matches!(kind, 0xf9 | 0x01) || kind == 0xff && known {
                    out.extend_from_slice(block);
                }
            }
            0x3b => {
                out.push(0x3b);
                return Some(out);
            }
            _ => return None,
        }
    }
}

fn webp(bytes: &[u8]) -> Option<Vec<u8>> {
    if !bytes.starts_with(b"RIFF") || bytes.get(8..12)? != b"WEBP" {
        return None;
    }
    let size = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
    let mut rest = bytes.get(12..size.checked_add(8)?)?;
    let mut out = bytes[..12].to_vec();
    while !rest.is_empty() {
        let len = u32::from_le_bytes(rest.get(4..8)?.try_into().ok()?) as usize;
        // The last byte that makes the length even is often left out.
        let even = len.checked_add(8 + len % 2)?;
        let chunk = rest
            .get(..even.min(rest.len()))
            .filter(|c| c.len() >= 8 + len)?;
        rest = &rest[chunk.len()..];
        match &chunk[..4] {
            b"VP8X" => {
                let at = out.len();
                out.extend_from_slice(chunk);
                // It no longer says that there are notes.
                *out.get_mut(at + 8)? &= !0x0c;
            }
            b"VP8 " | b"VP8L" | b"ALPH" | b"ANIM" | b"ANMF" | b"ICCP" => {
                out.extend_from_slice(chunk);
                if chunk.len() % 2 == 1 {
                    out.push(0);
                }
            }
            _ => {}
        }
    }
    let size = u32::try_from(out.len() - 8).ok()?;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    Some(out)
}
