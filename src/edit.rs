//! Photo corrections of the Edit mode: crop, perspective correction, curves,
//! automatic levels / colour, white balance, brightness / contrast /
//! saturation, and saving the result (overwrite the original or save a copy).

use crate::annot::{Annotation, Handle, P, R, Shape, Style, drag_handle, handles};
use crate::app::*;
use crate::canvas::{to_image, to_screen};
use crate::i18n::tr;
use crate::icons;
use crate::imaging::{self, EncodeSettings, OutFormat};
use eframe::egui::{self, Color32, CornerRadius, PointerButton, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};
use image::RgbaImage;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Colour adjustments
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Adjust {
    pub temperature: f32,
    pub tint: f32,
    /// White-balance gains (auto / picked neutral point).
    pub wb: [f32; 3],
    /// Levels: input black / white point per channel (0..255).
    pub black: [f32; 3],
    pub white: [f32; 3],
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
    /// Curves: 0 = RGB (master), 1 = red, 2 = green, 3 = blue. Points in 0..1.
    pub curves: [Vec<[f32; 2]>; 4],
    /// Edge-aware sharpening (0..100).
    pub sharpness: f32,
}

impl Default for Adjust {
    fn default() -> Self {
        let c = vec![[0.0, 0.0], [1.0, 1.0]];
        Self {
            sharpness: 0.0,
            temperature: 0.0,
            tint: 0.0,
            wb: [1.0; 3],
            black: [0.0; 3],
            white: [255.0; 3],
            brightness: 0.0,
            contrast: 0.0,
            saturation: 0.0,
            curves: [c.clone(), c.clone(), c.clone(), c],
        }
    }
}

/// Monotone cubic (Fritsch-Carlson) interpolation through the curve points.
pub fn eval_curve(pts: &[[f32; 2]], x: f32) -> f32 {
    let n = pts.len();
    if n < 2 {
        return x;
    }
    if x <= pts[0][0] {
        return pts[0][1];
    }
    if x >= pts[n - 1][0] {
        return pts[n - 1][1];
    }
    let d: Vec<f32> = (0..n - 1).map(|i| (pts[i + 1][1] - pts[i][1]) / (pts[i + 1][0] - pts[i][0]).max(1e-6)).collect();
    let mut m = vec![0.0f32; n];
    m[0] = d[0];
    m[n - 1] = d[n - 2];
    for i in 1..n - 1 {
        m[i] = if d[i - 1] * d[i] <= 0.0 { 0.0 } else { (d[i - 1] + d[i]) / 2.0 };
    }
    for i in 0..n - 1 {
        if d[i].abs() < 1e-9 {
            m[i] = 0.0;
            m[i + 1] = 0.0;
        } else {
            let a = m[i] / d[i];
            let b = m[i + 1] / d[i];
            let s = a * a + b * b;
            if s > 9.0 {
                let t = 3.0 / s.sqrt();
                m[i] = t * a * d[i];
                m[i + 1] = t * b * d[i];
            }
        }
    }
    let k = (0..n - 1).find(|&i| x <= pts[i + 1][0]).unwrap_or(n - 2);
    let h = (pts[k + 1][0] - pts[k][0]).max(1e-6);
    let t = (x - pts[k][0]) / h;
    let (t2, t3) = (t * t, t * t * t);
    let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
    let h10 = t3 - 2.0 * t2 + t;
    let h01 = -2.0 * t3 + 3.0 * t2;
    let h11 = t3 - t2;
    h00 * pts[k][1] + h10 * h * m[k] + h01 * pts[k + 1][1] + h11 * h * m[k + 1]
}

impl Adjust {
    pub fn is_identity(&self) -> bool {
        *self == Adjust::default()
    }

    pub fn luts(&self) -> [[u8; 256]; 3] {
        let t = self.temperature / 100.0;
        let ti = self.tint / 100.0;
        let gains = [1.0 + 0.3 * t, 1.0 - 0.25 * ti, 1.0 - 0.3 * t];
        let mut out = [[0u8; 256]; 3];
        for c in 0..3 {
            for x in 0..256 {
                let mut v = x as f32 / 255.0 * self.wb[c] * gains[c];
                v = (v * 255.0 - self.black[c]) / (self.white[c] - self.black[c]).max(1.0);
                v = v.clamp(0.0, 1.0);
                v = eval_curve(&self.curves[c + 1], v);
                v = eval_curve(&self.curves[0], v);
                v += self.brightness / 200.0;
                v = (v - 0.5) * (1.0 + self.contrast / 100.0) + 0.5;
                out[c][x] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
        out
    }

    pub fn apply(&self, img: &RgbaImage) -> RgbaImage {
        let luts = self.luts();
        let sat = 1.0 + self.saturation / 100.0;
        let mut out = img.clone();
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8);
        let data: &mut [u8] = out.as_mut();
        let chunk = (data.len() / 4 / threads + 1) * 4;
        std::thread::scope(|s| {
            for part in data.chunks_mut(chunk) {
                let luts = &luts;
                s.spawn(move || {
                    for p in part.chunks_exact_mut(4) {
                        let mut r = luts[0][p[0] as usize] as f32;
                        let mut g = luts[1][p[1] as usize] as f32;
                        let mut b = luts[2][p[2] as usize] as f32;
                        if (sat - 1.0).abs() > 1e-4 {
                            let l = 0.299 * r + 0.587 * g + 0.114 * b;
                            r = l + (r - l) * sat;
                            g = l + (g - l) * sat;
                            b = l + (b - l) * sat;
                        }
                        p[0] = r.round().clamp(0.0, 255.0) as u8;
                        p[1] = g.round().clamp(0.0, 255.0) as u8;
                        p[2] = b.round().clamp(0.0, 255.0) as u8;
                    }
                });
            }
        });
        imaging::sharpen_smart(&mut out, self.sharpness);
        out
    }
}

/// Correction for screenshots taken on HDR monitors, which usually come out
/// washed out (grey blacks, flat contrast, pale colours) or too bright: sets
/// levels, a mid-tone curve and saturation from the picture itself. The result
/// is a normal adjustment, so it can be fine-tuned before applying.
pub fn hdr_fix(img: &RgbaImage) -> Adjust {
    hdr_fix_strength(img, HDR_DEFAULT)
}

/// Default strength of the HDR correction (0..100).
pub const HDR_DEFAULT: f32 = 50.0;

/// Copies the HDR correction (levels, mid-tone curve, saturation) into `a`,
/// keeping everything else the person set (white balance, brightness, sharpness…).
pub fn apply_hdr(a: &mut Adjust, fix: &Adjust) {
    a.black = fix.black;
    a.white = fix.white;
    a.curves[0] = fix.curves[0].clone();
    a.saturation = fix.saturation;
}

/// HDR correction at `strength` (0 = none, 50 = the standard gentle fix, 100 = strong).
pub fn hdr_fix_strength(img: &RgbaImage, strength: f32) -> Adjust {
    let k = (strength / 100.0).clamp(0.0, 1.0);
    let mut h = [0u64; 256];
    let mut sat_sum = 0.0f64;
    let mut n = 0u64;
    for p in img.as_raw().chunks_exact(4).step_by(3) {
        let l = (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) as usize;
        h[l.min(255)] += 1;
        let mx = p[0].max(p[1]).max(p[2]) as f64;
        let mn = p[0].min(p[1]).min(p[2]) as f64;
        if mx > 0.0 {
            sat_sum += (mx - mn) / mx;
        }
        n += 1;
    }
    let n = n.max(1);
    let lo = percentile(&h, n, 0.002);
    let hi = percentile(&h, n, 0.998).max(lo + 40.0).min(255.0);
    let median = percentile(&h, n, 0.5);
    // Gentle on purpose (1.2.3): a strong correction burned the colours. Only part
    // of the grey haze is removed, highlights are never clipped, the mid-tones are
    // darkened a little and colours get at most a light boost.
    // At strength 50: black = 0.7 × the darkest tones (max 45), white halfway.
    let mut a = Adjust::default();
    a.black = [(lo * 1.4 * k).min(90.0 * k); 3];
    a.white = [(255.0 - (255.0 - hi) * k).max(255.0 - 60.0 * k); 3];
    // Mid-tones: HDR captures are usually too light; move the median towards ~45%.
    let m = ((median - a.black[0]) / (a.white[0] - a.black[0]).max(1.0)).clamp(0.05, 0.95);
    let full = (0.45f32.ln() / m.ln()).clamp(1.0, 1.8);
    let gamma = 1.0 + (full - 1.0) * k;
    if gamma > 1.02 {
        a.curves[0] = (0..=8).map(|i| {
            let x = i as f32 / 8.0;
            [x, x.powf(gamma)]
        }).collect();
    }
    // Colour: only pictures that are clearly pale get a little more saturation.
    let mean_sat = (sat_sum / n as f64) as f32;
    let base_sat = if mean_sat < 0.10 { 10.0 } else if mean_sat < 0.18 { 5.0 } else { 0.0 };
    a.saturation = base_sat * 2.0 * k;
    a.contrast = 0.0;
    a
}

fn percentile(hist: &[u64; 256], total: u64, q: f64) -> f32 {
    let target = (total as f64 * q) as u64;
    let mut acc = 0;
    for (i, h) in hist.iter().enumerate() {
        acc += h;
        if acc > target {
            return i as f32;
        }
    }
    255.0
}

/// Automatic levels: stretches the overall brightness range (same for all channels).
pub fn auto_levels(img: &RgbaImage) -> ([f32; 3], [f32; 3]) {
    let mut h = [0u64; 256];
    for p in img.as_raw().chunks_exact(4) {
        let l = (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) as usize;
        h[l.min(255)] += 1;
    }
    let n = (img.width() * img.height()) as u64;
    let lo = percentile(&h, n, 0.005);
    let hi = percentile(&h, n, 0.995).max(lo + 10.0);
    ([lo; 3], [hi; 3])
}

/// Automatic colour: stretches each channel separately (removes colour casts).
pub fn auto_color(img: &RgbaImage) -> ([f32; 3], [f32; 3]) {
    let mut h = [[0u64; 256]; 3];
    for p in img.as_raw().chunks_exact(4) {
        for c in 0..3 {
            h[c][p[c] as usize] += 1;
        }
    }
    let n = (img.width() * img.height()) as u64;
    let mut lo = [0.0; 3];
    let mut hi = [255.0; 3];
    for c in 0..3 {
        lo[c] = percentile(&h[c], n, 0.005);
        hi[c] = percentile(&h[c], n, 0.995).max(lo[c] + 10.0);
    }
    (lo, hi)
}

/// Automatic white balance (grey world).
pub fn auto_wb(img: &RgbaImage) -> [f32; 3] {
    let mut sum = [0f64; 3];
    let mut n = 0f64;
    for p in img.as_raw().chunks_exact(4) {
        let mx = p[0].max(p[1]).max(p[2]);
        let mn = p[0].min(p[1]).min(p[2]);
        if mx < 250 && mn > 5 {
            for c in 0..3 {
                sum[c] += p[c] as f64;
            }
            n += 1.0;
        }
    }
    if n < 1.0 {
        return [1.0; 3];
    }
    let mean = [sum[0] / n, sum[1] / n, sum[2] / n];
    let grey = (mean[0] + mean[1] + mean[2]) / 3.0;
    [0, 1, 2].map(|c| (grey / mean[c].max(1.0)).clamp(0.5, 2.0) as f32)
}

/// White balance from a point that should be neutral grey.
pub fn pick_wb(img: &RgbaImage, p: P) -> [f32; 3] {
    let (w, h) = (img.width() as i64, img.height() as i64);
    let (cx, cy) = (p.x as i64, p.y as i64);
    let mut sum = [0f64; 3];
    let mut n = 0.0;
    for y in (cy - 3).max(0)..=(cy + 3).min(h - 1) {
        for x in (cx - 3).max(0)..=(cx + 3).min(w - 1) {
            let px = img.get_pixel(x as u32, y as u32).0;
            for c in 0..3 {
                sum[c] += px[c] as f64;
            }
            n += 1.0;
        }
    }
    if n < 1.0 {
        return [1.0; 3];
    }
    let mean = [sum[0] / n, sum[1] / n, sum[2] / n];
    let grey = (mean[0] + mean[1] + mean[2]) / 3.0;
    [0, 1, 2].map(|c| (grey / mean[c].max(1.0)).clamp(0.4, 2.5) as f32)
}

// ---------------------------------------------------------------------------
// Perspective
// ---------------------------------------------------------------------------

/// Homography mapping the four `src` points onto the four `dst` points.
pub fn homography(src: [P; 4], dst: [P; 4]) -> Option<[f64; 9]> {
    let mut a = [[0f64; 9]; 8];
    for i in 0..4 {
        let (x, y) = (src[i].x as f64, src[i].y as f64);
        let (u, v) = (dst[i].x as f64, dst[i].y as f64);
        a[2 * i] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
        a[2 * i + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
    }
    for col in 0..8 {
        let piv = (col..8).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[piv][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, piv);
        for row in 0..8 {
            if row != col {
                let f = a[row][col] / a[col][col];
                for k in col..9 {
                    a[row][k] -= f * a[col][k];
                }
            }
        }
    }
    let mut h = [0f64; 9];
    for i in 0..8 {
        h[i] = a[i][8] / a[i][i];
    }
    h[8] = 1.0;
    Some(h)
}

pub fn apply_h(h: &[f64; 9], p: P) -> P {
    let (x, y) = (p.x as f64, p.y as f64);
    let w = h[6] * x + h[7] * y + h[8];
    let w = if w.abs() < 1e-12 { 1e-12 } else { w };
    P::new(((h[0] * x + h[1] * y + h[2]) / w) as f32, ((h[3] * x + h[4] * y + h[5]) / w) as f32)
}

/// Straightens the quadrilateral `quad` (TL, TR, BR, BL) into a rectangle.
/// Returns the new picture and the mapping from old to new coordinates.
pub fn warp_perspective(img: &RgbaImage, quad: [P; 4]) -> Result<(RgbaImage, [f64; 9]), String> {
    let w = quad[0].dist(quad[1]).max(quad[3].dist(quad[2])).round().max(2.0);
    let h = quad[0].dist(quad[3]).max(quad[1].dist(quad[2])).round().max(2.0);
    let limit = (img.width().max(img.height()) * 2) as f32;
    let (w, h) = (w.min(limit) as u32, h.min(limit) as u32);
    let dst = [P::new(0.0, 0.0), P::new(w as f32, 0.0), P::new(w as f32, h as f32), P::new(0.0, h as f32)];
    let inv = homography(dst, quad).ok_or("The four points do not form a valid shape.")?;
    let fwd = homography(quad, dst).ok_or("The four points do not form a valid shape.")?;
    let mut out = RgbaImage::new(w, h);
    let (sw, sh) = (img.width() as i64, img.height() as i64);
    let src = img.as_raw();
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8);
    let rows_per = (h as usize / threads) + 1;
    let row_bytes = w as usize * 4;
    std::thread::scope(|s| {
        for (ci, part) in out.as_mut().chunks_mut(rows_per * row_bytes).enumerate() {
            let inv = &inv;
            s.spawn(move || {
                for (ry, row) in part.chunks_mut(row_bytes).enumerate() {
                    let y = (ci * rows_per + ry) as f32 + 0.5;
                    for x in 0..w as usize {
                        let sp = apply_h(inv, P::new(x as f32 + 0.5, y));
                        let (fx, fy) = (sp.x - 0.5, sp.y - 0.5);
                        let (x0, y0) = (fx.floor() as i64, fy.floor() as i64);
                        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
                        let get = |xx: i64, yy: i64, c: usize| -> f32 {
                            let xx = xx.clamp(0, sw - 1) as usize;
                            let yy = yy.clamp(0, sh - 1) as usize;
                            src[(yy * sw as usize + xx) * 4 + c] as f32
                        };
                        for c in 0..4 {
                            let a = get(x0, y0, c) * (1.0 - tx) + get(x0 + 1, y0, c) * tx;
                            let b = get(x0, y0 + 1, c) * (1.0 - tx) + get(x0 + 1, y0 + 1, c) * tx;
                            row[x * 4 + c] = (a * (1.0 - ty) + b * ty).round().clamp(0.0, 255.0) as u8;
                        }
                    }
                }
            });
        }
    });
    Ok((out, fwd))
}

/// Sine and cosine of `angle_deg`, exact at multiples of 90°: a quarter turn must
/// copy pixels instead of blending them across a 1-px seam.
fn sin_cos(angle_deg: f32) -> (f32, f32) {
    let q = (angle_deg / 90.0).round();
    if (angle_deg - q * 90.0).abs() < 0.01 {
        return match (q as i64).rem_euclid(4) {
            0 => (0.0, 1.0),
            1 => (1.0, 0.0),
            2 => (0.0, -1.0),
            _ => (-1.0, 0.0),
        };
    }
    angle_deg.to_radians().sin_cos()
}

/// The crop's size after rounding (the produced picture's dimensions).
fn crop_size(r: R) -> (u32, u32) {
    (r.w.round().max(1.0) as u32, r.h.round().max(1.0) as u32)
}

/// Crops `r` out of `img` turned by `angle_deg` around the crop's centre
/// (clockwise on screen). The result has the crop's size; every output pixel
/// samples the source bilinearly, and pixels outside the source repeat its border.
pub fn rotated_crop(img: &RgbaImage, r: R, angle_deg: f32) -> RgbaImage {
    let (w, h) = crop_size(r);
    let c = r.center();
    let (s, co) = sin_cos(angle_deg);
    let (cw, ch) = (w as f32 / 2.0, h as f32 / 2.0);
    let (sw, sh) = (img.width() as i64, img.height() as i64);
    let src = img.as_raw();
    let mut out = RgbaImage::new(w, h);
    let row_bytes = w as usize * 4;
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8);
    let rows_per = (h as usize / threads) + 1;
    std::thread::scope(|sc| {
        for (ci, part) in out.as_mut().chunks_mut(rows_per * row_bytes).enumerate() {
            sc.spawn(move || {
                for (ry, row) in part.chunks_mut(row_bytes).enumerate() {
                    let dy = (ci * rows_per + ry) as f32 + 0.5 - ch;
                    for u in 0..w as usize {
                        let dx = u as f32 + 0.5 - cw;
                        // Inverse map: output point -> source point.
                        let (fx, fy) = (c.x + dx * co - dy * s - 0.5, c.y + dx * s + dy * co - 0.5);
                        let (x0, y0) = (fx.floor() as i64, fy.floor() as i64);
                        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
                        let get = |xx: i64, yy: i64, k: usize| -> f32 {
                            let (xx, yy) = (xx.clamp(0, sw - 1) as usize, yy.clamp(0, sh - 1) as usize);
                            src[(yy * sw as usize + xx) * 4 + k] as f32
                        };
                        for k in 0..4 {
                            let a = get(x0, y0, k) * (1.0 - tx) + get(x0 + 1, y0, k) * tx;
                            let b = get(x0, y0 + 1, k) * (1.0 - tx) + get(x0 + 1, y0 + 1, k) * tx;
                            row[u * 4 + k] = (a * (1.0 - ty) + b * ty).round().clamp(0.0, 255.0) as u8;
                        }
                    }
                }
            });
        }
    });
    out
}

