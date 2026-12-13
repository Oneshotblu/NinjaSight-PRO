//! Duplicate finder screen, laid out like the Resize panel: search settings on
//! the left, a zoomable comparison grid (2 to 16 pictures, up to 4 x 4) in the
//! middle and the list of duplicates found on the right.

use crate::app::*;
use crate::duplicates::{Criterion, FileInfo, KeepRule, Options, Progress, find, remove_selected};
use crate::i18n::tr;
use crate::icons::{self, Icon, icon_button};
use crate::imaging;
use eframe::egui::{self, Align2, Color32, CornerRadius, Pos2, Rect, Stroke, StrokeKind, Vec2, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// How many pictures the comparison grid can show at once.
pub const GRID_CHOICES: [usize; 8] = [2, 4, 6, 8, 10, 12, 14, 16];

/// A picture prepared for the comparison grid.
pub struct Big {
    tex: egui::TextureHandle,
    /// Size of the original picture (after EXIF rotation).
    full: [u32; 2],
}

pub struct DupUi {
    pub open: bool,
    pub opts: Options,
    pub progress: Option<Arc<Progress>>,
    pub groups: Vec<Vec<FileInfo>>,
    pub selected: HashSet<PathBuf>,
    pub keep: KeepRule,
    pub confirm_recycle: bool,
    pub message: String,
    /// Pictures shown at once in the comparison grid.
    pub grid_n: usize,
    /// First picture (in the flat list of duplicates) shown in the grid.
    pub grid_start: usize,
    /// Shared zoom of every grid cell (1 = whole picture).
    pub zoom: f32,
    /// Shared view centre offset, as a fraction of the picture (-0.5..0.5).
    pub pan: Vec2,
    big: HashMap<PathBuf, Option<Big>>,
    loading: HashSet<PathBuf>,
    tx: crossbeam_channel::Sender<(PathBuf, Option<(egui::ColorImage, [u32; 2])>)>,
    rx: crossbeam_channel::Receiver<(PathBuf, Option<(egui::ColorImage, [u32; 2])>)>,
    /// Picture under the mouse in the grid or the list (highlighted in both).
    hover: Option<PathBuf>,
    /// Start a search at the next frame (command line).
    pub start_now: bool,
}

impl Default for DupUi {
    fn default() -> Self {
        let (tx, rx) = crossbeam_channel::unbounded();
        Self {
            open: false,
            opts: Options::default(),
            progress: None,
            groups: Vec::new(),
            selected: HashSet::new(),
            keep: KeepRule::Newest,
            confirm_recycle: false,
            message: String::new(),
            grid_n: 4,
            grid_start: 0,
            zoom: 1.0,
            pan: Vec2::ZERO,
            big: HashMap::new(),
            loading: HashSet::new(),
            tx,
            rx,
            hover: None,
            start_now: false,
        }
    }
}

impl DupUi {
    pub fn running(&self) -> bool {
        self.progress.as_ref().map(|p| !p.finished.load(Ordering::SeqCst)).unwrap_or(false)
    }

    fn auto_select(&mut self) {
        self.selected.clear();
        for g in &self.groups {
            let keep = match self.keep {
                KeepRule::Newest => g.iter().max_by_key(|f| f.modified),
                KeepRule::Oldest => g.iter().min_by_key(|f| f.modified),
                KeepRule::Largest => g.iter().max_by_key(|f| f.size),
                KeepRule::ShortestPath => g.iter().min_by_key(|f| f.path.as_os_str().len()),
            };
            let keep = keep.map(|f| f.path.clone());
            for f in g {
                if Some(&f.path) != keep.as_ref() {
                    self.selected.insert(f.path.clone());
                }
            }
        }
    }

    pub fn remove_paths(&mut self, gone: &[PathBuf]) {
        let set: HashSet<&PathBuf> = gone.iter().collect();
        for g in self.groups.iter_mut() {
            g.retain(|f| !set.contains(&f.path));
        }
        self.groups.retain(|g| g.len() > 1);
        self.selected.retain(|p| !set.contains(p));
        for p in gone {
            self.big.remove(p);
        }
        let n = self.flat_len();
        if self.grid_start >= n {
            self.grid_start = n.saturating_sub(self.grid_n);
        }
    }

    fn flat_len(&self) -> usize {
        self.groups.iter().map(|g| g.len()).sum()
    }

    /// Every duplicate in list order, with its group number.
    fn flat(&self) -> Vec<(usize, FileInfo)> {
        self.groups.iter().enumerate().flat_map(|(gi, g)| g.iter().map(move |f| (gi, f.clone()))).collect()
    }

    /// Pages of the comparison grid: each page holds pictures of ONE group only
    /// (a group larger than the grid continues on its own next pages), so
    /// different groups are never mixed. (group index, first flat index, count).
    pub fn pages(&self) -> Vec<(usize, usize, usize)> {
        let n = self.grid_n.max(1);
        let mut out = Vec::new();
        let mut off = 0;
        for (gi, g) in self.groups.iter().enumerate() {
            let mut k = 0;
            while k < g.len() {
                let len = n.min(g.len() - k);
                out.push((gi, off + k, len));
                k += len;
            }
            off += g.len();
        }
        out
    }

    /// Index of the page shown (the one holding grid_start).
    pub fn page_index(&self, pages: &[(usize, usize, usize)]) -> usize {
        pages.iter().rposition(|p| p.1 <= self.grid_start).unwrap_or(0)
    }

    /// Group index and flat range of the page shown.
    pub fn current_page(&self) -> Option<(usize, usize, usize)> {
        let pages = self.pages();
        pages.get(self.page_index(&pages)).copied()
    }

    fn toggle(&mut self, p: &PathBuf) {
        if !self.selected.remove(p) {
            self.selected.insert(p.clone());
        }
    }
}

fn start(app: &mut App, ctx: &egui::Context) {
    let o = app.dups.opts.clone();
    let p = Arc::new(Progress {
        stage: Mutex::new("Starting…".into()),
        total: AtomicUsize::new(0),
        done: AtomicUsize::new(0),
        cancel: AtomicBool::new(false),
        finished: AtomicBool::new(false),
        result: Mutex::new(None),
    });
    let p2 = p.clone();
    let c = ctx.clone();
    std::thread::spawn(move || {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| find(&o, &p2))).unwrap_or_else(|_| Err("Unexpected internal error during the search.".into()));
        *p2.result.lock().unwrap() = Some(r);
        p2.finished.store(true, Ordering::SeqCst);
        c.request_repaint();
    });
    app.dups.progress = Some(p);
    app.dups.groups.clear();
    app.dups.selected.clear();
    app.dups.message.clear();
    app.dups.grid_start = 0;
    app.dups.zoom = 1.0;
    app.dups.pan = Vec2::ZERO;
}

