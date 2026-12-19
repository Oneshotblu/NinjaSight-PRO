//! Updates: when allowed (Settings › Updates › Check for updates), the newest
//! release of the project on GitHub is read once at start and every 12 hours.
//! A newer version shows a red button in the window controls; it downloads the
//! installer into the Downloads folder and starts it on request. Only the public
//! release list is read: nothing about the user or their pictures is sent.

use crate::app::*;
use crate::icons;
use eframe::egui::{self, Color32, CornerRadius, vec2};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub const REPO: &str = "Oneshotblu/NinjaSight-PRO";
pub const REPO_URL: &str = "https://github.com/Oneshotblu/NinjaSight-PRO";
/// The release list (also pre-releases, which "latest" would skip).
const API: &str = "https://api.github.com/repos/Oneshotblu/NinjaSight-PRO/releases?per_page=20";
const AGENT: &str = "NinjaSight-Pro-update-check";

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub name: String,
    pub notes: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size: u64,
    pub page: String,
}

#[derive(Clone, Debug, Default)]
pub enum Status {
    /// Not checked yet (or checking switched off).
    #[default]
    Unknown,
    Checking,
    UpToDate { latest: String },
    Available(Release),
    Failed(String),
}

#[derive(Clone, Debug, Default)]
pub enum Download {
    #[default]
    Idle,
    Running { done: u64, total: u64 },
    Done(PathBuf),
    Failed(String),
}

#[derive(Default)]
pub struct Shared {
    pub status: Status,
    pub checked_at: Option<chrono::DateTime<chrono::Local>>,
    pub download: Download,
}

#[derive(Default)]
pub struct UpdateUi {
    pub shared: Arc<Mutex<Shared>>,
    /// The update window is open.
    pub open: bool,
    /// A manual check is running: open the update window when a newer version is found.
    forced_wait: bool,
    /// When the next automatic check is due (app clock, seconds).
    next_check: f64,
    started: bool,
}

/// The version shown on the start screen and in Settings › Updates.
pub fn version_label() -> String {
    format!("Version {}", env!("CARGO_PKG_VERSION"))
}

/// Whether a check is due. A manual check ("Check for updates now") always is:
/// it ignores the 12-hour interval and any skipped version.
pub fn should_check(now: f64, next_check: f64, manual: bool) -> bool {
    manual || now >= next_check
}

/// "1.2.7" from "NinjaSightPro-Setup-1.2.7.exe", "v1.2.7" or "1.2.7".
pub fn version_in(s: &str) -> Option<Vec<u32>> {
    let mut best: Option<Vec<u32>> = None;
    for part in s.split(|c: char| !(c.is_ascii_digit() || c == '.')) {
        let p = part.trim_matches('.');
        let nums: Vec<u32> = p.split('.').filter_map(|x| x.parse().ok()).collect();
        if nums.len() >= 2 && p.split('.').count() == nums.len() && best.as_ref().map(|b| nums.len() > b.len()).unwrap_or(true) {
            best = Some(nums);
        }
    }
    best
}

pub fn newer(a: &[u32], b: &[u32]) -> bool {
    let n = a.len().max(b.len());
    for i in 0..n {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

/// The CHANGELOG shipped inside the program (its "### New in X.Y.Z" sections
/// are the changes of each version).
const CHANGELOG: &str = include_str!("../CHANGELOG.md");

/// The changes of the versions newer than `installed` and not newer than this
/// program, newest version first: (version, lines starting with "- ").
pub fn whats_new_since(installed: &str) -> Vec<(String, Vec<String>)> {
    let from = version_in(installed).unwrap_or_default();
    let upto = version_in(env!("CARGO_PKG_VERSION")).unwrap_or_default();
    let mut found: Vec<(Vec<u32>, Vec<String>)> = Vec::new();
    let mut cur: Option<(Vec<u32>, Vec<String>)> = None;
    for line in CHANGELOG.lines() {
        if let Some(head) = line.strip_prefix("### New in ") {
            if let Some(c) = cur.take() {
                found.push(c);
            }
            if let Some(v) = version_in(head).filter(|v| newer(v, &from) && !newer(v, &upto)) {
                cur = Some((v, Vec::new()));
            }
            continue;
        }
        if let Some((_, items)) = cur.as_mut() {
            if let Some(item) = line.strip_prefix("- ") {
                items.push(item.to_string());
            }
        }
    }
    if let Some(c) = cur {
        found.push(c);
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|(v, items)| (v.iter().map(|n| n.to_string()).collect::<Vec<_>>().join("."), items)).collect()
}

/// Reads the release list answer and keeps the newest published release that
/// carries an installer (drafts are skipped).
pub fn parse_release(json: &str) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|_| "The release information could not be read.".to_string())?;
    let list: Vec<serde_json::Value> = match v {
        serde_json::Value::Array(a) => a,
        other => vec![other],
    };
    let mut best: Option<Release> = None;
    let mut first_err = None;
    for r in list.iter().filter(|r| !r["draft"].as_bool().unwrap_or(false)) {
        match parse_one(r) {
            Ok(rel) => {
                let better = best.as_ref().map(|b| newer(&version_in(&rel.version).unwrap_or_default(), &version_in(&b.version).unwrap_or_default())).unwrap_or(true);
                if better {
                    best = Some(rel);
                }
            }
            Err(e) => {
                first_err.get_or_insert(e);
            }
        }
    }
    best.ok_or_else(|| first_err.unwrap_or_else(|| "No release is published yet.".into()))
}