/// Homography from the old picture to the turned crop: `p' = Rot(-angle)·(p - c) + (w/2, h/2)`.
pub fn crop_homography(r: R, angle_deg: f32) -> [f64; 9] {
    let (w, h) = crop_size(r);
    let c = r.center();
    let (s, co) = sin_cos(angle_deg);
    let (s, co) = (s as f64, co as f64);
    let (cx, cy) = (c.x as f64, c.y as f64);
    let (w, h) = (w as f64, h as f64);
    [co, s, w / 2.0 - co * cx - s * cy, -s, co, h / 2.0 + s * cx - co * cy, 0.0, 0.0, 1.0]
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

pub enum EditMap {
    None,
    Scale(f32, f32),
    Translate(f32, f32),
    Homography([f64; 9]),
}

#[derive(Clone, Copy)]
enum CropDrag {
    New(P),
    Move(P, R),
    Handle(Handle, R),
    Rotate,
}

pub struct EditState {
    pub adjust: Adjust,
    /// Undo / redo of the (not yet applied) slider adjustments.
    pub adj_undo: Vec<Adjust>,
    pub adj_redo: Vec<Adjust>,
    /// Document undo depth when each adjustment step was recorded (keeps the order of changes).
    pub adj_marks: Vec<usize>,
    adj_last: Adjust,
    adj_frame: u64,
    /// The Done prompt (overwrite / save a copy / project).
    pub done_prompt: bool,
    pub leave_after_save: bool,
    pub curve_channel: usize,
    curve_sel: Option<usize>,
    proxy: Option<(u64, Arc<RgbaImage>)>,
    preview: Option<(Adjust, u64, egui::TextureHandle)>,
    preview_img: Option<Arc<RgbaImage>>,
    hist: Option<(Adjust, u64, Box<[[u32; 256]; 4]>)>,
    pub hist_mode: usize,
    pub show_original: bool,
    pub crop: Option<R>,
    /// Width / height of the crop; 0 = free, -1 = same as the picture.
    pub crop_ratio: f32,
    /// Turn of the crop frame in degrees, clockwise on screen: `crop` is the
    /// unrotated rectangle and turns around its own centre. -90..=90.
    pub crop_angle: f32,
    /// The frame's size before the clamp shrank it, valid at `crop_ref_angle`:
    /// a quarter turn swaps it, so turning back and forth gives the size back.
    crop_ref: (f32, f32),
    crop_ref_angle: f32,
    crop_drag: Option<CropDrag>,
    pub persp: Option<[P; 4]>,
    persp_drag: Option<usize>,
    pub confirm_overwrite: bool,
    pub keep_backup: bool,
    pub busy: bool,
    /// HDR correction slider (0 = off); 0..100.
    pub hdr_strength: f32,
    /// "Zoom to pixel level" window while a crop or perspective point is placed.
    loupe_tex: Option<egui::TextureHandle>,
    /// Where the Photo panel was drawn (frame number), the loupe sits over it.
    panel_rect: Option<(Rect, u64)>,
    /// Old photos: Repair / Colorize running (name, progress) — shown with the spinner.
    pub restore_job: Option<(&'static str, Arc<crate::restore::Progress>)>,
    /// Colorize: colour strength (1 = natural).
    pub colorize_strength: f32,
    /// Colorize: pen strokes on the photo are used as colour hints.
    pub use_hints: bool,
    /// Pen strokes used as hints by the running Colorize (removed when it is applied).
    hint_ids: Vec<u64>,
    /// After Colorize: the black-and-white picture and the full-colour result, so
    /// the Colour slider changes the colours live (until something else is edited).
    pub colorize_live: Option<ColorizeLive>,
    /// Filled by the running Colorize with (black-and-white, full colour).
    colorize_slot: Arc<std::sync::Mutex<Option<(Arc<RgbaImage>, Arc<RgbaImage>)>>>,
}

pub struct ColorizeLive {
    gray: Arc<RgbaImage>,
    full: Arc<RgbaImage>,
    /// Picture version showing this colorization (any other edit ends the live mode).
    version: u64,
    /// Strength now shown.
    applied: f32,
    last_update: f64,
}

/// Colours of a colorized photo at strength `s` (0 = the black-and-white
/// picture, 1 = as colorized, more = more vivid); the brightness stays.
pub fn blend_colour(gray: &RgbaImage, full: &RgbaImage, s: f32) -> RgbaImage {
    let mut out = full.clone();
    let g = gray.as_raw();
    let raw: &mut [u8] = &mut out;
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).max(1);
    let per = (raw.len() / 4).div_ceil(n).max(1) * 4;
    std::thread::scope(|sc| {
        for (i, chunk) in raw.chunks_mut(per).enumerate() {
            let g = &g[i * per..(i * per + chunk.len()).min(g.len())];
            sc.spawn(move || {
                for (o, b) in chunk.chunks_exact_mut(4).zip(g.chunks_exact(4)) {
                    for c in 0..3 {
                        let v = b[c] as f32 + (o[c] as f32 - b[c] as f32) * s;
                        o[c] = v.round().clamp(0.0, 255.0) as u8;
                    }
                }
            });
        }
    });
    out
}

impl Default for EditState {
    fn default() -> Self {
        Self {
            adjust: Adjust::default(),
            adj_undo: Vec::new(),
            adj_redo: Vec::new(),
            adj_marks: Vec::new(),
            adj_last: Adjust::default(),
            adj_frame: 0,
            done_prompt: false,
            leave_after_save: false,
            curve_channel: 0,
            curve_sel: None,
            proxy: None,
            preview: None,
            preview_img: None,
            hist: None,
            hist_mode: 0,
            show_original: false,
            crop: None,
            crop_ratio: 0.0,
            crop_angle: 0.0,
            crop_ref: (0.0, 0.0),
            crop_ref_angle: 0.0,
            crop_drag: None,
            persp: None,
            persp_drag: None,
            confirm_overwrite: false,
            keep_backup: true,
            busy: false,
            hdr_strength: 0.0,
            loupe_tex: None,
            panel_rect: None,
            restore_job: None,
            colorize_strength: 1.0,
            use_hints: true,
            hint_ids: Vec::new(),
            colorize_live: None,
            colorize_slot: Default::default(),
        }
    }
}

impl EditState {
    pub fn undo_adjust(&mut self) -> bool {
        match self.adj_undo.pop() {
            Some(prev) => {
                self.adj_marks.pop();
                self.adj_redo.push(std::mem::replace(&mut self.adjust, prev));
                self.adj_last = self.adjust.clone();
                true
            }
            None => false,
        }
    }

    pub fn redo_adjust(&mut self) -> bool {
        match self.adj_redo.pop() {
            Some(next) => {
                let m = self.adj_marks.last().copied().unwrap_or(0);
                self.adj_marks.push(m);
                self.adj_undo.push(std::mem::replace(&mut self.adjust, next));
                self.adj_last = self.adjust.clone();
                true
            }
            None => false,
        }
    }

    pub fn reset_session(&mut self) {
        self.adjust = Adjust::default();
        self.hdr_strength = 0.0;
        self.adj_undo.clear();
        self.adj_redo.clear();
        self.adj_marks.clear();
        self.adj_last = Adjust::default();
        self.curve_sel = None;
        self.proxy = None;
        self.preview = None;
        self.preview_img = None;
        self.hist = None;
        self.show_original = false;
        self.crop = None;
        self.crop_angle = 0.0;
        self.crop_ref = (0.0, 0.0);
        self.crop_ref_angle = 0.0;
        self.crop_drag = None;
        self.persp = None;
        self.persp_drag = None;
        self.confirm_overwrite = false;
        self.busy = false;
        self.restore_job = None;
    }
}

/// Keeps tool state consistent (called every frame).
pub fn sync(app: &mut App) {
    // Record slider changes as undo steps (continuous drags count as one step).
    if app.edit.adjust != app.edit.adj_last {
        if app.frame_no > app.edit.adj_frame + 1 {
            let prev = app.edit.adj_last.clone();
            app.edit.adj_undo.push(prev);
            let depth = app.doc.as_ref().map(|d| d.undo.len()).unwrap_or(0);
            app.edit.adj_marks.push(depth);
            app.edit.adj_redo.clear();
        }
        app.edit.adj_last = app.edit.adjust.clone();
        app.edit.adj_frame = app.frame_no;
    }
    if app.mode != Mode::Annotate && app.tool.is_photo_tool() {
        app.tool = Tool::Select;
    }
    if app.tool != Tool::CloneStamp && app.tool != Tool::Patch {
        app.retouch.clear();
    }
    if app.tool != Tool::Crop {
        app.edit.crop = None;
        app.edit.crop_angle = 0.0;
        app.edit.crop_ref = (0.0, 0.0);
        app.edit.crop_ref_angle = 0.0;
        app.edit.crop_drag = None;
    }
    if app.tool != Tool::Perspective {
        app.edit.persp = None;
        app.edit.persp_drag = None;
    }
}

fn proxy(app: &mut App) -> Option<Arc<RgbaImage>> {
    let d = app.doc.as_ref()?;
    let fresh = app.edit.proxy.as_ref().map(|(v, _)| *v == d.image_version).unwrap_or(false);
    if !fresh {
        app.edit.proxy = Some((d.image_version, Arc::new(imaging::fit_thumbnail(&d.display, 1600))));
    }
    app.edit.proxy.as_ref().map(|(_, p)| p.clone())
}

/// Live preview of the colour adjustments (a reduced copy of the picture).
pub fn preview_texture(app: &mut App, ctx: &egui::Context) -> Option<egui::TextureId> {
    if app.mode != Mode::Annotate || app.edit.adjust.is_identity() || app.edit.show_original {
        return None;
    }
    let version = app.doc.as_ref()?.image_version;
    let fresh = app.edit.preview.as_ref().map(|(a, v, _)| *a == app.edit.adjust && *v == version).unwrap_or(false);
    if !fresh {
        let px = proxy(app)?;
        let img = app.edit.adjust.apply(&px);
        let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
        let tex = ctx.load_texture("edit-preview", ci, egui::TextureOptions::LINEAR);
        app.edit.preview = Some((app.edit.adjust.clone(), version, tex));
        app.edit.preview_img = Some(Arc::new(img));
    }
    app.edit.preview.as_ref().map(|(_, _, t)| t.id())
}

// ---------------------------------------------------------------------------
// Applying edits
// ---------------------------------------------------------------------------

pub fn on_pixel_edit(app: &mut App, ctx: &egui::Context, image: RgbaImage, label: &str, map: EditMap, version: u64) {
    app.edit.busy = false;
    let Some(d) = app.doc.as_mut() else { return };
    if d.image_version != version {
        return;
    }
    let hint_ids = std::mem::take(&mut app.edit.hint_ids);
    match map {
        EditMap::None => d.apply_pixel_edit(image, None, label),
        EditMap::Scale(sx, sy) => {
            d.apply_pixel_edit(image, None, label);
            for a in d.annotations.iter_mut() {
                a.scale(sx, sy);
            }
        }
        EditMap::Translate(dx, dy) => d.apply_pixel_edit(image, Some(&move |p: P| P::new(p.x - dx, p.y - dy)), label),
        EditMap::Homography(h) => d.apply_pixel_edit(image, Some(&move |p: P| apply_h(&h, p)), label),
    }
    // Colorize: the pen strokes that served as colour hints go (Undo brings them back
    // with the black-and-white picture).
    if !hint_ids.is_empty() {
        d.annotations.retain(|a| !hint_ids.contains(&a.id));
    }
    let version_now = d.image_version;
    app.edit.reset_session();
    // Colorize: the Colour slider now changes the colours live.
    let colour = app.edit.colorize_slot.lock().ok().and_then(|mut s| s.take());
    if label == "Colorize" {
        if let Some((gray, full)) = colour {
            app.edit.colorize_live = Some(ColorizeLive { gray, full, version: version_now, applied: app.edit.colorize_strength, last_update: 0.0 });
        }
    }
    app.tool = Tool::Select;
    app.selection.clear();
    app.toast(ctx, format!("{label} applied. Save to keep it (copy, overwrite or project)."));
}

fn apply_adjustments(app: &mut App, ctx: &egui::Context) {
    let Some(d) = app.doc.as_ref() else { return };
    let img = d.display.clone();
    let version = d.image_version;
    let adj = app.edit.adjust.clone();
    app.edit.busy = true;
    app.edit.hdr_strength = 0.0;
    app.spawn_task(ctx, "Applying adjustments…", move || TaskResult::PixelEdit { image: adj.apply(&img), label: "Colour adjustments".into(), map: EditMap::None, version });
}

/// Enlarges the picture with the local enhanced upscaler; annotations follow.
fn upscale_picture(app: &mut App, ctx: &egui::Context) {
    let Some(d) = app.doc.as_ref() else { return };
    let img = d.display.clone();
    let version = d.image_version;
    let (f, detail) = (app.s.edit_upscale_factor, app.s.edit_upscale_detail);
    app.edit.busy = true;
    app.spawn_task(ctx, "Upscaling (on this computer)…", move || {
        let out = imaging::upscale_enhanced(&img, f, detail);
        let sx = out.width() as f32 / img.width().max(1) as f32;
        let sy = out.height() as f32 / img.height().max(1) as f32;
        TaskResult::PixelEdit { image: out, label: format!("Upscale {f}×"), map: EditMap::Scale(sx, sy), version }
    });
}

/// The picture the old-photo tools start from: the current one with any slider
/// adjustments not applied yet (they would otherwise be lost).
fn picture_with_pending(app: &App) -> Option<(Arc<RgbaImage>, u64)> {
    let d = app.doc.as_ref()?;
    let adj = app.edit.adjust.clone();
    let img = if adj.is_identity() { d.display.clone() } else { Arc::new(adj.apply(&d.display)) };
    Some((img, d.image_version))
}

/// Old photos › Repair: starts only when the button is pressed; the spinner shows meanwhile.
pub fn start_repair(app: &mut App, ctx: &egui::Context) {
    let Some((img, version)) = picture_with_pending(app) else { return };
    let prog = crate::restore::Progress::new();
    app.edit.restore_job = Some(("Repair", prog.clone()));
    app.edit.busy = true;
    app.spawn_task(ctx, "Repairing the photo…", move || {
        let (out, _report) = crate::restore::repair(&img, &prog);
        TaskResult::PixelEdit { image: out, label: "Repair".into(), map: EditMap::None, version }
    });
}

/// Pen and highlighter strokes on the photo, usable as colour hints.
pub fn hint_strokes(app: &App) -> Vec<(u64, crate::restore::Hint)> {
    let Some(d) = app.doc.as_ref() else { return vec![] };
    d.annotations
        .iter()
        .filter(|a| a.visible)
        .filter_map(|a| match &a.shape {
            Shape::Pen { points } | Shape::Highlighter { points } if !points.is_empty() => Some((
                a.id,
                crate::restore::Hint { points: points.iter().map(|p| (p.x, p.y)).collect(), width: a.style.width.max(2.0), rgb: [a.style.stroke[0], a.style.stroke[1], a.style.stroke[2]] },
            )),
            _ => None,
        })
        .collect()
}

/// Old photos › Colorize (pen strokes act as colour hints when wanted).
pub fn start_colorize(app: &mut App, ctx: &egui::Context) {
    let Some((img, version)) = picture_with_pending(app) else { return };
    let hints = if app.edit.use_hints { hint_strokes(app) } else { vec![] };
    app.edit.hint_ids = hints.iter().map(|(id, _)| *id).collect();
    let hints: Vec<crate::restore::Hint> = hints.into_iter().map(|(_, h)| h).collect();
    let strength = app.edit.colorize_strength;
    let prog = crate::restore::Progress::new();
    app.edit.restore_job = Some(("Colorize", prog.clone()));
    app.edit.busy = true;
    app.edit.colorize_live = None;
    let slot = app.edit.colorize_slot.clone();
    app.spawn_task(ctx, "Colorizing the photo…", move || {
        // Full colour first; the Colour slider then sets the strength (also afterwards).
        let full = Arc::new(crate::restore::colorize(&img, 1.0, &hints, &prog));
        let out = if (strength - 1.0).abs() < 1e-3 { (*full).clone() } else { blend_colour(&img, &full, strength) };
        if let Ok(mut s) = slot.lock() {
            *s = Some((img.clone(), full));
        }
        TaskResult::PixelEdit { image: out, label: "Colorize".into(), map: EditMap::None, version }
    });
}

/// After Colorize: shows the colours at the slider's strength (same undo step).
pub fn colorize_live_update(app: &mut App, ctx: &egui::Context, force: bool) {
    let now = App::now(ctx);
    let s = app.edit.colorize_strength;
    let Some(live) = app.edit.colorize_live.as_mut() else { return };
    let Some(d) = app.doc.as_mut() else { return };
    if d.image_version != live.version || (live.applied - s).abs() < 1e-3 {
        return;
    }
    // While dragging, big pictures are updated a few times a second; always on release.
    let px = live.full.width() as u64 * live.full.height() as u64;
    let gap = if px > 12_000_000 { 0.5 } else { 0.08 };
    if !force && now - live.last_update < gap {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(gap));
        return;
    }
    let img = blend_colour(&live.gray, &live.full, s);
    d.replace_pixels_same_step(img);
    live.version = d.image_version;
    live.applied = s;
    live.last_update = now;
}

