//! Screen capture: the whole work area (all monitors), one monitor, or an area
//! chosen on a frozen copy of the screen (with live size and aspect-ratio
//! snapping); then save directly, save as, copy, open in Edit or Quick Share.

use crate::app::*;
use crate::i18n::tr;
use crate::icons;
use crate::imaging;
use crate::winsys;
use crossbeam_channel::Receiver;
use eframe::egui::{self, Align2, Color32, CornerRadius, Id, Order, Pos2, Rect, Stroke, StrokeKind, TextureHandle, ViewportCommand, pos2, vec2};
use image::RgbaImage;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CaptureMode {
    /// All monitors (the virtual screen).
    Whole,
    Monitor(usize),
    /// Capture everything, then let the person pick a rectangle.
    Area,
}

pub enum Stage {
    Idle,
    Capturing { rx: Receiver<Result<(RgbaImage, (i32, i32)), String>>, area: bool, started: f64 },
    Area { full: Arc<RgbaImage>, tex: TextureHandle, drag: Option<(Pos2, Pos2)>, last: Option<Rect>, /// Button of the drag: left = free, right = ratios (red frame), middle = paper sizes (green frame).
        snap: crate::shotnative::Snap,
        /// Moving (8) or resizing by a grab point (0..=7) the finished area: (kind, press point, area at the start).
        adjust: Option<(u8, Pos2, Rect)>,
        /// "Keep ratio" switch: on after a right or middle drag, off after a left drag.
        keep_ratio: bool },
    Result { img: Arc<RgbaImage>, tex: TextureHandle, saved: Option<PathBuf> },
}

pub struct ShotUi {
    pub menu_open: bool,
    pub stage: Stage,
    pub counter: u32,
    pub restore_visible: bool,
    /// Settings: waiting for the keys of the new system-wide shortcut.
    pub recording_hotkey: bool,
    /// Settings: waiting for the keys of the new burst-mode shortcut.
    pub recording_burst_hotkey: bool,
    /// Window position before covering all monitors for the area selection.
    pub saved_geom: Option<(Option<Rect>, bool, bool)>,
    /// `--shot` mode from the desktop right-click menu, started after the first frames.
    pub launch: Option<String>,
    /// Started only to take a screenshot: close the program when it is done.
    pub exit_when_done: bool,
    /// Temporary capture waiting for "Save as…" (removed when the choice ends).
    pub pending_tmp: Option<PathBuf>,
    /// Started only for "Save as…" of a direct capture: close when it is done.
    pub exit_after_save_as: bool,
}

impl Default for ShotUi {
    fn default() -> Self {
        Self { menu_open: false, stage: Stage::Idle, counter: 1, restore_visible: false, recording_hotkey: false, recording_burst_hotkey: false, saved_geom: None, launch: None, exit_when_done: false, pending_tmp: None, exit_after_save_as: false }
    }
}

/// Starts the capture asked for on the command line (`--shot area|whole|monitor|menu`).
fn launch(app: &mut App, ctx: &egui::Context, mode: &str) {
    match mode {
        "area" => start_ex(app, ctx, CaptureMode::Area, true),
        "whole" => start_ex(app, ctx, CaptureMode::Whole, true),
        "monitor" => {
            let i = winsys::cursor_pos().and_then(|(x, y)| winsys::monitor_at(&app.monitors, x, y)).unwrap_or(0);
            start_ex(app, ctx, CaptureMode::Monitor(i), true)
        }
        _ => {
            app.shot.menu_open = true;
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
    }
}

const RATIOS: [(f32, &str); 12] = [
    (1.0, "1:1"),
    (3.0 / 2.0, "3:2"),
    (2.0 / 3.0, "2:3"),
    (4.0 / 3.0, "4:3"),
    (3.0 / 4.0, "3:4"),
    (16.0 / 9.0, "16:9"),
    (9.0 / 16.0, "9:16"),
    (5.0 / 4.0, "5:4"),
    (4.0 / 5.0, "4:5"),
    (16.0 / 10.0, "16:10"),
    (21.0 / 9.0, "21:9"),
    (32.0 / 9.0, "32:9"),
];

pub fn default_folder() -> PathBuf {
    dirs::picture_dir().unwrap_or_else(|| dirs::home_dir().unwrap_or_default()).join("Screenshot")
}

/// Text of the quick-save button: names the folder chosen in Settings,
/// e.g. Save in “Screenshot”.
pub fn save_label(folder: Option<&std::path::Path>) -> String {
    let f = folder.map(|p| p.to_path_buf()).unwrap_or_else(default_folder);
    let name = f.file_name().map(|n| n.to_string_lossy().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| f.display().to_string());
    format!("Save in “{name}”")
}

/// The screenshot keys: straight to the area selection (Space = whole desktop, M = monitor).
pub fn hotkey(app: &mut App, ctx: &egui::Context) {
    if matches!(app.shot.stage, Stage::Idle) {
        app.shot.menu_open = false;
        start_ex(app, ctx, CaptureMode::Area, false);
    }
}

pub fn trigger(app: &mut App, ctx: &egui::Context) {
    if matches!(app.shot.stage, Stage::Idle) {
        app.shot.menu_open = true;
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }
}

fn start(app: &mut App, ctx: &egui::Context, mode: CaptureMode) {
    start_ex(app, ctx, mode, false)
}

/// `force_hide`: hide the window even if the settings say otherwise (started
/// from the desktop menu, the window must never appear in the capture).
fn start_ex(app: &mut App, ctx: &egui::Context, mode: CaptureMode, force_hide: bool) {
    app.shot.menu_open = false;
    // Direct capture in a light helper process: real resolution, frozen screen
    // drawn 1:1, no NinjaSight window in the way.
    let arg = match mode {
        CaptureMode::Whole => "whole".to_string(),
        CaptureMode::Monitor(i) => format!("monitor:{i}"),
        CaptureMode::Area => "area".to_string(),
    };
    if !app.ui_test && crate::shotnative::spawn_capture(&arg) {
        return;
    }
    // Fallback (helper could not be started): capture inside this window.
    let (x, y, w, h) = match mode {
        CaptureMode::Monitor(i) => app.monitors.get(i).map(|m| (m.x, m.y, m.w, m.h)).unwrap_or_else(winsys::virtual_screen),
        _ => winsys::virtual_screen(),
    };
    let delay = app.s.shot.delay_ms.clamp(50, 5000) as u64;
    // The NinjaSight window always stays in the capture (it is never hidden).
    let _ = force_hide;
    let hide = false;
    if hide {
        ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        app.shot.restore_visible = true;
    }
    let (tx, rx) = crossbeam_channel::bounded(1);
    let c = ctx.clone();
    let hdr = app.s.shot.hdr_fix;
    let hdr_k = app.s.shot.hdr_strength;
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(delay));
        let r = winsys::capture(x, y, w, h).map(|img| (if hdr { crate::edit::hdr_fix_strength(&img, hdr_k).apply(&img) } else { img }, (x, y)));
        let _ = tx.send(r);
        c.request_repaint();
    });
    app.shot.stage = Stage::Capturing { rx, area: mode == CaptureMode::Area, started: App::now(ctx) };
}

