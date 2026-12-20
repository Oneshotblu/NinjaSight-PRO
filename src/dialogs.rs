//! Single-image resize panel, export dialog, confirmations, welcome screen and
//! the dispatcher for all floating windows.

pub use crate::batch_ui::BatchUi;
pub use crate::settings_ui::{IntegrationUi, installer_ui};

use crate::app::*;
use crate::doc::Document;
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::imaging::{self, EncodeSettings, Filter, OutFormat, ResizeSpec, SizeMode};
use crate::settings::{Preset, Settings};
use eframe::egui::{self, Align2, Color32, CornerRadius, Rect, Stroke, StrokeKind, pos2, vec2};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Shared widgets for resize settings
// ---------------------------------------------------------------------------

pub fn preset_combo(ui: &mut egui::Ui, id: &str, spec: &mut ResizeSpec, presets: &[Preset], selected: &mut String) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(id).width(200.0).selected_text(if selected.is_empty() { "Custom".to_string() } else { selected.clone() }).show_ui(ui, |ui| {
        for p in presets {
            if ui.selectable_label(*selected == p.name, &p.name).clicked() {
                *selected = p.name.clone();
                spec.mode = p.mode;
                if p.mode == SizeMode::Percent {
                    spec.percent = p.percent;
                } else {
                    spec.width = p.width;
                    spec.height = p.height;
                }
                changed = true;
            }
        }
        if ui.selectable_label(selected.is_empty(), "Custom").clicked() {
            selected.clear();
        }
    });
    changed
}

/// Size controls. `src` is the source size used to keep the aspect ratio.
pub fn spec_ui(ui: &mut egui::Ui, id: &str, spec: &mut ResizeSpec, keep_ratio: &mut bool, src: Option<(u32, u32)>) -> bool {
    let before = spec.clone();
    egui::Grid::new(id).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
        ui.label("Mode");
        egui::ComboBox::from_id_salt((id, "mode")).width(220.0).selected_text(spec.mode.label()).show_ui(ui, |ui| {
            for m in SizeMode::ALL {
                ui.selectable_value(&mut spec.mode, m, m.label());
            }
        });
        ui.end_row();
        match spec.mode {
            SizeMode::Percent => {
                ui.label("Scale");
                ui.add(egui::Slider::new(&mut spec.percent, 1.0..=400.0).suffix(" %").max_decimals(1));
                ui.end_row();
            }
            SizeMode::Width | SizeMode::LongEdge => {
                ui.label(if spec.mode == SizeMode::Width { "Width" } else { "Longest side" });
                ui.add(egui::DragValue::new(&mut spec.width).range(1..=65000).suffix(" px"));
                ui.end_row();
            }
            SizeMode::Height => {
                ui.label("Height");
                ui.add(egui::DragValue::new(&mut spec.height).range(1..=65000).suffix(" px"));
                ui.end_row();
            }
            _ => {
                let (ow, oh) = (spec.width, spec.height);
                ui.label("Width");
                ui.add(egui::DragValue::new(&mut spec.width).range(1..=65000).suffix(" px"));
                ui.end_row();
                ui.label("Height");
                ui.add(egui::DragValue::new(&mut spec.height).range(1..=65000).suffix(" px"));
                ui.end_row();
                if spec.mode == SizeMode::Stretch {
                    ui.label("");
                    ui.checkbox(keep_ratio, "Keep original aspect ratio");
                    ui.end_row();
                    if *keep_ratio {
                        if let Some((sw, sh)) = src {
                            if spec.width != ow {
                                spec.height = ((spec.width as f64 * sh as f64 / sw.max(1) as f64).round() as u32).max(1);
                            } else if spec.height != oh {
                                spec.width = ((spec.height as f64 * sw as f64 / sh.max(1) as f64).round() as u32).max(1);
                            }
                        }
                    }
                }
            }
        }
        ui.label("");
        ui.checkbox(&mut spec.no_enlarge, "Don't enlarge smaller pictures");
        ui.end_row();
        if matches!(spec.mode, SizeMode::Fit | SizeMode::Fill | SizeMode::Stretch) {
            ui.label("");
            // Short label: the full one ran past the narrow Resize panel.
            ui.checkbox(&mut spec.match_orientation, "Swap for portrait pictures").on_hover_text("Pictures taller than wide use the width as height and the height as width");
            ui.end_row();
        }
        ui.label("Resampling");
        egui::ComboBox::from_id_salt((id, "filter")).width(220.0).selected_text(spec.filter.label()).show_ui(ui, |ui| {
            for f in Filter::ALL {
                ui.selectable_value(&mut spec.filter, f, f.label());
            }
        });
        ui.end_row();
        ui.label("Sharpen");
        ui.add(egui::Slider::new(&mut spec.sharpen, 0.0..=100.0).max_decimals(0)).on_hover_text("Sharpening after resizing (0 = off)");
        ui.end_row();
    });
    *spec != before
}

pub fn encode_ui(ui: &mut egui::Ui, id: &str, enc: &mut EncodeSettings, allow_original: bool, show_alpha_bg: bool) -> bool {
    encode_ui_for(ui, id, enc, allow_original, show_alpha_bg, None)
}

