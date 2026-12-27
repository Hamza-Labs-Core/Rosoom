// SPDX-License-Identifier: MPL-2.0
//! Legacy binary Visio (`.vsd`, OLE2/CFB + Visio v6 & v11 chunk/pointer format)
//! TDD and adversarial/fuzz-hardening tests (`Closes #126`).
use rosoom_core::{
    Align, Box2, Fill, Item, Part,
    edit::{DiagramSession, Port},
    parse, visio_has_macros,
    write::write_drawio,
};

// --- Minimal deterministic OLE2 / Compound File Binary v3 builder for tests ---

const ENDOFCHAIN: u32 = 0xFFFF_FFFE;
const FREESECT: u32 = 0xFFFF_FFFF;
const FATSECT: u32 = 0xFFFF_FFFD;

fn build_cfb_v3(streams: &[(&str, bool, &[u8])]) -> Vec<u8> {
    // Sector size = 512. To keep test builder simple and exercise both regular FAT
    // (>= 4096 bytes) and MiniFAT (< 4096 bytes), we pad regular streams or store
    // small streams in the Root Entry's mini-stream!
    let sector_size = 512_usize;
    let mini_cutoff = 4096_usize;

    let mut mini_stream = Vec::<u8>::new();
    let mut mini_fat = Vec::<u32>::new();
    let mut data_sectors = Vec::<[u8; 512]>::new();
    let mut fat = Vec::<u32>::new();

    let alloc_regular = |payload: &[u8], sectors: &mut Vec<[u8; 512]>, fat: &mut Vec<u32>| -> u32 {
        if payload.is_empty() {
            return ENDOFCHAIN;
        }
        let count = payload.len().div_ceil(512);
        let first = sectors.len() as u32;
        for i in 0..count {
            let mut block = [0_u8; 512];
            let slice = &payload[i * 512..((i + 1) * 512).min(payload.len())];
            block[..slice.len()].copy_from_slice(slice);
            sectors.push(block);
            let next = if i + 1 < count {
                first + (i as u32) + 1
            } else {
                ENDOFCHAIN
            };
            fat.push(next);
        }
        first
    };

    // Entry 0 is Root Entry; entries 1..=streams.len() are children linked in a simple right-leaning tree.
    struct DirInfo {
        name: String,
        obj_type: u8,
        start_sect: u32,
        size: usize,
    }
    let mut dirs = Vec::<DirInfo>::new();

    for &(name, is_storage, data) in streams {
        if is_storage {
            dirs.push(DirInfo {
                name: name.into(),
                obj_type: 1,
                start_sect: 0,
                size: 0,
            });
        } else if data.len() < mini_cutoff && !data.is_empty() {
            let count = data.len().div_ceil(64);
            let first_mini = mini_fat.len() as u32;
            for i in 0..count {
                let start = mini_stream.len();
                mini_stream.resize(start + 64, 0);
                let slice = &data[i * 64..((i + 1) * 64).min(data.len())];
                mini_stream[start..start + slice.len()].copy_from_slice(slice);
                let next = if i + 1 < count {
                    first_mini + (i as u32) + 1
                } else {
                    ENDOFCHAIN
                };
                mini_fat.push(next);
            }
            dirs.push(DirInfo {
                name: name.into(),
                obj_type: 2,
                start_sect: first_mini,
                size: data.len(),
            });
        } else {
            let start_sect = alloc_regular(data, &mut data_sectors, &mut fat);
            dirs.push(DirInfo {
                name: name.into(),
                obj_type: 2,
                start_sect,
                size: data.len(),
            });
        }
    }

    let root_start = alloc_regular(&mini_stream, &mut data_sectors, &mut fat);
    let root_size = mini_stream.len();

    let (minifat_start, minifat_count) = if mini_fat.is_empty() {
        (ENDOFCHAIN, 0_u32)
    } else {
        let mut mf_bytes = Vec::with_capacity(mini_fat.len() * 4);
        for &entry in &mini_fat {
            mf_bytes.extend_from_slice(&entry.to_le_bytes());
        }
        while !mf_bytes.len().is_multiple_of(512) {
            mf_bytes.extend_from_slice(&FREESECT.to_le_bytes());
        }
        let cnt = (mf_bytes.len() / 512) as u32;
        let st = alloc_regular(&mf_bytes, &mut data_sectors, &mut fat);
        (st, cnt)
    };

    // Build directory entries (128 bytes each, 4 per 512-byte sector).
    let total_entries = 1 + dirs.len();
    let padded_entries = total_entries.next_multiple_of(4);
    let mut dir_bytes = vec![0_u8; padded_entries * 128];

    let write_dir = |buf: &mut [u8],
                     name: &str,
                     obj_type: u8,
                     left: u32,
                     right: u32,
                     child: u32,
                     start_sect: u32,
                     size: usize| {
        let mut utf16: Vec<u16> = name.encode_utf16().take(31).collect();
        utf16.push(0);
        for (i, &u) in utf16.iter().enumerate() {
            buf[i * 2..i * 2 + 2].copy_from_slice(&u.to_le_bytes());
        }
        let name_len = (utf16.len() * 2) as u16;
        buf[64..66].copy_from_slice(&name_len.to_le_bytes());
        buf[66] = obj_type;
        buf[67] = 1; // black node
        buf[68..72].copy_from_slice(&left.to_le_bytes());
        buf[72..76].copy_from_slice(&right.to_le_bytes());
        buf[76..80].copy_from_slice(&child.to_le_bytes());
        buf[116..120].copy_from_slice(&start_sect.to_le_bytes());
        buf[120..128].copy_from_slice(&(size as u64).to_le_bytes());
    };

    let first_child = if dirs.is_empty() { FREESECT } else { 1 };
    write_dir(
        &mut dir_bytes[0..128],
        "Root Entry",
        5,
        FREESECT,
        FREESECT,
        first_child,
        root_start,
        root_size,
    );
    for (idx, d) in dirs.iter().enumerate() {
        let entry_idx = idx + 1;
        let right = if idx + 1 < dirs.len() {
            (entry_idx + 1) as u32
        } else {
            FREESECT
        };
        write_dir(
            &mut dir_bytes[entry_idx * 128..(entry_idx + 1) * 128],
            &d.name,
            d.obj_type,
            FREESECT,
            right,
            FREESECT,
            d.start_sect,
            d.size,
        );
    }

    let dir_start = alloc_regular(&dir_bytes, &mut data_sectors, &mut fat);

    // Reserve FAT sectors themselves (up to 109 FAT sectors in header DIFAT).
    let fat_sectors_needed = (fat.len() + 128).div_ceil(128);
    let fat_first = data_sectors.len() as u32;
    for _ in 0..fat_sectors_needed {
        fat.push(FATSECT);
    }
    let mut fat_bytes = Vec::with_capacity(fat_sectors_needed * 512);
    for &entry in &fat {
        fat_bytes.extend_from_slice(&entry.to_le_bytes());
    }
    while fat_bytes.len() < fat_sectors_needed * 512 {
        fat_bytes.extend_from_slice(&FREESECT.to_le_bytes());
    }
    for chunk in fat_bytes.as_chunks::<512>().0 {
        data_sectors.push(*chunk);
    }

    // 512-byte CFB header
    let mut header = [0_u8; 512];
    header[0..8].copy_from_slice(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1");
    header[0x18..0x1A].copy_from_slice(&0x003E_u16.to_le_bytes()); // minor version
    header[0x1A..0x1C].copy_from_slice(&0x0003_u16.to_le_bytes()); // major version 3
    header[0x1C..0x1E].copy_from_slice(&0xFFFE_u16.to_le_bytes()); // little-endian
    header[0x1E..0x20].copy_from_slice(&9_u16.to_le_bytes()); // sector shift = 9 (512)
    header[0x20..0x22].copy_from_slice(&6_u16.to_le_bytes()); // mini sector shift = 6 (64)
    header[0x2C..0x30].copy_from_slice(&(fat_sectors_needed as u32).to_le_bytes());
    header[0x30..0x34].copy_from_slice(&dir_start.to_le_bytes());
    header[0x38..0x3C].copy_from_slice(&(mini_cutoff as u32).to_le_bytes());
    header[0x3C..0x40].copy_from_slice(&minifat_start.to_le_bytes());
    header[0x40..0x44].copy_from_slice(&minifat_count.to_le_bytes());
    header[0x44..0x48].copy_from_slice(&ENDOFCHAIN.to_le_bytes()); // no extra DIFAT sectors
    header[0x48..0x4C].copy_from_slice(&0_u32.to_le_bytes());
    for i in 0..109 {
        let val = if i < fat_sectors_needed {
            fat_first + i as u32
        } else {
            FREESECT
        };
        header[0x4C + i * 4..0x4C + (i + 1) * 4].copy_from_slice(&val.to_le_bytes());
    }

    let mut out = Vec::with_capacity((1 + data_sectors.len()) * sector_size);
    out.extend_from_slice(&header);
    for sect in &data_sectors {
        out.extend_from_slice(sect);
    }
    out
}

// --- Binary Visio (v6 & v11) stream & LZSS builder helpers for tests ---

fn lzss_compress_literals(raw: &[u8]) -> Vec<u8> {
    // Valid Visio LZSS compressed stream with 4-byte header shift (once decompressed)
    // using all-literal 0xFF flag bytes (8 literal bytes per flag byte).
    let mut with_shift = vec![0_u8; 4];
    with_shift.extend_from_slice(raw);
    let mut out = Vec::new();
    let mut i = 0;
    while i < with_shift.len() {
        let take = (with_shift.len() - i).min(8);
        let flag = if take == 8 {
            0xFF_u8
        } else {
            (1_u8 << take) - 1
        };
        out.push(flag);
        out.extend_from_slice(&with_shift[i..i + take]);
        i += take;
    }
    out
}

#[derive(Clone, Copy)]
struct VsdPtr {
    ptr_type: u32,
    offset: u32,
    length: u32,
    format: u16,
}

fn write_ptr(out: &mut Vec<u8>, p: VsdPtr) {
    out.extend_from_slice(&p.ptr_type.to_le_bytes());
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(&p.offset.to_le_bytes());
    out.extend_from_slice(&p.length.to_le_bytes());
    out.extend_from_slice(&p.format.to_le_bytes());
}

fn build_pointer_stream(blob_prefix: &[u8], pointers: &[(u32, VsdPtr)]) -> Vec<u8> {
    // Uncompressed pointer-bearing stream:
    // [0..4]: sub_offset = 4 + blob_prefix.len()
    // [4..4 + blob_prefix.len()]: blob_prefix
    // [sub_offset - 4 ..]: Wait! VSDParser::readPointerInfo seeks to `shift`, reads `offset`,
    // and seeks to `offset + shift - 4`! So when `shift == 0`, `offset = 4 + 4 + blob_prefix.len()`
    // so `offset - 4 = 4 + blob_prefix.len()`!
    let mut out = Vec::new();
    let sub_offset = (8 + blob_prefix.len()) as u32;
    out.extend_from_slice(&sub_offset.to_le_bytes());
    out.extend_from_slice(blob_prefix);

    let max_idx = pointers
        .iter()
        .map(|(idx, _)| *idx as usize + 1)
        .max()
        .unwrap_or(0);
    let order: Vec<u32> = pointers.iter().map(|(idx, _)| *idx).collect();
    let list_size = if order.len() > 1 {
        order.len() as u32
    } else {
        0
    };
    out.extend_from_slice(&list_size.to_le_bytes());
    out.extend_from_slice(&(max_idx as i32).to_le_bytes());
    out.extend_from_slice(&0_u32.to_le_bytes());

    let mut table = vec![
        VsdPtr {
            ptr_type: 0,
            offset: 0,
            length: 0,
            format: 0,
        };
        max_idx
    ];
    for &(idx, ptr) in pointers {
        table[idx as usize] = ptr;
    }
    for p in table {
        write_ptr(&mut out, p);
    }
    if list_size > 1 {
        for idx in order {
            out.extend_from_slice(&idx.to_le_bytes());
        }
    }
    out
}

fn push_chunk_v11(
    out: &mut Vec<u8>,
    chunk_type: u32,
    id: u32,
    list: u32,
    level: u16,
    unknown: u8,
    body: &[u8],
) {
    out.extend_from_slice(&chunk_type.to_le_bytes());
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&list.to_le_bytes());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&level.to_le_bytes());
    out.push(unknown);
    out.extend_from_slice(body);

    // Match VSDParser::getChunkHeader v11 trailer computation so next chunk aligns cleanly!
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
        || (level == 2 && unknown == 0x54 && chunk_type == 0xaa)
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
    if matches!(chunk_type, 0x1f | 0xc9 | 0x2d | 0xd1) {
        trailer = 0;
    }
    out.resize(out.len() + trailer, 0);
}

