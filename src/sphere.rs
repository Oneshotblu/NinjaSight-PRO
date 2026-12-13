//! Spherical view for 180° and 360° pictures (equirectangular panoramas and
//! VR180 photos). The picture is wrapped on the inside of a sphere and seen
//! through a virtual camera: a left drag looks in every direction, the
//! wheel zooms (field of view), 0 resets, Esc leaves the view.
//!
//! The picture is drawn straight from the viewer's GPU tiles as finely divided
//! triangle meshes, so even very large panoramas stay smooth.

use crate::app::App;
use crate::icons;
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Vec2, pos2, vec2};
use std::f32::consts::{FRAC_PI_2, PI};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Span {
    /// Full equirectangular panorama: 360° around, 180° up and down.
    Full360,
    /// Half sphere (VR180): 180° around, 180° up and down. A side-by-side stereo
    /// picture (twice as wide as high) shows its left eye.
    Half180,
}

impl Span {
    pub fn name(self) -> &'static str {
        match self {
            Span::Full360 => "360°",
            Span::Half180 => "180°",
        }
    }
}

pub struct SphereView {
    pub span: Span,
    /// Picture this view belongs to (the view ends when another picture is shown).
    pub path: PathBuf,
    /// Looking direction: yaw (left/right) and pitch (up/down), radians.
    pub yaw: f32,
    pub pitch: f32,
    /// Vertical field of view, degrees.
    pub fov: f32,
    /// Left drag in progress.
    looking: bool,
}

pub const FOV_DEFAULT: f32 = 75.0;
pub const FOV_MIN: f32 = 20.0;
pub const FOV_MAX: f32 = 120.0;

impl SphereView {
    pub fn new(span: Span, path: PathBuf) -> Self {
        Self { span, path, yaw: 0.0, pitch: 0.0, fov: FOV_DEFAULT, looking: false }
    }

    pub fn reset(&mut self) {
        self.yaw = 0.0;
        self.pitch = 0.0;
        self.fov = FOV_DEFAULT;
    }

    /// Turns the view by a mouse movement of `d` points on a canvas `h` points high
    /// (the picture follows the mouse, as if grabbed).
    pub fn look(&mut self, d: Vec2, h: f32) {
        let k = self.fov.to_radians() / h.max(1.0);
        self.yaw -= d.x * k;
        self.pitch += d.y * k;
        self.clamp();
    }

    pub fn zoom(&mut self, factor: f32) {
        self.fov = (self.fov / factor.max(0.01)).clamp(FOV_MIN, FOV_MAX);
    }

    fn clamp(&mut self) {
        self.pitch = self.pitch.clamp(-FRAC_PI_2 + 0.01, FRAC_PI_2 - 0.01);
        match self.span {
            Span::Full360 => {
                // Keep the angle small (it turns round freely).
                if self.yaw > PI {
                    self.yaw -= 2.0 * PI;
                } else if self.yaw < -PI {
                    self.yaw += 2.0 * PI;
                }
            }
            Span::Half180 => self.yaw = self.yaw.clamp(-FRAC_PI_2, FRAC_PI_2),
        }
    }
}

/// Longitude/latitude (radians) of a picture point given as a fraction (u, v)
/// of the part of the picture that is mapped.
pub fn lon_lat(span: Span, u: f32, v: f32) -> (f32, f32) {
    let lon = match span {
        Span::Full360 => (u - 0.5) * 2.0 * PI,
        Span::Half180 => (u - 0.5) * PI,
    };
    (lon, (0.5 - v) * PI)
}

/// Screen position of a direction (lon, lat) for the camera (yaw, pitch, fov)
/// on a canvas of `size` centred at `c`; `None` when behind the camera.
pub fn project(lon: f32, lat: f32, yaw: f32, pitch: f32, fov_deg: f32, c: Pos2, size: Vec2) -> Option<Pos2> {
    // Direction on the sphere: x right, y up, z forward.
    let (x, y, z) = (lat.cos() * lon.sin(), lat.sin(), lat.cos() * lon.cos());
    // Turn by -yaw around the vertical axis…
    let (sy, cy) = yaw.sin_cos();
    let (x1, z1) = (x * cy - z * sy, x * sy + z * cy);
    // …then by -pitch around the horizontal axis.
    let (sp, cp) = pitch.sin_cos();
    let (y2, z2) = (y * cp - z1 * sp, y * sp + z1 * cp);
    if z2 < 0.02 {
        return None;
    }
    let f = (size.y / 2.0) / (fov_deg.to_radians() / 2.0).tan();
    Some(pos2(c.x + f * x1 / z2, c.y - f * y2 / z2))
}

