//! The application icon: a brushed-metal badge in steel grey and deep blue with
//! a chrome lens and a six-blade aperture. Drawn in code at any size, used for
//! the window/taskbar icon, the start screen, the installer and (through
//! `--make-icon`) the .ico embedded in the executable.

use image::RgbaImage;
use tiny_skia::{Color, FillRule, GradientStop, LinearGradient, Mask, Paint, PathBuilder, Pixmap, Point, RadialGradient, SpreadMode, Stroke, Transform};

fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color::from_rgba8(r, g, b, a)
}

fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let k = 0.5523 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn shader_paint(shader: Option<tiny_skia::Shader<'static>>) -> Paint<'static> {
    let mut p = Paint::default();
    p.anti_alias = true;
    if let Some(s) = shader {
        p.shader = s;
    }
    p
}

fn lin(x0: f32, y0: f32, x1: f32, y1: f32, stops: Vec<(f32, Color)>) -> Option<tiny_skia::Shader<'static>> {
    LinearGradient::new(Point::from_xy(x0, y0), Point::from_xy(x1, y1), stops.into_iter().map(|(p, c)| GradientStop::new(p, c)).collect(), SpreadMode::Pad, Transform::identity())
}

fn rad(cx: f32, cy: f32, r: f32, fx: f32, fy: f32, stops: Vec<(f32, Color)>) -> Option<tiny_skia::Shader<'static>> {
    RadialGradient::new(Point::from_xy(fx, fy), 0.0, Point::from_xy(cx, cy), r, stops.into_iter().map(|(p, c)| GradientStop::new(p, c)).collect(), SpreadMode::Pad, Transform::identity())
}

