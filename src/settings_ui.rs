//! Settings window, Explorer integration and installer, image browser,
//! keyboard shortcut reference and About.

use crate::app::*;
use crate::explorer::{self, IntegrationOptions};
use crate::i18n::tr;
use crate::icons;
use crate::imaging::{self, Filter, OutFormat};
use crate::settings::{self, SortMode, Startup, Theme, WindowMode, ZoomMode};
use crate::shortcuts::{Action, Keymap};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, pos2, vec2};
use std::path::PathBuf;

pub struct IntegrationUi {
    pub opts: IntegrationOptions,
    pub start_menu: bool,
    pub desktop: bool,
    pub message: String,
    pub done: Option<PathBuf>,
    /// Install for every user of the PC (Program Files, needs administrator rights).
    pub all_users: bool,
    /// Waiting for the elevated installer started for all users.
    pub waiting_elevated: Option<explorer::InstallJob>,
    /// Installer: keep the screenshot shortcut always ready (background helper).
    pub shot_ready: bool,
    shot_applied: bool,
    /// Installer: an earlier installation was found (looked up once).
    existing: Option<Option<explorer::ExistingInstall>>,
    /// Installer: show every option instead of the one-click update.
    full_form: bool,
    /// Installer: this run is an update of an earlier installation.
    updating: bool,
    /// Update of both copies: the copy for the current user is already done
    /// (this program), the one for all users is being updated with administrator rights.
    after_elevated: Option<PathBuf>,
    /// Setup: waiting for the open NinjaSight windows to close (since, what to do then).
    closing: Option<(std::time::Instant, SetupAction)>,
    /// When the last window was seen gone (the programs get a moment to end).
    closing_clear: Option<std::time::Instant>,
    /// Update done: when the "closes in N s" countdown started (None = not counting).
    done_at: Option<std::time::Instant>,
    /// "Keep open" was clicked: the window no longer closes by itself.
    stay_open: bool,
    /// This account can ask Windows for administrator permission (see `explorer::can_elevate`).
    can_elevate: bool,
    /// The last installation was for all users: if it fails, offer "Install only for me instead".
    offer_user: bool,
    /// What the last Start was (the done page only talks about a leftover all-users copy after an install).
    last_action: Option<SetupAction>,
    /// The elevated removal of the all-users copy was started from the done page.
    machine_removal: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SetupAction {
    /// One-click update of every installed copy.
    Update,
    /// Installation with the choices of the full form.
    Install,
}

/// Starts an update / installation: the open NinjaSight Pro windows are asked to
/// close first (as their close button does), so the old program is not running
/// while it is replaced; then the work begins.
fn begin(g: &mut IntegrationUi, ctx: &egui::Context, action: SetupAction) {
    g.message.clear();
    if crate::winsys::marker_exists(crate::winsys::APP_MARKER) {
        crate::winsys::close_windows_of(&crate::winsys::other_instances());
        g.closing = Some((std::time::Instant::now(), action));
        g.closing_clear = None;
        ctx.request_repaint();
    } else {
        run_action(g, ctx, action);
    }
}

fn run_action(g: &mut IntegrationUi, ctx: &egui::Context, action: SetupAction) {
    g.last_action = Some(action);
    match action {
        SetupAction::Update => run_update(g, ctx),
        SetupAction::Install => run_install(g, ctx),
    }
}

/// Updates every installed copy: the one for the current user directly, the one
/// for all users with administrator rights (one Windows prompt).
fn run_update(g: &mut IntegrationUi, ctx: &egui::Context) {
    g.updating = true;
    g.message.clear();
    let installs = explorer::all_installs();
    let user = installs.iter().find(|i| !i.all_users);
    let machine = installs.iter().find(|i| i.all_users);
    let opts_of = |i: &explorer::ExistingInstall| explorer::InstallOptions { integration: i.options, start_menu: i.start_menu, desktop: i.desktop };
    // The copy for the current user first (no prompt)…
    let mut user_done: Option<PathBuf> = None;
    if let Some(u) = user {
        explorer::set_all_users(false);
        match explorer::install(&opts_of(u)) {
            Ok(p) => user_done = Some(p),
            Err(err) => g.message = err,
        }
    }
    // …then the copy for all users, with administrator rights.
    match machine {
        Some(m) if g.message.is_empty() => {
            g.desktop = m.desktop;
            g.message = if user.is_some() { "Updated for you. Confirm the Windows prompt to update the copy for all users too…".into() } else { "Confirm the Windows prompt to update…".into() };
            g.after_elevated = user_done;
            g.offer_user = false;
            g.waiting_elevated = Some(explorer::install_all_users_elevated(&opts_of(m), Some(ctx.clone()), false));
        }
        _ => {
            if user_done.is_some() {
                g.done = user_done;
            }
        }
    }
}

/// Installs with the choices of the full form.
fn run_install(g: &mut IntegrationUi, ctx: &egui::Context) {
    g.updating = matches!(g.existing, Some(Some(_)));
    let o = explorer::InstallOptions { integration: g.opts, start_menu: g.start_menu, desktop: g.desktop };
    g.offer_user = g.all_users;
    if g.all_users {
        g.message = "Confirm the Windows prompt to install for all users…".into();
        // The copy installed for the current user (if any) moves to Program Files.
        g.waiting_elevated = Some(explorer::install_all_users_elevated(&o, Some(ctx.clone()), true));
    } else {
        explorer::set_all_users(false);
        match explorer::install(&o) {
            Ok(p) => g.done = Some(p),
            Err(e) => g.message = e,
        }
    }
}

impl IntegrationUi {
    /// Checks the background all-users installation. Returns the installed program when it finished.
    pub fn poll_elevated(&mut self) -> Option<PathBuf> {
        let r = self.waiting_elevated.as_ref()?.lock().unwrap().take()?;
        self.waiting_elevated = None;
        match r {
            Ok((p, moved)) => {
                self.offer_user = false;
                self.message = format!(
                    "Installed for all users in {}{}{}",
                    p.parent().map(|d| d.display().to_string()).unwrap_or_default(),
                    if self.desktop { " · shortcut added to the desktop of all users" } else { "" },
                    if moved { " · the copy that was installed only for you was removed (your settings were kept)" } else { "" }
                );
                Some(p)
            }
            Err(e) => {
                self.message = e;
                None
            }
        }
    }
}

impl IntegrationUi {
    pub fn new() -> Self {
        let can_elevate = explorer::can_elevate();
        let all_users = explorer::default_all_users(can_elevate, explorer::user_copy_exists(), explorer::machine_installed());
        Self { opts: explorer::current_options().unwrap_or_default(), start_menu: true, desktop: false, message: String::new(), done: None, all_users, can_elevate, offer_user: false, last_action: None, machine_removal: false, waiting_elevated: None, shot_ready: true, shot_applied: false, existing: None, full_form: false, updating: false, after_elevated: None, closing: None, closing_clear: None, done_at: None, stay_open: false }
    }
}

// Settings pages (numbers kept from earlier versions, e.g. `--show settings:6`).
pub const TAB_VIEWER: usize = 0;
pub const TAB_ANNOTATION: usize = 1;
pub const TAB_RESIZER: usize = 2;
pub const TAB_GENERAL: usize = 3;
pub const TAB_SHORTCUTS: usize = 4;
pub const TAB_INTEGRATION: usize = 5;
pub const TAB_SCREENSHOT: usize = 6;
pub const TAB_COLLAGE: usize = 7;
pub const TAB_UPDATES: usize = 8;

fn collage_tab(app: &mut App, ui: &mut egui::Ui) {
    let mut pick_folder = false;
    let shot_folder = app.s.shot.folder.clone().unwrap_or_else(crate::screenshot::default_folder);
    let effective = app.s.collage_folder();
    let c = &mut app.s.collage;
    ui.label(egui::RichText::new("Where collages are saved and how they are named.").weak());
    ui.add_space(4.0);
    egui::Grid::new("collage-settings").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
        ui.label("Folder");
        ui.horizontal(|ui| {
            if c.folder.is_some() {
                ui.label(egui::RichText::new(effective.display().to_string()).strong());
                if ui.button("Change…").clicked() {
                    pick_folder = true;
                }
                if ui.small_button("Use screenshot folder").on_hover_text(format!("Same as screenshots ({})", shot_folder.display())).clicked() {
                    c.folder = None;
                }
            } else {
                ui.label(egui::RichText::new(format!("Same as screenshots ({})", effective.display())).strong());
                if ui.button("Change…").clicked() {
                    pick_folder = true;
                }
            }
        });
        ui.end_row();
        ui.label("File name");
        ui.vertical(|ui| {
            ui.add(egui::TextEdit::singleline(&mut c.pattern).desired_width(300.0));
            ui.label(egui::RichText::new("{date}  {time}  {counter}  {count} = number of pictures  {layout} = grid, row, column, arranged").size(11.5).weak());
            let example = c.file_name(1, 4, "grid", "jpg");
            ui.label(egui::RichText::new(format!("Example: {example}")).size(11.5));
        });
        ui.end_row();
        ui.label("Saving");
        ui.vertical(|ui| {
            ui.radio_value(&mut c.ask, false, "Save directly in the folder with this name");
            ui.radio_value(&mut c.ask, true, "Ask every time (image browser, with this folder and name suggested)");
        });
        ui.end_row();
        ui.label("Afterwards");
        ui.checkbox(&mut c.open_after, "Open the new collage in the viewer");
        ui.end_row();
    });
    if pick_folder {
        let start = Some(app.s.collage_folder()).filter(|d| d.is_dir());
        app.pick_folder("Folder for collages", start, |a, _, p| a.s.collage.folder = Some(p));
    }
}