/// The part of the picture (in pixels) that is wrapped on the sphere.
fn mapped_width(span: Span, size: [u32; 2]) -> f32 {
    let (w, h) = (size[0] as f32, size[1] as f32);
    match span {
        // VR180 side by side: two eyes next to each other, the left one is shown.
        Span::Half180 if w / h.max(1.0) >= 1.9 => w / 2.0,
        _ => w,
    }
}

/// Draws the picture as seen from inside the sphere.
pub fn draw(app: &App, painter: &egui::Painter, rect: Rect) {
    let (Some(sv), Some(tex)) = (app.sphere.as_ref(), app.tex.as_ref()) else { return };
    painter.rect_filled(rect, CornerRadius::ZERO, Color32::from_rgb(8, 8, 10));
    let mw = mapped_width(sv.span, tex.size);
    let ih = tex.size[1] as f32;
    // About 3° per mesh step keeps straight lines straight on screen.
    let step_deg = 3.0f32;
    let deg_per_px_x = match sv.span {
        Span::Full360 => 360.0,
        Span::Half180 => 180.0,
    } / mw.max(1.0);
    let deg_per_px_y = 180.0 / ih.max(1.0);
    for (r, t) in &tex.tiles {
        let x0 = r.min.x;
        let x1 = r.max.x.min(mw);
        if x1 <= x0 {
            continue;
        }
        let (y0, y1) = (r.min.y, r.max.y);
        let nx = (((x1 - x0) * deg_per_px_x / step_deg).ceil() as usize).clamp(1, 128);
        let ny = (((y1 - y0) * deg_per_px_y / step_deg).ceil() as usize).clamp(1, 128);
        let mut mesh = egui::Mesh::with_texture(t.id());
        let mut idx: Vec<Option<u32>> = Vec::with_capacity((nx + 1) * (ny + 1));
        for j in 0..=ny {
            let py = y0 + (y1 - y0) * j as f32 / ny as f32;
            for i in 0..=nx {
                let px = x0 + (x1 - x0) * i as f32 / nx as f32;
                let (lon, lat) = lon_lat(sv.span, px / mw, py / ih);
                match project(lon, lat, sv.yaw, sv.pitch, sv.fov, rect.center(), rect.size()) {
                    Some(p) => {
                        let uv = pos2((px - r.min.x) / r.width(), (py - r.min.y) / r.height());
                        idx.push(Some(mesh.vertices.len() as u32));
                        mesh.vertices.push(egui::epaint::Vertex { pos: p, uv, color: Color32::WHITE });
                    }
                    None => idx.push(None),
                }
            }
        }
        let row = nx + 1;
        for j in 0..ny {
            for i in 0..nx {
                let a = idx[j * row + i];
                let b = idx[j * row + i + 1];
                let c = idx[(j + 1) * row + i + 1];
                let d = idx[(j + 1) * row + i];
                if let (Some(a), Some(b), Some(c), Some(d)) = (a, b, c, d) {
                    // Cells far outside the canvas are skipped.
                    let pa = mesh.vertices[a as usize].pos;
                    let pc = mesh.vertices[c as usize].pos;
                    let cell = Rect::from_two_pos(pa, pc).union(Rect::from_two_pos(mesh.vertices[b as usize].pos, mesh.vertices[d as usize].pos));
                    if !cell.intersects(rect) {
                        continue;
                    }
                    mesh.add_triangle(a, b, c);
                    mesh.add_triangle(a, c, d);
                }
            }
        }
        if !mesh.indices.is_empty() {
            painter.add(egui::Shape::mesh(mesh));
        }
    }
    // Discreet note at the top.
    let pal = icons::palette(true);
    // Where the view points (left/right, up/down) and how wide it is.
    let text = format!(
        "{} spherical view  ·  drag = look around  ·  wheel = zoom  ·  0 = reset  ·  Esc = normal view    |    {:+.0}° {:+.0}° · field {:.0}°",
        sv.span.name(),
        sv.yaw.to_degrees(),
        sv.pitch.to_degrees(),
        sv.fov
    );
    let g = painter.layout_no_wrap(text, egui::FontId::proportional(12.5), Color32::WHITE);
    let top = (app.winctl_bottom + 8.0).max(rect.min.y + 12.0);
    let br = Rect::from_center_size(pos2(rect.center().x, top + g.size().y / 2.0 + 5.0), g.size() + vec2(22.0, 10.0));
    painter.rect_filled(br, CornerRadius::same(8), Color32::from_black_alpha(170));
    painter.galley(br.min + vec2(11.0, 5.0), g, pal.text);
}

