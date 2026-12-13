//! The image browser: folder navigation (drives, sub-folders, path), thumbnails,
//! a resizable preview pane, multi-selection and slide windows.

use crate::app::*;
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::imaging;
use crate::settings::SortMode;
use crossbeam_channel::Receiver;
use eframe::egui::{self, Align2, Color32, CornerRadius, Pos2, Rect, Stroke, StrokeKind, TextureHandle, pos2, vec2};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const MAX_SLIDES: usize = 20;

/// What the image browser is asked to choose (it replaces the Windows file dialogs).
pub enum PickKind {
    /// One or several files; `exts` empty = every picture and project.
    Open { multi: bool, exts: Vec<String> },
    /// A folder (the one shown).
    Folder,
    /// A new file name in the folder shown (`exts`: allowed extensions, first = default).
    Save { exts: Vec<String> },
}

pub type PickDone = Box<dyn FnOnce(&mut App, &egui::Context, Vec<PathBuf>)>;

pub struct PickRequest {
    pub title: String,
    pub kind: PickKind,
    on_done: Option<PickDone>,
    /// Viewer folder before the browser was used for choosing (put back afterwards).
    restore: Option<(Option<PathBuf>, Vec<crate::services::Entry>, Option<PathBuf>, bool, usize)>,
    /// Save: the file name being typed (without folder).
    pub name: String,
    /// Save: the file exists, the next click on Save replaces it.
    confirm_replace: Option<PathBuf>,
    /// Open: files chosen so far.
    picked: Vec<PathBuf>,
}

impl PickRequest {
    fn accepts(&self, p: &Path) -> bool {
        let exts = match &self.kind {
            PickKind::Open { exts, .. } | PickKind::Save { exts } => exts,
            PickKind::Folder => return true,
        };
        exts.is_empty() || exts.iter().any(|e| e.eq_ignore_ascii_case(&imaging::ext_of(p)))
    }
}

impl App {
    /// Opens the image browser to choose files, a folder or a file name to save;
    /// `done` runs with the choice (never with an empty list; nothing on Cancel).
    pub fn pick(&mut self, title: &str, kind: PickKind, start: Option<PathBuf>, done: impl FnOnce(&mut App, &egui::Context, Vec<PathBuf>) + 'static) {
        let restore = match &self.browser.pick {
            Some(old) => old.restore.clone(),
            None => Some((self.folder_dir.clone(), self.folder.clone(), self.s.last_folder.clone(), self.show_browser, self.browser_tab)),
        };
        let name = match &kind {
            PickKind::Save { .. } => start.as_ref().filter(|p| !p.is_dir()).and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            _ => String::new(),
        };
        self.browser.pick = Some(PickRequest { title: title.to_string(), kind, on_done: Some(Box::new(done)), restore, name, confirm_replace: None, picked: Vec::new() });
        self.browser.selected.clear();
        let dir = start
            .map(|p| if p.is_dir() { p } else { p.parent().map(Path::to_path_buf).unwrap_or_default() })
            .filter(|d| d.is_dir())
            .or_else(|| self.dialog_dir().filter(|d| d.is_dir()))
            .or_else(dirs::picture_dir);
        if let Some(d) = dir {
            self.browse_folder(&d);
        }
        self.show_browser = true;
        self.browser_tab = 0;
        self.browser.was_open = false;
    }

    /// Image-picking shortcut: one picture or project.
    pub fn pick_image(&mut self, title: &str, done: impl FnOnce(&mut App, &egui::Context, PathBuf) + 'static) {
        self.pick(title, PickKind::Open { multi: false, exts: vec![] }, None, move |a, c, v| {
            if let Some(p) = v.into_iter().next() {
                done(a, c, p)
            }
        });
    }

    /// Folder-picking shortcut.
    pub fn pick_folder(&mut self, title: &str, start: Option<PathBuf>, done: impl FnOnce(&mut App, &egui::Context, PathBuf) + 'static) {
        self.pick(title, PickKind::Folder, start, move |a, c, v| {
            if let Some(p) = v.into_iter().next() {
                done(a, c, p)
            }
        });
    }

    /// Save-as shortcut: `start` = suggested folder + file name.
    pub fn pick_save(&mut self, title: &str, start: PathBuf, exts: &[&str], done: impl FnOnce(&mut App, &egui::Context, PathBuf) + 'static) {
        let exts = exts.iter().map(|e| e.to_string()).collect();
        self.pick(title, PickKind::Save { exts }, Some(start), move |a, c, v| {
            if let Some(p) = v.into_iter().next() {
                done(a, c, p)
            }
        });
    }