/// The system-wide shortcut is handled on its own thread, not in a UI frame: while the window is
/// minimised or hidden eframe runs no frame (only `App::logic`), so a capture started from a frame
/// would wait until the window is shown again. `spawn` starts the direct capture; the returned
/// channel only carries the presses it could not start (the window then captures by itself).
pub fn bridge_hotkey(rx: Receiver<()>, ctx: egui::Context, spawn: fn(&str) -> bool) -> Receiver<()> {
    let (tx, ui_rx) = crossbeam_channel::unbounded();
    std::thread::Builder::new()
        .name("hotkey-bridge".into())
        .spawn(move || {
            while rx.recv().is_ok() {
                if spawn("area") {
                    CLOSE_MENU.store(true, std::sync::atomic::Ordering::SeqCst);
                } else {
                    let _ = tx.send(());
                }
                ctx.request_repaint();
            }
        })
        .ok();
    ui_rx
}

/// Set by the shortcut thread: the capture menu, if open, closes on the next frame.
static CLOSE_MENU: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn show_again(app: &mut App, ctx: &egui::Context) {
    if app.shot.restore_visible {
        app.shot.restore_visible = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }
}

fn texture(ctx: &egui::Context, img: &RgbaImage, name: &str) -> TextureHandle {
    // Keep the texture within common GPU limits.
    let max = 4096;
    let shown = if img.width() > max || img.height() > max { imaging::fit_thumbnail(img, max) } else { img.clone() };
    let ci = egui::ColorImage::from_rgba_unmultiplied([shown.width() as usize, shown.height() as usize], shown.as_raw());
    ctx.load_texture(name, ci, egui::TextureOptions::LINEAR)
}