/// One release: the version comes from the installer's file name (the tag may
/// be a name such as "Alba").
fn parse_one(v: &serde_json::Value) -> Result<Release, String> {
    let assets = v["assets"].as_array().cloned().unwrap_or_default();
    let setup = assets
        .iter()
        .filter(|a| a["name"].as_str().map(|n| n.to_ascii_lowercase().ends_with(".exe")).unwrap_or(false))
        .max_by_key(|a| a["name"].as_str().map(|n| n.to_ascii_lowercase().contains("setup")).unwrap_or(false))
        .ok_or("The newest release has no installer.")?;
    let asset_name = setup["name"].as_str().unwrap_or_default().to_string();
    let tag = v["tag_name"].as_str().unwrap_or_default();
    let ver = version_in(&asset_name).or_else(|| version_in(tag)).or_else(|| version_in(v["name"].as_str().unwrap_or_default())).ok_or("The newest release does not say its version.")?;
    Ok(Release {
        version: ver.iter().map(|n| n.to_string()).collect::<Vec<_>>().join("."),
        name: v["name"].as_str().filter(|s| !s.is_empty()).unwrap_or(tag).to_string(),
        notes: v["body"].as_str().unwrap_or_default().to_string(),
        asset_url: setup["browser_download_url"].as_str().unwrap_or_default().to_string(),
        asset_size: setup["size"].as_u64().unwrap_or(0),
        asset_name,
        page: v["html_url"].as_str().unwrap_or(REPO_URL).to_string(),
    })
}

/// Test switch: NINJASIGHT_UPDATE_TEST=1 pretends this copy is very old, so the
/// red button and the download can be tried against the real release.
fn test_mode() -> bool {
    std::env::var("NINJASIGHT_UPDATE_TEST").map(|v| v == "1").unwrap_or(false)
}

fn current() -> Vec<u32> {
    if test_mode() {
        return vec![0, 0, 1];
    }
    version_in(env!("CARGO_PKG_VERSION")).unwrap_or_default()
}

/// Starts a check in the background.
pub fn check_now(app: &mut App, ctx: &egui::Context) {
    let shared = app.update.shared.clone();
    {
        let mut s = shared.lock().unwrap();
        if matches!(s.status, Status::Checking) {
            return;
        }
        s.status = Status::Checking;
    }
    let c = ctx.clone();
    std::thread::spawn(move || {
        let r = std::panic::catch_unwind(|| net::get(API, None).and_then(|b| parse_release(&String::from_utf8_lossy(&b)))).unwrap_or_else(|_| Err("Unexpected error.".into()));
        let mut s = shared.lock().unwrap();
        s.checked_at = Some(chrono::Local::now());
        s.status = match r {
            Ok(rel) => {
                let v = version_in(&rel.version).unwrap_or_default();
                if newer(&v, &current()) { Status::Available(rel) } else { Status::UpToDate { latest: rel.version } }
            }
            Err(e) => Status::Failed(e),
        };
        c.request_repaint();
    });
}

/// "Check for updates now": a check at once, ignoring the interval; the update
/// window opens by itself if a newer version is found.
pub fn check_now_manual(app: &mut App, ctx: &egui::Context) {
    app.update.started = true;
    app.update.next_check = App::now(ctx) + 12.0 * 3600.0;
    app.update.forced_wait = true;
    check_now(app, ctx);
}

