//! The picture canvas: image tiles, annotations, selection handles, zoom/pan
//! and every mouse interaction of the viewer and the annotation editor.

use crate::annot::*;
use crate::app::*;
use crate::icons;
use crate::render;
use eframe::egui::{self, Color32, CornerRadius, Mesh, PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use std::hash::{Hash, Hasher};

pub fn image_rect(app: &App) -> Rect {
    let size = app.img_size() * app.view.zoom;
    Rect::from_center_size(app.view.canvas.center() + app.view.pan, size)
}

pub fn to_screen(app: &App, p: P) -> Pos2 {
    let r = image_rect(app);
    pos2(r.min.x + p.x * app.view.zoom, r.min.y + p.y * app.view.zoom)
}

pub fn to_image(app: &App, s: Pos2) -> P {
    let r = image_rect(app);
    P::new((s.x - r.min.x) / app.view.zoom, (s.y - r.min.y) / app.view.zoom)
}

fn col(c: [u8; 4], op: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], (c[3] as f32 * op.clamp(0.0, 1.0)) as u8)
}

impl App {
    /// Image pixels per screen point when the picture fits the window.
    ///
    /// Measured against the monitor (not the free canvas area), so showing or
    /// hiding toolbars, panels or the whole interface never changes the
    /// thickness and size values shown in Edit, nor the size of new objects.
    pub fn unit(&self) -> f32 {
        let a = self.view.unit_area;
        let s = self.img_size();
        if a.x < 50.0 || a.y < 50.0 || s.x <= 0.0 || s.y <= 0.0 {
            return 1.0 / self.fit_zoom().max(1e-4);
        }
        // About the room a picture gets in the usual viewer (most of the screen).
        let z = (a.x * 0.92 / s.x).min(a.y * 0.84 / s.y).max(1e-4);
        1.0 / z
    }

    pub fn creation_style(&self, tool: Tool) -> Style {
        let k = self.unit();
        let mut st = self.s.ann_style.clone();
        st.width *= k;
        st.font_size *= k;
        st.padding *= k;
        st.border_width *= k;
        st.corner_radius *= k;
        st.number_style = self.s.numbering;
        match tool {
            Tool::Highlighter => {
                st.stroke = self.s.highlighter_color;
                st.width = (st.width * 4.0).max(14.0 * k);
                st.opacity = 0.45;
            }
            Tool::Highlight => st.fill = self.s.highlight_fill,
            Tool::Spotlight => st.fill = [0, 0, 0, 150],
            Tool::Marker | Tool::Point => {
                st.fill = self.s.marker_fill;
                st.border_color = self.s.marker_border;
                st.border = self.s.marker_border_on;
                st.border_width = self.s.marker_border_width * k;
                st.dash = DashStyle::Solid;
            }
            Tool::Vignette => {
                st.fill = self.s.vignette_color;
                st.opacity = 1.0;
            }
            Tool::Magnifier => {
                st.stroke = self.s.ann_style.stroke;
                st.width = (3.0 * k).max(1.0);
                st.opacity = 1.0;
                st.dash = DashStyle::Solid;
            }
            Tool::Shape if !self.s.shape_symbol.is_empty() => {
                if let Some(def) = crate::symbols::find(&self.s.shape_symbol) {
                    st.fill = def.fill;
                    st.border = def.border.is_some();
                    st.border_color = def.border.unwrap_or([20, 20, 20, 255]);
                    st.text_color = def.ink;
                    st.opacity = 1.0;
                    st.shadow = false;
                }
            }
            _ => {}
        }
        st
    }
}

pub fn canvas(app: &mut App, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let rect = app.view.canvas;
    let resp = ui.interact(rect, ui.scope_id().with("canvas"), Sense::click_and_drag());
    let painter = ui.painter_at(rect);

    // 180° / 360° spherical view instead of the flat picture.
    crate::sphere::keep_valid(app);
    if crate::sphere::active(app) {
        crate::sphere::draw(app, &painter, rect);
        crate::sphere::input(app, &resp, &ctx);
        resp.context_menu(|ui| crate::chrome::context_menu(app, ui));
        return;
    }

    if app.doc.is_none() {
        empty_state(app, ui, &painter);
        basic_input(app, &resp, &ctx, false);
        resp.context_menu(|ui| crate::chrome::context_menu(app, ui));
        return;
    }

    let img = image_rect(app);
    let loading_other = app.loading.is_some() && app.loading.as_ref() != app.doc.as_ref().and_then(|d| d.file_path());
    // Subtle shadow behind the picture.
    painter.add(egui::epaint::Shadow { offset: [0, 6], blur: 28, spread: 0, color: Color32::from_black_alpha(110) }.as_shape(img, CornerRadius::ZERO));
    let mut drew_thumb = false;
    if loading_other {
        if let Some(path) = app.loading.clone() {
            if let Some((tex, size)) = app.thumbs.get(&path) {
                let s = vec2(size[0] as f32, size[1] as f32);
                let fa = app.view.fit_area;
                let k = (fa.width() / s.x).min(fa.height() / s.y);
                let r = Rect::from_center_size(fa.center(), s * k);
                painter.image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                drew_thumb = true;
            }
        }
    }
    crate::edit::sync(app);
    let preview = if drew_thumb { None } else { crate::edit::preview_texture(app, &ctx) };
    if let Some(tid) = preview {
        // Live preview of colour adjustments, then the annotations on top.
        painter.image(tid, img, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        crate::retouch::draw_image_overlay(app, &painter, &ctx);
        draw_annotations(app, &painter, &ctx, img);
    } else if !drew_thumb {
        if let Some(tex) = &app.tex {
            let z = app.view.zoom;
            let tint = if loading_other { Color32::from_gray(140) } else { Color32::WHITE };
            for (r, t) in &tex.tiles {
                let sr = Rect::from_min_size(img.min + r.min.to_vec2() * z, r.size() * z);
                if sr.intersects(rect) {
                    painter.image(t.id(), sr, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), tint);
                }
            }
        }
        crate::retouch::draw_image_overlay(app, &painter, &ctx);
        draw_annotations(app, &painter, &ctx, img);
    }
    if loading_other {
        spinner(&painter, app.view.fit_area.center(), &ctx);
    }
    if app.mode == Mode::Resize {
        crate::dialogs::resize_overlay(app, &painter, img);
    }
    if app.mode == Mode::Annotate {
        crate::edit::draw_overlay(app, &painter, img);
        crate::retouch::draw_overlay(app, &painter, &ctx);
    }

    // Input
    let over_ui = ctx.is_pointer_over_egui() && !resp.hovered();
    if !over_ui && resp.hovered() {
        wheel_zoom(app, &ctx);
    }
    if app.mode == Mode::Annotate {
        annotate_input(app, &resp, &ctx);
        if let Some(id) = app.editing_text {
            crate::annot_ui::text_editor(app, &ctx, id);
        }
        // Placing a crop or perspective point: "zoom to pixel level" window.
        crate::edit::loupe(app, &ctx);
        // Old photos: Repair / Colorize running (animated loading icon).
        crate::edit::restore_overlay(app, &ctx);
    } else {
        basic_input(app, &resp, &ctx, true);
    }
    if app.mode != Mode::Annotate || app.drag.is_none() {
        resp.context_menu(|ui| crate::chrome::context_menu(app, ui));
    }
}

fn spinner(p: &egui::Painter, c: Pos2, ctx: &egui::Context) {
    let t = ctx.input(|i| i.time) as f32;
    let r = 18.0;
    p.circle_filled(c, r + 10.0, Color32::from_black_alpha(120));
    let pts: Vec<Pos2> = (0..=20)
        .map(|i| {
            let a = t * 5.0 + i as f32 / 20.0 * 4.2;
            c + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(3.0, icons::ACCENT)));
    ctx.request_repaint();
}

fn wheel_zoom(app: &mut App, ctx: &egui::Context) {
    let (scroll, zd, pos) = ctx.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta(), i.pointer.hover_pos()));
    if (zd - 1.0).abs() > 1e-4 {
        app.zoom_by(zd, pos);
    } else if scroll.abs() > 0.0 {
        let f = (scroll * 0.0024 * app.s.wheel_sensitivity.clamp(0.1, 5.0)).exp();
        app.zoom_by(f, pos);
    }
}

