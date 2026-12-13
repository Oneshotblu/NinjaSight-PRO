//! Retouch tools of the Edit mode: eyedropper (colour picking), clone stamp
//! and patch (seamless repair of an area from another area of the photo).

use crate::annot::{P, R, Shape};
use crate::app::*;
use crate::canvas::{to_image, to_screen};
use crate::icons;
use eframe::egui::{self, Color32, CornerRadius, PointerButton, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};
use image::RgbaImage;
use std::sync::Arc;

struct CloneStroke {
    work: RgbaImage,
    src: Arc<RgbaImage>,
    last: P,
    /// Changed area (x0, y0, x1, y1) in image pixels.
    bbox: Option<(u32, u32, u32, u32)>,
    version: u64,
}

#[derive(Clone, Copy)]
enum PatchDrag {
    New(P),
    Move(P, P),
}

#[derive(Clone, Copy)]
pub struct PatchSel {
    pub rect: R,
    /// From the damaged area to the area used for the repair.
    pub offset: P,
    drag: Option<PatchDrag>,
}

/// Patch drawn with a brush: several progressive passes build the area to
/// repair; the replacement is asked for only when the selection is finished.
pub struct PatchMask {
    /// Selection strength per pixel (0 = outside), full picture size.
    mask: image::GrayImage,
    /// Painted area (x0, y0, x1, y1), inclusive.
    bbox: Option<(u32, u32, u32, u32)>,
    /// false = painting the area, true = choosing the clean area to copy from.
    pub placing: bool,
    pub offset: P,
    drag: Option<(P, P)>,
    last: Option<P>,
    erasing: bool,
    version: u64,
    /// Blended result for the painted area (x0, y0 of the crop), shown before applying.
    preview: Option<(u32, u32, RgbaImage)>,
}

#[derive(Default)]
pub struct RetouchState {
    pub picked: Option<[u8; 4]>,
    /// Clone source chosen with Alt+click.
    pub clone_src: Option<P>,
    clone_offset: Option<P>,
    stroke: Option<CloneStroke>,
    overlay: Option<(egui::TextureHandle, R)>,
    overlay_dirty: bool,
    pub patch: Option<PatchSel>,
    pub pmask: Option<PatchMask>,
    mask_tex: Option<(egui::TextureHandle, R)>,
    preview_tex: Option<(egui::TextureHandle, R)>,
    mask_dirty: bool,
    /// Erase instead of paint (brush patch).
    pub erase_mode: bool,
}

impl RetouchState {
    /// The brush patch has a replacement ready to apply.
    pub fn preview_ready(&self) -> bool {
        self.pmask.as_ref().map(|m| m.preview.is_some()).unwrap_or(false)
    }

    pub fn clear(&mut self) {
        self.stroke = None;
        self.overlay = None;
        self.patch = None;
        self.pmask = None;
        self.mask_tex = None;
        self.preview_tex = None;
    }
}

fn mask_dab(m: &mut PatchMask, c: P, r: f32, hardness: f32, erase: bool) {
    let (w, h) = (m.mask.width() as i32, m.mask.height() as i32);
    let x0 = ((c.x - r).floor() as i32).max(0);
    let y0 = ((c.y - r).floor() as i32).max(0);
    let x1 = ((c.x + r).ceil() as i32).min(w - 1);
    let y1 = ((c.y + r).ceil() as i32).min(h - 1);
    if x0 > x1 || y0 > y1 {
        return;
    }
    let hard = hardness.clamp(0.0, 0.99);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let d = ((x as f32 + 0.5 - c.x).powi(2) + (y as f32 + 0.5 - c.y).powi(2)).sqrt() / r;
            if d >= 1.0 {
                continue;
            }
            let a = if d <= hard { 1.0 } else { let t = (d - hard) / (1.0 - hard); 1.0 - t * t * (3.0 - 2.0 * t) };
            let v = (a * 255.0).round() as u8;
            let px = m.mask.get_pixel_mut(x as u32, y as u32);
            px.0[0] = if erase { px.0[0].saturating_sub(v) } else { px.0[0].max(v) };
        }
    }
    if !erase {
        m.bbox = Some(match m.bbox {
            Some((a, b, c2, d2)) => (a.min(x0 as u32), b.min(y0 as u32), c2.max(x1 as u32), d2.max(y1 as u32)),
            None => (x0 as u32, y0 as u32, x1 as u32, y1 as u32),
        });
    }
}

fn mask_segment(m: &mut PatchMask, a: P, b: P, r: f32, hardness: f32, erase: bool) {
    let len = a.dist(b);
    let step = (r * 0.25).max(0.75);
    let n = (len / step).ceil().max(1.0) as usize;
    for i in 1..=n {
        let t = i as f32 / n as f32;
        mask_dab(m, P::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t), r, hardness, erase);
    }
}

fn mask_is_empty(m: &PatchMask) -> bool {
    let Some((x0, y0, x1, y1)) = m.bbox else { return true };
    for y in y0..=y1 {
        for x in x0..=x1 {
            if m.mask.get_pixel(x, y).0[0] > 0 {
                return false;
            }
        }
    }
    true
}