    /// Ends a choice: puts the viewer's folder back and runs the callback.
    pub fn finish_pick(&mut self, ctx: &egui::Context, result: Option<Vec<PathBuf>>) {
        let Some(mut req) = self.browser.pick.take() else { return };
        if let Some((dir, folder, last, show, tab)) = req.restore.take() {
            // Only when a picture is open: its arrows keep following its own folder.
            if self.current.is_some() || dir.is_some() {
                self.folder_dir = dir;
                self.folder = folder;
            }
            if let Some(chosen) = result.as_ref().and_then(|v| v.first()) {
                let d = if chosen.is_dir() { Some(chosen.clone()) } else { chosen.parent().map(Path::to_path_buf) };
                self.s.last_folder = d.or(last);
            } else {
                self.s.last_folder = last;
            }
            self.show_browser = show;
            self.browser_tab = tab;
        } else {
            self.show_browser = false;
        }
        self.browser.selected.clear();
        self.browser.preview = None;
        self.browser.subfolders_of = None;
        self.browser.path_of = None;
        if let (Some(v), Some(f)) = (result, req.on_done.take()) {
            if !v.is_empty() {
                f(self, ctx, v);
            }
        }
    }

    pub fn picking(&self) -> bool {
        self.browser.pick.is_some()
    }
}

#[derive(Default)]
pub struct BrowserUi {
    /// A choice asked by another part of the program (file, folder or save name).
    pub pick: Option<PickRequest>,
    /// Ctrl-click selection.
    pub selected: HashSet<PathBuf>,
    /// Picture shown in the preview pane.
    pub preview: Option<PathBuf>,
    preview_tex: Option<(PathBuf, TextureHandle, [u32; 2], (u64, Option<std::time::SystemTime>))>,
    preview_rx: Option<(PathBuf, Receiver<Option<egui::ColorImage>>)>,
    /// A preview that could not be made (file and its size/date): not tried again
    /// until the file changes (before, it was retried on every frame).
    preview_failed: Option<(PathBuf, (u64, Option<std::time::SystemTime>))>,
    subfolders: Vec<(PathBuf, String)>,
    subfolders_of: Option<PathBuf>,
    drives: Vec<PathBuf>,
    pub path_text: String,
    path_of: Option<PathBuf>,
    pub thumb: f32,
    pub show_nav: bool,
    pub show_preview: bool,
    pub last_click: Option<(PathBuf, f64)>,
    /// The window was open in the previous frame (to notice re-opening).
    pub was_open: bool,
    last_check: f64,
    dir_stamp: Option<std::time::SystemTime>,
    /// Folder list and preview widths as fractions of the window width.
    nav_frac: f32,
    preview_frac: f32,
    last_total_w: f32,
}

impl BrowserUi {
    /// The preview of `path` could not be made and is not being retried (test).
    pub fn preview_given_up(&self, path: &Path) -> bool {
        self.preview_failed.as_ref().map(|(p, _)| p == path).unwrap_or(false) && self.preview_rx.is_none()
    }

    fn refresh(&mut self, dir: Option<&Path>) {
        if self.drives.is_empty() {
            for c in b'A'..=b'Z' {
                let p = PathBuf::from(format!("{}:\\", c as char));
                if p.is_dir() {
                    self.drives.push(p);
                }
            }
        }
        if self.subfolders_of.as_deref() != dir {
            self.subfolders.clear();
            if let Some(d) = dir {
                if let Ok(rd) = std::fs::read_dir(d) {
                    let mut v: Vec<(PathBuf, String)> = rd
                        .flatten()
                        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
                        .map(|e| (e.path(), e.file_name().to_string_lossy().to_string()))
                        .filter(|(_, n)| !n.starts_with('.') && !n.starts_with('$'))
                        .collect();
                    v.sort_by_key(|(_, n)| n.to_lowercase());
                    self.subfolders = v;
                }
            }
            self.subfolders_of = dir.map(|d| d.to_path_buf());
        }
        if self.path_of.as_deref() != dir {
            self.path_text = dir.map(|d| d.display().to_string()).unwrap_or_default();
            self.path_of = dir.map(|d| d.to_path_buf());
        }
    }

    fn request_preview(&mut self, path: &Path, ctx: &egui::Context) {
        let stamp = crate::services::file_stamp(path);
        if self.preview_tex.as_ref().map(|(p, _, _, s)| p == path && *s == stamp).unwrap_or(false)
            || self.preview_rx.as_ref().map(|(p, _)| p == path).unwrap_or(false)
            || self.preview_failed.as_ref().map(|(p, s)| p == path && *s == stamp).unwrap_or(false)
        {
            return;
        }
        let (tx, rx) = crossbeam_channel::bounded(1);
        let p = path.to_path_buf();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(|| imaging::make_thumbnail(&p, 1200).ok()).ok().flatten();
            let ci = r.map(|img| egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()));
            let _ = tx.send(ci);
            c.request_repaint();
        });
        self.preview_rx = Some((path.to_path_buf(), rx));
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some((p, rx)) = &self.preview_rx {
            if let Ok(r) = rx.try_recv() {
                if let Some(ci) = r {
                    let size = [ci.size[0] as u32, ci.size[1] as u32];
                    let t = ctx.load_texture("browser-preview", ci, egui::TextureOptions::LINEAR);
                    self.preview_tex = Some((p.clone(), t, size, crate::services::file_stamp(p)));
                } else {
                    self.preview_failed = Some((p.clone(), crate::services::file_stamp(p)));
                }
                self.preview_rx = None;
            }
        }
    }
}

