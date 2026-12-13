//! Raster rendering of annotations with tiny-skia. Used for text-like objects
//! on screen (as textures) and for flattening/exporting annotated pictures.

use crate::annot::*;
use crate::fonts;
use crate::imaging::{self, Filter};
use ab_glyph::{Font, point};
use image::RgbaImage;
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform,
};

pub fn color_paint(c: [u8; 4], opacity: f32) -> Paint<'static> {
    let mut p = Paint::default();
    p.anti_alias = true;
    let a = (c[3] as f32 * opacity.clamp(0.0, 1.0)).round().clamp(0.0, 255.0) as u8;
    p.set_color_rgba8(c[0], c[1], c[2], a);
    p
}

pub fn poly_path(pts: &[P], closed: bool) -> Option<tiny_skia::Path> {
    if pts.is_empty() {
        return None;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(pts[0].x, pts[0].y);
    for p in &pts[1..] {
        pb.line_to(p.x, p.y);
    }
    if closed {
        pb.close();
    }
    pb.finish()
}

/// Stroke with the annotation's line pattern (dashes and dots get round ends).
pub fn dashed(width: f32, dash: DashStyle) -> Stroke {
    let mut s = stroke_of(width);
    let pat = dash.pattern();
    if !pat.is_empty() {
        let w = width.max(0.5);
        let v: Vec<f32> = pat.iter().enumerate().map(|(i, x)| if i % 2 == 0 { (x * w).max(0.01) } else { x * w + w }).collect();
        s.dash = tiny_skia::StrokeDash::new(v, 0.0);
    }
    s
}

fn stroke_of(width: f32) -> Stroke {
    Stroke { width: width.max(0.1), line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() }
}

/// Blends a coverage value of `color` into a premultiplied pixmap.
fn blend_px(pm: &mut Pixmap, x: i32, y: i32, color: [u8; 4], cov: f32) {
    if x < 0 || y < 0 || x >= pm.width() as i32 || y >= pm.height() as i32 {
        return;
    }
    let w = pm.width() as usize;
    let i = (y as usize * w + x as usize) * 4;
    let data = pm.data_mut();
    let a = (color[3] as f32 / 255.0) * cov.clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    for c in 0..3 {
        let s = color[c] as f32 * a;
        let d = data[i + c] as f32;
        data[i + c] = (s + d * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
    }
    let d = data[i + 3] as f32;
    data[i + 3] = (a * 255.0 + d * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
}

fn draw_layout(
    pm: &mut Pixmap,
    font: &ab_glyph::FontVec,
    lay: &fonts::Layout,
    x0: f32,
    y0: f32,
    box_w: f32,
    align: TextAlign,
    color: [u8; 4],
    opacity: f32,
) {
    for (i, line) in lay.lines.iter().enumerate() {
        let lx = match align {
            TextAlign::Left => x0,
            TextAlign::Center => x0 + (box_w - line.width) / 2.0,
            TextAlign::Right => x0 + box_w - line.width,
        };
        let baseline = y0 + lay.ascent + i as f32 * lay.line_height;
        for (gid, gx) in &line.glyphs {
            let g = gid.with_scale_and_position(lay.scale, point(lx + gx, baseline));
            if let Some(og) = font.outline_glyph(g) {
                let b = og.px_bounds();
                let (bx, by) = (b.min.x as i32, b.min.y as i32);
                og.draw(|x, y, c| blend_px(pm, bx + x as i32, by + y as i32, color, c * opacity));
            }
        }
    }
}

fn luminance(c: [u8; 4]) -> f32 {
    0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32
}

/// Height needed by a text box's content, in image pixels.
pub fn text_content_height(a: &Annotation) -> Option<f32> {
    let (rect, text) = match &a.shape {
        Shape::Text { rect, text } | Shape::Callout { rect, text, .. } => (rect, text),
        _ => return None,
    };
    let st = &a.style;
    let font = fonts::font(&st.font, st.bold, st.italic)?;
    let lay = fonts::layout(&font, st.font_size, text, (rect.w - 2.0 * st.padding).max(st.font_size));
    Some(lay.height() + 2.0 * st.padding)
}

pub struct Sprite {
    pub pixmap: Pixmap,
    /// Image-space rectangle covered by the pixmap (before rotation).
    pub rect: R,
    pub pivot: P,
    pub rotation: f32,
}

fn margin(a: &Annotation) -> f32 {
    let st = &a.style;
    let mut m = st.border_width.max(st.width) + 2.0;
    if st.number.is_some() {
        m = m.max(st.font_size * 0.8 + 2.0);
    }
    if st.shadow {
        m = m.max(st.font_size * 0.3 + 4.0);
    }
    m
}

/// Rounded rectangle with an optional callout tail inserted in the outline.
fn callout_outline(r: &R, radius: f32, tip: Option<P>) -> Vec<P> {
    let base_half_max = 28.0f32;
    let rad = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    let arc = |c: P, start: f32| -> Vec<P> {
        (0..=8)
            .map(|i| {
                let a = (start + i as f32 * 90.0 / 8.0).to_radians();
                P::new(c.x + rad * a.cos(), c.y + rad * a.sin())
            })
            .collect()
    };
    let tr = arc(P::new(r.x + r.w - rad, r.y + rad), -90.0);
    let br = arc(P::new(r.x + r.w - rad, r.y + r.h - rad), 0.0);
    let bl = arc(P::new(r.x + rad, r.y + r.h - rad), 90.0);
    let tl = arc(P::new(r.x + rad, r.y + rad), 180.0);
    // Tail on which edge? 0 top, 1 right, 2 bottom, 3 left
    let mut tail: Option<(usize, [P; 3])> = None;
    if let Some(tip) = tip {
        if !r.contains(tip) {
            let c = r.center();
            let d = tip.sub(c);
            let tx = if d.x.abs() > 1e-6 { (r.w / 2.0) / d.x.abs() } else { f32::MAX };
            let ty = if d.y.abs() > 1e-6 { (r.h / 2.0) / d.y.abs() } else { f32::MAX };
            if tx < ty {
                let half = (r.h / 4.0).clamp(3.0, base_half_max).min((r.h / 2.0 - rad).max(1.0));
                let y = crate::annot::sclamp(c.y + d.y * tx, r.y + rad + half, r.y + r.h - rad - half);
                if d.x > 0.0 {
                    let x = r.x + r.w;
                    tail = Some((1, [P::new(x, y - half), tip, P::new(x, y + half)]));
                } else {
                    let x = r.x;
                    tail = Some((3, [P::new(x, y + half), tip, P::new(x, y - half)]));
                }
            } else {
                let half = (r.w / 4.0).clamp(3.0, base_half_max).min((r.w / 2.0 - rad).max(1.0));
                let x = crate::annot::sclamp(c.x + d.x * ty, r.x + rad + half, r.x + r.w - rad - half);
                if d.y > 0.0 {
                    let y = r.y + r.h;
                    tail = Some((2, [P::new(x + half, y), tip, P::new(x - half, y)]));
                } else {
                    let y = r.y;
                    tail = Some((0, [P::new(x - half, y), tip, P::new(x + half, y)]));
                }
            }
        }
    }
    let mut pts = Vec::new();
    // top edge goes from TL arc end to TR arc start: emit top tail first
    let push_tail = |pts: &mut Vec<P>, edge: usize| {
        if let Some((e, t)) = tail {
            if e == edge {
                pts.extend_from_slice(&t);
            }
        }
    };
    push_tail(&mut pts, 0);
    pts.extend(tr);
    push_tail(&mut pts, 1);
    pts.extend(br);
    push_tail(&mut pts, 2);
    pts.extend(bl);
    push_tail(&mut pts, 3);
    pts.extend(tl);
    pts
}

/// Renders a Text, Callout or Marker object into a pixmap at `scale` output
/// pixels per image pixel.
pub fn render_textlike(a: &Annotation, scale: f32) -> Option<Sprite> {
    let st = &a.style;
    let m = margin(a);
    let (cover, pivot, rotation) = match &a.shape {
        Shape::Text { rect, .. } => (rect.expand(m), rect.center(), a.rotation),
        Shape::Callout { rect, tail, .. } => {
            let r = rect.union(&R { x: tail.x, y: tail.y, w: 0.0, h: 0.0 }).expand(m);
            (r, rect.center(), 0.0)
        }
        Shape::Marker { center, radius, .. } => (
            R { x: center.x - radius, y: center.y - radius, w: radius * 2.0, h: radius * 2.0 }.expand(m),
            *center,
            0.0,
        ),
        Shape::Symbol { rect, .. } => (rect.expand(rect.w.min(rect.h) * 0.08 + 2.0), rect.center(), a.rotation),
        _ => return None,
    };
    let mut s = scale.max(0.01);
    let max_side = 8192.0;
    if cover.w * s > max_side || cover.h * s > max_side {
        s = (max_side / cover.w).min(max_side / cover.h);
    }
    let pw = ((cover.w * s).ceil() as u32).max(1);
    let ph = ((cover.h * s).ceil() as u32).max(1);
    let mut pm = Pixmap::new(pw, ph)?;
    let tf = |p: P| P::new((p.x - cover.x) * s, (p.y - cover.y) * s);
    let op = st.opacity;

    match &a.shape {
        Shape::Text { rect, text } | Shape::Callout { rect, text, .. } => {
            let tip = if let Shape::Callout { tail, .. } = &a.shape { Some(*tail) } else { None };
            let outline: Vec<P> = callout_outline(rect, st.corner_radius, tip).into_iter().map(tf).collect();
            if st.shadow {
                let off = (st.font_size * 0.15 + 2.0) * s;
                let sh: Vec<P> = outline.iter().map(|p| P::new(p.x + off, p.y + off)).collect();
                if let Some(path) = poly_path(&sh, true) {
                    pm.fill_path(&path, &color_paint([0, 0, 0, 90], op), FillRule::Winding, Transform::identity(), None);
                }
            }
            if let Some(path) = poly_path(&outline, true) {
                if st.text_bg[3] > 0 {
                    pm.fill_path(&path, &color_paint(st.text_bg, op), FillRule::Winding, Transform::identity(), None);
                }
                if st.border && st.border_width > 0.0 {
                    pm.stroke_path(&path, &color_paint(st.border_color, op), &dashed(st.border_width * s, st.dash), Transform::identity(), None);
                }
            }
            if let Some(font) = fonts::font(&st.font, st.bold, st.italic) {
                let inner_w = ((rect.w - 2.0 * st.padding) * s).max(1.0);
                let lay = fonts::layout(&font, st.font_size * s, text, inner_w);
                let o = tf(P::new(rect.x + st.padding, rect.y + st.padding));
                draw_layout(&mut pm, &font, &lay, o.x, o.y, inner_w, st.align, st.text_color, op);
            }
            if let Some(n) = st.number {
                let r = st.font_size * 0.7;
                let (fx, fy) = st.number_pos.frac();
                let c = tf(P::new(rect.x + rect.w * fx, rect.y + rect.h * fy));
                draw_badge(&mut pm, c, r * s, st.border_color, &st.number_style.format(n), &st.font, op, Some(([255, 255, 255, 255], (r * s * 0.12).max(1.0))), st.label_color);
            }
        }
        Shape::Marker { center, radius, number } => {
            let c = tf(*center);
            // Older markers (no fill colour stored) keep their red fill and white ring.
            let legacy = st.fill[3] == 0;
            let fill = if legacy { st.stroke } else { st.fill };
            let border = if legacy {
                Some(([255, 255, 255, 255], (radius * s * 0.12).max(1.0)))
            } else if st.border && st.border_width > 0.0 {
                Some((st.border_color, st.border_width * s))
            } else {
                None
            };
            // Number 0 = a plain point without a label.
            let label = if *number == 0 { String::new() } else { st.number_style.format(*number) };
            draw_badge(&mut pm, c, radius * s, fill, &label, &st.font, op, border, st.label_color);
        }
        Shape::Symbol { rect, kind } => {
            let o = tf(rect.min());
            let border = if st.border { Some(st.border_color) } else { None };
            if st.shadow {
                let d = (rect.w.min(rect.h) * 0.04 * st.shadow_dist.clamp(0.2, 5.0)).max(1.5) * s;
                let k = [0, 0, 0, 80];
                crate::symbols::draw(&mut pm, kind, o.x + d, o.y + d, rect.w * s, rect.h * s, if st.fill[3] > 0 { k } else { [0, 0, 0, 0] }, border.map(|_| k), k, op);
            }
            crate::symbols::draw(&mut pm, kind, o.x, o.y, rect.w * s, rect.h * s, st.fill, border, st.text_color, op);
        }
        _ => {}
    }
    Some(Sprite { pixmap: pm, rect: cover, pivot, rotation })
}

fn draw_badge(pm: &mut Pixmap, c: P, r: f32, fill: [u8; 4], label: &str, family: &str, op: f32, border: Option<([u8; 4], f32)>, label_color: [u8; 4]) {
    if let Some(path) = PathBuilder::from_circle(c.x, c.y, r.max(1.0)) {
        pm.fill_path(&path, &color_paint(fill, op), FillRule::Winding, Transform::identity(), None);
        if let Some((bc, bw)) = border {
            if let Some(ring) = PathBuilder::from_circle(c.x, c.y, (r - bw / 2.0).max(0.5)) {
                pm.stroke_path(&ring, &color_paint(bc, op), &stroke_of(bw.max(0.5)), Transform::identity(), None);
            }
        }
    }
    // The chosen number colour, or automatic contrast with the fill.
    let text_color = if label_color[3] > 0 {
        label_color
    } else if luminance(fill) > 150.0 {
        [20, 20, 20, 255]
    } else {
        [255, 255, 255, 255]
    };
    if label.is_empty() {
        return;
    }
    if let Some(font) = fonts::font(family, true, false) {
        // Fit the label inside the ring, then centre its actual ink (glyph outlines),
        // not the font's line box, so digits sit exactly in the middle.
        let inner = (r - border.map(|(_, w)| w).unwrap_or(0.0)).max(r * 0.5);
        let mut em = r * 1.15;
        let mut ink = label_ink(&font, em, label);
        if let Some((x0, y0, x1, y1)) = ink {
            let k = ((inner * 1.3) / (x1 - x0).max(1e-3)).min((inner * 1.05) / (y1 - y0).max(1e-3)).min(1.0);
            if k < 1.0 {
                em *= k;
                ink = label_ink(&font, em, label);
            }
        }
        let Some((x0, y0, x1, y1)) = ink else { return };
        let dx = c.x - (x0 + x1) / 2.0;
        let dy = c.y - (y0 + y1) / 2.0;
        let lay = fonts::layout(&font, em, label, f32::MAX / 4.0);
        draw_layout(pm, &font, &lay, dx, dy, 0.0, TextAlign::Left, text_color, op);
    }
}

/// Draws a one-line `text` fitted inside the box (x0, y0, x1, y1) and centred on
/// its ink. Fonts are tried in order until one has every character. Returns
/// false when none has them.
pub fn draw_text_fit(pm: &mut Pixmap, families: &[&str], bold: bool, text: &str, bx: (f32, f32, f32, f32), color: [u8; 4], op: f32) -> bool {
    let (x0, y0, x1, y1) = bx;
    let (bw, bh) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
    for fam in families {
        let Some(font) = fonts::font(fam, bold, false) else { continue };
        let has_all = text.chars().filter(|c| !c.is_whitespace() && *c != '\u{FE0F}').all(|c| font.glyph_id(c).0 != 0);
        if !has_all {
            continue;
        }
        let em0 = 100.0;
        let Some((a0, b0, a1, b1)) = label_ink(&font, em0, text) else { continue };
        let k = (bw / (a1 - a0).max(1e-3)).min(bh / (b1 - b0).max(1e-3));
        let em = em0 * k;
        let Some((a0, b0, a1, b1)) = label_ink(&font, em, text) else { continue };
        let dx = (x0 + x1) / 2.0 - (a0 + a1) / 2.0;
        let dy = (y0 + y1) / 2.0 - (b0 + b1) / 2.0;
        let lay = fonts::layout(&font, em, text, f32::MAX / 4.0);
        draw_layout(pm, &font, &lay, dx, dy, 0.0, TextAlign::Left, color, op);
        return true;
    }
    false
}

/// Exact bounds (x0, y0, x1, y1) of the drawn glyphs of a one-line label laid out at (0, 0).
fn label_ink(font: &ab_glyph::FontVec, em: f32, label: &str) -> Option<(f32, f32, f32, f32)> {
    let lay = fonts::layout(font, em, label, f32::MAX / 4.0);
    let line = lay.lines.first()?;
    let mut b: Option<(f32, f32, f32, f32)> = None;
    for (gid, gx) in &line.glyphs {
        let g = gid.with_scale_and_position(lay.scale, point(*gx, lay.ascent));
        if let Some(og) = font.outline_glyph(g) {
            let r = og.px_bounds();
            b = Some(match b {
                None => (r.min.x, r.min.y, r.max.x, r.max.y),
                Some((a, bb, c, d)) => (a.min(r.min.x), bb.min(r.min.y), c.max(r.max.x), d.max(r.max.y)),
            });
        }
    }
    b
}

// ---------------------------------------------------------------------------
// Pixel effects shared by screen preview and export
// ---------------------------------------------------------------------------

pub fn blur_image(img: &RgbaImage, sigma: f32) -> RgbaImage {
    if sigma <= 0.3 {
        return img.clone();
    }
    image::imageops::fast_blur(img, sigma)
}

pub fn pixelate_image(img: &mut RgbaImage, block: u32) {
    let block = block.max(2);
    let (w, h) = img.dimensions();
    let mut by = 0;
    while by < h {
        let mut bx = 0;
        while bx < w {
            let bw = block.min(w - bx);
            let bh = block.min(h - by);
            let mut sum = [0u64; 4];
            for y in by..by + bh {
                for x in bx..bx + bw {
                    let p = img.get_pixel(x, y).0;
                    for c in 0..4 {
                        sum[c] += p[c] as u64;
                    }
                }
            }
            let n = (bw * bh) as u64;
            let avg = image::Rgba([(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8, (sum[3] / n) as u8]);
            for y in by..by + bh {
                for x in bx..bx + bw {
                    img.put_pixel(x, y, avg);
                }
            }
            bx += block;
        }
        by += block;
    }
}

/// Applies blur/pixelate to a region of a premultiplied pixmap.
fn region_effect(pm: &mut Pixmap, r: &R, f: &dyn Fn(&mut RgbaImage)) {
    let x0 = r.x.floor().max(0.0) as u32;
    let y0 = r.y.floor().max(0.0) as u32;
    let x1 = ((r.x + r.w).ceil() as u32).min(pm.width());
    let y1 = ((r.y + r.h).ceil() as u32).min(pm.height());
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let (w, h) = (x1 - x0, y1 - y0);
    let pw = pm.width() as usize;
    let mut sub = RgbaImage::new(w, h);
    {
        let data = pm.data();
        for y in 0..h {
            let src = ((y0 + y) as usize * pw + x0 as usize) * 4;
            let dst = (y * w) as usize * 4;
            sub.as_mut()[dst..dst + w as usize * 4].copy_from_slice(&data[src..src + w as usize * 4]);
        }
    }
    f(&mut sub);
    let data = pm.data_mut();
    for y in 0..h {
        let dst = ((y0 + y) as usize * pw + x0 as usize) * 4;
        let src = (y * w) as usize * 4;
        data[dst..dst + w as usize * 4].copy_from_slice(&sub.as_raw()[src..src + w as usize * 4]);
    }
}

pub fn pixmap_from_rgba(img: &RgbaImage) -> Option<Pixmap> {
    let mut data = img.as_raw().clone();
    for p in data.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a < 255 {
            for c in 0..3 {
                p[c] = ((p[c] as u32 * a + 127) / 255) as u8;
            }
        }
    }
    Pixmap::from_vec(data, tiny_skia::IntSize::from_wh(img.width(), img.height())?)
}

pub fn rgba_from_pixmap(pm: Pixmap) -> RgbaImage {
    let (w, h) = (pm.width(), pm.height());
    let mut data = pm.take();
    for p in data.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a > 0 && a < 255 {
            for c in 0..3 {
                p[c] = ((p[c] as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    RgbaImage::from_raw(w, h, data).unwrap_or_else(|| RgbaImage::new(w, h))
}

/// Draws one annotation (already in output pixel space) onto the pixmap.
pub fn draw_annotation(pm: &mut Pixmap, a: &Annotation) {
    if a.style.shadow && a.casts_vector_shadow() {
        draw_soft_shadow(pm, a);
    }
    let st = &a.style;
    let op = st.opacity;
    let id = Transform::identity();
    if st.outline && matches!(a.shape, Shape::Line { .. } | Shape::Arrow { .. } | Shape::Pen { .. }) {
        let extra = st.width * 0.6 + 2.0;
        let white = color_paint([255, 255, 255, 235], op);
        match &a.shape {
            Shape::Arrow { a: s, b: e, double } => {
                for part in arrow_parts(*s, *e, st, *double) {
                    match part {
                        ArrowPart::Line(pts) => {
                            if let Some(path) = poly_path(&pts, false) {
                                pm.stroke_path(&path, &white, &stroke_of(st.width + extra), id, None);
                            }
                        }
                        ArrowPart::Fill(pts) => {
                            if let Some(path) = poly_path(&pts, true) {
                                pm.fill_path(&path, &white, FillRule::Winding, id, None);
                                pm.stroke_path(&path, &white, &stroke_of(extra), id, None);
                            }
                        }
                        ArrowPart::Dot(p, r) => {
                            if let Some(path) = PathBuilder::from_circle(p.x, p.y, r + extra / 2.0) {
                                pm.fill_path(&path, &white, FillRule::Winding, id, None);
                            }
                        }
                    }
                }
            }
            _ => {
                let mut o = a.clone();
                o.style.outline = false;
                o.style.shadow = false;
                o.style.stroke = [255, 255, 255, 235];
                o.style.dash = DashStyle::Solid;
                o.style.width += extra;
                draw_annotation(pm, &o);
            }
        }
    }
    match &a.shape {
        Shape::Pen { points } | Shape::Highlighter { points } => {
            if points.len() == 1 {
                if let Some(path) = PathBuilder::from_circle(points[0].x, points[0].y, (st.width / 2.0).max(0.5)) {
                    pm.fill_path(&path, &color_paint(st.stroke, op), FillRule::Winding, id, None);
                }
            } else if let Some(path) = poly_path(points, false) {
                let dash = if matches!(a.shape, Shape::Pen { .. }) { st.dash } else { DashStyle::Solid };
                pm.stroke_path(&path, &color_paint(st.stroke, op), &dashed(st.width, dash), id, None);
            }
        }
        Shape::Line { a: s, b: e } => {
            if let Some(path) = poly_path(&[*s, *e], false) {
                pm.stroke_path(&path, &color_paint(st.stroke, op), &dashed(st.width, st.dash), id, None);
            }
        }
        Shape::Arrow { a: s, b: e, double } => {
            let paint = color_paint(st.stroke, op);
            for (i, part) in arrow_parts(*s, *e, st, *double).into_iter().enumerate() {
                match part {
                    ArrowPart::Line(pts) => {
                        if let Some(path) = poly_path(&pts, false) {
                            let dash = if i == 0 { st.dash } else { DashStyle::Solid };
                            pm.stroke_path(&path, &paint, &dashed(st.width, dash), id, None);
                        }
                    }
                    ArrowPart::Fill(pts) => {
                        if let Some(path) = poly_path(&pts, true) {
                            pm.fill_path(&path, &paint, FillRule::Winding, id, None);
                            pm.stroke_path(&path, &paint, &stroke_of((st.width * 0.35).max(0.8)), id, None);
                        }
                    }
                    ArrowPart::Dot(p, r) => {
                        if let Some(path) = PathBuilder::from_circle(p.x, p.y, r) {
                            pm.fill_path(&path, &paint, FillRule::Winding, id, None);
                        }
                    }
                }
            }
        }
        Shape::Rect { rect } | Shape::Ellipse { rect } | Shape::Polygon { rect, .. } => {
            let pts = match &a.shape {
                Shape::Rect { .. } => rect_poly(rect, a.rotation),
                Shape::Polygon { kind, .. } => polygon_points(rect, *kind, a.rotation, st.corner_radius),
                _ => ellipse_poly(rect, a.rotation, 96),
            };
            if let Some(path) = poly_path(&pts, true) {
                if st.fill[3] > 0 {
                    pm.fill_path(&path, &color_paint(st.fill, op), FillRule::Winding, id, None);
                }
                if st.width > 0.0 {
                    pm.stroke_path(&path, &color_paint(st.stroke, op), &dashed(st.width, st.dash), id, None);
                }
            }
        }
        Shape::Highlight { rect, mode } => match mode {
            HighlightMode::Color => {
                if let Some(path) = poly_path(&rect_poly(rect, a.rotation), true) {
                    pm.fill_path(&path, &color_paint(st.fill, op), FillRule::Winding, id, None);
                }
            }
            HighlightMode::Spotlight | HighlightMode::SpotlightRound => {
                // Drawn once for all spotlights together (see `spotlight_union`).
                let _ = rect;
            }
        },
        Shape::Blur { rect, radius } => {
            let sigma = *radius;
            region_effect(pm, rect, &|img| *img = blur_image(img, sigma));
        }
        Shape::Pixelate { rect, block } => {
            let b = block.round().max(2.0) as u32;
            region_effect(pm, rect, &|img| pixelate_image(img, b));
        }
        Shape::Vignette { rect, softness } => {
            paint_vignette(pm, rect, *softness, st.fill, op, 0.0, 0.0, 1.0);
        }
        Shape::Magnifier { rect, source, zoom } => {
            draw_magnifier_export(pm, rect, *source, *zoom, st);
        }
        Shape::Text { .. } | Shape::Callout { .. } | Shape::Marker { .. } | Shape::Symbol { .. } => {
            if let Some(sp) = render_textlike(a, 1.0) {
                let sx = sp.rect.w / sp.pixmap.width() as f32;
                let sy = sp.rect.h / sp.pixmap.height() as f32;
                let t = Transform::from_rotate_at(sp.rotation, sp.pivot.x, sp.pivot.y)
                    .pre_translate(sp.rect.x, sp.rect.y)
                    .pre_scale(sx, sy);
                let paint = PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
                pm.draw_pixmap(0, 0, sp.pixmap.as_ref(), &paint, t, None);
            }
        }
    }
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0).max(1e-5)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Vignette: tints everything around the oval inscribed in `rect` with `color`
/// (its alpha = strength), fading over `softness`. The pixmap shows image pixels
/// starting at (ox, oy) with `k` pixmap pixels per image pixel.
#[allow(clippy::too_many_arguments)]
pub fn paint_vignette(pm: &mut Pixmap, rect: &R, softness: f32, color: [u8; 4], opacity: f32, ox: f32, oy: f32, k: f32) {
    let a_max = color[3] as f32 / 255.0 * opacity.clamp(0.0, 1.0);
    if a_max <= 0.0 {
        return;
    }
    let c = rect.center();
    let (rx, ry) = ((rect.w / 2.0).max(1.0), (rect.h / 2.0).max(1.0));
    let soft = softness.clamp(0.02, 1.0);
    let (inner, outer) = (1.0 - soft * 0.85, 1.0 + soft * 0.6);
    let w = pm.width() as usize;
    let data = pm.data_mut();
    let rows = data.len() / 4 / w.max(1);
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8);
    let chunk_rows = rows.div_ceil(threads).max(1);
    std::thread::scope(|sc| {
        for (ci, part) in data.chunks_mut(chunk_rows * w * 4).enumerate() {
            sc.spawn(move || {
                for (i, px) in part.chunks_exact_mut(4).enumerate() {
                    let row = ci * chunk_rows + i / w;
                    let col = i % w;
                    let ix = ox + (col as f32 + 0.5) / k;
                    let iy = oy + (row as f32 + 0.5) / k;
                    let d = (((ix - c.x) / rx).powi(2) + ((iy - c.y) / ry).powi(2)).sqrt();
                    let a = a_max * smoothstep(inner, outer, d);
                    if a <= 0.0 {
                        continue;
                    }
                    for ch in 0..3 {
                        px[ch] = (color[ch] as f32 * a + px[ch] as f32 * (1.0 - a)).round() as u8;
                    }
                    px[3] = (255.0 * a + px[3] as f32 * (1.0 - a)).round() as u8;
                }
            });
        }
    });
}

/// Bilinear sample of 4-channel pixels (x, y in pixel units, centres at +0.5).
pub fn bilinear(data: &[u8], w: usize, h: usize, x: f32, y: f32) -> [f32; 4] {
    let fx = (x - 0.5).clamp(0.0, (w - 1) as f32);
    let fy = (y - 0.5).clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
    let p = |xx: usize, yy: usize, c: usize| data[(yy * w + xx) * 4 + c] as f32;
    let mut o = [0.0; 4];
    for c in 0..4 {
        o[c] = (p(x0, y0, c) * (1.0 - tx) + p(x1, y0, c) * tx) * (1.0 - ty) + (p(x0, y1, c) * (1.0 - tx) + p(x1, y1, c) * tx) * ty;
    }
    o
}

/// Magnifier in an export: the lens shows the pixels under `source` (as drawn so
/// far, annotations included) enlarged `zoom` times, with a ring, a ring around
/// the magnified spot and a connecting line.
fn draw_magnifier_export(pm: &mut Pixmap, rect: &R, source: P, zoom: f32, st: &Style) {
    let lens_r = rect.w.min(rect.h) / 2.0;
    if lens_r < 1.0 {
        return;
    }
    let c = rect.center();
    let zoom = zoom.max(1.0);
    let src_r = lens_r / zoom;
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    // Snapshot of the source area (it may overlap the lens).
    let sx0 = ((source.x - src_r).floor() as i32 - 1).clamp(0, pw - 1);
    let sy0 = ((source.y - src_r).floor() as i32 - 1).clamp(0, ph - 1);
    let sx1 = ((source.x + src_r).ceil() as i32 + 1).clamp(sx0 + 1, pw);
    let sy1 = ((source.y + src_r).ceil() as i32 + 1).clamp(sy0 + 1, ph);
    let (sw, sh) = ((sx1 - sx0) as usize, (sy1 - sy0) as usize);
    let mut snap = vec![0u8; sw * sh * 4];
    {
        let d = pm.data();
        for y in 0..sh {
            let s = ((sy0 as usize + y) * pw as usize + sx0 as usize) * 4;
            snap[y * sw * 4..(y + 1) * sw * 4].copy_from_slice(&d[s..s + sw * 4]);
        }
    }
    let lx0 = ((c.x - lens_r).floor() as i32).max(0);
    let ly0 = ((c.y - lens_r).floor() as i32).max(0);
    let lx1 = ((c.x + lens_r).ceil() as i32).min(pw);
    let ly1 = ((c.y + lens_r).ceil() as i32).min(ph);
    let op = st.opacity.clamp(0.0, 1.0);
    let data = pm.data_mut();
    for y in ly0..ly1 {
        for x in lx0..lx1 {
            let (dx, dy) = (x as f32 + 0.5 - c.x, y as f32 + 0.5 - c.y);
            let cov = (lens_r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0) * op;
            if cov <= 0.0 {
                continue;
            }
            let sxp = source.x + dx / zoom - sx0 as f32;
            let syp = source.y + dy / zoom - sy0 as f32;
            let s = bilinear(&snap, sw, sh, sxp, syp);
            let i = (y as usize * pw as usize + x as usize) * 4;
            for ch in 0..4 {
                data[i + ch] = (s[ch] * cov + data[i + ch] as f32 * (1.0 - cov)).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    let ring = color_paint(st.stroke, st.opacity);
    let w = st.width.max(1.0);
    if let Some(p) = PathBuilder::from_circle(c.x, c.y, lens_r) {
        pm.stroke_path(&p, &ring, &stroke_of(w), Transform::identity(), None);
    }
    if let Some(p) = PathBuilder::from_circle(source.x, source.y, src_r) {
        pm.stroke_path(&p, &ring, &stroke_of((w * 0.5).max(1.0)), Transform::identity(), None);
    }
    let (a, b) = magnifier_link(c, lens_r, source, src_r);
    if let (Some(a), Some(b)) = (a, b) {
        if let Some(p) = poly_path(&[a, b], false) {
            pm.stroke_path(&p, &ring, &stroke_of((w * 0.5).max(1.0)), Transform::identity(), None);
        }
    }
}

/// The connecting line between the magnified spot and the lens (edge to edge),
/// or nothing when the two circles overlap.
pub fn magnifier_link(lens_c: P, lens_r: f32, src: P, src_r: f32) -> (Option<P>, Option<P>) {
    let d = lens_c.dist(src);
    if d <= lens_r + src_r + 1.0 {
        return (None, None);
    }
    let dir = lens_c.sub(src).norm();
    (Some(src.add(dir.mul(src_r))), Some(lens_c.sub(dir.mul(lens_r))))
}

/// Blurred drop shadow of a vector object, drawn into a small layer around it.
fn draw_soft_shadow(pm: &mut Pixmap, a: &Annotation) {
    let s = a.shadow_copy();
    let d = shadow_offset(&a.style);
    // Same softness as on screen (canvas::draw_soft_shadow).
    let sigma = (d * 0.75).max(1.0);
    let b = s.bounds().expand(sigma * 3.0 + 2.0);
    let x0 = b.x.floor().max(0.0);
    let y0 = b.y.floor().max(0.0);
    let x1 = (b.x + b.w).ceil().min(pm.width() as f32);
    let y1 = (b.y + b.h).ceil().min(pm.height() as f32);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
    let Some(mut layer) = Pixmap::new(w, h) else { return };
    let mut moved = s.clone();
    moved.translate(P::new(-x0, -y0));
    moved.style.stroke = [0, 0, 0, 150];
    if moved.style.fill[3] > 0 {
        moved.style.fill = [0, 0, 0, 150];
    }
    draw_annotation(&mut layer, &moved);
    let img = blur_image(&rgba_from_pixmap(layer), sigma);
    if let Some(l) = pixmap_from_rgba(&img) {
        let paint = PixmapPaint { opacity: a.style.opacity.clamp(0.0, 1.0), ..Default::default() };
        pm.draw_pixmap(x0 as i32, y0 as i32, l.as_ref(), &paint, Transform::identity(), None);
    }
}

/// Renders the picture with all visible annotations into a new image of the
/// requested output size.
pub fn flatten(display: &RgbaImage, anns: &[Annotation], out_w: u32, out_h: u32, filter: Filter, include_annotations: bool) -> RgbaImage {
    let (w, h) = display.dimensions();
    let base = if (out_w, out_h) != (w, h) {
        imaging::resize_rgba(display, out_w, out_h, None, filter)
    } else {
        display.clone()
    };
    if !include_annotations || anns.iter().all(|a| !a.visible) {
        return base;
    }
    let sx = out_w as f32 / w as f32;
    let sy = out_h as f32 / h as f32;
    let Some(mut pm) = pixmap_from_rgba(&base) else { return base };
    let scaled: Vec<Annotation> = anns
        .iter()
        .filter(|a| a.visible)
        .map(|a| {
            let mut a = a.clone();
            if (sx - 1.0).abs() > 1e-6 || (sy - 1.0).abs() > 1e-6 {
                a.scale(sx, sy);
            }
            a
        })
        .collect();
    let spots: Vec<&Annotation> = scaled.iter().filter(|a| is_spotlight(a)).collect();
    let mut shade_done = false;
    for a in &scaled {
        if is_spotlight(a) {
            if !shade_done {
                shade_done = true;
                spotlight_union(&mut pm, &spots, 0.0, 0.0, 1.0);
            }
            continue;
        }
        draw_annotation(&mut pm, a);
    }
    rgba_from_pixmap(pm)
}

pub fn is_spotlight(a: &Annotation) -> bool {
    matches!(&a.shape, Shape::Highlight { mode, .. } if mode.is_spotlight())
}

/// Darkens everything outside the union of all spotlight areas, once: adding
/// more spotlights never makes the rest of the picture darker.
/// Areas are mapped with `(p - origin) * k` into the pixmap.
pub fn spotlight_union(pm: &mut Pixmap, spots: &[&Annotation], ox: f32, oy: f32, k: f32) {
    if spots.is_empty() {
        return;
    }
    let Some(mut mask) = tiny_skia::Mask::new(pm.width(), pm.height()) else { return };
    for a in spots {
        let Shape::Highlight { rect, mode } = &a.shape else { continue };
        let (x, y, w, h) = ((rect.x - ox) * k, (rect.y - oy) * k, (rect.w * k).max(1.0), (rect.h * k).max(1.0));
        let Some(r) = tiny_skia::Rect::from_xywh(x, y, w, h) else { continue };
        let path = if *mode == HighlightMode::SpotlightRound { PathBuilder::from_oval(r) } else { Some(PathBuilder::from_rect(r)) };
        if let Some(path) = path {
            mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
        }
    }
    mask.invert();
    // The strongest shade of the spotlights is used for the whole picture.
    let best = spots.iter().max_by(|a, b| (a.style.fill[3] as f32 * a.style.opacity).total_cmp(&(b.style.fill[3] as f32 * b.style.opacity))).unwrap();
    let paint = color_paint(best.style.fill, best.style.opacity);
    if let Some(full) = tiny_skia::Rect::from_xywh(0.0, 0.0, pm.width() as f32, pm.height() as f32) {
        pm.fill_rect(full, &paint, Transform::identity(), Some(&mask));
    }
}
