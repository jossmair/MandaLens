use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder, RgbaImage};
use std::{
    fs::{self, OpenOptions},
    io::{self, BufWriter, Seek, Write},
    path::Path,
    sync::Arc,
};

pub fn write(path: &Path, pages: &[Arc<RgbaImage>]) -> io::Result<()> {
    let temporary = path.with_extension(format!("pdf.{}.part", std::process::id()));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let result = (|| {
        let mut file = BufWriter::new(file);
        document(&mut file, pages)?;
        file.flush()?;
        file.get_ref().sync_all()?;
        drop(file);
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

fn document(file: &mut (impl Write + Seek), pages: &[Arc<RgbaImage>]) -> io::Result<()> {
    if pages.is_empty() || pages.iter().any(|page| page.is_empty()) {
        return Err(io::Error::other("Aucune page à exporter"));
    }
    file.write_all(b"%PDF-1.4\n%\xf1\xf2\xf3\xf4\n")?;
    let mut offsets = vec![0];
    start_object(file, &mut offsets)?;
    writeln!(file, "<< /Type /Catalog /Pages 2 0 R >>\nendobj")?;
    start_object(file, &mut offsets)?;
    write!(file, "<< /Type /Pages /Count {} /Kids [", pages.len())?;
    for index in 0..pages.len() {
        write!(file, " {} 0 R", 3 + 3 * index)?;
    }
    writeln!(file, " ] >>\nendobj")?;

    for page in pages {
        let (width, height) = page.dimensions();
        let (paper_w, paper_h) = if width > height {
            (842.0, 595.0)
        } else {
            (595.0, 842.0)
        };
        let scale = ((paper_w - 48.0) / f64::from(width)).min((paper_h - 48.0) / f64::from(height));
        let dw = f64::from(width) * scale;
        let dh = f64::from(height) * scale;
        let left = (paper_w - dw) / 2.0;
        let bottom = (paper_h - dh) / 2.0;
        let page_id = offsets.len();
        start_object(file, &mut offsets)?;
        writeln!(file,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {paper_w:.0} {paper_h:.0}] /Resources << /XObject << /Im0 {} 0 R >> >> /Contents {} 0 R >>\nendobj",
            page_id + 2, page_id + 1)?;
        let draw = format!("q {dw:.4} 0 0 {dh:.4} {left:.4} {bottom:.4} cm /Im0 Do Q\n");
        start_object(file, &mut offsets)?;
        writeln!(
            file,
            "<< /Length {} >>\nstream\n{draw}endstream\nendobj",
            draw.len()
        )?;
        let payload = compressed_pixels(page)?;
        start_object(file, &mut offsets)?;
        writeln!(file,
            "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /DecodeParms << /Predictor 15 /Colors 3 /BitsPerComponent 8 /Columns {width} >> /Length {} >>\nstream",
            payload.len())?;
        file.write_all(&payload)?;
        file.write_all(b"\nendstream\nendobj\n")?;
    }
    let xref = file.stream_position()?;
    writeln!(file, "xref\n0 {}\n0000000000 65535 f ", offsets.len())?;
    for &offset in &offsets[1..] {
        writeln!(file, "{offset:010} 00000 n ")?;
    }
    writeln!(
        file,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF",
        offsets.len()
    )
}

fn start_object(file: &mut (impl Write + Seek), offsets: &mut Vec<u64>) -> io::Result<()> {
    let position = file.stream_position()?;
    writeln!(file, "{} 0 obj", offsets.len())?;
    offsets.push(position);
    Ok(())
}

fn compressed_pixels(page: &RgbaImage) -> io::Result<Vec<u8>> {
    let mut rgb = Vec::with_capacity(page.as_raw().len() / 4 * 3);
    for p in page.pixels() {
        let alpha = u16::from(p[3]);
        rgb.extend(
            p.0[..3]
                .iter()
                .map(|&c| ((u16::from(c) * alpha + 255 * (255 - alpha) + 127) / 255) as u8),
        );
    }
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&rgb, page.width(), page.height(), ExtendedColorType::Rgb8)
        .map_err(io::Error::other)?;
    drop(rgb);
    let mut data = Vec::new();
    let mut chunks = &png[8..];
    // PNG uses the same zlib stream and predictor bytes as PDF predictor 15.
    while chunks.len() >= 12 {
        let size = u32::from_be_bytes(chunks[..4].try_into().unwrap()) as usize;
        let Some(chunk) = chunks.get(4..8 + size) else {
            break;
        };
        if &chunk[..4] == b"IDAT" {
            data.extend_from_slice(&chunk[4..]);
        }
        let Some(next) = chunks.get(12 + size..) else {
            break;
        };
        chunks = next;
    }
    if data.is_empty() {
        return Err(io::Error::other("Données d’image introuvables"));
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn exports_two_pages_with_valid_cross_reference_offsets() {
        let a = Arc::new(RgbaImage::from_pixel(
            200,
            100,
            image::Rgba([250, 248, 230, 255]),
        ));
        let b = Arc::new(RgbaImage::from_pixel(
            100,
            200,
            image::Rgba([24, 47, 80, 255]),
        ));
        let mut output = Cursor::new(Vec::new());
        document(&mut output, &[a, b]).unwrap();
        let pdf = output.into_inner();
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/Count 2 /Kids [ 3 0 R 6 0 R ]"));
        let xref = text
            .rsplit_once("startxref\n")
            .unwrap()
            .1
            .split('\n')
            .next()
            .unwrap()
            .parse::<usize>()
            .unwrap();
        assert_eq!(&pdf[xref..xref + 4], b"xref");
        for (id, entry) in String::from_utf8_lossy(&pdf[xref..])
            .lines()
            .skip(3)
            .take(8)
            .enumerate()
        {
            let offset = entry[..10].parse::<usize>().unwrap();
            assert!(pdf[offset..].starts_with(format!("{} 0 obj\n", id + 1).as_bytes()));
        }
    }
}