fn date_text(t: std::time::SystemTime) -> String {
    let dt: chrono::DateTime<chrono::Local> = t.into();
    dt.format("%Y-%m-%d %H:%M").to_string()
}

fn panel_frame(app: &App, ctx: &egui::Context, left: bool) -> egui::Frame {
    let pal = icons::palette(app.dark());
    let r = if left { egui::CornerRadius { nw: 0, ne: 12, sw: 0, se: 0 } } else { egui::CornerRadius { nw: 12, ne: 0, sw: 0, se: 0 } };
    egui::Frame::new().fill(pal.chrome).inner_margin(egui::Margin::same(14)).outer_margin(crate::chrome::panel_top_margin(app, ctx)).corner_radius(r)
}

/// Collects a finished search (every frame while the finder is open).
fn poll(app: &mut App, ctx: &egui::Context) {
    if let Some(p) = app.dups.progress.clone() {
        if p.finished.load(Ordering::SeqCst) {
            if let Some(r) = p.result.lock().unwrap().take() {
                match r {
                    Ok(g) => {
                        app.dups.message = if g.is_empty() { "No duplicates found.".into() } else { String::new() };
                        app.dups.groups = g;
                        app.dups.grid_start = 0;
                    }
                    Err(e) => app.dups.message = e,
                }
            }
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
        }
    }
    // Pictures decoded for the grid.
    while let Ok((path, img)) = app.dups.rx.try_recv() {
        app.dups.loading.remove(&path);
        let big = img.map(|(ci, full)| Big { tex: ctx.load_texture(format!("dup-{}", path.display()), ci, egui::TextureOptions::LINEAR), full });
        app.dups.big.insert(path, big);
    }
}