/// Called every frame: advances the capture, draws the menu and the overlays.
pub fn frame(app: &mut App, ctx: &egui::Context) {
    if CLOSE_MENU.swap(false, std::sync::atomic::Ordering::SeqCst) {
        app.shot.menu_open = false;
    }
    // "Save as…" of a direct capture has ended (saved or cancelled).
    if app.shot.pending_tmp.is_some() && !app.picking() {
        if let Some(t) = app.shot.pending_tmp.take() {
            let _ = std::fs::remove_file(t);
        }
        if app.shot.exit_after_save_as && app.doc.is_none() && app.loading.is_none() && app.pending_open.is_none() {
            app.shot.exit_after_save_as = false;
            app.allow_close = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
    }
    if app.shot.launch.is_some() && app.frame_no >= 3 {
        let m = app.shot.launch.take().unwrap_or_default();
        launch(app, ctx, &m);
    }
    // Started only for a screenshot: close when it is saved, copied or discarded.
    if app.shot.exit_when_done && app.shot.launch.is_none() && matches!(app.shot.stage, Stage::Idle) && !app.shot.menu_open {
        if app.pending_open.is_some() || app.doc.is_some() || app.loading.is_some() || app.show_settings {
            app.shot.exit_when_done = false;
        } else {
            app.shot.exit_when_done = false;
            app.allow_close = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
    }
    // Finished captures.
    let mut next: Option<Stage> = None;
    if let Stage::Capturing { rx, area, started } = &app.shot.stage {
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
        match rx.try_recv() {
            Ok(Ok((img, _origin))) => {
                let tex = texture(ctx, &img, "shot-full");
                let img = Arc::new(img);
                next = Some(if *area { Stage::Area { full: img, tex, drag: None, last: None, snap: crate::shotnative::Snap::Free, adjust: None, keep_ratio: false } } else { Stage::Result { img, tex, saved: None } });
            }
            Ok(Err(e)) => {
                next = Some(Stage::Idle);
                app.error(e);
            }
            Err(_) => {
                if App::now(ctx) - started > 15.0 {
                    next = Some(Stage::Idle);
                    app.error("The screen capture timed out.");
                }
            }
        }
    }
    if let Some(s) = next {
        app.shot.stage = s;
        show_again(app, ctx);
        if matches!(app.shot.stage, Stage::Area { .. }) {
            cover_all_monitors(app, ctx);
        }
        if app.s.shot.auto_clipboard {
            if let Stage::Result { img, .. } = &app.shot.stage {
                copy_clipboard(ctx, img);
            }
        }
    }

    if app.shot.menu_open {
        menu(app, ctx);
    }
    match &app.shot.stage {
        Stage::Area { .. } => area_overlay(app, ctx),
        Stage::Result { .. } => result_overlay(app, ctx),
        _ => {}
    }
    if !matches!(app.shot.stage, Stage::Area { .. }) {
        restore_window(app, ctx);
    }
}

/// While choosing an area the window covers every monitor, so the frozen
/// screen is shown at its real size and place.
fn cover_all_monitors(app: &mut App, ctx: &egui::Context) {
    if app.shot.saved_geom.is_some() {
        return;
    }
    let rect = ctx.input(|i| i.viewport().outer_rect);
    app.shot.saved_geom = Some((rect, app.maximized, app.fullscreen));
    let ppp = ctx.input(|i| i.viewport().native_pixels_per_point).unwrap_or(1.0).max(0.5);
    let (x, y, w, h) = winsys::virtual_screen();
    if app.fullscreen {
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
    }
    ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
    ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos2(x as f32 / ppp, y as f32 / ppp)));
    ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(w as f32 / ppp, h as f32 / ppp)));
    ctx.send_viewport_cmd(ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
    ctx.send_viewport_cmd(ViewportCommand::Focus);
}

fn restore_window(app: &mut App, ctx: &egui::Context) {
    let Some((rect, max, fs)) = app.shot.saved_geom.take() else { return };
    if let Some(r) = rect {
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(r.min));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(r.size()));
    }
    if max {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
    }
    if fs {
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
    }
    // Re-apply the normal window level on the next frame.
    app.always_on_top_applied = None;
}