enum Act {
    Open(PathBuf, bool),
    Browse(PathBuf),
    Slide(PathBuf),
    Slides(Vec<PathBuf>),
}

pub fn window(app: &mut App, ctx: &egui::Context) {
    let mut open = app.show_browser;
    let area = crate::chrome::dialog_area(ctx);
    if app.browser.thumb < 60.0 {
        app.browser.thumb = 150.0;
        app.browser.show_nav = true;
        app.browser.show_preview = true;
    }
    app.browser.poll(ctx);
    // Re-opened, or every 2 seconds: pick up files that were resized, edited or added.
    let now = App::now(ctx);
    let reopened = !app.browser.was_open;
    app.browser.was_open = true;
    if reopened || now - app.browser.last_check > 2.0 {
        app.browser.last_check = now;
        let dir_stamp = app.folder_dir.as_ref().and_then(|d| std::fs::metadata(d).ok()).and_then(|m| m.modified().ok());
        if reopened || dir_stamp != app.browser.dir_stamp {
            if !reopened || app.folder_dir.is_some() {
                app.refresh_folder_listing();
            }
            app.browser.dir_stamp = dir_stamp;
        }
        if app.thumbs.refresh_changed() > 0 || reopened {
            app.browser.preview_tex = None;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(2));
    }
    let dir = app.folder_dir.clone();
    app.browser.refresh(dir.as_deref());
    if app.browser.nav_frac <= 0.0 {
        app.browser.nav_frac = 0.16;
        app.browser.preview_frac = 0.28;
    }
    let mut acts: Vec<Act> = Vec::new();
    let mut close = false;
    let mut pick_result: Option<Option<Vec<PathBuf>>> = None;
    let title = match &app.browser.pick {
        Some(r) => format!("{}  —  {}", tr("Image browser"), r.title),
        None => tr("Image browser").to_string(),
    };
    egui::Window::new(title).id(egui::Id::unique("image-browser-window")).order(egui::Order::Foreground)
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_size(vec2((area.width() * 0.86).min(1300.0), (area.height() * 0.86).min(860.0)))
        .default_pos(area.center())
        .pivot(Align2::CENTER_CENTER)
        .movable(true)
        .constrain_to(area)
        .show(ctx, |ui| {
            top_bar(app, ui, &mut acts);
            ui.separator();
            if app.browser.pick.is_some() {
                egui::Panel::bottom("browser-pick-bar").show(ui, |ui| {
                    ui.add_space(6.0);
                    if let Some(r) = pick_bar(app, ui, ctx) {
                        pick_result = Some(r);
                    }
                    ui.add_space(2.0);
                });
            }
            // The folder list and the preview keep their share of the width when the
            // window is resized (they can still be dragged to another size).
            let total_w = ui.available_width().max(1.0);
            let resized = app.browser.last_total_w > 0.0 && (total_w - app.browser.last_total_w).abs() > 0.5;
            app.browser.last_total_w = total_w;
            if app.browser.show_nav && app.browser_tab == 0 {
                let w = (app.browser.nav_frac * total_w).max(120.0);
                let panel = egui::Panel::left("browser-nav").min_size(120.0);
                let panel = if resized { panel.exact_size(w) } else { panel.resizable(true).default_size(w) };
                let r = panel.show(ui, |ui| {
                    nav_pane(app, ui, &mut acts);
                });
                if !resized {
                    app.browser.nav_frac = (r.response.rect.width() / total_w).clamp(0.06, 0.45);
                }
            }
            if app.browser.show_preview {
                let w = (app.browser.preview_frac * total_w).max(160.0);
                let panel = egui::Panel::right("browser-preview").min_size(160.0);
                let panel = if resized { panel.exact_size(w) } else { panel.resizable(true).default_size(w) };
                let r = panel.show(ui, |ui| {
                    preview_pane(app, ui, ctx, &mut acts);
                });
                if !resized {
                    app.browser.preview_frac = (r.response.rect.width() / total_w).clamp(0.1, 0.7);
                }
            }
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let mut entries: Vec<(PathBuf, String, u64)> = match app.browser_tab {
                    0 => app.folder.iter().map(|e| (e.path.clone(), e.name.clone(), e.size)).collect(),
                    1 | 2 => {
                        let list = if app.browser_tab == 1 { app.s.recent_files.clone() } else { app.s.recent_projects.clone() };
                        list.into_iter()
                            .filter(|p| p.exists())
                            .map(|p| {
                                let n = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                                let s = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                                (p, n, s)
                            })
                            .collect()
                    }
                    _ => Vec::new(),
                };
                if let Some(r) = &app.browser.pick {
                    entries.retain(|(p, _, _)| r.accepts(p));
                }
                if app.browser_tab == 3 {
                    favorites(app, ui, &mut acts);
                } else {
                    if app.browser_tab == 0 {
                        if let Some(d) = &app.folder_dir {
                            let n = if app.browser.pick.is_some() { entries.len() } else { app.folder.len() };
                            ui.label(egui::RichText::new(format!("{}  ·  {n} file(s)", d.display())).weak());
                        } else {
                            ui.label(egui::RichText::new("Choose a drive or folder on the left, or type a path above.").weak());
                        }
                    } else if entries.is_empty() {
                        ui.label(egui::RichText::new("Nothing here yet.").weak());
                    }
                    grid(app, ui, ctx, &entries, &mut acts, &mut close);
                }
            });
        });
    app.show_browser = open && !close;
    if app.browser.pick.is_some() {
        // Choosing for another window: stay above it.
        ctx.move_to_top(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("image-browser-window")));
        // Closed with ✕ = Cancel.
        if !open && pick_result.is_none() {
            pick_result = Some(None);
        }
        if let Some(r) = pick_result {
            app.finish_pick(ctx, r);
            return;
        }
        for a in acts {
            match a {
                Act::Browse(d) => app.browse_folder(&d),
                Act::Open(p, confirm) => pick_click(app, p, confirm, ctx),
                _ => {}
            }
        }
        return;
    }
    for a in acts {
        match a {
            Act::Open(p, then_close) => {
                app.browser.preview = Some(p.clone());
                app.pending_open = Some(p);
                if then_close {
                    app.show_browser = false;
                    app.from_browser = true;
                }
            }
            Act::Browse(d) => app.browse_folder(&d),
            Act::Slide(p) => app.slides.add(&p, ctx),
            Act::Slides(v) => crate::slides::open_many(app, ctx, v),
        }
    }
}