/// While Repair / Colorize runs: the same animated loading icon as the
/// duplicate search, over the photo, with what it is doing.
pub fn restore_overlay(app: &mut App, ctx: &egui::Context) {
    // A failed task never sends a picture back: end the waiting state.
    if app.edit.restore_job.is_some() && app.tasks.is_empty() {
        app.edit.restore_job = None;
        app.edit.busy = false;
        app.edit.hint_ids.clear();
    }
    let Some((name, prog)) = app.edit.restore_job.clone() else { return };
    let pal = icons::palette(app.dark());
    let pct = prog.percent.load(std::sync::atomic::Ordering::Relaxed);
    let stage = prog.stage.lock().map(|s| s.clone()).unwrap_or_default();
    egui::Area::new(egui::Id::unique("restore-busy"))
        .order(egui::Order::Foreground)
        .fixed_pos(app.view.canvas.center())
        .pivot(egui::Align2::CENTER_CENTER)
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new().fill(pal.chrome).stroke(Stroke::new(1.0, pal.chrome_border)).corner_radius(CornerRadius::same(12)).inner_margin(egui::Margin::same(16)).show(ui, |ui| {
                ui.set_width(300.0);
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(26.0));
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(format!("{name}…")).font(icons::semibold(15.0)).color(pal.text));
                        ui.label(egui::RichText::new(stage).size(12.0).color(pal.text_dim));
                    });
                });
                ui.add_space(6.0);
                ui.add(egui::ProgressBar::new(pct as f32 / 100.0).show_percentage().animate(true));
            });
        });
}

