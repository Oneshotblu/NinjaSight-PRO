//! Opening pictures and projects, folder navigation, saving projects,
//! background tasks and automatic recovery.

use crate::app::*;
use crate::imaging;
use crate::services::{self, LoadOutcome};
use crate::settings;
use eframe::egui::{self, ViewportCommand};
use std::path::{Path, PathBuf};

impl App {
    pub fn spawn_task(&mut self, ctx: &egui::Context, label: &str, f: impl FnOnce() -> TaskResult + Send + 'static) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        let c = ctx.clone();
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| TaskResult::Failed("Unexpected internal error.".into()));
            let _ = tx.send(r);
            c.request_repaint();
        });
        self.tasks.push(Task { label: label.to_string(), rx, started: Self::now(ctx) });
    }

    pub fn poll_tasks(&mut self, ctx: &egui::Context) {
        let mut done = Vec::new();
        self.tasks.retain(|t| match t.rx.try_recv() {
            Ok(r) => {
                done.push(r);
                false
            }
            Err(crossbeam_channel::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for r in done {
            match r {
                TaskResult::Done { msg, reveal } => match reveal {
                    Some(p) => {
                        self.thumbs.invalidate(&p);
                        if p.parent() == self.folder_dir.as_deref() {
                            self.refresh_folder_listing();
                        }
                        self.toast_reveal(ctx, msg, p)
                    }
                    None => self.toast(ctx, msg),
                },
                TaskResult::Failed(e) => self.error(e),
                TaskResult::PixelEdit { image, label, map, version } => crate::edit::on_pixel_edit(self, ctx, image, &label, map, version),
                TaskResult::Overwritten { path, bytes, reload } => crate::edit::on_overwritten(self, ctx, path, bytes, reload),
                TaskResult::DoneOpen { msg, path } => {
                    self.toast_reveal(ctx, msg, path.clone());
                    self.pending_open = Some(path);
                }
                TaskResult::ProjectSaved { path, undo_len, then, bytes } => {
                    if let Some(doc) = self.doc.as_mut() {
                        doc.project_path = Some(path.clone());
                        if doc.undo.len() == undo_len {
                            doc.dirty = false;
                        }
                    }
                    self.s.push_recent(&path);
                    self.thumbs.invalidate(&path);
                    self.clear_autosave();
                    self.refresh_folder_listing();
                    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                    self.toast_reveal(ctx, format!("Project saved: {name} ({})", imaging::human_size(bytes as u64)), path);
                    if let Some(p) = then {
                        self.perform(ctx, p);
                    }
                }
            }
        }
    }

    pub fn ensure_egui_font(&mut self, ctx: &egui::Context, family: &str, bold: bool, italic: bool) -> egui::FontFamily {
        let key = format!("ann:{family}:{}:{}", bold as u8, italic as u8);
        if !self.egui_fonts.contains(&key) {
            if let Some(bytes) = crate::fonts::font_bytes(family, bold, italic) {
                ctx.add_font(egui::epaint::text::FontInsert::new(
                    &key,
                    egui::FontData::from_owned((*bytes).clone()),
                    vec![egui::epaint::text::InsertFontFamily {
                        family: egui::FontFamily::Name(key.clone().into()),
                        priority: egui::epaint::text::FontPriority::Highest,
                    }],
                ));
            }
            self.egui_fonts.insert(key.clone());
        }
        egui::FontFamily::Name(key.into())
    }

    pub fn has_unsaved(&self) -> bool {
        self.doc.as_ref().map(|d| d.dirty && (!d.annotations.is_empty() || d.is_project() || !d.meta.asset_resized.is_empty() || d.asset_dirty)).unwrap_or(false)
    }

    /// Runs `p` now, or after asking about unsaved changes.
    pub fn guarded(&mut self, ctx: &egui::Context, p: Pending) {
        if self.has_unsaved() {
            self.confirm = Some(Confirm { then: p });
        } else {
            self.perform(ctx, p);
        }
    }

    pub fn perform(&mut self, ctx: &egui::Context, p: Pending) {
        match p {
            Pending::Open(path) => self.open_path(path),
            Pending::Navigate(i) => {
                if let Some(e) = self.folder.get(i) {
                    let p = e.path.clone();
                    self.open_path(p);
                }
            }
            Pending::Quit => {
                self.clear_autosave();
                self.allow_close = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Pending::Home => {
                self.clear_autosave();
                if let Some(d) = self.doc.as_mut() {
                    d.dirty = false;
                }
                self.reset_doc_state();
                self.doc = None;
                self.tex = None;
                self.current = None;
                self.loading = None;
                self.load_error = None;
                self.mode = Mode::View;
                self.from_browser = false;
            }
            Pending::Recover(pvp, project_path) => {
                self.reset_doc_state();
                self.current = Some(project_path.clone());
                self.loading = Some(project_path.clone());
                self.load_error = None;
                self.loader.request_ext(&pvp, 0, Some(project_path));
            }
        }
    }

    pub fn reset_doc_state(&mut self) {
        self.selection.clear();
        self.drag = None;
        self.draft = None;
        self.editing_text = None;
        self.sprites.clear();
        self.effects.clear();
        self.renaming = None;
        self.marker_next = None;
        self.edit.reset_session();
    }

    pub fn open_path(&mut self, path: PathBuf) {
        let path = std::fs::canonicalize(&path).map(strip_unc).unwrap_or(path);
        self.reset_doc_state();
        self.clear_autosave();
        self.load_error = None;
        if let Some(dir) = path.parent() {
            if self.folder_dir.as_deref() != Some(dir) {
                self.folder_dir = Some(dir.to_path_buf());
                self.folder = services::list_folder(dir, self.s.sort, self.s.sort_desc, self.s.include_projects_in_folder);
                if self.screenshot.is_none() {
                    self.s.last_folder = Some(dir.to_path_buf());
                }
                self.loader.clear_cache();
            } else if !self.folder.iter().any(|e| e.path == path) {
                self.refresh_folder_listing();
            }
        }
        self.current = Some(path.clone());
        let cached = self.loader.take_cached(&path);
        self.bench_opened(&path, cached.is_some());
        if let Some(l) = cached {
            self.install_loaded(l);
            self.loading = None;
            self.after_open();
        } else {
            self.loading = Some(path.clone());
            // Cancel prefetches for pictures around the previous one before the new one is requested.
            self.loader.wide = false;
            let mut w = self.wanted(false);
            if self.loader.is_pending(&path) {
                // Already being prepared as a neighbour: wait for that one (poll_loader) instead of decoding it twice.
                w.insert(0, path.clone());
                self.loader.set_wanted(&w);
            } else {
                self.loader.set_wanted(&w);
                self.loader.request(&path, 0);
            }
        }
    }

    pub fn refresh_folder_listing(&mut self) {
        if let Some(dir) = self.folder_dir.clone() {
            self.folder = services::list_folder(&dir, self.s.sort, self.s.sort_desc, self.s.include_projects_in_folder || self.picking());
        }
    }

    /// Shows a folder in the image browser without opening a picture.
    pub fn browse_folder(&mut self, dir: &Path) {
        let dir = std::fs::canonicalize(dir).map(strip_unc).unwrap_or(dir.to_path_buf());
        if !dir.is_dir() {
            self.error(format!("{} is not a folder.", dir.display()));
            return;
        }
        self.folder = services::list_folder(&dir, self.s.sort, self.s.sort_desc, self.s.include_projects_in_folder || self.picking());
        self.folder_dir = Some(dir.clone());
        self.s.last_folder = Some(dir);
        if !self.picking() {
            self.loader.clear_cache();
        }
        self.browser.selected.clear();
        self.browser.preview = None;
        self.show_browser = true;
        self.browser_tab = 0;
    }

    /// Moves the current file to the Recycle Bin (after the confirmation) and shows the next one.
    pub fn delete_current_file(&mut self, ctx: &egui::Context) {
        let Some(path) = self.current.clone() else { return };
        let idx = self.index();
        match crate::duplicates::recycle(std::slice::from_ref(&path)) {
            Ok(()) => {
                self.thumbs.invalidate(&path);
                self.loader.clear_cache();
                if let Some(d) = self.doc.as_mut() {
                    d.dirty = false;
                }
                self.clear_autosave();
                self.s.recent_files.retain(|p| p != &path);
                self.refresh_folder_listing();
                self.toast(ctx, format!("{} moved to the Recycle Bin", path.file_name().unwrap_or_default().to_string_lossy()));
                if self.folder.is_empty() {
                    self.doc = None;
                    self.tex = None;
                    self.current = None;
                } else {
                    let i = idx.unwrap_or(0).min(self.folder.len() - 1);
                    let next = self.folder[i].path.clone();
                    self.open_path(next);
                }
            }
            Err(e) => self.error(e),
        }
    }

    /// Moves the window to the monitor with the given index (remembered for the next start).
    pub fn move_to_monitor(&mut self, ctx: &egui::Context, i: usize) {
        let Some(m) = self.monitors.get(i).copied() else { return };
        let ppp = ctx.pixels_per_point().max(0.5);
        let was_max = self.maximized;
        let was_fs = self.fullscreen;
        if was_fs {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
            self.fullscreen = false;
        }
        ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
        let size = egui::vec2(m.ww as f32 * 0.8 / ppp, m.wh as f32 * 0.8 / ppp);
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2((m.wx as f32 + m.ww as f32 * 0.1) / ppp, (m.wy as f32 + m.wh as f32 * 0.1) / ppp)));
        if was_max || self.s.window_mode == settings::WindowMode::Overlay {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        }
        if was_fs {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
            self.fullscreen = true;
        }
        self.s.last_monitor = Some(i);
        self.pending_fit = self.view.fit;
        crate::app_frame::start_window_sync(false);
    }

    /// Index of the monitor the window is on now.
    pub fn current_monitor(&self, ctx: &egui::Context) -> Option<usize> {
        let r = ctx.input(|i| i.viewport().outer_rect)?;
        let ppp = ctx.pixels_per_point();
        let c = r.center();
        crate::winsys::monitor_at(&self.monitors, (c.x * ppp) as i32, (c.y * ppp) as i32)
    }

    pub fn open_folder(&mut self, dir: &Path) {
        let dir = std::fs::canonicalize(dir).map(strip_unc).unwrap_or(dir.to_path_buf());
        let list = services::list_folder(&dir, self.s.sort, self.s.sort_desc, self.s.include_projects_in_folder);
        self.folder_dir = Some(dir.clone());
        self.s.last_folder = Some(dir.clone());
        self.folder = list;
        if let Some(first) = self.folder.iter().find(|e| imaging::is_image_path(&e.path)).or(self.folder.first()).map(|e| e.path.clone()) {
            self.open_path(first);
        } else {
            self.error_modal = Some(format!("No supported pictures were found in {}.", dir.display()));
        }
        self.show_browser = true;
        self.browser_tab = 0;
    }

    fn install_loaded(&mut self, l: Box<services::Loaded>) {
        let t = std::time::Instant::now();
        let l = *l;
        if let (Some(old), Some(tex)) = (self.doc.take(), self.tex.take()) {
            if old.path != l.doc.path {
                self.loader.stash(old, tex);
            }
        }
        self.doc = Some(l.doc);
        self.tex = Some(l.tex);
        self.pending_fit = true;
        self.view.fit = true;
        self.bench_installed(t);
    }

    fn after_open(&mut self) {
        let t = std::time::Instant::now();
        self.after_open_inner();
        self.bench_after(t.elapsed());
    }

    fn after_open_inner(&mut self) {
        if let Some(p) = self.current.clone() {
            if self.screenshot.is_none() {
                self.s.push_recent(&p);
            }
        }
        if let Some(doc) = &self.doc {
            if !doc.warnings.is_empty() {
                self.info_modal = Some(("Opened with notes".into(), doc.warnings.join("\n")));
            }
        }
        if let Some(m) = self.start_mode.take() {
            self.mode = m;
        }
        if self.demo_annotations {
            self.demo_annotations = false;
            self.insert_demo_annotations();
        }
        if self.demo_crop_loupe {
            self.demo_crop_loupe = false;
            self.tool = crate::app::Tool::Crop;
            crate::edit::demo_crop_loupe(self);
        }
        self.resize.on_doc_changed(self.doc.as_deref(), &self.s);
        // A new picture: back to the small window; the wide one comes after 2 idle seconds (poll_loader).
        self.loader.wide = false;
        self.loader.last_nav = None;
        let w = self.wanted(false);
        self.loader.set_wanted(&w);
        self.loader.prefetch(&w);
        let keep = self.wanted(true);
        self.loader.trim(&keep);
    }

    pub fn poll_loader(&mut self, ctx: &egui::Context) {
        while let Ok(out) = self.loader.rx.try_recv() {
            match out {
                LoadOutcome::Ok { id, path, loaded, prefetch } => {
                    // A neighbour prepared in the background that is the picture now being waited for.
                    let awaited = prefetch && self.loading.as_ref() == Some(&path);
                    if awaited {
                        self.loader.prefetch_failed(&path);
                    }
                    if prefetch && !awaited {
                        let keep = self.wanted(true);
                        self.loader.store_prefetched(path, loaded, &keep);
                    } else if awaited || Some(id) == self.loader.current {
                        self.install_loaded(loaded);
                        self.loading = None;
                        self.load_error = None;
                        self.after_open();
                        ctx.request_repaint();
                    }
                }
                LoadOutcome::Err { id, path, error, prefetch } => {
                    if prefetch {
                        self.loader.prefetch_failed(&path);
                        // Skipped or failed while it was awaited: load it as the picture asked for.
                        if self.loading.as_ref() == Some(&path) {
                            self.loader.request(&path, 0);
                        }
                    } else if Some(id) == self.loader.current {
                        self.loading = None;
                        self.doc = None;
                        self.tex = None;
                        self.mode = Mode::View;
                        self.start_mode = None;
                        self.load_error = Some((path, error));
                    }
                }
            }
        }
        // Browsing stopped for 2 s: widen to 3 pictures before and after (a repaint is requested for that moment).
        if !self.loader.wide && self.loading.is_none() && self.doc.is_some() {
            let now = Self::now(ctx);
            let rest = *self.loader.last_nav.get_or_insert(now) + 2.0 - now;
            if rest > 0.0 {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(rest));
            } else {
                self.loader.wide = true;
                let w = self.wanted(true);
                self.loader.set_wanted(&w);
                self.loader.prefetch(&w);
            }
        }
    }

    pub fn index(&self) -> Option<usize> {
        let c = self.current.as_ref()?;
        self.folder.iter().position(|e| &e.path == c)
    }

    /// Pictures around the current one, nearest first in the browsing direction:
    /// the small window while browsing (`idle` false), the wide one once idle (also what stays cached).
    fn wanted(&self, idle: bool) -> Vec<PathBuf> {
        let Some(i) = self.index() else { return Vec::new() };
        services::wanted_window(i, self.folder.len(), self.loader.forward, idle).into_iter().map(|k| self.folder[k].path.clone()).collect()
    }

    pub fn navigate(&mut self, ctx: &egui::Context, delta: i64) {
        let n = self.folder.len() as i64;
        if n == 0 {
            return;
        }
        let i = self.index().map(|i| i as i64).unwrap_or(-1);
        let j = if i < 0 { 0 } else { (i + delta).rem_euclid(n) };
        if j == i {
            return;
        }
        self.loader.forward = delta >= 0;
        self.guarded(ctx, Pending::Navigate(j as usize));
    }

    pub fn navigate_to(&mut self, ctx: &egui::Context, idx: usize) {
        if Some(idx) != self.index() {
            self.loader.forward = self.index().is_none_or(|i| idx > i);
            self.guarded(ctx, Pending::Navigate(idx));
        }
    }

    pub fn reload_frame(&mut self, frame: usize) {
        if let Some(p) = self.current.clone() {
            self.loading = Some(p.clone());
            self.loader.request(&p, frame);
        }
    }

    pub fn dialog_dir(&self) -> Option<PathBuf> {
        self.folder_dir.clone().or_else(|| self.s.last_folder.clone())
    }

    /// "Open": the image browser (it replaces the Windows file dialog).
    pub fn action_open_dialog(&mut self) {
        if self.picking() {
            self.browser.pick = None;
        }
        let dir = self.dialog_dir().filter(|d| d.is_dir()).or_else(dirs::picture_dir);
        if let Some(d) = dir {
            if self.folder_dir.as_ref() != Some(&d) {
                self.browse_folder(&d);
            }
        }
        self.show_browser = true;
        self.browser_tab = 0;
    }

    pub fn save_project(&mut self, ctx: &egui::Context, save_as: bool, then: Option<Pending>) {
        self.commit_text_edit();
        let Some(doc) = self.doc.as_mut() else { return };
        let target = if !save_as { doc.project_path.clone() } else { None };
        let path = match target {
            Some(p) => p,
            None => {
                let stem = doc
                    .path
                    .as_ref()
                    .and_then(|p| p.file_stem())
                    .or_else(|| doc.project_path.as_ref().and_then(|p| p.file_stem()))
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "project".into());
                let dir = doc
                    .path
                    .as_ref()
                    .or(doc.project_path.as_ref())
                    .map(|p| crate::settings::output_folder_for(p, &self.s))
                    .unwrap_or_else(|| self.dialog_dir().unwrap_or_default());
                self.pick_save("Save NinjaSight project", dir.join(format!("{stem}.pvp")), &["pvp"], move |app, ctx, mut p| {
                    if !imaging::is_project_path(&p) {
                        p.set_extension("pvp");
                    }
                    app.save_project_to(ctx, p, then);
                });
                return;
            }
        };
        self.save_project_to(ctx, path, then);
    }

    /// Writes the project to `path` (in the background).
    pub fn save_project_to(&mut self, ctx: &egui::Context, path: PathBuf, then: Option<Pending>) {
        let Some(doc) = self.doc.as_mut() else { return };
        let builder = doc.project_builder();
        let undo_len = doc.undo.len();
        let p2 = path.clone();
        self.spawn_task(ctx, "Saving project…", move || match builder().and_then(|b| crate::project::save_atomic(&p2, &b).map(|_| b.len())) {
            Ok(n) => TaskResult::ProjectSaved { path: p2, undo_len, then, bytes: n },
            Err(e) => TaskResult::Failed(format!("The project could not be saved.\n\n{e}")),
        });
    }

    // ------------------------------------------------------------------
    // Automatic recovery
    // ------------------------------------------------------------------

    pub fn autosave_paths() -> (PathBuf, PathBuf, PathBuf) {
        let d = settings::recovery_dir();
        let pid = std::process::id();
        (d.join(format!("autosave-{pid}.pvp")), d.join(format!("autosave-{pid}.json")), d.join(format!("autosave-{pid}.lock")))
    }

    pub fn lock_session(&mut self) {
        let (_, _, lock) = Self::autosave_paths();
        let mut o = std::fs::OpenOptions::new();
        o.create(true).write(true).truncate(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            o.share_mode(0);
        }
        self.autosave_lock = o.open(lock).ok();
    }

    pub fn check_recovery(&mut self) {
        let dir = settings::recovery_dir();
        let Ok(rd) = std::fs::read_dir(&dir) else { return };
        let mut items = Vec::new();
        for e in rd.flatten() {
            let p = e.path();
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
            if !(name.starts_with("autosave-") && name.ends_with(".pvp")) {
                continue;
            }
            let lock = p.with_extension("lock");
            // A lock that can be opened exclusively belongs to a session that is no longer running.
            let mut o = std::fs::OpenOptions::new();
            o.write(true).create(true).truncate(false);
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                o.share_mode(0);
            }
            if o.open(&lock).is_err() {
                continue;
            }
            let side = p.with_extension("json");
            let meta: serde_json::Value = std::fs::read(&side).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            let src = meta.get("source").and_then(|v| v.as_str()).unwrap_or("unsaved picture").to_string();
            let when = meta.get("saved").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let project_path = meta.get("project").and_then(|v| v.as_str()).map(PathBuf::from);
            items.push(RecoveryItem { pvp: p, info: format!("{src}  ({when})"), project_path });
        }
        if !items.is_empty() {
            self.recovery = Some(items);
        }
    }

    pub fn autosave(&mut self, ctx: &egui::Context) {
        if !self.s.auto_recovery || self.screenshot.is_some() {
            return;
        }
        let now = Self::now(ctx);
        if now - self.last_autosave < self.s.recovery_interval_secs.max(5) as f64 {
            return;
        }
        self.last_autosave = now;
        if !self.has_unsaved() || self.drag.is_some() {
            return;
        }
        let Some(doc) = self.doc.as_mut() else { return };
        let builder = doc.project_builder();
        let source = doc.path.as_ref().or(doc.project_path.as_ref()).map(|p| p.display().to_string()).unwrap_or_default();
        let project = doc.project_path.as_ref().map(|p| p.display().to_string());
        std::thread::spawn(move || {
            let (pvp, json, _) = App::autosave_paths();
            if let Ok(b) = builder() {
                if crate::project::save_atomic(&pvp, &b).is_ok() {
                    let meta = serde_json::json!({ "source": source, "project": project, "saved": crate::project::now_iso() });
                    let _ = std::fs::write(json, meta.to_string());
                }
            }
        });
    }

    pub fn clear_autosave(&mut self) {
        let (pvp, json, _) = Self::autosave_paths();
        let _ = std::fs::remove_file(pvp);
        let _ = std::fs::remove_file(json);
    }

    pub fn discard_recovery_file(p: &Path) {
        let _ = std::fs::remove_file(p);
        let _ = std::fs::remove_file(p.with_extension("json"));
        let _ = std::fs::remove_file(p.with_extension("lock"));
    }

    pub fn new_window(&self, path: Option<PathBuf>) {
        let exe = std::env::current_exe().unwrap_or_default();
        let mut cmd = std::process::Command::new(exe);
        if let Some(p) = path {
            cmd.arg(p);
        }
        let _ = cmd.spawn();
    }
}
