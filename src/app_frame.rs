//! The per-frame loop: keyboard, drag and drop, window state, layout of the
//! canvas and overlays, settings persistence and the --screenshot option.

use crate::annot::P;
use crate::app::*;
use crate::imaging;
use crate::settings;
use crate::shortcuts::{Action, Keymap};
use eframe::egui::{self, Color32, Rect, Vec2, ViewportCommand};
use std::path::PathBuf;

/// Text put on the Windows clipboard when objects are copied in Edit.
const CLIP_MARK: &str = "NinjaSight objects";

impl App {
    fn handle_keys(&mut self, ctx: &egui::Context) {
        let events = ctx.input(|i| i.events.clone());
        // Only a focused text field counts as typing (a focused button must not swallow Esc).
        let typing = ctx.memory(|m| m.focused()).map(|id| egui::TextEdit::load_state(ctx, id).is_some()).unwrap_or(false) || self.editing_text.is_some();
        for e in events {
            // Ctrl+C / Ctrl+X / Ctrl+V arrive as Copy / Cut / Paste events (not key
            // presses): in Edit they copy, cut and paste the selected objects.
            match &e {
                egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_) if !typing && self.mode == Mode::Annotate && self.recording_shortcut.is_none() && !self.shot.recording_hotkey && !self.shot.recording_burst_hotkey => {
                    match e {
                        egui::Event::Copy | egui::Event::Cut => {
                            let n = self.selection.len();
                            if matches!(e, egui::Event::Cut) { self.cut_selection() } else { self.copy_selection() }
                            if n > 0 {
                                // Windows only reports Ctrl+V when the clipboard holds text,
                                // so a short note goes there too.
                                ctx.copy_text(format!("{CLIP_MARK} ({n} object(s))"));
                            }
                        }
                        egui::Event::Paste(text) => {
                            if text.starts_with(CLIP_MARK) || !self.clipboard.is_empty() && text.trim().is_empty() {
                                self.paste();
                            } else if !text.trim().is_empty() {
                                // Text copied from another program becomes a text note.
                                self.paste_text_note(&text);
                            } else {
                                self.paste();
                            }
                        }
                        _ => {}
                    }
                    continue;
                }
                _ => {}
            }
            let egui::Event::Key { key, pressed: true, modifiers, repeat, .. } = e else { continue };
            if self.shot.recording_hotkey {
                if key != egui::Key::Escape {
                    let combo = crate::shortcuts::combo_text(key, modifiers);
                    let combo = if modifiers.mac_cmd { format!("Win+{combo}") } else { combo };
                    match crate::winsys::Hotkey::parse(&combo) {
                        Some(h) => {
                            self.s.shot.hotkey = combo;
                            crate::winsys::set_hotkey(Some(h));
                        }
                        None => self.error(format!("“{combo}” cannot be used as a system-wide shortcut.")),
                    }
                }
                self.shot.recording_hotkey = false;
                continue;
            }
            if self.shot.recording_burst_hotkey {
                if key != egui::Key::Escape {
                    let combo = crate::shortcuts::combo_text(key, modifiers);
                    let combo = if modifiers.mac_cmd { format!("Win+{combo}") } else { combo };
                    match crate::winsys::Hotkey::parse(&combo) {
                        Some(_) => self.s.shot.burst.hotkey = combo,
                        None => self.error(format!("“{combo}” cannot be used as a system-wide shortcut.")),
                    }
                }
                self.shot.recording_burst_hotkey = false;
                continue;
            }
            if let Some(a) = self.recording_shortcut {
                if key != egui::Key::Escape {
                    let combo = crate::shortcuts::combo_text(key, modifiers);
                    self.s.shortcuts.insert(a.id(), combo);
                    self.keymap = Keymap::build(&self.s.shortcuts);
                }
                self.recording_shortcut = None;
                continue;
            }
            if typing {
                let allowed = (modifiers.ctrl && key == egui::Key::S) || key == egui::Key::Escape;
                if !allowed {
                    continue;
                }
                if key == egui::Key::Escape {
                    if self.editing_text.is_some() {
                        self.commit_text_edit();
                    }
                    ctx.memory_mut(|m| m.stop_text_input());
                    continue;
                }
            }
            // Annotation mode: tool letters and nudging.
            if self.mode == Mode::Annotate && !modifiers.ctrl && !modifiers.alt {
                if !self.selection.is_empty() && matches!(key, egui::Key::ArrowLeft | egui::Key::ArrowRight | egui::Key::ArrowUp | egui::Key::ArrowDown) {
                    let step = if modifiers.shift { 10.0 } else { 1.0 } / (self.view.zoom * ctx.pixels_per_point()).max(0.01);
                    let d = match key {
                        egui::Key::ArrowLeft => P::new(-step, 0.0),
                        egui::Key::ArrowRight => P::new(step, 0.0),
                        egui::Key::ArrowUp => P::new(0.0, -step),
                        _ => P::new(0.0, step),
                    };
                    self.begin_edit();
                    for a in self.selected_mut() {
                        a.translate(d);
                    }
                    continue;
                }
                if !modifiers.shift {
                    if let Some(t) = Tool::ALL.iter().find(|t| t.hotkey() == Some(key)) {
                        self.tool = *t;
                        self.selection.clear();
                        continue;
                    }
                }
            }
            if let Some(a) = self.keymap.lookup(key, modifiers) {
                if repeat && !matches!(a, Action::Next | Action::Prev | Action::ZoomIn | Action::ZoomOut | Action::Undo | Action::Redo) {
                    continue;
                }
                if matches!(a, Action::Duplicate | Action::Group | Action::Ungroup | Action::BringForward | Action::SendBackward | Action::Copy)
                    && self.mode != Mode::Annotate
                {
                    continue;
                }
                self.do_action(ctx, a);
            }
        }
    }

    fn handle_drops(&mut self, ctx: &egui::Context) {
        let (hovered, dropped) = ctx.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.clone()));
        self.drop_hover = hovered;
        let paths: Vec<PathBuf> = dropped.into_iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect();
        if paths.is_empty() {
            return;
        }
        if self.batch.open {
            for p in &paths {
                let r = self.batch.recursive;
                self.batch.add_path(p, r);
            }
            return;
        }
        if self.export.open {
            for p in &paths {
                if imaging::is_openable(p) {
                    self.export.files.push(p.clone());
                }
            }
            return;
        }
        let first = paths[0].clone();
        if first.is_dir() {
            self.pending_folder = Some(first);
        } else if imaging::is_openable(&first) {
            self.guarded(ctx, Pending::Open(first));
        } else {
            self.error(format!("{} is not a supported picture or project.", first.display()));
        }
    }

    fn save_settings_if_changed(&mut self, ctx: &egui::Context) {
        let now = Self::now(ctx);
        if now - self.last_settings_check < 2.0 || self.screenshot.is_some() || self.ui_test {
            return;
        }
        self.last_settings_check = now;
        self.poll_inbox(ctx);
        // Take the screenshot shortcut back once the background helper has released it.
        if self.hotkey_rx.is_some() && !crate::winsys::hotkey_registered() {
            crate::winsys::set_hotkey(crate::winsys::Hotkey::parse(&self.s.shot.hotkey));
        }
        if self.hotkey_rx.is_some() {
            crate::winsys::set_burst_hotkey(self.s.shot.burst_hotkey());
        }
        // Thumbnails of files changed on disk (resized, edited…) are made again.
        if self.s.show_thumbstrip || self.show_browser {
            self.thumbs.refresh_changed();
        }
        let j = serde_json::to_string(&self.s).unwrap_or_default();
        if j != self.saved_settings {
            match self.s.save() {
                Ok(()) => self.settings_error = None,
                Err(e) => {
                    if self.settings_error.as_ref() != Some(&e) {
                        self.error(format!("Your settings could not be saved:\n{e}\n\nCheck the data folder in Settings › General."));
                        self.settings_error = Some(e);
                    }
                }
            }
            self.saved_settings = j;
        }
        // Remember the monitor the window is on.
        if self.monitors.len() > 1 && !self.fullscreen {
            if let Some(i) = self.current_monitor(ctx) {
                if self.s.last_monitor != Some(i) {
                    self.s.last_monitor = Some(i);
                }
            }
        }
    }

    /// Interface zoom: the chosen scale, reduced automatically on small screens
    /// (e.g. 1366 × 768 or 1280 × 720) so every panel still fits.
    fn apply_zoom(&mut self, ctx: &egui::Context) {
        if self.screenshot.is_some() {
            return;
        }
        let native = ctx.input(|i| i.viewport().native_pixels_per_point).unwrap_or(1.0).max(0.5);
        let mut factor = 1.0;
        if self.s.compact_auto {
            let mon = self.current_monitor(ctx).and_then(|i| self.monitors.get(i).copied()).or_else(|| self.monitors.first().copied());
            if let Some(m) = mon {
                let (w, h) = (m.ww as f32 / native, m.wh as f32 / native);
                factor = if h < 660.0 || w < 1100.0 {
                    0.75
                } else if h < 780.0 || w < 1300.0 {
                    0.85
                } else {
                    1.0
                };
            }
        }
        let want = (self.s.ui_scale * factor).clamp(0.6, 2.0);
        if (want - self.zoom_applied).abs() > 0.005 || (ctx.zoom_factor() - want).abs() > 0.005 {
            self.zoom_applied = want;
            ctx.set_zoom_factor(want);
        }
    }

    pub fn chrome_visible(&self) -> bool {
        !self.chrome_hidden
    }

    fn compute_fit_area(&self, rect: Rect) -> Rect {
        let chrome = !self.chrome_hidden;
        let (mut top, mut bottom, mut left, right): (f32, f32, f32, f32) = (16.0, 16.0, 16.0, 16.0);
        if chrome && !self.fullscreen {
            top = 58.0;
            bottom = 76.0;
            if self.s.show_thumbstrip && self.folder.len() > 1 {
                bottom += 88.0;
            }
        }
        if self.mode == Mode::Annotate {
            left = 104.0;
            top = top.max(112.0);
            bottom = bottom.max(76.0);
        }
        let r = Rect::from_min_max(rect.min + egui::vec2(left, top), rect.max - egui::vec2(right, bottom));
        if r.width() < 50.0 || r.height() < 50.0 { rect.shrink(4.0) } else { r }
    }

    fn apply_default_zoom(&mut self, ctx: &egui::Context) {
        let fz = self.fit_zoom();
        let actual = 1.0 / ctx.pixels_per_point();
        let z = match self.s.default_zoom {
            settings::ZoomMode::Fit => fz,
            settings::ZoomMode::FitLarge => fz.min(actual),
            settings::ZoomMode::Actual => actual,
        };
        self.view.zoom = z;
        self.view.target_zoom = z;
        self.view.anchor = None;
        self.view.fit = (z - fz).abs() < 1e-6;
        self.view.pan = self.view.fit_area.center() - self.view.canvas.center();
    }

    /// Window placement check run on a short schedule after start-up and after every
    /// maximize / restore / monitor change (see `sync_window`), not only by the slow guard.
    fn window_sync_tick(&mut self, ctx: &egui::Context) {
        #[cfg(windows)]
        {
            const STEPS: [f32; 4] = [0.15, 0.5, 1.2, 2.5];
            if crate::winsys::main_hwnd() == 0 {
                return;
            }
            let step = {
                let mut s = WIN_SYNC.lock().unwrap();
                let Some(t0) = s.t0 else { return };
                let el = t0.elapsed().as_secs_f32();
                if s.step >= STEPS.len() {
                    s.t0 = None;
                    return;
                }
                if el < STEPS[s.step] {
                    ctx.request_repaint_after(std::time::Duration::from_secs_f32(STEPS[s.step] - el));
                    return;
                }
                s.step += 1;
                s.step
            };
            self.sync_window(ctx, "settle", step == STEPS.len());
        }
        #[cfg(not(windows))]
        let _ = ctx;
    }

    /// No or translucent backdrop (Floating picture, or background opacity below 100 %): the desktop
    /// shows through, so the window must not count as covering a browser behind it (see `apply_transparent_style`).
    fn transparent_mode(&self) -> bool {
        self.s.window_mode == settings::WindowMode::Floating || self.s.bg_opacity.clamp(0.3, 1.0) < 1.0
    }

    /// Gives the main window WS_EX_TRANSPARENT in the transparent modes and takes it away when the
    /// backdrop is opaque: Chromium ignores such a window when it decides that a video behind it is
    /// fully covered (and would stop painting it). Called every frame: winit rewrites the whole
    /// ex-style whenever one of its window flags changes (maximize, always on top, ...), which wipes
    /// the bit, so it is read back every frame (one cheap call) and put right again when it is missing.
    fn apply_transparent_style(&mut self, ctx: &egui::Context) {
        #[cfg(windows)]
        {
            let hwnd = crate::winsys::main_hwnd();
            if hwnd == 0 || self.screenshot.is_some() || self.installer_mode {
                return;
            }
            let transparent = self.transparent_mode();
            if let Some((old, new)) = crate::winsys::apply_main_ex_style(hwnd, transparent) {
                self.ex_fixes += 1;
                let drag = self.drag.is_some() || ctx.input(|i| i.pointer.any_down());
                if drag && !std::mem::replace(&mut self.ex_fix_drag_logged, true) {
                    append_window_diagnostics(&format!(
                        "{} [exfix during drag] exstyle {old:#x} -> {new:#x} transparent {transparent} exfix {}",
                        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
                        self.ex_fixes
                    ));
                }
            }
        }
        #[cfg(not(windows))]
        let _ = ctx;
    }

    /// Makes sure a maximized window's client area is exactly the monitor's work area and agrees
    /// with the interface's own rectangle; if not it is placed there by hand (the target comes from
    /// the work area only, so a second pass finds nothing to do).
    /// Returns true when it moved the window. Writes `window-diagnostics.txt` on a
    /// correction and (with `log`) once when the placement has settled.
    #[cfg(windows)]
    fn sync_window(&mut self, ctx: &egui::Context, why: &str, log: bool) -> bool {
        use crate::winsys::{IRect, WinFix};
        let hwnd = crate::winsys::main_hwnd();
        let Some(g) = crate::winsys::window_geom(hwnd) else { return false };
        let (ppp, inner) = ctx.input(|i| (i.pixels_per_point(), i.viewport().inner_rect));
        let einner = inner.map(|r| IRect { l: (r.min.x * ppp).round() as i32, t: (r.min.y * ppp).round() as i32, r: (r.max.x * ppp).round() as i32, b: (r.max.y * ppp).round() as i32 });
        let want_max = self.maximized && !self.fullscreen;
        let plan = crate::winsys::plan_window_fix(g.window, g.client, g.work, einner, want_max);
        // winit keeps WS_CAPTION on undecorated windows (it hides the caption in WM_NCCALCSIZE).
        // The photo's strip is as tall as the system caption (23 px at 100 %), so on a maximized
        // window the caption bits are removed too, even when the rectangles look right.
        let caption = want_max && g.style & 0x00C0_0000 == 0x00C0_0000;
        let rect = match plan {
            WinFix::Place(r) | WinFix::Resync(r) => Some(r),
            WinFix::Ok if caption => Some(g.window),
            WinFix::Ok => None,
        };
        let mut placed = false;
        if let Some(r) = rect {
            // At most 8 corrections per run: a window that cannot be fixed must not be fought forever.
            let go = {
                let mut s = WIN_SYNC.lock().unwrap();
                let ok = s.placed < 8;
                s.placed += ok as u32;
                ok
            };
            if go {
                placed = crate::winsys::place_window(hwnd, r, caption);
            }
        }
        let log_settled = log && std::mem::take(&mut WIN_SYNC.lock().unwrap().log_settled);
        if placed || log_settled {
            let rc = |r: IRect| format!("{},{} {}x{}", r.l, r.t, r.r - r.l, r.b - r.t);
            let after = crate::winsys::window_geom(hwnd).filter(|_| placed).map(|a| format!(" -> client {} window {}", rc(a.client), rc(a.window))).unwrap_or_default();
            let line = format!(
                "{} [{why}] maximized={} (os {os_max}, zoomed {}) fullscreen={} window {} client {} (origin {},{}) monitor {} work {} dpi {} style {:#x} exstyle {:#x} egui inner {} ppp {:.3} fix {plan:?} strip_caption {caption} transparent {} exfix {}{after}",
                chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
                self.maximized,
                g.zoomed,
                self.fullscreen,
                rc(g.window),
                rc(g.client),
                g.client.l,
                g.client.t,
                rc(g.monitor),
                rc(g.work),
                g.dpi,
                g.style,
                g.ex_style,
                einner.map(rc).unwrap_or_else(|| "?".into()),
                ppp,
                self.transparent_mode(),
                self.ex_fixes,
                os_max = g.style & 0x0100_0000 != 0, // WS_MAXIMIZE
            );
            append_window_diagnostics(&line);
        }
        if placed {
            // Look again (and log the result) without giving the correction budget back.
            let mut s = WIN_SYNC.lock().unwrap();
            (s.t0, s.step, s.log_settled) = (Some(std::time::Instant::now()), 0, true);
        }
        placed
    }

    /// Guards against clicks landing beside the buttons: on some PCs (display
    /// scaling, maximized borderless windows, graphics drivers) the drawing
    /// surface and the window's real client area drift apart after maximizing or
    /// moving between monitors. The real client size and cursor position are read
    /// from Windows and compared with what the interface uses; when they disagree
    /// the window is re-synced (it is told its real size again, or re-maximized).
    fn check_pointer_alignment(&mut self, ctx: &egui::Context) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::{POINT, RECT};
            use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
            use windows_sys::Win32::UI::WindowsAndMessaging::{GetClientRect, GetCursorPos};
            let hwnd = crate::winsys::main_hwnd();
            if hwnd == 0 {
                return;
            }
            // First the window's own placement (client origin, not only size and cursor).
            if self.sync_window(ctx, "periodic", false) {
                self.align_strikes = 0;
                return;
            }
            if self.align_fixes >= 4 {
                return;
            }
            let hwnd = hwnd as windows_sys::Win32::Foundation::HWND;
            let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            let mut pt = POINT { x: 0, y: 0 };
            let ok = unsafe { GetClientRect(hwnd, &mut rc) != 0 && GetCursorPos(&mut pt) != 0 && ScreenToClient(hwnd, &mut pt) != 0 };
            if !ok {
                return;
            }
            let (ppp, screen, hover, native) = ctx.input(|i| (i.pixels_per_point(), i.content_rect(), i.pointer.hover_pos(), i.viewport().native_pixels_per_point.unwrap_or(1.0)));
            let (cw, ch) = ((rc.right - rc.left) as f32, (rc.bottom - rc.top) as f32);
            let size_off = (screen.width() * ppp - cw).abs().max((screen.height() * ppp - ch).abs());
            let ptr_off = hover.map(|h| ((h.x * ppp - pt.x as f32).powi(2) + (h.y * ppp - pt.y as f32).powi(2)).sqrt()).unwrap_or(0.0);
            let inside = pt.x >= 0 && pt.y >= 0 && (pt.x as f32) < cw && (pt.y as f32) < ch;
            let bad = size_off > 3.0 || (inside && hover.is_some() && ptr_off > 4.0 && ctx.input(|i| i.pointer.delta() == Vec2::ZERO));
            self.align_strikes = if bad { self.align_strikes + 1 } else { 0 };
            if self.align_strikes >= 2 {
                self.align_strikes = 0;
                self.align_fixes += 1;
                if self.maximized {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
                    self.align_remax = true;
                } else {
                    ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(cw / native, ch / native)));
                }
            } else if self.align_remax {
                self.align_remax = false;
                ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
            }
        }
        #[cfg(not(windows))]
        let _ = ctx;
    }

    pub(crate) fn apply_window_mode(&mut self, ctx: &egui::Context) {
        if self.screenshot.is_some() || self.installer_mode {
            return;
        }
        if self.s.start_fullscreen {
            self.fullscreen = true;
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
            return;
        }
        // Open on the monitor used last time (if it is still connected).
        let ppp = ctx.input(|i| i.viewport().native_pixels_per_point).unwrap_or(1.0).max(0.5);
        let target = self.s.last_monitor.filter(|i| *i < self.monitors.len()).and_then(|i| self.monitors.get(i).copied());
        let monitor = ctx.input(|i| i.viewport().monitor_size);
        let f = match self.s.window_mode {
            // Floating only drops the backdrop: same fixed window as Overlay.
            settings::WindowMode::Overlay | settings::WindowMode::Floating => None,
            settings::WindowMode::Large => Some(0.85),
            settings::WindowMode::Medium => Some(0.65),
        };
        if let Some(m) = target {
            let k = f.unwrap_or(0.8);
            let size = egui::vec2(m.ww as f32 * k / ppp, m.wh as f32 * k / ppp);
            let pos = egui::pos2((m.wx as f32 + m.ww as f32 * (1.0 - k) / 2.0) / ppp, (m.wy as f32 + m.wh as f32 * (1.0 - k) / 2.0) / ppp);
            ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
            if f.is_none() {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
            }
            return;
        }
        if f.is_none() {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
            return;
        }
        if let (Some(m), Some(f)) = (monitor, f) {
            let size = m * f;
            ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(((m - size) / 2.0).to_pos2()));
        }
    }

    fn screenshot_tick(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot.clone() else { return };
        if self.screenshot_done.load(std::sync::atomic::Ordering::SeqCst) {
            // Diagnostic (NINJASIGHT_IDLE_PROBE=<report file>): after the picture, stay
            // open untouched for 8 s and record every frame drawn and who asked for it.
            if let Some(report) = std::env::var_os("NINJASIGHT_IDLE_PROBE") {
                self.idle_probe_tick(ctx, std::path::PathBuf::from(report));
                return;
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        ctx.request_repaint();
        if self.frame_no >= 120 && !self.screenshot_requested && (self.loading.is_none() || self.frame_no > 600) {
            self.screenshot_requested = true;
            let done = self.screenshot_done.clone();
            ctx.request_screenshot(move |img| {
                let [w, h] = img.size;
                let mut buf = Vec::with_capacity(w * h * 4);
                for c in &img.pixels {
                    let [r, g, b, _a] = c.to_srgba_unmultiplied();
                    buf.extend_from_slice(&[r, g, b, 255]);
                }
                if let Some(im) = image::RgbaImage::from_raw(w as u32, h as u32, buf) {
                    if let Some(parent) = path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let _ = im.save(&path);
                }
                done.store(true, std::sync::atomic::Ordering::SeqCst);
            });
        }
        if self.frame_no > 3000 {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    /// One frame of the idle diagnostic (see `screenshot_tick`).
    fn idle_probe_tick(&mut self, ctx: &egui::Context, report: std::path::PathBuf) {
        let probe = self.idle_probe.get_or_insert_with(|| {
            let finished = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let (f, c) = (finished.clone(), ctx.clone());
            // NINJASIGHT_IDLE_SKIP: quiet seconds first (start-up animations end), then 8 s measured.
            let skip: u64 = std::env::var("NINJASIGHT_IDLE_SKIP").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(skip + 8));
                f.store(true, std::sync::atomic::Ordering::SeqCst);
                c.request_repaint();
            });
            IdleProbe { started: std::time::Instant::now(), frames: 0, causes: Default::default(), finished }
        });
        let skip: f32 = std::env::var("NINJASIGHT_IDLE_SKIP").ok().and_then(|s| s.parse().ok()).unwrap_or(0.0);
        if probe.finished.load(std::sync::atomic::Ordering::SeqCst) {
            let secs = probe.started.elapsed().as_secs_f32() - skip;
            let mut lines = vec![format!("idle frames: {} in {:.1} s ({:.1} per second)", probe.frames, secs, probe.frames as f32 / secs.max(0.1))];
            let mut causes: Vec<_> = probe.causes.iter().collect();
            causes.sort_by(|a, b| b.1.cmp(a.1));
            for (k, n) in causes {
                lines.push(format!("{n:6}  {k}"));
            }
            let _ = std::fs::write(&report, lines.join("\n"));
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        if probe.started.elapsed().as_secs_f32() < skip {
            return;
        }
        probe.frames += 1;
        for c in ctx.repaint_causes() {
            *probe.causes.entry(format!("{c}")).or_insert(0) += 1;
        }
        // Input that reached the window (real mouse over a visible part of it, …).
        for e in ctx.input(|i| i.events.clone()) {
            let kind = format!("{e:?}");
            let kind = kind.split(['(', ' ', '{']).next().unwrap_or("").to_string();
            *probe.causes.entry(format!("event {kind}")).or_insert(0) += 1;
        }
    }
}

/// Schedule of the placement checks (`App::window_sync_tick`).
struct WinSync {
    t0: Option<std::time::Instant>,
    step: usize,
    /// Write a diagnostics line when the checks of this run end (start-up and after a correction).
    log_settled: bool,
    /// Corrections made so far (capped).
    placed: u32,
}

static WIN_SYNC: std::sync::Mutex<WinSync> = std::sync::Mutex::new(WinSync { t0: None, step: 0, log_settled: false, placed: 0 });

/// Starts a run of placement checks (0.15, 0.5, 1.2 and 2.5 s from now); call after a
/// maximize / restore / monitor move. `log`: also record the final state in the diagnostics.
pub fn start_window_sync(log: bool) {
    let mut s = WIN_SYNC.lock().unwrap();
    s.t0 = Some(std::time::Instant::now());
    s.step = 0;
    s.placed = 0;
    s.log_settled |= log;
}

/// Adds one line to `window-diagnostics.txt` in the data folder (the last 49 lines are kept).
#[cfg(windows)]
fn append_window_diagnostics(line: &str) {
    let path = settings::data_dir().join("window-diagnostics.txt");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<&str> = old.lines().collect();
    lines.push(line);
    let keep = lines.len().saturating_sub(49);
    let _ = std::fs::write(&path, lines[keep..].join("\n") + "\n");
}

/// Idle diagnostic state (frames drawn without input, and why).
pub struct IdleProbe {
    started: std::time::Instant,
    frames: u32,
    causes: std::collections::HashMap<String, u32>,
    finished: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        crate::winsys::set_main_window(frame);
        self.bench_begin(ui.ctx());
        self.frame_ui(ui);
        self.bench_end();
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.exit_cleanup();
    }
}