fn push_chunk_v6(out: &mut Vec<u8>, chunk_type: u32, id: u32, list: u32, level: u16, body: &[u8]) {
    out.extend_from_slice(&chunk_type.to_le_bytes());
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&list.to_le_bytes());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&level.to_le_bytes());
    out.push(0x54);
    out.extend_from_slice(body);
    let mut trailer = if list != 0 || matches!(chunk_type, 0x64..=0x73 | 0x76 | 0x2c | 0x0d) {
        8_usize
    } else {
        0_usize
    };
    if matches!(chunk_type, 0x1f | 0xc9) {
        trailer = 0;
    }
    out.resize(out.len() + trailer, 0);
}

fn push_unit_f64(buf: &mut Vec<u8>, v: f64) {
    buf.push(65); // CELL_TYPE_Inches / standard unit byte
    buf.extend_from_slice(&v.to_le_bytes());
}

fn utf16le_bytes(s: &str) -> Vec<u8> {
    let mut b = Vec::new();
    for u in s.encode_utf16() {
        b.extend_from_slice(&u.to_le_bytes());
    }
    b
}

#[derive(Default)]
struct VsdStreamArena {
    buf: Vec<u8>,
}

impl VsdStreamArena {
    fn new(version: u8) -> Self {
        let mut buf = vec![0_u8; 0x40];
        buf[..21].copy_from_slice(b"Visio (TM) Drawing\r\n\0");
        buf[0x1A] = version;
        Self { buf }
    }