fn menu(app: &mut App, ctx: &egui::Context) {
    let mut open = app.shot.menu_open;
    let mut choice: Option<CaptureMode> = None;
    let mut burst = false;
    let burst_keys = app.s.shot.burst.enabled.then(|| app.s.shot.burst.hotkey.clone());
    let mons = app.monitors.clone();
    egui::Window::new(tr("Screenshot")).order(egui::Order::Foreground)
        .id(Id::unique("shot-menu"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .default_pos(crate::chrome::dialog_area(ctx).center())
        .pivot(Align2::CENTER_CENTER)
        .constrain_to(crate::chrome::dialog_area(ctx))
        .show(ctx, |ui| {
            ui.set_width(360.0);
            ui.label(egui::RichText::new("What do you want to capture?").strong());
            ui.add_space(4.0);
            let w = ui.available_width();
            if ui.add(egui::Button::new("Whole work area (all monitors)").min_size(vec2(w, 32.0))).clicked() {
                choice = Some(CaptureMode::Whole);
            }
            for (i, m) in mons.iter().enumerate() {
                if ui.add(egui::Button::new(m.label(i)).min_size(vec2(w, 32.0))).clicked() {
                    choice = Some(CaptureMode::Monitor(i));
                }
            }
            if ui.add(egui::Button::new(egui::RichText::new("Select an area…").strong()).fill(icons::ACCENT).min_size(vec2(w, 32.0))).clicked() {
                choice = Some(CaptureMode::Area);
            }
            if let Some(keys) = &burst_keys {
                let tip = format!("Choose an area; the screen stays live and every click inside it saves a picture. Click again (or {keys}, Esc) to stop.");
                burst = ui.add(egui::Button::new("Burst screenshot…").min_size(vec2(w, 32.0))).on_hover_text(tip).clicked();
            }
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(format!(
                    "Shortcut: {} (works even when NinjaSight is in the background) · the NinjaSight window stays in the picture",
                    app.s.shot.hotkey,
                ))
                .size(11.5)
                .weak(),
            );
            if ui.link("Screenshot settings…").clicked() {
                app.show_settings = true;
                app.settings_tab = 6;
            }
        });
    app.shot.menu_open = open;
    if let Some(m) = choice {
        start(app, ctx, m);
    }
    if burst {
        // Own process; started again while it runs, it stops the running one.
        app.shot.menu_open = false;
        if !app.ui_test {
            crate::shotnative::spawn_capture("burst");
        }
    }
}

/// Fits the full capture into the window; returns the picture rectangle and the scale (pixels per point).
fn fit_rect(full: &RgbaImage, area: Rect) -> (Rect, f32) {
    let (w, h) = (full.width() as f32, full.height() as f32);
    let k = (area.width() / w).min(area.height() / h);
    let r = Rect::from_center_size(area.center(), vec2(w * k, h * k));
    (r, 1.0 / k)
}

/// Middle-button drag: always the nearest common paper size (portrait or landscape).
fn snap_paper(rect: Rect, px_per_pt: f32, anchor: Pos2, cur: Pos2) -> (Rect, Option<&'static str>) {
    let w = rect.width() * px_per_pt;
    let h = rect.height() * px_per_pt;
    if w < 8.0 || h < 8.0 {
        return (rect, None);
    }
    let (r, name) = crate::shotnative::nearest_paper(w / h);
    let new_h_pt = rect.width() / r;
    let y = if cur.y >= anchor.y { anchor.y } else { anchor.y - new_h_pt };
    (Rect::from_min_size(pos2(rect.min.x, y), vec2(rect.width(), new_h_pt)), Some(name))
}

fn snap(rect: Rect, px_per_pt: f32, anchor: Pos2, cur: Pos2) -> (Rect, Option<&'static str>) {
    let w = rect.width() * px_per_pt;
    let h = rect.height() * px_per_pt;
    if w < 8.0 || h < 8.0 {
        return (rect, None);
    }
    let ratio = w / h;
    let mut best: Option<(f32, &'static str, f32)> = None;
    for (r, name) in RATIOS {
        let d = (ratio - r).abs() / r;
        if d < 0.035 && best.map(|b| d < b.0).unwrap_or(true) {
            best = Some((d, name, r));
        }
    }
    let Some((_, name, r)) = best else { return (rect, None) };
    // Keep the width, adjust the height towards the anchor corner.
    let new_h_pt = rect.width() / r;
    let y = if cur.y >= anchor.y { anchor.y } else { anchor.y - new_h_pt };
    let snapped = Rect::from_min_size(pos2(rect.min.x, y), vec2(rect.width(), new_h_pt));
    (snapped, Some(name))
}

fn area_overlay(app: &mut App, ctx: &egui::Context) {
    let screen = ctx.content_rect();
    let shift = ctx.input(|i| i.modifiers.shift);
    let mut confirm = false;
    let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let mut img_info: Option<(Rect, f32)> = None;
    // Finished area: the buttons sit at its bottom-right and follow it.
    let mut bar_at: Option<Rect> = None;
    // A real, interactive full-window layer (a plain painter layer never receives the mouse).
    let shown = egui::Area::new(Id::unique("shot-area"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .interactable(true)
        .show(ctx, |ui| {
    let Stage::Area { full, tex, drag, last, snap: snap_drag, adjust, keep_ratio } = &mut app.shot.stage else { return };
    let (r, p) = ui.allocate_painter(screen.size(), egui::Sense::click_and_drag());
    p.rect_filled(screen, 0.0, Color32::from_rgb(10, 10, 12));
    let (img_r, px_per_pt) = fit_rect(full, screen);
    img_info = Some((img_r, px_per_pt));
    p.image(tex.id(), img_r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    if r.hovered() || r.dragged() {
        // Blue crosshair like the selection frame (with a dark edge), drawn on top.
        if let Some(m) = ctx.input(|i| i.pointer.hover_pos()) {
            ctx.set_cursor_icon(egui::CursorIcon::None);
            let cp = ctx.layer_painter(egui::LayerId::new(Order::Tooltip, Id::unique("shot-cursor")));
            let blue = Color32::from_rgb(76, 154, 255);
            let edge = Color32::from_black_alpha(200);
            for (a, b) in [(vec2(-15.0, 0.0), vec2(-4.0, 0.0)), (vec2(4.0, 0.0), vec2(15.0, 0.0)), (vec2(0.0, -15.0), vec2(0.0, -4.0)), (vec2(0.0, 4.0), vec2(0.0, 15.0))] {
                cp.line_segment([m + a, m + b], egui::Stroke::new(4.0, edge));
                cp.line_segment([m + a, m + b], egui::Stroke::new(2.0, blue));
            }
            cp.circle_filled(m, 1.6, blue);
        } else {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        }
    }
    let clamp = |q: Pos2| pos2(q.x.clamp(img_r.min.x, img_r.max.x), q.y.clamp(img_r.min.y, img_r.max.y));
    // Left drag = free area; right drag = common ratios (red frame); middle drag = paper sizes (green frame).
    use crate::shotnative::Snap;
    // Finished area: drag inside = move, drag a grab point = resize (left button).
    let to_i = |s: Rect| ((s.min.x - img_r.min.x).round() as i32, (s.min.y - img_r.min.y).round() as i32, (s.max.x - img_r.min.x).round() as i32, (s.max.y - img_r.min.y).round() as i32);
    if r.drag_started_by(egui::PointerButton::Primary) && drag.is_none() {
        if let (Some(sel), Some(o)) = (*last, ctx.input(|i| i.pointer.press_origin())) {
            let oi = ((o.x - img_r.min.x).round() as i32, (o.y - img_r.min.y).round() as i32);
            let k = crate::shotnative::handle_at(to_i(sel), oi, 8).or(if sel.contains(o) { Some(8) } else { None });
            if let Some(k) = k {
                *adjust = Some((k, o, sel));
            }
        }
    }
    if let Some((k, start, r0)) = *adjust {
        if r.dragged_by(egui::PointerButton::Primary) {
            if let Some(cur) = r.interact_pointer_pos().or(ctx.input(|i| i.pointer.latest_pos())) {
                let d = cur - start;
                let bounds = (img_r.width().round() as i32, img_r.height().round() as i32);
                let (x0, y0, x1, y1) = if *keep_ratio {
                    crate::shotnative::adjust_rect_keep(k, to_i(r0), d.x.round() as i32, d.y.round() as i32, bounds, r0.width() / r0.height().max(1.0))
                } else {
                    crate::shotnative::adjust_rect(k, to_i(r0), d.x.round() as i32, d.y.round() as i32, bounds)
                };
                *last = Some(Rect::from_min_max(img_r.min + vec2(x0 as f32, y0 as f32), img_r.min + vec2(x1 as f32, y1 as f32)));
            }
        }
        if r.drag_stopped() || !ctx.input(|i| i.pointer.primary_down()) {
            *adjust = None;
        }
    }
    let adjusting = adjust.is_some();
    for (button, snapping) in [(egui::PointerButton::Primary, Snap::Free), (egui::PointerButton::Secondary, Snap::Ratio), (egui::PointerButton::Middle, Snap::Paper)] {
        if adjusting {
            continue;
        }
        if r.drag_started_by(button) && (drag.is_none() || *snap_drag == snapping) {
            let o = ctx.input(|i| i.pointer.press_origin()).or(r.interact_pointer_pos()).unwrap_or_default();
            *drag = Some((clamp(o), clamp(o)));
            *snap_drag = snapping;
        }
        if r.dragged_by(button) && *snap_drag == snapping {
            if let (Some((a, _)), Some(cur)) = (*drag, r.interact_pointer_pos().or(ctx.input(|i| i.pointer.latest_pos()))) {
                *drag = Some((a, clamp(cur)));
            }
        }
    }
    if r.secondary_clicked() {
        cancel = true;
    }
    let kind_now = if drag.is_some() { *snap_drag } else { Snap::Free };
    let mut label = None;
    let sel = drag.map(|(a, b)| {
        let raw = Rect::from_two_pos(a, b);
        if shift && *snap_drag != Snap::Paper {
            // Shift: square.
            let s = raw.width().min(raw.height());
            let x = if b.x >= a.x { a.x } else { a.x - s };
            let y = if b.y >= a.y { a.y } else { a.y - s };
            label = Some("1:1");
            Rect::from_min_size(pos2(x, y), vec2(s, s))
        } else {
            match *snap_drag {
                Snap::Ratio => {
                    let (sn, name) = snap(raw, px_per_pt, a, b);
                    label = name;
                    sn
                }
                Snap::Paper => {
                    let (sn, name) = snap_paper(raw, px_per_pt, a, b);
                    label = name;
                    sn
                }
                Snap::Free => raw,
            }
        }
    });
    if r.drag_stopped() {
        if let Some(s) = sel {
            let s = s.intersect(img_r);
            if s.width() * px_per_pt >= 4.0 && s.height() * px_per_pt >= 4.0 {
                *last = Some(s);
                // Right (ratios) or middle (paper) drag: keep that ratio by default.
                *keep_ratio = *snap_drag != Snap::Free;
            }
        }
        *drag = None;
    }
    if (r.double_clicked() || ctx.input(|i| i.key_pressed(egui::Key::Enter))) && last.is_some() {
        confirm = true;
    }
    bar_at = if drag.is_none() { *last } else { None };
    let shown = sel.or(*last);
    // Shade everything outside the selection.
    let shade = Color32::from_black_alpha(140);
    match shown {
        Some(s) => {
            let s = s.intersect(img_r);
            for band in [
                Rect::from_min_max(img_r.min, pos2(img_r.max.x, s.min.y)),
                Rect::from_min_max(pos2(img_r.min.x, s.max.y), img_r.max),
                Rect::from_min_max(pos2(img_r.min.x, s.min.y), pos2(s.min.x, s.max.y)),
                Rect::from_min_max(pos2(s.max.x, s.min.y), pos2(img_r.max.x, s.max.y)),
            ] {
                if band.is_positive() {
                    p.rect_filled(band, 0.0, shade);
                }
            }
            let (frame_w, frame_c) = match kind_now {
                Snap::Ratio => (2.0, Color32::from_rgb(235, 52, 52)),
                Snap::Paper => (2.0, Color32::from_rgb(40, 200, 90)),
                Snap::Free => (1.5, icons::ACCENT),
            };
            p.rect_stroke(s, CornerRadius::ZERO, Stroke::new(frame_w, frame_c), StrokeKind::Outside);
            if sel.is_none() {
                // The 8 grab points of the finished area.
                for (hx, hy) in crate::shotnative::handle_points((0, 0, 2, 2)).iter().map(|&(a, b)| (s.min.x + s.width() * a as f32 / 2.0, s.min.y + s.height() * b as f32 / 2.0)) {
                    let hr = Rect::from_center_size(pos2(hx, hy), vec2(9.0, 9.0));
                    p.rect_filled(hr, CornerRadius::same(1), icons::ACCENT);
                    p.rect_filled(hr.shrink(2.0), CornerRadius::ZERO, Color32::WHITE);
                }
            }
            let (pw, ph) = ((s.width() * px_per_pt).round() as u32, (s.height() * px_per_pt).round() as u32);
            let text = match label {
                Some(l) => format!("{pw} × {ph} px   ·   {l}"),
                None => format!("{pw} × {ph} px"),
            };
            let g = p.layout_no_wrap(text, icons::semibold(14.0), Color32::WHITE);
            let mut pos = pos2(s.max.x + 8.0, s.max.y + 8.0);
            if pos.x + g.size().x + 16.0 > screen.max.x {
                pos.x = (s.max.x - g.size().x - 16.0).max(screen.min.x);
            }
            if pos.y + g.size().y + 10.0 > screen.max.y {
                pos.y = (s.min.y - g.size().y - 18.0).max(screen.min.y);
            }
            let br = Rect::from_min_size(pos, g.size() + vec2(16.0, 8.0));
            p.rect_filled(br, CornerRadius::same(6), if kind_now == Snap::Ratio { Color32::from_rgb(200, 40, 40) } else if kind_now == Snap::Paper { Color32::from_rgb(30, 150, 70) } else if label.is_some() { icons::ACCENT } else { Color32::from_black_alpha(190) });
            p.galley(br.min + vec2(8.0, 4.0), g, Color32::WHITE);
            // Ratio guide ticks.
            if let Some(cur) = ctx.input(|i| i.pointer.hover_pos()) {
                p.vline(cur.x, screen.y_range(), Stroke::new(1.0, Color32::from_white_alpha(40)));
                p.hline(screen.x_range(), cur.y, Stroke::new(1.0, Color32::from_white_alpha(40)));
            }
        }
        None => {
            p.rect_filled(img_r, 0.0, Color32::from_black_alpha(60));
        }
    }
    // Hint bar.
    let hint = "Drag = free area · RIGHT drag = 1:1, 3:2, 4:3, 16:9, 32:9… (red frame) · MIDDLE (wheel) drag = paper A4, Letter, Legal… portrait/landscape (green frame) · Shift = square · then drag inside = move, 8 points = resize · Enter or double-click = confirm · Esc or right-click = cancel";
    // Centred on the monitor under the mouse (the window covers every monitor).
    let ppp = ctx.pixels_per_point().max(0.5);
    let (vx, vy, _, _) = winsys::virtual_screen();
    let mon = winsys::cursor_pos()
        .and_then(|(x, y)| winsys::monitor_at(&app.monitors, x, y))
        .and_then(|i| app.monitors.get(i).copied())
        .map(|m| Rect::from_min_size(pos2((m.x - vx) as f32 / ppp, (m.y - vy) as f32 / ppp) + screen.min.to_vec2(), vec2(m.w as f32 / ppp, m.h as f32 / ppp)))
        .filter(|m| m.intersects(screen))
        .unwrap_or(screen);
    let g = p.layout(hint.to_string(), egui::FontId::proportional(12.0), Color32::WHITE, mon.width() - 48.0);
    let mut hb = Rect::from_center_size(pos2(mon.center().x, mon.min.y + 22.0), g.size() + vec2(24.0, 12.0));
    // Kept inside its monitor, not the whole desktop.
    if hb.max.x > mon.max.x {
        hb = hb.translate(vec2(mon.max.x - hb.max.x, 0.0));
    }
    if hb.min.x < mon.min.x {
        hb = hb.translate(vec2(mon.min.x - hb.min.x, 0.0));
    }
    if hb.min.y < mon.min.y {
        hb = hb.translate(vec2(0.0, mon.min.y - hb.min.y));
    }
    p.rect_filled(hb, CornerRadius::same(8), Color32::from_black_alpha(190));
    p.galley(hb.min + vec2(12.0, 6.0), g, Color32::WHITE);
        });
    ctx.move_to_top(shown.response.layer_id);
    if let Some(s) = bar_at {
        // Under the bottom-right corner, or inside it when there is no room below.
        let below = s.max.y + 56.0 < screen.max.y;
        let (anchor, pivot) = if below { (pos2(s.max.x, s.max.y + 10.0), Align2::RIGHT_TOP) } else { (pos2(s.max.x - 10.0, s.max.y - 10.0), Align2::RIGHT_BOTTOM) };
        let anchor = pos2(anchor.x.clamp(screen.min.x + 300.0, screen.max.x - 4.0), anchor.y);
        let bar = egui::Area::new(Id::unique("shot-area-buttons"))
            .order(Order::Foreground)
            .fixed_pos(anchor)
            .pivot(pivot)
            .show(ctx, |ui| {
                crate::chrome::chrome_frame(true).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if let Stage::Area { keep_ratio, .. } = &mut app.shot.stage {
                            ui.checkbox(keep_ratio, "Keep ratio").on_hover_text("The grab points keep the shape of the area (on by default after a right or middle drag)");
                            ui.separator();
                        }
                        if ui.add(egui::Button::new(egui::RichText::new("Use this area").strong().color(Color32::WHITE)).fill(icons::ACCENT).min_size(vec2(150.0, 30.0))).clicked() {
                            confirm = true;
                        }
                        if ui.add(egui::Button::new("Cancel").min_size(vec2(100.0, 30.0))).clicked() {
                            cancel = true;
                        }
                    });
                });
            });
        ctx.move_to_top(bar.response.layer_id);
    }
    if cancel {
        app.shot.stage = Stage::Idle;
        return;
    }
    if confirm {
        if let (Stage::Area { full, last: Some(s), .. }, Some((img_r, px_per_pt))) = (&app.shot.stage, img_info) {
            let x0 = (((s.min.x - img_r.min.x) * px_per_pt).round().max(0.0) as u32).min(full.width().saturating_sub(1));
            let y0 = (((s.min.y - img_r.min.y) * px_per_pt).round().max(0.0) as u32).min(full.height().saturating_sub(1));
            let w = ((s.width() * px_per_pt).round() as u32).max(1).min(full.width() - x0);
            let h = ((s.height() * px_per_pt).round() as u32).max(1).min(full.height() - y0);
            let img = image::imageops::crop_imm(&**full, x0, y0, w, h).to_image();
            let tex = texture(ctx, &img, "shot-result");
            let img = Arc::new(img);
            if app.s.shot.auto_clipboard {
                copy_clipboard(ctx, &img);
            }
            app.shot.stage = Stage::Result { img, tex, saved: None };
        }
    }
}

fn result_overlay(app: &mut App, ctx: &egui::Context) {
    let Stage::Result { img, tex, saved } = &app.shot.stage else { return };
    let (img, tex, saved) = (img.clone(), tex.clone(), saved.clone());
    let screen = ctx.content_rect();
    // Full-window layer that also blocks clicks to the picture behind it.
    let bg = egui::Area::new(Id::unique("shot-result"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .interactable(true)
        .show(ctx, |ui| {
            let (_, p) = ui.allocate_painter(screen.size(), egui::Sense::click());
            p.rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(10, 10, 12, 235));
            let (img_r, _) = fit_rect(&img, Rect::from_min_max(screen.min + vec2(20.0, 70.0), screen.max - vec2(20.0, 20.0)));
            p.rect_filled(img_r.expand(2.0), 0.0, Color32::from_gray(60));
            p.image(tex.id(), img_r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        });
    ctx.move_to_top(bg.response.layer_id);
    let dark = app.dark();
    let mut action = 0;
    egui::Area::new(Id::unique("shot-result-bar"))
        .order(Order::Tooltip)
        .fixed_pos(pos2(screen.center().x, screen.min.y + 12.0))
        .pivot(Align2::CENTER_TOP)
        .show(ctx, |ui| {
            crate::chrome::chrome_frame(dark).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("Screenshot {} × {}", img.width(), img.height())).font(icons::semibold(13.5)));
                    ui.separator();
                    if ui.add(egui::Button::new(egui::RichText::new(save_label(app.s.shot.folder.as_deref())).strong()).fill(icons::ACCENT)).on_hover_text(format!("Saves to {}", app.s.shot.folder.clone().unwrap_or_else(default_folder).display())).clicked() {
                        action = 1;
                    }
                    if ui.button("Save as…").clicked() {
                        action = 2;
                    }
                    if ui.button("Copy to clipboard").clicked() {
                        action = 3;
                    }
                    if ui.button("Open in Edit").clicked() {
                        action = 4;
                    }
                    if ui.button("Send with Quick Share").clicked() {
                        action = 5;
                    }
                    ui.separator();
                    if ui.button("Discard").on_hover_text("Esc").clicked() {
                        action = 6;
                    }
                });
                if let Some(s) = &saved {
                    ui.label(egui::RichText::new(format!("Saved: {}", s.display())).size(11.5).weak());
                }
            });
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        action = 6;
    }
    match action {
        1 => {
            let folder = app.s.shot.folder.clone().unwrap_or_else(default_folder);
            match save_to(app, &img, &folder) {
                Ok(p) => {
                    app.toast_reveal(ctx, format!("Screenshot saved: {}", p.file_name().unwrap_or_default().to_string_lossy()), p.clone());
                    if let Stage::Result { saved, .. } = &mut app.shot.stage {
                        *saved = Some(p);
                    }
                }
                Err(e) => app.error(e),
            }
        }
        2 => {
            let ext = if app.s.shot.png { "png" } else { "jpg" };
            let folder = app.s.shot.folder.clone().unwrap_or_else(default_folder);
            let _ = std::fs::create_dir_all(&folder);
            let start = folder.join(file_name(app, ext));
            let exts: &[&str] = if ext == "png" { &["png", "jpg", "jpeg"] } else { &["jpg", "jpeg", "png"] };
            // Chosen in the image browser; the capture comes back once it is saved.
            let keep = (img.clone(), tex.clone());
            app.shot.stage = Stage::Idle;
            app.pick_save("Save screenshot", start, exts, move |a, c, out| match write(&keep.0, &out, a.s.shot.quality) {
                Ok(()) => {
                    a.toast_reveal(c, "Screenshot saved", out.clone());
                    a.shot.stage = Stage::Result { img: keep.0, tex: keep.1, saved: Some(out) };
                }
                Err(e) => a.error(e),
            });
        }
        3 => {
            copy_clipboard(ctx, &img);
            app.toast(ctx, "Screenshot copied to the clipboard");
        }
        4 => {
            let folder = crate::settings::data_dir().join("screenshots");
            match save_to(app, &img, &folder) {
                Ok(p) => {
                    app.shot.stage = Stage::Idle;
                    app.start_mode = Some(Mode::Annotate);
                    app.pending_open = Some(p);
                }
                Err(e) => app.error(e),
            }
        }
        5 => {
            let path = match &saved {
                Some(s) => Ok(s.clone()),
                None => save_to(app, &img, &app.s.shot.folder.clone().unwrap_or_else(default_folder)),
            };
            match path.and_then(|p| quick_share(&p).map(|_| p)) {
                Ok(p) => {
                    app.toast(ctx, "Quick Share opened with the screenshot");
                    if let Stage::Result { saved, .. } = &mut app.shot.stage {
                        *saved = Some(p);
                    }
                }
                Err(e) => app.error(e),
            }
        }
        6 => app.shot.stage = Stage::Idle,
        _ => {}
    }
}