impl App {
    /// One frame of the whole interface (window-independent, also used by the UI self-test).
    pub fn frame_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.frame_no += 1;
        let now = Self::now(&ctx);

        if self.first_frame {
            self.first_frame = false;
            self.apply_window_mode(&ctx);
            start_window_sync(true);
        }
        if let Some(p) = self.pending_open.take() {
            self.guarded(&ctx, Pending::Open(p));
        }
        if let Some(p) = self.pending_folder.take() {
            if self.has_unsaved() {
                self.error("Save or discard the current annotations before opening another folder.");
            } else {
                self.open_folder(&p);
            }
        }

        self.poll_loader(&ctx);
        self.thumbs.poll(&ctx);
        self.poll_tasks(&ctx);
        self.batch.poll();
        self.refresh_texture(&ctx);

        let (fs, os_max, close_req, moved) = ctx.input(|i| {
            let v = i.viewport();
            (v.fullscreen.unwrap_or(false), v.maximized.unwrap_or(false), v.close_requested(), i.pointer.delta() != Vec2::ZERO || !i.events.is_empty())
        });
        if fs != self.fullscreen && self.frame_no > 3 {
            self.fullscreen = fs;
            self.pending_fit = self.view.fit;
        }
        if os_max != self.maximized {
            self.maximized = os_max;
            self.pending_fit = self.view.fit;
            start_window_sync(false);
        }
        if moved {
            self.last_activity = now;
        }
        if close_req && !self.allow_close {
            if self.has_unsaved() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                // Also when the setup asks it to close: come to the front with the question.
                ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
                self.confirm = Some(Confirm { then: Pending::Quit });
            } else {
                self.clear_autosave();
            }
        }
        self.apply_transparent_style(&ctx);
        if self.always_on_top_applied != Some(self.s.always_on_top) && self.screenshot.is_none() {
            self.always_on_top_applied = Some(self.s.always_on_top);
            // winit rewrites the ex-style when it applies this: look again soon, whatever else wakes the interface.
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(if self.s.always_on_top {
                egui::WindowLevel::AlwaysOnTop
            } else {
                egui::WindowLevel::Normal
            }));
        }

        if self.installer_mode {
            crate::dialogs::installer_ui(self, ui);
            self.screenshot_tick(&ctx);
            return;
        }

        self.apply_zoom(&ctx);
        if self.screenshot.is_none() {
            self.window_sync_tick(&ctx);
            if self.frame_no % 30 == 0 {
                self.check_pointer_alignment(&ctx);
            }
        }
        // System-wide screenshot shortcut.
        if self.hotkey_rx.as_ref().map(|rx| rx.try_recv().is_ok()).unwrap_or(false) {
            crate::screenshot::hotkey(self, &ctx);
        }
        self.handle_keys(&ctx);
        self.handle_drops(&ctx);

        // Translucent backdrop over the desktop.
        let full = ui.max_rect();
        // Reference for Edit's thickness / size values: the monitor (falls back to
        // the whole window), never the area left free by toolbars and panels.
        let mon = ctx.input(|i| i.viewport().monitor_size).filter(|m| m.x > 50.0 && m.y > 50.0);
        let ua = mon.unwrap_or(full.size());
        if self.view.unit_area == egui::Vec2::ZERO || mon.is_some() {
            self.view.unit_area = ua;
        }
        let mut bg = self.s.bg_color;
        let mut alpha = self.s.bg_opacity.clamp(0.3, 1.0);
        if self.fullscreen && self.s.fullscreen_black {
            bg = [0, 0, 0];
            alpha = 1.0;
        }
        if self.screenshot.is_some() {
            alpha = 1.0;
        }
        // Floating picture: no backdrop, so the desktop (and any video) stays visible.
        if !(self.s.window_mode == settings::WindowMode::Floating && !self.fullscreen && self.doc.is_some() && self.screenshot.is_none()) {
            ui.painter().rect_filled(full, 0.0, Color32::from_rgba_unmultiplied(bg[0], bg[1], bg[2], (alpha * 255.0) as u8));
        }

        if self.mode != Mode::Annotate || self.doc.is_none() {
            self.clone_props = None;
        }
        let dups = self.dups.open;
        if dups {
            // Duplicate finder: search on the left, results on the right, comparison in the middle.
            crate::dup_ui::panels(self, ui);
        } else {
            if self.mode == Mode::Resize && self.doc.is_some() {
                crate::dialogs::resize_panel(self, ui);
            }
            if self.mode == Mode::Annotate && self.s.show_adjust_panel && self.doc.is_some() {
                crate::edit::panel(self, ui);
            }
            if self.mode == Mode::Annotate && self.s.show_objects_panel && self.doc.is_some() {
                crate::annot_ui::objects_panel(self, ui);
            }
        }

        if dups {
            egui::CentralPanel::no_frame().show(ui, |ui| crate::dup_ui::compare_grid(self, ui));
        } else { egui::CentralPanel::no_frame().show(ui, |ui| {
            let rect = ui.max_rect();
            let changed = rect != self.view.canvas;
            self.view.canvas = rect;
            let fa = self.compute_fit_area(rect);
            let fa_changed = fa != self.view.fit_area;
            self.view.fit_area = fa;
            if (changed || fa_changed) && self.view.fit {
                let z = self.fit_zoom();
                self.view.zoom = z;
                self.view.target_zoom = z;
            }
            if self.pending_fit && self.doc.is_some() {
                self.pending_fit = false;
                if self.view.fit {
                    self.apply_default_zoom(&ctx);
                }
            }
            self.animate_view(&ctx);
            crate::canvas::canvas(self, ui);
        }); }

        crate::chrome::overlays(self, &ctx);
        if self.mode == Mode::Annotate && self.doc.is_some() && !self.dups.open {
            crate::annot_ui::toolbars(self, &ctx);
        }
        crate::slides::show(self, &ctx);
        crate::edit::histogram_window(self, &ctx);
        crate::edit::modals(self, &ctx);
        crate::duplicates::window(self, &ctx);
        crate::print::window(self, &ctx);
        crate::updates::tick(self, &ctx);
        crate::updates::window(self, &ctx);
        crate::dialogs::windows(self, &ctx);
        crate::chrome::edge_resize(self, &ctx);

        self.autosave(&ctx);
        self.save_settings_if_changed(&ctx);
        self.screenshot_tick(&ctx);
        if self.loading.is_some() || !self.tasks.is_empty() || self.batch.is_running() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if self.s.toolbar_autohide && now - self.last_activity < self.s.autohide_secs as f64 + 1.0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    pub fn exit_cleanup(&mut self) {
        if self.screenshot.is_none() && !self.installer_mode && !self.ui_test {
            let _ = self.s.save();
            let unsaved = self.has_unsaved();
            if !unsaved {
                self.clear_autosave();
            }
            let (_, _, lock) = Self::autosave_paths();
            self.autosave_lock = None;
            if !unsaved {
                let _ = std::fs::remove_file(lock);
            }
        }
    }
}