/// Every frame: the automatic checks.
pub fn tick(app: &mut App, ctx: &egui::Context) {
    // A manual check that has just finished with a newer version opens the update window.
    let forced_done = app.update.forced_wait && {
        let s = app.update.shared.lock().unwrap();
        !matches!(s.status, Status::Checking)
    };
    if forced_done {
        app.update.forced_wait = false;
        if available(app).is_some() {
            app.update.open = true;
        }
    }
    if (app.screenshot.is_some() && !test_mode()) || app.ui_test || app.installer_mode {
        return;
    }
    let now = App::now(ctx);
    if ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::unique("update-check-now"))).unwrap_or(false) {
        check_now_manual(app, ctx);
        return;
    }
    if !app.s.check_updates {
        return;
    }
    if !app.update.started {
        app.update.started = true;
        // A few seconds after start, so opening a picture is never slowed down.
        app.update.next_check = now + if test_mode() { 0.0 } else { 4.0 };
    }
    if should_check(now, app.update.next_check, false) {
        app.update.next_check = now + 12.0 * 3600.0;
        check_now(app, ctx);
    }
    ctx.request_repaint_after(std::time::Duration::from_secs_f64((app.update.next_check - now).clamp(1.0, 3600.0)));
}

/// The available update, if any.
pub fn available(app: &App) -> Option<Release> {
    match &app.update.shared.lock().unwrap().status {
        Status::Available(r) => Some(r.clone()),
        _ => None,
    }
}

/// The red button in the window controls (nothing when there is no update).
pub fn button(app: &mut App, ui: &mut egui::Ui) {
    let Some(rel) = available(app) else { return };
    let red = Color32::from_rgb(214, 48, 49);
    let t = ui.ctx().input(|i| i.time) as f32;
    let glow = 0.75 + 0.25 * (t * 2.5).sin().abs();
    let galley = ui.painter().layout_no_wrap("Update".into(), icons::semibold(13.0), Color32::WHITE);
    let (r, resp) = ui.allocate_exact_size(vec2(galley.size().x + 40.0, 30.0), egui::Sense::click());
    let fill = if resp.hovered() { Color32::from_rgb(235, 60, 60) } else { red.gamma_multiply(glow).to_opaque() };
    ui.painter().rect_filled(r, CornerRadius::same(8), fill);
    // Download arrow.
    let c = egui::pos2(r.min.x + 15.0, r.center().y);
    let st = egui::Stroke::new(1.8, Color32::WHITE);
    ui.painter().line_segment([c + vec2(0.0, -6.0), c + vec2(0.0, 4.0)], st);
    ui.painter().line_segment([c + vec2(-4.0, 0.5), c + vec2(0.0, 4.5)], st);
    ui.painter().line_segment([c + vec2(4.0, 0.5), c + vec2(0.0, 4.5)], st);
    ui.painter().line_segment([c + vec2(-5.5, 7.0), c + vec2(5.5, 7.0)], st);
    ui.painter().galley(egui::pos2(r.min.x + 28.0, r.center().y - galley.size().y / 2.0), galley, Color32::WHITE);
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
    if resp.on_hover_text(format!("NinjaSight Pro {} is available (you have {}) · click to download and install it", rel.version, env!("CARGO_PKG_VERSION"))).clicked() {
        app.update.open = true;
    }
}

/// One line on the update state, for About and Settings.
pub fn status_text(app: &App) -> String {
    let s = app.update.shared.lock().unwrap();
    let when = s.checked_at.map(|t| format!(" (checked {})", t.format("%Y-%m-%d %H:%M"))).unwrap_or_default();
    match &s.status {
        Status::Unknown if !app.s.check_updates => "Checking for updates is switched off (Settings › Updates).".into(),
        Status::Unknown => "Not checked yet.".into(),
        Status::Checking => "Checking for updates…".into(),
        Status::UpToDate { latest } => format!("Up to date: the newest published version is {latest}{when}."),
        Status::Available(r) => format!("Version {} is available (red Update button at the top right){when}.", r.version),
        Status::Failed(e) => format!("Could not check for updates{when}: {e}"),
    }
}