/// The two side panels (call before the central panel).
pub fn panels(app: &mut App, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    if std::mem::take(&mut app.dups.start_now) {
        start(app, &ctx);
    }
    poll(app, &ctx);
    let full_w = ui.max_rect().width();
    let left_w = 320.0f32.min(full_w * 0.3).max(220.0);
    let right_w = 380.0f32.min(full_w * 0.32).max(240.0);
    let running = app.dups.running();
    let mut want_add = false;

    egui::Panel::left("dup-search")
        .show_separator_line(false)
        .resizable(false)
        .exact_size(left_w)
        .frame(panel_frame(app, &ctx, true))
        .show(ui, |ui| {
            let pal = icons::palette(app.dark());
            ui.horizontal(|ui| {
                icons::paint(ui.painter(), Rect::from_min_size(ui.cursor().min + vec2(0.0, 2.0), vec2(20.0, 20.0)), Icon::Duplicate, pal.accent);
                ui.add_space(26.0);
                ui.label(egui::RichText::new(tr("Find duplicates")).font(icons::semibold(18.0)));
            });
            ui.add_space(6.0);
            egui::ScrollArea::vertical().id_salt("dup-left").auto_shrink([false, false]).show(ui, |ui| {
                ui.add_enabled_ui(!running, |ui| {
                    let d = &mut app.dups;
                    ui.label(egui::RichText::new("Folders").strong());
                    let mut remove = None;
                    egui::Frame::new().fill(pal.hover.gamma_multiply(0.5)).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        egui::ScrollArea::vertical().id_salt("dup-folders").max_height(170.0).show(ui, |ui| {
                            if d.opts.folders.is_empty() {
                                ui.label(egui::RichText::new("Add one or more folders to search.").weak());
                            }
                            for (i, f) in d.opts.folders.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    if ui.small_button("✕").on_hover_text("Remove this folder").clicked() {
                                        remove = Some(i);
                                    }
                                    let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| f.display().to_string());
                                    ui.vertical(|ui| {
                                        ui.label(egui::RichText::new(name).size(12.5).strong()).on_hover_text(f.display().to_string());
                                        ui.add(egui::Label::new(egui::RichText::new(f.display().to_string()).size(10.5).weak()).truncate());
                                    });
                                });
                            }
                        });
                    });
                    if let Some(i) = remove {
                        d.opts.folders.remove(i);
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Add folder…").clicked() {
                            want_add = true;
                        }
                        if let Some(cur) = app.folder_dir.clone() {
                            if !d.opts.folders.contains(&cur) && ui.button("Add current folder").clicked() {
                                d.opts.folders.push(cur);
                            }
                        }
                    });
                    ui.checkbox(&mut d.opts.recursive, "Include subfolders");
                    ui.separator();
                    ui.label(egui::RichText::new("Find files with").strong());
                    ui.label(egui::RichText::new("Tick one or more: files must match all of them").size(11.5).weak());
                    for c in Criterion::ALL {
                        let mut on = d.opts.has(c);
                        if ui.checkbox(&mut on, c.label()).changed() {
                            if on {
                                d.opts.criteria.push(c);
                            } else {
                                d.opts.criteria.retain(|x| *x != c);
                            }
                        }
                    }
                    if d.opts.has(Criterion::Similar) {
                        ui.add(egui::Slider::new(&mut d.opts.threshold, 0..=16).text("tolerance")).on_hover_text("0 = only practically identical pictures · higher = also edited / re-saved copies");
                    }
                    if d.opts.has(Criterion::Name) {
                        ui.checkbox(&mut d.opts.ignore_ext, "Ignore the extension (photo.jpg = photo.heic)");
                    }
                    ui.separator();
                    ui.label(egui::RichText::new("Filters").strong());
                    ui.checkbox(&mut d.opts.images_only, "Only pictures (JPG, PNG, HEIC, WEBP, …)");
                    ui.horizontal(|ui| {
                        ui.label("Minimum size");
                        ui.add(egui::DragValue::new(&mut d.opts.min_kb).range(0..=1_000_000).suffix(" KB"));
                    });
                });
                ui.add_space(10.0);
                if running {
                    if ui.add(egui::Button::new("Cancel").min_size(vec2(ui.available_width(), 32.0))).clicked() {
                        if let Some(p) = &app.dups.progress {
                            p.cancel.store(true, Ordering::SeqCst);
                        }
                    }
                } else {
                    let ok = !app.dups.opts.folders.is_empty() && !app.dups.opts.criteria.is_empty();
                    let b = egui::Button::new(egui::RichText::new("Search").strong().color(pal.accent_text)).fill(icons::ACCENT).min_size(vec2(ui.available_width(), 32.0));
                    if ui.add_enabled(ok, b).clicked() {
                        start(app, &ctx);
                    }
                }
                if let Some(p) = &app.dups.progress {
                    if running {
                        let total = p.total.load(Ordering::Relaxed);
                        let done = p.done.load(Ordering::Relaxed);
                        if total > 0 {
                            ui.add(egui::ProgressBar::new(done as f32 / total as f32).show_percentage().animate(true));
                        } else {
                            ui.add(egui::Spinner::new());
                        }
                        ui.label(egui::RichText::new(p.stage.lock().unwrap().clone()).size(12.0).weak());
                    }
                }
                if !app.dups.message.is_empty() {
                    ui.label(egui::RichText::new(&app.dups.message).color(icons::ACCENT));
                }
            });
        });

    egui::Panel::right("dup-results")
        .show_separator_line(false)
        .resizable(false)
        .exact_size(right_w)
        .frame(panel_frame(app, &ctx, false))
        .show(ui, |ui| results_list(app, ui, running));

    if want_add {
        app.pick_folder("Folder to search", None, |a, _, f| {
            if !a.dups.opts.folders.contains(&f) {
                a.dups.opts.folders.push(f);
            }
        });
    }
}