/// Seamless patch of a painted (any shape) area: the copied pixels are corrected
/// by a smooth membrane that matches the colours around the selection. Returns
/// the patched crop of the selection's bounding box (x0, y0, picture).
pub fn patch_apply_mask(img: &RgbaImage, mask: &image::GrayImage, bbox: (u32, u32, u32, u32), offset: P) -> (u32, u32, RgbaImage) {
    let (iw, ih) = (img.width() as i32, img.height() as i32);
    let pad = 3;
    let x0 = (bbox.0 as i32 - pad).max(0);
    let y0 = (bbox.1 as i32 - pad).max(0);
    let x1 = (bbox.2 as i32 + pad + 1).min(iw);
    let y1 = (bbox.3 as i32 + pad + 1).min(ih);
    let (w, h) = (x1 - x0, y1 - y0);
    let ox = offset.x.round() as i32;
    let oy = offset.y.round() as i32;
    let px = |x: i32, y: i32| img.get_pixel(x.clamp(0, iw - 1) as u32, y.clamp(0, ih - 1) as u32).0;
    let mk = |x: i32, y: i32| if x < 0 || y < 0 || x >= iw || y >= ih { 0 } else { mask.get_pixel(x as u32, y as u32).0[0] };
    let diff_at = |x: i32, y: i32| -> [f32; 3] {
        let mut d = [0.0f32; 3];
        for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (0, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
            let a = px(x + dx, y + dy);
            let b = px(x + dx + ox, y + dy + oy);
            for c in 0..3 {
                d[c] += (a[c] as f32 - b[c] as f32) / 9.0;
            }
        }
        d
    };
    // Grid of membrane nodes (one every `f` pixels).
    let f = ((w.max(h) as f32 / 160.0).ceil() as i32).max(1);
    let gw = (w + f - 1) / f + 1;
    let gh = (h + f - 1) / f + 1;
    let (gw, gh) = (gw as usize, gh as usize);
    let node = |i: usize, j: usize| ((x0 + i as i32 * f).min(x1 - 1), (y0 + j as i32 * f).min(y1 - 1));
    let mut grid = vec![[0.0f32; 3]; gw * gh];
    let mut fixed = vec![false; gw * gh];
    let mut mean = [0.0f32; 3];
    let mut nfix = 0.0f32;
    for j in 0..gh {
        for i in 0..gw {
            let (nx, ny) = node(i, j);
            // Inside when the selection touches the node's neighbourhood.
            let mut inside = false;
            'n: for yy in (ny - f)..=(ny + f) {
                for xx in (nx - f)..=(nx + f) {
                    if mk(xx, yy) > 0 {
                        inside = true;
                        break 'n;
                    }
                }
            }
            let border = i == 0 || j == 0 || i == gw - 1 || j == gh - 1;
            if !inside || border {
                let d = diff_at(nx, ny);
                grid[j * gw + i] = d;
                fixed[j * gw + i] = true;
                for c in 0..3 {
                    mean[c] += d[c];
                }
                nfix += 1.0;
            }
        }
    }
    for c in 0..3 {
        mean[c] /= nfix.max(1.0);
    }
    for k in 0..grid.len() {
        if !fixed[k] {
            grid[k] = mean;
        }
    }
    for _ in 0..500 {
        for j in 1..gh - 1 {
            for i in 1..gw - 1 {
                let k = j * gw + i;
                if fixed[k] {
                    continue;
                }
                for c in 0..3 {
                    grid[k][c] = 0.25 * (grid[k - 1][c] + grid[k + 1][c] + grid[k - gw][c] + grid[k + gw][c]);
                }
            }
        }
    }
    let at = |x: i32, y: i32| -> [f32; 3] {
        let fx = (x - x0) as f32 / f as f32;
        let fy = (y - y0) as f32 / f as f32;
        let i0 = (fx.floor() as usize).min(gw - 2);
        let j0 = (fy.floor() as usize).min(gh - 2);
        let (tx, ty) = ((fx - i0 as f32).clamp(0.0, 1.0), (fy - j0 as f32).clamp(0.0, 1.0));
        let g = |i: usize, j: usize| grid[j * gw + i];
        let (a, b, c, d) = (g(i0, j0), g(i0 + 1, j0), g(i0, j0 + 1), g(i0 + 1, j0 + 1));
        let mut r = [0.0; 3];
        for k in 0..3 {
            r[k] = (a[k] * (1.0 - tx) + b[k] * tx) * (1.0 - ty) + (c[k] * (1.0 - tx) + d[k] * tx) * ty;
        }
        r
    };
    let mut out = image::imageops::crop_imm(img, x0 as u32, y0 as u32, w as u32, h as u32).to_image();
    for y in y0..y1 {
        for x in x0..x1 {
            let m = mk(x, y);
            if m == 0 {
                continue;
            }
            let a = m as f32 / 255.0;
            let d = at(x, y);
            let s = px(x + ox, y + oy);
            let o = out.get_pixel_mut((x - x0) as u32, (y - y0) as u32);
            for c in 0..3 {
                let v = (s[c] as f32 + d[c]).clamp(0.0, 255.0);
                o.0[c] = (o.0[c] as f32 + (v - o.0[c] as f32) * a).round() as u8;
            }
        }
    }
    (x0 as u32, y0 as u32, out)
}

fn refresh_mask_preview(app: &mut App) {
    let Some(d) = app.doc.as_ref() else { return };
    let display = d.display.clone();
    if let Some(m) = app.retouch.pmask.as_mut() {
        m.preview = match (m.placing, m.bbox) {
            (true, Some(b)) if m.offset.x.abs() + m.offset.y.abs() > 1.0 => Some(patch_apply_mask(&display, &m.mask, b, m.offset)),
            _ => None,
        };
    }
    app.retouch.mask_dirty = true;
}