/// `src_ext`: extension of the one picture being saved, so "Same as original"
/// shows (and the estimate uses) the options of the format really written.
pub fn encode_ui_for(ui: &mut egui::Ui, id: &str, enc: &mut EncodeSettings, allow_original: bool, show_alpha_bg: bool, src_ext: Option<&str>) -> bool {
    let before = enc.clone();
    egui::Grid::new(id).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
        ui.label("Format");
        let shown = match (enc.format, src_ext) {
            (OutFormat::Original, Some(e)) => format!("Same as original ({})", OutFormat::Original.resolve(e).label()),
            (f, _) => f.label().to_string(),
        };
        egui::ComboBox::from_id_salt((id, "fmt")).width(220.0).selected_text(shown).show_ui(ui, |ui| {
            for f in OutFormat::ALL {
                if f == OutFormat::Original && !allow_original {
                    continue;
                }
                ui.selectable_value(&mut enc.format, f, f.label());
            }
        });
        ui.end_row();
        let effective = match (enc.format, src_ext) {
            (OutFormat::Original, Some(e)) => OutFormat::Original.resolve(e),
            (f, _) => f,
        };
        match effective {
            OutFormat::Bmp | OutFormat::Tiff => {
                ui.label(effective.label());
                ui.label(egui::RichText::new("Lossless: quality does not apply").weak());
                ui.end_row();
            }
            OutFormat::Jpeg | OutFormat::Original => {
                ui.label("JPEG quality");
                ui.add(egui::Slider::new(&mut enc.jpeg_quality, 1..=100));
                ui.end_row();
            }
            OutFormat::Webp => {
                ui.label("WEBP");
                ui.checkbox(&mut enc.webp_lossless, "Lossless");
                ui.end_row();
                if !enc.webp_lossless {
                    ui.label("WEBP quality");
                    ui.add(egui::Slider::new(&mut enc.webp_quality, 1..=100));
                    ui.end_row();
                }
            }
            OutFormat::Heic => {
                ui.label("HEIC quality");
                ui.add(egui::Slider::new(&mut enc.heic_quality, 1..=100));
                ui.end_row();
            }
            OutFormat::Png => {
                ui.label("PNG");
                ui.label(egui::RichText::new("Lossless").weak());
                ui.end_row();
            }
            OutFormat::Avif => {
                ui.label("AVIF quality");
                ui.add(egui::Slider::new(&mut enc.avif_quality, 1..=100));
                ui.end_row();
            }
            OutFormat::Jp2 => {
                ui.label("JPEG 2000");
                ui.label(egui::RichText::new("Lossless (.jp2)").weak());
                ui.end_row();
            }
            OutFormat::Gif => {
                ui.label("GIF");
                ui.label(egui::RichText::new("256 colours, single frame").weak());
                ui.end_row();
            }
            OutFormat::Tga => {
                ui.label("TGA");
                ui.label(egui::RichText::new("Uncompressed, with transparency").weak());
                ui.end_row();
            }
            OutFormat::Dng => {
                ui.label("DNG");
                ui.label(egui::RichText::new("Open RAW format (16-bit, lossless); the camera file is never overwritten").weak());
                ui.end_row();
            }
        }
        ui.label("Metadata");
        ui.checkbox(&mut enc.keep_exif, "Keep EXIF (camera, date, GPS)");
        ui.end_row();
        ui.label("");
        ui.checkbox(&mut enc.keep_icc, "Keep colour profile");
        ui.end_row();
        if show_alpha_bg || matches!(enc.format, OutFormat::Jpeg | OutFormat::Bmp | OutFormat::Original) {
            ui.label("Transparency");
            ui.horizontal(|ui| {
                ui.color_edit_button_srgb(&mut enc.background);
                ui.label(egui::RichText::new("background for JPEG/BMP").weak());
            });
            ui.end_row();
        }
    });
    *enc != before
}

// ---------------------------------------------------------------------------
// Single image resize (panel on the right)
// ---------------------------------------------------------------------------

pub struct ResizeUi {
    pub spec: ResizeSpec,
    pub enc: EncodeSettings,
    pub preset: String,
    pub keep_ratio: bool,
    pub include_annotations: bool,
    pub src: (u32, u32),
    pub src_bytes: u64,
    pub src_ext: String,
    pub estimate: Option<u64>,
    est_key: u64,
    est_rx: Option<crossbeam_channel::Receiver<(u64, u64)>>,
    pub new_preset: String,
    initialized: bool,
}

impl ResizeUi {
    pub fn new(s: &Settings) -> Self {
        Self {
            spec: s.resize_spec.clone(),
            enc: s.resize_encode.clone(),
            preset: s.default_preset.clone(),
            keep_ratio: true,
            include_annotations: true,
            src: (0, 0),
            src_bytes: 0,
            src_ext: String::new(),
            estimate: None,
            est_key: 0,
            est_rx: None,
            new_preset: String::new(),
            initialized: false,
        }
    }

    pub fn on_doc_changed(&mut self, doc: Option<&Document>, s: &Settings) {
        if !self.initialized {
            self.initialized = true;
            if let Some(p) = s.all_presets().iter().find(|p| p.name == s.default_preset) {
                self.spec.mode = p.mode;
                self.spec.width = p.width.max(1);
                self.spec.height = p.height.max(1);
                if p.mode == SizeMode::Percent {
                    self.spec.percent = p.percent;
                }
            }
        }
        if let Some(d) = doc {
            self.src = (d.display.width(), d.display.height());
            self.src_bytes = d.file_size;
            self.src_ext = std::path::Path::new(&d.original_name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        }
        self.est_key = 0;
        self.estimate = None;
    }
}

pub fn resize_overlay(app: &App, painter: &egui::Painter, img: Rect) {
    let plan = app.resize.spec.plan(app.resize.src.0, app.resize.src.1);
    let z = app.view.zoom;
    if let Some((x, y, w, h)) = plan.crop {
        let r = Rect::from_min_size(img.min + vec2(x as f32 * z, y as f32 * z), vec2(w as f32 * z, h as f32 * z));
        let shade = Color32::from_black_alpha(150);
        for b in [
            Rect::from_min_max(img.min, pos2(img.max.x, r.min.y)),
            Rect::from_min_max(pos2(img.min.x, r.max.y), img.max),
            Rect::from_min_max(pos2(img.min.x, r.min.y), pos2(r.min.x, r.max.y)),
            Rect::from_min_max(pos2(r.max.x, r.min.y), pos2(img.max.x, r.max.y)),
        ] {
            if b.is_positive() {
                painter.rect_filled(b, 0.0, shade);
            }
        }
        painter.rect_stroke(r, CornerRadius::ZERO, Stroke::new(1.5, icons::ACCENT), StrokeKind::Middle);
    }
    let label = format!("{} × {}  →  {} × {}", app.resize.src.0, app.resize.src.1, plan.width, plan.height);
    let pos = pos2(img.center().x, img.max.y.min(app.view.canvas.max.y - 90.0) - 14.0);
    let g = painter.layout_no_wrap(label, icons::semibold(14.0), Color32::WHITE);
    let r = Rect::from_center_size(pos, g.size() + vec2(20.0, 10.0));
    painter.rect_filled(r, CornerRadius::same(8), Color32::from_black_alpha(170));
    painter.galley(r.min + vec2(10.0, 5.0), g, Color32::WHITE);
}

fn spec_key(spec: &ResizeSpec, enc: &EncodeSettings, src: (u32, u32), ann: bool) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(spec).unwrap_or_default().hash(&mut h);
    serde_json::to_string(enc).unwrap_or_default().hash(&mut h);
    src.hash(&mut h);
    ann.hash(&mut h);
    h.finish()
}

