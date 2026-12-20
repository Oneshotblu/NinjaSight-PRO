//! Batch image processing window: queue, settings, profiles, progress.

use crate::app::*;
use crate::batch::{self, ItemState, Progress, QueueItem};
use crate::dialogs::{encode_ui, preset_combo, spec_ui};
use crate::i18n::tr;
use crate::icons::{self};
use crate::imaging::{self, OutFormat};
use crate::settings::{BatchProfile, BatchSettings, ConflictPolicy, OutputMode, Settings};
use eframe::egui::{self, Align2, Color32, vec2};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

pub struct BatchUi {
    pub open: bool,
    pub items: Vec<QueueItem>,
    pub selected: HashSet<usize>,
    pub recursive: bool,
    pub settings: BatchSettings,
    pub progress: Option<Arc<Progress>>,
    pub profile_name: String,
    pub preset: String,
    pub keep_ratio: bool,
    pub confirm_replace: bool,
    pub replace_ack: bool,
    pub run_items: Vec<QueueItem>,
    /// Estimated output size per file (computed only when asked for).
    pub estimates: std::collections::HashMap<PathBuf, Result<u64, String>>,
    /// Settings the estimates were computed with.
    est_key: String,
    est_rx: Option<crossbeam_channel::Receiver<(PathBuf, Result<u64, String>)>>,
    est_pending: usize,
    est_cancel: Arc<std::sync::atomic::AtomicBool>,
}

fn settings_key(s: &BatchSettings) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

impl BatchUi {
    /// Starts estimating the output size of every queued file (in the background).
    pub fn start_estimates(&mut self, ctx: &egui::Context) {
        self.est_cancel.store(true, Ordering::SeqCst);
        self.est_cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.estimates.clear();
        self.est_key = settings_key(&self.settings);
        let items = self.items.clone();
        self.est_pending = items.len();
        let (tx, rx) = crossbeam_channel::unbounded();
        self.est_rx = Some(rx);
        let settings = Arc::new(self.settings.clone());
        let cancel = self.est_cancel.clone();
        let next = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let items = Arc::new(items);
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 4);
        for _ in 0..threads {
            let (tx, settings, cancel, next, items, ctx) = (tx.clone(), settings.clone(), cancel.clone(), next.clone(), items.clone(), ctx.clone());
            std::thread::spawn(move || loop {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let i = next.fetch_add(1, Ordering::SeqCst);
                let Some(it) = items.get(i) else { break };
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| batch::estimate_one(&settings, it))).unwrap_or_else(|_| Err("cannot be read".into()));
                let _ = tx.send((it.path.clone(), r));
                ctx.request_repaint();
            });
        }
    }

    fn poll_estimates(&mut self) {
        if let Some(rx) = &self.est_rx {
            while let Ok((p, r)) = rx.try_recv() {
                self.estimates.insert(p, r);
                self.est_pending = self.est_pending.saturating_sub(1);
            }
        }
    }

    pub fn estimates_current(&self) -> bool {
        !self.estimates.is_empty() && self.est_key == settings_key(&self.settings)
    }

    pub fn new(s: &Settings) -> Self {
        Self {
            estimates: Default::default(),
            est_key: String::new(),
            est_rx: None,
            est_pending: 0,
            est_cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            open: false,
            items: Vec::new(),
            selected: HashSet::new(),
            recursive: true,
            settings: s.batch.clone(),
            progress: None,
            profile_name: String::new(),
            preset: String::new(),
            keep_ratio: true,
            confirm_replace: false,
            replace_ack: false,
            run_items: Vec::new(),
        }
    }

    pub fn is_running(&self) -> bool {
        self.progress.as_ref().map(|p| !p.finished.load(Ordering::SeqCst)).unwrap_or(false)
    }

    pub fn poll(&mut self) {}

    pub fn add_path(&mut self, p: &Path, recursive: bool) {
        if self.is_running() {
            return;
        }
        let mut new = Vec::new();
        if p.is_dir() {
            batch::scan_folder(p, recursive, &mut new, p);
        } else if imaging::is_image_path(p) {
            let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
            new.push(QueueItem { path: p.to_path_buf(), root: p.parent().map(Path::to_path_buf), size });
        }
        for n in new {
            if !self.items.iter().any(|i| i.path == n.path) {
                // Files entering the queue start ticked, so they can be processed right away.
                self.selected.insert(self.items.len());
                self.items.push(n);
            }
        }
        self.progress = None;
    }

    /// Queues what the person chose: exactly those pictures, never the rest of their folder.
    /// Only with nothing chosen (and an empty queue) is the folder shown added whole.
    pub fn seed(&mut self, chosen: &[PathBuf], folder: Option<&Path>) {
        if !chosen.is_empty() {
            for p in chosen {
                self.add_path(p, false);
            }
        } else if let (true, Some(dir)) = (self.items.is_empty(), folder) {
            self.add_path(dir, false);
        }
    }
}