/// A click (or double-click = `confirm`) on a file while choosing.
fn pick_click(app: &mut App, p: PathBuf, confirm: bool, ctx: &egui::Context) {
    app.browser.preview = Some(p.clone());
    let ctrl = ctx.input(|i| i.modifiers.ctrl);
    let Some(req) = app.browser.pick.as_mut() else { return };
    match &req.kind {
        PickKind::Open { multi, .. } => {
            let multi = *multi;
            if confirm {
                let mut v: Vec<PathBuf> = if multi { app.folder.iter().map(|e| e.path.clone()).filter(|q| app.browser.selected.contains(q)).collect() } else { vec![] };
                if !v.contains(&p) {
                    v.push(p);
                }
                app.finish_pick(ctx, Some(v));
            } else if !(multi && ctrl) {
                app.browser.selected.clear();
                app.browser.selected.insert(p);
            }
        }
        PickKind::Save { .. } => {
            req.name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            req.confirm_replace = None;
        }
        PickKind::Folder => {}
    }
}

/// Bottom bar while choosing: what is chosen, file name (save), OK / Cancel.
/// Returns Some(result) when the choice ends (Some(None) = cancelled).
fn pick_bar(app: &mut App, ui: &mut egui::Ui, ctx: &egui::Context) -> Option<Option<Vec<PathBuf>>> {
    let pal = icons::palette(app.dark());
    let dir = app.folder_dir.clone();
    let ordered: Vec<PathBuf> = {
        let mut v: Vec<PathBuf> = app.folder.iter().map(|e| e.path.clone()).filter(|q| app.browser.selected.contains(q)).collect();
        let extra: Vec<PathBuf> = app.browser.selected.iter().filter(|q| !v.contains(q)).cloned().collect();
        v.extend(extra);
        v
    };
    let mut out = None;
    let mut new_folder: Option<PathBuf> = None;
    let req = app.browser.pick.as_mut()?;
    let enter = ctx.input(|i| i.key_pressed(egui::Key::Enter));
    ui.horizontal(|ui| {
        match &req.kind {
            PickKind::Open { multi, .. } => {
                let text = match ordered.len() {
                    0 => if *multi { "Click a file to choose it · Ctrl+click to choose several · double-click to open at once".to_string() } else { "Click a file to choose it · double-click to open it at once".to_string() },
                    1 => ordered[0].file_name().unwrap_or_default().to_string_lossy().to_string(),
                    n => format!("{n} files chosen"),
                };
                ui.label(egui::RichText::new(text).color(if ordered.is_empty() { pal.text_dim } else { pal.text }));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new("Cancel").min_size(vec2(90.0, 28.0))).clicked() {
                        out = Some(None);
                    }
                    let ok = ui.add_enabled(!ordered.is_empty(), egui::Button::new(egui::RichText::new("Open").strong().color(Color32::WHITE)).fill(icons::ACCENT).min_size(vec2(110.0, 28.0)));
                    if ok.clicked() || (enter && !ordered.is_empty()) {
                        out = Some(Some(ordered.clone()));
                    }
                });
            }
            PickKind::Folder => {
                ui.label("Folder:");
                ui.label(egui::RichText::new(dir.as_ref().map(|d| d.display().to_string()).unwrap_or_else(|| "(choose a drive or folder)".into())).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new("Cancel").min_size(vec2(90.0, 28.0))).clicked() {
                        out = Some(None);
                    }
                    if ui.add_enabled(dir.is_some(), egui::Button::new(egui::RichText::new("Use this folder").strong().color(Color32::WHITE)).fill(icons::ACCENT).min_size(vec2(140.0, 28.0))).clicked() {
                        out = Some(dir.clone().map(|d| vec![d]));
                    }
                    new_folder_button(ui, dir.as_deref(), &mut new_folder);
                });
            }
            PickKind::Save { exts } => {
                let exts = exts.clone();
                ui.label("File name");
                let te = ui.add(egui::TextEdit::singleline(&mut req.name).desired_width(320.0));
                if te.changed() {
                    req.confirm_replace = None;
                }
                if !exts.is_empty() {
                    ui.label(egui::RichText::new(exts.iter().map(|e| format!(".{e}")).collect::<Vec<_>>().join(" / ")).color(pal.text_dim));
                }
                let mut target: Option<PathBuf> = None;
                if let (Some(d), false) = (&dir, req.name.trim().is_empty()) {
                    let mut name = req.name.trim().to_string();
                    let has_ext = exts.is_empty() || exts.iter().any(|e| name.to_lowercase().ends_with(&format!(".{}", e.to_lowercase())));
                    if !has_ext {
                        name = format!("{name}.{}", exts[0]);
                    }
                    target = Some(d.join(name));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new("Cancel").min_size(vec2(90.0, 28.0))).clicked() {
                        out = Some(None);
                    }
                    let replacing = target.is_some() && req.confirm_replace == target;
                    let label = if replacing { "Replace" } else { "Save" };
                    let b = ui.add_enabled(target.is_some(), egui::Button::new(egui::RichText::new(label).strong().color(Color32::WHITE)).fill(if replacing { Color32::from_rgb(200, 70, 60) } else { icons::ACCENT }).min_size(vec2(110.0, 28.0)));
                    if b.clicked() || (enter && te.lost_focus()) {
                        if let Some(t) = target.clone() {
                            if t.exists() && req.confirm_replace.as_ref() != Some(&t) {
                                req.confirm_replace = Some(t);
                            } else {
                                out = Some(Some(vec![t]));
                            }
                        }
                    }
                    new_folder_button(ui, dir.as_deref(), &mut new_folder);
                    if replacing {
                        ui.label(egui::RichText::new("This file already exists. Click Replace to overwrite it.").color(Color32::from_rgb(235, 120, 100)));
                    }
                });
            }
        }
    });
    if let Some(d) = new_folder {
        app.browse_folder(&d);
    }
    out
}

