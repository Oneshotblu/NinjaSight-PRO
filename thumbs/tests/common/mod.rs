//! Test helpers shared by tests/render.rs and examples/harness.rs.
#![allow(dead_code)]

use image::{codecs::jpeg::JpegEncoder, ExtendedColorType, RgbImage};
use std::io::Write;
use zip::{write::SimpleFileOptions, ZipWriter};

/// 800x600 warm gradient with a dark ring, no blue (the badge accent must stand out).
pub fn make_jpeg() -> Vec<u8> {
    let img = RgbImage::from_fn(800, 600, |x, y| {
        let (dx, dy) = (x as f32 - 400.0, y as f32 - 300.0);
        let ring = ((dx * dx + dy * dy).sqrt() as u32 / 25) % 2 == 0;
        let (r, g) = (120 + (x * 130 / 800) as u8, 70 + (y * 110 / 600) as u8);
        if ring { image::Rgb([r, g, 30]) } else { image::Rgb([r / 2, g / 2, 20]) }
    });
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 85)
        .encode(img.as_raw(), 800, 600, ExtendedColorType::Rgb8)
        .unwrap();
    out
}

/// Builds a .pvp ZIP in memory, either with `preview.jpg` or only with `original_image/x.jpg`.
pub fn make_pvp(with_preview: bool) -> Vec<u8> {
    let jpg = make_jpeg();
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opt = SimpleFileOptions::default();
    zip.start_file("manifest.json", opt).unwrap();
    zip.write_all(b"{\"version\":1}").unwrap();
    zip.start_file("annotations.json", opt).unwrap();
    zip.write_all(b"[]").unwrap();
    zip.start_file("original_image/x.jpg", opt).unwrap();
    zip.write_all(&jpg).unwrap();
    if with_preview {
        zip.start_file("preview.jpg", opt).unwrap();
        zip.write_all(&jpg).unwrap();
    }
    zip.finish().unwrap().into_inner()
}