/// Writes the brush patch into the picture (undoable).
pub fn apply_brush_patch(app: &mut App, ctx: &egui::Context) {
    refresh_mask_preview(app);
    let Some(m) = app.retouch.pmask.take() else { return };
    let Some((x0, y0, crop)) = m.preview else {
        app.retouch.pmask = Some(m);
        app.toast(ctx, "Drag the selection onto a clean area first");
        return;
    };
    if let Some(d) = app.doc.as_mut() {
        if d.image_version == m.version {
            let mut img = (*d.display).clone();
            image::imageops::replace(&mut img, &crop, x0 as i64, y0 as i64);
            d.apply_pixel_edit(img, None, "Patch");
        }
    }
    app.retouch.mask_tex = None;
    app.retouch.preview_tex = None;
    app.toast(ctx, "Patch applied (Ctrl+Z to undo)");
}

fn brush_patch_input(app: &mut App, resp: &egui::Response, ctx: &egui::Context) {
    let Some(d) = app.doc.as_ref() else { return };
    let (w, h) = (d.display.width(), d.display.height());
    let version = d.image_version;
    if app.retouch.pmask.as_ref().map(|m| m.version != version || m.mask.width() != w || m.mask.height() != h).unwrap_or(false) {
        app.retouch.pmask = None;
    }
    // Like the clone stamp: Alt + left button paints the area to repair (as many
    // passes as needed), the left button alone picks the area to copy from
    // (click, or drag to slide it); the result is previewed, then applied.
    let alt = ctx.input(|i| i.modifiers.alt);
    let has_mask = app.retouch.pmask.as_ref().map(|m| !mask_is_empty(m)).unwrap_or(false);
    let painting = app.retouch.pmask.as_ref().map(|m| m.last.is_some()).unwrap_or(false);
    let sliding = app.retouch.pmask.as_ref().map(|m| m.drag.is_some()).unwrap_or(false);
    let pressed = resp.drag_started_by(PointerButton::Primary) || resp.clicked_by(PointerButton::Primary);
    ctx.set_cursor_icon(if alt || painting || !has_mask { egui::CursorIcon::None } else { egui::CursorIcon::Crosshair });
    let start_paint = pressed && alt && !sliding;
    let start_source = pressed && !alt && !painting;
    if start_source && !has_mask {
        app.toast(ctx, "Hold Alt and paint over the area to repair first, then click where to copy from");
    }
    if start_source && has_mask {
        let origin = ctx.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()).unwrap_or_default();
        let p = to_image(app, origin);
        if let Some(m) = app.retouch.pmask.as_mut() {
            if let Some((x0, y0, x1, y1)) = m.bbox {
                let c = P::new((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0);
                m.offset = P::new(p.x - c.x, p.y - c.y);
                m.placing = true;
                m.preview = None;
                m.drag = Some((p, m.offset));
            }
        }
        app.retouch.mask_dirty = true;
        if resp.clicked_by(PointerButton::Primary) {
            if let Some(m) = app.retouch.pmask.as_mut() {
                m.drag = None;
            }
            refresh_mask_preview(app);
        }
    }
    if sliding || (start_source && has_mask) {
        if resp.dragged_by(PointerButton::Primary) {
            if let Some(pos) = resp.interact_pointer_pos() {
                let cur = to_image(app, pos);
                if let Some(m) = app.retouch.pmask.as_mut() {
                    if let Some((s, o0)) = m.drag {
                        m.offset = P::new(o0.x + cur.x - s.x, o0.y + cur.y - s.y);
                        app.retouch.mask_dirty = true;
                    }
                }
            }
        }
        if resp.drag_stopped() {
            if let Some(m) = app.retouch.pmask.as_mut() {
                m.drag = None;
            }
            refresh_mask_preview(app);
        }
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
        apply_brush_patch(app, ctx);
    }
    if start_paint || painting {
        let r = brush_radius(app);
        let hd = app.s.brush_hardness;
        let erase = app.retouch.erase_mode;
        if start_paint {
            let origin = ctx.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()).unwrap_or_default();
            let p = to_image(app, origin);
            let m = app.retouch.pmask.get_or_insert_with(|| PatchMask {
                mask: image::GrayImage::new(w, h),
                bbox: None,
                placing: false,
                offset: P::new(0.0, 0.0),
                drag: None,
                last: None,
                erasing: false,
                version,
                preview: None,
            });
            m.erasing = erase;
            m.preview = None;
            mask_dab(m, p, r, hd, erase);
            m.last = Some(p);
            app.retouch.mask_dirty = true;
        }
        if resp.dragged_by(PointerButton::Primary) {
            if let Some(pos) = resp.interact_pointer_pos() {
                let cur = to_image(app, pos);
                if let Some(m) = app.retouch.pmask.as_mut() {
                    if let Some(last) = m.last {
                        let er = m.erasing;
                        mask_segment(m, last, cur, r, hd, er);
                    }
                    m.last = Some(cur);
                    app.retouch.mask_dirty = true;
                }
            }
        }
        if resp.drag_stopped() || resp.clicked() {
            let had_source = app.retouch.pmask.as_ref().map(|m| m.placing).unwrap_or(false);
            if let Some(m) = app.retouch.pmask.as_mut() {
                m.last = None;
            }
            // The area grew: show the replacement again from the chosen source.
            if had_source {
                refresh_mask_preview(app);
            }
        }
    }
}