pub fn resize_panel(app: &mut App, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let pal = icons::palette(app.dark());
    let presets = app.s.all_presets();
    let panel_w = 360.0f32.min(ui.max_rect().width() * 0.4).max(240.0);
    egui::Panel::right("resize")
        .show_separator_line(false)
        .resizable(false)
        .exact_size(panel_w)
        .frame(egui::Frame::new().fill(pal.chrome).inner_margin(egui::Margin::same(14)).outer_margin(crate::chrome::panel_top_margin(app, ui.ctx())).corner_radius(egui::CornerRadius { nw: 12, ne: 0, sw: 0, se: 0 }))
        .show(ui, |ui| {
            crate::chrome::below_window_controls(app, ui);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.horizontal(|ui| {
                    icons::paint(ui.painter(), Rect::from_min_size(ui.cursor().min + vec2(0.0, 2.0), vec2(20.0, 20.0)), Icon::Resize, pal.accent);
                    ui.add_space(26.0);
                    ui.label(egui::RichText::new(tr("Resize")).font(icons::semibold(18.0)));
                });
                let Some(doc) = app.doc.as_ref() else { return };
                let (sw, sh) = (doc.display.width(), doc.display.height());
                let has_ann = !doc.annotations.is_empty();
                let is_project = doc.is_project();
                let has_alpha = doc.has_alpha;
                ui.label(egui::RichText::new(format!("Original: {sw} × {sh} px · {} · {}", imaging::human_size(app.resize.src_bytes), doc.format)).color(pal.text_dim));
                ui.add_space(8.0);
                ui.label(egui::RichText::new("Preset").strong());
                let r = &mut app.resize;
                let mut changed = preset_combo(ui, "single-preset", &mut r.spec, &presets, &mut r.preset);
                ui.add_space(4.0);
                if spec_ui(ui, "single-spec", &mut r.spec, &mut r.keep_ratio, Some((sw, sh))) {
                    changed = true;
                    if !presets.iter().any(|p| p.name == r.preset && p.mode == r.spec.mode && (p.mode == SizeMode::Percent && p.percent == r.spec.percent || p.mode != SizeMode::Percent && p.width == r.spec.width && p.height == r.spec.height)) {
                        r.preset.clear();
                    }
                }
                ui.add_space(8.0);
                ui.label(egui::RichText::new("Output").strong());
                let src_ext = r.src_ext.clone();
                changed |= encode_ui_for(ui, "single-enc", &mut r.enc, true, has_alpha, Some(&src_ext));
                if has_ann {
                    ui.checkbox(&mut r.include_annotations, "Include annotations (flattened)");
                }
                ui.add_space(6.0);
                ui.label(egui::RichText::new("Watermarks").strong());
                crate::watermark::ui_both(ui, "single-wm", &mut app.s.watermark, &mut app.s.watermark2, &mut app.s.font_usage);
                let r = &mut app.resize;
                let _ = changed;

                // Result summary
                let plan = r.spec.plan(sw, sh);
                let fmt = r.enc.format.resolve(&r.src_ext);
                let key = spec_key(&r.spec, &r.enc, (sw, sh), r.include_annotations);
                if key != r.est_key {
                    r.est_key = key;
                    r.estimate = None;
                    let img = doc.display.clone();
                    let mut enc = r.enc.clone();
                    enc.format = fmt;
                    let (tx, rx) = crossbeam_channel::bounded(1);
                    r.est_rx = Some(rx);
                    let c = ctx.clone();
                    std::thread::spawn(move || {
                        let n = imaging::estimate_size(&img, plan.width, plan.height, &enc);
                        let _ = tx.send((key, n));
                        c.request_repaint();
                    });
                }
                if let Some(rx) = &r.est_rx {
                    if let Ok((k, n)) = rx.try_recv() {
                        if k == r.est_key {
                            r.estimate = Some(n);
                        }
                    }
                }
                ui.add_space(10.0);
                egui::Frame::new().fill(pal.hover).corner_radius(CornerRadius::same(10)).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let pct = plan.width as f64 / sw.max(1) as f64 * 100.0;
                    ui.label(egui::RichText::new(format!("{} × {} px", plan.width, plan.height)).font(icons::semibold(20.0)));
                    ui.label(format!("Scale {:.1}%{}   ·   {}", pct, if plan.crop.is_some() { " (cropped)" } else { "" }, fmt.label()));
                    ui.label(format!(
                        "Original file {}   ·   Estimated {}",
                        imaging::human_size(r.src_bytes),
                        r.estimate.map(|n| format!("≈ {}", imaging::human_size(n))).unwrap_or_else(|| "…".into())
                    ));
                });
                ui.add_space(10.0);
                let save = ui.add_sized([ui.available_width(), 34.0], egui::Button::new(egui::RichText::new(if has_ann && r.include_annotations { "Export resized annotated image…" } else { "Save resized copy…" }).strong()).fill(pal.accent));
                let save_clicked = save.on_hover_text("Writes a new file. The original picture is never modified.").clicked();
                let mut project_clicked = false;
                if has_ann || is_project {
                    project_clicked = ui
                        .add_sized([ui.available_width(), 30.0], egui::Button::new("Resize project (annotations stay editable)"))
                        .on_hover_text("Replaces the picture stored in the project with the resized one and scales all annotations. Undo is available.")
                        .clicked();
                }
                ui.add_space(6.0);
                let mut new_preset: Option<Preset> = None;
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut r.new_preset).hint_text("Preset name").desired_width(170.0));
                    if ui.add_enabled(!r.new_preset.trim().is_empty(), egui::Button::new("Save preset")).clicked() {
                        new_preset = Some(Preset { name: r.new_preset.trim().to_string(), mode: r.spec.mode, width: r.spec.width, height: r.spec.height, percent: r.spec.percent });
                    }
                });
                if let Some(p) = new_preset {
                    app.s.user_presets.retain(|x| x.name != p.name);
                    app.resize.preset = p.name.clone();
                    app.s.user_presets.push(p);
                    app.resize.new_preset.clear();
                }
                let chosen = app.browser.selected.len();
                if ui.button(if chosen > 0 { format!("Batch resize the {chosen} selected…") } else { "Batch resize this folder…".to_string() }).clicked() {
                    app.batch.settings.resize = app.resize.spec.clone();
                    app.batch.settings.encode = app.resize.enc.clone();
                    app.open_batch_for_choice();
                }
                ui.add_space(6.0);
                ui.label(egui::RichText::new("The original file is never overwritten.").size(12.0).color(pal.text_dim));

                // Remember choices as defaults.
                app.s.resize_spec = app.resize.spec.clone();
                app.s.resize_encode = app.resize.enc.clone();

                if save_clicked {
                    save_resized_copy(app, &ctx);
                }
                if project_clicked {
                    if plan.crop.is_some() {
                        app.error("“Fill and crop” cannot be applied to a project because it would cut annotations. Choose another mode.");
                    } else {
                        let spec = app.resize.spec.clone();
                        let r = app.doc.as_mut().map(|d| d.resize_project(plan.width, plan.height, spec.filter, spec.sharpen));
                        match r {
                            Some(Ok(())) => {
                                app.sprites.clear();
                                app.effects.clear();
                                app.refresh_texture(&ctx);
                                app.resize.on_doc_changed(app.doc.as_deref(), &app.s);
                                app.toast(&ctx, format!("Project picture resized to {} × {}. Save the project to keep it (Ctrl+S).", plan.width, plan.height));
                            }
                            Some(Err(e)) => app.error(e),
                            None => {}
                        }
                    }
                }
            });
        });
}