fn tab_button(ui: &mut egui::Ui, current: &mut usize, i: usize, label: &str) {
    if ui.selectable_label(*current == i, tr(label)).clicked() {
        *current = i;
    }
}

pub fn settings_window(app: &mut App, ctx: &egui::Context) {
    let mut open = app.show_settings;
    // One steady width for every tab, wide enough for the tab row on one line
    // (before, the window changed width from tab to tab and the tabs wrapped).
    let area = crate::chrome::dialog_area(ctx);
    let w = 900.0f32.min(area.width() - 40.0).max(480.0);
    egui::Window::new(tr("Settings")).order(egui::Order::Foreground)
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_size(vec2(w, (area.height() - 40.0).clamp(400.0, 1000.0)))
        .min_width(w)
        .default_pos(crate::chrome::dialog_area(ctx).center()).pivot(Align2::CENTER_CENTER).movable(true).constrain_to(crate::chrome::dialog_area(ctx))
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                let t = &mut app.settings_tab;
                // General → Viewer → Screenshot → Annotation → Collage → Resizer → Shortcuts → Windows integration → Updates.
                tab_button(ui, t, TAB_GENERAL, "General");
                tab_button(ui, t, TAB_VIEWER, "Viewer");
                tab_button(ui, t, TAB_SCREENSHOT, "Screenshot");
                tab_button(ui, t, TAB_ANNOTATION, "Annotation");
                tab_button(ui, t, TAB_COLLAGE, "Collage");
                tab_button(ui, t, TAB_RESIZER, "Resizer");
                tab_button(ui, t, TAB_SHORTCUTS, "Shortcuts");
                tab_button(ui, t, TAB_INTEGRATION, "Windows integration");
                tab_button(ui, t, TAB_UPDATES, "Updates");
            });
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match app.settings_tab {
                TAB_VIEWER => viewer_tab(app, ui),
                TAB_ANNOTATION => annotation_tab(app, ui),
                TAB_RESIZER => resizer_tab(app, ui),
                TAB_GENERAL => general_tab(app, ui, ctx),
                TAB_SHORTCUTS => shortcuts_tab(app, ui),
                TAB_SCREENSHOT => screenshot_tab(app, ui),
                TAB_COLLAGE => collage_tab(app, ui),
                TAB_UPDATES => updates_tab(app, ui, ctx),
                _ => integration_tab(app, ui),
            });
        });
    app.show_settings = open;
    if !open {
        ctx.data_mut(|d| d.remove_temp::<std::sync::Arc<std::sync::Mutex<Option<u64>>>>(egui::Id::unique("thumb-cache-size")));
    }
}

fn viewer_tab(app: &mut App, ui: &mut egui::Ui) {
    let s = &mut app.s;
    egui::Grid::new("viewer-grid").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
        ui.label("Background colour");
        ui.color_edit_button_srgb(&mut s.bg_color);
        ui.end_row();
        ui.label("Background opacity");
        ui.add(egui::Slider::new(&mut s.bg_opacity, 0.3..=1.0));
        ui.end_row();
        ui.label("Window size");
        ui.vertical(|ui| {
            ui.radio_value(&mut s.window_mode, WindowMode::Overlay, "Overlay covering the screen (photo-viewer style)");
            ui.radio_value(&mut s.window_mode, WindowMode::Large, "Large window (85% of the screen)");
            ui.radio_value(&mut s.window_mode, WindowMode::Medium, "Medium window (65% of the screen)");
            ui.radio_value(&mut s.window_mode, WindowMode::Floating, "Overlay with transparent background: the screen behind stays visible (videos keep playing)");
            ui.label(egui::RichText::new("Applies the next time a viewer opens.").weak());
        });
        ui.end_row();
        ui.label("Fullscreen");
        ui.vertical(|ui| {
            ui.checkbox(&mut s.start_fullscreen, "Always start in fullscreen");
            ui.checkbox(&mut s.fullscreen_black, "Black background in fullscreen");
        });
        ui.end_row();
        ui.label("Window");
        ui.checkbox(&mut s.always_on_top, "Always on top of other windows");
        ui.end_row();
        ui.label("Default zoom");
        ui.vertical(|ui| {
            ui.radio_value(&mut s.default_zoom, ZoomMode::FitLarge, "Fit large pictures, small ones at 100%");
            ui.radio_value(&mut s.default_zoom, ZoomMode::Fit, "Always fit to the window");
            ui.radio_value(&mut s.default_zoom, ZoomMode::Actual, "Always 100%");
        });
        ui.end_row();
        ui.label("Mouse wheel zoom");
        ui.add(egui::Slider::new(&mut s.wheel_sensitivity, 0.2..=3.0).text("sensitivity"));
        ui.end_row();
        ui.label("");
        ui.checkbox(&mut s.smooth_zoom, "Smooth (animated) zoom");
        ui.end_row();
        ui.label("Toolbar");
        ui.horizontal(|ui| {
            ui.checkbox(&mut s.toolbar_autohide, "Hide after");
            ui.add_enabled(s.toolbar_autohide, egui::DragValue::new(&mut s.autohide_secs).range(0.5..=30.0).suffix(" s inactivity"));
        });
        ui.end_row();
        ui.label("Overlay");
        ui.vertical(|ui| {
            ui.checkbox(&mut s.show_info, "Show file information");
            ui.checkbox(&mut s.show_thumbstrip, "Show thumbnail strip");
            ui.checkbox(&mut s.close_on_backdrop_click, "Close the viewer when clicking outside the picture");
        });
        ui.end_row();
        ui.label("Folder order");
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("sort").selected_text(format!("{:?}", s.sort)).show_ui(ui, |ui| {
                ui.selectable_value(&mut s.sort, SortMode::Name, "Name");
                ui.selectable_value(&mut s.sort, SortMode::Modified, "Modified");
                ui.selectable_value(&mut s.sort, SortMode::Size, "Size");
                ui.selectable_value(&mut s.sort, SortMode::Type, "Type");
            });
            ui.checkbox(&mut s.sort_desc, "Descending");
        });
        ui.end_row();
        ui.label("");
        ui.checkbox(&mut s.include_projects_in_folder, "Include .pvp projects when browsing a folder");
        ui.end_row();
    });
}