/// Mouse input of the spherical view (look around, zoom, fullscreen).
pub fn input(app: &mut App, resp: &egui::Response, ctx: &egui::Context) {
    let rect = app.view.canvas;
    let Some(sv) = app.sphere.as_mut() else { return };
    // Left drag looks around (the picture follows the mouse).
    if resp.drag_started_by(egui::PointerButton::Primary) {
        sv.looking = true;
    }
    if sv.looking {
        if resp.dragged_by(egui::PointerButton::Primary) {
            sv.look(resp.drag_delta(), rect.height());
            ctx.request_repaint();
        }
        if resp.drag_stopped() || !ctx.input(|i| i.pointer.primary_down()) {
            sv.looking = false;
        }
    }
    if resp.hovered() {
        let (scroll, zd) = ctx.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        if (zd - 1.0).abs() > 1e-4 {
            sv.zoom(zd);
        } else if scroll.abs() > 0.0 {
            sv.zoom((scroll * 0.0024 * app.s.wheel_sensitivity.clamp(0.1, 5.0)).exp());
        }
        ctx.set_cursor_icon(if sv.looking { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
    }
    if resp.double_clicked_by(egui::PointerButton::Primary) {
        app.toggle_fullscreen(ctx);
    }
}

/// Shows picture `path` in spherical view (opening it first when needed).
pub fn open(app: &mut App, ctx: &egui::Context, path: PathBuf, span: Span) {
    if app.current.as_ref() != Some(&path) {
        if let Some(i) = app.folder.iter().position(|e| e.path == path) {
            app.navigate_to(ctx, i);
        } else {
            app.pending_open = Some(path.clone());
        }
    }
    app.mode = crate::app::Mode::View;
    app.sphere = Some(SphereView::new(span, path));
}

/// Ends the spherical view when another picture is shown or another mode is chosen.
pub fn keep_valid(app: &mut App) {
    let Some(sv) = app.sphere.as_ref() else { return };
    let other_shown = app.loading.is_none() && app.pending_open.is_none() && app.current.as_ref() != Some(&sv.path);
    if other_shown || app.mode != crate::app::Mode::View || (app.doc.is_none() && app.loading.is_none() && app.pending_open.is_none()) {
        app.sphere = None;
    }
}

/// True while the spherical view is drawn instead of the flat picture.
pub fn active(app: &App) -> bool {
    app.sphere.as_ref().map(|sv| app.current.as_ref() == Some(&sv.path) && app.doc.is_some() && app.tex.is_some()).unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Recognising 180° / 360° pictures
// ---------------------------------------------------------------------------

/// Value of an XMP property, written as an attribute (`GPano:X="v"`) or an element (`<GPano:X>v<`).
fn xmp_value<'a>(xmp: &'a str, name: &str) -> Option<&'a str> {
    for pat in [format!("{name}=\""), format!("{name}='")] {
        if let Some(i) = xmp.find(&pat) {
            let rest = &xmp[i + pat.len()..];
            let end = rest.find(['"', '\''])?;
            return Some(rest[..end].trim());
        }
    }
    let pat = format!("<{name}>");
    let i = xmp.find(&pat)?;
    let rest = &xmp[i + pat.len()..];
    Some(rest[..rest.find('<')?].trim())
}

/// "180" or "360" as a separate number in a file name (not part of IMG_0180).
fn name_mentions(name: &str, n: &str) -> bool {
    let b = name.as_bytes();
    let mut from = 0;
    while let Some(i) = name[from..].find(n) {
        let s = from + i;
        let e = s + n.len();
        let before = s == 0 || !b[s - 1].is_ascii_digit();
        let after = e >= b.len() || !b[e].is_ascii_digit();
        if before && after {
            return true;
        }
        from = e;
    }
    false
}

/// What kind of spherical picture the file holds, from the file head (panorama
/// metadata written by 360° cameras, phones and VR180 cameras), the file name
/// and the picture's shape. `dims` = (width, height) when known.
pub fn classify(head: &[u8], name: &str, dims: Option<(u32, u32)>) -> Option<Span> {
    let text = String::from_utf8_lossy(head);
    let name = name.to_ascii_lowercase();
    let aspect = dims.filter(|d| d.1 > 0).map(|(w, h)| w as f32 / h as f32);
    let near = |a: f32| aspect.map(|x| (x - a).abs() / a < 0.02).unwrap_or(false);
    // 1. Panorama metadata (GPano): equirectangular projection.
    if let Some(p) = xmp_value(&text, "GPano:ProjectionType") {
        if p.eq_ignore_ascii_case("equirectangular") {
            let num = |k: &str| xmp_value(&text, k).and_then(|v| v.parse::<f32>().ok());
            let covered = match (num("GPano:CroppedAreaImageWidthPixels"), num("GPano:FullPanoWidthPixels")) {
                (Some(c), Some(f)) if f > 0.0 => c / f,
                _ => match aspect {
                    Some(a) if a >= 1.9 => 1.0,
                    Some(a) if a >= 0.9 => 0.5,
                    _ => 1.0,
                },
            };
            return if covered >= 0.75 {
                Some(Span::Full360)
            } else if covered >= 0.4 {
                Some(Span::Half180)
            } else {
                None
            };
        }
        return None;
    }
    // 2. VR180 / stereo hints without GPano.
    if name.contains("vr180") || (name_mentions(&name, "180") && !name_mentions(&name, "360")) {
        if near(1.0) || near(2.0) || aspect.is_none() {
            return Some(Span::Half180);
        }
    }
    // 3. Exactly twice as wide as high and large: the shape of a 360° panorama.
    if near(2.0) && dims.map(|d| d.0 >= 2000).unwrap_or(false) {
        return Some(Span::Full360);
    }
    if name_mentions(&name, "360") && near(2.0) {
        return Some(Span::Full360);
    }
    None
}

/// Reads the head of a picture file and its size, then classifies it.
pub fn detect(path: &std::path::Path) -> Option<Span> {
    use std::io::Read;
    if crate::imaging::is_project_path(path) {
        return None;
    }
    let mut head = Vec::new();
    std::fs::File::open(path).ok()?.take(1 << 20).read_to_end(&mut head).ok()?;
    let dims = image::ImageReader::new(std::io::Cursor::new(&head)).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok()).or_else(|| {
        image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.into_dimensions().ok()
    });
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    classify(&head, &name, dims)
}