fn sample(img: &RgbaImage, p: P, r: i32) -> [u8; 4] {
    let (w, h) = (img.width() as i32, img.height() as i32);
    let (cx, cy) = (p.x.floor() as i32, p.y.floor() as i32);
    let mut acc = [0u32; 4];
    let mut n = 0;
    for y in (cy - r)..=(cy + r) {
        for x in (cx - r)..=(cx + r) {
            if x >= 0 && y >= 0 && x < w && y < h {
                let px = img.get_pixel(x as u32, y as u32).0;
                for c in 0..4 {
                    acc[c] += px[c] as u32;
                }
                n += 1;
            }
        }
    }
    if n == 0 {
        return [0, 0, 0, 255];
    }
    [(acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8, 255]
}

pub fn hex(c: [u8; 4]) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

fn brush_radius(app: &App) -> f32 {
    (app.s.brush_size * 0.5 / app.view.zoom.max(1e-4)).max(1.0)
}

/// Paints one soft round dab of the clone stamp.
fn dab(st: &mut CloneStroke, c: P, off: P, r: f32, hardness: f32) {
    let (w, h) = (st.work.width() as i32, st.work.height() as i32);
    let x0 = ((c.x - r).floor() as i32).max(0);
    let y0 = ((c.y - r).floor() as i32).max(0);
    let x1 = ((c.x + r).ceil() as i32).min(w - 1);
    let y1 = ((c.y + r).ceil() as i32).min(h - 1);
    if x0 > x1 || y0 > y1 {
        return;
    }
    let hard = hardness.clamp(0.0, 0.99);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let d = ((x as f32 + 0.5 - c.x).powi(2) + (y as f32 + 0.5 - c.y).powi(2)).sqrt() / r;
            if d >= 1.0 {
                continue;
            }
            let a = if d <= hard { 1.0 } else { let t = (d - hard) / (1.0 - hard); 1.0 - t * t * (3.0 - 2.0 * t) };
            let (sx, sy) = ((x as f32 + off.x).round() as i32, (y as f32 + off.y).round() as i32);
            if sx < 0 || sy < 0 || sx >= w || sy >= h {
                continue;
            }
            let s = st.src.get_pixel(sx as u32, sy as u32).0;
            let px = st.work.get_pixel_mut(x as u32, y as u32);
            for k in 0..4 {
                px.0[k] = (px.0[k] as f32 + (s[k] as f32 - px.0[k] as f32) * a).round() as u8;
            }
        }
    }
    st.bbox = Some(match st.bbox {
        Some((a, b, c2, d2)) => (a.min(x0 as u32), b.min(y0 as u32), c2.max(x1 as u32), d2.max(y1 as u32)),
        None => (x0 as u32, y0 as u32, x1 as u32, y1 as u32),
    });
}

fn stamp_segment(st: &mut CloneStroke, a: P, b: P, off: P, r: f32, hardness: f32) {
    let len = a.dist(b);
    let step = (r * 0.25).max(0.75);
    let n = (len / step).ceil().max(1.0) as usize;
    for i in 1..=n {
        let t = i as f32 / n as f32;
        dab(st, P::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t), off, r, hardness);
    }
}

