//! Application state: types shared by the viewer, annotation editor,
//! resizer and dialogs. Behaviour lives in app_*.rs files.

use crate::annot::*;
use crate::doc::Document;
use crate::services::{Entry, ImageTex, Loader, Thumbs};
use crate::settings::{self, Settings};
use crate::shortcuts::{Action, Keymap};
use crossbeam_channel::Receiver;
use eframe::egui::{self, Pos2, Rect, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    View,
    Annotate,
    Resize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Tool {
    Select,
    Text,
    Callout,
    Pen,
    Highlighter,
    Line,
    Arrow,
    DoubleArrow,
    Rect,
    Ellipse,
    Shape,
    Marker,
    Point,
    Highlight,
    Spotlight,
    Blur,
    Pixelate,
    Vignette,
    Magnifier,
    /// Photo tools of the Edit mode (not in the annotation palette).
    Crop,
    Perspective,
    WbPick,
    /// Retouch tools (in the palette).
    Eyedropper,
    CloneStamp,
    Patch,
}

impl Tool {
    pub fn is_photo_tool(self) -> bool {
        matches!(self, Tool::Crop | Tool::Perspective | Tool::WbPick | Tool::Eyedropper | Tool::CloneStamp | Tool::Patch)
    }
    pub const ALL: [Tool; 22] = [
        Tool::Select,
        Tool::Text,
        Tool::Callout,
        Tool::Pen,
        Tool::Highlighter,
        Tool::Line,
        Tool::Arrow,
        Tool::DoubleArrow,
        Tool::Rect,
        Tool::Ellipse,
        Tool::Shape,
        Tool::Marker,
        Tool::Point,
        Tool::Highlight,
        Tool::Spotlight,
        Tool::Blur,
        Tool::Pixelate,
        Tool::Vignette,
        Tool::Magnifier,
        Tool::Eyedropper,
        Tool::CloneStamp,
        Tool::Patch,
    ];
    pub fn icon(self) -> crate::icons::Icon {
        use crate::icons::Icon;
        match self {
            Tool::Select => Icon::Select,
            Tool::Text => Icon::Text,
            Tool::Callout => Icon::Callout,
            Tool::Pen => Icon::Pen,
            Tool::Highlighter => Icon::Highlighter,
            Tool::Line => Icon::Line,
            Tool::Arrow => Icon::Arrow,
            Tool::DoubleArrow => Icon::DoubleArrow,
            Tool::Rect => Icon::Rect,
            Tool::Ellipse => Icon::Ellipse,
            Tool::Shape => Icon::Shapes,
            Tool::Marker => Icon::Marker,
            Tool::Point => Icon::Point,
            Tool::Highlight => Icon::Highlight,
            Tool::Spotlight => Icon::Spotlight,
            Tool::Blur => Icon::Blur,
            Tool::Pixelate => Icon::Pixelate,
            Tool::Vignette => Icon::Vignette,
            Tool::Magnifier => Icon::Magnifier,
            Tool::Crop => Icon::Crop,
            Tool::Perspective => Icon::Fit,
            Tool::WbPick => Icon::Eye,
            Tool::Eyedropper => Icon::Eyedropper,
            Tool::CloneStamp => Icon::CloneStamp,
            Tool::Patch => Icon::Patch,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Tool::Select => "Select, move and resize (V)",
            Tool::Text => "Text box (T)",
            Tool::Callout => "Callout box (C)",
            Tool::Pen => "Freehand pen (P)",
            Tool::Highlighter => "Highlighter pen (H)",
            Tool::Line => "Line (L)",
            Tool::Arrow => "Arrow (A)",
            Tool::DoubleArrow => "Double-headed arrow (D)",
            Tool::Rect => "Rectangle (Shift = square)",
            Tool::Ellipse => "Ellipse / circle (Shift = circle)",
            Tool::Shape => "Shapes and symbols: star, arrow, heart, safety and road signs, emergency, architecture, icons (S)",
            Tool::Marker => "Numbered marker (N)",
            Tool::Point => "Point: a dot without number or note (.)",
            Tool::Highlight => "Highlight area",
            Tool::Spotlight => "Spotlight: darken everything outside the area",
            Tool::Blur => "Blur area (B)",
            Tool::Pixelate => "Pixelate area (X)",
            Tool::Vignette => "Vignette: darken the edges around an oval you draw (G)",
            Tool::Magnifier => "Magnifier: drag from the spot to enlarge to where the round lens goes (M)",
            Tool::Crop => "Crop",
            Tool::Perspective => "Perspective correction",
            Tool::WbPick => "White balance: pick a neutral grey point",
            Tool::Eyedropper => "Eyedropper: pick a colour from the photo (I)",
            Tool::CloneStamp => "Clone stamp: Alt+click a source, then paint (K)",
            Tool::Patch => "Patch: rectangle (select and drag onto a clean area) or brush (Alt+paint the damage, click the source) (J)",
        }
    }
    /// Single-letter keys while annotating.
    pub fn hotkey(self) -> Option<egui::Key> {
        use egui::Key;
        Some(match self {
            Tool::Select => Key::V,
            Tool::Text => Key::T,
            Tool::Callout => Key::C,
            Tool::Pen => Key::P,
            Tool::Highlighter => Key::H,
            Tool::Line => Key::L,
            Tool::Arrow => Key::A,
            Tool::DoubleArrow => Key::D,
            Tool::Marker => Key::N,
            Tool::Shape => Key::S,
            Tool::Point => Key::Period,
            Tool::Blur => Key::B,
            Tool::Pixelate => Key::X,
            Tool::Vignette => Key::G,
            Tool::Magnifier => Key::M,
            Tool::Eyedropper => Key::I,
            Tool::CloneStamp => Key::K,
            Tool::Patch => Key::J,
            _ => return None,
        })
    }
}

pub struct View {
    /// Screen points per image pixel.
    pub zoom: f32,
    pub target_zoom: f32,
    /// Offset of the image centre from the canvas centre, in points.
    pub pan: Vec2,
    pub fit: bool,
    pub anchor: Option<(Pos2, Vec2)>,
    pub canvas: Rect,
    pub fit_area: Rect,
    /// Fixed reference size (the monitor, in points) for Edit's size values.
    pub unit_area: Vec2,
}

impl Default for View {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            target_zoom: 1.0,
            pan: Vec2::ZERO,
            fit: true,
            anchor: None,
            canvas: Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0)),
            fit_area: Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0)),
            unit_area: Vec2::ZERO,
        }
    }
}