impl App {
    /// Pictures ticked in the image browser, in folder order.
    pub fn browser_choice(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = self.folder.iter().map(|e| e.path.clone()).filter(|p| self.browser.selected.contains(p)).collect();
        let extra: Vec<PathBuf> = self.browser.selected.iter().filter(|p| !v.contains(p)).cloned().collect();
        v.extend(extra);
        v
    }

    /// Opens Batch resize on the pictures chosen in the image browser, else on the folder shown.
    pub fn open_batch_for_choice(&mut self) {
        self.batch.open = true;
        let chosen = self.browser_choice();
        self.batch.seed(&chosen, self.folder_dir.as_deref());
    }
}

fn state_label(s: &ItemState) -> (String, Color32) {
    match s {
        ItemState::Queued => ("Queued".into(), Color32::GRAY),
        ItemState::Working => ("Working…".into(), icons::ACCENT),
        ItemState::Done { w, h, bytes, .. } => (format!("Done · {w}×{h} · {}", imaging::human_size(*bytes)), Color32::from_rgb(90, 190, 120)),
        ItemState::Skipped(m) => (format!("Skipped · {m}"), Color32::from_rgb(220, 180, 60)),
        ItemState::Failed(m) => (format!("Failed · {m}"), Color32::from_rgb(235, 90, 90)),
        ItemState::Cancelled => ("Cancelled".into(), Color32::GRAY),
    }
}