/// Remembers which pictures are 180° / 360°, found in the background.
#[derive(Default)]
pub struct Detector {
    found: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<PathBuf, Option<Span>>>>,
    running: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Detector {
    /// The kind of `path` if already known; otherwise starts looking (a few files at a time).
    pub fn get(&self, ctx: &egui::Context, path: &std::path::Path) -> Option<Span> {
        use std::sync::atomic::Ordering;
        {
            let mut m = self.found.lock().unwrap();
            if let Some(k) = m.get(path) {
                return *k;
            }
            if self.running.load(Ordering::SeqCst) >= 3 {
                return None;
            }
            // Placeholder while it is being read (so it is asked only once).
            m.insert(path.to_path_buf(), None);
        }
        self.running.fetch_add(1, Ordering::SeqCst);
        let (found, running, p, c) = (self.found.clone(), self.running.clone(), path.to_path_buf(), ctx.clone());
        std::thread::spawn(move || {
            let k = std::panic::catch_unwind(|| detect(&p)).ok().flatten();
            found.lock().unwrap().insert(p, k);
            running.fetch_sub(1, Ordering::SeqCst);
            if k.is_some() {
                c.request_repaint();
            }
        });
        None
    }

    /// Known kind only (no reading).
    pub fn known(&self, path: &std::path::Path) -> Option<Span> {
        self.found.lock().unwrap().get(path).copied().flatten()
    }
}

/// Rectangle helper for the self-test: where the middle of the picture lands.
pub fn centre_of_view(span: Span, yaw: f32, pitch: f32, canvas: Rect) -> Option<Pos2> {
    let (lon, lat) = lon_lat(span, 0.5, 0.5);
    project(lon, lat, yaw, pitch, FOV_DEFAULT, canvas.center(), canvas.size())
}