pub fn apply_crop(app: &mut App, ctx: &egui::Context) {
    let Some(r) = app.edit.crop else { return };
    let Some(d) = app.doc.as_ref() else { return };
    let angle = app.edit.crop_angle;
    let version = d.image_version;
    if angle.abs() < 0.01 {
        let (w, h) = (d.display.width() as f32, d.display.height() as f32);
        let x0 = r.x.clamp(0.0, w - 1.0).round();
        let y0 = r.y.clamp(0.0, h - 1.0).round();
        let x1 = (r.x + r.w).clamp(x0 + 1.0, w).round();
        let y1 = (r.y + r.h).clamp(y0 + 1.0, h).round();
        let img = image::imageops::crop_imm(&*d.display, x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32).to_image();
        on_pixel_edit(app, ctx, img, "Crop", EditMap::Translate(x0, y0), version);
    } else {
        let img = rotated_crop(&d.display, r, angle);
        let h = crop_homography(r, angle);
        on_pixel_edit(app, ctx, img, "Crop and straighten", EditMap::Homography(h), version);
    }
}

fn apply_perspective(app: &mut App, ctx: &egui::Context) {
    let Some(q) = app.edit.persp else { return };
    let Some(d) = app.doc.as_ref() else { return };
    let img = d.display.clone();
    let version = d.image_version;
    app.edit.busy = true;
    app.spawn_task(ctx, "Correcting perspective…", move || match warp_perspective(&img, q) {
        Ok((out, h)) => TaskResult::PixelEdit { image: out, label: "Perspective correction".into(), map: EditMap::Homography(h), version },
        Err(e) => TaskResult::Failed(e),
    });
}

fn heic_ext(ext: &str) -> bool {
    matches!(ext, "heic" | "heif" | "hif")
}

fn gif_is_animated(bytes: &[u8]) -> bool {
    use image::AnimationDecoder;
    image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)).map(|d| d.into_frames().take(2).count() > 1).unwrap_or(false)
}

fn out_format_for(ext: &str) -> OutFormat {
    if heic_ext(ext) { OutFormat::Heic } else { OutFormat::from_ext(ext).unwrap_or(OutFormat::Jpeg) }
}

fn save_picture(app: &mut App, ctx: &egui::Context, overwrite: bool) {
    save_picture_ex(app, ctx, overwrite, None)
}

/// Vignette, blur and pixelate change the photo itself, so they are saved even
/// when annotations are not (a privacy blur must not vanish from the file).
fn photo_effect(a: &Annotation) -> bool {
    matches!(a.shape, Shape::Vignette { .. } | Shape::Blur { .. } | Shape::Pixelate { .. })
}

pub fn picture_to_save(base: &RgbaImage, anns: &[Annotation], include_annotations: bool) -> RgbaImage {
    let (w, h) = base.dimensions();
    let any_visible = anns.iter().any(|a| a.visible);
    if include_annotations && any_visible {
        crate::render::flatten(base, anns, w, h, imaging::Filter::Lanczos, true)
    } else {
        let effects: Vec<Annotation> = anns.iter().filter(|a| a.visible && photo_effect(a)).cloned().collect();
        if effects.is_empty() { base.clone() } else { crate::render::flatten(base, &effects, w, h, imaging::Filter::Lanczos, true) }
    }
}

/// Picture the save buttons write: pending adjustments, then annotations per the setting (photo effects always).
fn render_for_save(display: &Arc<RgbaImage>, anns: &[Annotation], include: bool, adj: &Adjust) -> RgbaImage {
    let base = if adj.is_identity() { display.clone() } else { Arc::new(adj.apply(display)) };
    picture_to_save(&base, anns, include)
}

/// Border of the "Overwrite original" buttons: red, faded while disabled.
fn overwrite_stroke(enabled: bool) -> Stroke {
    Stroke::new(1.5, Color32::from_rgba_unmultiplied(220, 60, 60, if enabled { 255 } else { 110 }))
}

/// Puts the edited picture on the clipboard (same pixels as "Save a copy"); no file is written.
fn save_to_clipboard(app: &mut App, ctx: &egui::Context) {
    let Some(d) = app.doc.as_ref() else { return };
    let include = app.s.include_annotations && d.annotations.iter().any(|a| a.visible);
    let display = d.display.clone();
    let anns = d.annotations.clone();
    let adj = app.edit.adjust.clone();
    let c = ctx.clone();
    app.spawn_task(ctx, "Copying to the clipboard…", move || {
        let img = render_for_save(&display, &anns, include, &adj);
        crate::screenshot::copy_clipboard(&c, &img);
        TaskResult::Done { msg: "Copied to the clipboard".into(), reveal: None }
    });
}

/// `chosen`: the copy's file, picked in the image browser (None asks for it first).
fn save_picture_ex(app: &mut App, ctx: &egui::Context, overwrite: bool, chosen: Option<std::path::PathBuf>) {
    let Some(d) = app.doc.as_ref() else { return };
    let include = app.s.include_annotations && d.annotations.iter().any(|a| a.visible);
    let display = d.display.clone();
    let anns = d.annotations.clone();
    // The original's other metadata (XMP, IPTC, comments) travels with the saved picture.
    let meta = imaging::Metadata { exif: d.exif.clone(), icc: d.icc.clone(), keep_orientation_tag: false, source: Some(d.original_bytes.clone()) };
    // Pending (not yet applied) slider adjustments are included in the saved picture.
    let adj = app.edit.adjust.clone();
    let adjusted = !adj.is_identity();
    // Anything baked into the file must reload the document, or effects draw twice.
    let baked = include || anns.iter().any(|a| a.visible && photo_effect(a));
    let render = move || -> RgbaImage { render_for_save(&display, &anns, include, &adj) };
    let settings = |fmt: OutFormat| EncodeSettings { format: fmt, jpeg_quality: 95, webp_quality: 95, heic_quality: 90, keep_exif: true, keep_icc: true, ..Default::default() };
    if overwrite {
        let Some(mut path) = d.path.clone() else {
            app.error("This document has no original picture file (it was opened from a project). Use “Save a copy”.");
            return;
        };
        let mut ext = imaging::ext_of(&path);
        if ext == "gif" && gif_is_animated(&d.original_bytes) {
            app.error("This GIF is animated: overwriting it would keep only one frame. Use “Save a copy”.");
            return;
        }
        if path.starts_with(crate::settings::data_dir().join("screenshots")) {
            // Internal capture: overwrite in the configured screenshot folder, never in AppData.
            let dir = crate::settings::output_folder_for(&path, &app.s);
            if let Some(name) = path.file_name() {
                path = imaging::unique_path(&dir.join(name));
            }
        }
        if crate::formats::is_raw_ext(&ext) && ext != "dng" {
            // A camera RAW file is never rewritten: the edit is saved beside it as DNG,
            // the open RAW format.
            path = imaging::unique_path(&path.with_extension("dng"));
            ext = "dng".into();
        }
        let fmt = out_format_for(&ext);
        let keep_backup = app.edit.keep_backup;
        app.spawn_task(ctx, "Overwriting the original…", move || {
            let img = render();
            if keep_backup {
                let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
                let backup = imaging::unique_path(&path.with_file_name(format!("{stem}.original.{ext}")));
                if let Err(e) = std::fs::copy(&path, &backup) {
                    return TaskResult::Failed(format!("The backup copy could not be made, nothing was overwritten.\n\n{e}"));
                }
            }
            // Swapped in place: the file keeps its dates, attributes and permissions.
            match imaging::encode(&img, &settings(fmt), &meta).and_then(|b| imaging::replace_keeping_attributes(&path, &b).map(|_| b)) {
                Ok(bytes) => TaskResult::Overwritten { path, bytes, reload: baked || adjusted },
                Err(e) => TaskResult::Failed(format!("The original could not be overwritten.\n\n{e}")),
            }
        });
    } else {
        let src = d.path.clone().or(d.project_path.clone());
        let src_ext = src.as_ref().map(|p| imaging::ext_of(p)).unwrap_or_else(|| "jpg".into());
        let ext = if imaging::is_project_path(src.as_deref().unwrap_or(std::path::Path::new("x.pvp"))) {
            "jpg".to_string()
        } else if heic_ext(&src_ext) {
            src_ext.clone()
        } else {
            out_format_for(&src_ext).ext_for(&src_ext)
        };
        let stem = src.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "image".into());
        let out = match chosen {
            Some(p) => p,
            None => {
                let dir = src.as_ref().map(|p| crate::settings::output_folder_for(p, &app.s)).unwrap_or_default();
                let mut exts: Vec<String> = vec![ext.clone()];
                for e in ["jpg", "jpeg", "png", "webp", "tif", "tiff", "bmp", "heic", "avif", "gif", "tga", "jp2", "dng"] {
                    if !exts.iter().any(|x| x == e) {
                        exts.push(e.to_string());
                    }
                }
                let refs: Vec<&str> = exts.iter().map(|s| s.as_str()).collect();
                app.pick_save("Save a copy", dir.join(format!("{stem}_edited.{ext}")), &refs, |a, c, p| save_picture_ex(a, c, false, Some(p)));
                return;
            }
        };
        if Some(&out) == d.path.as_ref() || Some(&out) == d.project_path.as_ref() {
            app.error("That is the original file. Choose another name, or use “Overwrite original”.");
            return;
        }
        let fmt = out_format_for(&imaging::ext_of(&out));
        app.spawn_task(ctx, "Saving a copy…", move || {
            let img = render();
            match imaging::encode(&img, &settings(fmt), &meta).and_then(|b| imaging::write_atomic(&out, &b)) {
                Ok(()) => TaskResult::Done { msg: format!("Saved {}", out.file_name().unwrap_or_default().to_string_lossy()), reveal: Some(out) },
                Err(e) => TaskResult::Failed(format!("The copy could not be saved.\n\n{e}")),
            }
        });
    }
}

pub fn on_overwritten(app: &mut App, ctx: &egui::Context, path: std::path::PathBuf, bytes: Vec<u8>, reload: bool) {
    app.thumbs.invalidate(&path);
    app.loader.clear_cache();
    app.toast_reveal(ctx, format!("Original overwritten: {}", path.file_name().unwrap_or_default().to_string_lossy()), path.clone());
    if let Some(d) = app.doc.as_mut() {
        if reload {
            // Annotations were burned into the picture: reopen it as it is now.
            d.dirty = false;
            app.pending_open = Some(path);
            return;
        }
        d.file_size = bytes.len() as u64;
        d.original_bytes = Arc::new(bytes);
        d.asset_dirty = false;
        if d.annotations.is_empty() && !d.is_project() {
            d.dirty = false;
        }
    }
}

// ---------------------------------------------------------------------------
// Canvas interaction and overlays
// ---------------------------------------------------------------------------

fn crop_handles(r: &R) -> Vec<(Handle, P)> {
    let a = Annotation::new(0, Shape::Rect { rect: *r }, Style::default());
    handles(&a, 0.0).into_iter().filter(|(h, _)| *h != Handle::Rotate).collect()
}

fn image_bounds(app: &App) -> R {
    let s = app.img_size();
    R { x: 0.0, y: 0.0, w: s.x, h: s.y }
}

fn clamp_rect(r: R, b: &R) -> R {
    let w = r.w.min(b.w).max(2.0);
    let h = r.h.min(b.h).max(2.0);
    R { x: crate::annot::sclamp(r.x, 0.0, b.w - w), y: crate::annot::sclamp(r.y, 0.0, b.h - h), w, h }
}

/// Keeps the turned frame whole inside the picture: the centre goes where the
/// frame fits (its own place when it already does), and a frame larger than the
/// picture shrinks around the centre. A square angle keeps the old rule.
fn fit_inside(r: R, angle: f32, b: &R) -> R {
    if angle.abs() < 0.01 {
        return clamp_rect(r, b);
    }
    let (s, co) = sin_cos(angle);
    // Half extents of the turned frame along x and y (its bounding box).
    let hx = (r.w / 2.0 * co).abs() + (r.h / 2.0 * s).abs();
    let hy = (r.w / 2.0 * s).abs() + (r.h / 2.0 * co).abs();
    let place = |v: f32, lo: f32, len: f32, half: f32| if half * 2.0 >= len { lo + len / 2.0 } else { crate::annot::sclamp(v, lo + half, lo + len - half) };
    let c = r.center();
    let (cx, cy) = (place(c.x, b.x, b.w, hx), place(c.y, b.y, b.h, hy));
    let k = if hx * 2.0 >= b.w || hy * 2.0 >= b.h { (b.w / 2.0 / hx.max(1e-6)).min(b.h / 2.0 / hy.max(1e-6)).min(1.0) } else { 1.0 };
    let w = (r.w * k).max(2.0);
    let h = (r.h * k).max(2.0);
    R { x: cx - w / 2.0, y: cy - h / 2.0, w, h }
}