/// Seamless patch: copies `src` area (dest + offset) into `dest`, matching the
/// colours at the border by a smooth membrane (a fast Poisson-like blend).
pub fn patch_apply(img: &RgbaImage, dest: R, offset: P) -> RgbaImage {
    let mut out = img.clone();
    let (iw, ih) = (img.width() as i32, img.height() as i32);
    let x0 = (dest.x.round() as i32).clamp(0, iw - 1);
    let y0 = (dest.y.round() as i32).clamp(0, ih - 1);
    let x1 = ((dest.x + dest.w).round() as i32).clamp(x0 + 1, iw);
    let y1 = ((dest.y + dest.h).round() as i32).clamp(y0 + 1, ih);
    let (w, h) = (x1 - x0, y1 - y0);
    if w < 3 || h < 3 {
        return out;
    }
    // Keep the source inside the picture.
    let ox = (offset.x.round() as i32).clamp(-x0, iw - x1);
    let oy = (offset.y.round() as i32).clamp(-y0, ih - y1);
    let px = |x: i32, y: i32| img.get_pixel(x.clamp(0, iw - 1) as u32, y.clamp(0, ih - 1) as u32).0;
    let diff_at = |x: i32, y: i32| -> [f32; 3] {
        // Averaged 3×3 to ignore noise.
        let mut d = [0.0f32; 3];
        for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (0, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
            let a = px(x + dx, y + dy);
            let b = px(x + dx + ox, y + dy + oy);
            for c in 0..3 {
                d[c] += (a[c] as f32 - b[c] as f32) / 9.0;
            }
        }
        d
    };
    let gw = (w.min(56)).max(3) as usize;
    let gh = (h.min(56)).max(3) as usize;
    let gx = |i: usize| x0 + ((i as f32) * (w - 1) as f32 / (gw - 1) as f32).round() as i32;
    let gy = |j: usize| y0 + ((j as f32) * (h - 1) as f32 / (gh - 1) as f32).round() as i32;
    let mut grid = vec![[0.0f32; 3]; gw * gh];
    let mut fixed = vec![false; gw * gh];
    for j in 0..gh {
        for i in 0..gw {
            if i == 0 || j == 0 || i == gw - 1 || j == gh - 1 {
                grid[j * gw + i] = diff_at(gx(i), gy(j));
                fixed[j * gw + i] = true;
            }
        }
    }
    // Start the interior from the mean border difference, then relax (Laplace).
    let mut mean = [0.0f32; 3];
    let mut nb: f32 = 0.0;
    for (k, f) in fixed.iter().enumerate() {
        if *f {
            for c in 0..3 {
                mean[c] += grid[k][c];
            }
            nb += 1.0;
        }
    }
    for c in 0..3 {
        mean[c] /= nb.max(1.0);
    }
    for (k, f) in fixed.iter().enumerate() {
        if !*f {
            grid[k] = mean;
        }
    }
    for _ in 0..600 {
        for j in 1..gh - 1 {
            for i in 1..gw - 1 {
                let k = j * gw + i;
                for c in 0..3 {
                    grid[k][c] = 0.25 * (grid[k - 1][c] + grid[k + 1][c] + grid[k - gw][c] + grid[k + gw][c]);
                }
            }
        }
    }
    let at = |fx: f32, fy: f32| -> [f32; 3] {
        let i0 = (fx.floor() as usize).min(gw - 2);
        let j0 = (fy.floor() as usize).min(gh - 2);
        let (tx, ty) = (fx - i0 as f32, fy - j0 as f32);
        let g = |i: usize, j: usize| grid[j * gw + i];
        let (a, b, c, d) = (g(i0, j0), g(i0 + 1, j0), g(i0, j0 + 1), g(i0 + 1, j0 + 1));
        let mut r = [0.0; 3];
        for k in 0..3 {
            r[k] = (a[k] * (1.0 - tx) + b[k] * tx) * (1.0 - ty) + (c[k] * (1.0 - tx) + d[k] * tx) * ty;
        }
        r
    };
    for y in y0..y1 {
        for x in x0..x1 {
            let fx = (x - x0) as f32 * (gw - 1) as f32 / (w - 1).max(1) as f32;
            let fy = (y - y0) as f32 * (gh - 1) as f32 / (h - 1).max(1) as f32;
            let d = at(fx, fy);
            let s = px(x + ox, y + oy);
            let o = out.get_pixel_mut(x as u32, y as u32);
            for c in 0..3 {
                o.0[c] = (s[c] as f32 + d[c]).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

pub fn tool_input(app: &mut App, resp: &egui::Response, ctx: &egui::Context) {
    let Some(d) = app.doc.as_ref() else { return };
    let display = d.display.clone();
    let version = d.image_version;
    match app.tool {
        Tool::Eyedropper => {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
            if resp.clicked_by(PointerButton::Primary) {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let c = sample(&display, to_image(app, pos), 1);
                    app.retouch.picked = Some(c);
                    app.s.ann_style.stroke = [c[0], c[1], c[2], app.s.ann_style.stroke[3].max(1)];
                    apply_to_selection(app, c, 0);
                    app.toast(ctx, format!("Colour picked: {} (now the line colour)", hex(c)));
                }
            }
        }
        Tool::CloneStamp => {
            ctx.set_cursor_icon(egui::CursorIcon::None);
            let alt = ctx.input(|i| i.modifiers.alt);
            if alt && (resp.clicked_by(PointerButton::Primary) || resp.drag_started_by(PointerButton::Primary)) {
                if let Some(pos) = ctx.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()) {
                    app.retouch.clone_src = Some(to_image(app, pos));
                    app.retouch.clone_offset = None;
                }
                return;
            }
            if resp.drag_started_by(PointerButton::Primary) || (resp.clicked_by(PointerButton::Primary) && !alt) {
                let Some(src) = app.retouch.clone_src else {
                    app.toast(ctx, "Alt+click the area to copy from first");
                    return;
                };
                let origin = ctx.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()).unwrap_or_default();
                let p = to_image(app, origin);
                let off = *app.retouch.clone_offset.get_or_insert(P::new(src.x - p.x, src.y - p.y));
                let mut st = CloneStroke { work: (*display).clone(), src: display.clone(), last: p, bbox: None, version };
                let (r, hd) = (brush_radius(app), app.s.brush_hardness);
                dab(&mut st, p, off, r, hd);
                app.retouch.stroke = Some(st);
                app.retouch.overlay_dirty = true;
            }
            if resp.dragged_by(PointerButton::Primary) && !alt {
                if let (Some(pos), Some(off)) = (resp.interact_pointer_pos(), app.retouch.clone_offset) {
                    let cur = to_image(app, pos);
                    let (r, hd) = (brush_radius(app), app.s.brush_hardness);
                    if let Some(st) = app.retouch.stroke.as_mut() {
                        let last = st.last;
                        stamp_segment(st, last, cur, off, r, hd);
                        st.last = cur;
                        app.retouch.overlay_dirty = true;
                    }
                }
            }
            if resp.drag_stopped() || (resp.clicked_by(PointerButton::Primary) && !alt) {
                commit_stroke(app);
            }
        }
        Tool::Patch if app.s.patch_brush => brush_patch_input(app, resp, ctx),
        Tool::Patch => {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
            if resp.drag_started_by(PointerButton::Primary) {
                let origin = ctx.input(|i| i.pointer.press_origin()).unwrap_or_default();
                let p = to_image(app, origin);
                match app.retouch.patch.as_mut() {
                    Some(sel) if sel.rect.contains(p) => sel.drag = Some(PatchDrag::Move(p, sel.offset)),
                    _ => app.retouch.patch = Some(PatchSel { rect: R { x: p.x, y: p.y, w: 0.0, h: 0.0 }, offset: P::new(0.0, 0.0), drag: Some(PatchDrag::New(p)) }),
                }
            }
            if resp.dragged_by(PointerButton::Primary) {
                let cur = resp.interact_pointer_pos().map(|pos| to_image(app, pos));
                if let (Some(cur), Some(sel)) = (cur, app.retouch.patch.as_mut()) {
                    match sel.drag {
                        Some(PatchDrag::New(s)) => sel.rect = R::from_points(s, cur),
                        Some(PatchDrag::Move(s, o0)) => sel.offset = P::new(o0.x + cur.x - s.x, o0.y + cur.y - s.y),
                        None => {}
                    }
                }
            }
            if resp.drag_stopped() {
                let mut apply = None;
                if let Some(sel) = app.retouch.patch.as_mut() {
                    let was_move = matches!(sel.drag, Some(PatchDrag::Move(..)));
                    sel.drag = None;
                    if sel.rect.w < 3.0 || sel.rect.h < 3.0 {
                        app.retouch.patch = None;
                    } else if was_move && (sel.offset.x.abs() > 1.0 || sel.offset.y.abs() > 1.0) {
                        apply = Some(*sel);
                    }
                }
                if let Some(sel) = apply {
                    let img = patch_apply(&display, sel.rect, sel.offset);
                    if let Some(d) = app.doc.as_mut() {
                        d.apply_pixel_edit(img, None, "Patch");
                    }
                    app.retouch.patch = None;
                    app.toast(ctx, "Patch applied (Ctrl+Z to undo)");
                }
            }
        }
        _ => {}
    }
}

fn commit_stroke(app: &mut App) {
    let Some(st) = app.retouch.stroke.take() else { return };
    app.retouch.overlay = None;
    if st.bbox.is_none() {
        return;
    }
    if let Some(d) = app.doc.as_mut() {
        if d.image_version == st.version {
            d.apply_pixel_edit(st.work, None, "Clone stamp");
        }
    }
}

/// Applies a picked colour to the selected objects. `target`: 0 line, 1 fill, 2 text.
pub fn apply_to_selection(app: &mut App, c: [u8; 4], target: u8) {
    if app.selection.is_empty() {
        return;
    }
    app.begin_edit();
    let sel = app.selection.clone();
    if let Some(d) = app.doc.as_mut() {
        for a in d.annotations.iter_mut().filter(|a| sel.contains(&a.id)) {
            let is_text = matches!(a.shape, Shape::Text { .. } | Shape::Callout { .. });
            let is_marker = matches!(a.shape, Shape::Marker { .. });
            match target {
                0 if is_text => a.style.border_color = [c[0], c[1], c[2], a.style.border_color[3].max(1)],
                0 if is_marker => a.style.fill = [c[0], c[1], c[2], a.style.fill[3].max(1)],
                0 => a.style.stroke = [c[0], c[1], c[2], a.style.stroke[3].max(1)],
                1 if is_text => a.style.text_bg = [c[0], c[1], c[2], a.style.text_bg[3].max(1)],
                1 => a.style.fill = [c[0], c[1], c[2], a.style.fill[3].max(60)],
                _ => a.style.text_color = [c[0], c[1], c[2], 255],
            }
        }
        d.dirty = true;
    }
}

/// The clone-stamp stroke in progress, drawn over the picture.
pub fn draw_image_overlay(app: &mut App, painter: &egui::Painter, ctx: &egui::Context) {
    if app.retouch.overlay_dirty {
        app.retouch.overlay_dirty = false;
        if let Some(st) = &app.retouch.stroke {
            if let Some((x0, y0, x1, y1)) = st.bbox {
                let pad = 2;
                let (x0, y0) = (x0.saturating_sub(pad), y0.saturating_sub(pad));
                let x1 = (x1 + pad).min(st.work.width() - 1);
                let y1 = (y1 + pad).min(st.work.height() - 1);
                let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
                let mut crop = image::imageops::crop_imm(&st.work, x0, y0, w, h).to_image();
                if w > 2048 || h > 2048 {
                    crop = crate::imaging::fit_thumbnail(&crop, 2048);
                }
                let ci = egui::ColorImage::from_rgba_unmultiplied([crop.width() as usize, crop.height() as usize], crop.as_raw());
                let tex = ctx.load_texture("retouch-overlay", ci, egui::TextureOptions::LINEAR);
                app.retouch.overlay = Some((tex, R { x: x0 as f32, y: y0 as f32, w: w as f32, h: h as f32 }));
            }
        }
    }
    if let Some((t, r)) = &app.retouch.overlay {
        let sr = Rect::from_min_max(to_screen(app, r.min()), to_screen(app, r.max()));
        painter.image(t.id(), sr, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    }
    // Brush patch: painted area (red), where it copies from (blue) and the result preview.
    if app.retouch.mask_dirty {
        app.retouch.mask_dirty = false;
        app.retouch.mask_tex = None;
        app.retouch.preview_tex = None;
        if let Some(m) = &app.retouch.pmask {
            if let Some((x0, y0, x1, y1)) = m.bbox {
                let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
                let step = ((w.max(h) as f32 / 1600.0).ceil() as u32).max(1);
                let (tw, th) = (w.div_ceil(step), h.div_ceil(step));
                let mut px = Vec::with_capacity((tw * th) as usize);
                for ty in 0..th {
                    for tx in 0..tw {
                        let v = m.mask.get_pixel((x0 + tx * step).min(x1), (y0 + ty * step).min(y1)).0[0];
                        px.push(Color32::from_white_alpha((v as u32 * 140 / 255) as u8));
                    }
                }
                let ci = egui::ColorImage { size: [tw as usize, th as usize], source_size: vec2(tw as f32, th as f32), pixels: px };
                let tex = ctx.load_texture("patch-mask", ci, egui::TextureOptions::LINEAR);
                app.retouch.mask_tex = Some((tex, R { x: x0 as f32, y: y0 as f32, w: w as f32, h: h as f32 }));
            }
            if let Some((px0, py0, crop)) = &m.preview {
                let ci = egui::ColorImage::from_rgba_unmultiplied([crop.width() as usize, crop.height() as usize], crop.as_raw());
                let tex = ctx.load_texture("patch-preview", ci, egui::TextureOptions::LINEAR);
                app.retouch.preview_tex = Some((tex, R { x: *px0 as f32, y: *py0 as f32, w: crop.width() as f32, h: crop.height() as f32 }));
            }
        }
    }
    if app.tool == Tool::Patch {
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        if let Some((t, r)) = &app.retouch.preview_tex {
            let sr = Rect::from_min_max(to_screen(app, r.min()), to_screen(app, r.max()));
            painter.image(t.id(), sr, uv, Color32::WHITE);
        }
        if let (Some((t, r)), Some(m)) = (&app.retouch.mask_tex, &app.retouch.pmask) {
            let sr = Rect::from_min_max(to_screen(app, r.min()), to_screen(app, r.max()));
            if m.preview.is_none() {
                painter.image(t.id(), sr, uv, Color32::from_rgb(255, 70, 60));
            }
            if m.placing {
                let src = sr.translate(vec2(m.offset.x, m.offset.y) * app.view.zoom);
                painter.image(t.id(), src, uv, Color32::from_rgb(60, 150, 255));
                painter.rect_stroke(src, CornerRadius::ZERO, Stroke::new(1.0, icons::ACCENT), StrokeKind::Middle);
                if m.offset.x.abs() + m.offset.y.abs() > 1.0 {
                    painter.arrow(src.center(), sr.center() - src.center(), Stroke::new(1.5, icons::ACCENT));
                }
            }
        }
    }
}

/// Cursors and selections of the retouch tools.
pub fn draw_overlay(app: &App, painter: &egui::Painter, ctx: &egui::Context) {
    let hover = ctx.input(|i| i.pointer.hover_pos()).filter(|p| app.view.canvas.contains(*p));
    match app.tool {
        Tool::Eyedropper => {
            if let (Some(h), Some(d)) = (hover, app.doc.as_ref()) {
                let c = sample(&d.display, to_image(app, h), 1);
                let center = h + vec2(34.0, -34.0);
                painter.circle(center, 18.0, Color32::from_rgb(c[0], c[1], c[2]), Stroke::new(3.0, Color32::WHITE));
                painter.circle_stroke(center, 19.5, Stroke::new(1.0, Color32::from_black_alpha(160)));
                let g = painter.layout_no_wrap(hex(c), icons::semibold(12.0), Color32::WHITE);
                let br = Rect::from_min_size(center + vec2(24.0, -9.0), g.size() + vec2(10.0, 4.0));
                painter.rect_filled(br, CornerRadius::same(4), Color32::from_black_alpha(180));
                painter.galley(br.min + vec2(5.0, 2.0), g, Color32::WHITE);
            }
        }
        Tool::CloneStamp => {
            let r = app.s.brush_size * 0.5;
            if let Some(h) = hover {
                painter.circle_stroke(h, r, Stroke::new(1.5, Color32::WHITE));
                painter.circle_stroke(h, r + 1.5, Stroke::new(1.0, Color32::from_black_alpha(160)));
                if let Some(off) = app.retouch.clone_offset {
                    // Where the brush copies from right now.
                    let p = to_image(app, h);
                    let s = to_screen(app, P::new(p.x + off.x, p.y + off.y));
                    painter.circle_stroke(s, r, Stroke::new(1.0, icons::ACCENT));
                    painter.line_segment([s - vec2(6.0, 0.0), s + vec2(6.0, 0.0)], Stroke::new(1.0, icons::ACCENT));
                    painter.line_segment([s - vec2(0.0, 6.0), s + vec2(0.0, 6.0)], Stroke::new(1.0, icons::ACCENT));
                }
            }
            if let (Some(src), None) = (app.retouch.clone_src, app.retouch.clone_offset) {
                let s = to_screen(app, src);
                painter.circle_stroke(s, r, Stroke::new(1.5, icons::ACCENT));
                painter.text(s + vec2(0.0, -r - 4.0), egui::Align2::CENTER_BOTTOM, "source", egui::FontId::proportional(11.0), Color32::WHITE);
            }
        }
        Tool::Patch if app.s.patch_brush => {
            let alt = ctx.input(|i| i.modifiers.alt);
            let has_mask = app.retouch.pmask.as_ref().map(|m| !mask_is_empty(m)).unwrap_or(false);
            let painting = app.retouch.pmask.as_ref().map(|m| m.last.is_some()).unwrap_or(false);
            if let (Some(h), true) = (hover, alt || painting || !has_mask) {
                let r = app.s.brush_size * 0.5;
                let col = if app.retouch.erase_mode { Color32::from_rgb(120, 200, 255) } else { Color32::WHITE };
                painter.circle_stroke(h, r, Stroke::new(1.5, col));
                painter.circle_stroke(h, r + 1.5, Stroke::new(1.0, Color32::from_black_alpha(160)));
            }
        }
        Tool::Patch => {
            if let Some(sel) = &app.retouch.patch {
                let sr = Rect::from_min_max(to_screen(app, sel.rect.min()), to_screen(app, sel.rect.max()));
                crate::canvas::dashed_closed(painter, &[sr.left_top(), sr.right_top(), sr.right_bottom(), sr.left_bottom()], Color32::WHITE);
                if sel.offset.x != 0.0 || sel.offset.y != 0.0 {
                    let src = sr.translate(vec2(sel.offset.x, sel.offset.y) * app.view.zoom);
                    painter.rect_stroke(src, CornerRadius::ZERO, Stroke::new(1.5, icons::ACCENT), StrokeKind::Middle);
                    painter.arrow(src.center(), sr.center() - src.center(), Stroke::new(1.5, icons::ACCENT));
                }
            }
        }
        _ => {}
    }
}

/// Property-bar content while a retouch tool is active.
pub fn tool_bar(app: &mut App, ui: &mut egui::Ui, ctx: &egui::Context) {
    match app.tool {
        Tool::Eyedropper => {
            ui.label(egui::RichText::new("Click the photo to pick a colour").size(12.0).weak());
            if let Some(c) = app.retouch.picked {
                let (r, _) = ui.allocate_exact_size(vec2(26.0, 20.0), egui::Sense::hover());
                ui.painter().rect(r, CornerRadius::same(4), Color32::from_rgb(c[0], c[1], c[2]), Stroke::new(1.0, Color32::from_gray(140)), StrokeKind::Inside);
                ui.label(egui::RichText::new(hex(c)).monospace());
                if ui.button("Copy").on_hover_text("Copy the colour code").clicked() {
                    ctx.copy_text(hex(c));
                }
                ui.separator();
                if ui.button("Line colour").clicked() {
                    app.s.ann_style.stroke = [c[0], c[1], c[2], 255];
                    apply_to_selection(app, c, 0);
                }
                if ui.button("Fill colour").clicked() {
                    app.s.ann_style.fill = [c[0], c[1], c[2], app.s.ann_style.fill[3].max(60)];
                    app.s.marker_fill = [c[0], c[1], c[2], 255];
                    apply_to_selection(app, c, 1);
                }
                if ui.button("Text colour").clicked() {
                    app.s.ann_style.text_color = [c[0], c[1], c[2], 255];
                    apply_to_selection(app, c, 2);
                }
            }
        }
        Tool::CloneStamp => {
            ui.label(egui::RichText::new(if app.retouch.clone_src.is_none() { "Alt+click the area to copy from, then paint over what to hide" } else { "Paint to copy · Alt+click for a new source" }).size(12.0).weak());
            ui.label("Size");
            ui.add(egui::Slider::new(&mut app.s.brush_size, 4.0..=300.0).show_value(true).max_decimals(0));
            ui.label("Hardness");
            ui.add(egui::Slider::new(&mut app.s.brush_hardness, 0.0..=0.95).show_value(false));
        }
        Tool::Patch => {
            let mut brush = app.s.patch_brush;
            ui.selectable_value(&mut brush, false, "Rectangle").on_hover_text("Drag a rectangle around the damage, then drag it onto a clean area");
            ui.selectable_value(&mut brush, true, "Brush").on_hover_text("Paint over the damage in as many passes as you like; replace only when the selection is complete");
            if brush != app.s.patch_brush {
                app.s.patch_brush = brush;
                app.retouch.clear();
            }
            ui.separator();
            if !app.s.patch_brush {
                ui.label(egui::RichText::new(if app.retouch.patch.is_none() { "Drag around the area to repair" } else { "Now drag the selection onto a clean area: it is blended in when you release" }).size(12.0).weak());
                if app.retouch.patch.is_some() && ui.button("Clear selection").clicked() {
                    app.retouch.patch = None;
                }
                return;
            }
            let (has_mask, placing, has_preview) = match &app.retouch.pmask {
                Some(m) => (!mask_is_empty(m), m.placing, m.preview.is_some()),
                None => (false, false, false),
            };
            let hint = if !has_mask {
                "Alt + left button: paint over the area to repair (several passes)"
            } else if !placing {
                "Alt + paint to extend the area · left click on a clean spot to copy from it"
            } else if has_preview {
                "Check the result: click or drag elsewhere to try another source, Enter applies"
            } else {
                "Left click or drag to choose where to copy from"
            };
            ui.label(egui::RichText::new(hint).size(12.0).weak());
            ui.label("Size");
            ui.add(egui::Slider::new(&mut app.s.brush_size, 4.0..=300.0).show_value(true).max_decimals(0));
            ui.label("Softness");
            let mut soft = 0.95 - app.s.brush_hardness;
            if ui.add(egui::Slider::new(&mut soft, 0.0..=0.95).show_value(false)).changed() {
                app.s.brush_hardness = 0.95 - soft;
            }
            ui.toggle_value(&mut app.retouch.erase_mode, "Erase").on_hover_text("While on, Alt + painting removes parts of the area instead of adding");
            if ui.add_enabled(has_preview, egui::Button::new(egui::RichText::new("Apply replacement").strong()).fill(icons::ACCENT)).on_hover_text("Enter").clicked() {
                apply_brush_patch(app, ctx);
            }
            if app.retouch.pmask.is_some() && ui.button("Clear").clicked() {
                app.retouch.clear();
            }
        }
        _ => {}
    }
}