fn save_resized_copy(app: &mut App, _ctx: &egui::Context) {
    let Some(doc) = app.doc.as_ref() else { return };
    let r = &app.resize;
    let fmt = r.enc.format.resolve(&r.src_ext);
    let src_path = doc.path.clone().or(doc.project_path.clone());
    let stem = src_path
        .as_ref()
        .and_then(|p| p.file_stem())
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "image".into());
    let plan = r.spec.plan(doc.display.width(), doc.display.height());
    let suffix = if app.s.resize_suffix.is_empty() { format!("_{}", plan.width) } else { app.s.resize_suffix.clone() };
    let name = format!("{stem}{suffix}.{}", fmt.ext_for(&r.src_ext));
    let dir = app.s.resize_dest.clone().unwrap_or_else(|| match &src_path {
        Some(p) => crate::settings::output_folder_for(p, &app.s),
        None => app.dialog_dir().unwrap_or_default(),
    });
    let ext = fmt.ext_for(&r.src_ext).to_string();
    let mut exts: Vec<&str> = vec![ext.as_str()];
    if fmt.ext() != ext {
        exts.push(fmt.ext());
    }
    app.pick_save("Save resized copy", dir.join(name), &exts, save_resized_copy_to);
}

fn save_resized_copy_to(app: &mut App, ctx: &egui::Context, out: std::path::PathBuf) {
    let Some(doc) = app.doc.as_ref() else { return };
    let r = &app.resize;
    let fmt = r.enc.format.resolve(&r.src_ext);
    if Some(&out) == doc.path.as_ref() || Some(&out) == doc.project_path.as_ref() {
        app.error("Choose a different file name: NinjaSight Pro never overwrites the original picture.");
        return;
    }
    let display = doc.display.clone();
    let anns = if r.include_annotations { doc.annotations.clone() } else { Vec::new() };
    let spec = r.spec.clone();
    let mut enc = r.enc.clone();
    enc.format = fmt;
    let (wm, wm2) = (app.s.watermark.clone(), app.s.watermark2.clone());
    let meta = imaging::Metadata { exif: doc.exif.clone(), icc: doc.icc.clone(), keep_orientation_tag: false, source: None };
    app.spawn_task(ctx, "Saving resized copy…", move || {
        let base = if anns.iter().any(|a| a.visible) {
            crate::render::flatten(&display, &anns, display.width(), display.height(), Filter::Lanczos, true)
        } else {
            (*display).clone()
        };
        let mut img = imaging::apply_resize(&base, &spec);
        crate::watermark::apply_both(&mut img, &wm, &wm2);
        match imaging::encode(&img, &enc, &meta).and_then(|b| imaging::write_atomic(&out, &b).map(|_| b.len())) {
            Ok(n) => TaskResult::Done {
                msg: format!("Saved {} ({} × {}, {})", out.file_name().unwrap_or_default().to_string_lossy(), img.width(), img.height(), imaging::human_size(n as u64)),
                reveal: Some(out),
            },
            Err(e) => TaskResult::Failed(format!("The resized copy could not be saved.\n\n{e}")),
        }
    });
}

// ---------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Png,
    Jpeg,
    Webp,
    Pdf,
}

impl ExportFormat {
    fn label(self) -> &'static str {
        match self {
            ExportFormat::Png => "PNG",
            ExportFormat::Jpeg => "JPEG",
            ExportFormat::Webp => "WEBP",
            ExportFormat::Pdf => "PDF",
        }
    }
    fn out(self) -> OutFormat {
        match self {
            ExportFormat::Png => OutFormat::Png,
            ExportFormat::Jpeg | ExportFormat::Pdf => OutFormat::Jpeg,
            ExportFormat::Webp => OutFormat::Webp,
        }
    }
}

pub struct ExportUi {
    pub open: bool,
    pub multiple: bool,
    pub with_annotations: bool,
    pub format: ExportFormat,
    pub res_percent: f32,
    pub res_custom: bool,
    pub width: u32,
    pub quality: u8,
    pub page: String,
    pub landscape: Option<bool>,
    pub margin: f32,
    pub per_page: u32,
    pub captions: bool,
    pub files: Vec<PathBuf>,
}

impl ExportUi {
    pub fn new(s: &Settings) -> Self {
        Self {
            open: false,
            multiple: false,
            with_annotations: true,
            format: ExportFormat::Png,
            res_percent: 100.0,
            res_custom: false,
            width: 1920,
            quality: s.export_quality,
            page: s.pdf_page.clone(),
            landscape: s.pdf_landscape,
            margin: s.pdf_margin_mm,
            per_page: s.pdf_per_page,
            captions: s.pdf_captions,
            files: Vec::new(),
        }
    }