fn results_list(app: &mut App, ui: &mut egui::Ui, running: bool) {
    let pal = icons::palette(app.dark());
    let d = &mut app.dups;
    let dup_files: usize = d.groups.iter().map(|g| g.len() - 1).sum();
    let reclaim: u64 = d.groups.iter().map(|g| g.iter().skip(1).map(|f| f.size).sum::<u64>()).sum();
    let sel_bytes: u64 = d.groups.iter().flatten().filter(|f| d.selected.contains(&f.path)).map(|f| f.size).sum();
    ui.label(egui::RichText::new("Duplicates found").font(icons::semibold(16.0)));
    ui.label(egui::RichText::new(format!("{} group(s) · {} duplicate file(s) · about {} reclaimable", d.groups.len(), dup_files, imaging::human_size(reclaim))).size(12.0).color(pal.text_dim));
    ui.add_space(4.0);
    ui.add_enabled_ui(!d.groups.is_empty() && !running, |ui| {
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("keep-rule")
                .selected_text(match d.keep {
                    KeepRule::Newest => "Keep the newest",
                    KeepRule::Oldest => "Keep the oldest",
                    KeepRule::Largest => "Keep the largest",
                    KeepRule::ShortestPath => "Keep the shortest path",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut d.keep, KeepRule::Newest, "Keep the newest");
                    ui.selectable_value(&mut d.keep, KeepRule::Oldest, "Keep the oldest");
                    ui.selectable_value(&mut d.keep, KeepRule::Largest, "Keep the largest");
                    ui.selectable_value(&mut d.keep, KeepRule::ShortestPath, "Keep the shortest path");
                });
            if ui.button("Select the others").clicked() {
                d.auto_select();
            }
            if ui.button("Clear selection").clicked() {
                d.selected.clear();
            }
        });
        ui.horizontal_wrapped(|ui| {
            let n = d.selected.len();
            ui.label(format!("{n} selected ({})", imaging::human_size(sel_bytes)));
            if ui.add_enabled(n > 0, egui::Button::new("Move to Recycle Bin…")).clicked() {
                d.confirm_recycle = true;
            }
            if ui.add_enabled(n > 0, egui::Button::new("Move to folder…")).clicked() {
                let _ = ();
                ui.ctx().data_mut(|m| m.insert_temp(egui::Id::unique("dup-want-move"), true));
            }
        });
    });
    ui.separator();
    let flat = app.dups.flat();
    let (page_from, page_len) = app.dups.current_page().map(|(_, s, l)| (s, l)).unwrap_or((0, 0));
    let shown: HashSet<PathBuf> = flat.iter().skip(page_from).take(page_len).map(|(_, f)| f.path.clone()).collect();
    let groups = app.dups.groups.clone();
    let mut jump: Option<usize> = None;
    let mut hover: Option<PathBuf> = None;
    let mut open: Option<PathBuf> = None;
    let mut flat_i = 0usize;
    egui::ScrollArea::vertical().id_salt("dup-results").auto_shrink([false, false]).show(ui, |ui| {
        if groups.is_empty() {
            ui.label(egui::RichText::new("The duplicates appear here after a search.").weak());
        }
        for (gi, g) in groups.iter().enumerate() {
            let head = ui.add(egui::Label::new(egui::RichText::new(format!("Group {} · {} files · {}", gi + 1, g.len(), imaging::human_size(g[0].size))).size(12.5).color(icons::ACCENT)).sense(egui::Sense::click()));
            if head.on_hover_text("Show this group in the comparison grid").clicked() {
                jump = Some(flat_i);
            }
            let group_first = flat_i;
            for (k, f) in g.iter().enumerate() {
                let row_i = flat_i;
                flat_i += 1;
                let in_grid = shown.contains(&f.path);
                let is_hover = app.dups.hover.as_ref() == Some(&f.path);
                let row = egui::Frame::new()
                    .fill(if is_hover { pal.accent.gamma_multiply(0.3) } else if in_grid { pal.hover } else { Color32::TRANSPARENT })
                    .corner_radius(CornerRadius::same(5))
                    .inner_margin(egui::Margin::symmetric(4, 2))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let mut sel = app.dups.selected.contains(&f.path);
                            if ui.checkbox(&mut sel, "").on_hover_text("Select to remove").changed() {
                                app.dups.toggle(&f.path);
                            }
                            let (r, _) = ui.allocate_exact_size(vec2(48.0, 36.0), egui::Sense::hover());
                            if imaging::is_image_path(&f.path) {
                                if let Some((tex, s)) = app.thumbs.get(&f.path) {
                                    let sz = vec2(s[0] as f32, s[1] as f32);
                                    let k = (r.width() / sz.x).min(r.height() / sz.y);
                                    ui.painter().image(tex.id(), Rect::from_center_size(r.center(), sz * k), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                                } else {
                                    ui.painter().rect_filled(r.shrink(4.0), CornerRadius::same(3), Color32::from_gray(50));
                                }
                            }
                            ui.vertical(|ui| {
                                let name = f.path.file_name().unwrap_or_default().to_string_lossy().to_string();
                                ui.add(egui::Label::new(egui::RichText::new(name).size(12.5)).truncate());
                                ui.add(egui::Label::new(egui::RichText::new(format!("{} · {}", imaging::human_size(f.size), date_text(f.modified))).size(11.0).weak()).truncate());
                                ui.add(egui::Label::new(egui::RichText::new(f.path.parent().map(|p| p.display().to_string()).unwrap_or_default()).size(10.5).weak()).truncate());
                            });
                        });
                    });
                let resp = ui.interact(row.response.rect, egui::Id::unique(("dup-row", gi, k)), egui::Sense::click());
                if resp.hovered() {
                    hover = Some(f.path.clone());
                }
                if resp.clicked() {
                    // Show the whole group when it fits, else from this file.
                    jump = Some(if row_i - group_first < app.dups.grid_n { group_first } else { row_i });
                }
                if resp.double_clicked() {
                    open = Some(f.path.clone());
                }
                resp.on_hover_text("Click: show in the comparison grid · double-click: open in the viewer");
            }
            ui.add_space(6.0);
        }
    });
    if hover.is_some() || ui.ctx().input(|i| i.pointer.hover_pos()).map(|p| ui.max_rect().contains(p)).unwrap_or(false) {
        app.dups.hover = hover;
    }
    if let Some(j) = jump {
        app.dups.grid_start = j;
    }
    if let Some(p) = open {
        app.dups.open = false;
        app.pending_open = Some(p);
    }
}

