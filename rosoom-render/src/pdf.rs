// SPDX-License-Identifier: MPL-2.0
//! A single self-contained page, using the same bounded opaque render as PNG.
use super::*;
use flate2::{Compression, write::ZlibEncoder};
use std::io::Write;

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
    let content = format!("q {pw} 0 0 {ph} 0 0 cm /PageImage Do Q\n");
    let mut out = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = Vec::new();
    for (i,dict) in [
        "/Type /Catalog /Pages 2 0 R".to_string(),
        "/Type /Pages /Count 1 /Kids [3 0 R]".to_string(),
        format!("/Type /Page /Parent 2 0 R /MediaBox [0 0 {pw} {ph}] /Resources << /XObject << /PageImage 4 0 R >> >> /Contents 5 0 R"),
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