/// "New folder" inside the folder shown (name typed in a small pop-up).
fn new_folder_button(ui: &mut egui::Ui, dir: Option<&Path>, created: &mut Option<PathBuf>) {
    let Some(dir) = dir else { return };
    let resp = ui.button("New folder…").on_hover_text("Create a folder here");
    egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        let tid = ui.make_persistent_id("browser-new-folder-name");
        let mut name: String = ui.data_mut(|d| d.get_temp::<String>(tid).unwrap_or_else(|| "New folder".into()));
        let te = ui.add(egui::TextEdit::singleline(&mut name).desired_width(200.0));
        te.request_focus();
        let go = ui.button("Create").clicked() || (te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
        if go && !name.trim().is_empty() {
            let p = dir.join(name.trim());
            if std::fs::create_dir_all(&p).is_ok() {
                *created = Some(p);
                ui.close();
            }
        }
        ui.data_mut(|d| d.insert_temp(tid, name));
    });
}

fn top_bar(app: &mut App, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
    // One line: the tabs on the left, the other controls laid out from the right,
    // and the folder path box taking the room left in between (before, the bar
    // wrapped and "Preview" ended up alone on a second line).
    ui.horizontal(|ui| {
        for (i, label) in [(0usize, "Folder"), (1, "Recent files"), (2, "Recent projects"), (3, "Favorites")] {
            if ui.selectable_label(app.browser_tab == i, tr(label)).clicked() {
                app.browser_tab = i;
            }
        }
        ui.separator();
        if app.browser_tab == 0 {
            ui.toggle_value(&mut app.browser.show_nav, "Folders").on_hover_text("Show the drive and folder list");
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Right to left: the first control added is the rightmost.
            let n = app.browser.selected.len();
            if n > 0 && app.browser.pick.is_none() {
                if ui.small_button("Clear").clicked() {
                    app.browser.selected.clear();
                }
                if ui.add(egui::Button::new(format!("Open {} as slides", n.min(MAX_SLIDES))).fill(icons::ACCENT)).on_hover_text(format!("Opens up to {MAX_SLIDES} pictures as slide windows, spread over the left and right halves of the screen")).clicked() {
                    let mut v: Vec<PathBuf> = app.folder.iter().map(|e| e.path.clone()).filter(|p| app.browser.selected.contains(p)).collect();
                    let extra: Vec<PathBuf> = app.browser.selected.iter().filter(|p| !v.contains(p)).cloned().collect();
                    v.extend(extra);
                    v.truncate(MAX_SLIDES);
                    acts.push(Act::Slides(v));
                }
                ui.label(egui::RichText::new(format!("{n} selected")).strong());
                ui.separator();
            }
            ui.toggle_value(&mut app.browser.show_preview, "Preview");
            ui.spacing_mut().slider_width = 90.0;
            ui.add(egui::Slider::new(&mut app.browser.thumb, 80.0..=320.0).show_value(false).text("")).on_hover_text("Thumbnail size");
            if app.browser_tab != 0 {
                return;
            }
            let mut changed = ui.checkbox(&mut app.s.sort_desc, "Desc").changed();
            egui::ComboBox::from_id_salt("bsort")
                .width(120.0)
                .selected_text(match app.s.sort {
                    SortMode::Name => "Name",
                    SortMode::Modified => "Date modified",
                    SortMode::Size => "Size",
                    SortMode::Type => "Type",
                })
                .show_ui(ui, |ui| {
                    changed |= ui.selectable_value(&mut app.s.sort, SortMode::Name, "Name").changed();
                    changed |= ui.selectable_value(&mut app.s.sort, SortMode::Modified, "Date modified").changed();
                    changed |= ui.selectable_value(&mut app.s.sort, SortMode::Size, "Size").changed();
                    changed |= ui.selectable_value(&mut app.s.sort, SortMode::Type, "Type").changed();
                });
            if changed {
                app.refresh_folder_listing();
            }
            ui.separator();
            if let Some(dir) = app.folder_dir.clone() {
                let fav = app.s.favorites.contains(&dir);
                if ui.button(if fav { "★" } else { "☆" }).on_hover_text(if fav { "Remove from favorites" } else { "Add to favorites" }).clicked() {
                    if fav {
                        app.s.favorites.retain(|f| f != &dir);
                    } else {
                        app.s.favorites.push(dir.clone());
                    }
                }
                if let Some(parent) = dir.parent() {
                    if ui.button("⬆ Up").on_hover_text(parent.display().to_string()).clicked() {
                        acts.push(Act::Browse(parent.to_path_buf()));
                    }
                }
            }
            let go_btn = ui.small_button("Go");
            let te = ui.add(egui::TextEdit::singleline(&mut app.browser.path_text).desired_width(ui.available_width().max(80.0)).hint_text("Folder path…"));
            let go = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if go_btn.clicked() || go {
                let p = PathBuf::from(app.browser.path_text.trim());
                if p.is_dir() {
                    acts.push(Act::Browse(p));
                }
            }
        });
    });
}

