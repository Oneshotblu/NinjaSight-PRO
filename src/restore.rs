//! Old photographs: **Repair** and **Colorize** (Edit › Photo panel).
//!
//! Both run entirely on this computer with classic image processing (no AI
//! model, nothing downloaded):
//!
//! * Repair — removes the yellowing / fading cast (a black-and-white photo
//!   becomes neutral grey, a faded colour photo gets its colours back), takes
//!   out dust, spots and fine scratches (compared with a morphologically
//!   cleaned copy, with a texture guard so hair and fine detail stay), reduces
//!   film grain with an edge-preserving filter, restores contrast and local
//!   depth, and sharpens gently.
//! * Colorize — gives a black-and-white photo natural colours: sky (bright,
//!   smooth, from the top edge) blue with white-grey clouds; foliage (darker
//!   areas clearly more textured than the film grain, at the photo's edges, not
//!   in its centre, at most about a third of the photo) green; skin (compact,
//!   very smooth, mid-bright areas) warm; backdrops and walls (large smooth
//!   areas touching two edges) a quiet neutral; everything else a restrained
//!   natural tone. Pen strokes drawn on the photo act as colour hints that
//!   spread up to the edges of their area. The colours are snapped to the
//!   picture's edges (guided filter) and laid on the original brightness, so
//!   no detail is lost. The full-strength result is kept so the Colour slider
//!   can change the strength afterwards (see `edit::blend_colour`).

use image::RgbaImage;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// Progress of a running repair / colorize (shown with the spinner).
pub struct Progress {
    pub percent: AtomicU32,
    pub stage: Mutex<String>,
}

impl Progress {
    pub fn new() -> Arc<Progress> {
        Arc::new(Progress { percent: AtomicU32::new(0), stage: Mutex::new("Starting…".into()) })
    }
    fn set(&self, pct: u32, stage: &str) {
        self.percent.store(pct.min(100), Ordering::Relaxed);
        *self.stage.lock().unwrap_or_else(|e| e.into_inner()) = stage.to_string();
    }
}

/// A colour hint: a pen stroke (image coordinates), its width and colour.
#[derive(Clone, Debug)]
pub struct Hint {
    pub points: Vec<(f32, f32)>,
    pub width: f32,
    pub rgb: [u8; 3],
}

/// What Repair found and did.
#[derive(Clone, Debug, Default)]
pub struct RepairReport {
    pub monochrome: bool,
    /// Pixels replaced as dust, spots or scratches.
    pub spot_pixels: usize,
}

// ---------------------------------------------------------------------------
// Planes and filters
// ---------------------------------------------------------------------------

type Plane = Vec<f32>;

fn threads() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 16)
}

/// Runs `f(y, row)` for every row of `out` (width `w`), spread over the cores.
fn par_rows(out: &mut [f32], w: usize, f: impl Fn(usize, &mut [f32]) + Sync) {
    let h = out.len() / w.max(1);
    let n = threads().min(h.max(1));
    let per = h.div_ceil(n).max(1);
    std::thread::scope(|s| {
        for (i, chunk) in out.chunks_mut(per * w).enumerate() {
            let f = &f;
            s.spawn(move || {
                for (k, row) in chunk.chunks_mut(w).enumerate() {
                    f(i * per + k, row);
                }
            });
        }
    });
}

/// Mean over a (2r+1)² box (edges use the pixels that exist).
fn box_mean(src: &[f32], w: usize, h: usize, r: usize) -> Plane {
    if r == 0 {
        return src.to_vec();
    }
    // Horizontal pass with prefix sums.
    let mut tmp = vec![0f32; w * h];
    par_rows(&mut tmp, w, |y, row| {
        let line = &src[y * w..(y + 1) * w];
        let mut pre = vec![0f64; w + 1];
        for x in 0..w {
            pre[x + 1] = pre[x] + line[x] as f64;
        }
        for x in 0..w {
            let a = x.saturating_sub(r);
            let b = (x + r + 1).min(w);
            row[x] = ((pre[b] - pre[a]) / (b - a) as f64) as f32;
        }
    });
    // Vertical pass with running column sums.
    let mut out = vec![0f32; w * h];
    let mut sum = vec![0f64; w];
    let mut count = 0usize;
    for y in 0..r.min(h) {
        for x in 0..w {
            sum[x] += tmp[y * w + x] as f64;
        }
        count += 1;
    }
    for y in 0..h {
        let add = y + r;
        if add < h {
            for x in 0..w {
                sum[x] += tmp[add * w + x] as f64;
            }
            count += 1;
        }
        if y > r {
            let sub = y - r - 1;
            for x in 0..w {
                sum[x] -= tmp[sub * w + x] as f64;
            }
            count -= 1;
        }
        let inv = 1.0 / count.max(1) as f64;
        for x in 0..w {
            out[y * w + x] = (sum[x] * inv) as f32;
        }
    }
    out
}