/// "Save as…" of the direct capture (`--save-shot <file>` or a running window):
/// the capture, kept in a temporary PNG, is saved where the person chooses in
/// the image browser. The temporary file is removed either way.
pub fn save_shot_as(app: &mut App, tmp: PathBuf) {
    let ext = if app.s.shot.png { "png" } else { "jpg" };
    let folder = app.s.shot.folder.clone().unwrap_or_else(default_folder);
    let _ = std::fs::create_dir_all(&folder);
    let start = folder.join(file_name(app, ext));
    let exts: &[&str] = if ext == "png" { &["png", "jpg", "jpeg"] } else { &["jpg", "jpeg", "png"] };
    app.shot.pending_tmp = Some(tmp.clone());
    app.pick_save("Save screenshot", start, exts, move |a, c, out| {
        let r = image::open(&tmp).map_err(|e| e.to_string()).and_then(|i| write(&i.to_rgba8(), &out, a.s.shot.quality));
        match r {
            Ok(()) => a.toast_reveal(c, format!("Screenshot saved: {}", out.file_name().unwrap_or_default().to_string_lossy()), out),
            Err(e) => a.error(e),
        }
    });
}

fn file_name(app: &mut App, ext: &str) -> String {
    let n = app.shot.counter;
    app.shot.counter += 1;
    file_name_with(&app.s.shot, n, ext)
}