fn nav_pane(app: &mut App, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
    let pal = icons::palette(app.dark());
    egui::ScrollArea::vertical().id_salt("nav-scroll").auto_shrink([false, false]).show(ui, |ui| {
        ui.label(egui::RichText::new("Drives").strong());
        for d in app.browser.drives.clone() {
            let cur = app.folder_dir.as_ref().map(|f| f.starts_with(&d)).unwrap_or(false);
            if ui.selectable_label(cur, format!("💽 {}", d.display())).clicked() {
                acts.push(Act::Browse(d.clone()));
            }
        }
        if let Some(p) = dirs::picture_dir() {
            if ui.selectable_label(false, "🖼 Pictures").clicked() {
                acts.push(Act::Browse(p));
            }
        }
        if let Some(p) = dirs::desktop_dir() {
            if ui.selectable_label(false, "🖥 Desktop").clicked() {
                acts.push(Act::Browse(p));
            }
        }
        if let Some(p) = dirs::download_dir() {
            if ui.selectable_label(false, "⬇ Downloads").clicked() {
                acts.push(Act::Browse(p));
            }
        }
        if !app.s.favorites.is_empty() {
            ui.separator();
            ui.label(egui::RichText::new("Favorites").strong());
            for f in app.s.favorites.clone() {
                let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| f.display().to_string());
                if ui.selectable_label(app.folder_dir.as_ref() == Some(&f), format!("★ {name}")).on_hover_text(f.display().to_string()).clicked() {
                    acts.push(Act::Browse(f));
                }
            }
        }
        ui.separator();
        ui.label(egui::RichText::new("Folders").strong());
        if app.browser.subfolders.is_empty() {
            ui.label(egui::RichText::new("(no sub-folders)").size(12.0).color(pal.text_dim));
        }
        for (p, n) in app.browser.subfolders.clone() {
            if ui.selectable_label(false, format!("📁 {n}")).on_hover_text(p.display().to_string()).clicked() {
                acts.push(Act::Browse(p));
            }
        }
    });
}

