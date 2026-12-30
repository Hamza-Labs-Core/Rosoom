// SPDX-License-Identifier: MPL-2.0
//! Safe, memory-bounded, fuzz-hardened pure-Rust reader for legacy binary Visio
//! drawings (`.vsd`, Visio 2000–2010 / v6 & v11 OLE2/CFB pointer-and-chunk
//! streams, including LZSS decompression and legacy Windows-1256 Arabic text)
//! (`Closes #126`).
use super::cfb::{CFB_MAGIC, CompoundFile};
use super::*;
use crate::embedded::{Budget, Content};
use crate::formats::visio::{VisioLayer, VisioPage, VisioShape};
use crate::hatch;
use crate::label::Run;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

pub(crate) const VSD_RAW_MAGIC: &[u8; 21] = b"Visio (TM) Drawing\r\n\0";

// Stream & memory budgets
const MAX_STREAM_UNPACKED: usize = 32 * 1024 * 1024;
const MAX_TOTAL_UNPACKED: usize = 128 * 1024 * 1024;
const MAX_STREAM_DEPTH: usize = 32;
const MAX_POINTERS_PER_LIST: usize = 16_384;
const MAX_CHUNKS_TOTAL: usize = 200_000;
const MAX_SHAPES_TOTAL: usize = 20_000;
const MAX_UNSHOWN_RECORDS: usize = 512;
const DPI: f64 = 96.0;
const REACH: f64 = 100_000.0;

// VSD binary chunk / stream types (MS-VSD / libvisio VSDDocumentStructure)
const VSD_FOREIGN_DATA: u32 = 0x0c;
const VSD_OLE_LIST: u32 = 0x0d;
const VSD_TEXT: u32 = 0x0e;
const VSD_TRAILER_STREAM: u32 = 0x14;
const VSD_PAGE: u32 = 0x15;
const VSD_COLORS: u32 = 0x16;
const VSD_FONT_LIST: u32 = 0x18;
const VSD_FONT_IX: u32 = 0x19;
const VSD_STYLES: u32 = 0x1a;
const VSD_STENCILS: u32 = 0x1d;
const VSD_STENCIL_PAGE: u32 = 0x1e;
const VSD_OLE_DATA: u32 = 0x1f;
const VSD_PAGES: u32 = 0x27;
const VSD_NAME_LIST: u32 = 0x2c;
const VSD_NAME: u32 = 0x2d;
const VSD_NAME_LIST2: u32 = 0x32;
const VSD_NAME2: u32 = 0x33;
const VSD_NAMEIDX123: u32 = 0x34;
const VSD_PAGE_SHEET: u32 = 0x46;
const VSD_SHAPE_GROUP: u32 = 0x47;
const VSD_SHAPE_SHAPE: u32 = 0x48;
const VSD_STYLE_SHEET: u32 = 0x4a;
const VSD_SHAPE_GUIDE: u32 = 0x4d;
const VSD_SHAPE_FOREIGN: u32 = 0x4e;
const VSD_SCRATCH_LIST: u32 = 0x64;
const VSD_SHAPE_LIST: u32 = 0x65;
const VSD_FIELD_LIST: u32 = 0x66;
const VSD_PROP_LIST: u32 = 0x68;
const VSD_CHAR_LIST: u32 = 0x69;
const VSD_PARA_LIST: u32 = 0x6a;
const VSD_TABS_DATA_LIST: u32 = 0x6b;
const VSD_GEOM_LIST: u32 = 0x6c;
const VSD_CUST_PROPS_LIST: u32 = 0x6d;
const VSD_ACT_ID_LIST: u32 = 0x6e;
const VSD_LAYER_LIST: u32 = 0x6f;
const VSD_CTRL_LIST: u32 = 0x70;
const VSD_C_PNTS_LIST: u32 = 0x71;
const VSD_CONNECT_LIST: u32 = 0x72;
const VSD_HYPER_LNK_LIST: u32 = 0x73;
const VSD_SMART_TAG_LIST: u32 = 0x76;
const VSD_SHAPE_ID: u32 = 0x83;
const VSD_EVENT: u32 = 0x84;
const VSD_LINE: u32 = 0x85;
const VSD_FILL_AND_SHADOW: u32 = 0x86;
const VSD_TEXT_BLOCK: u32 = 0x87;
const VSD_TABS_DATA_1: u32 = 0x88;
const VSD_GEOMETRY: u32 = 0x89;
const VSD_MOVE_TO: u32 = 0x8a;
const VSD_LINE_TO: u32 = 0x8b;
const VSD_ARC_TO: u32 = 0x8c;
const VSD_INFINITE_LINE: u32 = 0x8d;
const VSD_ELLIPSE: u32 = 0x8f;
const VSD_ELLIPTICAL_ARC_TO: u32 = 0x90;
const VSD_PAGE_PROPS: u32 = 0x92;
const VSD_STYLE_PROPS: u32 = 0x93;
const VSD_CHAR_IX: u32 = 0x94;
const VSD_PARA_IX: u32 = 0x95;
const VSD_TABS_DATA_2: u32 = 0x96;
const VSD_TABS_DATA_3: u32 = 0x97;
const VSD_FOREIGN_DATA_TYPE: u32 = 0x98;
const VSD_CONNECTION_POINTS: u32 = 0x99;
const VSD_XFORM_DATA: u32 = 0x9b;
const VSD_TEXT_XFORM: u32 = 0x9c;
const VSD_XFORM_1D: u32 = 0x9d;
const VSD_SCRATCH: u32 = 0x9e;
const VSD_PROTECTION: u32 = 0xa0;
const VSD_TEXT_FIELD: u32 = 0xa1;
const VSD_CONTROL_ANOTHER_TYPE: u32 = 0xa2;
const VSD_MISC: u32 = 0xa4;
const VSD_SPLINE_START: u32 = 0xa5;
const VSD_SPLINE_KNOT: u32 = 0xa6;
const VSD_LAYER_MEMBERSHIP: u32 = 0xa7;
const VSD_LAYER: u32 = 0xa8;
const VSD_ACT_ID: u32 = 0xa9;
const VSD_CONTROL: u32 = 0xaa;
const VSD_USER_DEFINED_CELLS: u32 = 0xb4;
const VSD_TABS_DATA_4: u32 = 0xb5;
const VSD_CUSTOM_PROPS: u32 = 0xb6;
const VSD_RULER_GRID: u32 = 0xb7;
const VSD_CONNECTION_POINTS_ANOTHER_TYPE: u32 = 0xba;
const VSD_DOC_PROPS: u32 = 0xbc;
const VSD_IMAGE: u32 = 0xbd;
const VSD_GROUP: u32 = 0xbe;
const VSD_LAYOUT: u32 = 0xbf;
const VSD_PAGE_LAYOUT_IX: u32 = 0xc0;
const VSD_POLYLINE_TO: u32 = 0xc1;
const VSD_NURBS_TO: u32 = 0xc3;
const VSD_HYPERLINK: u32 = 0xc4;
const VSD_REVIEWER: u32 = 0xc5;
const VSD_ANNOTATION: u32 = 0xc6;
const VSD_SMART_TAG_DEF: u32 = 0xc7;
const VSD_PRINT_PROPS: u32 = 0xc8;
const VSD_NAMEIDX: u32 = 0xc9;
const VSD_SHAPE_DATA: u32 = 0xd1;
const VSD_FONTFACE: u32 = 0xd7;
const VSD_FONTFACES: u32 = 0xd8;

const MINUS_ONE: u32 = 0xFFFF_FFFF;

/// Verified Windows-1256 (`0x80..=0xFF`) Arabic codepage table.
const WINDOWS_1256: [char; 128] = [
    '\u{20AC}', '\u{067E}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0679}', '\u{2039}', '\u{0152}', '\u{0686}', '\u{0698}', '\u{0688}',
    '\u{06AF}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{06A9}', '\u{2122}', '\u{0691}', '\u{203A}', '\u{0153}', '\u{200C}', '\u{200D}', '\u{06BA}',
    '\u{00A0}', '\u{060C}', '\u{00A2}', '\u{00A3}', '\u{00A4}', '\u{00A5}', '\u{00A6}', '\u{00A7}',
    '\u{00A8}', '\u{00A9}', '\u{06BE}', '\u{00AB}', '\u{00AC}', '\u{00AD}', '\u{00AE}', '\u{00AF}',
    '\u{00B0}', '\u{00B1}', '\u{00B2}', '\u{00B3}', '\u{00B4}', '\u{00B5}', '\u{00B6}', '\u{00B7}',
    '\u{00B8}', '\u{00B9}', '\u{061B}', '\u{00BB}', '\u{00BC}', '\u{00BD}', '\u{00BE}', '\u{061F}',
    '\u{06C1}', '\u{0621}', '\u{0622}', '\u{0623}', '\u{0624}', '\u{0625}', '\u{0626}', '\u{0627}',
    '\u{0628}', '\u{0629}', '\u{062A}', '\u{062B}', '\u{062C}', '\u{062D}', '\u{062E}', '\u{062F}',
    '\u{0630}', '\u{0631}', '\u{0632}', '\u{0633}', '\u{0634}', '\u{0635}', '\u{0636}', '\u{00D7}',
    '\u{0637}', '\u{0638}', '\u{0639}', '\u{063A}', '\u{0640}', '\u{0641}', '\u{0642}', '\u{0643}',
    '\u{00E0}', '\u{0644}', '\u{00E2}', '\u{0645}', '\u{0646}', '\u{0647}', '\u{0648}', '\u{00E7}',
    '\u{00E8}', '\u{00E9}', '\u{00EA}', '\u{00EB}', '\u{0649}', '\u{064A}', '\u{00EE}', '\u{00EF}',
    '\u{064B}', '\u{064C}', '\u{064D}', '\u{064E}', '\u{00F4}', '\u{064F}', '\u{0650}', '\u{00F7}',
    '\u{0651}', '\u{00F9}', '\u{0652}', '\u{00FB}', '\u{00FC}', '\u{200E}', '\u{200F}', '\u{06D2}',
];

/// Verified Windows-1252 (`0x80..=0xFF`) Western codepage table.
const WINDOWS_1252: [char; 128] = [
    '\u{20AC}', '\u{FFFD}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{FFFD}', '\u{017D}', '\u{FFFD}',
    '\u{FFFD}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{FFFD}', '\u{017E}', '\u{0178}',
    '\u{00A0}', '\u{00A1}', '\u{00A2}', '\u{00A3}', '\u{00A4}', '\u{00A5}', '\u{00A6}', '\u{00A7}',
    '\u{00A8}', '\u{00A9}', '\u{00AA}', '\u{00AB}', '\u{00AC}', '\u{00AD}', '\u{00AE}', '\u{00AF}',
    '\u{00B0}', '\u{00B1}', '\u{00B2}', '\u{00B3}', '\u{00B4}', '\u{00B5}', '\u{00B6}', '\u{00B7}',
    '\u{00B8}', '\u{00B9}', '\u{00BA}', '\u{00BB}', '\u{00BC}', '\u{00BD}', '\u{00BE}', '\u{00BF}',
    '\u{00C0}', '\u{00C1}', '\u{00C2}', '\u{00C3}', '\u{00C4}', '\u{00C5}', '\u{00C6}', '\u{00C7}',
    '\u{00C8}', '\u{00C9}', '\u{00CA}', '\u{00CB}', '\u{00CC}', '\u{00CD}', '\u{00CE}', '\u{00CF}',
    '\u{00D0}', '\u{00D1}', '\u{00D2}', '\u{00D3}', '\u{00D4}', '\u{00D5}', '\u{00D6}', '\u{00D7}',
    '\u{00D8}', '\u{00D9}', '\u{00DA}', '\u{00DB}', '\u{00DC}', '\u{00DD}', '\u{00DE}', '\u{00DF}',
    '\u{00E0}', '\u{00E1}', '\u{00E2}', '\u{00E3}', '\u{00E4}', '\u{00E5}', '\u{00E6}', '\u{00E7}',
    '\u{00E8}', '\u{00E9}', '\u{00EA}', '\u{00EB}', '\u{00EC}', '\u{00ED}', '\u{00EE}', '\u{00EF}',
    '\u{00F0}', '\u{00F1}', '\u{00F2}', '\u{00F3}', '\u{00F4}', '\u{00F5}', '\u{00F6}', '\u{00F7}',
    '\u{00F8}', '\u{00F9}', '\u{00FA}', '\u{00FB}', '\u{00FC}', '\u{00FD}', '\u{00FE}', '\u{00FF}',
];

/// Default Visio 24-entry palette fallback when `VSD_COLORS` is omitted.
const DEFAULT_PALETTE: [[u8; 3]; 24] = [
    [0, 0, 0],
    [255, 255, 255],
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
    [255, 255, 0],
    [255, 0, 255],
    [0, 255, 255],
    [128, 0, 0],
    [0, 128, 0],
    [0, 0, 128],
    [128, 128, 0],
    [128, 0, 128],
    [0, 128, 128],
    [192, 192, 192],
    [128, 128, 128],
    [153, 153, 255],
    [153, 51, 102],
    [255, 255, 204],
    [204, 255, 255],
    [102, 0, 102],
    [255, 128, 128],
    [0, 102, 204],
    [204, 204, 255],
];

#[derive(Clone, Copy, Debug, Default)]
struct Pointer {
    ptr_type: u32,
    offset: u32,
    length: u32,
    format: u16,
}

#[derive(Clone, Copy, Debug, Default)]
struct ChunkHeader {
    chunk_type: u32,
    id: u32,
    list: u32,
    level: u16,
    trailer: usize,
}

#[derive(Clone, Copy)]
struct CursorSlice<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> CursorSlice<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }
    fn is_end(&self) -> bool {
        self.pos >= self.data.len()
    }
    fn seek_set(&mut self, at: usize) -> Result<()> {
        ensure!(at <= self.data.len(), "VSD stream seek out of bounds");
        self.pos = at;
        Ok(())
    }
    fn skip(&mut self, n: usize) -> Result<()> {
        let next = self
            .pos
            .checked_add(n)
            .context("VSD stream skip overflow")?;
        ensure!(next <= self.data.len(), "VSD stream skip past end");
        self.pos = next;
        Ok(())
    }
    fn read_bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).context("VSD read overflow")?;
        let slice = self.data.get(self.pos..end).context("VSD truncated read")?;
        self.pos = end;
        Ok(slice)
    }
    fn read_u8(&mut self) -> Result<u8> {
        Ok(self.read_bytes(1)?[0])
    }
    fn read_u16(&mut self) -> Result<u16> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn read_u32(&mut self) -> Result<u32> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn read_i32(&mut self) -> Result<i32> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn read_f64(&mut self) -> Result<f64> {
        let b = self.read_bytes(8)?;
        let v = f64::from_le_bytes(b.try_into()?);
        Ok(if v.is_finite() { v } else { 0.0 })
    }
    fn read_unit_f64(&mut self) -> Result<f64> {
        self.skip(1)?;
        self.read_f64()
    }
}

fn read_pointer(cur: &mut CursorSlice<'_>) -> Result<Pointer> {
    let ptr_type = cur.read_u32()?;
    cur.skip(4)?;
    let offset = cur.read_u32()?;
    let length = cur.read_u32()?;
    let format = cur.read_u16()?;
    Ok(Pointer {
        ptr_type,
        offset,
        length,
        format,
    })
}