/// A quarter turn turns the frame with the picture: its sides swap, so the whole
/// picture crops to the whole turned picture. Other angles only straighten the
/// picture under the frame.
fn turn_frame(r: R, from: f32, to: f32) -> R {
    let quarter = |a: f32| (a.abs() - 90.0).abs() < 0.01;
    if quarter(from) == quarter(to) {
        return r;
    }
    let c = r.center();
    let (w, h) = (r.h, r.w);
    R { x: c.x - w / 2.0, y: c.y - h / 2.0, w, h }
}

/// The crop frame after the turn went from `from` to `to` degrees, kept inside a
/// `w` × `h` picture. The crop tool and the self-check share it.
pub fn crop_frame(r: R, from: f32, to: f32, w: u32, h: u32) -> R {
    fit_inside(turn_frame(r, from, to), to, &R { x: 0.0, y: 0.0, w: w as f32, h: h as f32 })
}

/// A rectangle whose centre was moved in the unrotated frame `c0` back into the
/// world, turned by `angle` around that centre, with the same size.
fn recenter(nr: R, c0: P, angle: f32) -> R {
    let c = nr.center().rotate_around(c0, angle);
    R { x: c.x - nr.w / 2.0, y: c.y - nr.h / 2.0, w: nr.w, h: nr.h }
}

/// The rotation handle: 24 points above the middle of the turned top side.
fn rotate_handle(app: &App, r: R) -> P {
    let c = r.center();
    P::new(c.x, r.y - 24.0 / app.view.zoom.max(1e-4)).rotate_around(c, app.edit.crop_angle)
}

fn apply_ratio(app: &App, r: R) -> R {
    let ratio = if app.edit.crop_ratio < 0.0 {
        let s = app.img_size();
        s.x / s.y
    } else {
        app.edit.crop_ratio
    };
    if ratio <= 0.0 {
        return r;
    }
    R { h: r.w / ratio, ..r }
}

/// Mouse handling for crop, perspective and the white-balance picker.
pub fn tool_input(app: &mut App, resp: &egui::Response, ctx: &egui::Context) {
    let b = image_bounds(app);
    match app.tool {
        Tool::WbPick => {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
            if resp.clicked_by(PointerButton::Primary) {
                if let (Some(pos), Some(d)) = (resp.interact_pointer_pos(), app.doc.as_ref()) {
                    let p = to_image(app, pos);
                    app.edit.adjust.wb = pick_wb(&d.display, p);
                    app.tool = Tool::Select;
                }
            }
        }
        Tool::Crop => {
            if app.edit.crop.is_none() {
                app.edit.crop = Some(R { x: b.w * 0.05, y: b.h * 0.05, w: b.w * 0.9, h: b.h * 0.9 });
                app.edit.crop_ref = (b.w * 0.9, b.h * 0.9);
                app.edit.crop_ref_angle = app.edit.crop_angle;
            }
            let crop = app.edit.crop.unwrap();
            let angle = app.edit.crop_angle;
            let c0 = crop.center();
            if resp.drag_started_by(PointerButton::Primary) {
                let origin = ctx.input(|i| i.pointer.press_origin()).unwrap_or_default();
                let p = to_image(app, origin);
                let near = crop_handles(&crop).into_iter().find(|(_, hp)| to_screen(app, hp.rotate_around(c0, angle)).distance(origin) < 10.0);
                app.edit.crop_drag = Some(if to_screen(app, rotate_handle(app, crop)).distance(origin) < 10.0 {
                    CropDrag::Rotate
                } else {
                    match near {
                        Some((h, _)) => CropDrag::Handle(h, crop),
                        None if crop.contains(p.rotate_around(c0, -angle)) => CropDrag::Move(p, crop),
                        None => CropDrag::New(p),
                    }
                });
            }
            if resp.dragged_by(PointerButton::Primary) {
                if let (Some(pos), Some(drag)) = (resp.interact_pointer_pos(), app.edit.crop_drag) {
                    let raw = to_image(app, pos);
                    let cur = P::new(raw.x.clamp(0.0, b.w), raw.y.clamp(0.0, b.h));
                    match drag {
                        // The angle follows the line from the centre to the pointer, minus 90°.
                        CropDrag::Rotate => {
                            let a = (raw.y - c0.y).atan2(raw.x - c0.x).to_degrees() + 90.0;
                            let a = if ctx.input(|i| i.modifiers.shift) { a.round() } else { a };
                            set_crop_angle(app, a);
                        }
                        CropDrag::New(s) => {
                            app.edit.crop = Some(fit_inside(apply_ratio(app, R::from_points(s, cur)), angle, &b));
                            keep_crop_size(app);
                        }
                        // Move / resize in the frame's own coordinates, then turn the
                        // new centre back into the world (the size stays as computed).
                        CropDrag::Move(s, r0) => {
                            let c0 = r0.center();
                            let (lp, sp) = (cur.rotate_around(c0, -angle), s.rotate_around(c0, -angle));
                            app.edit.crop = Some(fit_inside(recenter(R { x: r0.x + lp.x - sp.x, y: r0.y + lp.y - sp.y, ..r0 }, c0, angle), angle, &b));
                        }
                        CropDrag::Handle(h, r0) => {
                            let c0 = r0.center();
                            let lp = cur.rotate_around(c0, -angle);
                            let orig = Annotation::new(0, Shape::Rect { rect: r0 }, Style::default());
                            let mut a = orig.clone();
                            drag_handle(&mut a, &orig, h, lp, false);
                            app.edit.crop = Some(fit_inside(recenter(apply_ratio(app, a.frame()), c0, angle), angle, &b));
                            keep_crop_size(app);
                        }
                    }
                }
            }
            if resp.drag_stopped() {
                app.edit.crop_drag = None;
            }
            if resp.double_clicked() {
                apply_crop(app, ctx);
            }
        }
        Tool::Perspective => {
            if app.edit.persp.is_none() {
                let (mx, my) = (b.w * 0.08, b.h * 0.08);
                app.edit.persp = Some([P::new(mx, my), P::new(b.w - mx, my), P::new(b.w - mx, b.h - my), P::new(mx, b.h - my)]);
            }
            let q = app.edit.persp.unwrap();
            if resp.drag_started_by(PointerButton::Primary) {
                let origin = ctx.input(|i| i.pointer.press_origin()).unwrap_or_default();
                app.edit.persp_drag = (0..4)
                    .map(|i| (i, to_screen(app, q[i]).distance(origin)))
                    .filter(|(_, d)| *d < 18.0)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(i, _)| i);
            }
            if resp.dragged_by(PointerButton::Primary) {
                if let (Some(i), Some(pos)) = (app.edit.persp_drag, resp.interact_pointer_pos()) {
                    let cur = to_image(app, pos);
                    let mut q = q;
                    q[i] = P::new(cur.x.clamp(-b.w * 0.5, b.w * 1.5), cur.y.clamp(-b.h * 0.5, b.h * 1.5));
                    app.edit.persp = Some(q);
                }
            }
            if resp.drag_stopped() {
                app.edit.persp_drag = None;
            }
        }
        _ => crate::retouch::tool_input(app, resp, ctx),
    }
}

pub fn draw_overlay(app: &App, painter: &egui::Painter, img: Rect) {
    let accent = icons::ACCENT;
    if let Some(r) = app.edit.crop {
        let c = r.center();
        let angle = app.edit.crop_angle;
        let cs: Vec<Pos2> = r.corners().iter().map(|p| to_screen(app, p.rotate_around(c, angle))).collect();
        let center = to_screen(app, c);
        let lerp = |a: Pos2, b: Pos2, t: f32| a + (b - a) * t;
        // Outside the frame: each side grown outward from the centre, clipped to the
        // picture (one band per side, exactly as before when the angle is 0).
        let shade = Color32::from_black_alpha(160);
        let clipped = painter.with_clip_rect(img.intersect(painter.clip_rect()));
        let far = [img.min, pos2(img.max.x, img.min.y), img.max, pos2(img.min.x, img.max.y)].iter().fold(0.0f32, |m, p| m.max(p.distance(center)));
        let half = (r.w.min(r.h) * app.view.zoom * 0.5).max(0.5);
        let reach = far / half + 2.0;
        for i in 0..4 {
            let (a, b) = (cs[i], cs[(i + 1) % 4]);
            let quad = [a, b, center + (b - center) * reach, center + (a - center) * reach];
            clipped.add(egui::Shape::convex_polygon(quad.to_vec(), shade, Stroke::NONE));
        }
        for i in 1..3 {
            let f = i as f32 / 3.0;
            painter.line_segment([lerp(cs[0], cs[1], f), lerp(cs[3], cs[2], f)], Stroke::new(1.0, Color32::from_white_alpha(90)));
            painter.line_segment([lerp(cs[0], cs[3], f), lerp(cs[1], cs[2], f)], Stroke::new(1.0, Color32::from_white_alpha(90)));
        }
        painter.add(egui::Shape::closed_line(cs.clone(), Stroke::new(1.5, Color32::WHITE)));
        for (_, p) in crop_handles(&r) {
            painter.rect(Rect::from_center_size(to_screen(app, p.rotate_around(c, angle)), vec2(10.0, 10.0)), CornerRadius::same(2), Color32::WHITE, Stroke::new(1.5, accent), StrokeKind::Middle);
        }
        // Rotation handle, joined to the middle of the top side.
        let h = to_screen(app, rotate_handle(app, r));
        painter.line_segment([to_screen(app, P::new(c.x, r.y).rotate_around(c, angle)), h], Stroke::new(1.0, Color32::WHITE));
        painter.circle(h, 6.0, Color32::WHITE, Stroke::new(1.5, accent));
        let pb = to_screen(app, P::new(c.x, r.y + r.h).rotate_around(c, angle));
        let out = (pb - center).normalized();
        let label = if angle.abs() >= 0.05 { format!("{} × {} · {:.1}°", r.w.round(), r.h.round(), angle) } else { format!("{} × {}", r.w.round(), r.h.round()) };
        painter.text(pb - out * 8.0, egui::Align2::CENTER_BOTTOM, label, icons::semibold(13.0), Color32::WHITE);
    }
    if let Some(q) = app.edit.persp {
        let s: Vec<Pos2> = q.iter().map(|p| to_screen(app, *p)).collect();
        // Guide grid through the quadrilateral.
        for i in 1..4 {
            let t = i as f32 / 4.0;
            let a = s[0] + (s[1] - s[0]) * t;
            let b = s[3] + (s[2] - s[3]) * t;
            painter.line_segment([a, b], Stroke::new(1.0, Color32::from_white_alpha(110)));
            let c = s[0] + (s[3] - s[0]) * t;
            let d = s[1] + (s[2] - s[1]) * t;
            painter.line_segment([c, d], Stroke::new(1.0, Color32::from_white_alpha(110)));
        }
        painter.add(egui::Shape::closed_line(s.clone(), Stroke::new(2.0, accent)));
        for p in &s {
            painter.circle(*p, 8.0, Color32::from_white_alpha(220), Stroke::new(2.0, accent));
        }
    }
}

/// Hint and buttons in the property bar while a photo tool is active.
pub fn tool_bar(app: &mut App, ui: &mut egui::Ui, ctx: &egui::Context) {
    match app.tool {
        Tool::Crop => {
            ui.label(egui::RichText::new("Drag the frame or its handles · double-click inside to apply").size(12.0).weak());
            ratio_combo(app, ui);
            ui.label(egui::RichText::new("Angle").size(12.0));
            angle_controls(app, ui);
            if ui.button(egui::RichText::new("Apply crop").strong()).clicked() {
                apply_crop(app, ctx);
            }
        }
        Tool::Perspective => {
            ui.label(egui::RichText::new("Drag the 4 corners onto the edges of what should be rectangular").size(12.0).weak());
            if ui.add_enabled(!app.edit.busy, egui::Button::new(egui::RichText::new("Apply perspective").strong())).clicked() {
                apply_perspective(app, ctx);
            }
        }
        Tool::WbPick => {
            ui.label(egui::RichText::new("Click a point of the photo that should be neutral grey or white").size(12.0).weak());
        }
        _ => crate::retouch::tool_bar(app, ui, ctx),
    }
    if ui.button(if matches!(app.tool, Tool::Eyedropper | Tool::CloneStamp | Tool::Patch) { "Done" } else { "Cancel" }).clicked() {
        app.tool = Tool::Select;
    }
}

fn ratio_combo(app: &mut App, ui: &mut egui::Ui) {
    let options: [(f32, &str); 9] = [(0.0, "Free"), (-1.0, "Original"), (1.0, "1:1"), (4.0 / 3.0, "4:3"), (3.0 / 2.0, "3:2"), (16.0 / 9.0, "16:9"), (3.0 / 4.0, "3:4"), (2.0 / 3.0, "2:3"), (9.0 / 16.0, "9:16")];
    let cur = options.iter().find(|(v, _)| (*v - app.edit.crop_ratio).abs() < 1e-3).map(|(_, n)| *n).unwrap_or("Free");
    let before = app.edit.crop_ratio;
    egui::ComboBox::from_id_salt("crop-ratio").width(80.0).selected_text(cur).show_ui(ui, |ui| {
        for (v, n) in options {
            ui.selectable_value(&mut app.edit.crop_ratio, v, n);
        }
    });
    if app.edit.crop_ratio != before {
        if let Some(r) = app.edit.crop {
            let b = image_bounds(app);
            let next = fit_inside(apply_ratio(app, r), app.edit.crop_angle, &b);
            app.edit.crop = Some(next);
            keep_crop_size(app);
        }
    }
}