fn annotation_tab(app: &mut App, ui: &mut egui::Ui) {
    let s = &mut app.s;
    let st = &mut s.ann_style;
    ui.label(egui::RichText::new("Sizes are in screen points when the picture fits the window, so they look the same on small and large photos.").weak());
    ui.add_space(6.0);
    egui::Grid::new("ann-grid").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
        ui.label("Line colour");
        ui.color_edit_button_srgba_unmultiplied(&mut st.stroke);
        ui.end_row();
        ui.label("Fill colour");
        ui.color_edit_button_srgba_unmultiplied(&mut st.fill);
        ui.end_row();
        ui.label("Line thickness");
        ui.add(egui::DragValue::new(&mut st.width).range(0.5..=60.0).speed(0.1));
        ui.end_row();
        ui.label("Opacity");
        ui.add(egui::Slider::new(&mut st.opacity, 0.05..=1.0));
        ui.end_row();
        ui.label("Font");
        egui::ComboBox::from_id_salt("def-font").selected_text(st.font.clone()).show_ui(ui, |ui| {
            for f in crate::fonts::families() {
                ui.selectable_value(&mut st.font, f.clone(), f);
            }
        });
        ui.end_row();
        ui.label("Font size");
        ui.add(egui::DragValue::new(&mut st.font_size).range(4.0..=200.0).speed(0.2));
        ui.end_row();
        ui.label("Text colour");
        ui.color_edit_button_srgba_unmultiplied(&mut st.text_color);
        ui.end_row();
        ui.label("Text background");
        ui.color_edit_button_srgba_unmultiplied(&mut st.text_bg);
        ui.end_row();
        ui.label("Text border");
        ui.horizontal(|ui| {
            ui.checkbox(&mut st.border, "");
            ui.color_edit_button_srgba_unmultiplied(&mut st.border_color);
        });
        ui.end_row();
        ui.label("Numbering style");
        ui.horizontal(|ui| {
            ui.radio_value(&mut s.numbering, crate::annot::NumberStyle::Numeric, "1, 2, 3");
            ui.radio_value(&mut s.numbering, crate::annot::NumberStyle::Letters, "A, B, C");
            ui.radio_value(&mut s.numbering, crate::annot::NumberStyle::Roman, "I, II, III");
        });
        ui.end_row();
        ui.label("Highlighter colour");
        ui.color_edit_button_srgba_unmultiplied(&mut s.highlighter_color);
        ui.end_row();
        ui.label("Highlight area colour");
        ui.color_edit_button_srgba_unmultiplied(&mut s.highlight_fill);
        ui.end_row();
    });
    ui.add_space(8.0);
    if ui.button("Reset annotation defaults").clicked() {
        let d = settings::Settings::default();
        s.ann_style = d.ann_style;
        s.highlighter_color = d.highlighter_color;
        s.highlight_fill = d.highlight_fill;
        s.numbering = d.numbering;
    }
}

fn resizer_tab(app: &mut App, ui: &mut egui::Ui) {
    let presets = app.s.all_presets();
    let mut pick_dest = false;
    let s = &mut app.s;
    egui::Grid::new("rs-grid").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
        ui.label("Default output format");
        egui::ComboBox::from_id_salt("rs-fmt").selected_text(s.resize_encode.format.label()).show_ui(ui, |ui| {
            for f in OutFormat::ALL {
                ui.selectable_value(&mut s.resize_encode.format, f, f.label());
            }
        });
        ui.end_row();
        ui.label("Default JPEG quality");
        ui.add(egui::Slider::new(&mut s.resize_encode.jpeg_quality, 1..=100));
        ui.end_row();
        ui.label("Default preset");
        egui::ComboBox::from_id_salt("rs-preset").selected_text(s.default_preset.clone()).show_ui(ui, |ui| {
            for p in &presets {
                ui.selectable_value(&mut s.default_preset, p.name.clone(), &p.name);
            }
        });
        ui.end_row();
        ui.label("Resampling");
        egui::ComboBox::from_id_salt("rs-filter").selected_text(s.resize_spec.filter.label()).show_ui(ui, |ui| {
            for f in Filter::ALL {
                ui.selectable_value(&mut s.resize_spec.filter, f, f.label());
            }
        });
        ui.end_row();
        ui.label("Destination folder");
        ui.horizontal(|ui| {
            let label = s.resize_dest.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "Same folder as the picture".into());
            if ui.button(label).clicked() {
                pick_dest = true;
            }
            if s.resize_dest.is_some() && ui.small_button("✕").clicked() {
                s.resize_dest = None;
            }
        });
        ui.end_row();
        ui.label("File name suffix");
        ui.text_edit_singleline(&mut s.resize_suffix);
        ui.end_row();
        ui.label("Metadata");
        ui.vertical(|ui| {
            ui.checkbox(&mut s.resize_encode.keep_exif, "Keep EXIF");
            ui.checkbox(&mut s.resize_encode.keep_icc, "Keep colour profile");
        });
        ui.end_row();
    });
    ui.separator();
    ui.label(egui::RichText::new("Your presets").strong());
    let mut remove = None;
    for (i, p) in s.user_presets.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(format!("{}  ({})", p.name, if p.mode == imaging::SizeMode::Percent { format!("{}%", p.percent) } else { format!("{} × {}", p.width, p.height) }));
            if ui.small_button("Delete").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        s.user_presets.remove(i);
    }
    if s.user_presets.is_empty() {
        ui.label(egui::RichText::new("Save presets from the Resize panel.").weak());
    }
    ui.separator();
    ui.label(egui::RichText::new("Batch profiles").strong());
    let mut remove = None;
    for (i, p) in s.profiles.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(format!("{}  ({} · {})", p.name, p.settings.resize.describe(), p.settings.encode.format.label()));
            if ui.small_button("Delete").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        s.profiles.remove(i);
    }
    if s.profiles.is_empty() {
        ui.label(egui::RichText::new("Save profiles from the Batch window.").weak());
    }
    if pick_dest {
        let start = app.s.resize_dest.clone();
        app.pick_folder("Default destination folder", start, |a, _, p| a.s.resize_dest = Some(p));
    }
}

/// Current size of the thumbnail cache, computed on a background thread once
/// when the page opens (never on every frame).
fn thumb_cache_size_text(ctx: &egui::Context) -> String {
    let id = egui::Id::unique("thumb-cache-size");
    let slot = match ctx.data(|d| d.get_temp::<std::sync::Arc<std::sync::Mutex<Option<u64>>>>(id)) {
        Some(s) => s,
        None => {
            let s = std::sync::Arc::new(std::sync::Mutex::new(None));
            let s2 = s.clone();
            let c2 = ctx.clone();
            std::thread::spawn(move || {
                let n = crate::services::dir_size(&crate::services::thumb_cache_dir());
                if let Ok(mut g) = s2.lock() {
                    *g = Some(n);
                }
                c2.request_repaint();
            });
            ctx.data_mut(|d| d.insert_temp(id, s.clone()));
            s
        }
    };
    match slot.lock().ok().and_then(|g| *g) {
        Some(n) => format!("Current folder size: {}", fmt_bytes(n)),
        None => "Current folder size: …".to_string(),
    }
}

fn fmt_bytes(n: u64) -> String {
    crate::imaging::human_size(n)
}