/// Renders the fallback (drawn) icon at `size` x `size` pixels (straight alpha).
pub fn render_procedural(size: u32) -> RgbaImage {
    let size = size.max(16);
    let s = size as f32;
    let mut pm = Pixmap::new(size, size).unwrap();
    let id = Transform::identity();
    let m = s * 0.035;
    let (bx, by, bw) = (m, m, s - 2.0 * m);
    let radius = bw * 0.23;
    let badge = rounded_rect(bx, by, bw, bw, radius).unwrap();

    // Drop shadow
    if let Some(sh) = rounded_rect(bx + s * 0.01, by + s * 0.025, bw, bw, radius) {
        pm.fill_path(&sh, &shader_paint(Some(tiny_skia::Shader::SolidColor(rgba(0, 0, 0, 70)))), FillRule::Winding, id, None);
    }
    // Metallic body: steel grey (top-left) to deep blue (bottom-right).
    let body = lin(bx, by, bx + bw, by + bw, vec![
        (0.0, rgba(214, 222, 232, 255)),
        (0.35, rgba(142, 157, 178, 255)),
        (0.62, rgba(70, 101, 152, 255)),
        (1.0, rgba(18, 40, 92, 255)),
    ]);
    pm.fill_path(&badge, &shader_paint(body), FillRule::Winding, id, None);

    // Brushed-metal texture: fine horizontal streaks clipped to the badge.
    let mut mask = Mask::new(size, size).unwrap();
    mask.fill_path(&badge, FillRule::Winding, true, id);
    if size >= 48 {
        let mut seed = 0x9E37_79B9u32;
        let step = (s / 128.0).max(1.0);
        let mut y = by;
        while y < by + bw {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let a = (seed % 22) as u8;
            let light = seed & 1 == 0;
            let mut pb = PathBuilder::new();
            pb.move_to(bx, y);
            pb.line_to(bx + bw, y);
            if let Some(p) = pb.finish() {
                let c = if light { rgba(255, 255, 255, a) } else { rgba(0, 20, 50, a) };
                let paint = shader_paint(Some(tiny_skia::Shader::SolidColor(c)));
                pm.stroke_path(&p, &paint, &Stroke { width: step * 0.6, ..Default::default() }, id, Some(&mask));
            }
            y += step;
        }
    }
    // Gloss over the upper half.
    if let Some(g) = PathBuilder::from_oval(tiny_skia::Rect::from_xywh(bx - bw * 0.25, by - bw * 0.62, bw * 1.5, bw * 1.05).unwrap()) {
        let gl = lin(0.0, by, 0.0, by + bw * 0.45, vec![(0.0, rgba(255, 255, 255, 110)), (1.0, rgba(255, 255, 255, 0))]);
        pm.fill_path(&g, &shader_paint(gl), FillRule::Winding, id, Some(&mask));
    }
    // Bevelled rim: light on top, dark at the bottom.
    let rim = lin(0.0, by, 0.0, by + bw, vec![(0.0, rgba(255, 255, 255, 200)), (0.5, rgba(190, 205, 225, 90)), (1.0, rgba(5, 18, 48, 220))]);
    pm.stroke_path(&badge, &shader_paint(rim), &Stroke { width: (s * 0.022).max(1.0), ..Default::default() }, id, None);

    // Chrome lens ring.
    let (cx, cy) = (s * 0.5, s * 0.5);
    let ro = s * 0.305;
    if let Some(ring) = PathBuilder::from_circle(cx, cy, ro) {
        let shadow = PathBuilder::from_circle(cx, cy + s * 0.018, ro).unwrap();
        pm.fill_path(&shadow, &shader_paint(Some(tiny_skia::Shader::SolidColor(rgba(0, 10, 35, 110)))), FillRule::Winding, id, None);
        let chrome = lin(cx - ro, cy - ro, cx + ro, cy + ro, vec![
            (0.0, rgba(250, 252, 255, 255)),
            (0.3, rgba(170, 182, 198, 255)),
            (0.55, rgba(235, 240, 246, 255)),
            (0.8, rgba(96, 110, 132, 255)),
            (1.0, rgba(40, 52, 76, 255)),
        ]);
        pm.fill_path(&ring, &shader_paint(chrome), FillRule::Winding, id, None);
    }
    // Inner dark bezel.
    let rb = ro * 0.80;
    if let Some(bz) = PathBuilder::from_circle(cx, cy, rb) {
        pm.fill_path(&bz, &shader_paint(Some(tiny_skia::Shader::SolidColor(rgba(14, 22, 40, 255)))), FillRule::Winding, id, None);
    }
    // Blue glass.
    let rg = ro * 0.72;
    if let Some(glass) = PathBuilder::from_circle(cx, cy, rg) {
        let sh = rad(cx, cy, rg, cx - rg * 0.3, cy - rg * 0.35, vec![
            (0.0, rgba(120, 196, 255, 255)),
            (0.45, rgba(36, 108, 214, 255)),
            (1.0, rgba(6, 28, 82, 255)),
        ]);
        pm.fill_path(&glass, &shader_paint(sh), FillRule::Winding, id, None);
    }
    // Six aperture blades leaving a hexagonal opening.
    let rh = rg * 0.42;
    let hex: Vec<(f32, f32)> = (0..6)
        .map(|i| {
            let a = (i as f32 * 60.0 + 15.0).to_radians();
            (cx + rh * a.cos(), cy + rh * a.sin())
        })
        .collect();
    let mut glass_mask = Mask::new(size, size).unwrap();
    glass_mask.fill_path(&PathBuilder::from_circle(cx, cy, rg).unwrap(), FillRule::Winding, true, id);
    for i in 0..6 {
        let (x0, y0) = hex[i];
        let (x1, y1) = hex[(i + 1) % 6];
        // Blade: from one hexagon edge out towards the rim, swept a little.
        let a0 = (i as f32 * 60.0 + 15.0 - 40.0).to_radians();
        let a1 = (i as f32 * 60.0 + 75.0 - 40.0).to_radians();
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y1);
        pb.line_to(cx + rg * 1.1 * a1.cos(), cy + rg * 1.1 * a1.sin());
        pb.line_to(cx + rg * 1.1 * a0.cos(), cy + rg * 1.1 * a0.sin());
        pb.close();
        if let Some(p) = pb.finish() {
            let shade = 26 + (i as u8 * 9);
            let blade = lin(x0, y0, cx + rg * a0.cos(), cy + rg * a0.sin(), vec![(0.0, rgba(shade, shade + 30, shade + 70, 235)), (1.0, rgba(8, 18, 44, 245))]);
            pm.fill_path(&p, &shader_paint(blade), FillRule::Winding, id, Some(&glass_mask));
            pm.stroke_path(&p, &shader_paint(Some(tiny_skia::Shader::SolidColor(rgba(150, 200, 255, 90)))), &Stroke { width: (s * 0.004).max(0.5), ..Default::default() }, id, Some(&glass_mask));
        }
    }
    // Glass highlight.
    if let Some(hl) = PathBuilder::from_oval(tiny_skia::Rect::from_xywh(cx - rg * 0.62, cy - rg * 0.78, rg * 0.7, rg * 0.42).unwrap()) {
        let g = lin(0.0, cy - rg * 0.78, 0.0, cy - rg * 0.36, vec![(0.0, rgba(255, 255, 255, 170)), (1.0, rgba(255, 255, 255, 0))]);
        pm.fill_path(&hl, &shader_paint(g), FillRule::Winding, id, Some(&glass_mask));
    }
    if let Some(dot) = PathBuilder::from_circle(cx + rg * 0.42, cy + rg * 0.40, rg * 0.07) {
        pm.fill_path(&dot, &shader_paint(Some(tiny_skia::Shader::SolidColor(rgba(255, 255, 255, 150)))), FillRule::Winding, id, None);
    }
    crate::render::rgba_from_pixmap(pm)
}