// ---------------------------------------------------------------------------
// Curves editor
// ---------------------------------------------------------------------------

fn curve_editor(ui: &mut egui::Ui, pts: &mut Vec<[f32; 2]>, sel: &mut Option<usize>, color: Color32) -> bool {
    let size = vec2(ui.available_width().min(260.0), 200.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(4), Color32::from_gray(24));
    for i in 1..4 {
        let f = i as f32 / 4.0;
        p.vline(rect.min.x + rect.width() * f, rect.y_range(), Stroke::new(1.0, Color32::from_gray(48)));
        p.hline(rect.x_range(), rect.min.y + rect.height() * f, Stroke::new(1.0, Color32::from_gray(48)));
    }
    p.line_segment([rect.left_bottom(), rect.right_top()], Stroke::new(1.0, Color32::from_gray(70)));
    let to_s = |q: [f32; 2]| pos2(rect.min.x + q[0] * rect.width(), rect.max.y - q[1] * rect.height());
    let from_s = |s: Pos2| [((s.x - rect.min.x) / rect.width()).clamp(0.0, 1.0), ((rect.max.y - s.y) / rect.height()).clamp(0.0, 1.0)];
    let line: Vec<Pos2> = (0..=64).map(|i| {
        let x = i as f32 / 64.0;
        to_s([x, eval_curve(pts, x).clamp(0.0, 1.0)])
    }).collect();
    p.add(egui::Shape::line(line, Stroke::new(2.0, color)));
    for (i, q) in pts.iter().enumerate() {
        let c = if Some(i) == *sel { Color32::WHITE } else { color };
        p.circle(to_s(*q), 5.0, Color32::from_gray(20), Stroke::new(2.0, c));
    }
    let mut changed = false;
    let near = |pos: Pos2, pts: &Vec<[f32; 2]>| pts.iter().enumerate().map(|(i, q)| (i, to_s(*q).distance(pos))).filter(|(_, d)| *d < 10.0).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i);
    if resp.double_clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            if let Some(i) = near(pos, pts) {
                if i != 0 && i != pts.len() - 1 {
                    pts.remove(i);
                    *sel = None;
                    changed = true;
                }
            }
        }
    } else if resp.drag_started() || resp.clicked() {
        if let Some(pos) = ui.ctx().input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()) {
            *sel = near(pos, pts);
            if sel.is_none() {
                let q = from_s(pos);
                let idx = pts.iter().position(|e| e[0] > q[0]).unwrap_or(pts.len() - 1).max(1);
                pts.insert(idx, q);
                *sel = Some(idx);
                changed = true;
            }
        }
    }
    if resp.dragged() {
        if let (Some(i), Some(pos)) = (*sel, resp.interact_pointer_pos()) {
            let mut q = from_s(pos);
            let n = pts.len();
            if i == 0 {
                q[0] = 0.0;
            } else if i == n - 1 {
                q[0] = 1.0;
            } else {
                q[0] = crate::annot::sclamp(q[0], pts[i - 1][0] + 0.01, pts[i + 1][0] - 0.01);
            }
            if pts[i] != q {
                pts[i] = q;
                changed = true;
            }
        }
    }
    resp.on_hover_text("Click to add a point · drag to move · double-click a point to remove it");
    changed
}

// ---------------------------------------------------------------------------
// Panel
// ---------------------------------------------------------------------------

/// Width of the name column of the right-hand panels.
pub const PANEL_LABEL_W: f32 = 84.0;

/// A panel row: the name in the fixed left column, then `add` filling the rest.
pub fn row<R>(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(vec2(PANEL_LABEL_W, 22.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_width(PANEL_LABEL_W);
            ui.add(egui::Label::new(tr(label)).truncate());
        });
        add(ui)
    })
    .inner
}

/// A slider row: name on the left, slider and value filling the width.
pub fn slider_row(ui: &mut egui::Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>) -> egui::Response {
    row(ui, label, |ui| {
        ui.spacing_mut().slider_width = (ui.available_width() - 52.0).max(60.0);
        ui.add(egui::Slider::new(v, range).max_decimals(0))
    })
}

/// The crop's turn: slider, numeric field, then a small button that puts it back to 0°.
fn angle_controls(app: &mut App, ui: &mut egui::Ui) {
    let mut angle = app.edit.crop_angle;
    let slider = ui.add(egui::Slider::new(&mut angle, -90.0..=90.0).step_by(0.1).suffix("°"));
    let typed = ui.add(egui::DragValue::new(&mut angle).range(-90.0..=90.0).speed(0.5).max_decimals(1).suffix("°")).on_hover_text("Turn in degrees: -90 to 90");
    let zero = ui.small_button("0°").on_hover_text("Straight crop (no turn)").clicked();
    if slider.changed() || typed.changed() {
        set_crop_angle(app, angle);
    } else if zero {
        set_crop_angle(app, 0.0);
    }
}

/// The turn changed: the frame turns with the picture on a quarter turn and gets
/// its own size back, then the clamp keeps it inside the picture.
fn set_crop_angle(app: &mut App, angle: f32) {
    let angle = angle.clamp(-90.0, 90.0);
    let quarter = |a: f32| (a.abs() - 90.0).abs() < 0.01;
    let (w0, h0) = app.edit.crop_ref;
    let (w, h) = if quarter(angle) != quarter(app.edit.crop_ref_angle) { (h0, w0) } else { (w0, h0) };
    app.edit.crop_angle = angle;
    if let Some(r) = app.edit.crop {
        let (w, h) = if w0 > 0.0 { (w, h) } else { (r.w, r.h) };
        let c = r.center();
        let b = image_bounds(app);
        app.edit.crop = Some(fit_inside(R { x: c.x - w / 2.0, y: c.y - h / 2.0, w, h }, angle, &b));
    }
}

/// Remembers the frame's size for the current turn (the clamp shrinks the frame).
fn keep_crop_size(app: &mut App) {
    if let Some(r) = app.edit.crop {
        app.edit.crop_ref = (r.w, r.h);
        app.edit.crop_ref_angle = app.edit.crop_angle;
    }
}

/// Buttons of equal width filling the row; (label, selected, tooltip). Returns the clicked one.
pub fn button_row(ui: &mut egui::Ui, items: &[(&str, bool, &str)]) -> Option<usize> {
    let mut clicked = None;
    ui.horizontal(|ui| {
        let n = items.len().max(1) as f32;
        let w = ((ui.available_width() - ui.spacing().item_spacing.x * (n - 1.0)) / n).floor().max(24.0);
        // Narrow cells (many buttons): less inner padding so the text fits the cell.
        if w < 70.0 {
            ui.spacing_mut().button_padding.x = 2.0;
        }
        for (i, (label, sel, tip)) in items.iter().enumerate() {
            let mut r = ui.add_sized([w, 28.0], egui::Button::new(tr(label)).selected(*sel));
            if !tip.is_empty() {
                r = r.on_hover_text(*tip);
            }
            if r.clicked() {
                clicked = Some(i);
            }
        }
    });
    clicked
}