pub enum Drag {
    Pan { last: Pos2 },
    Create { start: P },
    Move { start: P, originals: Vec<Annotation>, moved: bool },
    Handle { id: u64, handle: Handle, original: Box<Annotation> },
    Rubber { start: Pos2 },
}

pub struct SpriteTex {
    pub key: u64,
    pub tex: egui::TextureHandle,
    pub rect: R,
    /// Frame origin of the object when the sprite was rendered.
    pub origin: P,
    pub rotation: f32,
}

pub struct EffectTex {
    pub key: u64,
    pub tex: egui::TextureHandle,
    pub rect: R,
}

#[derive(Clone)]
pub enum Pending {
    Open(PathBuf),
    Navigate(usize),
    Quit,
    Recover(PathBuf, PathBuf),
    /// Close the picture and go back to the start screen.
    Home,
}

pub struct Confirm {
    pub then: Pending,
}

pub struct Toast {
    pub text: String,
    pub until: f64,
    pub reveal: Option<PathBuf>,
}

pub enum TaskResult {
    Done { msg: String, reveal: Option<PathBuf> },
    /// Finished; the new file is opened in the viewer.
    DoneOpen { msg: String, path: PathBuf },
    /// A photo correction finished on the full-resolution picture.
    PixelEdit { image: image::RgbaImage, label: String, map: crate::edit::EditMap, version: u64 },
    /// The original file was overwritten with the edited picture.
    Overwritten { path: PathBuf, bytes: Vec<u8>, reload: bool },
    ProjectSaved { path: PathBuf, undo_len: usize, then: Option<Pending>, bytes: usize },
    Failed(String),
}

pub struct Task {
    pub label: String,
    pub rx: Receiver<TaskResult>,
    pub started: f64,
}

pub struct RecoveryItem {
    pub pvp: PathBuf,
    pub info: String,
    pub project_path: Option<PathBuf>,
}