/// Decompress a Visio LZSS 4096-byte ring-buffer stream with strict output budget.
fn unpack_stream(doc_stream: &[u8], ptr: Pointer, unpacked_budget: &mut usize) -> Result<Vec<u8>> {
    let start = ptr.offset as usize;
    let end = start
        .checked_add(ptr.length as usize)
        .context("VSD stream range overflow")?;
    let src = doc_stream
        .get(start..end)
        .context("VSD stream pointer out of bounds")?;

    let compressed = (ptr.format & 2) != 0;
    if !compressed {
        ensure!(src.len() <= MAX_STREAM_UNPACKED, "VSD stream too large");
        *unpacked_budget = unpacked_budget
            .checked_sub(src.len())
            .context("VSD total unpacked budget exceeded")?;
        return Ok(src.to_vec());
    }
    if src.len() < 2 {
        return Ok(Vec::new());
    }

    let mut ring = [0_u8; 4096];
    let mut pos = 0_usize;
    let mut in_pos = 0_usize;
    let mut out = Vec::with_capacity(src.len().saturating_mul(2).min(65_536));

    while in_pos < src.len() {
        let flag = src[in_pos];
        in_pos += 1;
        if in_pos >= src.len() {
            break;
        }
        for bit in 0..8 {
            if in_pos >= src.len() {
                break;
            }
            if (flag & (1_u8 << bit)) != 0 {
                let b = src[in_pos];
                in_pos += 1;
                ensure!(out.len() < MAX_STREAM_UNPACKED, "VSD LZSS bomb");
                *unpacked_budget = unpacked_budget
                    .checked_sub(1)
                    .context("VSD total unpacked budget exceeded")?;
                ring[pos & 4095] = b;
                out.push(b);
                pos += 1;
            } else {
                if in_pos + 2 > src.len() {
                    in_pos = src.len();
                    break;
                }
                let addr1 = src[in_pos] as usize;
                let addr2 = src[in_pos + 1] as usize;
                in_pos += 2;
                let len = (addr2 & 0x0F) + 3;
                ensure!(
                    out.len()
                        .checked_add(len)
                        .is_some_and(|n| n <= MAX_STREAM_UNPACKED),
                    "VSD LZSS bomb"
                );
                *unpacked_budget = unpacked_budget
                    .checked_sub(len)
                    .context("VSD total unpacked budget exceeded")?;
                let raw_ptr = ((addr2 & 0xF0) << 4) | addr1;
                let back_ptr = if raw_ptr > 4078 {
                    raw_ptr - 4078
                } else {
                    raw_ptr + 18
                };
                for j in 0..len {
                    let b = ring[(back_ptr + j) & 4095];
                    ring[(pos + j) & 4095] = b;
                    out.push(b);
                }
                pos += len;
            }
        }
    }
    Ok(out)
}

#[derive(Clone, Debug, Default)]
struct FontEntry {
    name: String,
    codepage: u8,
}

#[derive(Clone, Copy, Debug, Default)]
struct XForm {
    pin_x: Option<f64>,
    pin_y: Option<f64>,
    width: Option<f64>,
    height: Option<f64>,
    loc_pin_x: Option<f64>,
    loc_pin_y: Option<f64>,
    angle: Option<f64>,
    flip_x: Option<bool>,
    flip_y: Option<bool>,
}