pub fn panel(app: &mut App, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let pal = icons::palette(app.dark());
    let panel_w = 300.0f32.min(ui.max_rect().width() * 0.34).max(220.0);
    let shown = egui::Panel::right("photo-edit")
        .show_separator_line(false)
        .resizable(false)
        .exact_size(panel_w)
        .frame(egui::Frame::new().fill(pal.chrome).inner_margin(egui::Margin::same(12)).outer_margin(crate::chrome::panel_top_margin(app, ui.ctx())).corner_radius(egui::CornerRadius { nw: 12, ne: 0, sw: 0, se: 0 }))
        .show(ui, |ui| {
            crate::chrome::below_window_controls(app, ui);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(tr("Photo")).font(icons::semibold(18.0)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("✕").on_hover_text("Hide panel").clicked() {
                            app.s.show_adjust_panel = false;
                        }
                    });
                });
                ui.checkbox(&mut app.s.show_histogram, tr("Show histogram (bottom-left corner)"));
                let busy = app.edit.busy;
                ui.add_enabled_ui(!busy && app.doc.is_some(), |ui| {
                    // Every section uses the same grid: names in a left column of fixed
                    // width, sliders and fields filling the rest, buttons of equal width.
                    section(ui, "Crop & perspective");
                    match button_row(ui, &[("Crop", app.tool == Tool::Crop, ""), ("Perspective", app.tool == Tool::Perspective, "")]) {
                        Some(0) => {
                            app.commit_text_edit();
                            app.tool = if app.tool == Tool::Crop { Tool::Select } else { Tool::Crop };
                            app.selection.clear();
                        }
                        Some(1) => {
                            app.commit_text_edit();
                            app.tool = if app.tool == Tool::Perspective { Tool::Select } else { Tool::Perspective };
                            app.selection.clear();
                        }
                        _ => {}
                    }
                    if app.tool == Tool::Crop {
                        row(ui, "Ratio", |ui| ratio_combo(app, ui));
                        row(ui, "Angle", |ui| angle_controls(app, ui));
                        if button_row(ui, &[("Apply crop", false, "")]).is_some() {
                            apply_crop(app, &ctx);
                        }
                    }
                    if app.tool == Tool::Perspective && button_row(ui, &[("Apply perspective", false, "")]).is_some() {
                        apply_perspective(app, &ctx);
                    }

                    section(ui, "Automatic");
                    match button_row(ui, &[("Levels", false, "Stretches the brightness range"), ("Colour", false, "Balances each colour channel (removes colour casts)"), ("White bal.", false, "Automatic white balance")]) {
                        Some(0) => {
                            if let Some(px) = proxy(app) {
                                let (b, w) = auto_levels(&px);
                                app.edit.adjust.black = b;
                                app.edit.adjust.white = w;
                            }
                        }
                        Some(1) => {
                            if let Some(px) = proxy(app) {
                                let (b, w) = auto_color(&px);
                                app.edit.adjust.black = b;
                                app.edit.adjust.white = w;
                            }
                        }
                        Some(2) => {
                            if let Some(px) = proxy(app) {
                                app.edit.adjust.wb = auto_wb(&px);
                            }
                        }
                        _ => {}
                    }

                    // Old photographs: processing starts only when a button is pressed.
                    section(ui, "Old photos");
                    match button_row(
                        ui,
                        &[
                            ("Repair", false, "Removes dust, spots and fine scratches, reduces grain, removes yellowing and fading, restores contrast and sharpens gently"),
                            ("Colorize", false, "Gives a black-and-white photo natural colours: sky, foliage, skin and warm natural tones"),
                        ],
                    ) {
                        Some(0) => start_repair(app, &ctx),
                        Some(1) => start_colorize(app, &ctx),
                        _ => {}
                    }
                    // After Colorize the slider changes the colours live (0 = black and white).
                    let live = match (&app.edit.colorize_live, app.doc.as_ref()) {
                        (Some(l), Some(d)) => l.version == d.image_version,
                        _ => false,
                    };
                    if !live {
                        app.edit.colorize_live = None;
                    }
                    let mut st = app.edit.colorize_strength * 100.0;
                    let r = slider_row(ui, "Colour", &mut st, 0.0..=200.0).on_hover_text(if live {
                        "Changes the colours of the colorized photo now: 0 = black and white, 100 = natural, 200 = vivid"
                    } else {
                        "Colour strength for Colorize (100 = natural). After Colorize it changes the colours live."
                    });
                    if r.changed() {
                        app.edit.colorize_strength = st / 100.0;
                    }
                    if live {
                        let release = r.drag_stopped() || (r.changed() && !r.dragged());
                        colorize_live_update(app, &ctx, release);
                        ui.label(egui::RichText::new("Colour now changes the colorized photo: 0 = black and white, 100 = natural, 200 = vivid.").size(11.5).color(icons::ACCENT));
                    }
                    let n_hints = hint_strokes(app).len();
                    ui.checkbox(&mut app.edit.use_hints, format!("Pen strokes are colour hints ({n_hints})")).on_hover_text(
                        "Before Colorize, draw rough Pen strokes in the wanted colours on areas (a dress, a car, the sky…): each colour spreads up to the edges of its area. The strokes are removed afterwards (Undo brings them back).",
                    );
                    ui.label(egui::RichText::new("Each one is a single step you can undo. Repair first, then Colorize, gives the best result.").size(11.5).weak());

                    let a = &mut app.edit.adjust;
                    section(ui, "White balance");
                    slider_row(ui, "Temperature", &mut a.temperature, -100.0..=100.0);
                    slider_row(ui, "Tint", &mut a.tint, -100.0..=100.0);
                    let mut pick = false;
                    match button_row(ui, &[("Pick neutral point", false, "Click a grey or white spot of the photo"), ("Reset", false, "")]) {
                        Some(0) => pick = true,
                        Some(1) => {
                            a.wb = [1.0; 3];
                            a.temperature = 0.0;
                            a.tint = 0.0;
                        }
                        _ => {}
                    }

                    section(ui, "Light & colour");
                    slider_row(ui, "Brightness", &mut a.brightness, -100.0..=100.0);
                    slider_row(ui, "Contrast", &mut a.contrast, -100.0..=100.0);
                    slider_row(ui, "Saturation", &mut a.saturation, -100.0..=100.0);
                    row(ui, "Levels", |ui| {
                        let w = ((ui.available_width() - ui.spacing().item_spacing.x) / 2.0).max(40.0);
                        ui.add_sized([w, 22.0], egui::DragValue::new(&mut a.black[0]).range(0.0..=250.0).prefix("black "));
                        ui.add_sized([w, 22.0], egui::DragValue::new(&mut a.white[0]).range(5.0..=255.0).prefix("white "));
                    });
                    if a.black[0] != a.black[1] || a.black[0] != a.black[2] || a.white[0] != a.white[1] || a.white[0] != a.white[2] {
                        ui.label(egui::RichText::new("Per-channel levels from Auto colour are active.").size(11.5).weak());
                    }

                    section(ui, "Curves");
                    let ch_sel = app.edit.curve_channel;
                    match button_row(ui, &[("RGB", ch_sel == 0, ""), ("R", ch_sel == 1, ""), ("G", ch_sel == 2, ""), ("B", ch_sel == 3, ""), ("Reset", false, "Reset this curve")]) {
                        Some(4) => app.edit.adjust.curves[app.edit.curve_channel] = vec![[0.0, 0.0], [1.0, 1.0]],
                        Some(i) => app.edit.curve_channel = i,
                        None => {}
                    }
                    let ch = app.edit.curve_channel;
                    let color = [Color32::from_gray(230), Color32::from_rgb(235, 90, 90), Color32::from_rgb(90, 200, 110), Color32::from_rgb(90, 140, 240)][ch];
                    let e = &mut app.edit;
                    curve_editor(ui, &mut e.adjust.curves[ch], &mut e.curve_sel, color);
                    if pick {
                        app.tool = Tool::WbPick;
                    }

                    section(ui, "Sharpness & HDR");
                    slider_row(ui, "Sharpness", &mut app.edit.adjust.sharpness, 0.0..=100.0)
                        .on_hover_text("Strengthens edges and details without amplifying noise in flat areas");
                    // HDR screenshot fix: a strength slider (0 = off, 50 = standard).
                    let before_hdr = app.edit.hdr_strength;
                    slider_row(ui, "HDR fix", &mut app.edit.hdr_strength, 0.0..=100.0).on_hover_text(
                        "For screenshots taken on an HDR monitor that look washed out or too bright: removes the grey haze, darkens the mid-tones and revives pale colours. 0 = off, 50 = standard, 100 = strong. Compare with the original, then Apply",
                    );
                    if (app.edit.hdr_strength - before_hdr).abs() > 0.01 {
                        if let Some(px) = proxy(app) {
                            let fix = hdr_fix_strength(&px, app.edit.hdr_strength);
                            apply_hdr(&mut app.edit.adjust, &fix);
                        }
                    }

                    section(ui, "Upscale");
                    let (sw, sh) = app.doc.as_ref().map(|d| (d.display.width(), d.display.height())).unwrap_or((0, 0));
                    let cur_f = app.s.edit_upscale_factor;
                    let factors = [1.5f32, 2.0, 3.0, 4.0];
                    let labels: Vec<String> = factors.iter().map(|f| format!("{f}×")).collect();
                    let items: Vec<(&str, bool, &str)> = labels.iter().zip(factors).map(|(l, f)| (l.as_str(), cur_f == f, "")).collect();
                    if let Some(i) = button_row(ui, &items) {
                        app.s.edit_upscale_factor = factors[i];
                    }
                    slider_row(ui, "Detail", &mut app.s.edit_upscale_detail, 0.0..=100.0);
                    let fct = app.s.edit_upscale_factor;
                    let (tw, th) = (((sw as f32 * fct).round() as u32).max(1), ((sh as f32 * fct).round() as u32).max(1));
                    ui.label(egui::RichText::new(format!("{sw} × {sh}  →  {tw} × {th} px · processed on this computer")).size(11.5).weak());
                    let too_big = (tw as u64) * (th as u64) > 400_000_000;
                    if ui.add_enabled(!too_big && sw > 0, egui::Button::new("Upscale picture").min_size(vec2(ui.available_width(), 28.0))).on_disabled_hover_text("The result would be too large (over 400 megapixels)").clicked() {
                        upscale_picture(app, &ctx);
                    }

                    ui.add_space(8.0);
                    let pending = !app.edit.adjust.is_identity();
                    ui.horizontal(|ui| {
                        let w = ((ui.available_width() - ui.spacing().item_spacing.x) / 2.0).max(60.0);
                        if ui.add_enabled(pending, egui::Button::new(egui::RichText::new("Apply adjustments").strong()).fill(pal.accent).min_size(vec2(w, 30.0))).clicked() {
                            apply_adjustments(app, &ctx);
                        }
                        if ui.add_enabled(pending, egui::Button::new("Reset all").min_size(vec2(w, 30.0))).clicked() {
                            app.edit.adjust = Adjust::default();
                            app.edit.hdr_strength = 0.0;
                        }
                    });
                    if pending {
                        ui.checkbox(&mut app.edit.show_original, "Compare: show the original");
                    }

                    section(ui, "Save picture");
                    let has_ann = app.doc.as_ref().map(|d| !d.annotations.is_empty()).unwrap_or(false);
                    if has_ann {
                        ui.checkbox(&mut app.s.include_annotations, "Include annotations in the picture");
                        ui.label(egui::RichText::new("Vignette, blur and pixelate are always part of the saved picture.").size(11.0).weak());
                    }
                    let can_overwrite = app.doc.as_ref().map(|d| d.path.is_some()).unwrap_or(false);
                    if ui.add_sized([ui.available_width(), 30.0], egui::Button::new("Save a copy")).clicked() {
                        save_picture(app, &ctx, false);
                    }
                    let w = ui.available_width();
                    ui.add_enabled_ui(can_overwrite, |ui| {
                        if ui.add_sized([w, 30.0], egui::Button::new("Overwrite original").stroke(overwrite_stroke(can_overwrite))).clicked() {
                            app.edit.confirm_overwrite = true;
                        }
                    });
                    if ui.add_sized([w, 30.0], egui::Button::new("Save to clipboard")).on_hover_text("Copy the edited picture to the clipboard without creating a file").clicked() {
                        save_to_clipboard(app, &ctx);
                    }
                    if pending {
                        ui.label(egui::RichText::new("Pending adjustments are included when saving.").size(11.5).weak());
                    }
                    ui.label(egui::RichText::new("Projects (Ctrl+S) store the edited picture and keep annotations editable.").size(11.5).weak());
                });
                if busy {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new());
                        ui.label("Working…");
                    });
                }
            });
        });
    app.edit.panel_rect = Some((shown.response.rect, ctx.cumulative_frame_nr()));
}

/// Pixels shown across the "zoom to pixel level" window (odd: one in the middle).
const LOUPE_PX: i32 = 25;

/// The point being placed right now: a crop handle / corner or a perspective corner
/// (image coordinates), or None when nothing is being dragged.
pub fn placing_point(app: &App, ctx: &egui::Context) -> Option<P> {
    if let Some(i) = app.edit.persp_drag {
        return app.edit.persp.map(|q| q[i]);
    }
    let drag = app.edit.crop_drag.as_ref()?;
    let crop = app.edit.crop?;
    let c = crop.center();
    let angle = app.edit.crop_angle;
    let corners: Vec<P> = crop.corners().iter().map(|p| p.rotate_around(c, angle)).collect();
    let nearest = |p: P| corners.iter().copied().min_by(|a, b| a.dist(p).total_cmp(&b.dist(p)));
    match drag {
        // A handle: where it is now on the turned frame.
        CropDrag::Handle(h, _) => crop_handles(&crop).into_iter().find(|(hh, _)| hh == h).map(|(_, p)| p.rotate_around(c, angle)),
        CropDrag::Rotate => Some(rotate_handle(app, crop)),
        // A new frame: its corner under the mouse; moving the frame: its nearest corner.
        CropDrag::New(_) | CropDrag::Move(..) => nearest(ctx.input(|i| i.pointer.interact_pos()).map(|p| to_image(app, p))?),
    }
}

/// Test helper (`--show crop-loupe`): Edit with the crop frame's top-left corner
/// being dragged, so the "zoom to pixel level" window can be seen.
pub fn demo_crop_loupe(app: &mut App) {
    let b = image_bounds(app);
    let r = R { x: b.w * 0.2, y: b.h * 0.15, w: b.w * 0.6, h: b.h * 0.7 };
    app.edit.crop = Some(r);
    app.edit.crop_angle = 8.0;
    app.edit.crop_ref = (r.w, r.h);
    app.edit.crop_ref_angle = 0.0;
    app.edit.crop_drag = Some(CropDrag::Handle(Handle::Corner(0), r));
}

/// "Zoom to pixel level": while a crop or perspective point is placed, a small
/// square window over the right-hand panel shows that spot pixel by pixel (sharp,
/// no smoothing), with a thin crosshair on the exact point and the frame lines.
pub fn loupe(app: &mut App, ctx: &egui::Context) {
    let Some(p) = placing_point(app, ctx) else { return };
    let Some(doc) = app.doc.as_ref() else { return };
    let img = doc.display.clone();
    let (iw, ih) = (img.width() as i32, img.height() as i32);
    // Pixels around the point (outside the picture: dark).
    let half = LOUPE_PX / 2;
    let (cx, cy) = (p.x.floor() as i32, p.y.floor() as i32);
    let (ox, oy) = (cx - half, cy - half);
    let mut px = Vec::with_capacity((LOUPE_PX * LOUPE_PX * 4) as usize);
    for y in oy..oy + LOUPE_PX {
        for x in ox..ox + LOUPE_PX {
            if x >= 0 && y >= 0 && x < iw && y < ih {
                px.extend_from_slice(&img.get_pixel(x as u32, y as u32).0);
            } else {
                px.extend_from_slice(&[18, 18, 22, 255]);
            }
        }
    }
    let ci = egui::ColorImage::from_rgba_unmultiplied([LOUPE_PX as usize, LOUPE_PX as usize], &px);
    let tex = match &mut app.edit.loupe_tex {
        Some(t) => {
            t.set(ci, egui::TextureOptions::NEAREST);
            t.clone()
        }
        None => {
            let t = ctx.load_texture("edit-loupe", ci, egui::TextureOptions::NEAREST);
            app.edit.loupe_tex = Some(t.clone());
            t
        }
    };
    // Over the Photo panel when it is shown (this or the last frame), else at the top right.
    let frame_nr = ctx.cumulative_frame_nr();
    let panel = app.edit.panel_rect.filter(|(_, f)| frame_nr.saturating_sub(*f) <= 1).map(|(r, _)| r);
    let side = panel.map(|r| (r.width() - 40.0).clamp(160.0, 240.0)).unwrap_or(220.0);
    // The frame adds 6 points of margin and a 1-point border on each side.
    let top_left = match panel {
        Some(r) => pos2(r.center().x - side / 2.0 - 7.0, (app.winctl_bottom + 12.0).max(r.min.y + 52.0)),
        None => pos2(app.view.canvas.max.x - side - 16.0, (app.winctl_bottom + 12.0).max(app.view.canvas.min.y + 60.0)),
    };
    let k = side / LOUPE_PX as f32;
    let pal = icons::palette(app.dark());
    let lines: Vec<[P; 2]> = if let (Some(q), true) = (app.edit.persp, app.edit.persp_drag.is_some()) {
        (0..4).map(|i| [q[i], q[(i + 1) % 4]]).collect()
    } else if let Some(c) = app.edit.crop {
        let cc = c.center();
        let cs: Vec<P> = c.corners().iter().map(|p| p.rotate_around(cc, app.edit.crop_angle)).collect();
        (0..4).map(|i| [cs[i], cs[(i + 1) % 4]]).collect()
    } else {
        vec![]
    };
    egui::Area::new(egui::Id::unique("edit-loupe"))
        .order(egui::Order::Tooltip)
        .fixed_pos(top_left)
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(pal.chrome)
                .stroke(Stroke::new(1.0, icons::ACCENT))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(format!("Zoom to pixel level  ·  x {:.0}  y {:.0}", p.x, p.y)).size(11.5).color(pal.text_dim));
                    let (r, _) = ui.allocate_exact_size(vec2(side, side), egui::Sense::hover());
                    let painter = ui.painter().with_clip_rect(r);
                    let centre = r.center();
                    // Image pixel (x, y) → window point, with the exact point in the middle.
                    let to_win = |q: P| centre + vec2((q.x - p.x) * k, (q.y - p.y) * k);
                    let tex_rect = Rect::from_min_max(to_win(P::new(ox as f32, oy as f32)), to_win(P::new((ox + LOUPE_PX) as f32, (oy + LOUPE_PX) as f32)));
                    painter.rect_filled(r, CornerRadius::ZERO, Color32::from_rgb(18, 18, 22));
                    painter.image(tex.id(), tex_rect, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                    // The frame lines (crop edges / perspective outline) near the point.
                    for [a, b] in &lines {
                        painter.line_segment([to_win(*a), to_win(*b)], Stroke::new(1.0, icons::ACCENT.gamma_multiply(0.9)));
                    }
                    // Thin crosshair with a dark edge, readable on any picture.
                    let gap = 4.0;
                    for (a, b) in [(vec2(-side, 0.0), vec2(-gap, 0.0)), (vec2(gap, 0.0), vec2(side, 0.0)), (vec2(0.0, -side), vec2(0.0, -gap)), (vec2(0.0, gap), vec2(0.0, side))] {
                        painter.line_segment([centre + a, centre + b], Stroke::new(3.0, Color32::from_black_alpha(110)));
                        painter.line_segment([centre + a, centre + b], Stroke::new(1.0, Color32::WHITE));
                    }
                    painter.circle_stroke(centre, 1.5, Stroke::new(1.0, Color32::from_rgb(255, 80, 70)));
                });
        });
}