pub struct App {
    pub s: Settings,
    pub saved_settings: String,
    pub last_settings_check: f64,
    pub keymap: Keymap,
    pub loader: Loader,
    pub thumbs: Thumbs,
    pub doc: Option<Box<Document>>,
    pub tex: Option<ImageTex>,
    pub current: Option<PathBuf>,
    pub loading: Option<PathBuf>,
    pub load_error: Option<(PathBuf, String)>,
    pub folder: Vec<Entry>,
    pub folder_dir: Option<PathBuf>,
    pub mode: Mode,
    pub view: View,
    pub pending_fit: bool,
    pub pending_open: Option<PathBuf>,
    pub pending_folder: Option<PathBuf>,
    // Annotation editor
    pub tool: Tool,
    pub selection: Vec<u64>,
    pub drag: Option<Drag>,
    pub draft: Option<Annotation>,
    pub editing_text: Option<u64>,
    pub edit_focus_pending: bool,
    pub sprites: HashMap<u64, SpriteTex>,
    pub effects: HashMap<u64, EffectTex>,
    pub clipboard: Vec<Annotation>,
    pub last_edit_frame: u64,
    pub frame_no: u64,
    pub egui_fonts: HashSet<String>,
    pub renaming: Option<(u64, String)>,
    /// Next marker number chosen by the user (automatic numbering).
    pub marker_next: Option<u32>,
    /// Bottom edge of the annotation property bar (last frame).
    pub props_bottom: f32,
    /// Where the Edit tool palette was drawn (the histogram keeps clear of it).
    pub palette_rect: egui::Rect,
    /// Pointer / drawing alignment guard (see `check_pointer_alignment`).
    pub align_strikes: u32,
    pub align_fixes: u32,
    pub align_remax: bool,
    /// An update asked this window to restart (handled once).
    pub restart_requested: bool,
    /// The next paste goes where the objects were (after Ctrl+X).
    pub paste_in_place: bool,
    /// Edit › Clone properties: Some(None) = waiting for the object to copy from,
    /// Some(Some(style)) = copied, waiting for the object(s) to give it to.
    pub clone_props: Option<Option<Annotation>>,
    pub started_at: std::time::SystemTime,
    /// Top of the bottom toolbar / thumbnail strip (what the histogram must stay above).
    pub bottom_chrome_top: f32,
    pub slides: crate::slides::Slides,
    pub edit: crate::edit::EditState,
    pub dups: crate::duplicates::DupUi,
    pub print: crate::print::PrintUi,
    pub update: crate::updates::UpdateUi,
    /// Running inside the UI self-test: never write settings.
    pub ui_test: bool,
    /// Bottom edge of the window-control bar (top right), so side panels start below it.
    pub winctl_bottom: f32,
    /// Rectangle of the window-controls close button (last frame it was drawn).
    pub close_btn_rect: Option<egui::Rect>,
    /// Picture index the thumbnail strip last scrolled to.
    pub strip_scrolled: Option<usize>,
    /// Carousel position of the thumbnail strip (picture index at the centre frame, animated).
    pub strip_pos: f32,
    /// Mouse-wheel turns over the thumbnail strip not yet used.
    pub strip_wheel: f32,
    /// `strip_pos` when the current drag of the strip began (None when not dragging).
    pub strip_drag: Option<f32>,
    /// Carousel: last picture index seen and when the strip was last active.
    pub strip_last: Option<usize>,
    pub strip_active_at: f64,
    /// Right-click menu of a thumbnail: (picture index, where it opened, frame it opened).
    pub strip_menu: Option<(usize, egui::Pos2, u64)>,
    /// 180° / 360° spherical view of the current picture (thumbnail right-click).
    pub sphere: Option<crate::sphere::SphereView>,
    /// Which pictures are 180° / 360° (badge on the thumbnail, spherical view offered).
    pub sphere_kinds: crate::sphere::Detector,
    /// Text editor must regain the keyboard after a property-bar interaction.
    pub refocus_text: bool,
    /// File waiting for the "move to Recycle Bin" confirmation.
    pub delete_confirm: Option<PathBuf>,
    pub monitors: Vec<crate::winsys::Monitor>,
    pub hotkey_rx: Option<Receiver<()>>,
    pub shot: crate::screenshot::ShotUi,
    pub browser: crate::browser::BrowserUi,
    pub settings_error: Option<String>,
    pub zoom_applied: f32,
    /// The picture was opened from the image browser (Esc goes back to it).
    pub from_browser: bool,
    /// Cached shade texture of the spotlights.
    pub spot_cache: Option<(u64, egui::TextureHandle)>,
    pub retouch: crate::retouch::RetouchState,
    // Chrome
    pub chrome_hidden: bool,
    pub last_activity: f64,
    pub fullscreen: bool,
    /// Windows has the main window maximized.
    pub maximized: bool,
    pub always_on_top_applied: Option<bool>,
    /// Times `apply_transparent_style` had to put the main window's ex-style right again (winit had rewritten it).
    pub ex_fixes: u32,
    /// The first re-application during a drag has been written to the diagnostics.
    pub ex_fix_drag_logged: bool,
    // Dialogs
    pub show_settings: bool,
    pub settings_tab: usize,
    pub recording_shortcut: Option<Action>,
    pub show_browser: bool,
    pub browser_tab: usize,
    pub show_help: bool,
    pub show_about: bool,
    pub batch: crate::dialogs::BatchUi,
    pub export: crate::dialogs::ExportUi,
    pub resize: crate::dialogs::ResizeUi,
    pub integ: crate::dialogs::IntegrationUi,
    pub confirm: Option<Confirm>,
    pub error_modal: Option<String>,
    pub info_modal: Option<(String, String)>,
    pub toasts: Vec<Toast>,
    pub tasks: Vec<Task>,
    pub recovery: Option<Vec<RecoveryItem>>,
    pub installer_mode: bool,
    pub allow_close: bool,
    // Screenshot / startup
    pub screenshot: Option<PathBuf>,
    pub screenshot_done: Arc<std::sync::atomic::AtomicBool>,
    pub screenshot_requested: bool,
    pub first_frame: bool,
    pub last_autosave: f64,
    pub autosave_lock: Option<std::fs::File>,
    pub start_mode: Option<Mode>,
    pub demo_annotations: bool,
    /// Test helper (--show crop-loupe): Edit › Crop with a corner being dragged.
    pub demo_crop_loupe: bool,
    /// Diagnostic: frames drawn while idle (NINJASIGHT_IDLE_PROBE).
    pub idle_probe: Option<crate::app_frame::IdleProbe>,
    pub drop_hover: bool,
    /// Developer benchmark of browsing (`--bench-browse`).
    pub bench: Option<crate::bench::Bench>,
}

