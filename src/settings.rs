//! Persistent settings, stored as JSON in %APPDATA%\NinjaSight Pro (or next to the
//! executable in portable mode).

use crate::annot::{NumberStyle, Style};
use crate::imaging::{EncodeSettings, Filter, OutFormat, ResizeSpec, SizeMode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum WindowMode {
    /// Covers the work area of the monitor, like a photo overlay.
    Overlay,
    /// 85% of the screen, centered.
    Large,
    /// 65% of the screen, centered.
    Medium,
    /// A window the size of the picture: no backdrop, the rest of the screen stays free.
    Floating,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum ZoomMode {
    /// Fit the picture to the window (enlarging small pictures).
    Fit,
    /// Fit large pictures, show small pictures at 100%.
    FitLarge,
    /// Always start at 100%.
    Actual,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Theme {
    Dark,
    Light,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortMode {
    Name,
    Modified,
    Size,
    Type,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Startup {
    Welcome,
    LastFolder,
    OpenDialog,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum OutputMode {
    /// Next to the original, with a suffix / naming pattern.
    SameFolder,
    /// Into a chosen folder.
    Folder,
    /// Into a sub-folder of each picture's folder (e.g. "resized").
    SubFolder,
    /// Replace the originals (only after explicit confirmation).
    Replace,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConflictPolicy {
    Rename,
    Overwrite,
    Skip,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    pub mode: SizeMode,
    pub width: u32,
    pub height: u32,
    pub percent: f32,
}

pub fn builtin_presets() -> Vec<Preset> {
    let wh = |w: u32, h: u32| Preset { name: format!("{w} x {h}"), mode: SizeMode::Fit, width: w, height: h, percent: 100.0 };
    vec![
        wh(3840, 2160),
        wh(2560, 1440),
        wh(1920, 1080),
        wh(1600, 1200),
        wh(1280, 1024),
        wh(1024, 768),
        wh(800, 600),
        wh(640, 480),
        Preset { name: "50% of original".into(), mode: SizeMode::Percent, width: 0, height: 0, percent: 50.0 },
        Preset { name: "25% of original".into(), mode: SizeMode::Percent, width: 0, height: 0, percent: 25.0 },
    ]
}

/// Everything that defines a batch run; saved as reusable profiles.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct BatchSettings {
    pub resize_enabled: bool,
    pub resize: ResizeSpec,
    pub encode: EncodeSettings,
    pub output: OutputMode,
    pub folder: Option<PathBuf>,
    pub subfolder: String,
    pub keep_structure: bool,
    /// Naming pattern; tokens: {name} {suffix} {width} {height} {percent} {ext} {counter} {date} {format}
    pub pattern: String,
    pub suffix: String,
    pub conflict: ConflictPolicy,
    pub auto_orient: bool,
    pub threads: usize,
    pub watermark: crate::watermark::Watermark,
    /// Second watermark, stamped after the first (old files have none: off).
    pub watermark2: crate::watermark::Watermark,
    /// Give each output file the dates (created, modified, accessed) of its original.
    pub keep_dates: bool,
    /// Enlarge pictures with the local enhanced upscaler before resizing.
    pub upscale: bool,
    pub upscale_factor: f32,
    /// Detail restored while enlarging (0..100).
    pub upscale_detail: f32,
}

impl Default for BatchSettings {
    fn default() -> Self {
        Self {
            resize_enabled: true,
            resize: ResizeSpec::default(),
            encode: EncodeSettings::default(),
            output: OutputMode::SameFolder,
            folder: None,
            subfolder: "resized".into(),
            keep_structure: true,
            pattern: "{name}{suffix}".into(),
            suffix: "_resized".into(),
            conflict: ConflictPolicy::Rename,
            auto_orient: true,
            threads: 0,
            watermark: crate::watermark::Watermark::default(),
            watermark2: crate::watermark::Watermark::second(),
            keep_dates: false,
            upscale: false,
            upscale_factor: 2.0,
            upscale_detail: 50.0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BatchProfile {
    pub name: String,
    pub settings: BatchSettings,
}

/// Screen capture settings.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct ShotSettings {
    /// Where "Save directly" puts the files (default: Pictures\Screenshots).
    pub folder: Option<PathBuf>,
    /// File name pattern; tokens {date} {time} {counter}.
    pub pattern: String,
    pub png: bool,
    pub quality: u8,
    /// System-wide shortcut, e.g. "Ctrl+Shift+X" (several keys allowed).
    pub hotkey: String,
    /// Hide NinjaSight while capturing.
    pub hide_window: bool,
    pub delay_ms: u32,
    /// Copy every capture to the clipboard as well.
    pub auto_clipboard: bool,
    /// Keep the shortcut ready even when NinjaSight Pro is closed (small helper started with Windows).
    pub always_ready: bool,
    /// Correct captures taken on HDR monitors (washed-out / too bright) automatically.
    pub hdr_fix: bool,
    /// Strength of that correction (0..100, 50 = standard).
    pub hdr_strength: f32,
    /// Burst mode: a live area, one picture per click.
    pub burst: BurstSettings,
}

impl Default for ShotSettings {
    fn default() -> Self {
        Self { folder: None, pattern: "Screenshot {date} {time}".into(), png: true, quality: 92, hotkey: "Ctrl+Shift+X".into(), hide_window: false, delay_ms: 350, auto_clipboard: false, always_ready: true, hdr_fix: false, hdr_strength: 50.0, burst: BurstSettings::default() }
    }
}

impl ShotSettings {
    /// Where burst pictures go: the burst folder, or the screenshot folder when it is empty.
    pub fn burst_folder(&self) -> PathBuf {
        self.burst.folder.clone().filter(|p| !p.as_os_str().is_empty()).or_else(|| self.folder.clone()).unwrap_or_else(crate::screenshot::default_folder)
    }

    /// The burst shortcut to register (None while burst mode is off or the keys are not valid).
    pub fn burst_hotkey(&self) -> Option<crate::winsys::Hotkey> {
        if self.burst.enabled { crate::winsys::Hotkey::parse(&self.burst.hotkey) } else { None }
    }
}

/// Burst screenshot mode (off by default).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct BurstSettings {
    pub enabled: bool,
    /// None = the screenshot folder.
    pub folder: Option<PathBuf>,
    /// System-wide shortcut that starts / stops it.
    pub hotkey: String,
    /// The last area used (kept by the burst helper, see `Settings::save_burst_area`).
    pub last_area: Option<SavedArea>,
}

impl Default for BurstSettings {
    fn default() -> Self {
        Self { enabled: false, folder: None, hotkey: "Ctrl+Shift+B".into(), last_area: None }
    }
}

/// A burst area in physical screen pixels (x0, y0, x1, y1; x1 / y1 exclusive) and the
/// monitor it was on (x, y, w, h).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct SavedArea {
    pub rect: (i32, i32, i32, i32),
    pub monitor: (i32, i32, i32, i32),
}

/// Folder for new collages (None = same as the configured screenshot folder).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct CollageSettings {
    pub folder: Option<PathBuf>,
    /// File name pattern; tokens {date} {time} {counter} {count} (pictures in it) {layout}.
    pub pattern: String,
    /// Ask for the folder and name every time (in the image browser) instead of saving directly.
    pub ask: bool,
    /// Open the new collage in the viewer.
    pub open_after: bool,
}

impl Default for CollageSettings {
    fn default() -> Self {
        Self { folder: None, pattern: "Collage {date} {time}".into(), ask: false, open_after: true }
    }
}

impl CollageSettings {
    /// Old default collage folder (before 1.3.0: collages followed the screenshots folder).
    pub fn default_folder() -> PathBuf {
        dirs::picture_dir().unwrap_or_else(|| dirs::home_dir().unwrap_or_default()).join("Collage")
    }
    /// File name (with extension) from the pattern.
    pub fn file_name(&self, counter: u32, count: usize, layout: &str, ext: &str) -> String {
        let now = chrono::Local::now();
        let pat = if self.pattern.trim().is_empty() { "Collage {date} {time}" } else { self.pattern.as_str() };
        let name = pat
            .replace("{date}", &now.format("%Y-%m-%d").to_string())
            .replace("{time}", &now.format("%H-%M-%S").to_string())
            .replace("{counter}", &format!("{counter:03}"))
            .replace("{count}", &count.to_string())
            .replace("{layout}", layout);
        let clean: String = name.chars().map(|c| if "\\/:*?\"<>|".contains(c) { '-' } else { c }).collect();
        let clean = clean.trim().to_string();
        format!("{}.{ext}", if clean.is_empty() { "Collage".to_string() } else { clean })
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    // Viewer
    pub bg_color: [u8; 3],
    pub bg_opacity: f32,
    pub window_mode: WindowMode,
    pub always_on_top: bool,
    pub start_fullscreen: bool,
    pub fullscreen_black: bool,
    pub default_zoom: ZoomMode,
    pub toolbar_autohide: bool,
    pub autohide_secs: f32,
    pub wheel_sensitivity: f32,
    pub smooth_zoom: bool,
    pub show_info: bool,
    pub show_thumbstrip: bool,
    pub close_on_backdrop_click: bool,
    pub sort: SortMode,
    pub sort_desc: bool,
    pub include_projects_in_folder: bool,
    pub pixel_grid_zoom: bool,
    /// Monitor the window was on last time (index in the system's monitor list).
    pub last_monitor: Option<usize>,
    /// Shrink the interface automatically on small screens.
    pub compact_auto: bool,
    // Annotation defaults
    pub ann_style: Style,
    pub highlighter_color: [u8; 4],
    pub highlight_fill: [u8; 4],
    pub numbering: NumberStyle,
    /// Markers get progressive numbers automatically.
    pub marker_auto: bool,
    pub marker_start: u32,
    pub marker_step: u32,
    /// Number used when automatic numbering is off.
    pub marker_manual: u32,
    /// Size (radius, screen points at "fit") of new numbered markers / points;
    /// updated whenever the user resizes one.
    pub marker_radius: f32,
    /// Fill / border of new numbered markers and points.
    pub marker_fill: [u8; 4],
    pub marker_border: [u8; 4],
    pub marker_border_on: bool,
    pub marker_border_width: f32,
    /// Shape drawn by the Shapes tool.
    pub shape_kind: crate::annot::PolyKind,
    /// Symbol drawn by the Shapes tool instead of a shape (empty = the shape).
    pub shape_symbol: String,
    /// Vignette defaults: colour (alpha = strength) and edge softness.
    pub vignette_color: [u8; 4],
    pub vignette_softness: f32,
    /// Magnifier defaults: zoom and lens radius (screen points at fit).
    pub magnifier_zoom: f32,
    pub magnifier_radius: f32,
    pub point_radius: f32,
    /// Include annotations in the picture when saving from Edit (Overwrite / Save a copy).
    #[serde(default = "default_true")]
    pub include_annotations: bool,
    pub show_objects_panel: bool,
    pub show_adjust_panel: bool,
    pub show_histogram: bool,
    /// New pen strokes are smoothed automatically.
    pub pen_smooth_auto: bool,
    /// Spotlight areas are ellipses instead of rectangles.
    pub spotlight_round: bool,
    pub brush_size: f32,
    pub brush_hardness: f32,
    /// Patch tool works as a brush (several passes, replace at the end).
    pub patch_brush: bool,
    /// How often each font was used (the 3 most used are listed first).
    pub font_usage: BTreeMap<String, u32>,
    /// Edit › Upscale and Sharpness panel.
    pub edit_upscale_factor: f32,
    pub edit_upscale_detail: f32,
    pub edit_sharpness: f32,
    // Resizer
    pub resize_spec: ResizeSpec,
    pub resize_encode: EncodeSettings,
    pub resize_suffix: String,
    pub resize_dest: Option<PathBuf>,
    pub watermark: crate::watermark::Watermark,
    pub watermark2: crate::watermark::Watermark,
    pub default_preset: String,
    pub user_presets: Vec<Preset>,
    pub batch: BatchSettings,
    pub profiles: Vec<BatchProfile>,
    // Export
    pub export_quality: u8,
    pub pdf_page: String,
    pub pdf_margin_mm: f32,
    pub pdf_per_page: u32,
    pub pdf_captions: bool,
    pub pdf_landscape: Option<bool>,
    // General
    pub theme: Theme,
    pub language: String,
    pub ui_scale: f32,
    pub shortcuts: BTreeMap<String, String>,
    pub recent_files: Vec<PathBuf>,
    pub recent_projects: Vec<PathBuf>,
    pub favorites: Vec<PathBuf>,
    pub max_recent: usize,
    pub startup: Startup,
    pub last_folder: Option<PathBuf>,
    pub auto_recovery: bool,
    pub recovery_interval_secs: u64,
    pub first_run_done: bool,
    pub show_recent_projects: bool,
    /// Look for a newer version on GitHub (at start and every 12 hours).
    pub check_updates: bool,
    /// Maximum size of the thumbnail cache folder.
    #[serde(default = "default_thumb_cache_mb")]
    pub thumb_cache_mb: u32,
    pub shot: ShotSettings,
    pub collage: CollageSettings,
    /// Settings migrations already applied (missing in older files = 0).
    #[serde(default)]
    pub migrated: u32,
}

impl Default for Settings {
    fn default() -> Self {
        let mut s = Self {
            bg_color: [12, 13, 16],
            bg_opacity: 0.86,
            window_mode: WindowMode::Overlay,
            always_on_top: false,
            start_fullscreen: false,
            fullscreen_black: true,
            default_zoom: ZoomMode::FitLarge,
            toolbar_autohide: true,
            autohide_secs: 2.5,
            wheel_sensitivity: 1.0,
            smooth_zoom: true,
            show_info: true,
            show_thumbstrip: true,
            close_on_backdrop_click: false,
            sort: SortMode::Name,
            sort_desc: false,
            include_projects_in_folder: true,
            pixel_grid_zoom: true,
            last_monitor: None,
            compact_auto: true,
            ann_style: Style::default(),
            highlighter_color: [255, 230, 0, 255],
            highlight_fill: [255, 235, 59, 110],
            numbering: NumberStyle::Numeric,
            marker_auto: true,
            marker_start: 1,
            marker_step: 1,
            marker_manual: 1,
            marker_radius: 14.0,
            marker_fill: [232, 37, 37, 255],
            marker_border: [255, 255, 255, 255],
            marker_border_on: true,
            marker_border_width: 2.0,
            shape_kind: crate::annot::PolyKind::Star,
            shape_symbol: String::new(),
            vignette_color: [0, 0, 0, 190],
            vignette_softness: 0.6,
            magnifier_zoom: 2.5,
            magnifier_radius: 70.0,
            point_radius: 6.0,
            include_annotations: true,
            show_objects_panel: false,
            show_adjust_panel: true,
            show_histogram: true,
            pen_smooth_auto: true,
            spotlight_round: false,
            brush_size: 40.0,
            brush_hardness: 0.6,
            patch_brush: false,
            font_usage: BTreeMap::new(),
            edit_upscale_factor: 2.0,
            edit_upscale_detail: 50.0,
            edit_sharpness: 30.0,
            resize_spec: ResizeSpec::default(),
            resize_encode: EncodeSettings::default(),
            resize_suffix: "_resized".into(),
            resize_dest: None,
            watermark: crate::watermark::Watermark::default(),
            watermark2: crate::watermark::Watermark::second(),
            default_preset: "1920 x 1080".into(),
            user_presets: Vec::new(),
            batch: BatchSettings::default(),
            profiles: Vec::new(),
            export_quality: 92,
            pdf_page: "A4".into(),
            pdf_margin_mm: 10.0,
            pdf_per_page: 1,
            pdf_captions: true,
            pdf_landscape: None,
            theme: Theme::Dark,
            language: "en".into(),
            ui_scale: 1.0,
            shortcuts: BTreeMap::new(),
            recent_files: Vec::new(),
            recent_projects: Vec::new(),
            favorites: Vec::new(),
            max_recent: 15,
            startup: Startup::Welcome,
            last_folder: None,
            auto_recovery: true,
            recovery_interval_secs: 30,
            first_run_done: false,
            show_recent_projects: true,
            check_updates: true,
            thumb_cache_mb: default_thumb_cache_mb(),
            shot: ShotSettings::default(),
            collage: CollageSettings::default(),
            migrated: 3,
        };
        s.resize_spec.filter = Filter::Lanczos;
        s.resize_encode.format = OutFormat::Original;
        s
    }
}

/// Portable mode: a file named `portable.txt` (or folder `data`) next to the exe.
pub fn is_portable() -> bool {
    exe_dir().map(|d| d.join("portable.txt").exists() || d.join("NinjaSight-data").is_dir()).unwrap_or(false)
}

pub fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf))
}

/// True when files can be created inside `d` (the folder is created if needed).
fn writable(d: &Path) -> bool {
    if std::fs::create_dir_all(d).is_err() {
        return false;
    }
    let probe = d.join(format!(".write-test-{}", std::process::id()));
    let ok = std::fs::write(&probe, b"ok").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

static DATA_NOTE: OnceLock<Option<String>> = OnceLock::new();

/// Why the settings live somewhere other than the usual place (shown in Settings).
/// True when settings can be written in the data folder.
pub fn data_writable() -> bool {
    writable(&data_dir())
}

pub fn data_dir_note() -> Option<String> {
    data_dir();
    DATA_NOTE.get().cloned().flatten()
}

pub fn data_dir() -> PathBuf {
    static D: OnceLock<PathBuf> = OnceLock::new();
    D.get_or_init(|| {
        // Preferred place first, then fall back to folders that are always writable,
        // so settings are never silently lost (e.g. a portable copy in a read-only folder).
        let mut candidates: Vec<(PathBuf, &str)> = Vec::new();
        if is_portable() {
            candidates.push((exe_dir().unwrap_or_default().join("NinjaSight-data"), "portable folder"));
        }
        if let Some(c) = dirs::config_dir() {
            candidates.push((c.join("NinjaSight Pro"), "user profile"));
        }
        if let Some(c) = dirs::data_local_dir() {
            candidates.push((c.join("NinjaSight Pro"), "local user data"));
        }
        candidates.push((std::env::temp_dir().join("NinjaSight Pro"), "temporary folder"));
        let first = candidates.first().map(|(p, _)| p.clone()).unwrap_or_default();
        let mut chosen = first.clone();
        let mut note = None;
        for (i, (p, label)) in candidates.iter().enumerate() {
            if writable(p) {
                chosen = p.clone();
                if i > 0 {
                    note = Some(format!(
                        "{} is not writable; settings are kept in the {label} instead ({}).",
                        first.display(),
                        p.display()
                    ));
                }
                break;
            }
        }
        let _ = DATA_NOTE.set(note);
        // First start after the rename: take over the previous product's settings.
        if !chosen.join("settings.json").exists() {
            if let Some(old) = dirs::config_dir().map(|c| c.join("PixelView Pro").join("settings.json")) {
                if old.exists() {
                    let _ = std::fs::copy(&old, chosen.join("settings.json"));
                }
            }
        }
        chosen
    })
    .clone()
}

pub fn default_thumb_cache_mb() -> u32 {
    500
}

fn default_true() -> bool {
    true
}

/// Folder proposed for a file saved or exported from `src`: the configured
/// screenshot folder when `src` is a capture in the program's data folder
/// (e.g. opened from the screenshot overlay's Edit), otherwise the folder of `src`.
pub fn output_folder_for(src: &Path, s: &Settings) -> PathBuf {
    if src.starts_with(data_dir().join("screenshots")) {
        let f = s.shot.folder.clone().unwrap_or_else(crate::screenshot::default_folder);
        let _ = std::fs::create_dir_all(&f);
        f
    } else {
        src.parent().map(Path::to_path_buf).unwrap_or_default()
    }
}

pub fn cache_dir() -> PathBuf {
    let d = if is_portable() {
        data_dir().join("cache")
    } else {
        dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("NinjaSight Pro")
    };
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn recovery_dir() -> PathBuf {
    let d = data_dir().join("recovery");
    let _ = std::fs::create_dir_all(&d);
    d
}

impl Settings {
    pub fn path() -> PathBuf {
        data_dir().join("settings.json")
    }

    /// Folder for a collage: the one chosen in Settings › Collage, or the
    /// configured screenshot folder when none was chosen.
    pub fn collage_folder(&self) -> PathBuf {
        self.collage.folder.clone().unwrap_or_else(|| self.shot.folder.clone().unwrap_or_else(crate::screenshot::default_folder))
    }

    pub fn load() -> Settings {
        let p = Self::path();
        let mut s: Settings = match std::fs::read(&p) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
            Err(_) => Settings::default(),
        };
        s.migrate();
        s
    }

    /// One-time changes to settings saved by older versions.
    pub(crate) fn migrate(&mut self) {
        // The numbering style of new notes and markers is one setting.
        self.ann_style.number_style = self.numbering;
        if self.migrated < 1 {
            // 1.2.2: screenshots go to Pictures\Screenshot (was "Screenshots") and the
            // NinjaSight window always stays in the capture.
            let old = dirs::picture_dir().map(|p| p.join("Screenshots"));
            if self.shot.folder.is_some() && self.shot.folder == old {
                self.shot.folder = None;
            }
            self.shot.hide_window = false;
            self.migrated = 1;
        }
        if self.migrated < 2 {
            // 1.3.0: collages follow the screenshot folder; the old default
            // Pictures\Collage (or home\Collage) becomes "same as screenshots".
            let old = CollageSettings::default_folder();
            let old_home = dirs::home_dir().unwrap_or_default().join("Collage");
            if let Some(f) = &self.collage.folder {
                if *f == old || *f == old_home {
                    self.collage.folder = None;
                }
            }
            self.migrated = 2;
        }
        if self.migrated < 3 {
            // 1.3.2: folders sort by Name ascending and saved pictures include annotations.
            self.sort = SortMode::Name;
            self.sort_desc = false;
            self.include_annotations = true;
            self.migrated = 3;
        }
    }

    pub fn save(&self) -> Result<(), String> {
        // The burst helper process updates `last_area` on disk: never overwrite it with this copy's older value.
        let mut s = self.clone();
        s.shot.burst.last_area = Self::load().shot.burst.last_area;
        let b = serde_json::to_vec_pretty(&s).map_err(|e| e.to_string())?;
        crate::imaging::write_atomic(&Self::path(), &b)
    }

    /// Remembers the burst area: reads the settings fresh (the program may have changed
    /// them meanwhile), changes only this field and writes them back.
    pub fn save_burst_area(a: SavedArea) -> Result<(), String> {
        let mut s = Self::load();
        if s.shot.burst.last_area == Some(a) {
            return Ok(());
        }
        s.shot.burst.last_area = Some(a);
        let b = serde_json::to_vec_pretty(&s).map_err(|e| e.to_string())?;
        crate::imaging::write_atomic(&Self::path(), &b)
    }

    pub fn push_recent(&mut self, path: &Path) {
        let list = if crate::imaging::is_project_path(path) { &mut self.recent_projects } else { &mut self.recent_files };
        list.retain(|p| p != path);
        list.insert(0, path.to_path_buf());
        list.truncate(self.max_recent.max(1));
    }

    pub fn all_presets(&self) -> Vec<Preset> {
        let mut v = builtin_presets();
        v.extend(self.user_presets.iter().cloned());
        v
    }
}