fn general_tab(app: &mut App, ui: &mut egui::Ui, ctx: &egui::Context) {
    let mut theme_changed = false;
    let mut lang_changed = false;
    let mut thumb_pruned = false;
    {
        let s = &mut app.s;
        egui::Grid::new("gen-grid").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
            ui.label("Appearance");
            ui.horizontal(|ui| {
                theme_changed |= ui.radio_value(&mut s.theme, Theme::Dark, "Dark").changed();
                theme_changed |= ui.radio_value(&mut s.theme, Theme::Light, "Light").changed();
            });
            ui.end_row();
            ui.label("Interface scale");
            theme_changed |= ui.add(egui::Slider::new(&mut s.ui_scale, 0.75..=2.0).step_by(0.05)).drag_stopped();
            ui.end_row();
            ui.label("Language");
            egui::ComboBox::from_id_salt("lang").selected_text(s.language.clone()).show_ui(ui, |ui| {
                for (code, name) in crate::i18n::languages() {
                    lang_changed |= ui.selectable_value(&mut s.language, code.clone(), name).changed();
                }
            });
            ui.end_row();
            ui.label("At startup");
            ui.vertical(|ui| {
                ui.radio_value(&mut s.startup, Startup::Welcome, "Show the start screen");
                ui.radio_value(&mut s.startup, Startup::LastFolder, "Open the last folder");
                ui.radio_value(&mut s.startup, Startup::OpenDialog, "Show the Open dialog");
            });
            ui.end_row();
            ui.label("Recent items");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut s.max_recent).range(1..=50));
                if ui.button("Clear recent files and projects").clicked() {
                    s.recent_files.clear();
                    s.recent_projects.clear();
                }
            });
            ui.end_row();
            ui.label("Automatic recovery");
            ui.horizontal(|ui| {
                ui.checkbox(&mut s.auto_recovery, "Save unsaved annotations every");
                ui.add_enabled(s.auto_recovery, egui::DragValue::new(&mut s.recovery_interval_secs).range(5..=600).suffix(" s"));
            });
            ui.end_row();
            ui.label("Start screen");
            ui.checkbox(&mut s.show_recent_projects, "Show the last 5 projects");
            ui.end_row();
            ui.label("Small screens");
            ui.checkbox(&mut s.compact_auto, "Shrink the interface automatically on low resolutions (e.g. 1366 × 768)");
            ui.end_row();
            ui.label("Thumbnail cache");
            ui.horizontal(|ui| {
                let r = ui.add(egui::DragValue::new(&mut s.thumb_cache_mb).range(50..=20000).suffix(" MB"));
                if r.changed() && crate::services::set_thumb_limit_mb(s.thumb_cache_mb) {
                    thumb_pruned = true;
                }
            });
            ui.end_row();
            ui.label("Cache size");
            ui.label(egui::RichText::new(thumb_cache_size_text(ui.ctx())).weak());
            ui.end_row();
            ui.label("Data folder");
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(settings::data_dir().display().to_string()).weak());
                    if ui.small_button("Open").clicked() {
                        let _ = std::process::Command::new("explorer.exe").arg(settings::data_dir()).spawn();
                    }
                });
                if !settings::data_writable() {
                    ui.label(egui::RichText::new("This folder cannot be written: settings are not saved. Reinstall for the current user or check the folder permissions.").color(Color32::from_rgb(235, 110, 90)));
                } else if let Some(n) = settings::data_dir_note() {
                    ui.label(egui::RichText::new(n).size(12.0).weak());
                }
            });
            ui.end_row();
            ui.label("Mode");
            ui.label(if settings::is_portable() { "Portable (settings stored next to the program)" } else { "Installed (settings stored in your user profile)" });
            ui.end_row();
        });
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Privacy: NinjaSight Pro never connects to the internet. No accounts, uploads or telemetry.").weak());
    }
    if thumb_pruned {
        // Lowered: prune in the background, then refresh the folder size label.
        let ctx = ctx.clone();
        let dir = crate::services::thumb_cache_dir();
        let limit = app.s.thumb_cache_mb as u64 * 1024 * 1024;
        std::thread::spawn(move || {
            crate::services::prune_thumbs(&dir, limit);
            ctx.data_mut(|d| d.remove_temp::<std::sync::Arc<std::sync::Mutex<Option<u64>>>>(egui::Id::unique("thumb-cache-size")));
            ctx.request_repaint();
        });
    }
    if theme_changed {
        icons::apply_theme(ctx, app.s.theme == Theme::Dark, app.s.ui_scale);
    }
    if lang_changed {
        crate::i18n::set_language(&app.s.language);
    }
}

fn screenshot_tab(app: &mut App, ui: &mut egui::Ui) {
    let pal = icons::palette(app.dark());
    ui.label(egui::RichText::new("Screen capture").font(icons::semibold(16.0)));
    ui.label(egui::RichText::new("Capture the whole work area (all monitors), one monitor, or an area you draw: left drag = free, right drag = common ratios (1:1, 3:2, 16:9, 32:9…), middle drag = paper sizes (A4, Letter…). The area can then be moved and resized.").color(pal.text_dim));
    ui.add_space(6.0);
    let mut ready = app.s.shot.always_ready;
    if ui
        .checkbox(&mut ready, format!("Always ready: {} works even when NinjaSight Pro is closed", app.s.shot.hotkey))
        .on_hover_text("A tiny helper starts with Windows and waits for the shortcut; it uses almost no memory and no processor time.")
        .changed()
    {
        app.s.shot.always_ready = ready;
        // Saved first: the helper reads the settings when it starts.
        let _ = app.s.save();
        if let Err(e) = crate::shotd::apply(ready, &crate::shotd::helper_exe()) {
            app.error(e);
        } else {
            app.toast(ui.ctx(), if ready { "The screenshot shortcut is now always ready" } else { "The screenshot shortcut works only while NinjaSight Pro is open" });
        }
    }
    let running = crate::winsys::marker_exists(crate::winsys::HELPER_MARKER);
    ui.label(
        egui::RichText::new(if app.s.shot.always_ready {
            if running { "Helper running: the shortcut also works when NinjaSight Pro is closed." } else { "The helper starts with Windows (or click the option off and on to start it now)." }
        } else {
            "Off: the shortcut works only while a NinjaSight Pro window is open."
        })
        .size(12.0)
        .color(pal.text_dim),
    );
    ui.add_space(6.0);
    egui::Grid::new("shot-grid").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
        ui.label("System-wide shortcut");
        ui.horizontal(|ui| {
            if app.shot.recording_hotkey {
                ui.label(egui::RichText::new("Press the keys together (e.g. Ctrl+Shift+S)… Esc cancels").color(icons::ACCENT));
            } else {
                let mut txt = app.s.shot.hotkey.clone();
                let r = ui.add(egui::TextEdit::singleline(&mut txt).desired_width(150.0));
                if r.changed() {
                    app.s.shot.hotkey = txt;
                }
                if r.lost_focus() {
                    let h = crate::winsys::Hotkey::parse(&app.s.shot.hotkey);
                    crate::winsys::set_hotkey(h);
                }
                if ui.button("Record").on_hover_text("Click, then press the key combination (several keys allowed)").clicked() {
                    app.shot.recording_hotkey = true;
                }
                if ui.small_button("Default").clicked() {
                    app.s.shot.hotkey = "Ctrl+Shift+X".into();
                    crate::winsys::set_hotkey(crate::winsys::Hotkey::parse("Ctrl+Shift+X"));
                }
            }
        });
        ui.end_row();
        ui.label("");
        let valid = crate::winsys::Hotkey::parse(&app.s.shot.hotkey).is_some();
        ui.label(egui::RichText::new(if valid { "Works even when NinjaSight Pro is in the background. Combine Ctrl, Alt, Shift and Win with a key, or use PrintScreen / F1–F24." } else { "This shortcut is not valid." }).size(12.0).color(if valid { pal.text_dim } else { Color32::from_rgb(235, 110, 90) }));
        ui.end_row();
        ui.label("Burst mode");
        ui.vertical(|ui| {
            ui.checkbox(&mut app.s.shot.burst.enabled, "Burst screenshot: every click inside a chosen area saves a picture")
                .on_hover_text("Choose an area the same way as a screenshot; the screen is not frozen, so a video keeps playing. A thin frame marks the area (outside it, so it is not in the pictures); each left click inside saves the area. Clicks outside go to the other programs as usual.");
            ui.label(egui::RichText::new("Start / stop it with the shortcut below or from the camera menu; Esc or Stop ends it. Clicks inside the area are taken by burst mode.").size(12.0).color(pal.text_dim));
        });
        ui.end_row();
        ui.label("Burst shortcut");
        ui.add_enabled_ui(app.s.shot.burst.enabled, |ui| {
            ui.horizontal(|ui| {
                if app.shot.recording_burst_hotkey {
                    ui.label(egui::RichText::new("Press the keys together… Esc cancels").color(icons::ACCENT));
                } else {
                    ui.add(egui::TextEdit::singleline(&mut app.s.shot.burst.hotkey).desired_width(150.0));
                    if ui.button("Record").on_hover_text("Click, then press the key combination").clicked() {
                        app.shot.recording_burst_hotkey = true;
                    }
                    if ui.small_button("Default").clicked() {
                        app.s.shot.burst.hotkey = crate::settings::BurstSettings::default().hotkey;
                    }
                    if crate::winsys::Hotkey::parse(&app.s.shot.burst.hotkey).is_none() {
                        ui.label(egui::RichText::new("This shortcut is not valid.").size(12.0).color(Color32::from_rgb(235, 110, 90)));
                    }
                }
            });
        });
        ui.end_row();
        ui.label("Burst folder");
        ui.add_enabled_ui(app.s.shot.burst.enabled, |ui| {
            ui.horizontal(|ui| {
                let f = app.s.shot.burst_folder();
                ui.label(egui::RichText::new(f.display().to_string()).weak());
                if app.s.shot.burst.folder.is_none() {
                    ui.label(egui::RichText::new("(same as the screenshot folder)").size(11.5).weak());
                }
                if ui.small_button("Choose…").clicked() {
                    app.pick_folder("Folder for burst screenshots", Some(f.clone()).filter(|d| d.is_dir()), |a, _, p| a.s.shot.burst.folder = Some(p));
                }
                if app.s.shot.burst.folder.is_some() && ui.small_button("Default").clicked() {
                    app.s.shot.burst.folder = None;
                }
            });
        });
        ui.end_row();
        ui.label("Screenshot folder");
        ui.horizontal(|ui| {
            let f = app.s.shot.folder.clone().unwrap_or_else(crate::screenshot::default_folder);
            ui.label(egui::RichText::new(f.display().to_string()).weak());
            ui.label(egui::RichText::new(format!("(button: {})", crate::screenshot::save_label(Some(&f)))).size(11.5).weak());
            if ui.small_button("Choose…").clicked() {
                app.pick_folder("Folder for screenshots", Some(f.clone()).filter(|d| d.is_dir()), |a, _, p| a.s.shot.folder = Some(p));
            }
            if app.s.shot.folder.is_some() && ui.small_button("Default").clicked() {
                app.s.shot.folder = None;
            }
        });
        ui.end_row();
        ui.label("File name");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut app.s.shot.pattern).desired_width(220.0));
            ui.label(egui::RichText::new("{date} {time} {counter}").size(12.0).weak());
        });
        ui.end_row();
        ui.label("Format");
        ui.horizontal(|ui| {
            ui.radio_value(&mut app.s.shot.png, true, "PNG (lossless)");
            ui.radio_value(&mut app.s.shot.png, false, "JPEG");
            if !app.s.shot.png {
                ui.add(egui::Slider::new(&mut app.s.shot.quality, 50..=100).text("quality"));
            }
        });
        ui.end_row();
        ui.label("While capturing");
        ui.vertical(|ui| {
            ui.label(egui::RichText::new("The NinjaSight window, when open, is always part of the capture.").size(12.0).weak());
            ui.horizontal(|ui| {
                ui.label("Delay");
                ui.add(egui::DragValue::new(&mut app.s.shot.delay_ms).range(50..=5000).suffix(" ms"));
            });
            ui.checkbox(&mut app.s.shot.auto_clipboard, "Always copy the capture to the clipboard");
        });
        ui.end_row();
        ui.label("HDR monitors");
        ui.vertical(|ui| {
            ui.checkbox(&mut app.s.shot.hdr_fix, "Correct captures from HDR monitors automatically (washed-out or too bright pictures)")
                .on_hover_text("Also available for any picture: Edit › Photo panel › HDR fix");
            ui.add_enabled(app.s.shot.hdr_fix, egui::Slider::new(&mut app.s.shot.hdr_strength, 5.0..=100.0).max_decimals(0).text("strength (50 = standard)"));
        });
        ui.end_row();
    });
    ui.add_space(8.0);
    if ui.add(egui::Button::new("Take a screenshot now").fill(icons::ACCENT)).clicked() {
        app.show_settings = false;
        app.shot.menu_open = true;
    }
}