fn inbox_dir() -> PathBuf {
    crate::settings::data_dir().join("inbox")
}

/// Hands a picture to a NinjaSight window that is already open (instead of
/// starting one more window). `kind`: "edit" or "open". False when none is open.
pub fn send_to_running_window(kind: &str, path: &std::path::Path) -> bool {
    if !crate::winsys::marker_exists(crate::winsys::APP_MARKER) {
        return false;
    }
    let dir = inbox_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = dir.join(format!("{stamp}.tmp"));
    if std::fs::write(&tmp, format!("{kind}\n{}", path.display())).is_err() {
        return false;
    }
    std::fs::rename(&tmp, dir.join(format!("{stamp}.req"))).is_ok()
}

/// Written by the installer after an update: every window started before it
/// reopens on the new version (see `App::check_update_notice`).
pub fn update_notice_path() -> PathBuf {
    inbox_dir().join("updated.notice")
}

impl App {
    /// NinjaSight Pro was updated while this window was open: reopen on the new
    /// version with the same picture, unless there is unsaved work (then a notice).
    fn check_update_notice(&mut self, ctx: &egui::Context) {
        if self.restart_requested || self.screenshot.is_some() {
            return;
        }
        let p = update_notice_path();
        let Ok(m) = std::fs::metadata(&p) else { return };
        let Ok(t) = m.modified() else { return };
        if t <= self.started_at {
            return;
        }
        let Ok(exe) = std::fs::read_to_string(&p) else { return };
        let exe = PathBuf::from(exe.trim());
        self.restart_requested = true;
        if !exe.exists() {
            return;
        }
        if self.has_unsaved() {
            self.toast(ctx, "NinjaSight Pro was updated. Save your work, then close and reopen it to use the new version.");
            return;
        }
        let mut cmd = std::process::Command::new(&exe);
        if let Some(f) = self.current.clone().or_else(|| self.doc.as_ref().and_then(|d| d.project_path.clone())) {
            cmd.arg(f);
        }
        if cmd.spawn().is_ok() {
            self.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Picks up pictures sent by `send_to_running_window` (screenshots → Edit).
    pub fn poll_inbox(&mut self, ctx: &egui::Context) {
        self.check_update_notice(ctx);
        let Ok(rd) = std::fs::read_dir(inbox_dir()) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().map(|x| x != "req").unwrap_or(true) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else { continue };
            // Removed first, so only one window takes it.
            if std::fs::remove_file(&p).is_err() {
                continue;
            }
            let mut lines = text.lines();
            let kind = lines.next().unwrap_or("open").to_string();
            let Some(file) = lines.next().map(PathBuf::from) else { continue };
            if kind == "saveas" {
                crate::screenshot::save_shot_as(self, file);
            } else {
                if kind == "edit" {
                    self.start_mode = Some(Mode::Annotate);
                }
                self.pending_open = Some(file);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }
}

pub struct StartOptions {
    pub files: Vec<PathBuf>,
    pub screenshot: Option<PathBuf>,
    pub resize: bool,
    pub batch: bool,
    pub installer: bool,
    pub annotate_demo: bool,
    /// Test helper: open a window at start (batch, settings[:tab], export, browser, help).
    pub show: Option<String>,
    /// `--shot area|whole|monitor|menu`: start a screen capture (desktop right-click menu).
    pub shot: Option<String>,
    /// `--edit <file>`: open the picture straight in Edit mode (screenshots).
    pub edit: bool,
    /// `--save-shot <tmp.png>`: "Save as…" of a direct capture, chosen in the image browser.
    pub save_shot: Option<PathBuf>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, opts: StartOptions) -> App {
        // The previous program left behind by an update is removed (when free).
        crate::explorer::cleanup_after_update();
        Self::with_ctx(cc.egui_ctx.clone(), opts)
    }

    /// Builds the application on an egui context (also used by the UI self-test).
    pub fn with_ctx(ctx: egui::Context, opts: StartOptions) -> App {
        let s = Settings::load();
        crate::services::set_thumb_limit_mb(s.thumb_cache_mb);
        crate::services::prune_thumbs_bg();
        crate::i18n::set_language(&s.language);
        crate::icons::install_ui_fonts(&ctx);
        crate::icons::apply_theme(&ctx, s.theme == settings::Theme::Dark, s.ui_scale);
        let keymap = Keymap::build(&s.shortcuts);
        let saved = serde_json::to_string(&s).unwrap_or_default();
        let mut app = App {
            batch: crate::dialogs::BatchUi::new(&s),
            export: crate::dialogs::ExportUi::new(&s),
            resize: crate::dialogs::ResizeUi::new(&s),
            integ: crate::dialogs::IntegrationUi::new(),
            s,
            saved_settings: saved,
            last_settings_check: 0.0,
            keymap,
            loader: Loader::new(ctx.clone()),
            thumbs: Thumbs::new(ctx.clone()),
            doc: None,
            tex: None,
            current: None,
            loading: None,
            load_error: None,
            folder: Vec::new(),
            folder_dir: None,
            mode: Mode::View,
            view: View::default(),
            pending_fit: true,
            pending_open: None,
            pending_folder: None,
            tool: Tool::Select,
            selection: Vec::new(),
            drag: None,
            draft: None,
            editing_text: None,
            edit_focus_pending: false,
            sprites: HashMap::new(),
            effects: HashMap::new(),
            clipboard: Vec::new(),
            last_edit_frame: 0,
            frame_no: 0,
            egui_fonts: HashSet::new(),
            renaming: None,
            marker_next: None,
            props_bottom: 0.0,
            palette_rect: egui::Rect::NOTHING,
            align_strikes: 0,
            align_fixes: 0,
            align_remax: false,
            restart_requested: false,
            paste_in_place: false,
            clone_props: None,
            started_at: std::time::SystemTime::now(),
            bottom_chrome_top: f32::MAX,
            slides: crate::slides::Slides::default(),
            edit: crate::edit::EditState::default(),
            dups: crate::duplicates::DupUi::default(),
            print: crate::print::PrintUi::default(),
            update: crate::updates::UpdateUi::default(),
            ui_test: false,
            winctl_bottom: 0.0,
            close_btn_rect: None,
            strip_scrolled: None,
            strip_pos: f32::NAN,
            strip_wheel: 0.0,
            strip_drag: None,
            strip_last: None,
            strip_active_at: 0.0,
            strip_menu: None,
            sphere: None,
            sphere_kinds: Default::default(),
            refocus_text: false,
            delete_confirm: None,
            monitors: crate::winsys::monitors(),
            hotkey_rx: None,
            shot: crate::screenshot::ShotUi::default(),
            browser: crate::browser::BrowserUi::default(),
            settings_error: None,
            zoom_applied: 0.0,
            from_browser: false,
            spot_cache: None,
            retouch: Default::default(),
            chrome_hidden: false,
            last_activity: 0.0,
            fullscreen: false,
            maximized: false,
            ex_fixes: 0,
            ex_fix_drag_logged: false,
            always_on_top_applied: None,
            show_settings: false,
            settings_tab: crate::settings_ui::TAB_GENERAL,
            recording_shortcut: None,
            show_browser: false,
            browser_tab: 0,
            show_help: false,
            show_about: false,
            confirm: None,
            error_modal: None,
            info_modal: None,
            toasts: Vec::new(),
            tasks: Vec::new(),
            recovery: None,
            installer_mode: opts.installer,
            allow_close: false,
            screenshot: opts.screenshot.clone(),
            screenshot_done: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            screenshot_requested: false,
            first_frame: true,
            last_autosave: 0.0,
            autosave_lock: None,
            start_mode: None,
            demo_annotations: opts.annotate_demo,
            demo_crop_loupe: false,
            idle_probe: None,
            drop_hover: false,
            bench: crate::bench::CONFIG.get().map(|(_, r, iv)| crate::bench::Bench::new(r.clone(), *iv)),
        };
        // The benchmark never writes the person's settings.
        app.ui_test |= app.bench.is_some();
        // The window asked for with --show works on the files itself (they are not opened in the viewer).
        let mut only_window = false;
        if let Some(w) = opts.show.clone() {
            let mut it = w.split(':');
            match it.next().unwrap_or("") {
                "batch" => {
                    app.batch.open = true;
                    // Exactly what was given: a file is one picture, a folder is the whole folder.
                    for f in &opts.files {
                        app.batch.add_path(f, false);
                    }
                }
                "settings" => {
                    app.show_settings = true;
                    app.settings_tab = it.next().and_then(|t| t.parse().ok()).unwrap_or(0);
                }
                "export" => app.export.open = true,
                "print" => app.print.open_pending = true,
                // Test helper: Edit › Crop with a corner being dragged (pixel-level zoom window).
                "crop-loupe" => {
                    app.start_mode = Some(Mode::Annotate);
                    app.demo_crop_loupe = true;
                }
                // Test helper: show the picture in spherical view (--show sphere360[:yaw°] / sphere180[:yaw°]).
                s @ ("sphere360" | "sphere180") => {
                    if let Some(f) = opts.files.first() {
                        let p = std::fs::canonicalize(f).map(strip_unc).unwrap_or(f.clone());
                        let span = if s == "sphere360" { crate::sphere::Span::Full360 } else { crate::sphere::Span::Half180 };
                        let mut sv = crate::sphere::SphereView::new(span, p);
                        sv.yaw = it.next().and_then(|y| y.parse::<f32>().ok()).unwrap_or(0.0).to_radians();
                        app.sphere = Some(sv);
                    }
                }
                "browser" => app.show_browser = true,
                "help" => app.show_help = true,
                "shot" => {
                    app.shot.menu_open = true;
                }
                "dups" => {
                    // Explorer: folder › right-click › Find duplicates with NinjaSight Pro.
                    app.dups.open = true;
                    for f in opts.files.iter().filter_map(|f| if f.is_dir() { Some(f.clone()) } else { f.parent().map(|p| p.to_path_buf()) }) {
                        let f = std::fs::canonicalize(&f).map(strip_unc).unwrap_or(f);
                        if !app.dups.opts.folders.contains(&f) {
                            app.dups.opts.folders.push(f);
                        }
                    }
                    if it.next() == Some("search") {
                        // Test helper: search at once (similar pictures too).
                        app.dups.opts.criteria = vec![crate::duplicates::Criterion::Similar];
                        app.dups.grid_n = 8;
                        app.dups.start_now = true;
                    }
                    only_window = true;
                }
                "pick" => {
                    // Test helper: the image browser choosing a file name to save.
                    let start = opts.files.first().cloned().unwrap_or_default().join("collage.jpg");
                    app.pick_save("Save collage", start, &["jpg", "png"], |_, _, _| {});
                    only_window = true;
                }
                "slides" => {
                    for f in opts.files.iter().skip(1) {
                        app.slides.add(f, &ctx);
                    }
                }
                _ => {}
            }
        }
        if app.screenshot.is_none() && !app.installer_mode {
            app.check_recovery();
            app.lock_session();
            // System-wide screenshot shortcut.
            // Whoever holds the shortcut (this window or the background helper) starts the capture itself.
            crate::winsys::hold_marker(crate::winsys::APP_MARKER);
            let hk = crate::winsys::Hotkey::parse(&app.s.shot.hotkey);
            let rx = crate::winsys::start_hotkey_thread(hk, ctx.clone());
            crate::winsys::set_burst_hotkey(app.s.shot.burst_hotkey());
            app.hotkey_rx = Some(crate::screenshot::bridge_hotkey(rx, ctx.clone(), crate::shotnative::spawn_capture));
            // "Always ready": make sure the background helper of the installed copy runs.
            if app.s.shot.always_ready && crate::explorer::running_installed() {
                let exe = crate::explorer::exe_path();
                let _ = crate::shotd::set_autostart(Some(&exe));
                crate::shotd::start(&exe);
            }
        }
        if let Some(tmp) = opts.save_shot.clone() {
            crate::screenshot::save_shot_as(&mut app, tmp);
            app.shot.exit_after_save_as = opts.files.is_empty();
        }
        let launched_for_shot = (opts.shot.is_some() || opts.save_shot.is_some()) && opts.files.is_empty();
        if let Some(m) = opts.shot.clone() {
            app.shot.launch = Some(m);
            app.shot.exit_when_done = launched_for_shot;
        }
        let files: Vec<PathBuf> = if only_window { Vec::new() } else { opts.files };
        if opts.batch {
            for f in &files {
                app.batch.add_path(f, true);
            }
            app.batch.open = true;
        } else if let Some(f) = files.first() {
            if opts.resize {
                app.start_mode = Some(Mode::Resize);
            }
            if opts.annotate_demo || opts.edit {
                app.start_mode = Some(Mode::Annotate);
            }
            if f.is_dir() {
                app.open_folder(f);
            } else {
                app.open_path(f.clone());
            }
        } else if app.screenshot.is_none() && !app.installer_mode && !launched_for_shot && !only_window {
            match app.s.startup {
                settings::Startup::LastFolder => {
                    if let Some(d) = app.s.last_folder.clone() {
                        if d.is_dir() {
                            app.open_folder(&d);
                        }
                    }
                }
                settings::Startup::OpenDialog => app.action_open_dialog(),
                settings::Startup::Welcome => {}
            }
        }
        app
    }

    pub fn now(ctx: &egui::Context) -> f64 {
        ctx.input(|i| i.time)
    }

    pub fn toast(&mut self, ctx: &egui::Context, text: impl Into<String>) {
        let t = Self::now(ctx);
        self.toasts.push(Toast { text: text.into(), until: t + 3.5, reveal: None });
    }

    pub fn toast_reveal(&mut self, ctx: &egui::Context, text: impl Into<String>, path: PathBuf) {
        let t = Self::now(ctx);
        self.toasts.push(Toast { text: text.into(), until: t + 6.0, reveal: Some(path) });
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.error_modal = Some(text.into());
    }

    pub fn dark(&self) -> bool {
        self.s.theme == settings::Theme::Dark
    }
}

/// Removes the \\?\ prefix canonicalize adds on Windows.
pub fn strip_unc(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        p
    }
}