/// The first `max_lines` lines of the release notes (long lines count as
/// several), and whether something was left out.
pub fn short_notes(notes: &str, max_lines: usize) -> (String, bool) {
    let mut out = Vec::new();
    let mut used = 0;
    for line in notes.lines() {
        let cost = 1 + line.chars().count() / 70;
        if used + cost > max_lines {
            if out.is_empty() {
                let s: String = line.chars().take(max_lines * 70).collect();
                return (format!("{s}…"), true);
            }
            out.push("…".to_string());
            return (out.join("\n"), true);
        }
        used += cost;
        out.push(line.to_string());
    }
    (out.join("\n"), false)
}

/// The update window: what is new, download, then install.
pub fn window(app: &mut App, ctx: &egui::Context) {
    if !app.update.open {
        return;
    }
    let Some(rel) = available(app) else {
        app.update.open = false;
        return;
    };
    let pal = icons::palette(app.dark());
    let dl = app.update.shared.lock().unwrap().download.clone();
    let mut close = false;
    let mut start_dl = false;
    let mut install: Option<PathBuf> = None;
    // A plain window (nothing scrolls): long release notes are shortened to what
    // fits, the whole text is on the release page.
    let room = ctx.content_rect().height() - 300.0;
    let max_lines = ((room / 17.0).floor() as usize).clamp(2, 12);
    egui::Modal::new(egui::Id::unique("update-modal")).show(ctx, |ui| {
        ui.set_width(460.0f32.min(ctx.content_rect().width() - 60.0).max(240.0));
        ui.label(egui::RichText::new(format!("NinjaSight Pro {} is available", rel.version)).font(icons::semibold(18.0)));
        ui.label(egui::RichText::new(format!("You have version {}. Release “{}”.", env!("CARGO_PKG_VERSION"), rel.name)).color(pal.text_dim));
        if !rel.notes.trim().is_empty() {
            ui.add_space(6.0);
            let (notes, cut) = short_notes(rel.notes.trim(), max_lines);
            ui.label(egui::RichText::new(notes).size(12.5));
            if cut && ui.link("Read everything on the release page").clicked() {
                ctx.open_url(egui::OpenUrl::new_tab(&rel.page));
            }
        }
        ui.add_space(8.0);
        match &dl {
            Download::Idle => {
                ui.label(egui::RichText::new(format!("The installer ({}, {}) is saved in your Downloads folder. Your settings, projects and pictures are kept.", rel.asset_name, crate::imaging::human_size(rel.asset_size))).size(12.0).color(pal.text_dim));
                ui.horizontal(|ui| {
                    let b = egui::Button::new(egui::RichText::new("Download update").strong().color(Color32::WHITE)).fill(Color32::from_rgb(214, 48, 49)).min_size(vec2(170.0, 32.0));
                    if ui.add(b).clicked() {
                        start_dl = true;
                    }
                    if ui.button("Later").clicked() {
                        close = true;
                    }
                    if ui.link("Release page").clicked() {
                        ctx.open_url(egui::OpenUrl::new_tab(&rel.page));
                    }
                });
            }
            Download::Running { done, total } => {
                let f = if *total > 0 { *done as f32 / *total as f32 } else { 0.0 };
                ui.add(egui::ProgressBar::new(f).show_percentage().animate(true));
                ui.label(egui::RichText::new(format!("{} of {}", crate::imaging::human_size(*done), crate::imaging::human_size(*total))).size(12.0).color(pal.text_dim));
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                if ui.button("Hide (keeps downloading)").clicked() {
                    close = true;
                }
            }
            Download::Done(p) => {
                ui.label(format!("Downloaded: {}", p.display()));
                let admin = if crate::explorer::is_machine_copy(&crate::explorer::exe_path()) { " This copy is installed for all users, so Windows asks for administrator permission to update it." } else { "" };
                ui.label(egui::RichText::new(format!("Install now starts the installer and closes NinjaSight Pro (unsaved work: you are asked first); in the installer choose Update now.{admin}")).size(12.0).color(pal.text_dim));
                ui.horizontal(|ui| {
                    let b = egui::Button::new(egui::RichText::new("Install now").strong().color(Color32::WHITE)).fill(Color32::from_rgb(214, 48, 49)).min_size(vec2(150.0, 32.0));
                    if ui.add(b).clicked() {
                        install = Some(p.clone());
                    }
                    if ui.button("Show in folder").clicked() {
                        crate::explorer::show_in_explorer(p);
                    }
                    if ui.button("Later").clicked() {
                        close = true;
                    }
                });
            }
            Download::Failed(e) => {
                ui.label(egui::RichText::new(format!("The download did not succeed: {e}")).color(Color32::from_rgb(230, 110, 90)));
                ui.horizontal(|ui| {
                    if ui.button("Try again").clicked() {
                        start_dl = true;
                    }
                    if ui.link("Release page").clicked() {
                        ctx.open_url(egui::OpenUrl::new_tab(&rel.page));
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            }
        }
    });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close = true;
    }
    if start_dl {
        download(app, ctx, rel);
    }
    if let Some(p) = install {
        match std::process::Command::new(&p).spawn() {
            Ok(_) => {
                app.update.open = false;
                // The old program closes before the update starts (unsaved work: asked first);
                // the installer also closes any other NinjaSight window.
                app.guarded(ctx, Pending::Quit);
            }
            Err(e) => app.error(format!("The installer could not be started: {e}")),
        }
    }
    if close {
        app.update.open = false;
    }
}

fn download(app: &mut App, ctx: &egui::Context, rel: Release) {
    let shared = app.update.shared.clone();
    shared.lock().unwrap().download = Download::Running { done: 0, total: rel.asset_size };
    let c = ctx.clone();
    std::thread::spawn(move || {
        let dir = dirs::download_dir().unwrap_or_else(std::env::temp_dir);
        let dest = dir.join(&rel.asset_name);
        let part = dir.join(format!("{}.part", rel.asset_name));
        let sh = shared.clone();
        let c2 = c.clone();
        let progress = move |done: u64, total: u64| {
            sh.lock().unwrap().download = Download::Running { done, total: if total > 0 { total } else { rel.asset_size } };
            c2.request_repaint();
        };
        let r = (|| -> Result<PathBuf, String> {
            let bytes = net::get(&rel.asset_url, Some(&progress))?;
            if rel.asset_size > 0 && bytes.len() as u64 != rel.asset_size {
                return Err(format!("incomplete file ({} of {} bytes)", bytes.len(), rel.asset_size));
            }
            if bytes.len() < 2 || &bytes[..2] != b"MZ" {
                return Err("the file is not a Windows program".into());
            }
            std::fs::write(&part, &bytes).map_err(|e| e.to_string())?;
            let _ = std::fs::remove_file(&dest);
            std::fs::rename(&part, &dest).map_err(|e| e.to_string())?;
            Ok(dest)
        })();
        shared.lock().unwrap().download = match r {
            Ok(p) => Download::Done(p),
            Err(e) => Download::Failed(e),
        };
        c.request_repaint();
    });
}

/// The About window's notice on updates.
pub fn about_notice(app: &App, ui: &mut egui::Ui) {
    let pal = icons::palette(app.dark());
    egui::Frame::new().fill(pal.hover).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
        ui.set_max_width(440.0);
        ui.label(egui::RichText::new("Update status").strong());
        let st = status_text(app);
        let red = available(app).is_some();
        ui.label(egui::RichText::new(st).color(if red { Color32::from_rgb(230, 80, 70) } else { pal.text }));
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(format!(
                "Disclaimer: this copy is version {} and may not be the newest. When “Check for updates” is on (Settings › Updates), NinjaSight Pro reads the public list of releases at {REPO_URL} when it starts and every 12 hours; nothing about you, this computer or your pictures is sent, and everything else keeps working offline. Updates are only downloaded and installed when you press the red Update button. The software is provided as is, without warranty: keep copies of important pictures.",
                env!("CARGO_PKG_VERSION")
            ))
            .size(11.5)
            .color(pal.text_dim),
        );
    });
}