fn shortcuts_tab(app: &mut App, ui: &mut egui::Ui) {
    ui.label(egui::RichText::new("Click “Record” and press the new key combination. Several shortcuts can be separated by commas.").weak());
    ui.add_space(6.0);
    let mut rebuild = false;
    egui::Grid::new("keys").striped(true).num_columns(3).spacing([12.0, 6.0]).show(ui, |ui| {
        for &a in Action::ALL {
            ui.label(tr(a.label()));
            let mut text = Keymap::bindings(&app.s.shortcuts, a);
            if app.recording_shortcut == Some(a) {
                ui.label(egui::RichText::new("Press keys…").color(icons::ACCENT));
            } else if ui.add(egui::TextEdit::singleline(&mut text).desired_width(200.0)).changed() {
                app.s.shortcuts.insert(a.id(), text);
                rebuild = true;
            }
            ui.horizontal(|ui| {
                if ui.small_button("Record").clicked() {
                    app.recording_shortcut = Some(a);
                }
                if app.s.shortcuts.contains_key(&a.id()) && ui.small_button("Reset").clicked() {
                    app.s.shortcuts.remove(&a.id());
                    rebuild = true;
                }
            });
            ui.end_row();
        }
    });
    if ui.button("Reset all shortcuts").clicked() {
        app.s.shortcuts.clear();
        rebuild = true;
    }
    if rebuild {
        app.keymap = Keymap::build(&app.s.shortcuts);
    }
}

fn integration_tab(app: &mut App, ui: &mut egui::Ui) {
    let pal = icons::palette(app.dark());
    let registered = explorer::is_registered();
    let installed = explorer::is_installed();
    ui.label(egui::RichText::new("Windows Explorer").font(icons::semibold(16.0)));
    ui.label(format!(
        "Status: {}{}",
        if registered { "integrated" } else { "not integrated" },
        if installed { " · installed for this user" } else { "" }
    ));
    ui.add_space(4.0);
    let g = &mut app.integ;
    ui.checkbox(&mut g.opts.open_with, "Add to “Open with” for JPG, PNG, BMP, GIF, TIFF, WEBP and HEIC/HEIF");
    ui.checkbox(&mut g.opts.context_open, "“Open with NinjaSight Pro” on the right-click menu of pictures");
    ui.checkbox(&mut g.opts.context_resize, "“Resize with NinjaSight Pro” on the right-click menu of pictures");
    ui.checkbox(&mut g.opts.context_folder, "“Batch resize with NinjaSight Pro” on the right-click menu of folders");
    ui.checkbox(&mut g.opts.context_dups, "“Find duplicates with NinjaSight Pro” on the right-click menu of folders");
    ui.checkbox(&mut g.opts.context_shot, "“Screenshot with NinjaSight Pro” on the right-click menu of the desktop and folders (area, whole desktop, monitor, choose)");
    ui.checkbox(&mut g.opts.pvp, "Open .pvp project files with NinjaSight Pro");
    ui.horizontal(|ui| {
        if ui.button("Apply integration").clicked() {
            g.message = match explorer::register(&g.opts) {
                Ok(()) => "Explorer integration updated. Double-clicking .pvp files now opens NinjaSight Pro.".into(),
                Err(e) => format!("Could not update the integration: {e}"),
            };
        }
        if ui.add_enabled(registered, egui::Button::new("Remove integration")).clicked() {
            explorer::unregister();
            g.message = "Explorer integration removed.".into();
        }
        if ui.button("Default apps…").on_hover_text("Windows asks you to confirm the default photo viewer in Settings › Apps › Default apps.").clicked() {
            explorer::open_default_apps();
        }
    });
    ui.label(egui::RichText::new("To make NinjaSight Pro the default viewer for a picture type, choose it in Windows Settings › Default apps (Windows requires your confirmation).").size(12.0).color(pal.text_dim));
    ui.separator();
    ui.label(egui::RichText::new("Installation").font(icons::semibold(16.0)));
    if explorer::running_installed() && explorer::is_machine_copy(&explorer::exe_path()) {
        ui.label("This copy is installed for all users of this PC.");
        if ui.button("Uninstall for all users… (administrator permission)").clicked() {
            g.message = match crate::winsys::run_elevated(&explorer::exe_path(), "--uninstall") {
                Ok(()) => "Confirm the Windows prompt to remove NinjaSight Pro.".into(),
                Err(e) => e,
            };
        }
    } else if explorer::running_installed() {
        ui.label("This copy is installed for the current user.");
        if ui.button("Uninstall NinjaSight Pro…").clicked() {
            g.message = match explorer::uninstall() {
                Ok(()) => "NinjaSight Pro was uninstalled. You can close this window.".into(),
                Err(e) => e,
            };
        }
    } else {
        ui.label("Install this copy: it is copied to the programs folder and registered with Explorer.");
        scope_choice(ui, g, pal.text_dim);
        ui.checkbox(&mut g.start_menu, "Start menu shortcut");
        ui.checkbox(&mut g.desktop, "Desktop shortcut");
        if ui.button(if installed { "Update installation" } else if g.all_users { "Install for all users" } else { "Install for this user" }).clicked() {
            let o = explorer::InstallOptions { integration: g.opts, start_menu: g.start_menu, desktop: g.desktop };
            if g.all_users {
                g.message = "Confirm the Windows prompt; NinjaSight Pro is then installed in Program Files for every user.".into();
                g.waiting_elevated = Some(explorer::install_all_users_elevated(&o, Some(ui.ctx().clone()), true));
            } else {
                explorer::set_all_users(false);
                g.message = match explorer::install(&o) {
                    Ok(p) => format!("Installed to {}", p.display()),
                    Err(e) => format!("Installation failed: {e}"),
                };
            }
        }
        ui.label(egui::RichText::new("Portable use: put an empty file named portable.txt next to the program to keep settings beside it.").size(12.0).color(pal.text_dim));
    }
    if g.waiting_elevated.is_some() {
        g.poll_elevated();
    }
    if !g.message.is_empty() {
        ui.add_space(6.0);
        ui.label(egui::RichText::new(&g.message).color(pal.accent));
    }
}

