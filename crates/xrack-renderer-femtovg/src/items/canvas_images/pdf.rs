//! Decode a PDF supplied to Canvas as an image of its first page.

use super::{Loaded, loaded_png, scaled_size};
use xrack_pdf::PdfDocument;

pub(super) fn load(bytes: Vec<u8>, requested: [u32; 2]) -> Loaded {
    let document = PdfDocument::from_bytes(bytes).map_err(|error| error.to_string())?;
    let size = if requested.contains(&0) {
        let natural = document
            .page_size(0)
            .map_err(|error| error.to_string())?
            .map(|side| side.round().max(1.0) as u32);
        scaled_size(natural, requested)
    } else {
        requested
    };
    let page = document
        .render_page(0, size)
        .map_err(|error| error.to_string())?;
    loaded_png(page.size, page.rgba)
}

#[cfg(test)]
mod tests {
    use super::super::load_image;
    use std::io::Write;
    use xrack_runtime::ImageAsset;

    fn two_page_pdf() -> std::io::Result<Vec<u8>> {
        let first = "q /A gs 1 0 0 rg 0 0 4 4 re f Q";
        let second = "0 0 1 rg 0 0 8 4 re f";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 8 4] /Resources << /ExtGState << /A 5 0 R >> >> /Contents 6 0 R >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 8 4] /Contents 7 0 R >>".to_owned(),
            "<< /Type /ExtGState /ca 0.5 >>".to_owned(),
            format!("<< /Length {} >>\nstream\n{first}\nendstream", first.len()),
            format!("<< /Length {} >>\nstream\n{second}\nendstream", second.len()),
        ];
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, object) in objects.iter().enumerate() {
            offsets.push(bytes.len());
            writeln!(bytes, "{} 0 obj\n{object}\nendobj", i + 1)?;
        }
        let xref = bytes.len();
        writeln!(bytes, "xref\n0 {}\n0000000000 65535 f ", objects.len() + 1)?;
        for offset in offsets {
            writeln!(bytes, "{offset:010} 00000 n ")?;
        }
        writeln!(
            bytes,
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF",
            objects.len() + 1
        )?;
        Ok(bytes)
    }

    #[test]
    fn pdf_first_page_honors_size_and_transparency() -> Result<(), Box<dyn std::error::Error>> {
        let pdf = two_page_pdf()?;
        for (requested, size) in [
            ([0, 0], [8, 4]),
            ([0, 8], [16, 8]),
            ([32, 8], [32, 8]),
            ([8200, 4], [8200, 4]),
        ] {
            let image = ImageAsset::from(load_image(pdf.clone(), requested)?);
            assert_eq!(image.size(), size);
            let pixels = image.pixels().ok_or("missing Canvas PDF pixels")?;
            let decoder =
                ::image::load_from_memory_with_format(pixels.bytes, ::image::ImageFormat::Png)?;
            let rgba = decoder.into_rgba8();
            assert_eq!(rgba.get_pixel(0, size[1] / 2).0, [255, 0, 0, 128]);
            assert_eq!(rgba.get_pixel(size[0] - 1, size[1] / 2).0, [0, 0, 0, 0]);
        }
        assert!(load_image(pdf, [20_000, 20_000]).is_err());
        assert!(load_image(b"%PDF-1.4\n".to_vec(), [0, 0]).is_err());
        Ok(())
    }
}