    fn target(&self, w: u32, h: u32) -> (u32, u32) {
        if self.res_custom {
            let nw = self.width.max(1);
            (nw, ((h as f64 * nw as f64 / w.max(1) as f64).round() as u32).max(1))
        } else {
            let k = (self.res_percent / 100.0).max(0.01) as f64;
            (((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1))
        }
    }
}

fn export_window(app: &mut App, ctx: &egui::Context) {
    let mut open = app.export.open;
    let mut run = false;
    let mut add_files = false;
    egui::Window::new(tr("Export")).order(egui::Order::Foreground)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(460.0)
        .default_pos(crate::chrome::dialog_area(ctx).center()).pivot(Align2::CENTER_CENTER).movable(true).constrain_to(crate::chrome::dialog_area(ctx))
        .show(ctx, |ui| {
            let e = &mut app.export;
            ui.horizontal(|ui| {
                ui.selectable_value(&mut e.multiple, false, "Current picture");
                ui.selectable_value(&mut e.multiple, true, "Several files");
            });
            ui.separator();
            if !e.multiple {
                ui.horizontal(|ui| {
                    ui.radio_value(&mut e.with_annotations, true, "With annotations (flattened)");
                    ui.radio_value(&mut e.with_annotations, false, "Original without annotations");
                });
            } else {
                ui.horizontal(|ui| {
                    if ui.button("Add files…").clicked() {
                        add_files = true;
                    }
                    if ui.button("Clear").clicked() {
                        e.files.clear();
                    }
                    ui.checkbox(&mut e.with_annotations, "Include annotations of projects");
                });
                egui::ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
                    if e.files.is_empty() {
                        ui.label(egui::RichText::new("Add pictures or .pvp projects (or drop them here).").weak());
                    }
                    let mut remove = None;
                    for (i, f) in e.files.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui.small_button("✕").clicked() {
                                remove = Some(i);
                            }
                            ui.label(f.file_name().unwrap_or_default().to_string_lossy());
                        });
                    }
                    if let Some(i) = remove {
                        e.files.remove(i);
                    }
                });
            }
            ui.separator();
            egui::Grid::new("export-grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                ui.label("Format");
                ui.horizontal(|ui| {
                    for f in [ExportFormat::Png, ExportFormat::Jpeg, ExportFormat::Webp, ExportFormat::Pdf] {
                        ui.selectable_value(&mut e.format, f, f.label());
                    }
                });
                ui.end_row();
                ui.label("Resolution");
                ui.horizontal(|ui| {
                    ui.radio_value(&mut e.res_custom, false, "Scale");
                    ui.add_enabled(!e.res_custom, egui::DragValue::new(&mut e.res_percent).range(1.0..=400.0).suffix(" %"));
                    ui.radio_value(&mut e.res_custom, true, "Width");
                    ui.add_enabled(e.res_custom, egui::DragValue::new(&mut e.width).range(16..=30000).suffix(" px"));
                });
                ui.end_row();
                if e.format != ExportFormat::Png {
                    ui.label("Quality");
                    ui.add(egui::Slider::new(&mut e.quality, 1..=100));
                    ui.end_row();
                }
                if e.format == ExportFormat::Pdf {
                    ui.label("Page size");
                    egui::ComboBox::from_id_salt("pdf-page").selected_text(e.page.clone()).show_ui(ui, |ui| {
                        for p in crate::pdf::PAGE_SIZES {
                            ui.selectable_value(&mut e.page, p.to_string(), if *p == "Fit" { "Fit to picture" } else { p });
                        }
                    });
                    ui.end_row();
                    ui.label("Orientation");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut e.landscape, None, "Automatic");
                        ui.radio_value(&mut e.landscape, Some(false), "Portrait");
                        ui.radio_value(&mut e.landscape, Some(true), "Landscape");
                    });
                    ui.end_row();
                    ui.label("Margins");
                    ui.add(egui::DragValue::new(&mut e.margin).range(0.0..=60.0).suffix(" mm"));
                    ui.end_row();
                    ui.label("Pictures per page");
                    ui.horizontal(|ui| {
                        for n in [1, 2, 4, 6, 9] {
                            ui.selectable_value(&mut e.per_page, n, n.to_string());
                        }
                    });
                    ui.end_row();
                    ui.label("");
                    ui.checkbox(&mut e.captions, "File name under each picture");
                    ui.end_row();
                }
            });
            if !e.multiple {
                if let Some(d) = &app.doc {
                    let (w, h) = e.target(d.display.width(), d.display.height());
                    ui.label(egui::RichText::new(format!("Output: {w} × {h} px")).weak());
                }
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let enabled = if e.multiple { !e.files.is_empty() } else { app.doc.is_some() };
                if ui.add_enabled(enabled, egui::Button::new(egui::RichText::new("Export…").strong()).fill(icons::palette(true).accent)).clicked() {
                    run = true;
                }
                ui.label(egui::RichText::new("Originals are never modified.").weak());
            });
        });
    app.export.open = open;
    app.s.export_quality = app.export.quality;
    app.s.pdf_page = app.export.page.clone();
    app.s.pdf_margin_mm = app.export.margin;
    app.s.pdf_per_page = app.export.per_page;
    app.s.pdf_captions = app.export.captions;
    app.s.pdf_landscape = app.export.landscape;
    if run {
        run_export(app, ctx, None);
    }
    if add_files {
        app.pick("Add files to export", crate::browser::PickKind::Open { multi: true, exts: vec![] }, None, |a, _, v| a.export.files.extend(v));
    }
}