fn preview_pane(app: &mut App, ui: &mut egui::Ui, ctx: &egui::Context, acts: &mut Vec<Act>) {
    let pal = icons::palette(app.dark());
    let Some(p) = app.browser.preview.clone().or(app.current.clone()) else {
        let hint = if app.browser.pick.is_some() { "Click a thumbnail to preview it here." } else { "Click a thumbnail to preview it here and in the background." };
        ui.label(egui::RichText::new(hint).color(pal.text_dim));
        return;
    };
    app.browser.request_preview(&p, ctx);
    let avail = ui.available_size();
    let img_h = (avail.y - 110.0).max(80.0);
    let (r, _) = ui.allocate_exact_size(vec2(avail.x, img_h), egui::Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::same(6), Color32::from_black_alpha(90));
    let tex = match &app.browser.preview_tex {
        Some((tp, t, s, _)) if *tp == p => Some((t.id(), *s)),
        _ => app.thumbs.get(&p).map(|(t, s)| (t.id(), s)),
    };
    let failed = app.browser.preview_failed.as_ref().map(|(fp, _)| *fp == p).unwrap_or(false);
    if let Some((id, s)) = tex {
        let sz = vec2(s[0] as f32, s[1] as f32);
        let k = (r.width() / sz.x).min(r.height() / sz.y).min(4.0);
        ui.painter().image(id, Rect::from_center_size(r.center(), sz * k), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    } else if failed {
        // Unreadable or missing file: a still message (no endless spinner).
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "No preview for this file", egui::FontId::proportional(13.0), pal.text_dim);
    } else {
        ui.put(Rect::from_center_size(r.center(), vec2(24.0, 24.0)), egui::Spinner::new());
    }
    let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
    ui.label(egui::RichText::new(name).font(icons::semibold(13.5)));
    let mut info = String::new();
    if let Ok(m) = std::fs::metadata(&p) {
        info.push_str(&imaging::human_size(m.len()));
    }

    if app.current.as_ref() == Some(&p) {
        if let Some(d) = &app.doc {
            info.push_str(&format!("   ·   {} × {}   ·   {}", d.display.width(), d.display.height(), d.format));
        }
    }
    ui.label(egui::RichText::new(info).size(12.0).color(pal.text_dim));
    if app.browser.pick.is_some() {
        return;
    }
    ui.horizontal(|ui| {
        if ui.add(egui::Button::new("Open").fill(icons::ACCENT)).clicked() {
            acts.push(Act::Open(p.clone(), true));
        }
        if ui.button("Slide window").clicked() {
            acts.push(Act::Slide(p.clone()));
        }
    });
}