pub fn file_name_with(st: &crate::settings::ShotSettings, n: u32, ext: &str) -> String {
    let now = chrono::Local::now();
    let pat = if st.pattern.trim().is_empty() { "Screenshot {date} {time}" } else { st.pattern.as_str() };
    let name = pat
        .replace("{date}", &now.format("%Y-%m-%d").to_string())
        .replace("{time}", &now.format("%H-%M-%S").to_string())
        .replace("{counter}", &format!("{n:03}"));
    let clean: String = name.chars().map(|c| if "\\/:*?\"<>|".contains(c) { '-' } else { c }).collect();
    format!("{clean}.{ext}")
}

/// Saves into `folder` with the name pattern and format of the settings.
pub fn save_into(st: &crate::settings::ShotSettings, img: &RgbaImage, folder: &std::path::Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(folder).map_err(|e| format!("Cannot create {}: {e}", folder.display()))?;
    let ext = if st.png { "png" } else { "jpg" };
    // Encode first, choose the name last: the next capture may be saving into this folder at the same time.
    let bytes = encode(img, Path::new(&format!("x.{ext}")), st.quality)?;
    let out = imaging::unique_path(&folder.join(file_name_with(st, 1, ext)));
    imaging::write_atomic(&out, &bytes)?;
    Ok(out)
}