/// `chosen`: the file (or folder, several pictures) picked in the image browser;
/// None asks for it first.
fn run_export(app: &mut App, ctx: &egui::Context, chosen: Option<std::path::PathBuf>) {
    let e = &app.export;
    let fmt = e.format;
    let quality = e.quality;
    let pdf_opts = crate::pdf::PdfOptions {
        page: e.page.clone(),
        landscape: e.landscape,
        margin_mm: e.margin,
        per_page: e.per_page,
        captions: e.captions,
        jpeg_quality: quality,
        title: String::new(),
    };
    let res_custom = e.res_custom;
    let res_percent = e.res_percent;
    let width = e.width;
    let with_ann = e.with_annotations;
    let target = move |w: u32, h: u32| -> (u32, u32) {
        if res_custom {
            let nw = width.max(1);
            (nw, ((h as f64 * nw as f64 / w.max(1) as f64).round() as u32).max(1))
        } else {
            let k = (res_percent / 100.0).max(0.01) as f64;
            (((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1))
        }
    };
    let enc = EncodeSettings { format: fmt.out(), jpeg_quality: quality, webp_quality: quality, webp_lossless: false, keep_exif: true, keep_icc: true, ..Default::default() };

    if !e.multiple {
        let Some(doc) = app.doc.as_ref() else { return };
        let stem = doc.path.as_ref().or(doc.project_path.as_ref()).and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "image".into());
        let ext = if fmt == ExportFormat::Pdf { "pdf" } else { fmt.out().ext() };
        let name = format!("{stem}{}.{ext}", if with_ann { "_annotated" } else { "_export" });
        let out = match chosen {
            Some(p) => p,
            None => {
                let dir = doc.path.as_ref().or(doc.project_path.as_ref()).map(|p| crate::settings::output_folder_for(p, &app.s)).unwrap_or_default();
                let ext = ext.to_string();
                app.pick_save("Export", dir.join(name), &[ext.as_str()], |a, c, p| run_export(a, c, Some(p)));
                return;
            }
        };
        if Some(&out) == doc.path.as_ref() || Some(&out) == doc.project_path.as_ref() {
            app.error("Choose a different file name: the original is never overwritten.");
            return;
        }
        let display = doc.display.clone();
        let anns = doc.annotations.clone();
        let meta = imaging::Metadata { exif: doc.exif.clone(), icc: doc.icc.clone(), keep_orientation_tag: false, source: None };
        let caption = stem.clone();
        app.export.open = false;
        app.spawn_task(ctx, "Exporting…", move || {
            let (w, h) = target(display.width(), display.height());
            let img = crate::render::flatten(&display, &anns, w, h, Filter::Lanczos, with_ann);
            let r = if fmt == ExportFormat::Pdf {
                let mut o = pdf_opts.clone();
                o.title = caption.clone();
                crate::pdf::write_pdf(&out, vec![(caption, img)], &o)
            } else {
                imaging::encode(&img, &enc, &meta).and_then(|b| imaging::write_atomic(&out, &b))
            };
            match r {
                Ok(()) => TaskResult::Done { msg: format!("Exported {} ({w} × {h})", out.file_name().unwrap_or_default().to_string_lossy()), reveal: Some(out) },
                Err(e) => TaskResult::Failed(format!("Export failed.\n\n{e}")),
            }
        });
        return;
    }

    // Several files
    let files = e.files.clone();
    if fmt == ExportFormat::Pdf {
        let out = match chosen {
            Some(p) => p,
            None => {
                let dir = files.first().map(|f| crate::settings::output_folder_for(f, &app.s)).or_else(|| app.dialog_dir()).unwrap_or_default();
                app.pick_save("Export PDF", dir.join("export.pdf"), &["pdf"], |a, c, p| run_export(a, c, Some(p)));
                return;
            }
        };
        app.export.open = false;
        app.spawn_task(ctx, "Creating PDF…", move || {
            let mut pages = Vec::new();
            let mut failed = Vec::new();
            for f in &files {
                match crate::services::load_document(f, 0, None) {
                    Ok(d) => {
                        let (w, h) = target(d.display.width(), d.display.height());
                        let img = d.flatten(w, h, Filter::Lanczos, with_ann);
                        pages.push((f.file_name().unwrap_or_default().to_string_lossy().to_string(), img));
                    }
                    Err(e) => failed.push(format!("{}: {e}", f.display())),
                }
            }
            let mut o = pdf_opts.clone();
            o.title = "NinjaSight Pro export".into();
            match crate::pdf::write_pdf(&out, pages, &o) {
                Ok(()) if failed.is_empty() => TaskResult::Done { msg: format!("PDF created: {}", out.file_name().unwrap_or_default().to_string_lossy()), reveal: Some(out) },
                Ok(()) => TaskResult::Failed(format!("PDF created, but some files were skipped:\n{}", failed.join("\n"))),
                Err(e) => TaskResult::Failed(format!("PDF export failed.\n\n{e}")),
            }
        });
    } else {
        let dir = match chosen {
            Some(p) => p,
            None => {
                let start = files.first().map(|f| crate::settings::output_folder_for(f, &app.s));
                app.pick_folder("Choose the output folder", start, |a, c, p| run_export(a, c, Some(p)));
                return;
            }
        };
        app.export.open = false;
        app.spawn_task(ctx, "Exporting files…", move || {
            let mut ok = 0;
            let mut failed = Vec::new();
            let mut last = None;
            for f in &files {
                let r = crate::services::load_document(f, 0, None).and_then(|d| {
                    let (w, h) = target(d.display.width(), d.display.height());
                    let img = d.flatten(w, h, Filter::Lanczos, with_ann);
                    let stem = f.file_stem().unwrap_or_default().to_string_lossy().to_string();
                    let out = imaging::unique_path(&dir.join(format!("{stem}_export.{}", enc.format.ext())));
                    let meta = imaging::Metadata { exif: d.exif.clone(), icc: d.icc.clone(), keep_orientation_tag: false, source: None };
                    imaging::encode(&img, &enc, &meta).and_then(|b| imaging::write_atomic(&out, &b)).map(|_| out)
                });
                match r {
                    Ok(p) => {
                        ok += 1;
                        last = Some(p);
                    }
                    Err(e) => failed.push(format!("{}: {e}", f.display())),
                }
            }
            if failed.is_empty() {
                TaskResult::Done { msg: format!("Exported {ok} file(s)"), reveal: last }
            } else {
                TaskResult::Failed(format!("Exported {ok} file(s). Some files failed:\n{}", failed.join("\n")))
            }
        });
    }
}

// ---------------------------------------------------------------------------
// Modals and the window dispatcher
// ---------------------------------------------------------------------------

pub fn windows(app: &mut App, ctx: &egui::Context) {
    crate::watermark::poll_pick_request(app, ctx);
    if app.export.open {
        export_window(app, ctx);
    }
    if app.batch.open {
        crate::batch_ui::batch_window(app, ctx);
    }
    if app.show_settings {
        crate::settings_ui::settings_window(app, ctx);
    }
    if app.show_browser {
        crate::browser::window(app, ctx);
    } else {
        app.browser.was_open = false;
        // Closed another way (B key, toolbar) while choosing = Cancel.
        if app.picking() {
            app.finish_pick(ctx, None);
        }
    }
    if app.show_help {
        crate::settings_ui::help_window(app, ctx);
    }
    if app.show_about {
        crate::settings_ui::about_window(app, ctx);
    }
    crate::screenshot::frame(app, ctx);

    // Delete the current file (Del key or right-click menu), after a confirmation.
    if let Some(path) = app.delete_confirm.clone() {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let r = egui::Modal::new(egui::Id::unique("delete-file")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(egui::RichText::new("Delete this picture?").font(icons::semibold(17.0)));
            ui.add_space(4.0);
            ui.label(format!("“{name}” will be moved to the Recycle Bin. You can restore it from there."));
            ui.add_space(10.0);
            let mut choice = 0;
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(egui::RichText::new("Delete").strong().color(Color32::WHITE)).fill(Color32::from_rgb(196, 60, 60))).clicked()
                    || ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    choice = 1;
                }
                if ui.button("Cancel").clicked() {
                    choice = 2;
                }
            });
            choice
        });
        match r.inner {
            1 => {
                app.delete_confirm = None;
                if app.current.as_ref() == Some(&path) {
                    app.delete_current_file(ctx);
                }
            }
            2 => app.delete_confirm = None,
            _ => {
                if r.should_close() {
                    app.delete_confirm = None;
                }
            }
        }
    }

    if let Some(c) = app.confirm.as_ref().map(|c| c.then.clone()) {
        let r = egui::Modal::new(egui::Id::unique("confirm")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.label(egui::RichText::new("Save your annotations?").font(icons::semibold(17.0)));
            ui.add_space(4.0);
            ui.label("This picture has annotations that are not saved in a project yet.");
            ui.add_space(10.0);
            let mut choice = 0;
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(egui::RichText::new("Save project").strong()).fill(icons::ACCENT)).clicked() {
                    choice = 1;
                }
                if ui.button("Don't save").clicked() {
                    choice = 2;
                }
                if ui.button("Cancel").clicked() {
                    choice = 3;
                }
            });
            choice
        });
        match r.inner {
            1 => {
                app.confirm = None;
                app.save_project(ctx, false, Some(c));
            }
            2 => {
                app.confirm = None;
                if let Some(d) = app.doc.as_mut() {
                    d.dirty = false;
                }
                app.clear_autosave();
                app.perform(ctx, c);
            }
            3 => app.confirm = None,
            _ => {}
        }
    }

    if let Some(msg) = app.error_modal.clone() {
        let r = egui::Modal::new(egui::Id::unique("error")).show(ctx, |ui| {
            ui.set_max_width(520.0);
            ui.label(egui::RichText::new("Something went wrong").font(icons::semibold(17.0)));
            ui.add_space(4.0);
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| ui.label(&msg));
            ui.add_space(8.0);
            ui.button("OK").clicked()
        });
        if r.inner || r.should_close() {
            app.error_modal = None;
        }
    }

    if let Some((title, msg)) = app.info_modal.clone() {
        let r = egui::Modal::new(egui::Id::unique("info")).show(ctx, |ui| {
            ui.set_max_width(520.0);
            ui.label(egui::RichText::new(&title).font(icons::semibold(17.0)));
            ui.add_space(4.0);
            ui.label(&msg);
            ui.add_space(8.0);
            ui.button("OK").clicked()
        });
        if r.inner || r.should_close() {
            app.info_modal = None;
        }
    }

    if let Some(items) = app.recovery.take() {
        let mut keep = true;
        let mut open: Option<(PathBuf, Option<PathBuf>)> = None;
        let mut discard: Vec<PathBuf> = Vec::new();
        egui::Modal::new(egui::Id::unique("recovery")).show(ctx, |ui| {
            ui.set_width(520.0);
            ui.label(egui::RichText::new("Recover unsaved work?").font(icons::semibold(17.0)));
            ui.label("NinjaSight Pro was closed unexpectedly. These annotations were saved automatically:");
            ui.add_space(6.0);
            for it in &items {
                ui.horizontal(|ui| {
                    ui.label(&it.info);
                    if ui.button("Recover").clicked() {
                        open = Some((it.pvp.clone(), it.project_path.clone()));
                    }
                    if ui.button("Discard").clicked() {
                        discard.push(it.pvp.clone());
                    }
                });
            }
            ui.add_space(8.0);
            if ui.button("Discard all").clicked() {
                for it in &items {
                    discard.push(it.pvp.clone());
                }
                keep = false;
            }
            if ui.button("Decide later").clicked() {
                keep = false;
            }
        });
        let mut remaining: Vec<RecoveryItem> = items.into_iter().filter(|i| !discard.contains(&i.pvp)).collect();
        for d in &discard {
            App::discard_recovery_file(d);
        }
        if let Some((pvp, project)) = open {
            // Copy to a stable location so the recovery file can be removed.
            let stable = crate::settings::recovery_dir().join(format!("recovered-{}.pvp", chrono::Local::now().format("%Y%m%d-%H%M%S")));
            if std::fs::copy(&pvp, &stable).is_ok() {
                App::discard_recovery_file(&pvp);
                remaining.retain(|i| i.pvp != pvp);
                let target = project.unwrap_or_else(|| dirs::document_dir().unwrap_or_default().join(stable.file_name().unwrap()));
                app.perform(ctx, Pending::Recover(stable, target));
                app.toast(ctx, "Recovered. Save the project (Ctrl+S) to keep it.");
            }
        }
        if keep && !remaining.is_empty() {
            app.recovery = Some(remaining);
        }
    }
}