/// Viewer interactions: pan, window move, double-click fullscreen.
fn basic_input(app: &mut App, resp: &egui::Response, ctx: &egui::Context, has_image: bool) {
    if resp.double_clicked_by(PointerButton::Primary) {
        app.toggle_fullscreen(ctx);
        return;
    }
    let img = image_rect(app);
    let fits = img.width() <= app.view.canvas.width() + 1.0 && img.height() <= app.view.canvas.height() + 1.0;
    if resp.drag_started_by(PointerButton::Primary) {
        if (!has_image || fits) && !app.fullscreen && !app.maximized {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        } else if has_image {
            app.drag = Some(Drag::Pan { last: resp.interact_pointer_pos().unwrap_or_default() });
        }
    }
    if resp.drag_started_by(PointerButton::Middle) && has_image {
        app.drag = Some(Drag::Pan { last: resp.interact_pointer_pos().unwrap_or_default() });
    }
    if let Some(Drag::Pan { .. }) = app.drag {
        if resp.dragged() {
            let d = resp.drag_delta();
            app.view.pan += d;
            app.view.fit = false;
            app.view.anchor = None;
            clamp_pan(app);
        }
        if resp.drag_stopped() {
            app.drag = None;
        }
    }
    if resp.clicked_by(PointerButton::Primary) && app.s.close_on_backdrop_click && has_image {
        if let Some(p) = resp.interact_pointer_pos() {
            if !img.contains(p) {
                app.guarded(ctx, Pending::Quit);
            }
        }
    }
}

fn clamp_pan(app: &mut App) {
    let size = app.img_size() * app.view.zoom;
    let c = app.view.canvas;
    let margin = 60.0;
    let max_x = (c.width() / 2.0 + size.x / 2.0 - margin).max(0.0);
    let max_y = (c.height() / 2.0 + size.y / 2.0 - margin).max(0.0);
    app.view.pan.x = app.view.pan.x.clamp(-max_x, max_x);
    app.view.pan.y = app.view.pan.y.clamp(-max_y, max_y);
}

// ---------------------------------------------------------------------------
// Drawing annotations
// ---------------------------------------------------------------------------

fn hash_annotation(a: &Annotation, extra: u64) -> u64 {
    let mut n = a.clone();
    let f = n.frame();
    n.translate(P::new(-f.x, -f.y));
    n.name.clear();
    n.id = 0;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(&n).unwrap_or_default().hash(&mut h);
    extra.hash(&mut h);
    h.finish()
}