/// Whether the Edit session changed anything worth saving.
pub fn has_changes(app: &App) -> bool {
    !app.edit.adjust.is_identity() || app.doc.as_ref().map(|d| d.dirty || d.asset_dirty || !d.undo.is_empty()).unwrap_or(false)
}

/// "Done" button: offer to overwrite the original or save a copy.
pub fn done(app: &mut App) {
    app.commit_text_edit();
    if has_changes(app) {
        app.edit.done_prompt = true;
    } else {
        leave(app);
    }
}

fn leave(app: &mut App) {
    app.mode = Mode::View;
    app.tool = Tool::Select;
    app.pending_fit = app.view.fit;
}

/// Confirmation dialogs of the Edit mode (shown even after leaving it).
pub fn modals(app: &mut App, ctx: &egui::Context) {
    let ctx = ctx.clone();
    if app.edit.done_prompt {
        let can_overwrite = app.doc.as_ref().map(|d| d.path.is_some() && imaging::ext_of(d.path.as_ref().unwrap()) != "gif").unwrap_or(false);
        let has_ann = app.doc.as_ref().map(|d| !d.annotations.is_empty()).unwrap_or(false);
        let mut choice = 0;
        egui::Modal::new(egui::Id::unique("done-prompt")).show(&ctx, |ui| {
            ui.set_width(460.0);
            ui.label(egui::RichText::new("Finish editing").font(icons::semibold(18.0)));
            ui.label("How do you want to keep your changes?");
            ui.add_space(6.0);
            if has_ann {
                ui.checkbox(&mut app.s.include_annotations, "Include annotations in the picture");
                ui.label(egui::RichText::new("Vignette, blur and pixelate are always part of the saved picture.").size(11.0).weak());
            }
            let w = ui.available_width();
            if ui.add_enabled(can_overwrite, egui::Button::new(egui::RichText::new("Overwrite original").strong()).stroke(overwrite_stroke(can_overwrite)).min_size(vec2(w, 32.0))).on_disabled_hover_text("No original picture file (project or GIF): save a copy instead.").clicked() {
                choice = 1;
            }
            if ui.add(egui::Button::new("Save to clipboard").min_size(vec2(w, 32.0))).on_hover_text("Copy the edited picture to the clipboard without creating a file").clicked() {
                save_to_clipboard(app, &ctx);
            }
            if ui.add(egui::Button::new("Save a copy").min_size(vec2(w, 32.0))).clicked() {
                choice = 2;
            }
            if ui.add(egui::Button::new("Save as project (.pvp, annotations stay editable)").min_size(vec2(w, 32.0))).clicked() {
                choice = 3;
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("Back to the viewer without saving").on_hover_text("Changes stay in memory until you open another picture").clicked() {
                    choice = 4;
                }
                if ui.button("Cancel").clicked() {
                    choice = 5;
                }
            });
        });
        match choice {
            1 => {
                app.edit.done_prompt = false;
                app.edit.confirm_overwrite = true;
                app.edit.leave_after_save = true;
            }
            2 => {
                app.edit.done_prompt = false;
                save_picture(app, &ctx, false);
                leave(app);
            }
            3 => {
                app.edit.done_prompt = false;
                if !app.edit.adjust.is_identity() {
                    apply_adjustments(app, &ctx);
                    app.toast(&ctx, "Adjustments are being applied; save the project again if they are missing.");
                }
                app.save_project(&ctx, false, None);
                leave(app);
            }
            4 => {
                app.edit.done_prompt = false;
                leave(app);
            }
            5 => app.edit.done_prompt = false,
            _ => {}
        }
    }

    if app.edit.confirm_overwrite {
        let name = app.doc.as_ref().and_then(|d| d.path.as_ref()).and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let mut close = false;
        egui::Modal::new(egui::Id::unique("overwrite-confirm")).show(&ctx, |ui| {
            ui.set_width(440.0);
            ui.label(egui::RichText::new("Overwrite the original?").font(icons::semibold(17.0)));
            ui.label(format!("{name} will be replaced by the edited picture."));
            ui.checkbox(&mut app.edit.keep_backup, "Keep a backup of the original (name.original.ext)");
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(egui::RichText::new("Overwrite").strong()).fill(Color32::from_rgb(200, 80, 60))).clicked() {
                    close = true;
                    save_picture(app, &ctx, true);
                    if app.edit.leave_after_save {
                        leave(app);
                    }
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            });
        });
        if close {
            app.edit.confirm_overwrite = false;
            app.edit.leave_after_save = false;
        }
    }
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(8.0);
    ui.label(egui::RichText::new(tr(title)).font(icons::semibold(13.5)));
    ui.add_space(2.0);
}

// ---------------------------------------------------------------------------
// Histogram window (movable and resizable)
// ---------------------------------------------------------------------------

fn compute_hist(img: &RgbaImage) -> Box<[[u32; 256]; 4]> {
    let mut h = Box::new([[0u32; 256]; 4]);
    for p in img.as_raw().chunks_exact(4) {
        h[0][p[0] as usize] += 1;
        h[1][p[1] as usize] += 1;
        h[2][p[2] as usize] += 1;
        let l = (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) as usize;
        h[3][l.min(255)] += 1;
    }
    h
}

/// Histogram of the picture as currently shown (including pending adjustments).
pub fn histogram_window(app: &mut App, ctx: &egui::Context) {
    if app.mode != Mode::Annotate || !app.s.show_histogram || app.doc.is_none() {
        return;
    }
    let version = app.doc.as_ref().map(|d| d.image_version).unwrap_or(0);
    let adj = if app.edit.show_original { Adjust::default() } else { app.edit.adjust.clone() };
    let fresh = app.edit.hist.as_ref().map(|(a, v, _)| *a == adj && *v == version).unwrap_or(false);
    if !fresh {
        let src = if adj.is_identity() {
            proxy(app)
        } else {
            match app.edit.preview.as_ref().filter(|(a, v, _)| *a == adj && *v == version) {
                Some(_) => app.edit.preview_img.clone(),
                None => proxy(app).map(|p| Arc::new(adj.apply(&p))),
            }
        };
        if let Some(img) = src {
            app.edit.hist = Some((adj, version, compute_hist(&img)));
        }
    }
    let mut open = app.s.show_histogram;
    // Always in the bottom-left corner, above the bottom toolbar and the thumbnail
    // strip, beside the tool palette if they would meet. 240 × 120 (80% of the
    // former 300 × 150).
    let size = vec2(240.0, 120.0);
    let canvas = app.view.canvas;
    let bottom = (app.bottom_chrome_top - 10.0).min(canvas.max.y - 12.0);
    let mut x = canvas.min.x + 12.0;
    let top = bottom - size.y;
    if app.palette_rect.is_positive() && app.palette_rect.max.y + 8.0 > top && app.palette_rect.min.x < x + size.x {
        x = app.palette_rect.max.x + 10.0;
    }
    let names = ["RGB", "Luminance", "Red", "Green", "Blue"];
    egui::Window::new(tr("Histogram"))
        .id(egui::Id::unique("histogram-window"))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .movable(false)
        .scroll(false)
        .frame(egui::Frame::NONE.fill(icons::palette(app.dark()).chrome).corner_radius(CornerRadius::same(10)).shadow(egui::epaint::Shadow { offset: [0, 4], blur: 18, spread: 0, color: Color32::from_black_alpha(70) }))
        .fixed_pos(pos2(x, top))
        .fixed_size(size)
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let rect = ui.max_rect();
            let resp = ui.allocate_rect(rect, egui::Sense::click());
            let p = ui.painter_at(rect);
            let label = egui::Rect::from_min_size(rect.min + vec2(6.0, 4.0), vec2(90.0, 18.0));
            let lresp = ui.interact(label, ui.scope_id().with("hist-mode"), egui::Sense::click());
            if lresp.clicked() {
                app.edit.hist_mode = (app.edit.hist_mode + 1) % names.len();
            }
            resp.on_hover_text("Histogram · click the name to change channel · right-click for options")
                .context_menu(|ui| {
                    for (i, n) in names.iter().enumerate() {
                        if ui.radio(app.edit.hist_mode == i, *n).clicked() {
                            app.edit.hist_mode = i;
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.button("Close").clicked() {
                        open = false;
                        ui.close();
                    }
                });
            if ui.rect_contains_pointer(rect) {
                let x = Rect::from_center_size(rect.right_top() + vec2(-12.0, 12.0), vec2(20.0, 20.0));
                if ui.put(x, egui::Button::new(egui::RichText::new("✕").color(Color32::from_gray(200))).frame(false)).on_hover_text(tr("Close")).clicked() {
                    open = false;
                }
            }
            let Some((_, _, h)) = &app.edit.hist else { return };
            let h = h.clone();
            let h = &h;
            p.text(label.left_center(), egui::Align2::LEFT_CENTER, format!("{} ▾", names[app.edit.hist_mode]), egui::FontId::proportional(11.5), Color32::from_gray(190));
            let channels: Vec<(usize, Color32)> = match app.edit.hist_mode {
                0 => vec![(0, Color32::from_rgba_unmultiplied(235, 70, 70, 120)), (1, Color32::from_rgba_unmultiplied(70, 210, 90, 120)), (2, Color32::from_rgba_unmultiplied(70, 130, 245, 120))],
                1 => vec![(3, Color32::from_gray(210))],
                2 => vec![(0, Color32::from_rgb(235, 80, 80))],
                3 => vec![(1, Color32::from_rgb(80, 210, 100))],
                _ => vec![(2, Color32::from_rgb(80, 140, 245))],
            };
            // Scale on the 99th percentile of the bins so one spike does not flatten the rest.
            let mut all: Vec<u32> = channels.iter().flat_map(|(c, _)| h[*c].iter().copied()).collect();
            all.sort_unstable();
            let top = (all[(all.len() as f32 * 0.99) as usize].max(1)) as f32 * 1.1;
            for (c, col) in channels {
                let mut pts = vec![rect.left_bottom()];
                for i in 0..256 {
                    let x = rect.min.x + rect.width() * i as f32 / 255.0;
                    let v = (h[c][i] as f32 / top).min(1.0);
                    pts.push(pos2(x, rect.max.y - v * (rect.height() - 2.0)));
                }
                pts.push(rect.right_bottom());
                // Filled area as vertical slices (the outline is not convex).
                for w in pts[1..pts.len() - 1].windows(2) {
                    let poly = vec![pos2(w[0].x, rect.max.y), w[0], w[1], pos2(w[1].x, rect.max.y)];
                    p.add(egui::Shape::convex_polygon(poly, col.gamma_multiply(0.6), Stroke::NONE));
                }
                p.add(egui::Shape::line(pts[1..pts.len() - 1].to_vec(), Stroke::new(1.2, col)));
            }
            for i in 1..4 {
                p.vline(rect.min.x + rect.width() * i as f32 / 4.0, rect.y_range(), Stroke::new(1.0, Color32::from_white_alpha(18)));
            }
        });
    app.s.show_histogram = open;
}