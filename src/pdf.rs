//! Minimal PDF writer: pictures embedded as JPEG (DCTDecode), one or several per
//! page, configurable page size, orientation, margins and captions.

use image::RgbaImage;
use std::io::Write;

#[derive(Clone, Debug)]
pub struct PdfOptions {
    /// "A4", "A3", "A5", "Letter", "Legal" or "Fit" (page = picture size).
    pub page: String,
    /// None = automatic (matches the picture), Some(true) = landscape.
    pub landscape: Option<bool>,
    pub margin_mm: f32,
    /// Pictures per page: 1, 2, 4, 6 or 9.
    pub per_page: u32,
    pub captions: bool,
    pub jpeg_quality: u8,
    pub title: String,
}

pub const PAGE_SIZES: &[&str] = &["A4", "A3", "A5", "Letter", "Legal", "Fit"];

fn page_points(name: &str) -> (f32, f32) {
    match name {
        "A3" => (841.89, 1190.55),
        "A5" => (419.53, 595.28),
        "Letter" => (612.0, 792.0),
        "Legal" => (612.0, 1008.0),
        _ => (595.28, 841.89),
    }
}

struct PdfImage {
    w: u32,
    h: u32,
    jpeg: Vec<u8>,
    caption: String,
}

fn pdf_escape(s: &str) -> String {
    // Standard fonts use WinAnsi; replace characters outside Latin-1.
    s.chars()
        .map(|c| match c {
            '(' => "\\(".to_string(),
            ')' => "\\)".to_string(),
            '\\' => "\\\\".to_string(),
            c if (c as u32) < 32 => " ".to_string(),
            c if (c as u32) < 256 => c.to_string(),
            _ => "?".to_string(),
        })
        .collect()
}

fn latin1(s: &str) -> Vec<u8> {
    s.chars().map(|c| if (c as u32) < 256 { c as u32 as u8 } else { b'?' }).collect()
}