/// The product icon (assets/icon.png, embedded in the program) at `size` pixels.
pub fn render_icon(size: u32) -> RgbaImage {
    static SRC: std::sync::OnceLock<Option<RgbaImage>> = std::sync::OnceLock::new();
    let src = SRC.get_or_init(|| image::load_from_memory(include_bytes!("../assets/icon.png")).ok().map(|i| i.into_rgba8()));
    match src {
        Some(img) => {
            let size = size.max(8);
            if img.width() == size {
                img.clone()
            } else {
                crate::imaging::resize_rgba(img, size, size, None, crate::imaging::Filter::Lanczos)
            }
        }
        None => render_procedural(size),
    }
}

/// Turns the artwork in `dir/icon-source.png` into the product icon: the flat
/// background around the badge becomes transparent (flood fill from the corners),
/// the badge is cropped and padded to a square. Falls back to the drawn icon.
fn prepare_source(dir: &std::path::Path) -> RgbaImage {
    let Ok(img) = image::open(dir.join("icon-source.png")).map(|i| i.into_rgba8()) else {
        return render_procedural(1024);
    };
    let (w, h) = img.dimensions();
    let corners = [img.get_pixel(0, 0).0, img.get_pixel(w - 1, 0).0, img.get_pixel(0, h - 1).0, img.get_pixel(w - 1, h - 1).0];
    let bg = [0, 1, 2].map(|c| (corners.iter().map(|p| p[c] as u32).sum::<u32>() / 4) as i32);
    let close = |p: &[u8; 4]| -> bool {
        let d = (p[0] as i32 - bg[0]).abs() + (p[1] as i32 - bg[1]).abs() + (p[2] as i32 - bg[2]).abs();
        d < 54 || p[3] < 20
    };
    let mut outside = vec![false; (w * h) as usize];
    let mut stack: Vec<(u32, u32)> = vec![(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)];
    while let Some((x, y)) = stack.pop() {
        let i = (y * w + x) as usize;
        if outside[i] || !close(&img.get_pixel(x, y).0) {
            continue;
        }
        outside[i] = true;
        if x > 0 {
            stack.push((x - 1, y));
        }
        if y > 0 {
            stack.push((x, y - 1));
        }
        if x + 1 < w {
            stack.push((x + 1, y));
        }
        if y + 1 < h {
            stack.push((x, y + 1));
        }
    }
    let mut out = img.clone();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            if outside[i] {
                out.get_pixel_mut(x, y).0 = [0, 0, 0, 0];
            } else {
                // Soften the rim: pixels next to the outside get partial alpha.
                let mut n = 0;
                for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx >= 0 && ny >= 0 && (nx as u32) < w && (ny as u32) < h && outside[(ny as u32 * w + nx as u32) as usize] {
                        n += 1;
                    }
                }
                if n > 0 {
                    out.get_pixel_mut(x, y).0[3] = (255 - n * 60).max(90) as u8;
                }
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    if x1 <= x0 || y1 <= y0 {
        return render_procedural(1024);
    }
    let cropped = image::imageops::crop_imm(&out, x0, y0, x1 - x0 + 1, y1 - y0 + 1).to_image();
    let side = cropped.width().max(cropped.height());
    let pad = (side as f32 * 0.03) as u32;
    let full = side + 2 * pad;
    let mut sq = RgbaImage::new(full, full);
    image::imageops::overlay(&mut sq, &cropped, (pad + (side - cropped.width()) / 2) as i64, (pad + (side - cropped.height()) / 2) as i64);
    sq
}

/// Writes assets/icon.png (512 px, transparent background) and a multi-size
/// .ico (PNG-compressed entries) from assets/icon-source.png.
pub fn write_icon_files(dir: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let master = prepare_source(dir);
    let scaled = |sz: u32| crate::imaging::resize_rgba(&master, sz, sz, None, crate::imaging::Filter::Lanczos);
    let sizes = [16u32, 20, 24, 32, 40, 48, 64, 96, 128, 256];
    let mut images = Vec::new();
    for &sz in &sizes {
        let img = scaled(sz);
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(img).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| e.to_string())?;
        images.push((sz, png));
    }
    let mut ico = Vec::new();
    ico.extend_from_slice(&[0, 0, 1, 0]);
    ico.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (sz, png) in &images {
        let b = if *sz >= 256 { 0u8 } else { *sz as u8 };
        ico.extend_from_slice(&[b, b, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for (_, png) in &images {
        ico.extend_from_slice(png);
    }
    std::fs::write(dir.join("icon.ico"), ico).map_err(|e| e.to_string())?;
    scaled(512).save(dir.join("icon.png")).map_err(|e| e.to_string())?;
    Ok(())
}