pub fn batch_window(app: &mut App, ctx: &egui::Context) {
    let mut open = app.batch.open;
    let presets = app.s.all_presets();
    let mut start = false;
    let running = app.batch.is_running();
    let screen = crate::chrome::dialog_area(ctx);
    // Files and folders are chosen in the image browser (after this window is drawn).
    let mut want_pick = 0u8;
    egui::Window::new(tr("Batch resize")).order(egui::Order::Foreground)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .fixed_size(vec2(1020.0f32.min(screen.width() - 40.0), 640.0f32.min(screen.height() - 150.0)))
        .default_pos(crate::chrome::dialog_area(ctx).center()).pivot(Align2::CENTER_CENTER).movable(true).constrain_to(crate::chrome::dialog_area(ctx))
        .show(ctx, |ui| {
            let b = &mut app.batch;
            b.poll_estimates();
            // Queue toolbar
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!running, |ui| {
                    if ui.button("Add files…").clicked() {
                        want_pick = 1;
                    }
                    if ui.button("Add folder…").clicked() {
                        want_pick = 2;
                    }
                    ui.checkbox(&mut b.recursive, "Include subfolders");
                    let estimating = b.est_pending > 0;
                    let label = if estimating { format!("Estimating… ({} left)", b.est_pending) } else { "Estimate output size".to_string() };
                    if ui
                        .add_enabled(!b.items.is_empty() && !estimating, egui::Button::new(label))
                        .on_hover_text("Calculates the approximate size of each file after processing with the current settings, shown next to its current size")
                        .clicked()
                    {
                        b.start_estimates(ctx);
                    }
                    if ui.add_enabled(!b.selected.is_empty(), egui::Button::new("Remove selected")).clicked() {
                        let sel = b.selected.clone();
                        let mut i = 0;
                        b.items.retain(|_| {
                            let keep = !sel.contains(&i);
                            i += 1;
                            keep
                        });
                        b.selected.clear();
                        b.progress = None;
                    }
                    if ui.button("Clear queue").clicked() {
                        b.items.clear();
                        b.selected.clear();
                        b.progress = None;
                    }
                });
                let total: u64 = b.items.iter().map(|i| i.size).sum();
                let mut t = format!("{} file(s) · {}", b.items.len(), imaging::human_size(total));
                if b.estimates_current() {
                    let est: u64 = b.estimates.values().filter_map(|r| r.as_ref().ok()).sum();
                    t.push_str(&format!("  →  ≈ {}", imaging::human_size(est)));
                }
                ui.label(egui::RichText::new(t).weak());
            });
            if !b.estimates.is_empty() && !b.estimates_current() && b.est_pending == 0 {
                ui.label(egui::RichText::new("Settings changed since the estimate: press “Estimate output size” again to update it.").size(11.5).color(Color32::from_rgb(220, 180, 60)));
            }
            ui.separator();
            // Progress and actions, pinned at the bottom of the window: the two
            // columns above take exactly the space that is left.
            egui::Panel::bottom("batch-actions")
                .show_separator_line(true)
                .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 6)))
                .show(ui, |ui| {
                if let Some(p) = b.progress.clone() {
                    let total = p.total.max(1);
                    let done = p.done.load(Ordering::Relaxed);
                    let failed = p.failed.load(Ordering::Relaxed);
                    let skipped = p.skipped.load(Ordering::Relaxed);
                    let completed = done + failed + skipped;
                    ui.add(egui::ProgressBar::new(completed as f32 / total as f32).show_percentage().animate(running));
                    let cur = p.current.lock().unwrap().clone();
                    let secs = p.elapsed_ms.load(Ordering::Relaxed) as f64 / 1000.0;
                    ui.label(format!(
                        "Total {}   ·   Completed {}   ·   Failed {}   ·   Skipped {}   ·   Remaining {}   ·   {:.1} s{}",
                        p.total,
                        done,
                        failed,
                        skipped,
                        p.total - completed.min(p.total),
                        secs,
                        if cur.is_empty() { String::new() } else { format!("   ·   {cur}") }
                    ));
                } else {
                    ui.label(egui::RichText::new("Originals are never changed unless you choose “Replace the original files”. Cancelling keeps every finished file intact.").weak());
                }
                ui.horizontal(|ui| {
                    if running {
                        if ui.button("Cancel").clicked() {
                            if let Some(p) = &b.progress {
                                p.cancel.store(true, Ordering::SeqCst);
                            }
                        }
                    } else {
                        let can = !b.items.is_empty() && (b.settings.output != OutputMode::Folder || b.settings.folder.is_some());
                        if ui.add_enabled(can, egui::Button::new(egui::RichText::new(format!("Start processing {} file(s)", b.items.len())).strong()).fill(icons::ACCENT)).clicked() {
                            if b.settings.output == OutputMode::Replace {
                                b.confirm_replace = true;
                                b.replace_ack = false;
                            } else {
                                start = true;
                            }
                        }
                        if b.settings.output == OutputMode::Folder && b.settings.folder.is_none() {
                            ui.label(egui::RichText::new("Choose an output folder first.").color(Color32::from_rgb(220, 180, 60)));
                        }
                    }
                    let out_dir = b.progress.as_ref().and_then(|p| {
                        p.states.lock().unwrap().iter().find_map(|s| match s {
                            ItemState::Done { output, .. } => Some(output.clone()),
                            _ => None,
                        })
                    });
                    if let Some(o) = out_dir {
                        if !running && ui.button("Show results in Explorer").clicked() {
                            crate::explorer::show_in_explorer(&o);
                        }
                    }
                });
                });
            let avail = ui.available_size();
            let bottom_h = 0.0;
            ui.horizontal_top(|ui| {
                // Queue list
                let list_w = (avail.x * 0.48).max(320.0);
                ui.allocate_ui_with_layout(vec2(list_w, avail.y - bottom_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_width(list_w);
                    let states = b.progress.as_ref().map(|p| p.states.lock().unwrap().clone());
                    let run_items = b.run_items.clone();
                    egui::ScrollArea::vertical().id_salt("queue").auto_shrink([false, false]).show(ui, |ui| {
                        if b.items.is_empty() {
                            ui.add_space(30.0);
                            ui.vertical_centered(|ui| {
                                ui.label(egui::RichText::new("Drop pictures or folders here").size(16.0));
                                ui.label(egui::RichText::new("JPG, PNG, WEBP, BMP, GIF, TIFF, TGA, HEIC/HEIF, AVIF, JPEG 2000 and camera RAW").weak());
                            });
                        }
                        egui::Grid::new("queue-grid").striped(true).num_columns(3).spacing([8.0, 4.0]).show(ui, |ui| {
                            for (i, it) in b.items.iter().enumerate() {
                                let mut sel = b.selected.contains(&i);
                                let name = it.path.file_name().unwrap_or_default().to_string_lossy().to_string();
                                if ui.checkbox(&mut sel, "").changed() {
                                    if sel {
                                        b.selected.insert(i);
                                    } else {
                                        b.selected.remove(&i);
                                    }
                                }
                                ui.label(name).on_hover_text(it.path.display().to_string());
                                let st = states.as_ref().and_then(|s| run_items.iter().position(|r| r.path == it.path).and_then(|j| s.get(j).cloned()));
                                match st {
                                    Some(s) => {
                                        let (t, c) = state_label(&s);
                                        ui.label(egui::RichText::new(t).color(c).size(12.0));
                                    }
                                    None => {
                                        let mut t = imaging::human_size(it.size);
                                        let mut tip = String::new();
                                        if b.est_key == settings_key(&b.settings) {
                                            match b.estimates.get(&it.path) {
                                                Some(Ok(n)) => t.push_str(&format!("  →  ≈ {}", imaging::human_size(*n))),
                                                Some(Err(e)) => {
                                                    t.push_str("  →  ?");
                                                    tip = e.clone();
                                                }
                                                None if b.est_pending > 0 => t.push_str("  →  …"),
                                                None => {}
                                            }
                                        }
                                        let r = ui.label(egui::RichText::new(t).weak().size(12.0));
                                        if !tip.is_empty() {
                                            r.on_hover_text(tip);
                                        }
                                    }
                                }
                                ui.end_row();
                            }
                        });
                    });
                });
                ui.separator();
                // Settings
                let col_h = avail.y - bottom_h;
                ui.allocate_ui_with_layout(vec2(ui.available_width(), col_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                    // As tall as the file list (the thin scroll bar shows there is more below).
                    egui::ScrollArea::vertical()
                        .id_salt("batch-settings")
                        .auto_shrink([false, false])
                        .min_scrolled_height(col_h)
                        .max_height(col_h)
                        .show(ui, |ui| {
                        ui.add_enabled_ui(!running, |ui| {
                            // Profiles
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new("Profile").strong());
                                egui::ComboBox::from_id_salt("profiles").width(170.0).selected_text(if b.profile_name.is_empty() { "(unsaved)".to_string() } else { b.profile_name.clone() }).show_ui(ui, |ui| {
                                    for p in &app.s.profiles {
                                        if ui.selectable_label(b.profile_name == p.name, &p.name).clicked() {
                                            b.profile_name = p.name.clone();
                                            b.settings = p.settings.clone();
                                        }
                                    }
                                });
                                ui.add(egui::TextEdit::singleline(&mut b.profile_name).desired_width(120.0).hint_text("name"));
                                if ui.add_enabled(!b.profile_name.trim().is_empty(), egui::Button::new("Save")).on_hover_text("Save these settings as a reusable profile").clicked() {
                                    let name = b.profile_name.trim().to_string();
                                    app.s.profiles.retain(|p| p.name != name);
                                    app.s.profiles.push(BatchProfile { name, settings: b.settings.clone() });
                                }
                                if ui.add_enabled(app.s.profiles.iter().any(|p| p.name == b.profile_name), egui::Button::new("Delete")).clicked() {
                                    let n = b.profile_name.clone();
                                    app.s.profiles.retain(|p| p.name != n);
                                    b.profile_name.clear();
                                }
                            });
                            ui.separator();
                            let s = &mut b.settings;
                            ui.checkbox(&mut s.resize_enabled, egui::RichText::new("Resize").strong());
                            if s.resize_enabled {
                                ui.horizontal(|ui| {
                                    ui.label("Preset");
                                    preset_combo(ui, "batch-preset", &mut s.resize, &presets, &mut b.preset);
                                });
                                spec_ui(ui, "batch-spec", &mut s.resize, &mut b.keep_ratio, None);
                            }
                            ui.separator();
                            ui.checkbox(&mut s.upscale, egui::RichText::new("Upscale (enlarge with detail recovery)").strong())
                                .on_hover_text("Enlarges every picture before the resize step. Processed entirely on this computer: nothing is uploaded.");
                            if s.upscale {
                                ui.horizontal(|ui| {
                                    ui.label("Enlarge");
                                    for f in [1.5f32, 2.0, 3.0, 4.0] {
                                        ui.selectable_value(&mut s.upscale_factor, f, format!("{f}×"));
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Detail");
                                    ui.add(egui::Slider::new(&mut s.upscale_detail, 0.0..=100.0).max_decimals(0));
                                });
                                ui.label(egui::RichText::new("Local processing only (no internet, no online service). Large factors take longer.").size(11.5).weak());
                            }
                            ui.separator();
                            ui.label(egui::RichText::new("Output format").strong());
                            encode_ui(ui, "batch-enc", &mut s.encode, true, true);
                            ui.checkbox(&mut s.auto_orient, "Rotate upright using EXIF orientation");
                            ui.checkbox(&mut s.keep_dates, "Keep the original files' dates (created, modified)")
                                .on_hover_text("Each new file gets the creation and modification dates of its original, so it sorts by date like the original");
                            ui.separator();
                            ui.label(egui::RichText::new("Watermarks").strong());
                            crate::watermark::ui_both(ui, "batch-wm", &mut s.watermark, &mut s.watermark2, &mut app.s.font_usage);
                            ui.separator();
                            ui.label(egui::RichText::new("Destination").strong());
                            ui.radio_value(&mut s.output, OutputMode::SameFolder, "Same folder as the original (with naming pattern)");
                            ui.horizontal(|ui| {
                                ui.radio_value(&mut s.output, OutputMode::SubFolder, "Sub-folder named");
                                ui.add_enabled(s.output == OutputMode::SubFolder, egui::TextEdit::singleline(&mut s.subfolder).desired_width(110.0));
                            });
                            ui.horizontal(|ui| {
                                ui.radio_value(&mut s.output, OutputMode::Folder, "Folder");
                                let label = s.folder.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "(choose…)".into());
                                if ui.add_enabled(s.output == OutputMode::Folder, egui::Button::new(label)).clicked() {
                                    want_pick = 3;
                                }
                            });
                            if s.output == OutputMode::Folder {
                                ui.checkbox(&mut s.keep_structure, "Recreate sub-folders");
                            }
                            ui.radio_value(&mut s.output, OutputMode::Replace, egui::RichText::new("Replace the original files (asks for confirmation)").color(Color32::from_rgb(235, 120, 90)));
                            ui.add_space(4.0);
                            egui::Grid::new("naming").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                                ui.label("Naming pattern");
                                ui.add_enabled(s.output != OutputMode::Replace, egui::TextEdit::singleline(&mut s.pattern).desired_width(200.0));
                                ui.end_row();
                                ui.label("Suffix");
                                ui.add_enabled(s.output != OutputMode::Replace, egui::TextEdit::singleline(&mut s.suffix).desired_width(200.0));
                                ui.end_row();
                                ui.label("If the file exists");
                                ui.horizontal(|ui| {
                                    ui.radio_value(&mut s.conflict, ConflictPolicy::Rename, "Add a number");
                                    ui.radio_value(&mut s.conflict, ConflictPolicy::Skip, "Skip");
                                    ui.radio_value(&mut s.conflict, ConflictPolicy::Overwrite, "Overwrite");
                                });
                                ui.end_row();
                                ui.label("Worker threads");
                                ui.add(egui::DragValue::new(&mut s.threads).range(0..=16).custom_formatter(|v, _| if v == 0.0 { "auto".into() } else { format!("{v}") }));
                                ui.end_row();
                            });
                            ui.label(egui::RichText::new("Tokens: {name} {suffix} {width} {height} {percent} {counter} {date} {format} {ext}").size(11.5).weak());
                            // Live examples
                            let examples = [("photo.jpg", 4032u32, 3024u32), ("IMG_0042.heic", 3024, 4032)];
                            for (ex, w, h) in examples {
                                let item = QueueItem { path: PathBuf::from("C:\\Photos").join(ex), root: Some(PathBuf::from("C:\\Photos")), size: 0 };
                                let fmt = s.encode.format.resolve(&imaging::ext_of(&item.path));
                                let (pw, ph) = batch::planned_size(s, w, h);
                                let plan = imaging::ResizePlan { width: pw, height: ph, crop: None };
                                let out = batch::output_path(s, &item, plan.width, plan.height, 0, fmt);
                                let shown = out.strip_prefix("C:\\Photos").map(|p| p.display().to_string()).unwrap_or_else(|_| out.display().to_string());
                                ui.label(egui::RichText::new(format!("{ex}  →  {shown}   ({}×{})", plan.width, plan.height)).size(12.0).color(icons::ACCENT));
                            }
                        });
                    });
                });
            });
        });
    match want_pick {
        1 => app.pick("Add pictures to the batch", crate::browser::PickKind::Open { multi: true, exts: imaging::IMAGE_EXTS.iter().map(|e| e.to_string()).collect() }, None, |a, _, v| {
            for p in v {
                a.batch.add_path(&p, false);
            }
        }),
        2 => app.pick_folder("Add a folder to the batch", None, |a, _, p| {
            let r = a.batch.recursive;
            a.batch.add_path(&p, r);
        }),
        3 => {
            let start = app.batch.settings.folder.clone();
            app.pick_folder("Output folder", start, |a, _, p| a.batch.settings.folder = Some(p));
        }
        _ => {}
    }
    if app.batch.confirm_replace {
        let mut close = false;
        egui::Modal::new(egui::Id::unique("replace-confirm")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(egui::RichText::new("Replace the original files?").font(icons::semibold(17.0)));
            ui.label(format!("{} original picture(s) will be overwritten with the processed version. This cannot be undone.", app.batch.items.len()));
            ui.checkbox(&mut app.batch.replace_ack, "I understand, replace the originals");
            ui.horizontal(|ui| {
                if ui.add_enabled(app.batch.replace_ack, egui::Button::new("Replace originals")).clicked() {
                    start = true;
                    close = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            });
        });
        if close {
            app.batch.confirm_replace = false;
        }
    }
    if start {
        let mut s = app.batch.settings.clone();
        if s.output == OutputMode::Replace {
            s.conflict = ConflictPolicy::Overwrite;
        }
        app.batch.run_items = app.batch.items.clone();
        app.batch.progress = Some(batch::start(app.batch.items.clone(), s, Some(ctx.clone())));
    }
    app.s.batch = app.batch.settings.clone();
    if !running {
        app.batch.open = open;
    }
    let _ = OutFormat::Original;
}