/// Minimum (`max == false`) or maximum over a (2r+1)² square, separable.
fn min_max(src: &[f32], w: usize, h: usize, r: usize, max: bool) -> Plane {
    let pick = |a: f32, b: f32| if max { a.max(b) } else { a.min(b) };
    let mut tmp = vec![0f32; w * h];
    par_rows(&mut tmp, w, |y, row| {
        let line = &src[y * w..(y + 1) * w];
        for x in 0..w {
            let mut v = line[x];
            for k in x.saturating_sub(r)..(x + r + 1).min(w) {
                v = pick(v, line[k]);
            }
            row[x] = v;
        }
    });
    let mut out = vec![0f32; w * h];
    par_rows(&mut out, w, |y, row| {
        row.copy_from_slice(&tmp[y * w..(y + 1) * w]);
        for k in y.saturating_sub(r)..(y + r + 1).min(h) {
            let other = &tmp[k * w..(k + 1) * w];
            for x in 0..w {
                row[x] = pick(row[x], other[x]);
            }
        }
    });
    out
}

/// Value below which `q` (0..1) of the plane lies (plane values 0..1).
fn percentile(p: &[f32], q: f32) -> f32 {
    const BINS: usize = 4096;
    let mut hist = vec![0u64; BINS];
    let step = (p.len() / 2_000_000).max(1);
    let mut n = 0u64;
    for v in p.iter().step_by(step) {
        hist[((v.clamp(0.0, 1.0) * (BINS - 1) as f32) as usize).min(BINS - 1)] += 1;
        n += 1;
    }
    let target = (q.clamp(0.0, 1.0) as f64 * n as f64) as u64;
    let mut acc = 0;
    for (i, c) in hist.iter().enumerate() {
        acc += c;
        if acc >= target {
            return i as f32 / (BINS - 1) as f32;
        }
    }
    1.0
}

/// Self-guided edge-preserving smoothing (He et al.), radius `r`, regularisation `eps`.
fn guided_self(i: &[f32], w: usize, h: usize, r: usize, eps: f32) -> Plane {
    let mean_i = box_mean(i, w, h, r);
    let sq: Plane = i.iter().map(|v| v * v).collect();
    let mean_ii = box_mean(&sq, w, h, r);
    drop(sq);
    let mut a = vec![0f32; w * h];
    let mut b = vec![0f32; w * h];
    for k in 0..w * h {
        let var = (mean_ii[k] - mean_i[k] * mean_i[k]).max(0.0);
        a[k] = var / (var + eps);
        b[k] = mean_i[k] - a[k] * mean_i[k];
    }
    drop(mean_i);
    drop(mean_ii);
    let ma = box_mean(&a, w, h, r);
    let mb = box_mean(&b, w, h, r);
    (0..w * h).map(|k| ma[k] * i[k] + mb[k]).collect()
}

/// Joint guided filter: `p` follows the edges of the guide `i`.
fn guided_joint(i: &[f32], p: &[f32], w: usize, h: usize, r: usize, eps: f32) -> Plane {
    let mean_i = box_mean(i, w, h, r);
    let mean_p = box_mean(p, w, h, r);
    let ii: Plane = i.iter().map(|v| v * v).collect();
    let ip: Plane = i.iter().zip(p).map(|(a, b)| a * b).collect();
    let mean_ii = box_mean(&ii, w, h, r);
    let mean_ip = box_mean(&ip, w, h, r);
    let mut a = vec![0f32; w * h];
    let mut b = vec![0f32; w * h];
    for k in 0..w * h {
        let var = (mean_ii[k] - mean_i[k] * mean_i[k]).max(0.0);
        let cov = mean_ip[k] - mean_i[k] * mean_p[k];
        a[k] = cov / (var + eps);
        b[k] = mean_p[k] - a[k] * mean_i[k];
    }
    let ma = box_mean(&a, w, h, r);
    let mb = box_mean(&b, w, h, r);
    (0..w * h).map(|k| ma[k] * i[k] + mb[k]).collect()
}

/// Area-average reduction to `tw` × `th`.
fn downscale(src: &[f32], w: usize, h: usize, tw: usize, th: usize) -> Plane {
    let mut out = vec![0f32; tw * th];
    let (sx, sy) = (w as f32 / tw as f32, h as f32 / th as f32);
    par_rows(&mut out, tw, |y, row| {
        let y0 = (y as f32 * sy) as usize;
        let y1 = (((y + 1) as f32 * sy).ceil() as usize).clamp(y0 + 1, h);
        for (x, o) in row.iter_mut().enumerate() {
            let x0 = (x as f32 * sx) as usize;
            let x1 = (((x + 1) as f32 * sx).ceil() as usize).clamp(x0 + 1, w);
            let mut s = 0.0;
            for yy in y0..y1 {
                for xx in x0..x1 {
                    s += src[yy * w + xx];
                }
            }
            *o = s / ((y1 - y0) * (x1 - x0)) as f32;
        }
    });
    out
}

/// Bilinear enlargement to `tw` × `th` (pixel centres aligned).
fn upsample(src: &[f32], w: usize, h: usize, tw: usize, th: usize) -> Plane {
    let mut out = vec![0f32; tw * th];
    let (sx, sy) = (w as f32 / tw as f32, h as f32 / th as f32);
    par_rows(&mut out, tw, |y, row| {
        let fy = ((y as f32 + 0.5) * sy - 0.5).clamp(0.0, (h - 1) as f32);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(h - 1);
        let ty = fy - y0 as f32;
        for (x, o) in row.iter_mut().enumerate() {
            let fx = ((x as f32 + 0.5) * sx - 0.5).clamp(0.0, (w - 1) as f32);
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min(w - 1);
            let tx = fx - x0 as f32;
            let a = src[y0 * w + x0] * (1.0 - tx) + src[y0 * w + x1] * tx;
            let b = src[y1 * w + x0] * (1.0 - tx) + src[y1 * w + x1] * tx;
            *o = a * (1.0 - ty) + b * ty;
        }
    });
    out
}