// ---------------------------------------------------------------------------
// Welcome screen
// ---------------------------------------------------------------------------

pub fn welcome(app: &mut App, ui: &mut egui::Ui, rect: Rect) {
    let ctx = ui.ctx().clone();
    let pal = icons::palette(app.dark());
    let w = 900.0f32.min(rect.width() - 40.0);
    let h = 560.0f32.min(rect.height() - 40.0);
    let card = Rect::from_center_size(rect.center(), vec2(w, h));
    ui.scope_builder(egui::UiBuilder::new().max_rect(card).layout(egui::Layout::top_down(egui::Align::Center)), |ui| {
        ui.add_space(8.0);
        // Logo
        let (lr, _) = ui.allocate_exact_size(vec2(96.0, 96.0), egui::Sense::hover());
        let logo = icons::logo(ui.ctx());
        ui.painter().image(logo.id(), lr, Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        ui.add_space(10.0);
        ui.label(egui::RichText::new("NinjaSight Pro").font(icons::semibold(34.0)).color(pal.text));
        ui.label(egui::RichText::new("Open instantly · View naturally · Annotate precisely · Resize efficiently").size(15.0).color(pal.text_dim));
        ui.label(egui::RichText::new(crate::updates::version_label()).size(12.0).color(pal.text_dim));
        ui.add_space(22.0);
        // Four tiles in centred rows (4 per row on wide windows, 2 on small screens).
        // Pictures are opened through the Image browser (no separate "Open image").
        use crate::shortcuts::{Action, Keymap};
        let key = |a: Action| Keymap::bindings(&app.s.shortcuts, a);
        let tiles: [(Icon, &str, &str, String, u8); 4] = [
            (Icon::Folder, "Image browser", "Browse with thumbnails", key(Action::OpenFolder), 1),
            (Icon::Project, "Open project", "Editable .pvp projects", key(Action::OpenProject), 2),
            (Icon::Batch, "Batch resize", "Hundreds at once", key(Action::Batch), 3),
            (Icon::Duplicate, "Find duplicates", "Identical or similar", key(Action::Find), 4),
        ];
        let gap = 12.0;
        let per_row = if w >= 4.0 * 150.0 + 3.0 * gap + 8.0 { 4 } else { 2 };
        let tile_w = ((w - (per_row as f32 - 1.0) * gap - 8.0) / per_row as f32).min(200.0);
        // Width of a full row of tiles: the screenshot note and the recent projects line up with it.
        let mut tiles_rect: Option<Rect> = None;
        let mut clicked: Option<u8> = None;
        for row in tiles.chunks(per_row) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(gap, gap);
                let total = row.len() as f32 * tile_w + (row.len() as f32 - 1.0) * gap;
                ui.add_space(((ui.available_width() - total) / 2.0 - gap).max(0.0));
                for (icon, title, sub, k, id) in row {
                    let k = k.replace(", ", "  ·  ");
                    // The shortcut is written on the tile itself (no pop-up hint).
                    let tr_ = icons::tile_button_key(ui, *icon, title, sub, &k, tile_w);
                    tiles_rect = Some(tiles_rect.map_or(tr_.rect, |r: Rect| r.union(tr_.rect)));
                    if tr_.clicked() {
                        clicked = Some(*id);
                    }
                }
            });
            ui.add_space(gap - 6.0);
        }
        // Left edge and width of the tiles as drawn (the note and the projects line up with them).
        let (tiles_left, tiles_total) = tiles_rect.map(|r| (r.min.x, r.width())).unwrap_or((card.min.x, w));
        match clicked {
            Some(1) => app.do_action(&ctx, crate::shortcuts::Action::OpenFolder),
            Some(2) => app.do_action(&ctx, crate::shortcuts::Action::OpenProject),
            Some(3) => app.batch.open = true,
            Some(4) => app.do_action(&ctx, crate::shortcuts::Action::Find),
            _ => {}
        }
        // Reminder of the screenshot function and its current shortcut.
        {
            let hk = app.s.shot.hotkey.trim().to_string();
            let keys = if hk.is_empty() { "no shortcut set".to_string() } else { hk.replace(',', "  or  ") };
            let when = if app.s.shot.always_ready { "anywhere, even when NinjaSight Pro is closed" } else { "anywhere while NinjaSight Pro is open" };
            // As wide as the row of tiles above (same left and right edges).
            let note_w = tiles_total;
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space((tiles_left - ui.cursor().min.x).max(0.0));
                let resp = egui::Frame::new()
                    .fill(pal.accent.gamma_multiply(0.12))
                    .stroke(egui::Stroke::new(1.0, pal.accent.gamma_multiply(0.5)))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        // Inner margins (2 × 12) and the 1-point border on each side.
                        ui.set_width(note_w - 26.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let (ir, _) = ui.allocate_exact_size(vec2(22.0, 22.0), egui::Sense::hover());
                            icons::paint(ui.painter(), ir, Icon::Camera, pal.accent);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    ui.label(egui::RichText::new("Screenshot:").font(icons::semibold(13.0)).color(pal.text));
                                    ui.label(egui::RichText::new(format!(" {keys} ")).font(icons::semibold(13.0)).color(pal.accent_text).background_color(pal.accent));
                                    ui.label(egui::RichText::new(when).size(12.5).color(pal.text_dim));
                                });
                                // One line per mouse button, in the colour of its frame.
                                let lines: [(&str, Color32, &str); 3] = [
                                    ("Left drag:", pal.accent, "free area of any size · Shift = square · Space = whole desktop · M = one monitor"),
                                    ("Right drag:", Color32::from_rgb(235, 70, 70), "snaps to 1:1, 3:2, 4:3, 16:9, 16:10, 21:9, 32:9… (red frame)"),
                                    ("Middle (wheel) drag:", Color32::from_rgb(40, 190, 90), "paper sizes A4 / A3 / A5, Letter, Legal, Tabloid, portrait or landscape (green frame)"),
                                ];
                                for (head, col, text) in lines {
                                    let mut job = egui::text::LayoutJob::default();
                                    job.append(head, 0.0, egui::TextFormat { font_id: icons::semibold(11.5), color: col, ..Default::default() });
                                    job.append(text, 6.0, egui::TextFormat { font_id: egui::FontId::proportional(11.5), color: pal.text_dim, ..Default::default() });
                                    ui.label(job);
                                }
                                ui.label(egui::RichText::new("Then save, copy or edit it. Change the keys in Settings › Screenshot.").size(11.5).color(pal.text_dim));
                            });
                        });
                    });
                let r = ui.interact(resp.response.rect, ui.scope_id().with("shot-note"), egui::Sense::click());
                if r.on_hover_text("Open the screenshot settings").clicked() {
                    app.show_settings = true;
                    app.settings_tab = crate::settings_ui::TAB_SCREENSHOT;
                }
            });
        }
        ui.add_space(14.0);
        if app.s.show_recent_projects {
            // The last 6 projects in two columns lined up with the tiles above,
            // each with a preview on the left of its name.
            let list: Vec<PathBuf> = app.s.recent_projects.clone().into_iter().filter(|p| p.exists()).take(6).collect();
            let all_w = tiles_total;
            let col_gap = gap;
            let col_w = (all_w - col_gap) / 2.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space((tiles_left - ui.cursor().min.x).max(0.0));
                ui.allocate_ui_with_layout(vec2(all_w, 200.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_width(all_w);
                    ui.label(egui::RichText::new(tr("Recent projects")).font(icons::semibold(14.0)).color(pal.text));
                    ui.add_space(4.0);
                    if list.is_empty() {
                        ui.label(egui::RichText::new("Projects you save will appear here.").color(pal.text_dim));
                    }
                    let top = ui.cursor().min;
                    let rows = list.len().div_ceil(2);
                    ui.allocate_exact_size(vec2(all_w, rows as f32 * 42.0), egui::Sense::hover());
                    for (i, p) in list.into_iter().enumerate() {
                        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                        let dir = p.parent().map(|d| d.display().to_string()).unwrap_or_default();
                        // Filled row by row: left column, then right column.
                        let (c, r) = (i % 2, i / 2);
                        let row = Rect::from_min_size(top + vec2(c as f32 * (col_w + col_gap), r as f32 * 42.0), vec2(col_w, 40.0));
                        let resp = ui.interact(row, ui.scope_id().with(("recent-project", i)), egui::Sense::click());
                        let painter = ui.painter().with_clip_rect(row);
                        let painter = &painter;
                        if resp.hovered() {
                            painter.rect_filled(row, CornerRadius::same(6), pal.hover);
                        }
                        let thumb_r = Rect::from_min_size(row.min + vec2(4.0, 3.0), vec2(48.0, 34.0));
                        if let Some((tex, s)) = app.thumbs.get(&p) {
                            let sz = vec2(s[0] as f32, s[1] as f32);
                            let k = (thumb_r.width() / sz.x).min(thumb_r.height() / sz.y);
                            painter.image(tex.id(), Rect::from_center_size(thumb_r.center(), sz * k), Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                        } else {
                            painter.rect_filled(thumb_r, CornerRadius::same(4), pal.hover);
                            icons::paint(painter, Rect::from_center_size(thumb_r.center(), vec2(16.0, 16.0)), Icon::Project, pal.text_dim);
                        }
                        painter.text(pos2(row.min.x + 62.0, row.center().y - 8.0), egui::Align2::LEFT_CENTER, &name, icons::semibold(13.0), pal.text);
                        painter.text(pos2(row.min.x + 62.0, row.center().y + 9.0), egui::Align2::LEFT_CENTER, &dir, egui::FontId::proportional(11.0), pal.text_dim);
                        if resp.on_hover_text(p.display().to_string()).clicked() {
                            app.pending_open = Some(p.clone());
                        }
                    }
                });
            });
        }
        if !crate::explorer::running_installed() && !crate::settings::is_portable() && !crate::explorer::is_registered() {
            ui.add_space(6.0);
            if ui.link("Install NinjaSight Pro and add it to Windows Explorer…").clicked() {
                app.show_settings = true;
                app.settings_tab = 5;
            }
        }
    });
    // Footer, in the interface blue, centred at the bottom of the page.
    let footer = "Drop pictures or folders here  ·  HEIC/HEIF built in, no extensions needed  ·  Works fully offline";
    ui.painter().text(pos2(rect.center().x, rect.max.y - 16.0), egui::Align2::CENTER_BOTTOM, footer, egui::FontId::proportional(12.5), pal.accent);
    let _ = Arc::new(0);
}