/// "Install for" choice (setup and Settings): all users or only me, each with its folder
/// and a plain explanation of what it means.
fn scope_choice(ui: &mut egui::Ui, g: &mut IntegrationUi, dim: Color32) {
    let note = |ui: &mut egui::Ui, text: String| {
        ui.horizontal_top(|ui| {
            ui.add_space(24.0);
            ui.add(egui::Label::new(egui::RichText::new(text).size(12.0).color(dim)).wrap());
        });
    };
    // A copy that is already installed for all users keeps the choice, even from a standard account.
    ui.add_enabled_ui(g.can_elevate || g.all_users, |ui| {
        ui.radio_value(&mut g.all_users, true, "All users of this PC");
    });
    note(ui, format!("{}\nEvery Windows account on this PC gets the program. Installing and updating asks for administrator permission (Windows shows a prompt).", explorer::machine_install_dir().display()));
    ui.radio_value(&mut g.all_users, false, "Only me");
    note(ui, format!("{}\nJust this Windows account. It never asks for permission.", explorer::user_install_dir().display()));
    if !g.can_elevate {
        ui.label(egui::RichText::new("Administrator permission isn't available on this account, so NinjaSight Pro is installed for you only.").size(12.0).color(Color32::from_rgb(235, 170, 80)));
    }
}

// ---------------------------------------------------------------------------
// Installer window (exe named *setup*.exe or started with --installer)
// ---------------------------------------------------------------------------

pub fn installer_ui(app: &mut App, ui: &mut egui::Ui) {
    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, Color32::from_rgb(28, 29, 33));
    let ctx = ui.ctx().clone();
    ui.scope_builder(egui::UiBuilder::new().max_rect(full.shrink(28.0)), |ui| {
        // The window takes the height of its content, so nothing scrolls; only on a
        // screen too small for the whole content does it scroll (buttons stay reachable).
        let id = egui::Id::unique("installer-content-h");
        let last_h: f32 = ctx.data(|d| d.get_temp(id)).unwrap_or(0.0);
        let h = if last_h > ui.available_height() + 1.0 && fit_capped(&ctx, last_h + 64.0) {
            egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| installer_body(app, ui, &ctx)).content_size.y
        } else {
            ui.scope(|ui| installer_body(app, ui, &ctx)).response.rect.height()
        };
        ctx.data_mut(|d| d.insert_temp(id, h));
        fit_installer_window(&ctx, h + 56.0 + 8.0);
    });
}

/// True when a window `want` points tall would not fit on the screen (so the
/// setup window is capped and its content must scroll).
fn fit_capped(ctx: &egui::Context, want: f32) -> bool {
    ctx.input(|i| i.viewport().monitor_size).map(|m| want > (m.y - 110.0).max(280.0)).unwrap_or(false)
}

/// Makes the setup window as tall as its content, but never taller than the
/// screen (above the taskbar), and moves it up when its bottom would be hidden.
fn fit_installer_window(ctx: &egui::Context, want: f32) {
    let (inner, outer, monitor) = ctx.input(|i| {
        let v = i.viewport();
        (v.inner_rect.map(|r| r.size()), v.outer_rect, v.monitor_size)
    });
    let Some(monitor) = monitor else { return };
    // Room for the taskbar and the window's title bar.
    let max_h = (monitor.y - 110.0).max(280.0);
    let h = want.clamp(280.0, max_h).round();
    let id = egui::Id::unique("installer-fit");
    if ctx.data(|d| d.get_temp::<f32>(id)) == Some(h) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(id, h));
    if inner.map(|s| (s.y - h).abs() >= 2.0).unwrap_or(true) {
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(660.0, h)));
    }
    if let Some(o) = outer {
        let title = o.height() - inner.map(|s| s.y).unwrap_or(o.height());
        let bottom = o.min.y + title + h;
        if bottom > monitor.y - 56.0 || o.min.y < 0.0 {
            let y = (monitor.y - 56.0 - title - h).max(0.0);
            let x = o.min.x.clamp(0.0, (monitor.x - o.width()).max(0.0));
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos2(x, y)));
        }
    }
}

/// One README change, shortened to fit the box: its bold start, or else its
/// first sentence (up to ". " or ":"), at most 90 characters.
fn short_change(s: &str) -> String {
    let bold = s.find("**").and_then(|i| s[i + 2..].find("**").map(|j| &s[i + 2..i + 2 + j]));
    let t = match bold {
        Some(b) => b.trim().to_string(),
        None => {
            let t = s.trim();
            let end = t.find(". ").or_else(|| t.find(':')).unwrap_or(t.len());
            t[..end].trim_end_matches('.').trim().to_string()
        }
    };
    let t = t.trim_end_matches(':').trim_end().to_string();
    if t.chars().count() > 90 {
        format!("{}…", t.chars().take(89).collect::<String>().trim_end())
    } else {
        t
    }
}

/// "What's new": the README changes of the versions newer than the installed
/// one, ten short lines at most (the rest is only counted).
fn whats_new_box(ui: &mut egui::Ui, installed: &str) {
    let pal = icons::palette(true);
    let mut groups = crate::updates::whats_new_since(installed);
    if installed.trim().is_empty() {
        // Version unknown: only what this version brings.
        let cur = crate::updates::version_in(env!("CARGO_PKG_VERSION"));
        groups.retain(|(v, _)| crate::updates::version_in(v) == cur);
    }
    let mut items: Vec<(&str, String)> = Vec::new();
    for (v, lines) in &groups {
        for l in lines {
            items.push((v.as_str(), short_change(l)));
        }
    }
    if items.is_empty() {
        return;
    }
    let extra = items.len().saturating_sub(10);
    egui::Frame::new()
        .fill(icons::window_fill(true))
        .stroke(egui::Stroke::new(1.0, pal.chrome_border))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.label(egui::RichText::new("What's new").strong().color(pal.text));
            let mut last = "";
            for (v, text) in items.iter().take(10) {
                if *v != last {
                    ui.label(egui::RichText::new(format!("Version {v}")).font(icons::semibold(11.5)).color(pal.text_dim));
                    last = *v;
                }
                ui.label(egui::RichText::new(format!("•  {text}")).size(12.0).color(pal.text));
            }
            if extra > 0 {
                ui.label(egui::RichText::new(format!("…and {extra} more")).size(12.0).color(pal.text_dim));
            }
        });
}