impl XForm {
    fn merged_over(&self, base: &Self) -> Self {
        Self {
            pin_x: self.pin_x.or(base.pin_x),
            pin_y: self.pin_y.or(base.pin_y),
            width: self.width.or(base.width),
            height: self.height.or(base.height),
            loc_pin_x: self.loc_pin_x.or(base.loc_pin_x),
            loc_pin_y: self.loc_pin_y.or(base.loc_pin_y),
            angle: self.angle.or(base.angle),
            flip_x: self.flip_x.or(base.flip_x),
            flip_y: self.flip_y.or(base.flip_y),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct XForm1D {
    begin_x: Option<f64>,
    begin_y: Option<f64>,
    end_x: Option<f64>,
    end_y: Option<f64>,
    begin_id: Option<u32>,
    end_id: Option<u32>,
}

impl XForm1D {
    fn merged_over(&self, base: &Self) -> Self {
        Self {
            begin_x: self.begin_x.or(base.begin_x),
            begin_y: self.begin_y.or(base.begin_y),
            end_x: self.end_x.or(base.end_x),
            end_y: self.end_y.or(base.end_y),
            begin_id: self.begin_id.or(base.begin_id),
            end_id: self.end_id.or(base.end_id),
        }
    }
    fn has_coords(&self) -> bool {
        self.begin_x.is_some() || self.end_x.is_some()
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct LineProps {
    width_in: Option<f64>,
    color: Option<Color>,
    pattern: Option<u8>,
    rounding_in: Option<f64>,
    start_marker: Option<u8>,
    end_marker: Option<u8>,
    cap: Option<u8>,
}

impl LineProps {
    fn merged_over(&self, base: &Self) -> Self {
        Self {
            width_in: self.width_in.or(base.width_in),
            color: self.color.or(base.color),
            pattern: self.pattern.or(base.pattern),
            rounding_in: self.rounding_in.or(base.rounding_in),
            start_marker: self.start_marker.or(base.start_marker),
            end_marker: self.end_marker.or(base.end_marker),
            cap: self.cap.or(base.cap),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct FillProps {
    fg: Option<Color>,
    bg: Option<Color>,
    pattern: Option<u8>,
}

impl FillProps {
    fn merged_over(&self, base: &Self) -> Self {
        Self {
            fg: self.fg.or(base.fg),
            bg: self.bg.or(base.bg),
            pattern: self.pattern.or(base.pattern),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct TextBlockProps {
    margins_in: Option<[f64; 4]>, // left, right, top, bottom
    v_align: Option<u8>,
    bg_filled: Option<bool>,
    rtl: Option<bool>,
}

impl TextBlockProps {
    fn merged_over(&self, base: &Self) -> Self {
        Self {
            margins_in: self.margins_in.or(base.margins_in),
            v_align: self.v_align.or(base.v_align),
            bg_filled: self.bg_filled.or(base.bg_filled),
            rtl: self.rtl.or(base.rtl),
        }
    }
}

#[derive(Clone, Debug, Default)]
struct CharProps {
    char_count: u32,
    font_id: Option<u16>,
    color: Option<Color>,
    size_in: Option<f64>,
    bold: bool,
    italic: bool,
    underline: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct ParaProps {
    char_count: u32,
    align: Option<u8>,
    rtl: Option<bool>,
}

#[derive(Clone, Debug)]
enum GeomRow {
    MoveTo(f64, f64),
    LineTo(f64, f64),
    ArcTo(f64, f64, f64),
    InfiniteLine(f64, f64, f64, f64),
    Ellipse(f64, f64, f64, f64, f64, f64),
    EllipticalArcTo(f64, f64, f64, f64, f64, f64),
    PolylineTo {
        x: f64,
        y: f64,
        x_type: u8,
        y_type: u8,
        pts: Vec<(f64, f64)>,
        data_id: Option<u32>,
    },
    SplineStart(f64, f64),
    SplineKnot(f64, f64),
}

#[derive(Clone, Debug, Default)]
struct GeomSection {
    no_fill: bool,
    no_line: bool,
    no_show: bool,
    order: Vec<u32>,
    rows: BTreeMap<u32, GeomRow>,
}

#[derive(Clone, Debug, Default)]
struct PolyData {
    x_type: u8,
    y_type: u8,
    pts: Vec<(f64, f64)>,
}

#[derive(Clone, Debug, Default)]
struct ForeignBlob {
    foreign_type: u16,
    foreign_format: u32,
    off_x: f64,
    off_y: f64,
    width: f64,
    height: f64,
    data: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
struct VsdStyleSheet {
    line_parent: Option<u32>,
    fill_parent: Option<u32>,
    text_parent: Option<u32>,
    line: LineProps,
    fill: FillProps,
    text_block: TextBlockProps,
    char_style: Option<CharProps>,
    para_style: Option<ParaProps>,
}

#[derive(Clone, Debug, Default)]
struct VsdRawShape {
    id: u32,
    is_group: bool,
    is_guide: bool,
    parent: Option<u32>,
    master_page: Option<u32>,
    master_shape: Option<u32>,
    line_style_id: Option<u32>,
    fill_style_id: Option<u32>,
    text_style_id: Option<u32>,
    name: String,
    child_ids: Vec<u32>,
    child_id_map: BTreeMap<u32, u32>,
    child_order: Vec<u32>,
    xform: XForm,
    xform_1d: Option<XForm1D>,
    txt_xform: Option<XForm>,
    line: LineProps,
    fill: FillProps,
    text_block: TextBlockProps,
    hide_text: Option<bool>,
    layer_member: Option<String>,
    raw_text: Option<(Vec<u8>, bool)>, // (bytes, is_utf16)
    char_order: Vec<u32>,
    chars: BTreeMap<u32, CharProps>,
    para_order: Vec<u32>,
    paras: BTreeMap<u32, ParaProps>,
    geometries: Vec<GeomSection>,
    poly_data: HashMap<u32, PolyData>,
    foreign: Option<ForeignBlob>,
    names: HashMap<u32, (Vec<u8>, bool)>,
    fields: BTreeMap<u32, Option<u32>>,
    unknown_chunks: Vec<u32>,
}

#[derive(Clone, Debug)]
struct VsdRawPage {
    id: u32,
    name: String,
    is_background: bool,
    back_page_id: Option<u32>,
    width_in: f64,
    height_in: f64,
    scale: f64,
    layers: Vec<VisioLayer>,
    top_order: Vec<u32>,
    top_id_map: BTreeMap<u32, u32>,
    shapes: Vec<VsdRawShape>,
    unknown_chunks: Vec<u32>,
}

impl Default for VsdRawPage {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::from("Page"),
            is_background: false,
            back_page_id: None,
            width_in: 8.5,
            height_in: 11.0,
            scale: 1.0,
            layers: Vec::new(),
            top_order: Vec::new(),
            top_id_map: BTreeMap::new(),
            shapes: Vec::new(),
            unknown_chunks: Vec::new(),
        }
    }
}

#[derive(Default)]
struct VsdModel {
    version: u8,
    palette: Vec<Color>,
    fonts: HashMap<u32, FontEntry>,
    global_names: HashMap<u32, (Vec<u8>, bool)>,
    names_by_level: HashMap<u32, HashMap<u32, (Vec<u8>, bool)>>,
    styles: HashMap<u32, VsdStyleSheet>,
    stencils: HashMap<u32, HashMap<u32, VsdRawShape>>,
    pages: Vec<VsdRawPage>,
    global_unknown_chunks: Vec<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ParseContext {
    Global,
    Styles,
    Stencil,
    Page,
}

struct VsdReader<'a> {
    doc_stream: &'a [u8],
    unpacked_budget: usize,
    total_chunks: usize,
    total_shapes: usize,
    model: VsdModel,
    ctx: ParseContext,
    current_style_id: Option<u32>,
    current_stencil_id: Option<u32>,
    current_stencil_shapes: HashMap<u32, VsdRawShape>,
    current_page: Option<VsdRawPage>,
    current_shape: Option<VsdRawShape>,
    in_page_sheet: bool,
}

pub(super) fn load(d: &mut Document, bytes: &[u8]) -> Result<()> {
    let mut has_macros = false;
    let owned_stream;
    let doc_stream: &[u8] = if bytes.starts_with(CFB_MAGIC) {
        let cfb = CompoundFile::open(bytes)?;
        has_macros = cfb.contains_vba();
        owned_stream = cfb.read_stream("VisioDocument")?;
        &owned_stream
    } else if bytes.starts_with(VSD_RAW_MAGIC) {
        bytes
    } else {
        bail!("not a binary Visio document");
    };

    ensure!(
        doc_stream.len() >= 0x36 && doc_stream.starts_with(VSD_RAW_MAGIC),
        "invalid VisioDocument stream header"
    );
    let version = doc_stream[0x1A];
    ensure!(
        matches!(version, 6 | 11),
        "unsupported binary Visio version {version}"
    );

    let mut hdr_cur = CursorSlice::new(&doc_stream[0x24..0x36]);
    let trailer_ptr = read_pointer(&mut hdr_cur)?;
    ensure!(
        trailer_ptr.ptr_type == VSD_TRAILER_STREAM,
        "invalid VSD trailer stream pointer"
    );

    let mut reader = VsdReader {
        doc_stream,
        unpacked_budget: MAX_TOTAL_UNPACKED,
        total_chunks: 0,
        total_shapes: 0,
        model: VsdModel {
            version,
            ..Default::default()
        },
        ctx: ParseContext::Global,
        current_style_id: None,
        current_stencil_id: None,
        current_stencil_shapes: HashMap::new(),
        current_page: None,
        current_shape: None,
        in_page_sheet: false,
    };

    let trailer_bytes = unpack_stream(doc_stream, trailer_ptr, &mut reader.unpacked_budget)?;
    let trailer_shift = if (trailer_ptr.format & 2) != 0 { 4 } else { 0 };
    let mut visited_offsets = HashSet::from([trailer_ptr.offset]);
    reader.handle_streams(&trailer_bytes, trailer_shift, 0, &mut visited_offsets)?;
    reader.flush_shape();
    if let Some(p) = reader.current_page.take() {
        reader.model.pages.push(p);
    }

    lower_vsd_model(d, &reader.model, has_macros)
}

impl<'a> VsdReader<'a> {
    fn is_v11(&self) -> bool {
        self.model.version == 11
    }

    fn default_codepage(&self) -> u8 {
        if self.model.fonts.values().any(|f| f.codepage == 0xB2) {
            0xB2
        } else {
            0
        }
    }

    fn decode_raw_string(&self, raw: &[u8], is_utf16: bool, codepage: u8) -> String {
        if is_utf16 {
            let mut units = Vec::with_capacity(raw.len() / 2);
            for pair in raw.as_chunks::<2>().0 {
                let u = u16::from_le_bytes(*pair);
                if u == 0 {
                    break;
                }
                units.push(u);
            }
            return String::from_utf16_lossy(&units);
        }
        let table = if codepage == 0xB2 {
            &WINDOWS_1256
        } else {
            &WINDOWS_1252
        };
        let mut out = String::with_capacity(raw.len());
        for &b in raw {
            if b == 0 {
                break;
            }
            if b < 0x80 {
                out.push(b as char);
            } else {
                out.push(table[(b - 0x80) as usize]);
            }
        }
        out
    }

    fn color_from_index(&self, idx: usize) -> Color {
        if let Some(&c) = self.model.palette.get(idx) {
            return c;
        }
        if let Some(&[r, g, b]) = DEFAULT_PALETTE.get(idx) {
            return [r, g, b, 255];
        }
        INK
    }

    fn resolve_rgba(&self, idx: u8, [r, g, b, trans]: [u8; 4], use_index_when_zero: bool) -> Color {
        if use_index_when_zero && r == 0 && g == 0 && b == 0 && trans == 0 && idx > 0 {
            return self.color_from_index(idx as usize);
        }
        [r, g, b, 255_u8.saturating_sub(trans)]
    }

    fn flush_shape(&mut self) {
        let Some(mut shape) = self.current_shape.take() else {
            return;
        };
        if !shape.child_id_map.is_empty() && shape.child_ids.is_empty() {
            if !shape.child_order.is_empty() {
                for cid in &shape.child_order {
                    if let Some(&sid) = shape.child_id_map.get(cid) {
                        shape.child_ids.push(sid);
                    }
                }
            }
            for &sid in shape.child_id_map.values() {
                if !shape.child_ids.contains(&sid) {
                    shape.child_ids.push(sid);
                }
            }
        }
        match self.ctx {
            ParseContext::Stencil => {
                self.current_stencil_shapes.insert(shape.id, shape);
            }
            ParseContext::Page => {
                if let Some(page) = &mut self.current_page {
                    page.shapes.push(shape);
                }
            }
            _ => {}
        }
    }

    fn handle_streams(
        &mut self,
        stream: &[u8],
        shift: usize,
        level: usize,
        visited: &mut HashSet<u32>,
    ) -> Result<()> {
        ensure!(level <= MAX_STREAM_DEPTH, "VSD stream nesting too deep");
        if stream.len() < shift + 4 {
            return Ok(());
        }
        let mut cur = CursorSlice::new(stream);
        cur.seek_set(shift)?;
        let sub_offset = cur.read_u32()? as usize;
        let Some(table_pos) = (sub_offset + shift).checked_sub(4) else {
            bail!("invalid VSD pointer table offset");
        };
        ensure!(
            table_pos + 12 <= stream.len(),
            "VSD pointer table out of bounds"
        );
        cur.seek_set(table_pos)?;
        let list_size = cur.read_u32()? as usize;
        let pointer_count_i32 = cur.read_i32()?;
        ensure!(
            (0..=MAX_POINTERS_PER_LIST as i32).contains(&pointer_count_i32),
            "invalid VSD pointer count"
        );
        let pointer_count = pointer_count_i32 as usize;
        cur.skip(4)?;
        ensure!(
            pointer_count * 18 <= cur.remaining(),
            "VSD pointer table truncated"
        );

        let mut font_faces = BTreeMap::new();
        let mut name_lists = BTreeMap::new();
        let mut name_idxs = BTreeMap::new();
        let mut ptr_list = BTreeMap::new();

        for idx in 0..pointer_count {
            let ptr = read_pointer(&mut cur)?;
            let idx_u32 = idx as u32;
            if ptr.ptr_type == 0 {
                continue;
            }
            match ptr.ptr_type {
                VSD_FONTFACES | VSD_FONT_LIST => {
                    font_faces.insert(idx_u32, ptr);
                }
                VSD_NAME_LIST2 => {
                    name_lists.insert(idx_u32, ptr);
                }
                VSD_NAMEIDX | VSD_NAMEIDX123 => {
                    name_idxs.insert(idx_u32, ptr);
                }
                _ => {
                    ptr_list.insert(idx_u32, ptr);
                }
            }
        }

        let mut pointer_order = Vec::new();
        if list_size > 1 {
            ensure!(
                list_size <= MAX_POINTERS_PER_LIST && list_size * 4 <= cur.remaining(),
                "VSD pointer order list out of bounds"
            );
            for _ in 0..list_size {
                pointer_order.push(cur.read_u32()?);
            }
        }

        for (idx, ptr) in name_lists {
            self.handle_stream(ptr, idx, level + 1, visited)?;
        }
        for (idx, ptr) in name_idxs {
            self.handle_stream(ptr, idx, level + 1, visited)?;
        }
        for (idx, ptr) in font_faces {
            self.handle_stream(ptr, idx, level + 1, visited)?;
        }
        for ordered_idx in pointer_order {
            if let Some(ptr) = ptr_list.remove(&ordered_idx) {
                self.handle_stream(ptr, ordered_idx, level + 1, visited)?;
            }
        }
        for (idx, ptr) in ptr_list {
            self.handle_stream(ptr, idx, level + 1, visited)?;
        }
        Ok(())
    }

    fn handle_stream(
        &mut self,
        ptr: Pointer,
        idx: u32,
        level: usize,
        visited: &mut HashSet<u32>,
    ) -> Result<()> {
        ensure!(level <= MAX_STREAM_DEPTH, "VSD stream nesting too deep");
        if ptr.length > 0 && visited.contains(&ptr.offset) {
            return Ok(());
        }
        let sub_bytes = unpack_stream(self.doc_stream, ptr, &mut self.unpacked_budget)?;
        if !sub_bytes.is_empty() {
            visited.insert(ptr.offset);
        }
        let compressed = (ptr.format & 2) != 0;
        let shift = if compressed { 4 } else { 0 };

        let prev_ctx = self.ctx;
        let prev_page_sheet = self.in_page_sheet;
        match ptr.ptr_type {
            VSD_STYLES => {
                self.flush_shape();
                self.ctx = ParseContext::Styles;
            }
            VSD_STENCILS => {
                self.flush_shape();
                self.ctx = ParseContext::Stencil;
            }
            VSD_STENCIL_PAGE => {
                self.flush_shape();
                self.current_stencil_id = Some(idx);
                self.current_stencil_shapes.clear();
            }
            VSD_PAGES => {
                self.flush_shape();
                self.ctx = ParseContext::Page;
            }
            VSD_PAGE => {
                self.flush_shape();
                if let Some(prev_page) = self.current_page.take() {
                    self.model.pages.push(prev_page);
                }
                let cp = self.default_codepage();
                let name = [level + 1, level + 2, level]
                    .into_iter()
                    .find_map(|lv| {
                        self.model
                            .names_by_level
                            .get(&(lv as u32))
                            .and_then(|m| m.get(&idx))
                    })
                    .map(|(b, utf16)| self.decode_raw_string(b, *utf16, cp))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("Page-{}", idx + 1));
                self.current_page = Some(VsdRawPage {
                    id: idx,
                    name,
                    is_background: (ptr.format & 1) == 0,
                    ..Default::default()
                });
                self.ctx = ParseContext::Page;
            }
            VSD_PAGE_SHEET => {
                self.flush_shape();
                self.in_page_sheet = true;
            }
            VSD_SHAPE_GROUP | VSD_SHAPE_SHAPE | VSD_SHAPE_GUIDE | VSD_SHAPE_FOREIGN => {
                self.flush_shape();
                self.in_page_sheet = false;
                self.begin_shape(idx, ptr.ptr_type);
            }
            VSD_OLE_LIST => {
                if let Some(sh) = &mut self.current_shape {
                    let fb = sh.foreign.get_or_insert_with(ForeignBlob::default);
                    fb.foreign_type = 2; // OLE Object
                }
            }
            _ => {}
        }

        let hi = ptr.format >> 4;
        if matches!(hi, 0x0 | 0x4 | 0x5) {
            if sub_bytes.len() >= shift {
                let hdr = ChunkHeader {
                    chunk_type: ptr.ptr_type,
                    id: idx,
                    list: 0,
                    level: (level + 1) as u16,
                    trailer: 0,
                };
                let mut cur = CursorSlice::new(&sub_bytes[shift..]);
                let _ = self.handle_chunk(hdr, &mut cur);
            }
            if (hi == 0x5 && ptr.ptr_type != VSD_COLORS)
                || (hi == 0x0
                    && ((VSD_SCRATCH_LIST..=VSD_SMART_TAG_LIST).contains(&ptr.ptr_type)
                        || ptr.ptr_type == VSD_OLE_LIST))
            {
                self.handle_streams(&sub_bytes, shift, level + 1, visited)?;
            }
        } else if matches!(hi, 0x8 | 0xC | 0xD) {
            self.handle_chunks(&sub_bytes, (level + 1) as u16)?;
        }

        if ptr.length > 0 {
            visited.remove(&ptr.offset);
        }

        match ptr.ptr_type {
            VSD_STYLES => {
                self.current_style_id = None;
                self.ctx = prev_ctx;
            }
            VSD_STENCIL_PAGE => {
                self.flush_shape();
                if let Some(sid) = self.current_stencil_id.take() {
                    let shapes = std::mem::take(&mut self.current_stencil_shapes);
                    self.model.stencils.insert(sid, shapes);
                }
            }
            VSD_STENCILS => {
                self.flush_shape();
                self.ctx = prev_ctx;
            }
            VSD_PAGE => {
                self.flush_shape();
                if let Some(page) = self.current_page.take() {
                    self.model.pages.push(page);
                }
            }
            VSD_PAGES => {
                self.flush_shape();
                self.ctx = prev_ctx;
            }
            VSD_PAGE_SHEET => {
                self.in_page_sheet = prev_page_sheet;
            }
            VSD_SHAPE_GROUP | VSD_SHAPE_SHAPE | VSD_SHAPE_GUIDE | VSD_SHAPE_FOREIGN => {
                self.flush_shape();
            }
            _ => {}
        }
        Ok(())
    }

    fn begin_shape(&mut self, shape_id: u32, chunk_type: u32) {
        if self.total_shapes >= MAX_SHAPES_TOTAL {
            return;
        }
        self.total_shapes += 1;
        let cp = self.default_codepage();
        let name = self
            .model
            .global_names
            .get(&shape_id)
            .map(|(b, utf16)| self.decode_raw_string(b, *utf16, cp))
            .unwrap_or_default();
        self.current_shape = Some(VsdRawShape {
            id: shape_id,
            is_group: chunk_type == VSD_SHAPE_GROUP,
            is_guide: chunk_type == VSD_SHAPE_GUIDE,
            name,
            ..Default::default()
        });
    }

    fn handle_chunks(&mut self, stream: &[u8], base_level: u16) -> Result<()> {
        let mut cur = CursorSlice::new(stream);
        while !cur.is_end() {
            while !cur.is_end() {
                if stream[cur.pos] != 0 {
                    break;
                }
                cur.pos += 1;
            }
            if cur.remaining() < 19 {
                break;
            }
            self.total_chunks += 1;
            ensure!(
                self.total_chunks <= MAX_CHUNKS_TOTAL,
                "VSD chunk count limit exceeded"
            );

            let chunk_type = cur.read_u32()?;
            let id = cur.read_u32()?;
            let list = cur.read_u32()?;
            let data_len = cur.read_u32()?;
            let raw_level = cur.read_u16()?;
            let unknown = cur.read_u8()?;

            let trailer = self.compute_trailer(chunk_type, list, raw_level, unknown);
            let hdr = ChunkHeader {
                chunk_type,
                id,
                list,
                level: raw_level.saturating_add(base_level),
                trailer,
            };

            let body_start = cur.pos;
            let body_end = body_start
                .saturating_add(data_len as usize)
                .min(stream.len());
            let mut body_cur = CursorSlice::new(&stream[body_start..body_end]);
            let _ = self.handle_chunk(hdr, &mut body_cur);

            let next_pos = body_start
                .saturating_add(data_len as usize)
                .saturating_add(hdr.trailer)
                .min(stream.len());
            cur.pos = next_pos;
        }
        Ok(())
    }

    fn compute_trailer(&self, chunk_type: u32, list: u32, level: u16, unknown: u8) -> usize {
        if !self.is_v11() {
            if matches!(chunk_type, VSD_OLE_DATA | VSD_NAMEIDX) {
                return 0;
            }
            if list != 0
                || (VSD_SCRATCH_LIST..=VSD_HYPER_LNK_LIST).contains(&chunk_type)
                || matches!(
                    chunk_type,
                    VSD_SMART_TAG_LIST | VSD_NAME_LIST | VSD_OLE_LIST
                )
            {
                return 8;
            }
            return 0;
        }

        let mut trailer = if list != 0
            || matches!(
                chunk_type,
                0x71 | 0x70 | 0x6b | 0x6a | 0x69 | 0x66 | 0x65 | 0x2c
            ) {
            8_usize
        } else {
            0_usize
        };
        if list != 0
            || (level == 2 && unknown == 0x55)
            || (level == 2 && unknown == 0x54 && chunk_type == VSD_CONTROL)
            || (level == 3 && unknown != 0x50 && unknown != 0x54)
        {
            trailer += 4;
        }
        if matches!(
            chunk_type,
            0x64 | 0x65
                | 0x66
                | 0x69
                | 0x6a
                | 0x6b
                | 0x6f
                | 0x71
                | 0x92
                | 0xa9
                | 0xb4
                | 0xb6
                | 0xb9
                | 0xc7
        ) && trailer != 12
            && trailer != 4
        {
            trailer += 4;
        }
        if matches!(
            chunk_type,
            VSD_OLE_DATA | VSD_NAMEIDX | VSD_NAME | VSD_SHAPE_DATA
        ) {
            trailer = 0;
        }
        trailer
    }

    fn read_list_order(hdr: ChunkHeader, cur: &mut CursorSlice<'_>) -> Vec<u32> {
        if hdr.trailer == 0 && hdr.list == 0 {
            return Vec::new();
        }
        let (Ok(sub_hdr_len), Ok(children_bytes)) = (cur.read_u32(), cur.read_u32()) else {
            return Vec::new();
        };
        if cur.skip(sub_hdr_len as usize).is_err() {
            return Vec::new();
        }
        let count = ((children_bytes as usize).min(cur.remaining())) / 4;
        let mut out = Vec::with_capacity(count.min(4096));
        for _ in 0..count.min(4096) {
            if let Ok(v) = cur.read_u32() {
                out.push(v);
            }
        }
        out
    }

    fn handle_chunk(&mut self, hdr: ChunkHeader, cur: &mut CursorSlice<'_>) -> Result<()> {
        match hdr.chunk_type {
            VSD_COLORS => {
                cur.skip(2)?;
                let count = cur.read_u8()? as usize;
                cur.skip(1)?;
                self.model.palette.clear();
                for _ in 0..count {
                    if cur.remaining() < 4 {
                        break;
                    }
                    let b = cur.read_bytes(4)?;
                    self.model.palette.push([b[0], b[1], b[2], 255]);
                }
            }
            VSD_FONTFACE => {
                cur.skip(4)?;
                let mut raw = Vec::new();
                for _ in 0..32 {
                    if cur.remaining() < 2 {
                        break;
                    }
                    let b = cur.read_bytes(2)?;
                    if b[0] == 0 && b[1] == 0 {
                        break;
                    }
                    raw.extend_from_slice(b);
                }
                let name = self.decode_raw_string(&raw, true, 0);
                self.model
                    .fonts
                    .insert(hdr.id, FontEntry { name, codepage: 0 });
            }
            VSD_FONT_IX => {
                cur.skip(2)?;
                let mut cp = (cur.read_u32()? & 0xFF) as u8;
                let mut raw = Vec::new();
                while !cur.is_end() {
                    let b = cur.read_u8()?;
                    if b == 0 {
                        break;
                    }
                    raw.push(b);
                }
                let mut name = self.decode_raw_string(&raw, false, 0);
                if cp == 0 && name.ends_with(" Arabic") {
                    cp = 0xB2;
                    name.truncate(name.len() - " Arabic".len());
                }
                self.model
                    .fonts
                    .insert(hdr.id, FontEntry { name, codepage: cp });
            }
            VSD_NAME_LIST2 => {
                self.model.global_names.clear();
            }
            VSD_NAME2 => {
                cur.skip(4)?;
                let is_utf16 = self.is_v11();
                let mut raw = Vec::new();
                if is_utf16 {
                    while cur.remaining() >= 2 {
                        let b = cur.read_bytes(2)?;
                        if b[0] == 0 && b[1] == 0 {
                            break;
                        }
                        raw.extend_from_slice(b);
                    }
                } else {
                    while !cur.is_end() {
                        let b = cur.read_u8()?;
                        if b == 0 {
                            break;
                        }
                        raw.push(b);
                    }
                }
                self.model.global_names.insert(hdr.id, (raw, is_utf16));
            }
            VSD_NAMEIDX => {
                let mut map = HashMap::new();
                let count = (cur.read_u32()? as usize).min(cur.remaining() / 13);
                for _ in 0..count {
                    let name_id = cur.read_u32()?;
                    let _ = cur.read_u32()?;
                    let elem_id = cur.read_u32()?;
                    cur.skip(1)?;
                    if let Some(val) = self.model.global_names.get(&name_id) {
                        map.insert(elem_id, val.clone());
                    }
                }
                self.model.names_by_level.insert(hdr.level as u32, map);
            }
            VSD_NAMEIDX123 => {
                let mut map = HashMap::new();
                while cur.remaining() >= 8 {
                    let name_id = cur.read_u32()?;
                    let elem_id = cur.read_u32()?;
                    if let Some(val) = self.model.global_names.get(&name_id) {
                        map.insert(elem_id, val.clone());
                    }
                }
                self.model.names_by_level.insert(hdr.level as u32, map);
            }
            VSD_NAME_LIST => {
                if let Some(sh) = &mut self.current_shape {
                    sh.names.clear();
                }
            }
            VSD_NAME => {
                let raw = cur.read_bytes(cur.remaining())?.to_vec();
                let is_utf16 = self.is_v11();
                if let Some(sh) = &mut self.current_shape {
                    sh.names.insert(hdr.id, (raw, is_utf16));
                } else if self.in_page_sheet {
                    let cp = self.default_codepage();
                    let decoded = self.decode_raw_string(&raw, is_utf16, cp);
                    if !decoded.trim().is_empty()
                        && let Some(page) = &mut self.current_page
                        && let Some(layer) = page.layers.last_mut()
                    {
                        layer.name = decoded;
                    }
                }
            }
            VSD_STYLE_SHEET => {
                self.current_style_id = Some(hdr.id);
                let mut st = VsdStyleSheet::default();
                if cur.remaining() >= 0x22 + 20 {
                    cur.skip(0x22)?;
                    let lp = cur.read_u32()?;
                    cur.skip(4)?;
                    let fp = cur.read_u32()?;
                    cur.skip(4)?;
                    let tp = cur.read_u32()?;
                    st.line_parent = (lp != MINUS_ONE).then_some(lp);
                    st.fill_parent = (fp != MINUS_ONE).then_some(fp);
                    st.text_parent = (tp != MINUS_ONE).then_some(tp);
                }
                self.model.styles.insert(hdr.id, st);
            }
            VSD_PAGE => {
                if self.ctx == ParseContext::Page
                    && cur.remaining() >= 12
                    && let Some(page) = &mut self.current_page
                {
                    cur.skip(8)?;
                    let bg_id = cur.read_u32()?;
                    page.back_page_id = (bg_id != MINUS_ONE).then_some(bg_id);
                }
            }
            VSD_PAGE_SHEET => {
                self.flush_shape();
                self.in_page_sheet = true;
            }
            VSD_PAGE_PROPS => {
                let w = cur.read_unit_f64()?.max(0.0);
                let h = cur.read_unit_f64()?.max(0.0);
                let _sh_x = cur.read_unit_f64()?;
                let _sh_y = cur.read_unit_f64()?;
                let page_scale = cur.read_unit_f64()?;
                let _unit = cur.read_u8()?;
                let drawing_scale = cur.read_f64()?;
                let scale = if drawing_scale.abs() > 1e-9 && page_scale.abs() > 1e-9 {
                    (page_scale / drawing_scale).abs()
                } else {
                    1.0
                };
                if let Some(page) = &mut self.current_page {
                    if w > 0.0 && h > 0.0 {
                        page.width_in = w;
                        page.height_in = h;
                    }
                    page.scale = scale;
                }
            }
            VSD_LAYER_LIST => {
                let _ = Self::read_list_order(hdr, cur);
            }
            VSD_LAYER => {
                cur.skip(8)?;
                let color_id = cur.read_u8()?;
                cur.skip(4)?;
                let _ = color_id;
                cur.skip(1)?;
                let visible = cur.read_u8()? != 0;
                let printable = cur.read_u8()? != 0;
                let locked = if cur.remaining() >= 2 {
                    let _active = cur.read_u8()?;
                    cur.read_u8()? != 0
                } else {
                    false
                };
                if let Some(page) = &mut self.current_page
                    && page.layers.len() < 1024
                {
                    page.layers.push(VisioLayer {
                        index: Some(hdr.id),
                        name: format!("Layer {}", hdr.id),
                        visible,
                        locked,
                        print: printable,
                    });
                }
            }
            VSD_SHAPE_GROUP | VSD_SHAPE_SHAPE | VSD_SHAPE_GUIDE | VSD_SHAPE_FOREIGN => {
                self.in_page_sheet = false;
                let untouched = self.current_shape.as_ref().is_some_and(|s| {
                    s.xform.width.is_none()
                        && s.xform.pin_x.is_none()
                        && s.xform_1d.is_none()
                        && s.geometries.is_empty()
                        && s.raw_text.is_none()
                        && s.foreign.is_none()
                        && s.child_id_map.is_empty()
                });
                if untouched {
                    if let Some(sh) = &mut self.current_shape
                        && hdr.id != MINUS_ONE
                        && hdr.id != 0
                    {
                        sh.id = hdr.id;
                    }
                } else {
                    let needs_new = self
                        .current_shape
                        .as_ref()
                        .is_none_or(|s| hdr.id != MINUS_ONE && s.id != hdr.id);
                    if needs_new {
                        self.flush_shape();
                        let sid = if hdr.id != MINUS_ONE { hdr.id } else { 0 };
                        self.begin_shape(sid, hdr.chunk_type);
                    }
                }
                if let Some(sh) = &mut self.current_shape {
                    sh.is_group |= hdr.chunk_type == VSD_SHAPE_GROUP;
                    sh.is_guide |= hdr.chunk_type == VSD_SHAPE_GUIDE;
                    if cur.remaining() >= 10 + 44 {
                        cur.skip(10)?;
                        let parent = cur.read_u32()?;
                        cur.skip(4)?;
                        let mp = cur.read_u32()?;
                        cur.skip(4)?;
                        let ms = cur.read_u32()?;
                        cur.skip(4)?;
                        let fs = cur.read_u32()?;
                        cur.skip(4)?;
                        let ls = cur.read_u32()?;
                        cur.skip(4)?;
                        let ts = cur.read_u32()?;
                        sh.parent = (parent != 0 && parent != MINUS_ONE).then_some(parent);
                        sh.master_page = (mp != MINUS_ONE).then_some(mp);
                        sh.master_shape = (ms != MINUS_ONE).then_some(ms);
                        sh.fill_style_id = (fs != MINUS_ONE).then_some(fs);
                        sh.line_style_id = (ls != MINUS_ONE).then_some(ls);
                        sh.text_style_id = (ts != MINUS_ONE).then_some(ts);
                    }
                }
            }
            VSD_SHAPE_LIST => {
                let order = Self::read_list_order(hdr, cur);
                if let Some(sh) = &mut self.current_shape {
                    sh.child_order = order;
                } else if let Some(page) = &mut self.current_page {
                    page.top_order = order;
                }
            }
            VSD_SHAPE_ID => {
                let target_id = cur.read_u32()?;
                if let Some(sh) = &mut self.current_shape {
                    sh.child_id_map.insert(hdr.id, target_id);
                } else if let Some(page) = &mut self.current_page {
                    page.top_id_map.insert(hdr.id, target_id);
                }
            }
            VSD_XFORM_DATA => {
                let pin_x = cur.read_unit_f64()?;
                let pin_y = cur.read_unit_f64()?;
                let width = cur.read_unit_f64()?;
                let height = cur.read_unit_f64()?;
                let loc_pin_x = cur.read_unit_f64()?;
                let loc_pin_y = cur.read_unit_f64()?;
                let angle = cur.read_unit_f64()?;
                let flip_x = cur.read_u8()? != 0;
                let flip_y = cur.read_u8()? != 0;
                if let Some(sh) = &mut self.current_shape {
                    sh.xform = XForm {
                        pin_x: Some(pin_x),
                        pin_y: Some(pin_y),
                        width: Some(width),
                        height: Some(height),
                        loc_pin_x: Some(loc_pin_x),
                        loc_pin_y: Some(loc_pin_y),
                        angle: Some(angle),
                        flip_x: Some(flip_x),
                        flip_y: Some(flip_y),
                    };
                }
            }
            VSD_XFORM_1D => {
                let bx = cur.read_unit_f64()?;
                let by = cur.read_unit_f64()?;
                let ex = cur.read_unit_f64()?;
                let ey = cur.read_unit_f64()?;
                if let Some(sh) = &mut self.current_shape {
                    let xf1d = sh.xform_1d.get_or_insert_with(XForm1D::default);
                    xf1d.begin_x = Some(bx);
                    xf1d.begin_y = Some(by);
                    xf1d.end_x = Some(ex);
                    xf1d.end_y = Some(ey);
                }
            }
            VSD_TEXT_XFORM => {
                let pin_x = cur.read_unit_f64()?;
                let pin_y = cur.read_unit_f64()?;
                let width = cur.read_unit_f64()?;
                let height = cur.read_unit_f64()?;
                let loc_pin_x = cur.read_unit_f64()?;
                let loc_pin_y = cur.read_unit_f64()?;
                let angle = cur.read_unit_f64()?;
                if let Some(sh) = &mut self.current_shape {
                    sh.txt_xform = Some(XForm {
                        pin_x: Some(pin_x),
                        pin_y: Some(pin_y),
                        width: Some(width),
                        height: Some(height),
                        loc_pin_x: Some(loc_pin_x),
                        loc_pin_y: Some(loc_pin_y),
                        angle: Some(angle),
                        flip_x: Some(false),
                        flip_y: Some(false),
                    });
                }
            }
            VSD_LINE => {
                let width_in = cur.read_unit_f64()?;
                let idx = cur.read_u8()?;
                let b = cur.read_bytes(4)?;
                let col = self.resolve_rgba(idx, [b[0], b[1], b[2], b[3]], true);
                let pattern = cur.read_u8()?;
                let rounding_in = cur.read_unit_f64()?;
                cur.skip(1)?;
                let start_marker = cur.read_u8()?;
                let end_marker = cur.read_u8()?;
                let cap = cur.read_u8()?;
                let lp = LineProps {
                    width_in: Some(width_in),
                    color: Some(col),
                    pattern: Some(pattern),
                    rounding_in: Some(rounding_in),
                    start_marker: Some(start_marker),
                    end_marker: Some(end_marker),
                    cap: Some(cap),
                };
                if self.ctx == ParseContext::Styles {
                    if let Some(sid) = self.current_style_id
                        && let Some(st) = self.model.styles.get_mut(&sid)
                    {
                        st.line = lp;
                    }
                } else if let Some(sh) = &mut self.current_shape {
                    sh.line = lp;
                }
            }
            VSD_FILL_AND_SHADOW => {
                let fg_idx = cur.read_u8()?;
                let fg_b = cur.read_bytes(4)?;
                let bg_idx = cur.read_u8()?;
                let bg_b = cur.read_bytes(4)?;
                let both_zero = fg_b == [0, 0, 0, 0] && bg_b == [0, 0, 0, 0];
                let fg = if both_zero {
                    self.color_from_index(fg_idx as usize)
                } else {
                    [fg_b[0], fg_b[1], fg_b[2], 255_u8.saturating_sub(fg_b[3])]
                };
                let bg = if both_zero {
                    self.color_from_index(bg_idx as usize)
                } else {
                    [bg_b[0], bg_b[1], bg_b[2], 255_u8.saturating_sub(bg_b[3])]
                };
                let pattern = cur.read_u8()?;
                let fp = FillProps {
                    fg: Some(fg),
                    bg: Some(bg),
                    pattern: Some(pattern),
                };
                if self.ctx == ParseContext::Styles {
                    if let Some(sid) = self.current_style_id
                        && let Some(st) = self.model.styles.get_mut(&sid)
                    {
                        st.fill = fp;
                    }
                } else if let Some(sh) = &mut self.current_shape {
                    sh.fill = fp;
                }
            }
            VSD_TEXT_BLOCK => {
                let left = cur.read_unit_f64()?;
                let right = cur.read_unit_f64()?;
                let top = cur.read_unit_f64()?;
                let bottom = cur.read_unit_f64()?;
                let v_align = cur.read_u8()?;
                let bg_idx = cur.read_u8()?;
                cur.skip(4)?;
                let _tab = cur.read_unit_f64()?;
                let rtl = if cur.remaining() >= 13 {
                    cur.skip(12)?;
                    let dir = cur.read_u8()?;
                    (dir != 0).then_some(true)
                } else {
                    None
                };
                let tb = TextBlockProps {
                    margins_in: Some([left, right, top, bottom]),
                    v_align: Some(v_align),
                    bg_filled: Some(bg_idx != 0 && bg_idx != 0xFF),
                    rtl,
                };
                if self.ctx == ParseContext::Styles {
                    if let Some(sid) = self.current_style_id
                        && let Some(st) = self.model.styles.get_mut(&sid)
                    {
                        st.text_block = tb;
                    }
                } else if let Some(sh) = &mut self.current_shape {
                    sh.text_block = tb;
                }
            }
            VSD_TEXT => {
                if cur.remaining() > 8 {
                    cur.skip(8)?;
                    let raw = cur.read_bytes(cur.remaining())?.to_vec();
                    let is_utf16 = self.is_v11();
                    if let Some(sh) = &mut self.current_shape {
                        sh.raw_text = Some((raw, is_utf16));
                    }
                }
            }
            VSD_CHAR_LIST => {
                let order = Self::read_list_order(hdr, cur);
                if let Some(sh) = &mut self.current_shape {
                    sh.char_order = order;
                }
            }
            VSD_CHAR_IX => {
                let char_count = cur.read_u32()?;
                let font_id = cur.read_u16()?;
                let color_idx = cur.read_u8()?;
                let cb = cur.read_bytes(4)?;
                let col = self.resolve_rgba(color_idx, [cb[0], cb[1], cb[2], cb[3]], true);
                let mod1 = cur.read_u8()?;
                let _mod2 = cur.read_u8()?;
                let _mod3 = cur.read_u8()?;
                let _scale_w = cur.read_u16()?;
                cur.skip(2)?;
                let size_in = cur.read_f64()?;
                let mod4 = cur.read_u8().unwrap_or(0);
                let cp = CharProps {
                    char_count,
                    font_id: Some(font_id),
                    color: Some(col),
                    size_in: (size_in > 0.0).then_some(size_in),
                    bold: (mod1 & 1) != 0,
                    italic: (mod1 & 2) != 0,
                    underline: (mod1 & 4) != 0 || (mod4 & 1) != 0,
                };
                if self.ctx == ParseContext::Styles {
                    if let Some(sid) = self.current_style_id
                        && let Some(st) = self.model.styles.get_mut(&sid)
                    {
                        st.char_style = Some(cp);
                    }
                } else if let Some(sh) = &mut self.current_shape {
                    sh.chars.insert(hdr.id, cp);
                }
            }
            VSD_PARA_LIST => {
                let order = Self::read_list_order(hdr, cur);
                if let Some(sh) = &mut self.current_shape {
                    sh.para_order = order;
                }
            }
            VSD_PARA_IX => {
                let char_count = cur.read_u32()?;
                for _ in 0..6 {
                    let _ = cur.read_unit_f64()?;
                }
                let align = cur.read_u8()?;
                let _bullet = cur.read_u8()?;
                let flags = if self.is_v11() {
                    if cur.remaining() >= 29 {
                        cur.skip(25)?;
                        cur.read_u32()?
                    } else {
                        0
                    }
                } else if cur.remaining() >= 8 {
                    cur.skip(4)?;
                    cur.read_u32()?
                } else {
                    0
                };
                let pp = ParaProps {
                    char_count,
                    align: Some(align),
                    rtl: ((flags & 1) != 0).then_some(true),
                };
                if self.ctx == ParseContext::Styles {
                    if let Some(sid) = self.current_style_id
                        && let Some(st) = self.model.styles.get_mut(&sid)
                    {
                        st.para_style = Some(pp);
                    }
                } else if let Some(sh) = &mut self.current_shape {
                    sh.paras.insert(hdr.id, pp);
                }
            }
            VSD_LAYER_MEMBERSHIP => {
                cur.skip(13)?;
                let len = cur.read_u8()? as usize;
                let is_utf16 = self.is_v11();
                let byte_len = if is_utf16 { len * 2 } else { len };
                if cur.remaining() >= byte_len {
                    let raw = cur.read_bytes(byte_len)?;
                    let mem = self.decode_raw_string(raw, is_utf16, 0);
                    if let Some(sh) = &mut self.current_shape {
                        sh.layer_member = Some(mem);
                    }
                }
            }
            VSD_FIELD_LIST => {
                let _ = Self::read_list_order(hdr, cur);
            }
            VSD_TEXT_FIELD => {
                cur.skip(7)?;
                let cell_type = cur.read_u8()?;
                let name_id = if cell_type == 232 {
                    let nid = cur.read_i32()?;
                    (nid >= 0).then_some(nid as u32)
                } else {
                    None
                };
                if let Some(sh) = &mut self.current_shape {
                    sh.fields.insert(hdr.id, name_id);
                }
            }
            VSD_MISC => {
                let flags = cur.read_u8()?;
                let hide_text = (flags & 0x20) != 0;
                let glue_start = if self.is_v11() { 45_usize } else { 23_usize };
                let mut begin_id = None;
                let mut end_id = None;
                if cur.data.len() > glue_start {
                    let mut gcur = CursorSlice::new(&cur.data[glue_start..]);
                    while gcur.remaining() >= 6 {
                        let start_pos = gcur.pos;
                        let Ok(blk_len) = gcur.read_u32() else { break };
                        if blk_len < 6 {
                            break;
                        }
                        let blk_type = gcur.read_u8().unwrap_or(0);
                        let _ = gcur.skip(1);
                        if blk_type == 2
                            && gcur.remaining() >= 14
                            && gcur.read_u8().ok() == Some(0x74)
                            && gcur.read_u32().ok() == Some(0x6000_004e)
                            && let Ok(target_id) = gcur.read_u32()
                            && gcur.read_u8().ok() == Some(0x7a)
                            && gcur.read_u32().ok() == Some(0x4000_0073)
                        {
                            if begin_id.is_none() {
                                begin_id = Some(target_id);
                            } else if end_id.is_none() {
                                end_id = Some(target_id);
                            }
                        }
                        let next = start_pos.saturating_add(blk_len as usize);
                        if next <= start_pos || next > gcur.data.len() {
                            break;
                        }
                        gcur.pos = next;
                    }
                }
                if let Some(sh) = &mut self.current_shape {
                    sh.hide_text = Some(hide_text);
                    if begin_id.is_some() || end_id.is_some() {
                        let xf1d = sh.xform_1d.get_or_insert_with(XForm1D::default);
                        if xf1d.begin_id.is_none() {
                            xf1d.begin_id = begin_id;
                        }
                        if xf1d.end_id.is_none() {
                            xf1d.end_id = end_id;
                        }
                    }
                }
            }
            VSD_GEOM_LIST => {
                let order = Self::read_list_order(hdr, cur);
                if let Some(sh) = &mut self.current_shape {
                    if sh.geometries.last().is_some_and(|g| g.rows.is_empty()) {
                        sh.geometries.pop();
                    }
                    sh.geometries.push(GeomSection {
                        order,
                        ..Default::default()
                    });
                }
            }
            VSD_GEOMETRY => {
                let flags = cur.read_u8()?;
                if let Some(sh) = &mut self.current_shape {
                    if sh.geometries.is_empty() {
                        sh.geometries.push(GeomSection::default());
                    }
                    if let Some(g) = sh.geometries.last_mut() {
                        g.no_fill = (flags & 1) != 0;
                        g.no_line = (flags & 2) != 0;
                        g.no_show = (flags & 4) != 0;
                    }
                }
            }
            VSD_MOVE_TO => {
                let x = cur.read_unit_f64()?;
                let y = cur.read_unit_f64()?;
                self.push_geom_row(hdr.id, GeomRow::MoveTo(x, y));
            }
            VSD_LINE_TO => {
                let x = cur.read_unit_f64()?;
                let y = cur.read_unit_f64()?;
                self.push_geom_row(hdr.id, GeomRow::LineTo(x, y));
            }
            VSD_ARC_TO => {
                let x2 = cur.read_unit_f64()?;
                let y2 = cur.read_unit_f64()?;
                let bow = cur.read_unit_f64()?;
                self.push_geom_row(hdr.id, GeomRow::ArcTo(x2, y2, bow));
            }
            VSD_INFINITE_LINE => {
                let x1 = cur.read_unit_f64()?;
                let y1 = cur.read_unit_f64()?;
                let x2 = cur.read_unit_f64()?;
                let y2 = cur.read_unit_f64()?;
                self.push_geom_row(hdr.id, GeomRow::InfiniteLine(x1, y1, x2, y2));
            }
            VSD_ELLIPSE => {
                let cx = cur.read_unit_f64()?;
                let cy = cur.read_unit_f64()?;
                let xl = cur.read_unit_f64()?;
                let yl = cur.read_unit_f64()?;
                let xt = cur.read_unit_f64()?;
                let yt = cur.read_unit_f64()?;
                self.push_geom_row(hdr.id, GeomRow::Ellipse(cx, cy, xl, yl, xt, yt));
            }
            VSD_ELLIPTICAL_ARC_TO => {
                let x3 = cur.read_unit_f64()?;
                let y3 = cur.read_unit_f64()?;
                let x2 = cur.read_unit_f64()?;
                let y2 = cur.read_unit_f64()?;
                let angle = cur.read_unit_f64()?;
                let ecc = cur.read_unit_f64()?;
                self.push_geom_row(hdr.id, GeomRow::EllipticalArcTo(x3, y3, x2, y2, angle, ecc));
            }
            VSD_SPLINE_START => {
                let x = cur.read_unit_f64()?;
                let y = cur.read_unit_f64()?;
                self.push_geom_row(hdr.id, GeomRow::SplineStart(x, y));
            }
            VSD_SPLINE_KNOT => {
                let x = cur.read_unit_f64()?;
                let y = cur.read_unit_f64()?;
                self.push_geom_row(hdr.id, GeomRow::SplineKnot(x, y));
            }
            VSD_POLYLINE_TO => {
                let x = cur.read_unit_f64()?;
                let y = cur.read_unit_f64()?;
                cur.skip(1)?;
                let use_data = cur.read_u8()?;
                if use_data == 0x8b && cur.remaining() >= 7 {
                    cur.skip(3)?;
                    let data_id = cur.read_u32()?;
                    self.push_geom_row(
                        hdr.id,
                        GeomRow::PolylineTo {
                            x,
                            y,
                            x_type: 1,
                            y_type: 1,
                            pts: Vec::new(),
                            data_id: Some(data_id),
                        },
                    );
                } else {
                    self.push_geom_row(hdr.id, GeomRow::LineTo(x, y));
                }
            }
            VSD_NURBS_TO => {
                let x = cur.read_unit_f64()?;
                let y = cur.read_unit_f64()?;
                let _k = cur.read_f64()?;
                let _w = cur.read_f64()?;
                let _kp = cur.read_f64()?;
                let _wp = cur.read_f64()?;
                if cur.remaining() >= 9 {
                    cur.skip(1)?;
                    let use_data = cur.read_u8()?;
                    if use_data == 0x8a {
                        cur.skip(3)?;
                        let data_id = cur.read_u32()?;
                        self.push_geom_row(
                            hdr.id,
                            GeomRow::PolylineTo {
                                x,
                                y,
                                x_type: 1,
                                y_type: 1,
                                pts: Vec::new(),
                                data_id: Some(data_id),
                            },
                        );
                        return Ok(());
                    }
                }
                self.push_geom_row(hdr.id, GeomRow::LineTo(x, y));
            }
            VSD_SHAPE_DATA => {
                let dtype = cur.read_u8()?;
                cur.skip(15)?;
                if dtype == 0x80 {
                    let x_type = cur.read_u8()?;
                    let y_type = cur.read_u8()?;
                    let count = (cur.read_u32()? as usize)
                        .min(cur.remaining() / 16)
                        .min(4096);
                    let mut pts = Vec::with_capacity(count);
                    for _ in 0..count {
                        pts.push((cur.read_f64()?, cur.read_f64()?));
                    }
                    if let Some(sh) = &mut self.current_shape {
                        sh.poly_data.insert(
                            hdr.id,
                            PolyData {
                                x_type,
                                y_type,
                                pts,
                            },
                        );
                    }
                } else if dtype == 0x82 {
                    let _last_knot = cur.read_f64()?;
                    let _degree = cur.read_u16()?;
                    let x_type = cur.read_u8()?;
                    let y_type = cur.read_u8()?;
                    let count = (cur.read_u32()? as usize)
                        .min(cur.remaining() / 32)
                        .min(4096);
                    let mut pts = Vec::with_capacity(count);
                    for _ in 0..count {
                        let cx = cur.read_f64()?;
                        let cy = cur.read_f64()?;
                        let _knot = cur.read_f64()?;
                        let _weight = cur.read_f64()?;
                        pts.push((cx, cy));
                    }
                    if let Some(sh) = &mut self.current_shape {
                        sh.poly_data.insert(
                            hdr.id,
                            PolyData {
                                x_type,
                                y_type,
                                pts,
                            },
                        );
                    }
                }
            }
            VSD_FOREIGN_DATA_TYPE => {
                let off_x = cur.read_unit_f64()?;
                let off_y = cur.read_unit_f64()?;
                let width = cur.read_unit_f64()?;
                let height = cur.read_unit_f64()?;
                let mut ftype = cur.read_u16()?;
                let map_mode = cur.read_u16()?;
                if map_mode == 0x8 {
                    ftype = 4; // Ink
                }
                cur.skip(9)?;
                let fformat = cur.read_u32()?;
                if let Some(sh) = &mut self.current_shape {
                    let fb = sh.foreign.get_or_insert_with(ForeignBlob::default);
                    fb.foreign_type = ftype;
                    fb.foreign_format = fformat;
                    fb.off_x = off_x;
                    fb.off_y = off_y;
                    fb.width = width;
                    fb.height = height;
                }
            }
            VSD_FOREIGN_DATA | VSD_OLE_DATA => {
                let slice = cur.read_bytes(cur.remaining())?;
                if let Some(sh) = &mut self.current_shape {
                    let fb = sh.foreign.get_or_insert_with(ForeignBlob::default);
                    if hdr.chunk_type == VSD_OLE_DATA {
                        fb.foreign_type = 2;
                        if fb.data.len() + slice.len() <= 16 * 1024 * 1024 {
                            fb.data.extend_from_slice(slice);
                        }
                    } else if slice.len() <= 16 * 1024 * 1024 {
                        fb.data = slice.to_vec();
                    }
                }
            }
            // Known benign structural/UI/property/connection chunks
            VSD_TRAILER_STREAM
            | VSD_FONTFACES
            | VSD_FONT_LIST
            | VSD_STYLES
            | VSD_STENCILS
            | VSD_STENCIL_PAGE
            | VSD_PAGES
            | VSD_STYLE_PROPS
            | VSD_OLE_LIST
            | VSD_PROP_LIST
            | VSD_CUST_PROPS_LIST
            | VSD_CUSTOM_PROPS
            | VSD_HYPER_LNK_LIST
            | VSD_HYPERLINK
            | VSD_TABS_DATA_LIST
            | VSD_TABS_DATA_1
            | VSD_TABS_DATA_2
            | VSD_TABS_DATA_3
            | VSD_TABS_DATA_4
            | VSD_SCRATCH_LIST
            | VSD_SCRATCH
            | VSD_C_PNTS_LIST
            | VSD_CONNECTION_POINTS
            | VSD_CONNECTION_POINTS_ANOTHER_TYPE
            | VSD_CTRL_LIST
            | VSD_CONTROL
            | VSD_CONTROL_ANOTHER_TYPE
            | VSD_ACT_ID_LIST
            | VSD_ACT_ID
            | VSD_USER_DEFINED_CELLS
            | VSD_SMART_TAG_LIST
            | VSD_SMART_TAG_DEF
            | VSD_CONNECT_LIST
            | VSD_EVENT
            | VSD_PROTECTION
            | VSD_RULER_GRID
            | VSD_DOC_PROPS
            | VSD_PRINT_PROPS
            | VSD_IMAGE
            | VSD_GROUP
            | VSD_LAYOUT
            | VSD_PAGE_LAYOUT_IX
            | VSD_REVIEWER
            | VSD_ANNOTATION => {}
            other => {
                if let Some(sh) = &mut self.current_shape {
                    if sh.unknown_chunks.len() < 16 && !sh.unknown_chunks.contains(&other) {
                        sh.unknown_chunks.push(other);
                    }
                } else if let Some(page) = &mut self.current_page {
                    if page.unknown_chunks.len() < 32 && !page.unknown_chunks.contains(&other) {
                        page.unknown_chunks.push(other);
                    }
                } else if self.model.global_unknown_chunks.len() < 32
                    && !self.model.global_unknown_chunks.contains(&other)
                {
                    self.model.global_unknown_chunks.push(other);
                }
            }
        }
        Ok(())
    }

    fn push_geom_row(&mut self, id: u32, row: GeomRow) {
        if let Some(sh) = &mut self.current_shape {
            if sh.geometries.is_empty() {
                sh.geometries.push(GeomSection::default());
            }
            if let Some(g) = sh.geometries.last_mut()
                && g.rows.len() < 8192
            {
                g.rows.insert(id, row);
            }
        }
    }
}

// --- Affine map & lowering from VsdModel into Document (Page + VisioPage) ---

#[derive(Clone, Copy)]
struct Affine {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Affine {
    fn at(self, (x, y): (f64, f64)) -> (f64, f64) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }
    fn after(self, inner: Self) -> Self {
        let (e, f) = self.at((inner.e, inner.f));
        Self {
            a: self.a * inner.a + self.c * inner.b,
            b: self.b * inner.a + self.d * inner.b,
            c: self.a * inner.c + self.c * inner.d,
            d: self.b * inner.c + self.d * inner.d,
            e,
            f,
        }
    }
    fn placed(pin: (f64, f64), about: (f64, f64), angle: f64, (fx, fy): (bool, bool)) -> Self {
        let (sin, cos) = angle.sin_cos();
        let sx = if fx { -1.0 } else { 1.0 };
        let sy = if fy { -1.0 } else { 1.0 };
        let (a, b) = (cos * sx, sin * sx);
        let (c, d) = (-sin * sy, cos * sy);
        Self {
            a,
            b,
            c,
            d,
            e: pin.0 - a * about.0 - c * about.1,
            f: pin.1 - b * about.0 - d * about.1,
        }
    }
    fn is_usable(self) -> bool {
        [self.a, self.b, self.c, self.d, self.e, self.f]
            .iter()
            .all(|v| v.is_finite())
    }
}

fn lower_vsd_model(d: &mut Document, model: &VsdModel, has_macros: bool) -> Result<()> {
    ensure!(!model.pages.is_empty(), "VSD document has no pages");

    if has_macros {
        d.unshown.push(Unshown {
            page: 0,
            part: Part::Macros,
            name: String::new(),
        });
    }
    for &code in &model.global_unknown_chunks {
        if d.unshown.len() < MAX_UNSHOWN_RECORDS {
            d.unshown.push(Unshown {
                page: 0,
                part: Part::BinaryRecord(format!("0x{code:02X}")),
                name: String::new(),
            });
        }
    }

    let by_id: HashMap<u32, usize> = model
        .pages
        .iter()
        .enumerate()
        .map(|(i, p)| (p.id, i))
        .collect();

    // Background pages referenced behind foreground pages are composited onto their foreground pages.
    let mut used_bg = HashSet::new();
    for p in model.pages.iter().filter(|p| !p.is_background) {
        let mut cur = p.back_page_id.and_then(|id| by_id.get(&id).copied());
        let mut hops = 0;
        while let Some(idx) = cur {
            if !model.pages[idx].is_background || !used_bg.insert(idx) || hops >= 64 {
                break;
            }
            hops += 1;
            cur = model.pages[idx]
                .back_page_id
                .and_then(|id| by_id.get(&id).copied());
        }
    }

    let mut pictures = Budget::default();
    let visible_indices: Vec<usize> = (0..model.pages.len())
        .filter(|i| !used_bg.contains(i))
        .collect();

    for (out_idx, &page_at) in visible_indices.iter().enumerate() {
        let fg_page = &model.pages[page_at];
        if out_idx >= 64 {
            if d.unshown.len() < MAX_UNSHOWN_RECORDS {
                d.unshown.push(Unshown {
                    page: 63,
                    part: Part::Page,
                    name: fg_page.name.chars().take(64).collect(),
                });
            }
            continue;
        }

        let scale = if fg_page.scale.is_finite() && fg_page.scale > 0.0 {
            fg_page.scale
        } else {
            1.0
        };
        let w_px = (fg_page.width_in * DPI * scale).clamp(1.0, REACH);
        let h_px = (fg_page.height_in * DPI * scale).clamp(1.0, REACH);

        // Build background -> foreground layer chain.
        let mut chain = vec![page_at];
        let mut seen = HashSet::from([page_at]);
        while let Some(bg_id) = model.pages[*chain.last().unwrap()].back_page_id {
            let Some(&next) = by_id.get(&bg_id) else {
                if d.unshown.len() < MAX_UNSHOWN_RECORDS {
                    d.unshown.push(Unshown {
                        page: out_idx,
                        part: Part::Background,
                        name: bg_id.to_string(),
                    });
                }
                break;
            };
            if !seen.insert(next) || chain.len() >= 64 {
                if d.unshown.len() < MAX_UNSHOWN_RECORDS {
                    d.unshown.push(Unshown {
                        page: out_idx,
                        part: Part::Background,
                        name: bg_id.to_string(),
                    });
                }
                break;
            }
            chain.push(next);
        }

        let mut out_page = Page::new(&fg_page.name, w_px as f32, h_px as f32);
        out_page.diagram_id = Some(format!("visio-{page_at}"));

        let mut lowerer = PageLowerer {
            model,
            pictures: &mut pictures,
            unshown: &mut d.unshown,
            page_idx: out_idx,
            page_height_px: h_px,
            records: VisioPage {
                background: fg_page.is_background,
                scale,
                ..Default::default()
            },
            items: Vec::new(),
            owners: Vec::new(),
            layer_map: HashMap::new(),
            default_layer: 0,
        };

        for &src_idx in chain.iter().rev() {
            let src_page = &model.pages[src_idx];
            lowerer.lower_source_page(src_page, src_idx != page_at);
        }
        lowerer.finish(&mut out_page);
        push_page(d, out_page)?;
    }
    Ok(())
}

struct PageLowerer<'a> {
    model: &'a VsdModel,
    pictures: &'a mut Budget,
    unshown: &'a mut Vec<Unshown>,
    page_idx: usize,
    page_height_px: f64,
    records: VisioPage,
    items: Vec<Item>,
    owners: Vec<usize>,
    layer_map: HashMap<u32, usize>,
    default_layer: usize,
}

impl<'a> PageLowerer<'a> {
    fn note_unshown(&mut self, part: Part, name: &str) {
        if self.unshown.len() < MAX_UNSHOWN_RECORDS {
            self.unshown.push(Unshown {
                page: self.page_idx,
                part,
                name: name.chars().take(64).collect(),
            });
        }
    }

    fn lower_source_page(&mut self, src: &VsdRawPage, behind: bool) {
        for &code in &src.unknown_chunks {
            self.note_unshown(Part::BinaryRecord(format!("0x{code:02X}")), &src.name);
        }

        self.layer_map.clear();
        self.default_layer = self.records.layers.len();
        if behind {
            self.records
                .backgrounds
                .push(src.name.chars().take(128).collect());
        }
        self.records.layers.push(VisioLayer {
            index: None,
            name: if behind {
                src.name.chars().take(128).collect()
            } else {
                String::new()
            },
            visible: true,
            locked: behind,
            print: true,
        });
        for layer in &src.layers {
            if self.records.layers.len() >= 1024 {
                break;
            }
            let idx = self.records.layers.len();
            if let Some(lix) = layer.index {
                self.layer_map.insert(lix, idx);
            }
            self.records.layers.push(layer.clone());
        }

        let by_id: HashMap<u32, &VsdRawShape> = src.shapes.iter().map(|s| (s.id, s)).collect();
        let mut children_of: HashMap<u32, Vec<u32>> = HashMap::new();
        for s in &src.shapes {
            if !s.child_ids.is_empty() {
                children_of.insert(s.id, s.child_ids.clone());
            } else if let Some(p) = s.parent {
                children_of.entry(p).or_default().push(s.id);
            }
        }
        let child_set: HashSet<u32> = children_of
            .values()
            .flat_map(|v| v.iter().copied())
            .collect();

        let mut top_ids = Vec::new();
        if !src.top_id_map.is_empty() {
            for cid in &src.top_order {
                if let Some(&sid) = src.top_id_map.get(cid)
                    && !top_ids.contains(&sid)
                {
                    top_ids.push(sid);
                }
            }
            for &sid in src.top_id_map.values() {
                if !top_ids.contains(&sid) {
                    top_ids.push(sid);
                }
            }
        }
        for s in &src.shapes {
            if !child_set.contains(&s.id) && s.parent.is_none() && !top_ids.contains(&s.id) {
                top_ids.push(s.id);
            }
        }

        let scale_px = DPI
            * if src.scale.is_finite() && src.scale > 0.0 {
                src.scale
            } else {
                1.0
            };
        let root_map = Affine {
            a: scale_px,
            b: 0.0,
            c: 0.0,
            d: -scale_px,
            e: 0.0,
            f: self.page_height_px,
        };

        for sid in top_ids {
            if let Some(&shape) = by_id.get(&sid) {
                self.lower_shape(
                    shape,
                    &by_id,
                    &children_of,
                    root_map,
                    scale_px,
                    None,
                    None,
                    0,
                );
            }
        }
    }

    fn resolve_master(&self, shape: &VsdRawShape) -> Option<&'a VsdRawShape> {
        let mp = shape.master_page?;
        let stencil = self.model.stencils.get(&mp)?;
        if let Some(ms) = shape.master_shape
            && let Some(found) = stencil.get(&ms)
        {
            return Some(found);
        }
        if stencil.len() == 1 {
            return stencil.values().next();
        }
        stencil.values().find(|s| s.parent.is_none())
    }

    fn resolve_line_style(&self, mut style_id: Option<u32>, base: LineProps) -> LineProps {
        let mut out = base;
        for _ in 0..16 {
            let Some(id) = style_id else { break };
            let Some(st) = self.model.styles.get(&id) else {
                break;
            };
            out = out.merged_over(&st.line);
            style_id = st.line_parent;
        }
        out
    }

    fn resolve_fill_style(&self, mut style_id: Option<u32>, base: FillProps) -> FillProps {
        let mut out = base;
        for _ in 0..16 {
            let Some(id) = style_id else { break };
            let Some(st) = self.model.styles.get(&id) else {
                break;
            };
            out = out.merged_over(&st.fill);
            style_id = st.fill_parent;
        }
        out
    }

    fn resolve_text_block(
        &self,
        mut style_id: Option<u32>,
        base: TextBlockProps,
    ) -> TextBlockProps {
        let mut out = base;
        for _ in 0..16 {
            let Some(id) = style_id else { break };
            let Some(st) = self.model.styles.get(&id) else {
                break;
            };
            out = out.merged_over(&st.text_block);
            style_id = st.text_parent;
        }
        out
    }

    fn resolve_default_char(&self, mut style_id: Option<u32>) -> Option<CharProps> {
        for _ in 0..16 {
            let id = style_id?;
            let st = self.model.styles.get(&id)?;
            if let Some(ch) = &st.char_style {
                return Some(ch.clone());
            }
            style_id = st.text_parent;
        }
        None
    }

    fn resolve_default_para(&self, mut style_id: Option<u32>) -> Option<ParaProps> {
        for _ in 0..16 {
            let id = style_id?;
            let st = self.model.styles.get(&id)?;
            if let Some(p) = st.para_style {
                return Some(p);
            }
            style_id = st.text_parent;
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_shape(
        &mut self,
        shape: &VsdRawShape,
        by_id: &HashMap<u32, &VsdRawShape>,
        children_of: &HashMap<u32, Vec<u32>>,
        holder_map: Affine,
        scale_px: f64,
        parent_owner: Option<usize>,
        parent_layer: Option<usize>,
        depth: usize,
    ) {
        if shape.is_guide {
            return;
        }
        if depth >= 32 {
            self.note_unshown(Part::Shape, &shape.name);
            return;
        }
        for &code in &shape.unknown_chunks {
            self.note_unshown(Part::BinaryRecord(format!("0x{code:02X}")), &shape.name);
        }

        let master = self.resolve_master(shape);
        if shape.master_page.is_some() && master.is_none() {
            self.note_unshown(Part::Master, &shape.name);
        }

        let xform = match master {
            Some(m) => shape.xform.merged_over(&m.xform),
            None => shape.xform,
        };
        let xform_1d = match (shape.xform_1d, master.and_then(|m| m.xform_1d)) {
            (Some(own), Some(m)) => Some(own.merged_over(&m)),
            (own, m) => own.or(m),
        };
        let is_1d = xform_1d.is_some_and(|x| x.has_coords());

        let w = xform.width.unwrap_or(1.0).abs();
        let h = xform.height.unwrap_or(0.5).abs();
        let pin_x = xform.pin_x.unwrap_or(1.0);
        let pin_y = xform.pin_y.unwrap_or(1.0);
        let loc_x = xform.loc_pin_x.unwrap_or(w * 0.5);
        let loc_y = xform.loc_pin_y.unwrap_or(h * 0.5);
        let angle = xform.angle.unwrap_or(0.0);
        let flips = (xform.flip_x.unwrap_or(false), xform.flip_y.unwrap_or(false));

        let shape_map =
            holder_map.after(Affine::placed((pin_x, pin_y), (loc_x, loc_y), angle, flips));
        if !shape_map.is_usable() || w > REACH || h > REACH {
            self.note_unshown(Part::Shape, &shape.name);
            return;
        }

        // Record glue for 1D connectors.
        if let Some(xf1d) = xform_1d {
            if let Some(from_target) = xf1d.begin_id {
                self.records
                    .glue
                    .insert((self.default_layer, shape.id, false), (from_target, None));
            }
            if let Some(to_target) = xf1d.end_id {
                self.records
                    .glue
                    .insert((self.default_layer, shape.id, true), (to_target, None));
            }
        }

        // Layer assignment
        let members = shape
            .layer_member
            .as_deref()
            .or_else(|| master.and_then(|m| m.layer_member.as_deref()))
            .unwrap_or("");
        let mut assigned = members
            .split(';')
            .filter_map(|s| self.layer_map.get(&s.trim().parse::<u32>().ok()?).copied());
        let first = assigned.next().unwrap_or(self.default_layer);
        let layer = if let Some(p) =
            parent_layer.filter(|&p| !self.records.layers[p].visible || members.is_empty())
        {
            p
        } else if self.records.layers[first].visible {
            first
        } else {
            assigned
                .find(|&i| self.records.layers[i].visible)
                .unwrap_or(first)
        };

        // Bounding box in CSS pixels
        let bounds = if let Some(xf1d) = xform_1d.filter(|x| x.has_coords()) {
            let p1 = holder_map.at((xf1d.begin_x.unwrap_or(0.0), xf1d.begin_y.unwrap_or(0.0)));
            let p2 = holder_map.at((xf1d.end_x.unwrap_or(1.0), xf1d.end_y.unwrap_or(0.0)));
            let min_x = p1.0.min(p2.0) as f32;
            let min_y = p1.1.min(p2.1) as f32;
            let max_x = p1.0.max(p2.0) as f32;
            let max_y = p1.1.max(p2.1) as f32;
            Box2::new(
                min_x,
                min_y,
                (max_x - min_x).max(1.0),
                (max_y - min_y).max(1.0),
            )
        } else {
            let corners = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)].map(|pt| shape_map.at(pt));
            let min_x = corners.iter().map(|p| p.0).fold(f64::INFINITY, f64::min) as f32;
            let min_y = corners.iter().map(|p| p.1).fold(f64::INFINITY, f64::min) as f32;
            let max_x = corners
                .iter()
                .map(|p| p.0)
                .fold(f64::NEG_INFINITY, f64::max) as f32;
            let max_y = corners
                .iter()
                .map(|p| p.1)
                .fold(f64::NEG_INFINITY, f64::max) as f32;
            Box2::new(
                min_x,
                min_y,
                (max_x - min_x).max(1.0),
                (max_y - min_y).max(1.0),
            )
        };

        let is_group = shape.is_group
            || master.is_some_and(|m| m.is_group)
            || children_of.contains_key(&shape.id);

        let mut data = crate::edit::CellData::default();
        if !members.is_empty() {
            data.entries.push(("visioLayers".into(), members.into()));
        }
        data.entries
            .push(("visioShape".into(), shape.id.to_string()));
        if !shape.name.is_empty() {
            data.entries.push(("visioName".into(), shape.name.clone()));
        }

        let owner = self.records.shapes.len();
        self.records.shapes.push(VisioShape {
            parent: parent_owner,
            connections: Default::default(),
            route: None,
            group: is_group,
            id: Some(shape.id),
            layer,
            bounds,
            data,
            ink: Vec::new(),
            hidden: Vec::new(),
            source: self.default_layer,
        });

        let line_style_id = shape
            .line_style_id
            .or_else(|| master.and_then(|m| m.line_style_id));
        let fill_style_id = shape
            .fill_style_id
            .or_else(|| master.and_then(|m| m.fill_style_id));
        let text_style_id = shape
            .text_style_id
            .or_else(|| master.and_then(|m| m.text_style_id));

        let base_line = match master {
            Some(m) => shape.line.merged_over(&m.line),
            None => shape.line,
        };
        let eff_line = self.resolve_line_style(line_style_id, base_line);
        let stroke = build_vsd_stroke(&eff_line);

        let base_fill = match master {
            Some(m) => shape.fill.merged_over(&m.fill),
            None => shape.fill,
        };
        let eff_fill = self.resolve_fill_style(fill_style_id, base_fill);
        let fill = build_vsd_fill(&eff_fill, bounds);

        // Geometry sections (own or inherited from master)
        let (geoms, poly_map, geom_scale) = if !shape.geometries.is_empty() {
            (&shape.geometries, &shape.poly_data, (1.0, 1.0))
        } else if let Some(m) = master.filter(|m| !m.geometries.is_empty()) {
            let mw = m.xform.width.unwrap_or(w).abs();
            let mh = m.xform.height.unwrap_or(h).abs();
            let sx = if mw > 1e-6 { w / mw } else { 1.0 };
            let sy = if mh > 1e-6 { h / mh } else { 1.0 };
            (&m.geometries, &m.poly_data, (sx, sy))
        } else {
            (&shape.geometries, &shape.poly_data, (1.0, 1.0))
        };

        let start_items = self.items.len();
        let rounding_in = eff_line.rounding_in.unwrap_or(0.0).max(0.0);
        if is_1d && geoms.is_empty() {
            if let (Some(xf1d), Some(st)) = (xform_1d, stroke.clone()) {
                let p1 = holder_map.at((xf1d.begin_x.unwrap_or(0.0), xf1d.begin_y.unwrap_or(0.0)));
                let p2 = holder_map.at((xf1d.end_x.unwrap_or(1.0), xf1d.end_y.unwrap_or(0.0)));
                if p1.0.abs() <= REACH
                    && p1.1.abs() <= REACH
                    && p2.0.abs() <= REACH
                    && p2.1.abs() <= REACH
                {
                    self.items.push(Item::Connector {
                        points: vec![(p1.0 as f32, p1.1 as f32), (p2.0 as f32, p2.1 as f32)],
                        stroke: st,
                    });
                }
            }
        } else if !geoms.is_empty() {
            self.emit_geometries(
                geoms,
                poly_map,
                geom_scale,
                (w, h),
                rounding_in,
                shape_map,
                holder_map,
                is_1d,
                xform_1d,
                fill.clone(),
                stroke.clone(),
            );
        }

        // ForeignData (bitmap / metafile / OLE / ink)
        if let Some(fb) = shape
            .foreign
            .as_ref()
            .or_else(|| master.and_then(|m| m.foreign.as_ref()))
        {
            self.emit_foreign(fb, &shape.name, shape_map, scale_px, (w, h));
        }

        // Text
        let hide_text = shape
            .hide_text
            .or_else(|| master.and_then(|m| m.hide_text))
            .unwrap_or(false);
        if !hide_text {
            self.emit_text(
                shape,
                master,
                text_style_id,
                shape_map,
                scale_px,
                (w, h),
                is_1d,
                start_items,
            );
        }

        self.owners.resize(self.items.len(), owner);

        // Children of group (or inherited children of group master!)
        if let Some(cids) = children_of.get(&shape.id) {
            for &cid in cids {
                if let Some(&child) = by_id.get(&cid) {
                    self.lower_shape(
                        child,
                        by_id,
                        children_of,
                        shape_map,
                        scale_px,
                        Some(owner),
                        Some(layer),
                        depth + 1,
                    );
                }
            }
        } else if let Some(m) = master.filter(|m| !m.child_ids.is_empty())
            && let Some(mp) = shape.master_page
            && let Some(stencil_map) = self.model.stencils.get(&mp)
        {
            let stencil_refs: HashMap<u32, &VsdRawShape> =
                stencil_map.iter().map(|(&k, v)| (k, v)).collect();
            let mut stencil_children: HashMap<u32, Vec<u32>> = HashMap::new();
            for ms in stencil_map.values() {
                if !ms.child_ids.is_empty() {
                    stencil_children.insert(ms.id, ms.child_ids.clone());
                } else if let Some(p) = ms.parent {
                    stencil_children.entry(p).or_default().push(ms.id);
                }
            }
            for &cid in &m.child_ids {
                if let Some(&mchild) = stencil_refs.get(&cid) {
                    self.lower_shape(
                        mchild,
                        &stencil_refs,
                        &stencil_children,
                        shape_map,
                        scale_px,
                        Some(owner),
                        Some(layer),
                        depth + 1,
                    );
                }
            }
        }
        self.owners.resize(self.items.len(), owner);
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_geometries(
        &mut self,
        geoms: &[GeomSection],
        poly_map: &HashMap<u32, PolyData>,
        (sx, sy): (f64, f64),
        (w, h): (f64, f64),
        rounding_in: f64,
        shape_map: Affine,
        holder_map: Affine,
        is_1d: bool,
        xform_1d: Option<XForm1D>,
        fill: Option<Fill>,
        stroke: Option<Stroke>,
    ) {
        let _ = rounding_in;
        let map_pt = |pt: (f64, f64)| -> (f32, f32) {
            let p = shape_map.at((pt.0 * sx, pt.1 * sy));
            (p.0 as f32, p.1 as f32)
        };

        for g in geoms {
            if g.no_show || g.rows.is_empty() {
                continue;
            }
            let ordered_rows: Vec<&GeomRow> = if !g.order.is_empty() {
                let mut v = Vec::new();
                let mut seen = HashSet::new();
                for id in &g.order {
                    if let Some(r) = g.rows.get(id)
                        && seen.insert(*id)
                    {
                        v.push(r);
                    }
                }
                for (id, r) in &g.rows {
                    if seen.insert(*id) {
                        v.push(r);
                    }
                }
                v
            } else {
                g.rows.values().collect()
            };

            let mut pb = PathBuilder::new();
            let mut poly_pts: Vec<(f32, f32)> = Vec::new();
            let mut start_pt: Option<(f64, f64)> = None;
            let mut cur_pt = (0.0_f64, 0.0_f64);
            let mut closed = false;

            for row in ordered_rows {
                match *row {
                    GeomRow::MoveTo(x, y) => {
                        cur_pt = (x, y);
                        start_pt = Some(cur_pt);
                        let p = map_pt(cur_pt);
                        pb.move_to(p.0, p.1);
                        poly_pts.push(p);
                    }
                    GeomRow::LineTo(x, y)
                    | GeomRow::SplineStart(x, y)
                    | GeomRow::SplineKnot(x, y) => {
                        if start_pt.is_none() {
                            start_pt = Some((0.0, 0.0));
                            let p0 = map_pt((0.0, 0.0));
                            pb.move_to(p0.0, p0.1);
                            poly_pts.push(p0);
                        }
                        cur_pt = (x, y);
                        let p = map_pt(cur_pt);
                        pb.line_to(p.0, p.1);
                        poly_pts.push(p);
                        if let Some((sx0, sy0)) = start_pt
                            && (x - sx0).hypot(y - sy0) < 1e-4
                        {
                            closed = true;
                        }
                    }
                    GeomRow::ArcTo(x2, y2, bow) => {
                        if start_pt.is_none() {
                            start_pt = Some((0.0, 0.0));
                            let p0 = map_pt((0.0, 0.0));
                            pb.move_to(p0.0, p0.1);
                            poly_pts.push(p0);
                        }
                        for p in sample_circular_arc(cur_pt, (x2, y2), bow) {
                            let mp = map_pt(p);
                            pb.line_to(mp.0, mp.1);
                            poly_pts.push(mp);
                        }
                        cur_pt = (x2, y2);
                    }
                    GeomRow::EllipticalArcTo(x3, y3, x2, y2, _angle, _ecc) => {
                        if start_pt.is_none() {
                            start_pt = Some((0.0, 0.0));
                            let p0 = map_pt((0.0, 0.0));
                            pb.move_to(p0.0, p0.1);
                            poly_pts.push(p0);
                        }
                        // Smooth quadratic curve passing through midpoint (x2, y2) to (x3, y3).
                        let ctrl = (
                            2.0 * x2 - 0.5 * (cur_pt.0 + x3),
                            2.0 * y2 - 0.5 * (cur_pt.1 + y3),
                        );
                        let mc = map_pt(ctrl);
                        let me = map_pt((x3, y3));
                        pb.quad_to(mc.0, mc.1, me.0, me.1);
                        poly_pts.push(map_pt((x2, y2)));
                        poly_pts.push(me);
                        cur_pt = (x3, y3);
                    }
                    GeomRow::Ellipse(cx, cy, xl, yl, xt, yt) => {
                        let rx = (xl - cx).hypot(yl - cy);
                        let ry = (xt - cx).hypot(yt - cy);
                        let rot = (yl - cy).atan2(xl - cx) + std::f64::consts::PI;
                        let steps = 32;
                        for step in 0..=steps {
                            let t = (step as f64 / steps as f64) * std::f64::consts::TAU;
                            let (st, ct) = t.sin_cos();
                            let (sr, cr) = rot.sin_cos();
                            let px = cx + rx * ct * cr - ry * st * sr;
                            let py = cy + rx * ct * sr + ry * st * cr;
                            let mp = map_pt((px, py));
                            if step == 0 {
                                pb.move_to(mp.0, mp.1);
                            } else {
                                pb.line_to(mp.0, mp.1);
                            }
                            poly_pts.push(mp);
                        }
                        pb.close();
                        closed = true;
                    }
                    GeomRow::PolylineTo {
                        x,
                        y,
                        x_type,
                        y_type,
                        ref pts,
                        data_id,
                    } => {
                        if start_pt.is_none() {
                            start_pt = Some((0.0, 0.0));
                            let p0 = map_pt((0.0, 0.0));
                            pb.move_to(p0.0, p0.1);
                            poly_pts.push(p0);
                        }
                        let (xt, yt, list) = if let Some(did) = data_id
                            && let Some(pd) = poly_map.get(&did)
                        {
                            (pd.x_type, pd.y_type, pd.pts.as_slice())
                        } else {
                            (x_type, y_type, pts.as_slice())
                        };
                        for &(px, py) in list {
                            let lx = if xt == 0 { px * w } else { px };
                            let ly = if yt == 0 { py * h } else { py };
                            let mp = map_pt((lx, ly));
                            pb.line_to(mp.0, mp.1);
                            poly_pts.push(mp);
                        }
                        let end_p = map_pt((x, y));
                        pb.line_to(end_p.0, end_p.1);
                        poly_pts.push(end_p);
                        cur_pt = (x, y);
                    }
                    GeomRow::InfiniteLine(x1, y1, x2, y2) => {
                        let p1 = map_pt((x1, y1));
                        let p2 = map_pt((x2, y2));
                        if let Some(st) = stroke.clone()
                            && !g.no_line
                        {
                            self.items.push(Item::Connector {
                                points: vec![p1, p2],
                                stroke: Stroke {
                                    start_arrow: false,
                                    end_arrow: false,
                                    ..st
                                },
                            });
                        }
                    }
                }
            }

            let has_arrows = stroke
                .as_ref()
                .is_some_and(|s| s.start_arrow || s.end_arrow);
            if (is_1d || has_arrows) && !closed {
                if let Some(st) = stroke.clone()
                    && !g.no_line
                {
                    let pts = if poly_pts.len() >= 2 {
                        poly_pts
                    } else if let Some(xf1d) = xform_1d {
                        let p1 = holder_map
                            .at((xf1d.begin_x.unwrap_or(0.0), xf1d.begin_y.unwrap_or(0.0)));
                        let p2 =
                            holder_map.at((xf1d.end_x.unwrap_or(1.0), xf1d.end_y.unwrap_or(0.0)));
                        vec![(p1.0 as f32, p1.1 as f32), (p2.0 as f32, p2.1 as f32)]
                    } else {
                        Vec::new()
                    };
                    if pts.len() >= 2 {
                        self.items.push(Item::Connector {
                            points: pts,
                            stroke: st,
                        });
                    }
                }
                continue;
            }

            if closed {
                pb.close();
            }
            if let Some(path) = pb.finish() {
                let path_ok = path
                    .points()
                    .iter()
                    .all(|p| (p.x as f64).abs() <= REACH && (p.y as f64).abs() <= REACH);
                if path_ok {
                    let s_fill = (!g.no_fill && closed).then(|| fill.clone()).flatten();
                    let s_stroke = (!g.no_line).then(|| stroke.clone()).flatten();
                    if s_fill.is_some() || s_stroke.is_some() {
                        self.items.push(Item::Shape(Shape {
                            role: PresetPathFill::Normal,
                            rule: FillRule::EvenOdd,
                            path,
                            fill: s_fill,
                            stroke: s_stroke,
                        }));
                    }
                }
            }
        }
    }

    fn emit_foreign(
        &mut self,
        fb: &ForeignBlob,
        shape_name: &str,
        shape_map: Affine,
        scale_px: f64,
        (w, h): (f64, f64),
    ) {
        let iw = if fb.width > 0.0 { fb.width } else { w };
        let ih = if fb.height > 0.0 { fb.height } else { h };
        if iw <= 0.0 || ih <= 0.0 {
            return;
        }
        let photo = if fb.foreign_type == 1 && !fb.data.is_empty() {
            decode_vsd_bitmap(self.pictures, &fb.data)
        } else {
            None
        };
        if photo.is_none() {
            let part = match fb.foreign_type {
                2 => Part::Object,
                4 => Part::Ink,
                0 if fb.foreign_format == 4 => Part::Picture("EMF".into()),
                0 => Part::Picture("WMF".into()),
                1 => {
                    let fmt = match fb.foreign_format {
                        0 => "BMP",
                        2 => "JPEG",
                        3 => "GIF",
                        4 => "TIFF",
                        5 => "PNG",
                        _ => "",
                    };
                    Part::Picture(fmt.into())
                }
                _ => Part::Picture("EMF".into()),
            };
            self.note_unshown(part, shape_name);
        }

        let Some((tf, rect_box)) =
            frame_on_page(shape_map, scale_px, (fb.off_x, fb.off_y), (iw, ih), false)
        else {
            return;
        };
        let item = match photo {
            Some(screen) => {
                let Some(r) = usvg::tiny_skia_path::Rect::from_xywh(
                    rect_box.x, rect_box.y, rect_box.w, rect_box.h,
                ) else {
                    return;
                };
                Item::Shape(Shape {
                    role: PresetPathFill::Normal,
                    rule: FillRule::Winding,
                    path: PathBuilder::from_rect(r),
                    fill: Some(Fill::Photo(screen)),
                    stroke: None,
                })
            }
            None => Item::Placeholder {
                bounds: rect_box,
                reference: String::new(),
            },
        };
        if tf.is_identity() {
            self.items.push(item);
        } else {
            self.items.push(Item::Group {
                opacity: 1.0,
                transform: tf,
                clip: None,
                items: vec![item],
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_text(
        &mut self,
        shape: &VsdRawShape,
        master: Option<&VsdRawShape>,
        text_style_id: Option<u32>,
        shape_map: Affine,
        scale_px: f64,
        (w, h): (f64, f64),
        is_1d: bool,
        line_start_idx: usize,
    ) {
        let Some((raw_bytes, is_utf16)) = shape
            .raw_text
            .as_ref()
            .or_else(|| master.and_then(|m| m.raw_text.as_ref()))
        else {
            return;
        };

        let chars_src = if !shape.chars.is_empty() {
            (&shape.chars, &shape.char_order)
        } else if let Some(m) = master.filter(|m| !m.chars.is_empty()) {
            (&m.chars, &m.char_order)
        } else {
            (&shape.chars, &shape.char_order)
        };
        let ordered_chars = ordered_map_values(chars_src.0, chars_src.1);
        let default_char = ordered_chars
            .first()
            .copied()
            .cloned()
            .or_else(|| self.resolve_default_char(text_style_id))
            .unwrap_or_default();

        // Determine active 8-bit codepage for Visio v6 text from CharIX's fontID!
        let first_codepage = default_char
            .font_id
            .and_then(|fid| self.model.fonts.get(&(fid as u32)))
            .map(|f| f.codepage)
            .filter(|&cp| cp != 0)
            .unwrap_or_else(|| {
                if self.model.fonts.values().any(|f| f.codepage == 0xB2) {
                    0xB2
                } else {
                    0
                }
            });

        let mut text =
            decode_vsd_text_with_fields(raw_bytes, *is_utf16, first_codepage, shape, master);
        let trim_len = text.trim_end_matches(['\n', '\r']).len();
        text.truncate(trim_len);
        if text.trim().is_empty() {
            return;
        }
        let max_len = text.floor_char_boundary(4096);
        text.truncate(max_len);

        let paras_src = if !shape.paras.is_empty() {
            (&shape.paras, &shape.para_order)
        } else if let Some(m) = master.filter(|m| !m.paras.is_empty()) {
            (&m.paras, &m.para_order)
        } else {
            (&shape.paras, &shape.para_order)
        };
        let ordered_paras = ordered_map_values(paras_src.0, paras_src.1);
        let default_para = ordered_paras
            .first()
            .copied()
            .copied()
            .or_else(|| self.resolve_default_para(text_style_id))
            .unwrap_or_default();

        let base_tb = match master {
            Some(m) => shape.text_block.merged_over(&m.text_block),
            None => shape.text_block,
        };
        let eff_tb = self.resolve_text_block(text_style_id, base_tb);

        let align = match default_para.align.unwrap_or(1) {
            0 => Align::Left,
            2 => Align::Right,
            _ => Align::Center,
        };
        let anchor = match eff_tb.v_align.unwrap_or(1) {
            0 => Anchor::Top,
            2 => Anchor::Bottom,
            _ => Anchor::Middle,
        };
        let rtl = default_para
            .rtl
            .or(eff_tb.rtl)
            .or_else(|| crate::edit::label_rtl(None, &text).then_some(true));
        let font_size =
            (default_char.size_in.unwrap_or(12.0 / 72.0) * DPI).clamp(1.0, 512.0) as f32;
        let font_color = default_char.color.unwrap_or(INK);
        let font_name = default_char
            .font_id
            .and_then(|fid| self.model.fonts.get(&(fid as u32)))
            .map(|f| f.name.clone())
            .unwrap_or_default();

        let insets = match eff_tb.margins_in {
            Some([l, r, t, b]) => [
                (l.max(0.0) * scale_px) as f32,
                (t.max(0.0) * scale_px) as f32,
                (r.max(0.0) * scale_px) as f32,
                (b.max(0.0) * scale_px) as f32,
            ],
            None => [4.0, 2.0, 4.0, 2.0],
        };

        // Multi-run formatting if multiple CharIX rows exist
        let mut runs = Vec::new();
        if ordered_chars.len() > 1 {
            let char_indices: Vec<(usize, char)> = text.char_indices().collect();
            let mut cursor_chars = 0_usize;
            for ch_prop in &ordered_chars {
                let take = (ch_prop.char_count as usize).max(1);
                if cursor_chars >= char_indices.len() {
                    break;
                }
                let start_byte = char_indices[cursor_chars].0;
                let end_chars = (cursor_chars + take).min(char_indices.len());
                let end_byte = if end_chars < char_indices.len() {
                    char_indices[end_chars].0
                } else {
                    text.len()
                };
                if end_byte > start_byte {
                    runs.push(Run {
                        range: start_byte..end_byte,
                        bold: ch_prop.bold,
                        italic: ch_prop.italic,
                        underline: ch_prop.underline,
                        font: ch_prop
                            .font_id
                            .and_then(|fid| self.model.fonts.get(&(fid as u32)))
                            .map(|f| f.name.clone()),
                        size: ch_prop.size_in.map(|s| (s * DPI).clamp(1.0, 512.0) as f32),
                        color: ch_prop.color,
                        link: None,
                    });
                }
                cursor_chars = end_chars;
            }
        }

        // Text transform frame
        let txt_xf = shape.txt_xform.or_else(|| master.and_then(|m| m.txt_xform));
        let (tw, th, tpin_x, tpin_y, tloc_x, tloc_y, tangle) = match txt_xf {
            Some(tx) => {
                let tw = tx.width.unwrap_or(w).abs();
                let th = tx.height.unwrap_or(h).abs();
                (
                    tw,
                    th,
                    tx.pin_x.unwrap_or(w * 0.5),
                    tx.pin_y.unwrap_or(h * 0.5),
                    tx.loc_pin_x.unwrap_or(tw * 0.5),
                    tx.loc_pin_y.unwrap_or(th * 0.5),
                    tx.angle.unwrap_or(0.0),
                )
            }
            None => (w, h, w * 0.5, h * 0.5, w * 0.5, h * 0.5, 0.0),
        };
        let txt_map = shape_map.after(Affine::placed(
            (tpin_x, tpin_y),
            (tloc_x, tloc_y),
            tangle,
            (false, false),
        ));
        let least_in = f64::from(font_size) * 1.3 / scale_px;
        let (wide, high) = (tw.max(80.0 / scale_px).min(tw.max(1.0)), th.max(least_in));
        let y_off = match anchor {
            Anchor::Top => th - high,
            Anchor::Middle => (th - high) * 0.5,
            Anchor::Bottom => 0.0,
        };
        let Some((tf, bounds)) = frame_on_page(
            txt_map,
            scale_px,
            ((tw - wide) * 0.5, y_off),
            (wide, high),
            true,
        ) else {
            return;
        };

        let mut paragraphs = Vec::new();
        if ordered_paras.len() > 1 {
            let char_indices: Vec<(usize, char)> = text.char_indices().collect();
            let mut cursor = 0_usize;
            for pp in &ordered_paras {
                if cursor >= char_indices.len() {
                    break;
                }
                let start_byte = char_indices[cursor].0;
                let p_align = match pp.align.unwrap_or(1) {
                    0 => Align::Left,
                    2 => Align::Right,
                    _ => Align::Center,
                };
                let p_rtl = pp.rtl.or(rtl);
                if start_byte > 0 && (p_align != align || p_rtl != rtl) {
                    paragraphs.push(crate::Paragraph {
                        start: start_byte,
                        align: p_align,
                        rtl: p_rtl,
                    });
                }
                cursor = cursor.saturating_add((pp.char_count as usize).max(1));
            }
        }

        let mut tb = TextBox {
            runs,
            no_wrap: tw <= least_in,
            ellipsize: false,
            align,
            anchor,
            insets,
            font: font_name,
            bold: default_char.bold,
            italic: default_char.italic,
            underline: default_char.underline,
            eastern_digits: false,
            bounds,
            text,
            size: font_size,
            color: font_color,
            rtl,
            paragraphs,
            plain_ink: default_char.color.is_none(),
            halo: None,
            math: false,
        };
        tb.no_wrap |= tb.content_box().w <= 0.;
        tb.fit_lines();

        if is_1d && eff_tb.bg_filled.unwrap_or(true) {
            let room = crate::edit::letters(&tb, false);
            for item in &mut self.items[line_start_idx..] {
                if let Item::Connector { stroke, .. } = item {
                    stroke.gaps.push(room);
                }
            }
        }

        if tf.is_identity() {
            self.items.push(Item::Text(tb));
        } else {
            self.items.push(Item::Group {
                opacity: 1.0,
                transform: tf,
                clip: None,
                items: vec![Item::Text(tb)],
            });
        }
    }

    fn finish(mut self, page: &mut Page) {
        for (item, owner) in self.items.drain(..).zip(self.owners.drain(..)) {
            if let Some(shape) = self.records.shapes.get_mut(owner) {
                if !self.records.layers[shape.layer].visible {
                    shape.hidden.push(item);
                    continue;
                }
                shape.ink.push(page.items.len());
            }
            page.items.push(item);
        }
        page.visio = Some(Arc::new(self.records));
    }
}

fn ordered_map_values<'m, V>(map: &'m BTreeMap<u32, V>, order: &[u32]) -> Vec<&'m V> {
    if order.is_empty() {
        return map.values().collect();
    }
    let mut out = Vec::with_capacity(map.len());
    let mut seen = HashSet::new();
    for id in order {
        if let Some(v) = map.get(id)
            && seen.insert(*id)
        {
            out.push(v);
        }
    }
    for (id, v) in map {
        if seen.insert(*id) {
            out.push(v);
        }
    }
    out
}

fn decode_vsd_text_with_fields(
    raw: &[u8],
    is_utf16: bool,
    codepage: u8,
    shape: &VsdRawShape,
    master: Option<&VsdRawShape>,
) -> String {
    let field_strings: Vec<String> = shape
        .fields
        .values()
        .chain(
            master
                .filter(|_| shape.fields.is_empty())
                .into_iter()
                .flat_map(|m| m.fields.values()),
        )
        .map(|nid| {
            nid.and_then(|id| {
                shape
                    .names
                    .get(&id)
                    .or_else(|| master.and_then(|m| m.names.get(&id)))
            })
            .map(|(b, u16_flag)| decode_simple(b, *u16_flag, codepage))
            .unwrap_or_default()
        })
        .collect();
    let mut field_idx = 0_usize;

    let mut out = String::new();
    if is_utf16 {
        let mut units = Vec::with_capacity(raw.len() / 2);
        for pair in raw.as_chunks::<2>().0 {
            let u = u16::from_le_bytes(*pair);
            if u == 0 {
                break;
            }
            units.push(u);
        }
        for ch in char::decode_utf16(units) {
            let c = ch.unwrap_or('\u{FFFD}');
            match c {
                '\u{001E}' | '\u{FFFC}' => {
                    if let Some(val) = field_strings.get(field_idx) {
                        out.push_str(val);
                    }
                    field_idx += 1;
                }
                '\r' | '\u{2028}' | '\u{2029}' => out.push('\n'),
                c if (c as u32) < 0x20 && !matches!(c, '\n' | '\t') => {}
                c => out.push(c),
            }
        }
    } else {
        let table = if codepage == 0xB2 {
            &WINDOWS_1256
        } else {
            &WINDOWS_1252
        };
        for &b in raw {
            if b == 0 {
                break;
            }
            match b {
                0x1E => {
                    if let Some(val) = field_strings.get(field_idx) {
                        out.push_str(val);
                    }
                    field_idx += 1;
                }
                b'\r' => out.push('\n'),
                b if b < 0x20 && !matches!(b, b'\n' | b'\t') => {}
                b if b < 0x80 => out.push(b as char),
                b => out.push(table[(b - 0x80) as usize]),
            }
        }
    }
    out.replace("\n\n", "\n")
}

fn decode_simple(raw: &[u8], is_utf16: bool, codepage: u8) -> String {
    if is_utf16 {
        let mut units = Vec::with_capacity(raw.len() / 2);
        for pair in raw.as_chunks::<2>().0 {
            let u = u16::from_le_bytes(*pair);
            if u == 0 {
                break;
            }
            units.push(u);
        }
        return String::from_utf16_lossy(&units);
    }
    let table = if codepage == 0xB2 {
        &WINDOWS_1256
    } else {
        &WINDOWS_1252
    };
    let mut s = String::with_capacity(raw.len());
    for &b in raw {
        if b == 0 {
            break;
        }
        if b < 0x80 {
            s.push(b as char);
        } else {
            s.push(table[(b - 0x80) as usize]);
        }
    }
    s
}

fn build_vsd_stroke(lp: &LineProps) -> Option<Stroke> {
    let pattern = lp.pattern.unwrap_or(1);
    if pattern == 0 {
        return None;
    }
    let width = ((lp.width_in.unwrap_or(0.015625) * DPI) as f32).clamp(0.25, 512.0);
    let color = lp.color.unwrap_or(INK);
    let start_m = lp.start_marker.unwrap_or(0);
    let end_m = lp.end_marker.unwrap_or(0);
    let (start_kind, start_fill) = map_vsd_arrow(start_m);
    let (end_kind, end_fill) = map_vsd_arrow(end_m);
    let cap = match lp.cap.unwrap_or(0) {
        0 => LineCap::Round,
        2 => LineCap::Square,
        _ => LineCap::Butt,
    };
    let dash = match pattern {
        1 => Vec::new(),
        2 | 7 | 9 | 16 => vec![(width * 4.0).max(4.0), (width * 2.5).max(3.0)],
        3 | 10 | 17 => vec![width.max(1.5), (width * 2.5).max(3.0)],
        _ => vec![
            (width * 4.0).max(4.0),
            (width * 2.0).max(2.5),
            width.max(1.5),
            (width * 2.0).max(2.5),
        ],
    };
    Some(Stroke {
        color,
        width,
        cap,
        dash,
        start_arrow: start_m != 0,
        end_arrow: end_m != 0,
        start_kind,
        start_fill,
        end_kind,
        end_fill,
        ..Default::default()
    })
}

fn map_vsd_arrow(code: u8) -> (Arrow, bool) {
    match code {
        1..=3 | 12 | 15 => (Arrow::Open, false),
        10 | 20 => (Arrow::Oval, true),
        11 | 22 => (Arrow::Diamond, true),
        14 => (Arrow::Triangle, false),
        21 => (Arrow::Diamond, false),
        _ => (Arrow::Triangle, true),
    }
}

fn build_vsd_fill(fp: &FillProps, bounds: Box2) -> Option<Fill> {
    let pattern = fp.pattern.unwrap_or(1);
    if pattern == 0 {
        return None;
    }
    let fg = fp.fg.unwrap_or([255, 255, 255, 255]);
    let bg = fp.bg.unwrap_or([255, 255, 255, 255]);
    if pattern == 1 {
        return (fg[3] > 0).then_some(Fill::Solid(fg));
    }
    if let Some(tile) = hatch::visio(f64::from(pattern)) {
        return Some(Fill::Hatch {
            foreground: fg,
            background: bg,
            tile,
        });
    }
    if (25..=40).contains(&pattern) {
        let angle = match pattern {
            25 | 27 => 0.0,
            26 => 180.0,
            28 | 30 => 90.0,
            29 => 270.0,
            31 | 32 => 45.0,
            33 | 34 => 135.0,
            _ => 90.0,
        };
        if matches!(pattern, 36..=40) {
            return Some(Fill::Radial {
                center: bounds.center(),
                radius: bounds.w.max(bounds.h) * 0.5,
                stops: vec![(0.0, fg), (1.0, bg)],
            });
        }
        return Some(Fill::angled(bounds, angle, vec![(0.0, fg), (1.0, bg)]));
    }
    (fg[3] > 0).then_some(Fill::Solid(fg))
}

fn sample_circular_arc(p1: (f64, f64), p2: (f64, f64), bow: f64) -> Vec<(f64, f64)> {
    let (dx, dy) = (p2.0 - p1.0, p2.1 - p1.1);
    let chord = dx.hypot(dy);
    if chord < 1e-6 || bow.abs() < 1e-6 {
        return vec![p2];
    }
    let radius = (chord * chord) / (8.0 * bow.abs()) + bow.abs() * 0.5;
    let dist_to_center = radius - bow.abs();
    let sign = if bow > 0.0 { -1.0 } else { 1.0 };
    let nx = (-dy / chord) * sign;
    let ny = (dx / chord) * sign;
    let cx = (p1.0 + p2.0) * 0.5 + nx * dist_to_center;
    let cy = (p1.1 + p2.1) * 0.5 + ny * dist_to_center;
    let a1 = (p1.1 - cy).atan2(p1.0 - cx);
    let a2 = (p2.1 - cy).atan2(p2.0 - cx);
    let mut sweep = a2 - a1;
    if bow > 0.0 && sweep > 0.0 {
        sweep -= std::f64::consts::TAU;
    } else if bow < 0.0 && sweep < 0.0 {
        sweep += std::f64::consts::TAU;
    }
    let steps = 16;
    let mut pts = Vec::with_capacity(steps);
    for i in 1..=steps {
        let t = a1 + sweep * (i as f64 / steps as f64);
        pts.push((cx + radius * t.cos(), cy + radius * t.sin()));
    }
    pts
}

fn frame_on_page(
    map: Affine,
    scale_px: f64,
    (x, y): (f64, f64),
    (w, h): (f64, f64),
    writing: bool,
) -> Option<(Transform, Box2)> {
    let (wide, high) = (w * scale_px, h * scale_px);
    if wide <= 0.0 || high <= 0.0 {
        return None;
    }
    let mut m = map.after(Affine {
        a: 1.0 / scale_px,
        b: 0.0,
        c: 0.0,
        d: -1.0 / scale_px,
        e: x,
        f: y + h,
    });
    if writing && m.a * m.d < m.b * m.c {
        m = m.after(Affine {
            a: -1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: wide,
            f: 0.0,
        });
    }
    let corners = [(0.0, 0.0), (wide, 0.0), (0.0, high), (wide, high)];
    if !corners.iter().all(|&p| {
        let q = m.at(p);
        q.0.abs() <= REACH && q.1.abs() <= REACH
    }) {
        return None;
    }
    let near = |a: f64, b: f64| (a - b).abs() < 1e-7;
    if near(m.a, 1.0) && near(m.b, 0.0) && near(m.c, 0.0) && near(m.d, 1.0) {
        Some((
            Transform::identity(),
            Box2::new(m.e as f32, m.f as f32, wide as f32, high as f32),
        ))
    } else {
        Some((
            Transform::from_row(
                m.a as f32, m.b as f32, m.c as f32, m.d as f32, m.e as f32, m.f as f32,
            ),
            Box2::new(0.0, 0.0, wide as f32, high as f32),
        ))
    }
}

fn decode_vsd_bitmap(budget: &mut Budget, raw: &[u8]) -> Option<Arc<crate::ScreenPhoto>> {
    let (mime, payload) = if raw.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("data:image/png", raw.to_vec())
    } else if raw.starts_with(b"\xFF\xD8\xFF") {
        ("data:image/jpeg", raw.to_vec())
    } else if raw.starts_with(b"GIF87a") || raw.starts_with(b"GIF89a") {
        ("data:image/gif", raw.to_vec())
    } else if raw.starts_with(b"BM") {
        ("data:image/bmp", raw.to_vec())
    } else if raw.len() >= 40 && u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) == 40 {
        // Synthesize 14-byte BITMAPFILEHEADER for raw Windows BITMAPINFOHEADER DIB!
        let bpp = u16::from_le_bytes([raw[14], raw[15]]) as usize;
        let clr_used = u32::from_le_bytes([raw[32], raw[33], raw[34], raw[35]]) as usize;
        let palette_entries = if clr_used > 0 {
            clr_used
        } else if bpp <= 8 {
            1_usize << bpp
        } else {
            0
        };
        let pixel_offset = (14 + 40 + palette_entries * 4) as u32;
        let total_size = (14 + raw.len()) as u32;
        let mut bmp = Vec::with_capacity(14 + raw.len());
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&total_size.to_le_bytes());
        bmp.extend_from_slice(&0_u32.to_le_bytes());
        bmp.extend_from_slice(&pixel_offset.to_le_bytes());
        bmp.extend_from_slice(raw);
        ("data:image/bmp", bmp)
    } else {
        return None;
    };

    match budget.raster(mime, payload).ok()? {
        Content::Raster { screen, .. } => Some(screen),
        _ => None,
    }
}