/// Columns and rows of the comparison grid for `n` pictures (at most 4 x 4).
pub fn grid_shape(n: usize) -> (usize, usize) {
    match n {
        0..=2 => (2, 1),
        3..=4 => (2, 2),
        5..=6 => (3, 2),
        7..=8 => (4, 2),
        9..=12 => (4, 3),
        _ => (4, 4),
    }
}

fn request(app: &mut App, ctx: &egui::Context, path: &PathBuf) {
    if app.dups.big.contains_key(path) || app.dups.loading.contains(path) || app.dups.loading.len() >= 6 {
        return;
    }
    app.dups.loading.insert(path.clone());
    let tx = app.dups.tx.clone();
    let p = path.clone();
    let c = ctx.clone();
    std::thread::spawn(move || {
        let r = std::panic::catch_unwind(|| {
            let (d, _) = imaging::load_path(&p).ok()?;
            let full = [d.image.width(), d.image.height()];
            let max = 1400.0;
            let k = (max / full[0].max(full[1]) as f32).min(1.0);
            let img = if k < 1.0 {
                imaging::resize_rgba(&d.image, ((full[0] as f32 * k) as u32).max(1), ((full[1] as f32 * k) as u32).max(1), None, imaging::Filter::Bilinear)
            } else {
                d.image
            };
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            Some((ci, full))
        })
        .ok()
        .flatten();
        let _ = tx.send((p, r));
        c.request_repaint();
    });
}