fn installer_body(app: &mut App, ui: &mut egui::Ui, ctx: &egui::Context) {
    let pal = icons::palette(true);
    let ctx = ctx.clone();
    {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(56.0, 56.0), egui::Sense::hover());
            let logo = icons::logo(ui.ctx());
            ui.painter().image(logo.id(), r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
            ui.vertical(|ui| {
                ui.label(egui::RichText::new("Install NinjaSight Pro").font(icons::semibold(24.0)).color(pal.text));
                ui.label(egui::RichText::new(format!("Version {} · photo viewer, annotation editor and batch resizer · works offline", env!("CARGO_PKG_VERSION"))).color(pal.text_dim));
            });
        });
        ui.add_space(14.0);
        let g = &mut app.integ;
        if let Some(target) = g.done.clone() {
            // The screenshot choice is applied once, for the person who installs.
            if !g.shot_applied {
                g.shot_applied = true;
                if g.updating {
                    // Update: keep the screenshot choice made at the first installation,
                    // and let open windows reopen on the new version.
                    g.shot_ready = app.s.shot.always_ready;
                    explorer::ask_windows_to_restart(&target);
                }
                app.s.shot.always_ready = g.shot_ready;
                let _ = app.s.save();
                if let Err(e) = crate::shotd::apply(g.shot_ready, &target) {
                    g.message = e;
                }
            }
            if g.updating {
                ui.label(egui::RichText::new(format!("NinjaSight Pro is updated to version {}.", env!("CARGO_PKG_VERSION"))).size(17.0).color(pal.text));
                ui.label(egui::RichText::new("Settings, Explorer integration, shortcuts and the screenshot key were kept. Open NinjaSight windows reopen on the new version by themselves (windows with unsaved work keep running until you close them).").color(pal.text_dim));
            } else {
                ui.label(egui::RichText::new("NinjaSight Pro is installed.").size(17.0).color(pal.text));
            }
            ui.label(egui::RichText::new(target.display().to_string()).color(pal.text_dim));
            ui.label(
                egui::RichText::new(if g.shot_ready {
                    format!("Screenshot shortcut ready: {} (works even when NinjaSight Pro is closed).", app.s.shot.hotkey)
                } else {
                    "Screenshot shortcut only while NinjaSight Pro is open (switch “Always ready” on in Settings › Screenshot).".to_string()
                })
                .color(pal.text_dim),
            );
            if !g.message.is_empty() {
                ui.label(egui::RichText::new(&g.message).color(pal.text_dim));
            }
            // Installed only for this user while a copy for all users exists: it stays until removed.
            let machine_note = g.last_action == Some(SetupAction::Install) && !g.all_users && (explorer::machine_installed() || g.machine_removal);
            if machine_note {
                ui.add_space(6.0);
                if g.machine_removal {
                    let gone = !explorer::machine_installed();
                    if !gone {
                        ctx.request_repaint_after(std::time::Duration::from_millis(500));
                    }
                    ui.label(egui::RichText::new(if gone { "The copy for all users was removed." } else { "Removing the copy for all users… (confirm the Windows prompt)" }).color(pal.text_dim));
                } else {
                    ui.label(egui::RichText::new("NinjaSight Pro is still installed for all users of this PC (in Program Files). Removing that copy needs administrator permission.").color(Color32::from_rgb(235, 170, 80)));
                    if ui.button("Remove the copy for all users…").clicked() {
                        match crate::winsys::run_elevated(&explorer::machine_install_dir().join("NinjaSightPro.exe"), "--uninstall") {
                            Ok(()) => g.machine_removal = true,
                            Err(e) => g.message = e,
                        }
                    }
                }
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(egui::RichText::new("Launch NinjaSight Pro").strong()).fill(pal.accent)).clicked() {
                    let _ = std::process::Command::new(&target).spawn();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                if ui.button("Close").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            // After an update the window closes itself five seconds after it is done.
            if g.updating && app.screenshot.is_none() && !g.stay_open && !machine_note {
                let start = *g.done_at.get_or_insert_with(std::time::Instant::now);
                let left = 5.0 - start.elapsed().as_secs_f32();
                if left <= 0.0 {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_millis(200));
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(format!("This window closes in {} s", left.ceil() as u32)).color(pal.text_dim));
                        if ui.small_button("Keep open").clicked() {
                            g.stay_open = true;
                        }
                    });
                }
            }
            return;
        }
        // First step of an update / installation: the open NinjaSight windows close.
        if let Some((since, action)) = g.closing {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
            let open = crate::winsys::marker_exists(crate::winsys::APP_MARKER);
            if open {
                g.closing_clear = None;
            } else {
                // All closed: give the programs a moment to end, then go on.
                let clear = *g.closing_clear.get_or_insert_with(std::time::Instant::now);
                if clear.elapsed().as_millis() > 500 {
                    g.closing = None;
                    g.closing_clear = None;
                    run_action(g, &ctx, action);
                }
            }
            if g.closing.is_some() {
                ui.label(egui::RichText::new(if action == SetupAction::Update { "Closing NinjaSight Pro before the update…" } else { "Closing NinjaSight Pro before the installation…" }).font(icons::semibold(18.0)).color(pal.text));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(egui::RichText::new("The open NinjaSight Pro windows are being closed, so the old program is not running while it is replaced.").color(pal.text_dim));
                });
                if since.elapsed().as_secs_f32() > 4.0 {
                    let n = crate::winsys::other_instances().len();
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "{} still open — probably with unsaved work: answer its question (save or don't save), or close it yourself.",
                            if n > 1 { "Some windows are" } else { "A window is" }
                        ))
                        .color(Color32::from_rgb(235, 170, 80)),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Ask again").clicked() {
                            crate::winsys::close_windows_of(&crate::winsys::other_instances());
                            g.closing = Some((std::time::Instant::now(), action));
                        }
                        if ui
                            .add(egui::Button::new(egui::RichText::new("Close them anyway").color(Color32::WHITE)).fill(Color32::from_rgb(190, 60, 50)))
                            .on_hover_text("Unsaved work in them is lost (the automatic recovery copy is kept)")
                            .clicked()
                        {
                            crate::winsys::terminate(&crate::winsys::other_instances());
                        }
                        if ui.button("Cancel").clicked() {
                            g.closing = None;
                            g.closing_clear = None;
                        }
                    });
                }
                return;
            }
        }
        // Finished elevated installation for all users?
        if g.waiting_elevated.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(400));
            let r = g.poll_elevated();
            let finished = g.waiting_elevated.is_none();
            if finished {
                match (g.after_elevated.take(), r) {
                    // Both copies updated: the one for the current user is the one to launch.
                    (Some(user), Some(_)) => {
                        g.message = "Both copies were updated: the one for you and the one for all users.".into();
                        g.done = Some(user);
                    }
                    (Some(user), None) => {
                        g.message = format!("Updated for you. The copy for all users (Program Files) was NOT updated and will keep asking: {}", g.message);
                        g.done = Some(user);
                    }
                    (None, Some(p)) => g.done = Some(p),
                    (None, None) => {}
                }
            }
        }
        // Already installed: a one-click update that keeps every earlier choice.
        let existing = g.existing.get_or_insert_with(explorer::existing_install).clone();
        if let (Some(e), false) = (existing, g.full_form) {
            ui.label(egui::RichText::new("Update NinjaSight Pro").font(icons::semibold(18.0)).color(pal.text));
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(format!(
                    "Version {} is installed {}. It will be replaced by version {} in the same place.",
                    if e.version.is_empty() { "?".to_string() } else { e.version.clone() },
                    if e.all_users { "for all users" } else { "for you" },
                    env!("CARGO_PKG_VERSION")
                ))
                .color(pal.text),
            );
            ui.label(egui::RichText::new("Nothing to choose: your settings, recent files, Explorer integration, shortcuts and screenshot key stay as they are. Open NinjaSight windows are closed first (one with unsaved work asks you what to do with it).").color(pal.text_dim));
            // Every installed copy is updated: one left behind keeps asking for the update.
            let installs = explorer::all_installs();
            if installs.len() > 1 {
                ui.add_space(4.0);
                ui.label(egui::RichText::new("Two copies are installed on this PC — both are updated:").strong().color(pal.text));
                for i in &installs {
                    ui.label(
                        egui::RichText::new(format!(
                            "•  {} (version {}): {}",
                            if i.all_users { "for all users" } else { "for you" },
                            if i.version.is_empty() { "?" } else { &i.version },
                            i.exe.parent().map(|d| d.display().to_string()).unwrap_or_default()
                        ))
                        .size(12.0)
                        .color(pal.text_dim),
                    );
                }
            } else {
                ui.label(egui::RichText::new(format!("Folder: {}", e.exe.parent().map(|d| d.display().to_string()).unwrap_or_default())).size(12.0).color(pal.text_dim));
            }
            if installs.iter().any(|i| i.all_users) {
                ui.label(egui::RichText::new("The copy for all users needs administrator permission: Windows asks once.").size(12.0).color(pal.text_dim));
            }
            ui.add_space(8.0);
            whats_new_box(ui, &e.version);
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                let busy = g.waiting_elevated.is_some();
                if ui.add_enabled(!busy, egui::Button::new(egui::RichText::new("Update now").strong()).fill(pal.accent).min_size(vec2(150.0, 34.0))).clicked() {
                    g.all_users = e.all_users;
                    g.opts = e.options;
                    g.start_menu = e.start_menu;
                    g.desktop = e.desktop;
                    begin(g, &ctx, SetupAction::Update);
                }
                if busy {
                    ui.spinner();
                }
                if ui.button("Change options…").on_hover_text("Install with different choices instead").clicked() {
                    g.full_form = true;
                }
                if ui.button("Cancel").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            if !g.message.is_empty() {
                ui.label(egui::RichText::new(&g.message).color(Color32::from_rgb(235, 110, 90)));
            }
            return;
        }
        // A copy in the other place is left as it is by this form: say so.
        if let Some(other) = explorer::all_installs().into_iter().find(|i| i.all_users != g.all_users) {
            ui.label(
                egui::RichText::new(format!(
                    "Note: a copy is also installed {} (version {}). It is not changed here; the one-click Update (start the setup again) updates every copy.",
                    if other.all_users { "for all users" } else { "for you" },
                    if other.version.is_empty() { "?" } else { &other.version }
                ))
                .size(12.0)
                .color(Color32::from_rgb(235, 170, 80)),
            );
            ui.add_space(4.0);
        }
        ui.label(egui::RichText::new("Install for").strong());
        scope_choice(ui, g, pal.text_dim);
        ui.label(egui::RichText::new(format!("Your settings are kept in: {}", settings::data_dir().display())).size(12.0).color(pal.text_dim));
        ui.add_space(8.0);
        ui.label(egui::RichText::new("Windows Explorer integration").strong());
        ui.checkbox(&mut g.opts.open_with, "Add to “Open with” for all supported pictures (incl. HEIC)");
        ui.checkbox(&mut g.opts.context_open, "Right-click › Open with NinjaSight Pro");
        ui.checkbox(&mut g.opts.context_resize, "Right-click › Resize with NinjaSight Pro");
        ui.checkbox(&mut g.opts.context_folder, "Folders: right-click › Batch resize with NinjaSight Pro");
                ui.checkbox(&mut g.opts.context_dups, "Folders: right-click › Find duplicates with NinjaSight Pro");
        ui.checkbox(&mut g.opts.context_shot, "Desktop and folders: right-click › Screenshot with NinjaSight Pro");
        ui.checkbox(&mut g.opts.pvp, "Open .pvp projects with NinjaSight Pro");
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Shortcuts").strong());
        ui.checkbox(&mut g.start_menu, "Start menu");
        ui.checkbox(&mut g.desktop, "Desktop");
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Screenshot shortcut").strong());
        ui.checkbox(&mut g.shot_ready, format!("Always ready: {} takes a screenshot even when NinjaSight Pro is closed", app.s.shot.hotkey));
        ui.label(
            egui::RichText::new(format!(
                "Default keys: {} (whole desktop, one monitor or an area). A tiny helper starts with Windows; change the keys or switch it off in Settings › Screenshot.",
                crate::settings::ShotSettings::default().hotkey
            ))
            .size(12.0)
            .color(pal.text_dim),
        );
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            let busy = g.waiting_elevated.is_some();
            if ui.add_enabled(!busy, egui::Button::new(egui::RichText::new(if g.all_users { "Install for all users" } else { "Install" }).strong()).fill(pal.accent).min_size(vec2(150.0, 34.0))).clicked() {
                begin(g, &ctx, SetupAction::Install);
            }
            if busy {
                ui.spinner();
            }
            if ui.button("Cancel").clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
        if !g.message.is_empty() {
            ui.label(egui::RichText::new(&g.message).color(Color32::from_rgb(235, 110, 90)));
        }
        // The administrator prompt was refused or the installation for all users failed.
        if g.offer_user && g.waiting_elevated.is_none() && !g.message.is_empty() {
            ui.add_space(4.0);
            if ui.add(egui::Button::new(egui::RichText::new("Install only for me instead").strong()).min_size(vec2(210.0, 30.0))).on_hover_text("Installs in your own folder: no administrator permission needed").clicked() {
                g.all_users = false;
                begin(g, &ctx, SetupAction::Install);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Help and About
// ---------------------------------------------------------------------------

pub fn help_window(app: &mut App, ctx: &egui::Context) {
    let mut open = app.show_help;
    egui::Window::new("Keyboard shortcuts").order(egui::Order::Foreground)
        .open(&mut open)
        .collapsible(false)
        .default_size(vec2(560.0, 560.0))
        .default_pos(crate::chrome::dialog_area(ctx).center()).pivot(Align2::CENTER_CENTER).movable(true).constrain_to(crate::chrome::dialog_area(ctx))
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Grid::new("help").striped(true).num_columns(2).spacing([20.0, 4.0]).show(ui, |ui| {
                    for &a in Action::ALL {
                        ui.label(tr(a.label()));
                        ui.label(egui::RichText::new(Keymap::bindings(&app.s.shortcuts, a)).monospace());
                        ui.end_row();
                    }
                    for (k, v) in [
                        ("Mouse wheel", "Zoom around the cursor"),
                        ("Left drag", "Pan when zoomed (moves the window otherwise)"),
                        ("Middle drag", "Pan"),
                        ("Double-click", "Fullscreen on/off · edit text in annotation mode"),
                        ("Right-click", "Context menu"),
                        ("Edit: V T C P H L A D N . B X", "Select, Text, Callout, Pen, Highlighter, Line, Arrow, Double arrow, Marker, Point, Blur, Pixelate"),
                        ("Edit: Shift", "Square / circle, 15° angles, keep proportions"),
                        ("Edit: arrow keys", "Nudge the selection (Shift = 10 px)"),
                    ] {
                        ui.label(egui::RichText::new(k).strong());
                        ui.label(v);
                        ui.end_row();
                    }
                });
            });
        });
    app.show_help = open;
}