fn luma_plane(img: &RgbaImage) -> Plane {
    img.as_raw().chunks_exact(4).map(|p| (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) / 255.0).collect()
}

/// Is this a black-and-white photo (possibly yellowed or sepia-toned)? Such a
/// print has little colour, or colour of one single hue everywhere; a real
/// colour photo has colours of many hues.
pub fn is_monochrome(img: &RgbaImage) -> bool {
    let raw = img.as_raw();
    let step = ((raw.len() / 4) / 300_000).max(1) * 4;
    let (mut sx, mut sy, mut sm, mut n) = (0f64, 0f64, 0f64, 0u64);
    let mut i = 0;
    while i + 3 < raw.len() {
        let (r, g, b) = (raw[i] as f64, raw[i + 1] as f64, raw[i + 2] as f64);
        // Chroma (YCbCr without the brightness).
        let cb = -0.1687 * r - 0.3313 * g + 0.5 * b;
        let cr = 0.5 * r - 0.4187 * g - 0.0813 * b;
        let m = (cb * cb + cr * cr).sqrt();
        sx += cb;
        sy += cr;
        sm += m;
        n += 1;
        i += step;
    }
    if n == 0 {
        return true;
    }
    let mean_chroma = sm / n as f64;
    // Mean resultant length: 1 = every pixel has the same hue.
    let one_hue = (sx * sx + sy * sy).sqrt() / sm.max(1e-9);
    mean_chroma < 6.0 || (one_hue > 0.85 && mean_chroma < 40.0)
}

/// Typical noise level (robust standard deviation of the fine detail).
fn noise_sigma(l: &[f32], w: usize, h: usize) -> f32 {
    let m = box_mean(l, w, h, 1);
    let mut d: Vec<f32> = l.iter().zip(&m).step_by(((w * h) / 300_000).max(1)).map(|(a, b)| (a - b).abs()).collect();
    if d.is_empty() {
        return 0.01;
    }
    let mid = d.len() / 2;
    d.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
    (d[mid] * 1.4826 * 1.2).clamp(0.002, 0.08)
}

// ---------------------------------------------------------------------------
// Repair
// ---------------------------------------------------------------------------