fn favorites(app: &mut App, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
    if app.s.favorites.is_empty() {
        ui.label(egui::RichText::new("Add folders with ☆ on the Folder tab.").weak());
    }
    let mut remove = None;
    for (i, f) in app.s.favorites.clone().iter().enumerate() {
        ui.horizontal(|ui| {
            icons::paint(ui.painter(), Rect::from_min_size(ui.cursor().min, vec2(18.0, 18.0)), Icon::Folder, icons::ACCENT);
            ui.add_space(24.0);
            if ui.link(f.display().to_string()).clicked() {
                acts.push(Act::Browse(f.clone()));
                app.browser_tab = 0;
            }
            if ui.small_button("Remove").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        app.s.favorites.remove(i);
    }
}

fn grid(app: &mut App, ui: &mut egui::Ui, ctx: &egui::Context, entries: &[(PathBuf, String, u64)], acts: &mut Vec<Act>, close: &mut bool) {
    let cell = vec2(app.browser.thumb, app.browser.thumb);
    let pal = icons::palette(app.dark());
    let current = app.current.clone();
    let preview = app.browser.preview.clone();
    let picking = app.browser.pick.is_some();
    let multi_ok = match &app.browser.pick {
        None => true,
        Some(r) => matches!(r.kind, PickKind::Open { multi: true, .. }),
    };
    let ctrl = ctx.input(|i| i.modifiers.ctrl) && multi_ok;
    let current = if picking { None } else { current };
    egui::ScrollArea::vertical().id_salt("browser-grid").auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for (p, name, size) in entries {
                let (r, resp) = ui.allocate_exact_size(cell, egui::Sense::click());
                let multi = app.browser.selected.contains(p);
                if ui.is_rect_visible(r) {
                    let painter = ui.painter();
                    let sel = Some(p) == current.as_ref() || Some(p) == preview.as_ref();
                    let bg = if multi {
                        pal.accent.gamma_multiply(0.5)
                    } else if sel {
                        pal.accent.gamma_multiply(0.3)
                    } else if resp.hovered() {
                        pal.hover
                    } else {
                        Color32::TRANSPARENT
                    };
                    painter.rect_filled(r, CornerRadius::same(8), bg);
                    let img_r = Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(cell.x - 12.0, cell.y - 36.0));
                    if let Some((tex, s)) = app.thumbs.get(p) {
                        let sz = vec2(s[0] as f32, s[1] as f32);
                        let k = (img_r.width() / sz.x).min(img_r.height() / sz.y);
                        painter.image(tex.id(), Rect::from_center_size(img_r.center(), sz * k), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                    } else if app.thumbs.failed(p) {
                        icons::paint(painter, Rect::from_center_size(img_r.center(), vec2(28.0, 28.0)), Icon::Close, Color32::from_rgb(220, 90, 90));
                    } else {
                        painter.rect_filled(img_r.shrink(10.0), CornerRadius::same(6), pal.hover);
                    }
                    if imaging::is_project_path(p) {
                        painter.text(img_r.right_top() + vec2(-2.0, 2.0), Align2::RIGHT_TOP, "PVP", icons::semibold(11.0), pal.accent);
                    }
                    if multi {
                        let cb = Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(18.0, 18.0));
                        painter.rect_filled(cb, CornerRadius::same(4), pal.accent);
                        icons::paint(painter, cb, Icon::Check, Color32::WHITE);
                    }
                    let maxc = (cell.x / 7.5) as usize;
                    let mut n = name.clone();
                    if n.chars().count() > maxc {
                        n = format!("{}…", n.chars().take(maxc.saturating_sub(1)).collect::<String>());
                    }
                    painter.text(pos2(r.center().x, r.max.y - 20.0), Align2::CENTER_CENTER, n, egui::FontId::proportional(11.5), pal.text);
                    painter.text(pos2(r.center().x, r.max.y - 8.0), Align2::CENTER_CENTER, imaging::human_size(*size), egui::FontId::proportional(10.0), pal.text_dim);
                    if sel || multi {
                        painter.rect_stroke(r, CornerRadius::same(8), Stroke::new(2.0, pal.accent), StrokeKind::Inside);
                    }
                }
                let resp = resp.on_hover_text(format!("{}\nClick: preview · Double-click: open · Ctrl+click: select several · Right-click: options", p.display()));
                if picking {
                    if resp.double_clicked() {
                        acts.push(Act::Open(p.clone(), true));
                    } else if resp.clicked() {
                        if ctrl {
                            if multi {
                                app.browser.selected.remove(p);
                            } else {
                                app.browser.selected.insert(p.clone());
                            }
                            app.browser.preview = Some(p.clone());
                        } else {
                            acts.push(Act::Open(p.clone(), false));
                        }
                    }
                    continue;
                }
                if resp.double_clicked() {
                    acts.push(Act::Open(p.clone(), true));
                    *close = true;
                } else if resp.clicked() {
                    if ctrl {
                        if multi {
                            app.browser.selected.remove(p);
                        } else {
                            app.browser.selected.insert(p.clone());
                        }
                    } else {
                        acts.push(Act::Open(p.clone(), false));
                    }
                }
                let nsel = app.browser.selected.len();
                resp.context_menu(|ui| {
                    if ui.button("Open").clicked() {
                        acts.push(Act::Open(p.clone(), true));
                        ui.close();
                    }
                    if ui.button("Open as slide window").clicked() {
                        acts.push(Act::Slide(p.clone()));
                        ui.close();
                    }
                    if nsel > 1 && ui.button(format!("Open {} selected as slide windows", nsel.min(MAX_SLIDES))).clicked() {
                        let mut v: Vec<PathBuf> = entries.iter().map(|(q, _, _)| q.clone()).filter(|q| app.browser.selected.contains(q)).collect();
                        v.truncate(MAX_SLIDES);
                        acts.push(Act::Slides(v));
                        ui.close();
                    }
                    if ui.button(if multi { "Deselect" } else { "Select (Ctrl+click)" }).clicked() {
                        if multi {
                            app.browser.selected.remove(p);
                        } else {
                            app.browser.selected.insert(p.clone());
                        }
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Show in Explorer").clicked() {
                        crate::explorer::show_in_explorer(p);
                        ui.close();
                    }
                });
            }
        });
    });
}
