// SPDX-License-Identifier: MPL-2.0
//! A single self-contained page, using the same bounded opaque render as PNG.
use super::*;
use flate2::{Compression, write::ZlibEncoder};
use std::io::Write;

/// Only web and mail actions are allowed in either PDF exporter.
pub fn pdf_uri(target: &str) -> Option<&str> {
    let target = target.trim();
    let (scheme, address) = target.split_once(':')?;
    if target.chars().any(char::is_control) || address.is_empty() {
        return None;
    }
    if scheme.eq_ignore_ascii_case("mailto")
        || ((scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
            && address
                .strip_prefix("//")
                .is_some_and(|s| !s.is_empty() && !s.starts_with('/')))
    {
        Some(target)
    } else {
        None
    }
}

/// Start a marked figure. Encode all user text as UTF-16BE hex.
pub fn figure_start(description: &str) -> String {
    use std::fmt::Write as _;
    let mut prefix = String::from("/Figure << /Alt <FEFF");
    for unit in description.encode_utf16() {
        write!(prefix, "{unit:04X}").unwrap();
    }
    prefix.push_str("> >> BDC\n");
    prefix
}

pub fn export_pdf(
    page: &rosoom_core::edit::DiagramPage,
    options: rosoom_core::picture::PictureOptions,
    text: &dyn TextEngine,
) -> Result<Vec<u8>> {
    let view = page.picture_bounds();
    ensure!(
        view.w.is_finite()
            && view.h.is_finite()
            && view.w >= 1.
            && view.h >= 1.
            && view.w <= 10000.
            && view.h <= 10000.,
        "invalid page size"
    );
    let scale = (7_950_000. / (view.w * view.h))
        .sqrt()
        .min(4.)
        .min(8192. / view.w.max(view.h));
    let w = (view.w * scale).round().max(1.) as u32;
    let h = (view.h * scale).round().max(1.) as u32;
    let pix = picture(page, options, w, h, text)?;
    let mut stream = ZlibEncoder::new(Vec::new(), Compression::fast());
    let mut row = Vec::with_capacity(3 * w as usize);
    for line in pix.data().chunks_exact(w as usize * 4) {
        row.clear();
        for pixel in line.as_chunks::<4>().0 {
            // Flatten premultiplied transparent pixels onto the paper.
            let paper = 255 - pixel[3];
            row.extend(pixel[..3].iter().map(|v| v.saturating_add(paper)));
        }
        stream.write_all(&row)?;
    }
    let image = stream.finish()?;
    let (pw, ph) = (view.w * 0.75, view.h * 0.75);
    // Match picture_region's centred pixel viewport, then flip the PDF y axis.
    let fit = (w as f32 / view.w).min(h as f32 / view.h);
    let sx = fit * pw / w as f32;
    let sy = fit * ph / h as f32;
    let x = |v: f32| ((v - view.x - view.w / 2.) * sx + pw / 2.).clamp(0., pw);
    let y = |v: f32| (ph / 2. - (v - view.y - view.h / 2.) * sy).clamp(0., ph);
    let mut annotations = String::new();
    for (b, target) in page.links() {
        let Some(uri) = pdf_uri(&target) else {
            continue;
        };
        let (l, bottom, r, t) = (x(b.x), y(b.y + b.h), x(b.x + b.w), y(b.y));
        if l < r && bottom < t {
            use std::fmt::Write as _;
            let mut literal = String::new();
            for byte in uri.bytes() {
                match byte {
                    b'(' | b')' | b'\\' => write!(literal, "\\{}", char::from(byte))?,
                    33..=126 => literal.push(char::from(byte)),
                    _ => write!(literal, "%{byte:02X}")?,
                }
            }
            write!(
                annotations,
                "<< /Type /Annot /Subtype /Link /Rect [{l} {bottom} {r} {t}] /Border [0 0 0] /A << /S /URI /URI ({literal}) >> >> "
            )?;
        }
    }
    let mut content = format!("q {pw} 0 0 {ph} 0 0 cm /PageImage Do Q\n");
    let description = page.descriptions(view);
    if !description.is_empty() {
        content = format!("{}{content}EMC\n", figure_start(&description));
    }
    let mut out = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = Vec::new();
    for (i,dict) in [
        "/Type /Catalog /Pages 2 0 R".to_string(),
        "/Type /Pages /Count 1 /Kids [3 0 R]".to_string(),
        format!("/Type /Page /Parent 2 0 R /MediaBox [0 0 {pw} {ph}] /Resources << /XObject << /PageImage 4 0 R >> >> /Contents 5 0 R /Annots [{annotations}]"),
        format!("/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {}",image.len()),
        format!("/Length {}",content.len())].iter().enumerate(){
        offsets.push(out.len());
        writeln!(out,"{} 0 obj\n<< {dict} >>",i+1)?;
        if i>=3{
            writeln!(out,"stream")?;
            out.extend_from_slice(if i==3{&image}else{content.as_bytes()});
            writeln!(out,"\nendstream")?;
        }
        writeln!(out,"endobj")?;
    }
    let xref = out.len();
    writeln!(out, "xref\n0 6\n0000000000 65535 f ")?;
    for offset in offsets {
        writeln!(out, "{offset:010} 00000 n ")?;
    }
    writeln!(
        out,
        "trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF"
    )?;
    Ok(out)
}
#[cfg(all(test, feature = "bundled-fonts"))]
mod tests {
    use super::*;
    #[test]
    fn shape_addresses_are_safe_pdf_literals() -> Result<()> {
        let mut cells = String::new();
        for (i, url) in [
            "http://example.org",
            "https://example.org/(a)",
            "mailto:a@example.org",
            "file:///bad",
            "JaVaScRiPt:bad",
            "data:text/html,bad",
            "custom:bad",
        ]
        .iter()
        .enumerate()
        {
            cells.push_str(&format!(r#"<mxCell id="{}" link="{url}" value="رابط" vertex="1" parent="1"><mxGeometry x="{}" y="50" width="80" height="40" as="geometry"/></mxCell>"#,i+2,i*100));
        }
        let xml = format!(
            r#"<mxfile><diagram id="a" name="A"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel></diagram></mxfile>"#
        );
        let drawing = rosoom_core::edit::DiagramSession::from_drawio(xml.as_bytes())?;
        let bytes = export_pdf(&drawing.pages()[0], Default::default(), &LocalText)?;
        let pdf = String::from_utf8_lossy(&bytes);
        assert_eq!(pdf.matches("/Subtype /Link").count(), 3);
        assert!(pdf.contains(r"/URI (https://example.org/\(a\))"));
        assert!(pdf.contains("/URI (mailto:a@example.org)"));
        assert!(!pdf.split_once("stream").unwrap().0.contains("bad"));
        Ok(())
    }

    #[test]
    fn embedded_cluster() -> Result<()> {
        let s = rosoom_core::cloud::Starter::Cluster.create(true)?;
        let bytes = export_pdf(&s.pages()[0], Default::default(), &LocalText)?;
        assert!(bytes.starts_with(b"%PDF-1.4"));
        assert!(bytes.ends_with(b"%%EOF\n"));
        let t = String::from_utf8_lossy(&bytes);
        assert!(t.contains("/PageImage Do"));
        assert!(!t.contains("/URI"));
        let pos: usize = t
            .rsplit_once("startxref\n")
            .unwrap()
            .1
            .lines()
            .next()
            .unwrap()
            .parse()?;
        assert_eq!(&bytes[pos..pos + 4], b"xref");
        Ok(())
    }
}