pub fn repair(img: &RgbaImage, prog: &Progress) -> (RgbaImage, RepairReport) {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let mut report = RepairReport::default();
    if w < 8 || h < 8 {
        return (img.clone(), report);
    }
    prog.set(3, "Looking at the photo…");
    report.monochrome = is_monochrome(img);

    // 1. Fading and colour cast.
    prog.set(8, "Removing yellowing and fading…");
    let mut work = img.clone();
    if !report.monochrome {
        // Faded colour photo: each channel stretched on its own (the cast goes).
        let raw = work.as_raw();
        let mut lo = [0f32; 3];
        let mut hi = [1f32; 3];
        for c in 0..3 {
            let ch: Plane = raw.chunks_exact(4).step_by(((w * h) / 1_000_000).max(1)).map(|p| p[c] as f32 / 255.0).collect();
            lo[c] = percentile(&ch, 0.004);
            hi[c] = percentile(&ch, 0.996).max(lo[c] + 0.05);
        }
        for p in work.pixels_mut() {
            for c in 0..3 {
                let v = (p.0[c] as f32 / 255.0 - lo[c]) / (hi[c] - lo[c]);
                p.0[c] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }
    let before = luma_plane(&work);
    let mut l = before.clone();
    let sigma = noise_sigma(&l, w, h);

    // 2. Dust, spots and fine scratches.
    prog.set(15, "Finding dust, spots and scratches…");
    let r = 2;
    let ero = min_max(&l, w, h, r, false);
    let dil = min_max(&l, w, h, r, true);
    prog.set(28, "Finding dust, spots and scratches…");
    let opened = min_max(&ero, w, h, r, true); // bright specks removed
    drop(ero);
    let closed = min_max(&dil, w, h, r, false); // dark specks removed
    drop(dil);
    prog.set(42, "Removing dust, spots and scratches…");
    let clean: Plane = opened.iter().zip(&closed).map(|(a, b)| (a + b) * 0.5).collect();
    // Texture of the photo itself: in busy areas (hair, foliage, patterned cloth)
    // only very strong specks count.
    let fine = box_mean(&l, w, h, 1);
    let dev: Plane = l.iter().zip(&fine).map(|(a, b)| (a - b).abs()).collect();
    drop(fine);
    let texture = box_mean(&dev, w, h, 5);
    drop(dev);
    let t = (4.0 * sigma).max(0.07);
    // Candidates: 1 = dark speck, 2 = bright speck.
    let mut cand = vec![0u8; w * h];
    for k in 0..w * h {
        let need = t + 2.0 * texture[k];
        let dark = closed[k] - l[k];
        let bright = l[k] - opened[k];
        if dark > need && dark >= bright {
            cand[k] = 1;
        } else if bright > need {
            cand[k] = 2;
        }
    }
    drop(texture);
    // Dust is sparse: where candidates are dense it is detail, not dust.
    let dens = box_mean(&cand.iter().map(|c| (*c > 0) as u8 as f32).collect::<Plane>(), w, h, 7);
    let mask: Vec<bool> = (0..w * h).map(|k| cand[k] > 0 && dens[k] < 0.12).collect();
    drop(dens);
    // Only small specks and thin lines (scratches) are repaired.
    let mut fix = vec![f32::NAN; w * h];
    for reg in regions(&mask, w, h) {
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        for &k in &reg {
            let (x, y) = (k % w, k / w);
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
        }
        let (bw, bh) = (x1 - x0 + 1, y1 - y0 + 1);
        let (short, long) = (bw.min(bh), bw.max(bh));
        let speck = reg.len() <= 64 && long <= 12;
        let line = short <= 4 && long >= 4 * short && (reg.len() as f32) <= 3.5 * long as f32;
        if speck || line {
            for &k in &reg {
                fix[k] = if cand[k] == 1 { closed[k] } else { opened[k] };
            }
        }
    }
    drop(cand);
    // Grow the repairs by one pixel (soft edges of the specks) and apply them.
    let mut count = 0;
    let mut out_l = l.clone();
    for y in 0..h {
        for x in 0..w {
            let k = y * w + x;
            if !fix[k].is_nan() {
                out_l[k] = fix[k];
                count += 1;
                continue;
            }
            let mut near = false;
            'n: for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let (yy, xx) = (y as i32 + dy, x as i32 + dx);
                    if yy >= 0 && xx >= 0 && (yy as usize) < h && (xx as usize) < w && !fix[yy as usize * w + xx as usize].is_nan() {
                        near = true;
                        break 'n;
                    }
                }
            }
            if near {
                out_l[k] = 0.5 * l[k] + 0.5 * clean[k];
            }
        }
    }
    report.spot_pixels = count;
    l = out_l;
    drop(opened);
    drop(closed);
    drop(clean);
    drop(fix);

    // 3. Grain.
    prog.set(58, "Reducing grain…");
    let eps = (2.2 * sigma).powi(2) + 1e-5;
    let smooth = guided_self(&l, w, h, 2, eps);
    for k in 0..w * h {
        l[k] = 0.3 * l[k] + 0.7 * smooth[k];
    }
    drop(smooth);

    // 4. Contrast and depth.
    prog.set(74, "Restoring contrast…");
    let lo = percentile(&l, 0.003);
    let hi = percentile(&l, 0.997).max(lo + 0.1);
    for v in l.iter_mut() {
        *v = 0.015 + (*v - lo) / (hi - lo) * 0.97;
    }
    let big_r = (w.max(h) / 60).clamp(4, 80);
    let big = box_mean(&box_mean(&l, w, h, big_r), w, h, big_r);
    for k in 0..w * h {
        let d = (l[k] - big[k]).clamp(-0.25, 0.25);
        l[k] += 0.22 * d;
    }
    drop(big);

    // 5. Gentle sharpening (the grain is left alone).
    prog.set(88, "Sharpening…");
    let soft = box_mean(&box_mean(&l, w, h, 1), w, h, 1);
    for k in 0..w * h {
        let d = l[k] - soft[k];
        let amount = if d.abs() > 1.5 * sigma { 0.55 } else { 0.15 };
        l[k] = (l[k] + amount * d).clamp(0.0, 1.0);
    }
    drop(soft);

    // 6. Back to a picture.
    prog.set(96, "Finishing…");
    let mut out = work;
    for (k, p) in out.pixels_mut().enumerate() {
        if report.monochrome {
            let v = (l[k] * 255.0).round().clamp(0.0, 255.0) as u8;
            p.0[0] = v;
            p.0[1] = v;
            p.0[2] = v;
        } else {
            let d = (l[k] - before[k]) * 255.0;
            for c in 0..3 {
                p.0[c] = (p.0[c] as f32 + d).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    prog.set(100, "Done");
    (out, report)
}

// ---------------------------------------------------------------------------
// Colorize
// ---------------------------------------------------------------------------

fn srgb_to_lin(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn lab_f(t: f32) -> f32 {
    if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 }
}

fn lab_f_inv(f: f32) -> f32 {
    let c = f * f * f;
    if c > 0.008856 { c } else { (f - 16.0 / 116.0) / 7.787 }
}

/// sRGB (0..1) → (a, b) of CIE Lab (D65).
pub fn rgb_to_ab(rgb: [f32; 3]) -> (f32, f32) {
    let (r, g, b) = (srgb_to_lin(rgb[0]), srgb_to_lin(rgb[1]), srgb_to_lin(rgb[2]));
    let x = (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047;
    let y = 0.2126729 * r + 0.7151522 * g + 0.0721750 * b;
    let z = (0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883;
    let (fx, fy, fz) = (lab_f(x), lab_f(y), lab_f(z));
    (500.0 * (fx - fy), 200.0 * (fy - fz))
}

/// Linear light → sRGB byte, through a table (fast).
struct ToSrgb(Vec<u8>);

impl ToSrgb {
    fn new() -> Self {
        ToSrgb(
            (0..4096)
                .map(|i| {
                    let c = i as f32 / 4095.0;
                    let s = if c <= 0.0031308 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
                    (s * 255.0).round().clamp(0.0, 255.0) as u8
                })
                .collect(),
        )
    }
    fn get(&self, lin: f32) -> u8 {
        self.0[(lin.clamp(0.0, 1.0) * 4095.0) as usize]
    }
}

/// Lab → sRGB bytes.
fn lab_to_rgb(l: f32, a: f32, b: f32, t: &ToSrgb) -> [u8; 3] {
    let fy = (l + 16.0) / 116.0;
    let x = 0.95047 * lab_f_inv(fy + a / 500.0);
    let y = lab_f_inv(fy);
    let z = 1.08883 * lab_f_inv(fy - b / 200.0);
    let r = 3.2404542 * x - 1.5371385 * y - 0.4985314 * z;
    let g = -0.9692660 * x + 1.8760108 * y + 0.0415560 * z;
    let bb = 0.0556434 * x - 0.2040259 * y + 1.0572252 * z;
    [t.get(r), t.get(g), t.get(bb)]
}

/// Natural colour for a brightness (0..1) where nothing more is known:
/// cool deep shadows, warm earth, skin, cream highlights.
fn natural_ab(v: f32) -> (f32, f32) {
    const STOPS: [(f32, f32, f32); 6] = [(0.0, 1.0, -1.0), (0.15, 3.0, 3.0), (0.35, 7.0, 13.0), (0.6, 9.5, 17.0), (0.82, 5.0, 11.0), (1.0, 0.0, 2.0)];
    for w in STOPS.windows(2) {
        let (v0, a0, b0) = w[0];
        let (v1, a1, b1) = w[1];
        if v <= v1 {
            let t = ((v - v0) / (v1 - v0)).clamp(0.0, 1.0);
            return (a0 + (a1 - a0) * t, b0 + (b1 - b0) * t);
        }
    }
    (0.0, 2.0)
}

/// Connected regions (4-neighbour) of `mask`, as lists of indices.
fn regions(mask: &[bool], w: usize, h: usize) -> Vec<Vec<usize>> {
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    for s in 0..w * h {
        if !mask[s] || seen[s] {
            continue;
        }
        let mut list = vec![s];
        seen[s] = true;
        let mut i = 0;
        while i < list.len() {
            let k = list[i];
            i += 1;
            let (x, y) = (k % w, k / w);
            let mut push = |n: usize| {
                if mask[n] && !seen[n] {
                    seen[n] = true;
                    list.push(n);
                }
            };
            if x > 0 {
                push(k - 1);
            }
            if x + 1 < w {
                push(k + 1);
            }
            if y > 0 {
                push(k - w);
            }
            if y + 1 < h {
                push(k + w);
            }
        }
        out.push(list);
    }
    out
}

/// Colorizes a (black-and-white) photo. `strength` 0..1 scales the colours.
pub fn colorize(img: &RgbaImage, strength: f32, hints: &[Hint], prog: &Progress) -> RgbaImage {
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w < 8 || h < 8 {
        return img.clone();
    }
    prog.set(3, "Looking at the photo…");
    let full = luma_plane(img);

    // Working size (colours are smooth; they are laid on the full-size brightness at the end).
    let work_side = 1536usize;
    let k = (work_side as f32 / w.max(h) as f32).min(1.0);
    let (ww, wh) = (((w as f32 * k).round() as usize).max(8), ((h as f32 * k).round() as usize).max(8));
    let lw = if (ww, wh) == (w, h) { full.clone() } else { downscale(&full, w, h, ww, wh) };
    // Analysis size for recognising sky, foliage and hints.
    let ka = (420.0 / ww.max(wh) as f32).min(1.0);
    let (aw, ah) = (((ww as f32 * ka).round() as usize).max(8), ((wh as f32 * ka).round() as usize).max(8));
    let la = downscale(&lw, ww, wh, aw, ah);
    let (p1, p99) = (percentile(&la, 0.01), percentile(&la, 0.99));
    let ln: Plane = la.iter().map(|v| ((v - p1) / (p99 - p1).max(0.05)).clamp(0.0, 1.0)).collect();
    // Texture of shapes (leaves, cobbles…), not of film grain: measured on a
    // slightly smoothed copy, and later compared with this photo's grain level.
    let lns = box_mean(&ln, aw, ah, 1);
    let ms = box_mean(&lns, aw, ah, 2);
    let dev: Plane = lns.iter().zip(&ms).map(|(a, b)| (a - b).abs()).collect();
    let tex = box_mean(&dev, aw, ah, 2);
    drop(lns);
    drop(ms);
    drop(dev);
    let grain = noise_sigma(&ln, aw, ah);

    // Sky: bright and smooth, reached from the top edge, in the upper part.
    prog.set(18, "Recognising sky and foliage…");
    let mut sky = vec![false; aw * ah];
    {
        // Seeds: bright, smooth pixels of the top rows; the sky then grows only
        // through pixels almost as bright (walls, clothes and faces stay out).
        let top = (ah / 40).max(1);
        let mut stack: Vec<usize> = (0..aw * top).filter(|&k| ln[k] > 0.6 && tex[k] < 0.035).collect();
        let seed_mean = if stack.is_empty() { 1.0 } else { stack.iter().map(|&k| ln[k]).sum::<f32>() / stack.len() as f32 };
        let floor = (seed_mean - 0.14).max(0.62);
        let ok = |k: usize| ln[k] > floor && tex[k] < 0.04 && k / aw < ah * 13 / 20;
        stack.retain(|&k| ok(k));
        for &s in &stack {
            sky[s] = true;
        }
        while let Some(k) = stack.pop() {
            let (x, y) = (k % aw, k / aw);
            for n in [if x > 0 { Some(k - 1) } else { None }, if x + 1 < aw { Some(k + 1) } else { None }, if y > 0 { Some(k - aw) } else { None }, if y + 1 < ah { Some(k + aw) } else { None }].into_iter().flatten() {
                if !sky[n] && ok(n) && (ln[n] - ln[k]).abs() < 0.05 {
                    sky[n] = true;
                    stack.push(n);
                }
            }
        }
        if sky.iter().filter(|s| **s).count() < aw * ah / 50 {
            sky.iter_mut().for_each(|s| *s = false);
        }
    }
    let sky_bottom = (0..aw * ah).filter(|&k| sky[k]).map(|k| k / aw).max().unwrap_or(0).max(1);
    // Foliage: large, clearly textured (well above the grain), mid-dark areas
    // reaching an edge of the photo and not mostly in its centre (where people,
    // hair and patterned clothes are). Before, the threshold was the photo's own
    // median texture, so on a grainy print half the picture turned green.
    // Grain level: the texture of the smoothest parts of the photo (sky, walls,
    // backdrop), where there is nothing but grain.
    let tex4: Plane = tex.iter().map(|t| (t * 4.0).min(1.0)).collect();
    let median_tex = percentile(&tex4, 0.5) / 4.0;
    let grain_tex = percentile(&tex4, 0.15) / 4.0;
    drop(tex4);
    let mut tex_thr = 0.03f32.max(1.3 * median_tex).max(3.0 * grain_tex);
    let n = aw * ah;
    let find_foliage = |thr: f32| -> (Vec<bool>, Vec<bool>) {
        // Leaves are darker than most stone, plaster or paving.
        let mask: Vec<bool> = (0..n).map(|k| !sky[k] && tex[k] > thr && ln[k] > 0.04 && ln[k] < 0.48).collect();
        let smooth = box_mean(&mask.iter().map(|b| *b as u8 as f32).collect::<Plane>(), aw, ah, 3);
        let area: Vec<bool> = (0..n).map(|k| !sky[k] && smooth[k] > 0.33 && ln[k] < 0.7).collect();
        let mut veg = vec![false; n];
        for reg in regions(&area, aw, ah) {
            if reg.len() <= n / 40 {
                continue;
            }
            let mean_l = reg.iter().map(|&k| ln[k]).sum::<f32>() / reg.len() as f32;
            if mean_l > 0.45 {
                continue;
            }
            let edge = reg.iter().any(|&k| {
                let (x, y) = (k % aw, k / aw);
                x == 0 || x + 1 == aw || y + 1 == ah || y == 0
            });
            let centre = reg
                .iter()
                .filter(|&&k| {
                    let (x, y) = (k % aw, k / aw);
                    x * 10 > aw * 3 && x * 10 < aw * 7 && y * 20 > ah * 3
                })
                .count();
            if edge && centre * 2 < reg.len() {
                for k in reg {
                    veg[k] = true;
                }
            }
        }
        (mask, veg)
    };
    let (mut veg_mask, mut veg) = find_foliage(tex_thr);
    // Never more than about a third of the photo: tighten, or leave green out.
    for _ in 0..6 {
        if veg.iter().filter(|v| **v).count() * 100 <= n * 35 {
            break;
        }
        tex_thr *= 1.25;
        (veg_mask, veg) = find_foliage(tex_thr);
    }
    if veg.iter().filter(|v| **v).count() * 100 > n * 35 {
        veg.iter_mut().for_each(|v| *v = false);
    }
    // (No "lawn along the bottom" rule: in grey it cannot be told from cobbles or
    // paving, and a green road is worse than a neutral lawn — a Pen hint colours it.)
    // Clouds: smooth, lighter patches enclosed by the sky — white-grey, not warm.
    let mut cloud = vec![false; n];
    if sky.iter().any(|s| *s) {
        let candidate: Vec<bool> = (0..n).map(|k| !sky[k] && !veg[k] && k / aw < ah * 6 / 10 && ln[k] > 0.35 && tex[k] < tex_thr).collect();
        for reg in regions(&candidate, aw, ah) {
            let mut border = 0usize;
            let mut sky_n = 0usize;
            let mut touches_edge = false;
            for &k in &reg {
                let (x, y) = (k % aw, k / aw);
                if x == 0 || x + 1 == aw || y == 0 {
                    touches_edge = true;
                }
                for nb in [if x > 0 { Some(k - 1) } else { None }, if x + 1 < aw { Some(k + 1) } else { None }, if y > 0 { Some(k - aw) } else { None }, if y + 1 < ah { Some(k + aw) } else { None }].into_iter().flatten() {
                    if !candidate[nb] {
                        border += 1;
                        if sky[nb] {
                            sky_n += 1;
                        }
                    }
                }
            }
            if !touches_edge && border > 0 && sky_n * 10 >= border * 7 {
                for k in reg {
                    cloud[k] = true;
                }
            }
        }
    }

    // Skin and backdrops: smooth, mid-bright areas. Those touching two or more
    // edges of the photo are backdrops / walls (quiet neutral); those touching at
    // most one edge, of face-to-body size and skin brightness, are skin.
    let mut skin = vec![false; n];
    let mut backdrop = vec![false; n];
    {
        let smooth: Vec<bool> = (0..n).map(|k| !sky[k] && !veg[k] && !cloud[k] && tex[k] < tex_thr * 0.8 && ln[k] > 0.3 && ln[k] < 0.92).collect();
        for reg in regions(&smooth, aw, ah) {
            let (mut l, mut r, mut t, mut b) = (false, false, false, false);
            let (mut sum, mut tsum) = (0.0, 0.0);
            let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
            for &k in &reg {
                let (x, y) = (k % aw, k / aw);
                l |= x == 0;
                r |= x + 1 == aw;
                t |= y == 0;
                b |= y + 1 == ah;
                sum += ln[k];
                tsum += tex[k];
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
            let edges = [l, r, t, b].iter().filter(|e| **e).count();
            let mean = sum / reg.len() as f32;
            let mean_tex = tsum / reg.len() as f32;
            // Faces and arms are compact and very smooth inside; bits of stone
            // walls or paving between their joints are ragged and less smooth.
            let fill = reg.len() as f32 / ((x1 - x0 + 1) * (y1 - y0 + 1)) as f32;
            if edges >= 2 && reg.len() > n / 20 {
                for k in reg {
                    backdrop[k] = true;
                }
            } else if edges <= 1 && reg.len() > n / 500 && reg.len() < n / 9 && (0.42..0.82).contains(&mean) && mean_tex < tex_thr * 0.45 && fill > 0.4 {
                for k in reg {
                    skin[k] = true;
                }
            }
        }
    }

    // Developer check (NINJASIGHT_COLORIZE_DEBUG=<file.png>): what was recognised.
    if let Some(p) = std::env::var_os("NINJASIGHT_COLORIZE_DEBUG") {
        let mut dbg = RgbaImage::new(aw as u32, ah as u32);
        for (k, px) in dbg.pixels_mut().enumerate() {
            let g = (ln[k] * 200.0) as u8;
            px.0 = if sky[k] {
                [60, 120, 255, 255]
            } else if cloud[k] {
                [255, 255, 255, 255]
            } else if veg[k] {
                [40, 200, 60, 255]
            } else if skin[k] {
                [255, 150, 90, 255]
            } else if backdrop[k] {
                [150, 90, 200, 255]
            } else if veg_mask[k] {
                [g / 2, g, g / 2, 255]
            } else {
                [g, g, g, 255]
            };
        }
        let _ = dbg.save(p);
        let mut t: Vec<f32> = tex.clone();
        t.sort_by(|a, b| a.total_cmp(b));
        println!(
            "texture p25 {:.3} p50 {:.3} p75 {:.3} p90 {:.3} · grain {:.3} · threshold {:.3} · foliage {:.0}% · sky {:.0}%",
            t[t.len() / 4],
            t[t.len() / 2],
            t[t.len() * 3 / 4],
            t[t.len() * 9 / 10],
            grain,
            tex_thr,
            veg.iter().filter(|v| **v).count() as f32 * 100.0 / n as f32,
            sky.iter().filter(|v| **v).count() as f32 * 100.0 / n as f32
        );
    }

    // Colour of every analysis pixel.
    prog.set(32, "Choosing colours…");
    let mut ca = vec![0f32; aw * ah];
    let mut cb = vec![0f32; aw * ah];
    for k in 0..aw * ah {
        let v = ln[k];
        // Unknown areas: a restrained natural tone (before, a strong warm tone
        // everywhere gave a sepia look instead of colours).
        let (na, nb) = natural_ab(v);
        let (mut a, mut b) = (na * 0.55, nb * 0.55);
        if sky[k] {
            let t = (k / aw) as f32 / sky_bottom as f32;
            a = -4.0 + 2.0 * t;
            b = -27.0 + 13.0 * t;
        } else if cloud[k] {
            a = -1.0;
            b = -5.0;
        } else if veg[k] {
            let s = 1.0 - (v - 0.3).abs() * 1.4;
            a = -14.0 * s.max(0.45);
            b = 21.0 * s.max(0.45);
        } else if skin[k] {
            a = 13.0;
            b = 17.0;
        } else if backdrop[k] {
            a = 0.0;
            b = -3.0;
        }
        ca[k] = a;
        cb[k] = b;
    }

    // Colour hints from pen strokes: spread along the picture (edge-aware).
    if !hints.is_empty() {
        prog.set(42, "Spreading your colour hints…");
        spread_hints(hints, &ln, aw, ah, w as f32 / aw as f32, &mut ca, &mut cb);
    }

    // Smooth, enlarge to the working size and snap to the edges.
    prog.set(55, "Following the edges…");
    let ca = box_mean(&box_mean(&ca, aw, ah, 1), aw, ah, 1);
    let cb = box_mean(&box_mean(&cb, aw, ah, 1), aw, ah, 1);
    let ua = upsample(&ca, aw, ah, ww, wh);
    let ub = upsample(&cb, aw, ah, ww, wh);
    let r = (ww.max(wh) / 160).clamp(3, 12);
    let ga = guided_joint(&lw, &ua, ww, wh, r, 2e-3);
    prog.set(70, "Following the edges…");
    let gb = guided_joint(&lw, &ub, ww, wh, r, 2e-3);
    drop(ua);
    drop(ub);

    // Lay the colours on the full-size brightness.
    prog.set(82, "Painting…");
    let fa = if (ww, wh) == (w, h) { ga } else { upsample(&ga, ww, wh, w, h) };
    let fb = if (ww, wh) == (w, h) { gb } else { upsample(&gb, ww, wh, w, h) };
    let lut_l: Vec<f32> = (0..256).map(|i| 116.0 * lab_f(srgb_to_lin(i as f32 / 255.0)) - 16.0).collect();
    let to = ToSrgb::new();
    let strength = strength.clamp(0.0, 1.5);
    let mut out = img.clone();
    let raw: &mut [u8] = &mut out;
    let per = h.div_ceil(threads()).max(1);
    std::thread::scope(|s| {
        for (ci, chunk) in raw.chunks_mut(per * w * 4).enumerate() {
            let (full, fa, fb, lut_l, to) = (&full, &fa, &fb, &lut_l, &to);
            s.spawn(move || {
                for (j, px) in chunk.chunks_exact_mut(4).enumerate() {
                    let k = ci * per * w + j;
                    let g = (full[k] * 255.0).round().clamp(0.0, 255.0) as usize;
                    let l = lut_l[g];
                    // Less colour in the deepest shadows and the brightest highlights.
                    let keep = ((l / 18.0).min(1.0) * ((100.0 - l) / 12.0).min(1.0)).clamp(0.0, 1.0);
                    let rgb = lab_to_rgb(l, fa[k] * strength * keep, fb[k] * strength * keep, to);
                    px[0] = rgb[0];
                    px[1] = rgb[1];
                    px[2] = rgb[2];
                }
            });
        }
    });
    prog.set(100, "Done");
    out
}

/// Gives every analysis pixel the colour of the nearest hint, measured along
/// the picture (crossing an edge costs a lot), fading with that distance.
fn spread_hints(hints: &[Hint], ln: &[f32], aw: usize, ah: usize, scale: f32, ca: &mut [f32], cb: &mut [f32]) {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    let n = aw * ah;
    let mut dist = vec![f32::INFINITY; n];
    let mut col = vec![(0f32, 0f32); n];
    let mut heap = BinaryHeap::new();
    for hnt in hints {
        let (a, b) = rgb_to_ab([hnt.rgb[0] as f32 / 255.0, hnt.rgb[1] as f32 / 255.0, hnt.rgb[2] as f32 / 255.0]);
        let rad = (hnt.width / scale / 2.0).max(0.8);
        let mut mark = |x: f32, y: f32| {
            let (x0, x1) = ((x - rad).floor().max(0.0) as usize, ((x + rad).ceil() as usize).min(aw - 1));
            let (y0, y1) = ((y - rad).floor().max(0.0) as usize, ((y + rad).ceil() as usize).min(ah - 1));
            for yy in y0..=y1 {
                for xx in x0..=x1 {
                    let (dx, dy) = (xx as f32 - x, yy as f32 - y);
                    if dx * dx + dy * dy <= rad * rad + 0.5 {
                        let k = yy * aw + xx;
                        if dist[k] > 0.0 {
                            dist[k] = 0.0;
                            col[k] = (a, b);
                            heap.push(Reverse((0u32, k)));
                        }
                    }
                }
            }
        };
        let pts: Vec<(f32, f32)> = hnt.points.iter().map(|(x, y)| (x / scale, y / scale)).collect();
        if pts.len() == 1 {
            mark(pts[0].0, pts[0].1);
        }
        for s in pts.windows(2) {
            let (p, q) = (s[0], s[1]);
            let steps = ((q.0 - p.0).hypot(q.1 - p.1) / 0.7).ceil().max(1.0) as usize;
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                mark(p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t);
            }
        }
    }
    if heap.is_empty() {
        return;
    }
    // Dijkstra; costs kept as integers (×100) for the heap.
    while let Some(Reverse((d, k))) = heap.pop() {
        let d = d as f32 / 100.0;
        if d > dist[k] {
            continue;
        }
        let (x, y) = (k % aw, k / aw);
        for nb in [if x > 0 { Some(k - 1) } else { None }, if x + 1 < aw { Some(k + 1) } else { None }, if y > 0 { Some(k - aw) } else { None }, if y + 1 < ah { Some(k + aw) } else { None }].into_iter().flatten() {
            // Crossing an edge is expensive, so a hint stays inside its area.
            let step = 1.0 + 250.0 * (ln[nb] - ln[k]).abs();
            let nd = d + step;
            if nd < dist[nb] {
                dist[nb] = nd;
                col[nb] = col[k];
                heap.push(Reverse(((nd * 100.0) as u32, nb)));
            }
        }
    }
    let reach = 0.18 * aw.max(ah) as f32;
    for k in 0..n {
        if dist[k].is_finite() {
            let c = (-dist[k] / reach).exp();
            ca[k] = c * col[k].0 + (1.0 - c) * ca[k] * 0.6;
            cb[k] = c * col[k].1 + (1.0 - c) * cb[k] * 0.6;
        }
    }
}