    fn push_raw(&mut self, ptr_type: u32, format_hi: u16, flags: u16, data: &[u8]) -> VsdPtr {
        let offset = self.buf.len() as u32;
        self.buf.extend_from_slice(data);
        VsdPtr {
            ptr_type,
            offset,
            length: data.len() as u32,
            format: (format_hi << 4) | flags,
        }
    }

    fn push_compressed(
        &mut self,
        ptr_type: u32,
        format_hi: u16,
        flags: u16,
        data: &[u8],
    ) -> VsdPtr {
        let comp = lzss_compress_literals(data);
        let offset = self.buf.len() as u32;
        self.buf.extend_from_slice(&comp);
        VsdPtr {
            ptr_type,
            offset,
            length: comp.len() as u32,
            format: (format_hi << 4) | flags | 0x2,
        }
    }

    fn finish(mut self, trailer: VsdPtr) -> Vec<u8> {
        let mut p = Vec::with_capacity(18);
        write_ptr(&mut p, trailer);
        self.buf[0x24..0x36].copy_from_slice(&p);
        self.buf
    }
}

#[test]
fn vsd_v11_imports_pages_layers_masters_shapes_1d_glue_lzss_and_arabic_utf16_into_editable_drawio()
{
    let mut arena = VsdStreamArena::new(11);

    // 1. Colors palette stream (0x16, blob format 0x4)
    let mut colors = vec![0, 0, 2, 0];
    colors.extend_from_slice(&[255, 255, 255, 0]);
    colors.extend_from_slice(&[14, 116, 144, 0]);
    let colors_ptr = arena.push_raw(0x16, 0x4, 0, &colors);

    // 2. NameList2 (0x32) + NameIDX123 (0x34) for Arabic page title "مخطط الشبكة"
    let mut name_chunks = Vec::new();
    let mut name_body = vec![1, 0, 0, 0];
    name_body.extend_from_slice(&utf16le_bytes("مخطط الشبكة"));
    name_body.extend_from_slice(&[0, 0]);
    push_chunk_v11(&mut name_chunks, 0x33, 1, 0, 0, 0x54, &name_body);
    let namelist_ptr = arena.push_compressed(0x32, 0x8, 0, &name_chunks);

    // NameIDX123 maps nameId=1 -> page idx=0
    let mut name_idx_body = Vec::new();
    name_idx_body.extend_from_slice(&1_u32.to_le_bytes());
    name_idx_body.extend_from_slice(&0_u32.to_le_bytes());
    let name_idx_ptr = arena.push_raw(0x34, 0x4, 0, &name_idx_body);

    // 3. Stencils (0x1d) -> StencilPage (0x1e, master 1) -> ShapeShape (0x48, master shape 5)
    let mut master_shape_chunks = Vec::new();
    {
        let mut sh = vec![0_u8; 10];
        sh.extend_from_slice(&0_u32.to_le_bytes()); // parent
        sh.extend_from_slice(&[0; 4]);
        sh.extend_from_slice(&u32::MAX.to_le_bytes()); // masterPage
        sh.extend_from_slice(&[0; 4]);
        sh.extend_from_slice(&u32::MAX.to_le_bytes()); // masterShape
        sh.extend_from_slice(&[0; 4]);
        sh.extend_from_slice(&u32::MAX.to_le_bytes()); // fillStyle
        sh.extend_from_slice(&[0; 4]);
        sh.extend_from_slice(&u32::MAX.to_le_bytes()); // lineStyle
        sh.extend_from_slice(&[0; 4]);
        sh.extend_from_slice(&u32::MAX.to_le_bytes()); // textStyle
        push_chunk_v11(&mut master_shape_chunks, 0x48, 5, 0, 1, 0x54, &sh);

        let mut xf = Vec::new();
        for v in [1.0, 0.5, 2.0, 1.0, 1.0, 0.5, 0.0] {
            push_unit_f64(&mut xf, v);
        }
        xf.extend_from_slice(&[0, 0]);
        push_chunk_v11(&mut master_shape_chunks, 0x9b, 0, 0, 2, 0x54, &xf);

        // FillAndShadow: #CFFAFE foreground (alpha byte = 0 = opaque!), pattern = 1 (solid)
        let mut fill = Vec::new();
        fill.push(0);
        fill.extend_from_slice(&[0xCF, 0xFA, 0xFE, 0]);
        fill.push(0);
        fill.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0]);
        fill.push(1); // solid
        fill.push(0);
        fill.extend_from_slice(&[0, 0, 0, 0]);
        fill.push(0);
        fill.extend_from_slice(&[0, 0, 0, 0]);
        fill.push(0); // no shadow
        fill.extend_from_slice(&[0, 0]);
        fill.extend_from_slice(&0.0_f64.to_le_bytes());
        fill.push(0);
        fill.extend_from_slice(&0.0_f64.to_le_bytes());
        push_chunk_v11(&mut master_shape_chunks, 0x86, 0, 0, 2, 0x54, &fill);

        // Line: 2px = 2/96 in, #0E7490, pattern = 1
        let mut line = Vec::new();
        push_unit_f64(&mut line, 2.0 / 96.0);
        line.push(0);
        line.extend_from_slice(&[0x0E, 0x74, 0x90, 0]);
        line.push(1);
        push_unit_f64(&mut line, 0.0);
        line.push(0);
        line.extend_from_slice(&[0, 0, 0]);
        push_chunk_v11(&mut master_shape_chunks, 0x85, 0, 0, 2, 0x54, &line);

        // GeomList (0x6c) + Geometry (0x89) + box rows (0x8a, 0x8b)
        push_chunk_v11(&mut master_shape_chunks, 0x6c, 0, 0, 2, 0x54, &[]);
        push_chunk_v11(&mut master_shape_chunks, 0x89, 0, 0, 2, 0x54, &[0]);
        for (rtype, row_id, (rx, ry)) in [
            (0x8a_u32, 1_u32, (0.0, 0.0)),
            (0x8b, 2, (2.0, 0.0)),
            (0x8b, 3, (2.0, 1.0)),
            (0x8b, 4, (0.0, 1.0)),
            (0x8b, 5, (0.0, 0.0)),
        ] {
            let mut r = Vec::new();
            push_unit_f64(&mut r, rx);
            push_unit_f64(&mut r, ry);
            push_chunk_v11(&mut master_shape_chunks, rtype, row_id, 0, 3, 0x50, &r);
        }
    }
    let master_shape_ptr = arena.push_compressed(0x48, 0x8, 0, &master_shape_chunks);
    let stencil_page_stream = build_pointer_stream(&[0; 8], &[(5, master_shape_ptr)]);
    let stencil_page_ptr = arena.push_raw(0x1e, 0x5, 0, &stencil_page_stream);
    let stencils_stream = build_pointer_stream(&[], &[(1, stencil_page_ptr)]);
    let stencils_ptr = arena.push_raw(0x1d, 0x5, 0, &stencils_stream);

    // 4. Foreground Page (0x15): PageSheet (10" x 7.5" + 1 visible layer), Shape 10 (instantiating Master 1,5 with Arabic text), Shape 11 (2D box), Shape 12 (1D connector glued 10 -> 11), plus an unknown chunk 0xFE reported honestly!
    let mut page_sheet_chunks = Vec::new();
    {
        push_chunk_v11(&mut page_sheet_chunks, 0x46, 0, 0, 1, 0x54, &[]);
        let mut props = Vec::new();
        push_unit_f64(&mut props, 10.0); // width = 960 px
        push_unit_f64(&mut props, 7.5); // height = 720 px
        push_unit_f64(&mut props, 0.0);
        push_unit_f64(&mut props, 0.0);
        push_unit_f64(&mut props, 1.0); // pageScale
        props.push(65);
        props.extend_from_slice(&1.0_f64.to_le_bytes()); // drawingScale
        push_chunk_v11(&mut page_sheet_chunks, 0x92, 0, 0, 2, 0x54, &props);

        // Layer 0: visible = 1, printable = 1
        push_chunk_v11(&mut page_sheet_chunks, 0x6f, 0, 0, 2, 0x54, &[]);
        let mut layer0 = vec![0_u8; 8];
        layer0.push(0xFF);
        layer0.extend_from_slice(&[0; 4]);
        layer0.push(0);
        layer0.push(1); // visible
        layer0.push(1); // printable
        push_chunk_v11(&mut page_sheet_chunks, 0xa8, 0, 0, 3, 0x50, &layer0);
    }
    let page_sheet_ptr = arena.push_raw(0x46, 0x8, 0, &page_sheet_chunks);

    let make_instance_shape =
        |shape_id: u32, pin_x: f64, pin_y: f64, label_ar: &str, with_unknown: bool| -> Vec<u8> {
            let mut ch = Vec::new();
            let mut sh = vec![0_u8; 10];
            sh.extend_from_slice(&0_u32.to_le_bytes()); // parent
            sh.extend_from_slice(&[0; 4]);
            sh.extend_from_slice(&1_u32.to_le_bytes()); // masterPage = 1
            sh.extend_from_slice(&[0; 4]);
            sh.extend_from_slice(&5_u32.to_le_bytes()); // masterShape = 5
            sh.extend_from_slice(&[0; 4]);
            sh.extend_from_slice(&u32::MAX.to_le_bytes());
            sh.extend_from_slice(&[0; 4]);
            sh.extend_from_slice(&u32::MAX.to_le_bytes());
            sh.extend_from_slice(&[0; 4]);
            sh.extend_from_slice(&u32::MAX.to_le_bytes());
            push_chunk_v11(&mut ch, 0x48, shape_id, 0, 1, 0x54, &sh);

            let mut xf = Vec::new();
            for v in [pin_x, pin_y, 2.0, 1.0, 1.0, 0.5, 0.0] {
                push_unit_f64(&mut xf, v);
            }
            xf.extend_from_slice(&[0, 0]);
            push_chunk_v11(&mut ch, 0x9b, 0, 0, 2, 0x54, &xf);

            // LayerMembership "0"
            let mut lm = vec![0_u8; 13];
            lm.push(1);
            lm.extend_from_slice(&utf16le_bytes("0"));
            push_chunk_v11(&mut ch, 0xa7, 0, 0, 2, 0x54, &lm);

            // Arabic UTF-16LE Text + RTL ParaIX
            let mut txt = vec![0_u8; 8];
            txt.extend_from_slice(&utf16le_bytes(label_ar));
            push_chunk_v11(&mut ch, 0x0e, 0, 0, 2, 0x54, &txt);

            push_chunk_v11(&mut ch, 0x6a, 0, 0, 2, 0x54, &[]);
            let mut para = Vec::new();
            para.extend_from_slice(&0_u32.to_le_bytes()); // charCount
            for _ in 0..6 {
                push_unit_f64(&mut para, 0.0);
            }
            para.push(2); // Right align
            para.push(0); // no bullet
            para.extend_from_slice(&[0; 4]);
            para.extend_from_slice(&0_u16.to_le_bytes());
            para.extend_from_slice(&[0; 2]);
            para.extend_from_slice(&0.0_f64.to_le_bytes());
            para.push(0);
            para.extend_from_slice(&0.0_f64.to_le_bytes());
            para.extend_from_slice(&1_u32.to_le_bytes()); // flags & 1 == RTL!
            para.extend_from_slice(&[0; 34]);
            push_chunk_v11(&mut ch, 0x95, 0, 0, 3, 0x50, &para);

            if with_unknown {
                push_chunk_v11(&mut ch, 0xFE, 0, 0, 2, 0x54, &[1, 2, 3, 4]);
            }
            ch
        };

    let s10_ptr = arena.push_compressed(
        0x48,
        0x8,
        0,
        &make_instance_shape(10, 2.0, 5.5, "خادم التطبيق", true),
    );
    let s11_ptr = arena.push_compressed(
        0x48,
        0x8,
        0,
        &make_instance_shape(11, 7.0, 5.5, "قاعدة البيانات", false),
    );

    // 1D Connector Shape 12 glued from Shape 10 -> Shape 11 via VSD_MISC dynamic glue blocks!
    let mut s12_chunks = Vec::new();
    {
        let mut sh = vec![0_u8; 10];
        sh.extend_from_slice(&0_u32.to_le_bytes());
        for _ in 0..5 {
            sh.extend_from_slice(&[0; 4]);
            sh.extend_from_slice(&u32::MAX.to_le_bytes());
        }
        push_chunk_v11(&mut s12_chunks, 0x48, 12, 0, 1, 0x54, &sh);

        let mut xf1d = Vec::new();
        for v in [3.0, 5.5, 6.0, 5.5] {
            push_unit_f64(&mut xf1d, v);
        }
        push_chunk_v11(&mut s12_chunks, 0x9d, 0, 0, 2, 0x54, &xf1d);

        let mut line = Vec::new();
        push_unit_f64(&mut line, 2.0 / 96.0);
        line.push(0);
        line.extend_from_slice(&[0x0E, 0x74, 0x90, 0]);
        line.push(2); // dashed!
        push_unit_f64(&mut line, 0.0);
        line.push(0);
        line.extend_from_slice(&[0, 5, 0]); // end_marker = 5 (arrow!)
        push_chunk_v11(&mut s12_chunks, 0x85, 0, 0, 2, 0x54, &line);

        // VSD_MISC (0xa4): 45-byte v11 header + two glue blocks pointing to shape 10 and shape 11!
        let mut misc = vec![0_u8; 45];
        for target_id in [10_u32, 11_u32] {
            let mut blk = Vec::new();
            blk.extend_from_slice(&20_u32.to_le_bytes()); // block length
            blk.push(2); // blockType == 2
            blk.push(0);
            blk.push(0x74);
            blk.extend_from_slice(&0x6000_004e_u32.to_le_bytes());
            blk.extend_from_slice(&target_id.to_le_bytes());
            blk.push(0x7a);
            blk.extend_from_slice(&0x4000_0073_u32.to_le_bytes());
            misc.extend_from_slice(&blk);
        }
        push_chunk_v11(&mut s12_chunks, 0xa4, 0, 0, 2, 0x54, &misc);

        let mut txt = vec![0_u8; 8];
        txt.extend_from_slice(&utf16le_bytes("استعلام آمن"));
        push_chunk_v11(&mut s12_chunks, 0x0e, 0, 0, 2, 0x54, &txt);
    }
    let s12_ptr = arena.push_compressed(0x48, 0x8, 0, &s12_chunks);

    let mut page_blob = vec![0_u8; 4];
    page_blob.extend_from_slice(&u32::MAX.to_le_bytes()); // no background page
    let page_stream = build_pointer_stream(
        &page_blob,
        &[
            (0, page_sheet_ptr),
            (10, s10_ptr),
            (11, s11_ptr),
            (12, s12_ptr),
        ],
    );
    // format_hi = 0x5, flags = 0x1 (foreground page!)
    let page0_ptr = arena.push_compressed(0x15, 0x5, 0x1, &page_stream);
    let pages_stream =
        build_pointer_stream(&[], &[(0, page0_ptr), (1, name_idx_ptr), (2, namelist_ptr)]);
    let pages_ptr = arena.push_raw(0x27, 0x5, 0, &pages_stream);

    let trailer_stream =
        build_pointer_stream(&[], &[(0, colors_ptr), (1, stencils_ptr), (2, pages_ptr)]);
    let trailer_ptr = arena.push_compressed(0x14, 0x5, 0, &trailer_stream);
    let visio_doc = arena.finish(trailer_ptr);

    // Wrap in CFB container alongside an inert `VBA` storage to verify macro detection too!
    let vsd_bytes = build_cfb_v3(&[("VisioDocument", false, &visio_doc), ("VBA", true, &[])]);

    assert!(visio_has_macros(&vsd_bytes));
    let doc = parse(&vsd_bytes).unwrap();
    assert_eq!(doc.pages.len(), 1);
    let page = &doc.pages[0];
    assert_eq!(page.name, "مخطط الشبكة");
    assert_eq!((page.width, page.height), (960., 720.));
    assert!(page.visio.is_some());

    // Both Part::Macros and Part::BinaryRecord("0xFE") are reported honestly!
    assert!(doc.unshown.iter().any(|u| u.part == Part::Macros));
    assert!(
        doc.unshown
            .iter()
            .any(|u| u.part == Part::BinaryRecord("0xFE".into()))
    );

    // Shapes inherited #CFFAFE fill from Stencil Master (1, 5) and preserved Arabic RTL text!
    assert!(page.items.iter().any(|item| matches!(
        item,
        Item::Shape(s) if s.fill == Some(Fill::Solid([0xCF, 0xFA, 0xFE, 255]))
    )));
    assert!(page.items.iter().any(|item| matches!(
        item,
        Item::Text(t) if t.text == "خادم التطبيق" && t.align == Align::Right && t.rtl == Some(true)
    )));

    // Convert to editable DiagramSession and round-trip through .drawio!
    let valid_png = tiny_skia::Pixmap::new(1, 1).unwrap().encode_png().unwrap();
    let mut session =
        DiagramSession::convert_visio(doc.pages.iter(), true, |_, b| Ok((b, valid_png.clone())))
            .unwrap();
    assert_eq!(session.pages().len(), 1);
    let sp = &session.pages()[0];
    assert_eq!(sp.nodes.len(), 2);
    assert_eq!(sp.edges.len(), 1);

    let app_node = sp.nodes.iter().find(|n| n.label == "خادم التطبيق").unwrap();
    let db_node = sp
        .nodes
        .iter()
        .find(|n| n.label == "قاعدة البيانات")
        .unwrap();
    assert_eq!(app_node.bounds, Box2::new(96., 144., 192., 96.));
    assert_eq!(db_node.bounds, Box2::new(576., 144., 192., 96.));

    let edge = &sp.edges[0];
    assert_eq!(edge.label, "استعلام آمن");
    assert_eq!(edge.from_node.map(|(id, _)| id), Some(app_node.id));
    assert_eq!(edge.to_node.map(|(id, _)| id), Some(db_node.id));
    assert!(edge.stroke.end_arrow);
    assert!(!edge.stroke.dash.is_empty());

    // Edit & save as .drawio cleanly without touching original .vsd bytes!
    let app_id = app_node.id;
    session
        .set_node_label(0, app_id, "خادم التطبيق الرئيسي", Some(true))
        .unwrap();
    let saved_xml = write_drawio(&session).unwrap();
    let reopened = DiagramSession::from_drawio(saved_xml.as_bytes()).unwrap();
    assert!(
        reopened.pages()[0]
            .nodes
            .iter()
            .any(|n| n.label == "خادم التطبيق الرئيسي" && n.rtl == Some(true))
    );
    assert_eq!(
        reopened.pages()[0].edges[0].from_node.map(|(_, p)| p),
        Some(Port::Floating)
    );
}