/// Small HTTPS client on Windows' own WinHTTP (system proxy and certificates).
mod net {
    #[cfg(windows)]
    pub fn get(url: &str, progress: Option<&dyn Fn(u64, u64)>) -> Result<Vec<u8>, String> {
        use windows_sys::Win32::Networking::WinHttp::*;
        let rest = url.strip_prefix("https://").ok_or("only https addresses are used")?;
        let (host, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        let w = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
        unsafe {
            let agent = w(super::AGENT);
            let mut session = WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0);
            if session.is_null() {
                session = WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, std::ptr::null(), std::ptr::null(), 0);
            }
            if session.is_null() {
                return Err("no internet access".into());
            }
            WinHttpSetTimeouts(session, 10_000, 10_000, 15_000, 30_000);
            let close = |h: *mut core::ffi::c_void| {
                if !h.is_null() {
                    WinHttpCloseHandle(h);
                }
            };
            let wh = w(host);
            let conn = WinHttpConnect(session, wh.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT as u16, 0);
            if conn.is_null() {
                close(session);
                return Err("no internet connection".into());
            }
            let verb = w("GET");
            let wp = w(path);
            let req = WinHttpOpenRequest(conn, verb.as_ptr(), wp.as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), WINHTTP_FLAG_SECURE);
            let fail = |msg: &str| {
                close(req);
                close(conn);
                close(session);
                Err(msg.to_string())
            };
            if req.is_null() {
                return fail("the request could not be prepared");
            }
            let headers = w("Accept: application/vnd.github+json, application/octet-stream\r\n");
            if WinHttpSendRequest(req, headers.as_ptr(), u32::MAX, std::ptr::null(), 0, 0, 0) == 0 || WinHttpReceiveResponse(req, std::ptr::null_mut()) == 0 {
                let e = windows_sys::Win32::Foundation::GetLastError();
                return fail(&format!("no internet connection or GitHub cannot be reached (error {e})"));
            }
            let mut code: u32 = 0;
            let mut len = 4u32;
            WinHttpQueryHeaders(req, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, std::ptr::null(), &mut code as *mut u32 as *mut _, &mut len, std::ptr::null_mut());
            if code == 404 {
                return fail("no release is published yet");
            }
            if code != 200 {
                return fail(&format!("GitHub answered {code}"));
            }
            let mut total: u32 = 0;
            let mut len = 4u32;
            WinHttpQueryHeaders(req, WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER, std::ptr::null(), &mut total as *mut u32 as *mut _, &mut len, std::ptr::null_mut());
            let mut out: Vec<u8> = Vec::with_capacity(total as usize);
            let mut buf = vec![0u8; 256 * 1024];
            loop {
                let mut got = 0u32;
                if WinHttpReadData(req, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut got) == 0 {
                    return fail("the connection was interrupted");
                }
                if got == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..got as usize]);
                if let Some(p) = progress {
                    p(out.len() as u64, total as u64);
                }
                if out.len() > 512 * 1024 * 1024 {
                    return fail("the file is too large");
                }
            }
            close(req);
            close(conn);
            close(session);
            Ok(out)
        }
    }

    #[cfg(not(windows))]
    pub fn get(_url: &str, _progress: Option<&dyn Fn(u64, u64)>) -> Result<Vec<u8>, String> {
        Err("checking for updates is available on Windows".into())
    }
}