fn draw_sprite(app: &mut App, painter: &egui::Painter, ctx: &egui::Context, a: &Annotation, hide_text: bool) {
    let ppp = ctx.pixels_per_point();
    let raw = (app.view.zoom * ppp).max(0.01);
    // Quarter-octave buckets avoid re-rendering on every zoom step.
    let bucket = (raw.log2() * 4.0).ceil() / 4.0;
    let scale = 2f32.powf(bucket).min(raw * 1.5);
    let mut src = a.clone();
    if hide_text {
        if let Some(t) = src.text_mut() {
            t.clear();
        }
    }
    let key = hash_annotation(&src, ((bucket * 100.0) as i64 as u64) ^ ((hide_text as u64) << 40));
    let fresh = app.sprites.get(&a.id).map(|s| s.key == key).unwrap_or(false);
    if !fresh {
        if let Some(sp) = render::render_textlike(&src, scale) {
            let size = [sp.pixmap.width() as usize, sp.pixmap.height() as usize];
            let ci = egui::ColorImage::from_rgba_premultiplied(size, sp.pixmap.data());
            let tex = ctx.load_texture(format!("sprite-{}", a.id), ci, egui::TextureOptions::LINEAR);
            app.sprites.insert(a.id, SpriteTex { key, tex, rect: sp.rect, origin: a.frame().min(), rotation: sp.rotation });
        } else {
            return;
        }
    }
    // The cached pixels stay valid while the object only moves: shift the quad.
    let sp = app.sprites.get(&a.id).unwrap();
    let f = a.frame();
    let d = f.min().sub(sp.origin);
    let rect = R { x: sp.rect.x + d.x, y: sp.rect.y + d.y, w: sp.rect.w, h: sp.rect.h };
    let pivot = match &a.shape {
        Shape::Marker { center, .. } => *center,
        _ => f.center(),
    };
    let corners = rect.corners().map(|c| to_screen(app, c.rotate_around(pivot, sp.rotation)));
    let mut mesh = Mesh::with_texture(sp.tex.id());
    let uvs = [pos2(0.0, 0.0), pos2(1.0, 0.0), pos2(1.0, 1.0), pos2(0.0, 1.0)];
    for (c, uv) in corners.iter().zip(uvs) {
        mesh.vertices.push(egui::epaint::Vertex { pos: *c, uv, color: Color32::WHITE });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}

fn draw_effect(app: &mut App, painter: &egui::Painter, ctx: &egui::Context, a: &Annotation) {
    let Some(doc) = app.doc.as_ref() else { return };
    let (iw, ih) = (doc.display.width() as f32, doc.display.height() as f32);
    let r = a.frame();
    let x0 = r.x.max(0.0).floor();
    let y0 = r.y.max(0.0).floor();
    let x1 = (r.x + r.w).min(iw).ceil();
    let y1 = (r.y + r.h).min(ih).ceil();
    if x1 - x0 < 1.0 || y1 - y0 < 1.0 {
        return;
    }
    let (is_blur, param) = match &a.shape {
        Shape::Blur { radius, .. } => (true, *radius),
        Shape::Pixelate { block, .. } => (false, *block),
        _ => return,
    };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (x0 as i64, y0 as i64, x1 as i64, y1 as i64, (param * 10.0) as i64, is_blur, doc.image_version).hash(&mut h);
    let key = h.finish();
    let fresh = app.effects.get(&a.id).map(|e| e.key == key).unwrap_or(false);
    if !fresh {
        let sub = image::imageops::crop_imm(&*doc.display, x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32).to_image();
        let max_side = if is_blur { 900.0 } else { 2400.0 };
        let f = (max_side / sub.width().max(sub.height()) as f32).min(1.0);
        let mut work = if f < 1.0 {
            crate::imaging::resize_rgba(&sub, ((sub.width() as f32 * f) as u32).max(1), ((sub.height() as f32 * f) as u32).max(1), None, crate::imaging::Filter::Bilinear)
        } else {
            sub
        };
        if is_blur {
            work = render::blur_image(&work, param * f);
        } else {
            render::pixelate_image(&mut work, (param * f).round().max(1.0) as u32);
        }
        let ci = egui::ColorImage::from_rgba_unmultiplied([work.width() as usize, work.height() as usize], work.as_raw());
        let opts = if is_blur { egui::TextureOptions::LINEAR } else { egui::TextureOptions::NEAREST };
        let tex = ctx.load_texture(format!("fx-{}", a.id), ci, opts);
        app.effects.insert(a.id, EffectTex { key, tex, rect: R { x: x0, y: y0, w: x1 - x0, h: y1 - y0 } });
    }
    let e = app.effects.get(&a.id).unwrap();
    let sr = Rect::from_min_max(to_screen(app, P::new(e.rect.x, e.rect.y)), to_screen(app, P::new(e.rect.x + e.rect.w, e.rect.y + e.rect.h)));
    painter.image(e.tex.id(), sr, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
}

/// Vignette at screen resolution over the visible part of the picture (cached).
fn vignette_layer(app: &mut App, painter: &egui::Painter, ctx: &egui::Context, a: &Annotation) {
    let Shape::Vignette { rect, softness } = &a.shape else { return };
    let img = Rect::from_min_max(to_screen(app, P::new(0.0, 0.0)), to_screen(app, P::new(app.img_size().x, app.img_size().y)));
    let vis = img.intersect(app.view.canvas);
    if !vis.is_positive() {
        return;
    }
    let ppp = ctx.pixels_per_point();
    // Half screen resolution is plenty for a soft gradient.
    let q = 0.5;
    let (w, h) = ((vis.width() * ppp * q).ceil().max(1.0) as u32, (vis.height() * ppp * q).ceil().max(1.0) as u32);
    let mut hs = std::collections::hash_map::DefaultHasher::new();
    format!("{rect:?}{softness}{:?}{}{vis:?}{w}{h}", a.style.fill, a.style.opacity).hash(&mut hs);
    let key = hs.finish();
    let fresh = app.effects.get(&a.id).map(|e| e.key == key).unwrap_or(false);
    if !fresh {
        let Some(mut pm) = tiny_skia::Pixmap::new(w, h) else { return };
        let k = app.view.zoom * ppp * q;
        let origin = to_image(app, vis.min);
        render::paint_vignette(&mut pm, rect, *softness, a.style.fill, a.style.opacity, origin.x, origin.y, k);
        let ci = egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], pm.data());
        let tex = ctx.load_texture(format!("vig-{}", a.id), ci, egui::TextureOptions::LINEAR);
        app.effects.insert(a.id, EffectTex { key, tex, rect: R { x: 0.0, y: 0.0, w: 0.0, h: 0.0 } });
    }
    if let Some(e) = app.effects.get(&a.id) {
        painter.image(e.tex.id(), vis, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    }
}

/// Magnifier on screen: the lens shows the photo around `source` enlarged.
fn draw_magnifier(app: &mut App, painter: &egui::Painter, ctx: &egui::Context, a: &Annotation, rect: R, source: P, zoom: f32) {
    let Some(doc) = app.doc.as_ref() else { return };
    let lens_r = rect.w.min(rect.h) / 2.0;
    if lens_r < 1.0 {
        return;
    }
    let zoom = zoom.max(1.0);
    let c = rect.center();
    let ppp = ctx.pixels_per_point();
    let px = ((lens_r * 2.0 * app.view.zoom * ppp).ceil() as u32).clamp(8, 1400);
    let mut hs = std::collections::hash_map::DefaultHasher::new();
    format!("{rect:?}{source:?}{zoom}{px}{}{}", doc.image_version, a.style.opacity).hash(&mut hs);
    let key = hs.finish();
    let fresh = app.effects.get(&a.id).map(|e| e.key == key).unwrap_or(false);
    if !fresh {
        let disp = doc.display.clone();
        let (dw, dh) = (disp.width() as usize, disp.height() as usize);
        let raw = disp.as_raw();
        let mut out = image::RgbaImage::new(px, px);
        let k = lens_r * 2.0 / px as f32;
        for y in 0..px {
            for x in 0..px {
                let dx = (x as f32 + 0.5) * k - lens_r;
                let dy = (y as f32 + 0.5) * k - lens_r;
                let cov = ((lens_r - (dx * dx + dy * dy).sqrt()) / k + 0.5).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let s = render::bilinear(raw, dw, dh, source.x + dx / zoom, source.y + dy / zoom);
                out.put_pixel(x, y, image::Rgba([s[0] as u8, s[1] as u8, s[2] as u8, (s[3] * cov * a.style.opacity.clamp(0.0, 1.0)) as u8]));
            }
        }
        let ci = egui::ColorImage::from_rgba_unmultiplied([px as usize, px as usize], out.as_raw());
        let tex = ctx.load_texture(format!("lens-{}", a.id), ci, egui::TextureOptions::LINEAR);
        app.effects.insert(a.id, EffectTex { key, tex, rect });
    }
    let z = app.view.zoom;
    let sc = to_screen(app, c);
    let lr = Rect::from_center_size(sc, egui::vec2(lens_r * 2.0 * z, lens_r * 2.0 * z));
    if let Some(e) = app.effects.get(&a.id) {
        painter.image(e.tex.id(), lr, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    }
    let col = col(a.style.stroke, a.style.opacity);
    let w = (a.style.width.max(1.0) * z).max(1.0);
    let src_r = lens_r / zoom;
    painter.circle_stroke(sc, lens_r * z, Stroke::new(w, col));
    let ss = to_screen(app, source);
    painter.circle_stroke(ss, src_r * z, Stroke::new((w * 0.5).max(1.0), col));
    if let (Some(p0), Some(p1)) = render::magnifier_link(c, lens_r, source, src_r) {
        painter.line_segment([to_screen(app, p0), to_screen(app, p1)], Stroke::new((w * 0.5).max(1.0), col));
    }
}

/// Draws a polyline with the line pattern of `dash` (round ends like the exporter).
pub fn stroke_path(painter: &egui::Painter, pts: &[Pos2], closed: bool, w: f32, c: Color32, dash: DashStyle) {
    if pts.len() < 2 {
        return;
    }
    let pat = dash.pattern();
    if pat.is_empty() {
        if closed {
            painter.add(egui::Shape::closed_line(pts.to_vec(), Stroke::new(w, c)));
        } else {
            painter.add(egui::Shape::line(pts.to_vec(), Stroke::new(w, c)));
            if w > 2.5 {
                painter.circle_filled(pts[0], w / 2.0, c);
                painter.circle_filled(*pts.last().unwrap(), w / 2.0, c);
            }
        }
        return;
    }
    // Same intervals as the exporter: dashes of x*w with round caps, gaps of g*w + w.
    let intervals: Vec<f32> = pat.iter().enumerate().map(|(i, x)| if i % 2 == 0 { x * w } else { x * w + w }).collect();
    let mut seg: Vec<(Pos2, Pos2)> = pts.windows(2).map(|s| (s[0], s[1])).collect();
    if closed {
        seg.push((*pts.last().unwrap(), pts[0]));
    }
    let (mut k, mut left, mut on) = (0usize, intervals[0], true);
    let mut dash_pts: Vec<Pos2> = Vec::new();
    let flush = |dash_pts: &mut Vec<Pos2>| {
        if dash_pts.len() >= 2 {
            painter.add(egui::Shape::line(dash_pts.clone(), Stroke::new(w, c)));
        }
        if let (Some(a), Some(b)) = (dash_pts.first(), dash_pts.last()) {
            painter.circle_filled(*a, w / 2.0, c);
            painter.circle_filled(*b, w / 2.0, c);
        }
        dash_pts.clear();
    };
    for (a, b) in seg {
        let len = a.distance(b);
        if len < 1e-4 {
            continue;
        }
        let dir = (b - a) / len;
        let mut pos = 0.0;
        while pos < len {
            let step = left.min(len - pos);
            let p0 = a + dir * pos;
            let p1 = a + dir * (pos + step);
            if on {
                if dash_pts.is_empty() {
                    dash_pts.push(p0);
                }
                dash_pts.push(p1);
            }
            pos += step;
            left -= step;
            if left <= 1e-4 {
                if on {
                    if dash_pts.is_empty() {
                        dash_pts.push(p1);
                    }
                    flush(&mut dash_pts);
                }
                on = !on;
                k = (k + 1) % intervals.len();
                left = intervals[k].max(0.0);
                if on && left <= 1e-4 {
                    // A dot.
                    painter.circle_filled(p1, w / 2.0, c);
                    on = false;
                    k = (k + 1) % intervals.len();
                    left = intervals[k];
                }
            }
        }
    }
    if on {
        flush(&mut dash_pts);
    }
}

/// Fills any simple polygon (also concave: stars, crosses, hearts) by ear clipping.
pub fn fill_polygon(painter: &egui::Painter, pts: &[Pos2], c: Color32) {
    let n = pts.len();
    if n < 3 {
        return;
    }
    let area: f32 = (0..n).map(|i| {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        a.x * b.y - b.x * a.y
    }).sum();
    let sign = if area >= 0.0 { 1.0 } else { -1.0 };
    let cross = |a: Pos2, b: Pos2, c: Pos2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let mut idx: Vec<usize> = (0..n).collect();
    let mut mesh = egui::Mesh::default();
    for p in pts {
        mesh.colored_vertex(*p, c);
    }
    let mut guard = 0;
    while idx.len() > 3 && guard < n * n {
        guard += 1;
        let m = idx.len();
        let mut clipped = false;
        for i in 0..m {
            let (ia, ib, ic) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            let (a, b, cc) = (pts[ia], pts[ib], pts[ic]);
            if cross(a, b, cc) * sign <= 0.0 {
                continue;
            }
            let inside = idx.iter().any(|&j| {
                if j == ia || j == ib || j == ic {
                    return false;
                }
                let p = pts[j];
                let (d1, d2, d3) = (cross(a, b, p) * sign, cross(b, cc, p) * sign, cross(cc, a, p) * sign);
                d1 > 0.0 && d2 > 0.0 && d3 > 0.0
            });
            if !inside {
                mesh.add_triangle(ia as u32, ib as u32, ic as u32);
                idx.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            break;
        }
    }
    if idx.len() == 3 {
        mesh.add_triangle(idx[0] as u32, idx[1] as u32, idx[2] as u32);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Cached blurred shadow of one object: (key, texture, area in image pixels, object origin).
#[derive(Clone)]
struct ShadowTex(u64, egui::TextureHandle, R, P);

/// Draws the soft drop shadow of a line, shape or pen stroke: rendered once
/// (Gaussian blur, at the zoom's resolution) and reused while only its place changes.
fn draw_soft_shadow(app: &App, painter: &egui::Painter, ctx: &egui::Context, a: &Annotation) {
    let s = a.shadow_copy();
    let d = shadow_offset(&a.style);
    let sigma = (d * 0.75).max(1.0);
    let b = s.bounds().expand(sigma * 3.0 + 2.0);
    if b.w <= 0.0 || b.h <= 0.0 {
        return;
    }
    let ppp = ctx.pixels_per_point();
    let raw = (app.view.zoom * ppp).max(0.01);
    let bucket = (raw.log2() * 2.0).ceil() / 2.0;
    let mut scale = 2f32.powf(bucket).min(raw * 1.5);
    let biggest = b.w.max(b.h) * scale;
    if biggest > 1600.0 {
        scale *= 1600.0 / biggest;
    }
    let origin = s.frame().min();
    let key = hash_annotation(&s, ((bucket * 100.0) as i64 as u64) ^ 0x5AD0_0000_0000);
    let id = egui::Id::unique(("soft-shadow", a.id));
    let cached: Option<ShadowTex> = ctx.data(|m| m.get_temp::<ShadowTex>(id)).filter(|c| c.0 == key);
    let st = match cached {
        Some(c) => c,
        None => {
            let (w, h) = ((b.w * scale).ceil().max(1.0) as u32, (b.h * scale).ceil().max(1.0) as u32);
            let Some(mut layer) = tiny_skia::Pixmap::new(w, h) else { return };
            let mut m = s.clone();
            m.translate(P::new(-b.x, -b.y));
            m.scale(scale, scale);
            m.style.stroke = [0, 0, 0, 150];
            if m.style.fill[3] > 0 {
                m.style.fill = [0, 0, 0, 150];
            }
            m.style.opacity = 1.0;
            render::draw_annotation(&mut layer, &m);
            let blurred = render::blur_image(&render::rgba_from_pixmap(layer), sigma * scale);
            let ci = egui::ColorImage::from_rgba_unmultiplied([blurred.width() as usize, blurred.height() as usize], blurred.as_raw());
            let tex = ctx.load_texture(format!("shadow-{}", a.id), ci, egui::TextureOptions::LINEAR);
            let c = ShadowTex(key, tex, b, origin);
            ctx.data_mut(|m| m.insert_temp(id, c.clone()));
            c
        }
    };
    // Moved since it was rendered: shift the picture.
    let off = origin.sub(st.3);
    let r = Rect::from_min_max(to_screen(app, P::new(st.2.x + off.x, st.2.y + off.y)), to_screen(app, P::new(st.2.x + st.2.w + off.x, st.2.y + st.2.h + off.y)));
    painter.image(st.1.id(), r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE.gamma_multiply(a.style.opacity.clamp(0.0, 1.0)));
}

pub fn draw_one(app: &mut App, painter: &egui::Painter, ctx: &egui::Context, a: &Annotation, img: Rect) {
    if a.style.shadow && a.casts_vector_shadow() {
        // Soft shadow: the same blurred shadow as in saved pictures (no visible steps).
        draw_soft_shadow(app, painter, ctx, a);
    }
    if a.style.outline && matches!(a.shape, Shape::Line { .. } | Shape::Pen { .. }) {
        let mut o = a.clone();
        o.style.outline = false;
        o.style.shadow = false;
        o.style.stroke = [255, 255, 255, 235];
        o.style.dash = DashStyle::Solid;
        o.style.width += a.style.width * 0.6 + 2.0 / app.view.zoom.max(1e-3);
        draw_one(app, painter, ctx, &o, img);
    }
    let z = app.view.zoom;
    let st = &a.style;
    let op = st.opacity;
    let sc = |p: P| to_screen(app, p);
    if st.outline && matches!(a.shape, Shape::Arrow { .. }) {
        let mut o = a.clone();
        o.style.outline = false;
        o.style.shadow = false;
        o.style.stroke = [255, 255, 255, 235];
        o.style.dash = DashStyle::Solid;
        let extra = st.width * 0.6 + 2.0 / z.max(1e-3);
        o.style.width += extra;
        if let Shape::Arrow { .. } = o.shape {
            // Wider tips too: draw each part with a wide white stroke.
            if let Shape::Arrow { a: s0, b: e0, double } = &a.shape {
                let c = col(o.style.stroke, op);
                let w = (o.style.width * z).max(0.5);
                for part in arrow_parts(*s0, *e0, st, *double) {
                    match part {
                        ArrowPart::Line(pts) => stroke_path(painter, &pts.iter().map(|p| sc(*p)).collect::<Vec<_>>(), false, w, c, DashStyle::Solid),
                        ArrowPart::Fill(pts) => {
                            let sp: Vec<Pos2> = pts.iter().map(|p| sc(*p)).collect();
                            fill_polygon(painter, &sp, c);
                            painter.add(egui::Shape::closed_line(sp, Stroke::new(extra * z, c)));
                        }
                        ArrowPart::Dot(p, r) => {
                            painter.circle_filled(sc(p), (r + extra / 2.0) * z, c);
                        }
                    }
                }
            }
        }
    }
    match &a.shape {
        Shape::Pen { points } | Shape::Highlighter { points } => {
            let pts: Vec<Pos2> = points.iter().map(|p| sc(*p)).collect();
            let w = (st.width * z).max(0.5);
            let c = col(st.stroke, op);
            let dash = if matches!(a.shape, Shape::Pen { .. }) { st.dash } else { DashStyle::Solid };
            if pts.len() == 1 {
                painter.circle_filled(pts[0], w / 2.0, c);
            } else if !pts.is_empty() {
                stroke_path(painter, &pts, false, w, c, dash);
            }
        }
        Shape::Line { a: s, b: e } => {
            let w = (st.width * z).max(0.5);
            stroke_path(painter, &[sc(*s), sc(*e)], false, w, col(st.stroke, op), st.dash);
        }
        Shape::Arrow { a: s, b: e, double } => {
            let c = col(st.stroke, op);
            let w = (st.width * z).max(0.5);
            for (i, part) in arrow_parts(*s, *e, st, *double).into_iter().enumerate() {
                match part {
                    ArrowPart::Line(pts) => {
                        let dash = if i == 0 { st.dash } else { DashStyle::Solid };
                        stroke_path(painter, &pts.iter().map(|p| sc(*p)).collect::<Vec<_>>(), false, w, c, dash);
                    }
                    ArrowPart::Fill(pts) => {
                        let sp: Vec<Pos2> = pts.iter().map(|p| sc(*p)).collect();
                        fill_polygon(painter, &sp, c);
                        painter.add(egui::Shape::closed_line(sp, Stroke::new((w * 0.35).max(0.5), c)));
                    }
                    ArrowPart::Dot(p, r) => {
                        painter.circle_filled(sc(p), r * z, c);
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
            let spts: Vec<Pos2> = pts.iter().map(|p| sc(*p)).collect();
            if st.fill[3] > 0 {
                fill_polygon(painter, &spts, col(st.fill, op));
            }
            if st.width > 0.0 {
                stroke_path(painter, &spts, true, (st.width * z).max(0.5), col(st.stroke, op), st.dash);
            }
        }
        Shape::Highlight { rect, mode } => match mode {
            HighlightMode::Color => {
                let spts: Vec<Pos2> = rect_poly(rect, a.rotation).iter().map(|p| sc(*p)).collect();
                painter.add(egui::Shape::convex_polygon(spts, col(st.fill, op), Stroke::NONE));
            }
            HighlightMode::Spotlight | HighlightMode::SpotlightRound => {
                // The shade of all spotlights is drawn once (see `spotlight_layer`);
                // here only a faint outline of the area while editing.
                if app.mode == Mode::Annotate {
                    let r = Rect::from_min_max(sc(rect.min()), sc(rect.max()));
                    let c = Color32::from_white_alpha(40);
                    if *mode == HighlightMode::SpotlightRound {
                        let pts: Vec<Pos2> = ellipse_poly(rect, 0.0, 72).iter().map(|p| sc(*p)).collect();
                        painter.add(egui::Shape::closed_line(pts, Stroke::new(1.0, c)));
                    } else {
                        painter.rect_stroke(r, 0.0, Stroke::new(1.0, c), StrokeKind::Middle);
                    }
                }
            }
        },
        Shape::Blur { .. } | Shape::Pixelate { .. } => draw_effect(app, painter, ctx, a),
        Shape::Vignette { rect, .. } => {
            vignette_layer(app, painter, ctx, a);
            if app.mode == Mode::Annotate {
                // Faint outline of the clear area while editing.
                let pts: Vec<Pos2> = ellipse_poly(rect, 0.0, 72).iter().map(|p| to_screen(app, *p)).collect();
                painter.add(egui::Shape::closed_line(pts, Stroke::new(1.0, Color32::from_white_alpha(45))));
            }
        }
        Shape::Magnifier { rect, source, zoom } => {
            draw_magnifier(app, painter, ctx, a, *rect, *source, *zoom);
        }
        Shape::Text { .. } | Shape::Callout { .. } | Shape::Marker { .. } | Shape::Symbol { .. } => {
            let hide = app.editing_text == Some(a.id);
            draw_sprite(app, painter, ctx, a, hide);
        }
    }
}

/// One shade over the visible picture with holes for every spotlight area
/// (rendered at screen resolution and cached until something changes).
fn spotlight_layer(app: &mut App, painter: &egui::Painter, ctx: &egui::Context, spots: &[Annotation], img: Rect) {
    let vis = img.intersect(app.view.canvas);
    if !vis.is_positive() || spots.is_empty() {
        return;
    }
    let ppp = ctx.pixels_per_point();
    let (w, h) = ((vis.width() * ppp).ceil().max(1.0) as u32, (vis.height() * ppp).ceil().max(1.0) as u32);
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for a in spots {
        format!("{:?}{:?}{}", a.shape, a.style.fill, a.style.opacity).hash(&mut hasher);
    }
    format!("{vis:?}{:?}{}{}{w}{h}", app.view.pan, app.view.zoom, img.min.x).hash(&mut hasher);
    let key = hasher.finish();
    if app.spot_cache.as_ref().map(|(k, _)| *k != key).unwrap_or(true) {
        let Some(mut pm) = tiny_skia::Pixmap::new(w, h) else { return };
        // Image coordinates → pixmap pixels.
        let z = app.view.zoom * ppp;
        let origin = crate::canvas::to_image(app, vis.min);
        let refs: Vec<&Annotation> = spots.iter().collect();
        render::spotlight_union(&mut pm, &refs, origin.x, origin.y, z);
        let ci = egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], pm.data());
        let tex = ctx.load_texture("spotlights", ci, egui::TextureOptions::LINEAR);
        app.spot_cache = Some((key, tex));
    }
    if let Some((_, t)) = &app.spot_cache {
        painter.image(t.id(), vis, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    }
}

fn draw_annotations(app: &mut App, painter: &egui::Painter, ctx: &egui::Context, img: Rect) {
    let Some(doc) = app.doc.as_ref() else { return };
    let anns: Vec<Annotation> = doc.annotations.iter().filter(|a| a.visible).cloned().collect();
    let mut spots: Vec<Annotation> = anns.iter().filter(|a| render::is_spotlight(a)).cloned().collect();
    if let Some(d) = app.draft.as_ref().filter(|d| render::is_spotlight(d)) {
        spots.push(d.clone());
    }
    let mut shade_done = spots.is_empty();
    for a in &anns {
        if !shade_done && render::is_spotlight(a) {
            shade_done = true;
            spotlight_layer(app, painter, ctx, &spots, img);
        }
        draw_one(app, painter, ctx, a, img);
    }
    if !shade_done {
        spotlight_layer(app, painter, ctx, &spots, img);
    }
    if let Some(d) = app.draft.clone() {
        draw_one(app, painter, ctx, &d, img);
    }
    if app.mode != Mode::Annotate {
        return;
    }
    // Selection
    let accent = icons::ACCENT;
    let sel: Vec<Annotation> = anns.iter().filter(|a| app.selection.contains(&a.id)).cloned().collect();
    for a in &sel {
        let outline: Vec<Pos2> = match &a.shape {
            Shape::Line { a: s, b: e } | Shape::Arrow { a: s, b: e, .. } => vec![to_screen(app, *s), to_screen(app, *e)],
            _ => {
                let f = a.frame();
                let rot = if a.rotatable() { a.rotation } else { 0.0 };
                rect_poly(&f, rot).iter().map(|p| to_screen(app, *p)).collect()
            }
        };
        if outline.len() == 2 {
            painter.line_segment([outline[0], outline[1]], Stroke::new(1.0, accent.gamma_multiply(0.6)));
        } else {
            dashed_closed(painter, &outline, accent);
        }
    }
    if sel.len() == 1 && app.editing_text.is_none() {
        let a = &sel[0];
        let off = 26.0 / app.view.zoom;
        if a.rotatable() {
            let f = a.frame();
            let top = to_screen(app, P::new(f.center().x, f.y).rotate_around(f.center(), a.rotation));
            let rh = to_screen(app, P::new(f.center().x, f.y - off).rotate_around(f.center(), a.rotation));
            painter.line_segment([top, rh], Stroke::new(1.0, accent));
        }
        // Vector curve: direction lines from each point to its handles.
        for (i, n) in a.curve.iter().enumerate() {
            let c = to_screen(app, n.p);
            if i > 0 {
                painter.line_segment([c, to_screen(app, n.c_in)], Stroke::new(1.0, accent.gamma_multiply(0.8)));
            }
            if i + 1 < a.curve.len() {
                painter.line_segment([c, to_screen(app, n.c_out)], Stroke::new(1.0, accent.gamma_multiply(0.8)));
            }
        }
        for (h, p) in handles(a, off) {
            let sp = to_screen(app, p);
            match h {
                Handle::Node(_) => {
                    let r = Rect::from_center_size(sp, vec2(8.0, 8.0));
                    painter.rect(r, CornerRadius::ZERO, accent, Stroke::new(1.5, Color32::WHITE), StrokeKind::Middle);
                }
                Handle::CtlIn(_) | Handle::CtlOut(_) => {
                    painter.circle(sp, 4.0, Color32::WHITE, Stroke::new(1.5, accent));
                }
                Handle::Rotate => {
                    painter.circle(sp, 5.5, Color32::WHITE, Stroke::new(1.5, accent));
                }
                Handle::Tail => {
                    painter.circle(sp, 5.0, accent, Stroke::new(1.5, Color32::WHITE));
                }
                _ => {
                    let r = Rect::from_center_size(sp, vec2(9.0, 9.0));
                    painter.rect(r, CornerRadius::same(2), Color32::WHITE, Stroke::new(1.5, accent), StrokeKind::Middle);
                }
            }
        }
    }
    if sel.len() > 1 {
        let b = sel.iter().map(|a| a.bounds()).reduce(|x, y| x.union(&y)).unwrap();
        let r = Rect::from_min_max(to_screen(app, b.min()), to_screen(app, b.max())).expand(4.0);
        painter.rect_stroke(r, CornerRadius::same(2), Stroke::new(1.0, accent.gamma_multiply(0.7)), StrokeKind::Middle);
    }
    if let Some(Drag::Rubber { start }) = &app.drag {
        if let Some(cur) = ctx.input(|i| i.pointer.hover_pos()) {
            let r = Rect::from_two_pos(*start, cur);
            painter.rect(r, CornerRadius::same(2), accent.gamma_multiply(0.12), Stroke::new(1.0, accent), StrokeKind::Middle);
        }
    }
}

pub fn dashed_closed(painter: &egui::Painter, pts: &[Pos2], c: Color32) {
    let n = pts.len();
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let len = a.distance(b);
        let dir = (b - a) / len.max(1e-3);
        let mut t = 0.0;
        while t < len {
            let e = (t + 5.0).min(len);
            painter.line_segment([a + dir * t, a + dir * e], Stroke::new(1.2, c));
            t += 9.0;
        }
    }
}

// ---------------------------------------------------------------------------
// Annotation input
// ---------------------------------------------------------------------------

/// Gives the look of `src` to `a`, keeping what belongs to `a` itself: its own
/// badge number is kept (so copying never duplicates numbers). Between points and
/// numbered markers the size is copied as well; their numbers stay their own.
pub fn apply_cloned(a: &mut Annotation, src: &Annotation) {
    let own_number = a.style.number;
    a.style = src.style.clone();
    a.style.number = own_number;
    if let (Shape::Marker { radius, .. }, Shape::Marker { radius: r_src, .. }) = (&mut a.shape, &src.shape) {
        *radius = *r_src;
    }
}

fn clone_props_input(app: &mut App, resp: &egui::Response, ctx: &egui::Context, tol: f32, mods: egui::Modifiers) {
    if resp.hovered() {
        ctx.set_cursor_icon(egui::CursorIcon::Copy);
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) || resp.secondary_clicked() {
        app.clone_props = None;
        return;
    }
    if !(resp.clicked_by(PointerButton::Primary) || resp.drag_started_by(PointerButton::Primary)) {
        return;
    }
    let Some(pos) = resp.interact_pointer_pos().or(ctx.input(|i| i.pointer.press_origin())) else { return };
    let p = to_image(app, pos);
    let hit = hit_topmost(app, p, tol);
    let source = app.clone_props.clone().flatten();
    match (hit, source) {
        (Some(id), None) => {
            if let Some(src) = app.doc.as_ref().and_then(|d| d.annotations.iter().find(|a| a.id == id)).cloned() {
                // The property bar says what to do next (no notice over the picture).
                app.clone_props = Some(Some(src));
                app.selection = vec![id];
            }
        }
        (Some(id), Some(src)) => {
            if let Some(d) = app.doc.as_mut() {
                d.checkpoint();
                if let Some(a) = d.annotations.iter_mut().find(|a| a.id == id) {
                    apply_cloned(a, &src);
                }
                d.dirty = true;
            }
            app.selection = vec![id];
            app.last_edit_frame = app.frame_no;
            if !(mods.ctrl || mods.command) {
                app.clone_props = None;
            }
        }
        (None, _) => {
            // A click on the picture itself ends it (unless Ctrl is held).
            if !(mods.ctrl || mods.command) {
                app.clone_props = None;
            }
        }
    }
}

fn hit_topmost(app: &App, p: P, tol: f32) -> Option<u64> {
    let doc = app.doc.as_ref()?;
    doc.annotations.iter().rev().find(|a| a.visible && !a.locked && a.hit(p, tol)).map(|a| a.id)
}

fn handle_at(app: &App, screen: Pos2) -> Option<(u64, Handle)> {
    if app.selection.len() != 1 {
        return None;
    }
    let id = app.selection[0];
    let doc = app.doc.as_ref()?;
    let a = doc.annotations.iter().find(|a| a.id == id)?;
    if a.locked {
        return None;
    }
    let off = 26.0 / app.view.zoom;
    handles(a, off)
        .into_iter()
        .filter(|(_, p)| to_screen(app, *p).distance(screen) <= 8.0)
        .min_by(|x, y| to_screen(app, x.1).distance(screen).total_cmp(&to_screen(app, y.1).distance(screen)))
        .map(|(h, _)| (id, h))
}

fn snap_angle(a: P, b: P) -> P {
    let d = b.sub(a);
    let len = d.len();
    let ang = d.y.atan2(d.x);
    let step = std::f32::consts::PI / 12.0;
    let s = (ang / step).round() * step;
    P::new(a.x + len * s.cos(), a.y + len * s.sin())
}

fn square_from(a: P, b: P) -> P {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let m = dx.abs().max(dy.abs());
    P::new(a.x + m * dx.signum(), a.y + m * dy.signum())
}

fn new_shape(tool: Tool, a: P, b: P, app: &App) -> Option<Shape> {
    let r = R::from_points(a, b);
    Some(match tool {
        Tool::Text => Shape::Text { rect: r, text: String::new() },
        Tool::Callout => {
            let tail = P::new(r.x + r.w * 0.15, r.y + r.h + (r.h * 0.9).max(40.0 * app.unit()));
            Shape::Callout { rect: r, tail, text: String::new() }
        }
        Tool::Pen => Shape::Pen { points: vec![a] },
        Tool::Highlighter => Shape::Highlighter { points: vec![a] },
        Tool::Line => Shape::Line { a, b },
        Tool::Arrow => Shape::Arrow { a, b, double: false },
        Tool::DoubleArrow => Shape::Arrow { a, b, double: true },
        Tool::Rect => Shape::Rect { rect: r },
        Tool::Ellipse => Shape::Ellipse { rect: r },
        Tool::Highlight => Shape::Highlight { rect: r, mode: HighlightMode::Color },
        Tool::Spotlight => Shape::Highlight { rect: r, mode: if app.s.spotlight_round { HighlightMode::SpotlightRound } else { HighlightMode::Spotlight } },
        Tool::Blur => Shape::Blur { rect: r, radius: 9.0 * app.unit() },
        Tool::Pixelate => Shape::Pixelate { rect: r, block: 9.0 * app.unit() },
        Tool::Marker => Shape::Marker { center: a, radius: app.s.marker_radius.max(2.0) * app.unit(), number: app.next_marker_number() },
        Tool::Shape if !app.s.shape_symbol.is_empty() => {
            // Symbols keep a square frame (signs and icons are drawn square).
            let s = r.w.max(r.h);
            Shape::Symbol { rect: R { x: if b.x < a.x { a.x - s } else { a.x }, y: if b.y < a.y { a.y - s } else { a.y }, w: s, h: s }, kind: app.s.shape_symbol.clone() }
        }
        Tool::Shape => Shape::Polygon { rect: r, kind: app.s.shape_kind },
        Tool::Vignette => Shape::Vignette { rect: r, softness: app.s.vignette_softness },
        Tool::Magnifier => {
            // Drag from the spot to magnify to where the lens goes.
            let lens = (app.s.magnifier_radius * app.unit()).max(8.0);
            let c = if a.dist(b) < lens { P::new(a.x + lens * 1.6, a.y - lens * 1.6) } else { b };
            Shape::Magnifier { rect: R { x: c.x - lens, y: c.y - lens, w: lens * 2.0, h: lens * 2.0 }, source: a, zoom: app.s.magnifier_zoom }
        }
        Tool::Point => Shape::Marker { center: a, radius: app.s.point_radius.max(1.0) * app.unit(), number: 0 },
        _ => return None,
    })
}

fn create_at_click(app: &mut App, p: P) {
    let tool = app.tool;
    let k = app.unit();
    let st = app.creation_style(tool);
    let shape = match tool {
        Tool::Text | Tool::Callout => {
            let w = 220.0 * k;
            let h = st.font_size * 1.4 + st.padding * 2.0;
            let r = R { x: p.x, y: p.y, w, h };
            if tool == Tool::Text {
                Shape::Text { rect: r, text: String::new() }
            } else {
                Shape::Callout { rect: R { x: p.x, y: p.y - h - 50.0 * k, w, h }, tail: p, text: String::new() }
            }
        }
        Tool::Marker | Tool::Point | Tool::Magnifier => match new_shape(tool, p, p, app) {
            Some(s) => s,
            None => return,
        },
        Tool::Shape if !app.s.shape_symbol.is_empty() => {
            let s = 72.0 * k;
            Shape::Symbol { rect: R { x: p.x - s / 2.0, y: p.y - s / 2.0, w: s, h: s }, kind: app.s.shape_symbol.clone() }
        }
        _ => return,
    };
    let next_n = app.next_marker_number();
    let Some(d) = app.doc.as_mut() else { return };
    d.checkpoint();
    let id = d.alloc_id();
    let mut a = Annotation::new(id, shape, st);
    // Only text notes and callouts carry a badge number: other objects never use
    // up numbers of the automatic numbering.
    if !matches!(a.shape, Shape::Text { .. } | Shape::Callout { .. }) {
        a.style.number = None;
    }
    let mut used = None;
    if let Shape::Marker { number, .. } = &a.shape {
        if *number > 0 {
            a.name = format!("Marker {}", a.style.number_style.format(*number));
        }
        used = Some(*number);
    } else if a.style.number.is_some() {
        a.style.number = Some(next_n);
        used = Some(next_n);
    }
    let is_text = a.text().is_some();
    d.annotations.push(a);
    if let Some(n) = used {
        app.consume_marker_number(n);
    }
    app.selection = vec![id];
    if is_text {
        app.editing_text = Some(id);
        app.edit_focus_pending = true;
    }
}

fn annotate_input(app: &mut App, resp: &egui::Response, ctx: &egui::Context) {
    let mods = ctx.input(|i| i.modifiers);
    let tol = 6.0 / app.view.zoom;

    // Middle button always pans.
    if resp.drag_started_by(PointerButton::Middle) {
        app.drag = Some(Drag::Pan { last: resp.interact_pointer_pos().unwrap_or_default() });
    }
    if let Some(Drag::Pan { .. }) = app.drag {
        if resp.dragged() {
            app.view.pan += resp.drag_delta();
            app.view.fit = false;
            app.view.anchor = None;
            clamp_pan(app);
        }
        if resp.drag_stopped() {
            app.drag = None;
        }
        return;
    }

    // Photo tools (crop, perspective, white-balance picker).
    if app.tool.is_photo_tool() {
        app.clone_props = None;
        crate::edit::tool_input(app, resp, ctx);
        return;
    }

    // Clone properties: first click copies, next click(s) apply (Ctrl = keep going).
    if app.clone_props.is_some() {
        clone_props_input(app, resp, ctx, tol, mods);
        return;
    }

    // Double click: edit text, or toggle fullscreen on empty space.
    if resp.double_clicked_by(PointerButton::Primary) {
        if let Some(pos) = resp.interact_pointer_pos() {
            let p = to_image(app, pos);
            if let Some(id) = hit_topmost(app, p, tol) {
                let is_text = app.doc.as_ref().and_then(|d| d.annotations.iter().find(|a| a.id == id)).map(|a| a.text().is_some()).unwrap_or(false);
                if is_text {
                    app.selection = vec![id];
                    if let Some(d) = app.doc.as_mut() {
                        d.checkpoint();
                    }
                    app.editing_text = Some(id);
                    app.edit_focus_pending = true;
                }
            } else if app.tool == Tool::Select {
                app.toggle_fullscreen(ctx);
            }
        }
        return;
    }

    if resp.drag_started_by(PointerButton::Primary) {
        app.commit_text_edit();
        let origin = ctx.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()).unwrap_or_default();
        let p = to_image(app, origin);
        if let Some((id, h)) = handle_at(app, origin) {
            if let Some(d) = app.doc.as_mut() {
                d.checkpoint();
                if let Some(a) = d.annotations.iter().find(|a| a.id == id) {
                    app.drag = Some(Drag::Handle { id, handle: h, original: Box::new(a.clone()) });
                }
            }
        } else if app.tool == Tool::Select || (mods.ctrl && hit_topmost(app, p, tol).is_some()) {
            match hit_topmost(app, p, tol) {
                Some(id) => {
                    if !app.selection.contains(&id) {
                        app.select_with_group(id, mods.ctrl || mods.command);
                    }
                    let sel = app.selection.clone();
                    if let Some(d) = app.doc.as_mut() {
                        d.checkpoint();
                        let originals = d.annotations.iter().filter(|a| sel.contains(&a.id) && !a.locked).cloned().collect();
                        app.drag = Some(Drag::Move { start: p, originals, moved: false });
                    }
                }
                None => {
                    if !(mods.ctrl || mods.command) {
                        app.selection.clear();
                    }
                    app.drag = Some(Drag::Rubber { start: origin });
                }
            }
        } else {
            let st = app.creation_style(app.tool);
            if let Some(shape) = new_shape(app.tool, p, p, app) {
                let mut a = Annotation::new(0, shape, st);
                if let Shape::Marker { number, .. } = &a.shape {
                    if *number > 0 {
            a.name = format!("Marker {}", a.style.number_style.format(*number));
        }
                }
                app.draft = Some(a);
                app.drag = Some(Drag::Create { start: p });
                app.selection.clear();
            }
        }
    }

    if resp.dragged_by(PointerButton::Primary) {
        if let Some(pos) = resp.interact_pointer_pos() {
            let cur = to_image(app, pos);
            let unit = app.unit();
            match app.drag.take() {
                Some(Drag::Create { start }) => {
                    if let Some(d) = app.draft.as_mut() {
                        let min_step = 1.5 / app.view.zoom;
                        match &mut d.shape {
                            Shape::Pen { points } | Shape::Highlighter { points } => {
                                if points.last().map(|l| l.dist(cur) >= min_step).unwrap_or(true) {
                                    points.push(cur);
                                }
                            }
                            Shape::Line { a, b } | Shape::Arrow { a, b, .. } => {
                                *a = start;
                                *b = if mods.shift { snap_angle(start, cur) } else { cur };
                            }
                            Shape::Marker { center, .. } => *center = cur,
                            Shape::Symbol { rect, .. } => *rect = R::from_points(start, square_from(start, cur)),
                            Shape::Magnifier { rect, source, .. } => {
                                // The drag goes from the spot to magnify to the lens.
                                let r = rect.w.min(rect.h) / 2.0;
                                *source = start;
                                *rect = R { x: cur.x - r, y: cur.y - r, w: r * 2.0, h: r * 2.0 };
                            }
                            Shape::Callout { rect, tail, .. } => {
                                let e = if mods.shift { square_from(start, cur) } else { cur };
                                *rect = R::from_points(start, e);
                                *tail = P::new(rect.x + rect.w * 0.15, rect.y + rect.h + (rect.h * 0.9).max(40.0 * unit));
                            }
                            _ => {
                                let e = if mods.shift { square_from(start, cur) } else { cur };
                                let r = R::from_points(start, e);
                                d.set_frame(r);
                            }
                        }
                    }
                    app.drag = Some(Drag::Create { start });
                }
                Some(Drag::Move { start, originals, .. }) => {
                    let mut dlt = cur.sub(start);
                    if mods.shift {
                        if dlt.x.abs() > dlt.y.abs() { dlt.y = 0.0 } else { dlt.x = 0.0 }
                    }
                    if let Some(d) = app.doc.as_mut() {
                        for o in &originals {
                            if let Some(a) = d.annotations.iter_mut().find(|a| a.id == o.id) {
                                let mut n = o.clone();
                                n.translate(dlt);
                                *a = n;
                            }
                        }
                        d.dirty = true;
                    }
                    app.drag = Some(Drag::Move { start, originals, moved: true });
                }
                Some(Drag::Handle { id, handle, original }) => {
                    if let Some(d) = app.doc.as_mut() {
                        if let Some(a) = d.annotations.iter_mut().find(|a| a.id == id) {
                            if matches!(handle, Handle::Node(_) | Handle::CtlIn(_) | Handle::CtlOut(_)) {
                                // Vector curve: Alt = corner point (the two handles move separately).
                                drag_curve(a, &original, handle, cur, mods.alt);
                            } else {
                                drag_handle(a, &original, handle, cur, mods.shift);
                            }
                            if mods.shift {
                                // Shift: rotation (and line direction) in 15° steps.
                                snap_angle_step(a, handle);
                            }
                        }
                        d.dirty = true;
                    }
                    app.drag = Some(Drag::Handle { id, handle, original });
                }
                other => app.drag = other,
            }
        }
    }

    if resp.drag_stopped() {
        match app.drag.take() {
            Some(Drag::Create { .. }) => {
                if let Some(mut a) = app.draft.take() {
                    let f = a.frame();
                    let min = 4.0 / app.view.zoom;
                    let tiny = match &a.shape {
                        Shape::Pen { points } | Shape::Highlighter { points } => points.is_empty(),
                        Shape::Line { a: s, b: e } | Shape::Arrow { a: s, b: e, .. } => s.dist(*e) < min * 2.0,
                        Shape::Marker { .. } => false,
                        _ => f.w < min || f.h < min,
                    };
                    if !tiny {
                        if app.s.pen_smooth_auto {
                            let px = 1.0 / app.view.zoom.max(1e-4);
                            if let Shape::Pen { points } | Shape::Highlighter { points } = &mut a.shape {
                                *points = crate::annot::pen_normalize(points, px);
                            }
                        }
                        let next_n = app.next_marker_number();
                        if let Some(d) = app.doc.as_mut() {
                            d.checkpoint();
                            a.id = d.alloc_id();
                            let id = a.id;
                            let is_text = a.text().is_some();
                            // Only notes and callouts carry a badge number (see `create`).
                            if !matches!(a.shape, Shape::Text { .. } | Shape::Callout { .. }) {
                                a.style.number = None;
                            }
                            let used = if let Shape::Marker { number, .. } = &a.shape {
                                Some(*number)
                            } else if a.style.number.is_some() {
                                a.style.number = Some(next_n);
                                Some(next_n)
                            } else {
                                None
                            };
                            d.annotations.push(a);
                            if let Some(n) = used {
                                app.consume_marker_number(n);
                            }
                            app.selection = vec![id];
                            if is_text {
                                app.editing_text = Some(id);
                                app.edit_focus_pending = true;
                            }
                        }
                    } else if matches!(app.tool, Tool::Text | Tool::Callout) {
                        let p = match &a.shape {
                            Shape::Callout { rect, .. } | Shape::Text { rect, .. } => rect.min(),
                            _ => f.min(),
                        };
                        create_at_click(app, p);
                    }
                }
            }
            Some(Drag::Move { moved, .. }) => {
                if let Some(d) = app.doc.as_mut() {
                    if !moved {
                        d.discard_checkpoint_if_unchanged();
                    }
                    d.discard_checkpoint_if_unchanged();
                }
            }
            Some(Drag::Handle { id, .. }) => {
                let unit = app.unit();
                if let Some(d) = app.doc.as_mut() {
                    d.discard_checkpoint_if_unchanged();
                    // A resized marker / point sets the size of the next ones.
                    if let Some(Shape::Marker { radius, number, .. }) = d.annotations.iter().find(|a| a.id == id).map(|a| a.shape.clone()) {
                        if number == 0 {
                            app.s.point_radius = radius / unit;
                        } else {
                            app.s.marker_radius = radius / unit;
                        }
                    }
                }
            }
            Some(Drag::Rubber { start }) => {
                if let Some(end) = resp.interact_pointer_pos().or(ctx.input(|i| i.pointer.hover_pos())) {
                    let a = to_image(app, start);
                    let b = to_image(app, end);
                    let r = R::from_points(a, b);
                    let ids: Vec<u64> = app
                        .doc
                        .as_ref()
                        .map(|d| d.annotations.iter().filter(|x| x.visible && !x.locked && r.intersects(&x.bounds())).map(|x| x.id).collect())
                        .unwrap_or_default();
                    for id in ids {
                        if !app.selection.contains(&id) {
                            app.select_with_group(id, true);
                        }
                    }
                }
            }
            other => app.drag = other,
        }
    }

    if resp.clicked_by(PointerButton::Primary) {
        if let Some(pos) = resp.interact_pointer_pos() {
            let p = to_image(app, pos);
            let editing_before = app.editing_text;
            app.commit_text_edit();
            let hit = hit_topmost(app, p, tol);
            match app.tool {
                Tool::Select => match hit {
                    Some(id) => app.select_with_group(id, mods.ctrl || mods.command),
                    None => {
                        if !(mods.ctrl || mods.command) {
                            app.selection.clear();
                        }
                    }
                },
                Tool::Text | Tool::Callout => {
                    let hit_text = hit.filter(|id| app.doc.as_ref().and_then(|d| d.annotations.iter().find(|a| a.id == *id)).map(|a| a.text().is_some()).unwrap_or(false));
                    if let Some(id) = hit_text {
                        app.selection = vec![id];
                        if let Some(d) = app.doc.as_mut() {
                            d.checkpoint();
                        }
                        app.editing_text = Some(id);
                        app.edit_focus_pending = true;
                    } else if editing_before.is_none() {
                        create_at_click(app, p);
                    }
                }
                Tool::Marker | Tool::Point => create_at_click(app, p),
                Tool::Magnifier if hit.is_none() => create_at_click(app, p),
                Tool::Shape if hit.is_none() && !app.s.shape_symbol.is_empty() => create_at_click(app, p),
                _ => match hit {
                    Some(id) => app.select_with_group(id, mods.ctrl || mods.command),
                    None => app.selection.clear(),
                },
            }
        }
    }

    // Cursor feedback
    if let Some(pos) = resp.hover_pos() {
        let icon = if let Some((_, h)) = handle_at(app, pos) {
            match h {
                Handle::Rotate => egui::CursorIcon::Alias,
                Handle::Corner(0) | Handle::Corner(2) => egui::CursorIcon::ResizeNwSe,
                Handle::Corner(_) => egui::CursorIcon::ResizeNeSw,
                Handle::Edge(0) | Handle::Edge(2) => egui::CursorIcon::ResizeVertical,
                Handle::Edge(_) => egui::CursorIcon::ResizeHorizontal,
                _ => egui::CursorIcon::Grab,
            }
        } else if app.tool == Tool::Select {
            if hit_topmost(app, to_image(app, pos), tol).is_some() { egui::CursorIcon::Move } else { egui::CursorIcon::Default }
        } else if matches!(app.tool, Tool::Text | Tool::Callout) {
            egui::CursorIcon::Text
        } else {
            egui::CursorIcon::Crosshair
        };
        ctx.set_cursor_icon(icon);
    }
}

// ---------------------------------------------------------------------------
// Empty, loading and error states
// ---------------------------------------------------------------------------

fn empty_state(app: &mut App, ui: &mut egui::Ui, painter: &egui::Painter) {
    let ctx = ui.ctx().clone();
    let rect = app.view.canvas;
    let pal = icons::palette(app.dark());
    if let Some(path) = app.loading.clone() {
        if let Some((tex, size)) = app.thumbs.get(&path) {
            let s = vec2(size[0] as f32, size[1] as f32);
            let fa = app.view.fit_area;
            let k = (fa.width() / s.x).min(fa.height() / s.y);
            painter.image(tex.id(), Rect::from_center_size(fa.center(), s * k), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        }
        spinner(painter, rect.center(), &ctx);
        return;
    }
    if let Some((path, err)) = app.load_error.clone() {
        let card = Rect::from_center_size(rect.center(), vec2(560.0f32.min(rect.width() - 40.0), 260.0));
        painter.rect(card, CornerRadius::same(14), pal.chrome, Stroke::new(1.0, pal.chrome_border), StrokeKind::Inside);
        ui.scope_builder(egui::UiBuilder::new().max_rect(card.shrink(24.0)).layout(egui::Layout::top_down(egui::Align::Min)), |ui| {
            ui.label(egui::RichText::new(format!("Cannot open {}", path.file_name().unwrap_or_default().to_string_lossy())).font(icons::semibold(18.0)).color(pal.text));
            ui.add_space(6.0);
            ui.label(egui::RichText::new(&err).color(pal.text_dim));
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if app.folder.len() > 1 {
                    if ui.button("◀  Previous").clicked() {
                        app.navigate(&ctx, -1);
                    }
                    if ui.button("Next  ▶").clicked() {
                        app.navigate(&ctx, 1);
                    }
                }
                if ui.button("Open another file…").clicked() {
                    app.action_open_dialog();
                }
                if crate::imaging::is_project_path(&path) {
                    let cands = crate::project::recovery_candidates(&path);
                    if let Some(c) = cands.first() {
                        if ui.button("Open recovered copy").on_hover_text(format!("A complete copy from an interrupted save was found:\n{}", c.display())).clicked() {
                            let c = c.clone();
                            app.perform(&ctx, Pending::Recover(c, path.clone()));
                        }
                    }
                }
            });
        });
        return;
    }
    crate::dialogs::welcome(app, ui, rect);
}