#[test]
fn vsd_v6_decodes_legacy_windows_1256_arabic_text_and_names() {
    // "بوابة الدفع" encoded in Windows-1256:
    // ب=0xC8, و=0xE6, ا=0xC7, ب=0xC8, ة=0xC9, ' '=0x20, ا=0xC7, ل=0xE1, د=0xCF, ف=0xDD, ع=0xDA
    let win1256_label: &[u8] = &[
        0xC8, 0xE6, 0xC7, 0xC8, 0xC9, 0x20, 0xC7, 0xE1, 0xCF, 0xDD, 0xDA,
    ];
    // "صفحة ١" -> "صفحة" in Windows-1256: ص=0xD5, ف=0xDD, ح=0xCD, ة=0xC9
    let win1256_page: &[u8] = &[0xD5, 0xDD, 0xCD, 0xC9];

    let mut arena = VsdStreamArena::new(6);

    // v6 FontIX (0x19) declaring codePage = 0xB2 (ARABIC_CHARSET / Windows-1256) for font ID 1
    let mut font_chunks = Vec::new();
    let mut font_body = vec![0, 0];
    font_body.extend_from_slice(&0x0000_00B2_u32.to_le_bytes());
    font_body.extend_from_slice(b"Tahoma\0");
    push_chunk_v6(&mut font_chunks, 0x19, 1, 0, 1, &font_body);
    let font_list_ptr = arena.push_raw(0x18, 0x8, 0, &font_chunks);

    // v6 NameList2 (0x32) + NameIDX123 (0x34)
    let mut name_chunks = Vec::new();
    let mut name_body = vec![1, 0, 0, 0];
    name_body.extend_from_slice(win1256_page);
    name_body.push(0);
    push_chunk_v6(&mut name_chunks, 0x33, 1, 0, 0, &name_body);
    let namelist_ptr = arena.push_raw(0x32, 0x8, 0, &name_chunks);

    let mut name_idx = Vec::new();
    name_idx.extend_from_slice(&1_u32.to_le_bytes());
    name_idx.extend_from_slice(&0_u32.to_le_bytes());
    let name_idx_ptr = arena.push_raw(0x34, 0x4, 0, &name_idx);

    // v6 Shape with Windows-1256 Text + CharIX referencing fontID=1 (0xB2)
    let mut shape_chunks = Vec::new();
    {
        let mut sh = vec![0_u8; 10];
        sh.extend_from_slice(&0_u32.to_le_bytes());
        for _ in 0..5 {
            sh.extend_from_slice(&[0; 4]);
            sh.extend_from_slice(&u32::MAX.to_le_bytes());
        }
        push_chunk_v6(&mut shape_chunks, 0x48, 1, 0, 1, &sh);

        let mut xf = Vec::new();
        for v in [2.0, 2.0, 2.5, 1.0, 1.25, 0.5, 0.0] {
            push_unit_f64(&mut xf, v);
        }
        xf.extend_from_slice(&[0, 0]);
        push_chunk_v6(&mut shape_chunks, 0x9b, 0, 0, 2, &xf);

        push_chunk_v6(&mut shape_chunks, 0x6c, 0, 0, 2, &[]);
        push_chunk_v6(&mut shape_chunks, 0x89, 0, 0, 2, &[0]);
        for (rtype, rid, (rx, ry)) in [
            (0x8a_u32, 1_u32, (0.0, 0.0)),
            (0x8b, 2, (2.5, 0.0)),
            (0x8b, 3, (2.5, 1.0)),
            (0x8b, 4, (0.0, 1.0)),
            (0x8b, 5, (0.0, 0.0)),
        ] {
            let mut r = Vec::new();
            push_unit_f64(&mut r, rx);
            push_unit_f64(&mut r, ry);
            push_chunk_v6(&mut shape_chunks, rtype, rid, 0, 3, &r);
        }

        let mut txt = vec![0_u8; 8];
        txt.extend_from_slice(win1256_label);
        push_chunk_v6(&mut shape_chunks, 0x0e, 0, 0, 2, &txt);

        push_chunk_v6(&mut shape_chunks, 0x69, 0, 0, 2, &[]);
        let mut ch_ix = Vec::new();
        ch_ix.extend_from_slice(&(win1256_label.len() as u32).to_le_bytes());
        ch_ix.extend_from_slice(&1_u16.to_le_bytes()); // fontID = 1 (ARABIC_CHARSET 0xB2)
        ch_ix.push(0);
        ch_ix.extend_from_slice(&[0x0F, 0x17, 0x2A, 0]);
        ch_ix.extend_from_slice(&[1, 0, 0]); // bold
        ch_ix.extend_from_slice(&10000_u16.to_le_bytes());
        ch_ix.extend_from_slice(&[0, 0]);
        ch_ix.extend_from_slice(&(16.0 / 96.0_f64).to_le_bytes());
        ch_ix.push(0);
        push_chunk_v6(&mut shape_chunks, 0x94, 0, 0, 3, &ch_ix);
    }
    let shape_ptr = arena.push_raw(0x48, 0x8, 0, &shape_chunks);

    let mut page_blob = vec![0_u8; 4];
    page_blob.extend_from_slice(&u32::MAX.to_le_bytes());
    let page_stream = build_pointer_stream(&page_blob, &[(1, shape_ptr)]);
    let page_ptr = arena.push_raw(0x15, 0x5, 0x1, &page_stream);
    let pages_stream =
        build_pointer_stream(&[], &[(0, page_ptr), (1, name_idx_ptr), (2, namelist_ptr)]);
    let pages_ptr = arena.push_raw(0x27, 0x5, 0, &pages_stream);

    let trailer_stream = build_pointer_stream(&[], &[(0, font_list_ptr), (1, pages_ptr)]);
    let trailer_ptr = arena.push_raw(0x14, 0x5, 0, &trailer_stream);
    let cfb = build_cfb_v3(&[("VisioDocument", false, &arena.finish(trailer_ptr))]);

    let doc = parse(&cfb).unwrap();
    assert_eq!(doc.pages.len(), 1);
    assert_eq!(doc.pages[0].name, "صفحة");
    assert!(doc.pages[0].items.iter().any(|item| matches!(
        item,
        Item::Text(t) if t.text == "بوابة الدفع" && t.bold
    )));
}