/// Settings › Updates: installed version, automatic check, last check and
/// "Check for updates now" (forced, off the UI thread).
fn updates_tab(app: &mut App, ui: &mut egui::Ui, ctx: &egui::Context) {
    ui.label(egui::RichText::new("Installed version").font(icons::semibold(16.0)));
    ui.label(egui::RichText::new(format!("Installed version: {}", env!("CARGO_PKG_VERSION"))).strong());
    ui.label(
        egui::RichText::new(if settings::is_portable() {
            "Portable copy (settings stored next to the program)"
        } else {
            "Installed copy (settings stored in your user profile)"
        })
        .size(12.0)
        .weak(),
    );
    ui.add_space(8.0);
    ui.checkbox(&mut app.s.check_updates, "Check for updates on GitHub (at start and every 12 hours)");
    ui.add_space(6.0);
    crate::updates::about_notice(app, ui);
    ui.add_space(8.0);
    let checking = matches!(app.update.shared.lock().unwrap().status, crate::updates::Status::Checking);
    ui.horizontal(|ui| {
        if ui.add_enabled(!checking, egui::Button::new(egui::RichText::new("Check for updates now").strong())).clicked() {
            crate::updates::check_now_manual(app, ctx);
        }
        if checking {
            ui.spinner();
            ui.label(egui::RichText::new("Checking for updates…").weak());
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    });
    ui.label(
        egui::RichText::new("Looks for a newer version on GitHub at once, ignoring the 12-hour interval; the update window opens if one is found, and the installer is only downloaded and run if you ask there.")
            .size(11.5)
            .weak(),
    );
}

pub fn about_window(app: &mut App, ctx: &egui::Context) {
    let mut open = app.show_about;
    egui::Window::new("About NinjaSight Pro").order(egui::Order::Foreground)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_pos(crate::chrome::dialog_area(ctx).center()).pivot(Align2::CENTER_CENTER).movable(true).constrain_to(crate::chrome::dialog_area(ctx))
        .show(ctx, |ui| {
            ui.label(egui::RichText::new("NinjaSight Pro").font(icons::semibold(22.0)));
            ui.label(format!("Version {} · project format {}", env!("CARGO_PKG_VERSION"), crate::project::FORMAT_VERSION));
            ui.add_space(6.0);
            ui.label("Photo viewer, annotation editor and batch image resizer.");
            ui.label("Works completely offline: no accounts, no cloud, no telemetry.");
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Updates, installed version and check for updates: Settings › Updates.").weak());
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Developed privately by Oneshotblu with A.I. tools, not for profit.").strong());
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Built with Rust and egui. HEIC/HEIF decoding by the pure-Rust heifer and zune-heic decoders (MIT/Apache-2.0); WEBP by libwebp (BSD); image codecs by the image crate (MIT/Apache-2.0).").size(12.0).weak());
        });
    app.show_about = open;
}
