//! Pure thumbnail rendering: .pvp bytes in, opaque RGBA image out. No COM here.

use image::{
    imageops::{resize, FilterType},
    ImageFormat, Rgba, RgbaImage,
};
use std::io::{Cursor, Read};
use zip::ZipArchive;

/// Largest single ZIP entry we are willing to inflate (a preview or a JPEG original).
const MAX_ENTRY: u64 = 128 << 20;

const ACCENT: [f32; 3] = [47.0, 125.0, 225.0]; // #2F7DE1
const WHITE: [f32; 3] = [255.0, 255.0, 255.0];

// 5x7 glyphs, one row per entry, bit 4 = leftmost column.
const GLYPH_P: [u8; 7] = [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000];
const GLYPH_V: [u8; 7] = [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100];

fn read_entry(zip: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<Vec<u8>, String> {
    let mut f = zip.by_name(name).map_err(|e| format!("{name}: {e}"))?;
    if f.size() > MAX_ENTRY {
        return Err(format!("{name}: entry too large"));
    }
    let mut buf = Vec::with_capacity(f.size() as usize);
    f.by_ref().take(MAX_ENTRY).read_to_end(&mut buf).map_err(|e| format!("{name}: {e}"))?;
    Ok(buf)
}

fn decode_jpeg(bytes: &[u8]) -> Result<RgbaImage, String> {
    image::load_from_memory_with_format(bytes, ImageFormat::Jpeg)
        .map(|i| i.to_rgba8())
        .map_err(|e| e.to_string())
}

/// Render the Explorer thumbnail of a `.pvp` file: its picture fitted in `cx`x`cx` plus a "PVP" patch.
pub fn render_thumbnail(pvp_bytes: &[u8], cx: u32) -> Result<RgbaImage, String> {
    if cx == 0 {
        return Err("cx is 0".into());
    }
    let mut zip = ZipArchive::new(Cursor::new(pvp_bytes)).map_err(|e| format!("not a zip: {e}"))?;

    // Candidates in order: the flattened preview, then any JPEG original.
    let mut candidates = vec!["preview.jpg".to_string()];
    let mut originals: Vec<String> = zip
        .file_names()
        .filter_map(Result::ok)
        .filter(|n| {
            let l = n.to_ascii_lowercase();
            l.starts_with("original_image/") && (l.ends_with(".jpg") || l.ends_with(".jpeg"))
        })
        .map(|n| n.into_owned())
        .collect();
    originals.sort();
    candidates.extend(originals);

    let mut img = None;
    let mut last_err = String::from("no preview.jpg and no JPEG in original_image/");
    for name in &candidates {
        match read_entry(&mut zip, name).and_then(|b| decode_jpeg(&b)) {
            Ok(i) => {
                img = Some(i);
                break;
            }
            Err(e) => last_err = e,
        }
    }
    let src = img.ok_or(last_err)?;
    let (w, h) = src.dimensions();
    if w == 0 || h == 0 {
        return Err("empty image".into());
    }

    let k = cx as f64 / w.max(h) as f64;
    let nw = ((w as f64 * k).round() as u32).clamp(1, cx);
    let nh = ((h as f64 * k).round() as u32).clamp(1, cx);
    let mut out = if (nw, nh) == (w, h) { src } else { resize(&src, nw, nh, FilterType::Lanczos3) };
    for p in out.pixels_mut() {
        p.0[3] = 255;
    }
    draw_badge(&mut out);
    Ok(out)
}

fn blend(img: &mut RgbaImage, x: u32, y: u32, c: [f32; 3], a: f32) {
    if a <= 0.0 || x >= img.width() || y >= img.height() {
        return;
    }
    let p = img.get_pixel_mut(x, y);
    for i in 0..3 {
        p.0[i] = (p.0[i] as f32 * (1.0 - a) + c[i] * a).round().clamp(0.0, 255.0) as u8;
    }
    p.0[3] = 255;
}

/// Is the point inside the rounded rectangle [x0,x1) x [y0,y1) with corner radius r?
fn inside(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> bool {
    if px < x0 || px >= x1 || py < y0 || py >= y1 {
        return false;
    }
    let cx = px.clamp(x0 + r, x1 - r);
    let cy = py.clamp(y0 + r, y1 - r);
    let (dx, dy) = (px - cx, py - cy);
    dx * dx + dy * dy <= r * r
}

/// Fill a rounded rectangle with 4x4 supersampling for smooth corners.
fn fill_round_rect(img: &mut RgbaImage, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, c: [f32; 3]) {
    for py in y0.floor().max(0.0) as u32..y1.ceil().max(0.0) as u32 {
        for px in x0.floor().max(0.0) as u32..x1.ceil().max(0.0) as u32 {
            let mut hit = 0;
            for sy in 0..4 {
                for sx in 0..4 {
                    let (fx, fy) = (px as f32 + (sx as f32 + 0.5) / 4.0, py as f32 + (sy as f32 + 0.5) / 4.0);
                    hit += inside(fx, fy, x0, y0, x1, y1, r) as u32;
                }
            }
            blend(img, px, py, c, hit as f32 / 16.0);
        }
    }
}

fn draw_badge(img: &mut RgbaImage) {
    let (w, h) = img.dimensions();
    let short = w.min(h);
    let ph = ((short as f32 * 0.22).round() as u32).max(10); // patch height
    let s = ((ph * 2 / 3) / 7).max(1); // glyph scale
    let (text_w, text_h) = (17 * s, 7 * s); // P V P with one blank column between glyphs
    let pad = ph.saturating_sub(text_h) / 2;
    let pw = text_w + 2 * pad;
    let inset = ((short as f32 * 0.04).round() as u32).max(1);
    let x0 = w.saturating_sub(pw + inset);
    let y0 = h.saturating_sub(ph + inset);

    let border = (ph / 20).max(1) as f32;
    let r = (ph as f32 / 4.0).max(2.0);
    let (fx0, fy0, fx1, fy1) = (x0 as f32, y0 as f32, (x0 + pw) as f32, (y0 + ph) as f32);
    fill_round_rect(img, fx0, fy0, fx1, fy1, r, WHITE);
    fill_round_rect(img, fx0 + border, fy0 + border, fx1 - border, fy1 - border, (r - border).max(0.0), ACCENT);

    for (i, glyph) in [GLYPH_P, GLYPH_V, GLYPH_P].iter().enumerate() {
        let gx = x0 + pad + i as u32 * 6 * s;
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..5u32 {
                if bits >> (4 - col) & 1 == 1 {
                    for dy in 0..s {
                        for dx in 0..s {
                            let (px, py) = (gx + col * s + dx, y0 + pad + row as u32 * s + dy);
                            if px < w && py < h {
                                img.put_pixel(px, py, Rgba([255, 255, 255, 255]));
                            }
                        }
                    }
                }
            }
        }
    }
}