#[test]
fn vsd_refuses_hostile_malformed_cyclic_and_oversized_streams_without_panicking() {
    // 1. Truncated CFB magic / header
    assert!(parse(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1short").is_err());

    // 2. CFB with invalid sector shift (e.g. 20 -> 1 MiB sector)
    let mut bad_shift = build_cfb_v3(&[("VisioDocument", false, b"Visio (TM) Drawing\r\n\0")]);
    bad_shift[0x1E..0x20].copy_from_slice(&20_u16.to_le_bytes());
    assert!(parse(&bad_shift).is_err());

    // 3. CFB with a self-cycle in FAT sector 0 (0 -> 0)
    let mut cyclic_fat = vec![0_u8; 1536]; // header + dir sector 0 + FAT sector 1
    cyclic_fat[0..8].copy_from_slice(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1");
    cyclic_fat[0x1A..0x1C].copy_from_slice(&3_u16.to_le_bytes());
    cyclic_fat[0x1C..0x1E].copy_from_slice(&0xFFFE_u16.to_le_bytes());
    cyclic_fat[0x1E..0x20].copy_from_slice(&9_u16.to_le_bytes());
    cyclic_fat[0x20..0x22].copy_from_slice(&6_u16.to_le_bytes());
    cyclic_fat[0x2C..0x30].copy_from_slice(&1_u32.to_le_bytes()); // 1 FAT sector
    cyclic_fat[0x30..0x34].copy_from_slice(&0_u32.to_le_bytes()); // dir at sector 0
    cyclic_fat[0x3C..0x40].copy_from_slice(&ENDOFCHAIN.to_le_bytes());
    cyclic_fat[0x44..0x48].copy_from_slice(&ENDOFCHAIN.to_le_bytes());
    cyclic_fat[0x4C..0x50].copy_from_slice(&1_u32.to_le_bytes()); // FAT at sector 1
    for i in 1..109 {
        cyclic_fat[0x4C + i * 4..0x4C + (i + 1) * 4].copy_from_slice(&FREESECT.to_le_bytes());
    }
    // FAT sector 1 at offset 1024: sector 0 points to 0 (infinite cycle!)
    cyclic_fat[1024..1028].copy_from_slice(&0_u32.to_le_bytes());
    cyclic_fat[1028..1032].copy_from_slice(&FATSECT.to_le_bytes());
    assert!(parse(&cyclic_fat).is_err());

    // 4. Unsupported Visio version (e.g. Visio 5 / v5)
    let bad_ver = VsdStreamArena::new(5).finish(VsdPtr {
        ptr_type: 0x14,
        offset: 0x40,
        length: 0,
        format: 0x50,
    });
    assert!(parse(&build_cfb_v3(&[("VisioDocument", false, &bad_ver)])).is_err());

    // 5. Out-of-bounds trailer pointer offset/length
    let oob_trailer = VsdStreamArena::new(11).finish(VsdPtr {
        ptr_type: 0x14,
        offset: 0x40,
        length: 999_999,
        format: 0x50,
    });
    assert!(parse(&build_cfb_v3(&[("VisioDocument", false, &oob_trailer)])).is_err());

    // 6. Cyclic VSD pointer stream (trailer stream contains a pointer back to itself!)
    let mut cyclic_arena = VsdStreamArena::new(11);
    let self_offset = cyclic_arena.buf.len() as u32;
    let self_stream = build_pointer_stream(
        &[],
        &[(
            0,
            VsdPtr {
                ptr_type: 0x27,
                offset: self_offset,
                length: 40,
                format: 0x50,
            },
        )],
    );
    let cyclic_trailer = cyclic_arena.push_raw(0x14, 0x5, 0, &self_stream);
    let cyclic_vsd =
        build_cfb_v3(&[("VisioDocument", false, &cyclic_arena.finish(cyclic_trailer))]);
    // Cyclic pointer must terminate without infinite recursion and fail cleanly (no pages).
    assert!(parse(&cyclic_vsd).is_err());

    // 7. Huge claimed pointer_count (0x7FFF_FFFF) inside trailer stream
    let mut huge_ptr_stream = Vec::new();
    huge_ptr_stream.extend_from_slice(&8_u32.to_le_bytes()); // sub_offset = 8
    huge_ptr_stream.extend_from_slice(&0_u32.to_le_bytes());
    huge_ptr_stream.extend_from_slice(&0_u32.to_le_bytes()); // list_size
    huge_ptr_stream.extend_from_slice(&0x7FFF_FFFF_i32.to_le_bytes()); // pointer_count
    huge_ptr_stream.extend_from_slice(&0_u32.to_le_bytes());
    let mut huge_arena = VsdStreamArena::new(11);
    let huge_trailer = huge_arena.push_raw(0x14, 0x5, 0, &huge_ptr_stream);
    assert!(
        parse(&build_cfb_v3(&[(
            "VisioDocument",
            false,
            &huge_arena.finish(huge_trailer)
        )]))
        .is_err()
    );
}