pub fn write_pdf(path: &std::path::Path, images: Vec<(String, RgbaImage)>, o: &PdfOptions) -> Result<(), String> {
    if images.is_empty() {
        return Err("Nothing to export.".into());
    }
    let mut imgs = Vec::new();
    for (caption, img) in images {
        let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
        let mut jpeg = Vec::new();
        let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, o.jpeg_quality.clamp(1, 100));
        use image::ImageEncoder;
        enc.write_image(rgb.as_raw(), rgb.width(), rgb.height(), image::ExtendedColorType::Rgb8)
            .map_err(|e| e.to_string())?;
        imgs.push(PdfImage { w: rgb.width(), h: rgb.height(), jpeg, caption });
    }

    let per_page = match o.per_page {
        0 | 1 => 1,
        2 => 2,
        3 | 4 => 4,
        5 | 6 => 6,
        _ => 9,
    } as usize;
    let (cols, rows) = match per_page {
        1 => (1, 1),
        2 => (1, 2),
        4 => (2, 2),
        6 => (2, 3),
        _ => (3, 3),
    };
    let margin = o.margin_mm.max(0.0) * 72.0 / 25.4;
    let caption_h = if o.captions { 16.0 } else { 0.0 };

    // Objects: 1 catalog, 2 pages, 3 font, then per image 1 obj, per page 2 objs.
    let mut objects: Vec<Vec<u8>> = Vec::new();
    objects.push(Vec::new()); // catalog placeholder
    objects.push(Vec::new()); // pages placeholder
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec());
    let info_id = {
        let s = format!(
            "<< /Producer (NinjaSight Pro {}) /Title ({}) >>",
            env!("CARGO_PKG_VERSION"),
            pdf_escape(&o.title)
        );
        objects.push(latin1(&s));
        objects.len()
    };
    let mut image_ids = Vec::new();
    for im in &imgs {
        let mut obj = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            im.w,
            im.h,
            im.jpeg.len()
        )
        .into_bytes();
        obj.extend_from_slice(&im.jpeg);
        obj.extend_from_slice(b"\nendstream");
        objects.push(obj);
        image_ids.push(objects.len());
    }
    let mut page_ids = Vec::new();
    for (page_index, chunk) in imgs.chunks(per_page).enumerate() {
        let first = &chunk[0];
        let (mut pw, mut ph) = if o.page == "Fit" {
            (first.w as f32 * 0.75 + 2.0 * margin, first.h as f32 * 0.75 + 2.0 * margin + caption_h)
        } else {
            page_points(&o.page)
        };
        if o.page != "Fit" {
            let landscape = match o.landscape {
                Some(l) => l,
                None => per_page == 1 && first.w > first.h,
            };
            if landscape != (pw > ph) {
                std::mem::swap(&mut pw, &mut ph);
            }
        }
        let cell_w = (pw - 2.0 * margin) / cols as f32;
        let cell_h = (ph - 2.0 * margin) / rows as f32;
        let gap = if per_page > 1 { 8.0 } else { 0.0 };
        let mut content = String::new();
        let mut xobjs = String::new();
        for (i, im) in chunk.iter().enumerate() {
            let col = i % cols;
            let row = i / cols;
            let cx = margin + col as f32 * cell_w + gap / 2.0;
            let cy_top = ph - margin - row as f32 * cell_h - gap / 2.0;
            let aw = cell_w - gap;
            let ah = cell_h - gap - caption_h;
            let s = (aw / im.w as f32).min(ah / im.h as f32);
            let dw = im.w as f32 * s;
            let dh = im.h as f32 * s;
            let x = cx + (aw - dw) / 2.0;
            let y = cy_top - (ah - dh) / 2.0 - dh;
            let gi = page_index * per_page + i;
            let name = format!("Im{gi}");
            xobjs.push_str(&format!("/{name} {} 0 R ", image_ids[gi]));
            content.push_str(&format!("q {dw:.3} 0 0 {dh:.3} {x:.3} {y:.3} cm /{name} Do Q\n"));
            if o.captions && !im.caption.is_empty() {
                let fs = 9.0;
                let text = pdf_escape(&im.caption);
                let est_w = im.caption.chars().count() as f32 * fs * 0.5;
                let tx = (cx + (aw - est_w) / 2.0).max(cx);
                let ty = cy_top - ah - caption_h + 5.0;
                content.push_str(&format!("BT /F1 {fs} Tf 0.25 0.25 0.25 rg {tx:.2} {ty:.2} Td ({text}) Tj ET\n"));
            }
        }
        let content_bytes = latin1(&content);
        let mut cobj = format!("<< /Length {} >>\nstream\n", content_bytes.len()).into_bytes();
        cobj.extend_from_slice(&content_bytes);
        cobj.extend_from_slice(b"\nendstream");
        objects.push(cobj);
        let content_id = objects.len();
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /Font << /F1 3 0 R >> /XObject << {xobjs}>> >> /Contents {content_id} 0 R >>"
        );
        objects.push(page.into_bytes());
        page_ids.push(objects.len());
    }
    objects[0] = b"<< /Type /Catalog /Pages 2 0 R >>".to_vec();
    let kids: Vec<String> = page_ids.iter().map(|i| format!("{i} 0 R")).collect();
    objects[1] = format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), page_ids.len()).into_bytes();

    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets = Vec::new();
    for (i, obj) in objects.iter().enumerate() {
        offsets.push(out.len());
        write!(out, "{} 0 obj\n", i + 1).unwrap();
        out.extend_from_slice(obj);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    write!(out, "xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).unwrap();
    for off in offsets {
        write!(out, "{off:010} 00000 n \n").unwrap();
    }
    write!(out, "trailer\n<< /Size {} /Root 1 0 R /Info {info_id} 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).unwrap();
    crate::imaging::write_atomic(path, &out)
}