pub fn write(img: &RgbaImage, out: &std::path::Path, quality: u8) -> Result<(), String> {
    imaging::write_atomic(out, &encode(img, out, quality)?)
}

/// The bytes of `img` in the format `out`'s extension names.
fn encode(img: &RgbaImage, out: &std::path::Path, quality: u8) -> Result<Vec<u8>, String> {
    let png = imaging::ext_of(out) != "jpg" && imaging::ext_of(out) != "jpeg";
    let enc = imaging::EncodeSettings { format: if png { imaging::OutFormat::Png } else { imaging::OutFormat::Jpeg }, jpeg_quality: quality, keep_exif: false, keep_icc: false, ..Default::default() };
    imaging::encode(img, &enc, &Default::default())
}

fn save_to(app: &mut App, img: &RgbaImage, folder: &std::path::Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(folder).map_err(|e| format!("Cannot create {}: {e}", folder.display()))?;
    let ext = if app.s.shot.png { "png" } else { "jpg" };
    let out = imaging::unique_path(&folder.join(file_name(app, ext)));
    write(img, &out, app.s.shot.quality)?;
    Ok(out)
}

pub fn copy_clipboard(ctx: &egui::Context, img: &RgbaImage) {
    let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
    ctx.copy_image(ci);
}

/// Starts Google Quick Share (if installed) with the file to send.
pub fn quick_share(file: &std::path::Path) -> Result<(), String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    for base in [std::env::var_os("ProgramFiles"), std::env::var_os("ProgramFiles(x86)"), std::env::var_os("LOCALAPPDATA")].into_iter().flatten() {
        let b = PathBuf::from(base);
        candidates.push(b.join("Google").join("NearbyShare").join("nearby_share.exe"));
        candidates.push(b.join("Google").join("Quick Share").join("nearby_share.exe"));
        candidates.push(b.join("Samsung").join("Quick Share").join("QuickShare.exe"));
    }
    let Some(exe) = candidates.into_iter().find(|p| p.exists()) else {
        return Err("Quick Share is not installed on this computer.\n\nInstall Google Quick Share for Windows (or Samsung Quick Share), then try again.".into());
    };
    winsys::shell_open(&exe, &format!("\"{}\"", file.display()))
}