/// Self-test helpers.
pub fn selftest_parse() -> (bool, bool, bool) {
    let j = r#"{"tag_name":"Alba","name":"","html_url":"https://github.com/x","body":"notes","assets":[{"name":"NinjaSightPro-Setup-9.10.2.exe","size":123,"browser_download_url":"https://github.com/x/a.exe"}]}"#;
    let r = parse_release(j);
    let ok = r.as_ref().map(|r| r.version == "9.10.2" && r.asset_size == 123 && r.name == "Alba").unwrap_or(false);
    (ok, newer(&[1, 2, 10], &[1, 2, 9]) && !newer(&[1, 2, 7], &[1, 2, 7]), !newer(&[1, 2], &[1, 2, 0]))
}

/// Self-test (NINJASIGHT_TEST_DOWNLOAD=1): downloads the real installer and
/// checks its size and that it is a Windows program.
pub fn selftest_download(dir: &std::path::Path) -> Option<Result<u64, String>> {
    if std::env::var("NINJASIGHT_TEST_DOWNLOAD").map(|v| v != "1").unwrap_or(true) {
        return None;
    }
    let rel = match selftest_online()? {
        Ok(r) => r,
        Err(e) => return Some(Err(e)),
    };
    let r = net::get(&rel.asset_url, None).and_then(|b| {
        if b.len() as u64 != rel.asset_size || &b[..2] != b"MZ" {
            return Err(format!("{} bytes", b.len()));
        }
        std::fs::write(dir.join(&rel.asset_name), &b).map_err(|e| e.to_string())?;
        Ok(b.len() as u64)
    });
    Some(r)
}

/// Self-test: the real release list can be read (None when offline).
pub fn selftest_online() -> Option<Result<Release, String>> {
    match net::get(API, None) {
        Ok(b) => Some(parse_release(&String::from_utf8_lossy(&b))),
        Err(e) => {
            println!("      (update check: {e})");
            None
        }
    }
}

pub fn repo() -> &'static str {
    REPO
}