/// The comparison grid (inside the central panel).
pub fn compare_grid(app: &mut App, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let pal = icons::palette(app.dark());
    let area = ui.max_rect();
    app.view.canvas = area;
    let top = (app.winctl_bottom + 8.0).max(area.min.y + 58.0);
    let bar = Rect::from_min_max(pos2(area.min.x + 12.0, top), pos2(area.max.x - 12.0, top + 120.0));
    let flat = app.dups.flat();
    let total = flat.len();
    if app.dups.grid_start >= total {
        app.dups.grid_start = total.saturating_sub(1);
    }
    // One group per page: the grid never mixes pictures of different groups.
    let pages = app.dups.pages();
    let pi = app.dups.page_index(&pages);
    let (page_group, start, n) = pages.get(pi).copied().unwrap_or((0, 0, 0));
    app.dups.grid_start = start;
    let group_len = app.dups.groups.get(page_group).map(|g| g.len()).unwrap_or(0);
    let group_from = start - flat.iter().take(start).filter(|(gi, _)| *gi == page_group).count();

    // Toolbar: how many pictures, zoom, pages, close.
    let bar_used = ui.scope_builder(egui::UiBuilder::new().max_rect(bar), |ui| {
        crate::chrome::chrome_frame(app.dark()).show(ui, |ui| {
            ui.set_width(bar.width() - 12.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Compare").size(12.5).color(pal.text_dim));
                let (cols, rows) = grid_shape(app.dups.grid_n);
                egui::ComboBox::from_id_salt("dup-grid-n")
                    .width(130.0)
                    .selected_text(format!("{} pictures ({cols}×{rows})", app.dups.grid_n))
                    .show_ui(ui, |ui| {
                        for c in GRID_CHOICES {
                            let (cols, rows) = grid_shape(c);
                            ui.selectable_value(&mut app.dups.grid_n, c, format!("{c} pictures   ({cols} × {rows})"));
                        }
                    })
                    .response
                    .on_hover_text("How many pictures to compare at once (up to 4 rows × 4 columns)");
                });
                ui.separator();
                ui.horizontal(|ui| {
                if icon_button(ui, Icon::ZoomOut, "Zoom out (all pictures)", false, app.dups.zoom > 1.0).clicked() {
                    app.dups.zoom = (app.dups.zoom / 1.5).max(1.0);
                    if app.dups.zoom <= 1.0 {
                        app.dups.pan = Vec2::ZERO;
                    }
                }
                ui.label(egui::RichText::new(format!("{:.0}%", app.dups.zoom * 100.0)).size(12.0));
                if icon_button(ui, Icon::ZoomIn, "Zoom in (all pictures) · mouse wheel on a picture", false, true).clicked() {
                    app.dups.zoom = (app.dups.zoom * 1.5).min(40.0);
                }
                if icon_button(ui, Icon::Fit, "Whole pictures", app.dups.zoom == 1.0, true).clicked() {
                    app.dups.zoom = 1.0;
                    app.dups.pan = Vec2::ZERO;
                }
                });
                ui.separator();
                ui.horizontal(|ui| {
                if icon_button(ui, Icon::ChevronLeft, "Previous group", false, pi > 0).clicked() {
                    app.dups.grid_start = pages[pi - 1].1;
                }
                let label = if pages.is_empty() {
                    "No groups".to_string()
                } else if group_len > n {
                    format!("Group {} of {} · pictures {}–{} of {}", page_group + 1, app.dups.groups.len(), start - group_from + 1, start - group_from + n, group_len)
                } else {
                    format!("Group {} of {} · {} pictures", page_group + 1, app.dups.groups.len(), group_len)
                };
                ui.label(egui::RichText::new(label).size(12.0).strong());
                if icon_button(ui, Icon::ChevronRight, "Next group", false, pi + 1 < pages.len()).clicked() {
                    app.dups.grid_start = pages[pi + 1].1;
                }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, "Close the duplicate finder (Esc)", false, !app.dups.running()).clicked() {
                        app.dups.open = false;
                    }
                });
            });
        });
    });
    let bar_bottom = bar_used.response.rect.max.y;

    let grid = Rect::from_min_max(pos2(area.min.x + 12.0, bar_bottom + 10.0), pos2(area.max.x - 12.0, area.max.y - 12.0));
    if total == 0 {
        let msg = if app.dups.running() { "Searching…" } else { "Choose the folders on the left and press Search.\nThe pictures found are compared here, side by side." };
        ui.painter().text(grid.center(), Align2::CENTER_CENTER, msg, egui::FontId::proportional(15.0), pal.text_dim);
        return;
    }
    // The grid is shaped for the pictures of this group (at most the chosen number).
    let (cols, rows) = grid_shape(n);
    let gap = 8.0;
    let cw = ((grid.width() - gap * (cols as f32 - 1.0)) / cols as f32).max(40.0);
    let ch = ((grid.height() - gap * (rows as f32 - 1.0)) / rows as f32).max(40.0);
    let visible: Vec<(usize, FileInfo)> = flat.iter().skip(start).take(n).cloned().collect();
    // Free pictures far from the page.
    if app.dups.big.len() > 48 {
        let keep: HashSet<PathBuf> = flat.iter().skip(start.saturating_sub(n)).take(n * 3).map(|(_, f)| f.path.clone()).collect();
        app.dups.big.retain(|p, _| keep.contains(p));
    }
    let mut hover: Option<PathBuf> = None;
    let mut toggle: Option<PathBuf> = None;
    let mut open: Option<PathBuf> = None;
    let (scroll, ptr) = ctx.input(|i| (i.smooth_scroll_delta.y, i.pointer.hover_pos()));
    for (k, (gi, f)) in visible.iter().enumerate() {
        let (c, r) = (k % cols, k / cols);
        let cell = Rect::from_min_size(pos2(grid.min.x + c as f32 * (cw + gap), grid.min.y + r as f32 * (ch + gap)), vec2(cw, ch));
        let caption_h = 34.0;
        let pic = Rect::from_min_max(cell.min, pos2(cell.max.x, cell.max.y - caption_h));
        let p = ui.painter();
        p.rect_filled(cell, CornerRadius::same(8), Color32::from_black_alpha(110));
        let resp = ui.interact(pic, egui::Id::unique(("dup-cell", k)), egui::Sense::click_and_drag());
        request(app, &ctx, &f.path);
        let mut res_text = String::new();
        match app.dups.big.get(&f.path) {
            Some(Some(b)) => {
                res_text = format!("{} × {}", b.full[0], b.full[1]);
                let s = b.tex.size_vec2();
                let fit = (pic.width() / s.x).min(pic.height() / s.y);
                let size = s * fit * app.dups.zoom;
                // Shared view: the same part of every picture is in the middle.
                let centre = pic.center() - vec2((0.5 + app.dups.pan.x) * size.x, (0.5 + app.dups.pan.y) * size.y);
                let ir = Rect::from_min_size(centre, size);
                // Wheel zoom around the mouse, the same for every picture.
                if resp.hovered() && scroll != 0.0 {
                    if let Some(m) = ptr {
                        let u = (m - ir.min) / size;
                        let z = (app.dups.zoom * (scroll * 0.003).exp()).clamp(1.0, 40.0);
                        let ns = s * fit * z;
                        let nmin = m - u * ns;
                        let cfrac = (pic.center() - nmin) / ns;
                        app.dups.zoom = z;
                        app.dups.pan = if z <= 1.0 { Vec2::ZERO } else { cfrac - vec2(0.5, 0.5) };
                    }
                }
                if resp.dragged() && app.dups.zoom > 1.0 {
                    app.dups.pan -= resp.drag_delta() / size;
                }
                app.dups.pan = app.dups.pan.clamp(vec2(-0.5, -0.5), vec2(0.5, 0.5));
                p.with_clip_rect(pic.shrink(2.0)).image(b.tex.id(), ir, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
            }
            Some(None) => {
                p.text(pic.center(), Align2::CENTER_CENTER, "Cannot show this file", egui::FontId::proportional(13.0), pal.text_dim);
            }
            None => {
                if let Some((tex, s)) = app.thumbs.get(&f.path) {
                    let sz = vec2(s[0] as f32, s[1] as f32);
                    let kk = (pic.width() / sz.x).min(pic.height() / sz.y);
                    p.image(tex.id(), Rect::from_center_size(pic.center(), sz * kk), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::from_gray(160));
                }
                p.text(pic.center(), Align2::CENTER_CENTER, "Loading…", egui::FontId::proportional(13.0), pal.text);
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        // Caption with the group, name and details; tick box to select for removal.
        let cap = Rect::from_min_max(pos2(cell.min.x, cell.max.y - caption_h), cell.max);
        let selected = app.dups.selected.contains(&f.path);
        let tick = Rect::from_center_size(pos2(cap.min.x + 18.0, cap.center().y), vec2(18.0, 18.0));
        let tr_ = ui.interact(tick.expand(4.0), egui::Id::unique(("dup-tick", k)), egui::Sense::click());
        p.rect(tick, CornerRadius::same(3), if selected { Color32::from_rgb(220, 60, 50) } else { Color32::TRANSPARENT }, Stroke::new(1.5, if selected { Color32::from_rgb(220, 60, 50) } else { pal.text_dim }), StrokeKind::Inside);
        if selected {
            p.line_segment([tick.min + vec2(4.0, 4.0), tick.max - vec2(4.0, 4.0)], Stroke::new(2.0, Color32::WHITE));
            p.line_segment([pos2(tick.max.x - 4.0, tick.min.y + 4.0), pos2(tick.min.x + 4.0, tick.max.y - 4.0)], Stroke::new(2.0, Color32::WHITE));
        }
        if tr_.on_hover_text(if selected { "Selected to remove · click to keep it" } else { "Select to remove" }).clicked() {
            toggle = Some(f.path.clone());
        }
        let name = f.path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let tx = cap.min.x + 34.0;
        let line1 = format!("G{} · {}", gi + 1, name);
        let p2 = p.with_clip_rect(Rect::from_min_max(pos2(tx, cap.min.y), pos2(cap.max.x - 6.0, cap.max.y)));
        p2.text(pos2(tx, cap.min.y + 4.0), Align2::LEFT_TOP, line1, egui::FontId::proportional(12.0), pal.text);
        let line2 = format!("{}{}{} · {}", res_text, if res_text.is_empty() { "" } else { " · " }, imaging::human_size(f.size), date_text(f.modified));
        p2.text(pos2(tx, cap.min.y + 19.0), Align2::LEFT_TOP, line2, egui::FontId::proportional(10.5), pal.text_dim);
        let is_hover = app.dups.hover.as_ref() == Some(&f.path);
        let border = if selected {
            Stroke::new(2.5, Color32::from_rgb(220, 60, 50))
        } else if is_hover || resp.hovered() {
            Stroke::new(2.0, icons::ACCENT)
        } else {
            Stroke::new(1.0, pal.chrome_border)
        };
        p.rect_stroke(cell, CornerRadius::same(8), border, StrokeKind::Inside);
        if resp.hovered() || tr_hover(ui, cell) {
            hover = Some(f.path.clone());
        }
        if resp.double_clicked() {
            open = Some(f.path.clone());
        }
        resp.on_hover_text("Wheel: zoom every picture · drag: move · double-click: open in the viewer");
    }
    if ptr.map(|m| grid.contains(m)).unwrap_or(false) {
        app.dups.hover = hover;
    }
    if let Some(p) = toggle {
        app.dups.toggle(&p);
    }
    if let Some(p) = open {
        app.dups.open = false;
        app.pending_open = Some(p);
    }
}

fn tr_hover(ui: &egui::Ui, r: Rect) -> bool {
    ui.ctx().input(|i| i.pointer.hover_pos()).map(|p| r.contains(p)).unwrap_or(false)
}

/// Confirmations and folder choices of the duplicate finder (after the panels).
pub fn window(app: &mut App, ctx: &egui::Context) {
    if !app.dups.open {
        return;
    }
    let mut do_recycle = false;
    let want_move = ctx.data_mut(|m| m.remove_temp::<bool>(egui::Id::unique("dup-want-move"))).unwrap_or(false);
    if app.dups.confirm_recycle {
        let n = app.dups.selected.len();
        let mut close = false;
        egui::Modal::new(egui::Id::unique("dup-recycle")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.label(egui::RichText::new("Move to the Recycle Bin?").font(icons::semibold(17.0)));
            ui.label(format!("{n} file(s) will be moved to the Recycle Bin. You can restore them from there."));
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(egui::RichText::new("Move to Recycle Bin").strong())).clicked() {
                    do_recycle = true;
                    close = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            });
        });
        if close {
            app.dups.confirm_recycle = false;
        }
    }
    if want_move {
        app.pick_folder("Move the selected files to", None, |a, c, dir| remove_selected(a, c, Some(dir)));
    }
    if do_recycle {
        remove_selected(app, ctx, None);
    }
    if app.dups.running() {
        app.dups.open = true;
    }
}
