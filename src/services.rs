//! Background services: picture loading with prefetch, thumbnails with a disk
//! cache, folder listing and GPU texture tiles.

use crate::doc::Document;
use crate::imaging;
use crate::settings::SortMode;
use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use image::RgbaImage;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub const TILE: u32 = 4096;
const LOADER_THREADS: usize = 2;

pub fn tex_options() -> TextureOptions {
    TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..TextureOptions::LINEAR }
}

/// A picture uploaded to the GPU as tiles (pictures may exceed the maximum texture size).
pub struct ImageTex {
    pub tiles: Vec<(egui::Rect, TextureHandle)>,
    pub size: [u32; 2],
    pub version: u64,
}

pub fn upload(ctx: &egui::Context, img: &RgbaImage, name: &str, version: u64) -> ImageTex {
    let (w, h) = img.dimensions();
    let mut tiles = Vec::new();
    let raw = img.as_raw();
    let mut ty = 0;
    while ty < h {
        let th = TILE.min(h - ty);
        let mut tx = 0;
        while tx < w {
            let tw = TILE.min(w - tx);
            let mut buf = Vec::with_capacity((tw * th * 4) as usize);
            for y in ty..ty + th {
                let s = ((y * w + tx) * 4) as usize;
                buf.extend_from_slice(&raw[s..s + (tw * 4) as usize]);
            }
            let ci = ColorImage::from_rgba_unmultiplied([tw as usize, th as usize], &buf);
            let tex = ctx.load_texture(format!("{name}-{tx}-{ty}"), ci, tex_options());
            tiles.push((egui::Rect::from_min_size(egui::pos2(tx as f32, ty as f32), egui::vec2(tw as f32, th as f32)), tex));
            tx += tw;
        }
        ty += th;
    }
    ImageTex { tiles, size: [w, h], version }
}

pub struct Loaded {
    pub doc: Box<Document>,
    pub tex: ImageTex,
}

pub enum LoadOutcome {
    Ok { id: u64, path: PathBuf, loaded: Box<Loaded>, prefetch: bool },
    Err { id: u64, path: PathBuf, error: String, prefetch: bool },
}

struct Request {
    id: u64,
    path: PathBuf,
    frame: usize,
    prefetch: bool,
    as_project_of: Option<PathBuf>,
    queued: std::time::Instant,
}

pub struct Loader {
    tx: Sender<Request>,
    tx_pref: Sender<Request>,
    latest: Arc<AtomicU64>,
    pub rx: Receiver<LoadOutcome>,
    next_id: u64,
    pub current: Option<u64>,
    pub cache: HashMap<PathBuf, Box<Loaded>>,
    pending_prefetch: Vec<PathBuf>,
    /// Pictures worth decoding right now; the loader thread skips other prefetches.
    wanted: Arc<Mutex<Vec<PathBuf>>>,
    /// Browsing direction (sign of the last navigation), forward by default.
    pub forward: bool,
    /// The wide window (3 before and after) is in use because browsing stopped.
    pub wide: bool,
    /// Egui time when the current picture opened (None until the next frame stamps it).
    pub last_nav: Option<f64>,
}

/// Pictures to prepare around index `i` of `n`: nearest first, browsing direction first.
/// While browsing: 2 ahead in the browsing direction and 1 behind (the picture just left is
/// normally kept as it is, see `Loader::stash`); once idle: 3 on each side. Wraps around, no duplicates, never `i`.
pub fn wanted_window(i: usize, n: usize, forward: bool, idle: bool) -> Vec<usize> {
    let mut v = Vec::new();
    if n < 2 || i >= n {
        return v;
    }
    for k in 1..=if idle { 3 } else { 2 } {
        let (a, b) = ((i + k) % n, (i + n - k % n) % n);
        for (j, ahead) in if forward { [(a, true), (b, false)] } else { [(b, true), (a, false)] } {
            if (idle || ahead || k == 1) && j != i && !v.contains(&j) {
                v.push(j);
            }
        }
    }
    v
}

/// How many of the pictures (sizes in bytes, nearest first) fit in `budget`: the farthest are
/// dropped first and the nearest one always stays.
pub fn budget_keep_count(sizes: &[u64], budget: u64) -> usize {
    let mut n = sizes.len();
    while n > 1 && sizes[..n].iter().sum::<u64>() > budget {
        n -= 1;
    }
    n
}

/// Memory for prefetched pictures. shortcut: fixed 1 GB, because GlobalMemoryStatusEx needs the
/// windows-sys feature Win32_System_SystemInformation (not enabled); upgrade: min(1.5 GB, 25 % of free RAM).
pub fn memory_budget() -> u64 {
    1 << 30
}

/// Decoded pixels + their GPU copy + the file bytes kept for saving.
fn loaded_bytes(l: &Loaded) -> u64 {
    let px = l.doc.display.width() as u64 * l.doc.display.height() as u64 * 4;
    px * 2 + l.doc.original_bytes.len() as u64
}

pub fn load_document(path: &Path, frame: usize, as_project_of: Option<&Path>) -> Result<Document, String> {
    if imaging::is_project_path(path) || as_project_of.is_some() {
        let p = crate::project::load(path)?;
        let mut d = Document::from_project(as_project_of.unwrap_or(path), p)?;
        if as_project_of.is_some() {
            d.warnings.push(format!("Recovered from {}", path.display()));
            d.dirty = true;
        }
        Ok(d)
    } else {
        let (d, bytes) = imaging::load_path_with(path, imaging::DecodeOptions { apply_orientation: true, frame })?;
        let mut doc = Document::from_decoded(Some(path.to_path_buf()), d, bytes);
        doc.frame = frame;
        Ok(doc)
    }
}

impl Loader {
    pub fn new(ctx: egui::Context) -> Loader {
        let (tx, rx_main) = unbounded::<Request>();
        let (tx_pref, rx_pref) = unbounded::<Request>();
        let (tx_out, rx) = unbounded::<LoadOutcome>();
        let wanted = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
        let latest = Arc::new(AtomicU64::new(0));
        // Two workers: the picture asked for never waits behind a single running prefetch, and the neighbours are prepared side by side.
        for n in 0..LOADER_THREADS {
            let (rx_main, rx_pref, tx_out, wanted, latest, ctx) = (rx_main.clone(), rx_pref.clone(), tx_out.clone(), wanted.clone(), latest.clone(), ctx.clone());
            std::thread::Builder::new()
                .name(format!("loader-{n}"))
                .spawn(move || loop {
                    // The picture asked for goes first; prefetches follow.
                    let r = match rx_main.try_recv() {
                        Ok(r) => r,
                        Err(_) => crossbeam_channel::select_biased! {
                            recv(rx_main) -> r => match r { Ok(r) => r, Err(_) => return },
                            recv(rx_pref) -> r => match r { Ok(r) => r, Err(_) => return },
                        },
                    };
                    // Only the latest request for a picture counts (an older one was overtaken by the person's next move).
                    if !r.prefetch && latest.load(Ordering::SeqCst) != r.id {
                        continue;
                    }
                    // Stale prefetch (the person moved on): skip it before decoding; the empty error is ignored.
                    if r.prefetch && !wanted.lock().map(|w| w.contains(&r.path)).unwrap_or(true) {
                        if tx_out.send(LoadOutcome::Err { id: r.id, path: r.path, error: String::new(), prefetch: true }).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                        continue;
                    }
                    let started = std::time::Instant::now();
                    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| load_document(&r.path, r.frame, r.as_project_of.as_deref())));
                    let decoded = started.elapsed();
                    let out = match res {
                        Ok(Ok(doc)) => {
                            let t_up = std::time::Instant::now();
                            let tex = upload(&ctx, &doc.display, &r.path.display().to_string(), doc.image_version);
                            if crate::bench::enabled() {
                                crate::bench::log_job(&r.path, r.prefetch, r.queued, started, decoded, t_up.elapsed());
                            }
                            LoadOutcome::Ok { id: r.id, path: r.path.clone(), loaded: Box::new(Loaded { doc: Box::new(doc), tex }), prefetch: r.prefetch }
                        }
                        Ok(Err(e)) => LoadOutcome::Err { id: r.id, path: r.path.clone(), error: e, prefetch: r.prefetch },
                        Err(_) => LoadOutcome::Err {
                            id: r.id,
                            path: r.path.clone(),
                            error: "The picture could not be decoded (internal decoder error). The file may be damaged.".into(),
                            prefetch: r.prefetch,
                        },
                    };
                    if tx_out.send(out).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                })
                .ok();
        }
        Loader { tx, tx_pref, latest, rx, next_id: 1, current: None, cache: HashMap::new(), pending_prefetch: Vec::new(), wanted, forward: true, wide: false, last_nav: None }
    }

    pub fn request(&mut self, path: &Path, frame: usize) -> u64 {
        self.request_ext(path, frame, None)
    }

    pub fn request_ext(&mut self, path: &Path, frame: usize, as_project_of: Option<PathBuf>) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.current = Some(id);
        self.latest.store(id, Ordering::SeqCst);
        let _ = self.tx.send(Request { id, path: path.to_path_buf(), frame, prefetch: false, as_project_of, queued: std::time::Instant::now() });
        id
    }

    pub fn take_cached(&mut self, path: &Path) -> Option<Box<Loaded>> {
        self.cache.remove(path)
    }

    /// The picture is being prepared in the background (queued or decoding).
    pub fn is_pending(&self, path: &Path) -> bool {
        self.pending_prefetch.iter().any(|p| p == path)
    }

    /// The picture just left, still decoded and uploaded: kept so going back costs nothing
    /// (only when nothing was changed in it; the memory budget is applied by the next `trim`).
    pub fn stash(&mut self, doc: Box<Document>, tex: ImageTex) {
        let untouched = doc.image_version == 1 && tex.version == 1 && !doc.dirty && doc.undo.is_empty() && doc.annotations.is_empty() && doc.groups.is_empty()
            && doc.rotation == 0 && !doc.asset_dirty && doc.project_path.is_none() && doc.frame == 0 && doc.warnings.is_empty();
        if let (true, Some(p)) = (untouched, doc.path.clone()) {
            self.cache.insert(p, Box::new(Loaded { doc, tex }));
        }
    }

    pub fn set_wanted(&self, paths: &[PathBuf]) {
        if let Ok(mut w) = self.wanted.lock() {
            *w = paths.to_vec();
        }
    }

    pub fn prefetch(&mut self, paths: &[PathBuf]) {
        let used: u64 = self.cache.values().map(|l| loaded_bytes(l)).sum();
        for (n, p) in paths.iter().enumerate() {
            if self.cache.contains_key(p) || self.pending_prefetch.contains(p) || imaging::is_project_path(p) {
                continue;
            }
            // Already at the memory limit: only the nearest picture is still worth decoding.
            if n > 0 && used >= memory_budget() {
                break;
            }
            // Skip very large files to keep memory low.
            if std::fs::metadata(p).map(|m| m.len() > 60 * 1024 * 1024).unwrap_or(true) {
                continue;
            }
            self.pending_prefetch.push(p.clone());
            let id = self.next_id;
            self.next_id += 1;
            let _ = self.tx_pref.send(Request { id, path: p.clone(), frame: 0, prefetch: true, as_project_of: None, queued: std::time::Instant::now() });
        }
    }

    pub fn store_prefetched(&mut self, path: PathBuf, l: Box<Loaded>, keep: &[PathBuf]) {
        self.pending_prefetch.retain(|p| p != &path);
        if !keep.contains(&path) {
            return;
        }
        self.cache.insert(path, l);
        self.trim(keep);
    }

    /// Drops pictures outside `keep` (nearest first), then the farthest ones while over the memory budget.
    pub fn trim(&mut self, keep: &[PathBuf]) {
        self.cache.retain(|p, _| keep.contains(p));
        let sizes: Vec<u64> = keep.iter().map(|p| self.cache.get(p).map(|l| loaded_bytes(l)).unwrap_or(0)).collect();
        for p in &keep[budget_keep_count(&sizes, memory_budget())..] {
            self.cache.remove(p);
        }
    }

    pub fn prefetch_failed(&mut self, path: &Path) {
        self.pending_prefetch.retain(|p| p != path);
    }

    pub fn clear_cache(&mut self) {
        self.cache.clear();
    }
}

// ---------------------------------------------------------------------------
// Thumbnails
// ---------------------------------------------------------------------------

pub enum ThumbState {
    Pending,
    Ready(TextureHandle, [u32; 2]),
    Failed,
}

pub struct Thumbs {
    pub map: HashMap<PathBuf, ThumbState>,
    queue: Arc<Mutex<Vec<PathBuf>>>,
    rx: Receiver<(PathBuf, Option<ColorImage>)>,
    signal: Sender<()>,
    /// File size and modification time when each thumbnail was made.
    stamps: HashMap<PathBuf, (u64, Option<std::time::SystemTime>)>,
}

pub const THUMB_SIZE: u32 = 384;

pub fn thumb_cache_dir() -> PathBuf {
    crate::settings::cache_dir().join("thumbs")
}

/// Total size in bytes of the files directly inside `dir`.
pub fn dir_size(dir: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    rd.flatten().filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum()
}

/// Deletes the oldest files in `dir` until the folder holds at most `limit_bytes`
/// (stops at 90% of the limit). Errors on single files are ignored.
pub fn prune_thumbs(dir: &Path, limit_bytes: u64) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            if !m.is_file() {
                return None;
            }
            Some((m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= limit_bytes {
        return;
    }
    let target = limit_bytes.saturating_mul(9) / 10;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, len, path) in files {
        if total <= target {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

static THUMB_LIMIT_MB: AtomicU64 = AtomicU64::new(500);
static NEW_THUMBS: AtomicUsize = AtomicUsize::new(0);

/// Updates the limit used by background pruning; true when it was lowered.
pub fn set_thumb_limit_mb(mb: u32) -> bool {
    let old = THUMB_LIMIT_MB.swap(mb as u64, Ordering::Relaxed);
    (mb as u64) < old
}

/// Prunes the thumbnail cache on a background thread.
pub fn prune_thumbs_bg() {
    let dir = thumb_cache_dir();
    let limit = THUMB_LIMIT_MB.load(Ordering::Relaxed).saturating_mul(1024 * 1024);
    std::thread::spawn(move || prune_thumbs(&dir, limit));
}

/// Size and modification time of a file (to notice when it changes).
pub fn file_stamp(p: &Path) -> (u64, Option<std::time::SystemTime>) {
    std::fs::metadata(p).map(|m| (m.len(), m.modified().ok())).unwrap_or((0, None))
}

fn disk_cache_path(path: &Path) -> Option<PathBuf> {
    use sha2::{Digest, Sha256};
    let m = std::fs::metadata(path).ok()?;
    let mt = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    let key = format!("{}|{}|{}|{}", path.display(), m.len(), mt, THUMB_SIZE);
    let h = Sha256::digest(key.as_bytes());
    let hex: String = h.iter().take(12).map(|b| format!("{b:02x}")).collect();
    Some(crate::settings::cache_dir().join("thumbs").join(format!("{hex}.jpg")))
}

fn thumb_for(path: &Path) -> Option<ColorImage> {
    let cache = disk_cache_path(path);
    if let Some(c) = &cache {
        if let Ok(img) = image::open(c) {
            let img = img.into_rgba8();
            return Some(ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()));
        }
    }
    let img = imaging::make_thumbnail(path, THUMB_SIZE).ok()?;
    if let Some(c) = cache {
        let _ = std::fs::create_dir_all(c.parent().unwrap());
        let s = imaging::EncodeSettings { format: imaging::OutFormat::Jpeg, jpeg_quality: 85, keep_exif: false, keep_icc: false, ..Default::default() };
        if !img.as_raw().chunks_exact(4).any(|p| p[3] < 255) {
            if let Ok(b) = imaging::encode(&img, &s, &Default::default()) {
                if std::fs::write(&c, b).is_ok() && NEW_THUMBS.fetch_add(1, Ordering::Relaxed) % 50 == 49 {
                    prune_thumbs_bg();
                }
            }
        }
    }
    Some(ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()))
}

impl Thumbs {
    pub fn new(ctx: egui::Context) -> Thumbs {
        let queue: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = unbounded();
        let (signal, sig_rx) = unbounded::<()>();
        let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 4);
        for i in 0..workers {
            let q = queue.clone();
            let tx = tx.clone();
            let sig_rx = sig_rx.clone();
            let ctx = ctx.clone();
            std::thread::Builder::new()
                .name(format!("thumbs-{i}"))
                .spawn(move || loop {
                    let next = q.lock().unwrap().pop();
                    match next {
                        Some(p) => {
                            let r = std::panic::catch_unwind(|| thumb_for(&p)).ok().flatten();
                            if tx.send((p, r)).is_err() {
                                return;
                            }
                            ctx.request_repaint();
                        }
                        None => {
                            if sig_rx.recv().is_err() {
                                return;
                            }
                        }
                    }
                })
                .ok();
        }
        Thumbs { map: HashMap::new(), queue, rx, signal, stamps: HashMap::new() }
    }

    /// Collects finished thumbnails (call once per frame).
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((p, img)) = self.rx.try_recv() {
            let st = match img {
                Some(ci) => {
                    let size = [ci.size[0] as u32, ci.size[1] as u32];
                    let tex = ctx.load_texture(format!("thumb:{}", p.display()), ci, TextureOptions::LINEAR);
                    ThumbState::Ready(tex, size)
                }
                None => ThumbState::Failed,
            };
            self.map.insert(p, st);
        }
    }

    pub fn get(&mut self, path: &Path) -> Option<(&TextureHandle, [u32; 2])> {
        if !self.map.contains_key(path) {
            self.map.insert(path.to_path_buf(), ThumbState::Pending);
            self.stamps.insert(path.to_path_buf(), file_stamp(path));
            self.queue.lock().unwrap().push(path.to_path_buf());
            let _ = self.signal.send(());
        }
        match self.map.get(path) {
            Some(ThumbState::Ready(t, s)) => Some((t, *s)),
            _ => None,
        }
    }

    pub fn failed(&self, path: &Path) -> bool {
        matches!(self.map.get(path), Some(ThumbState::Failed))
    }

    pub fn invalidate(&mut self, path: &Path) {
        self.map.remove(path);
        self.stamps.remove(path);
    }

    /// Reloads the thumbnails of files changed on disk since they were made
    /// (resized, edited, overwritten…). Returns how many were refreshed.
    pub fn refresh_changed(&mut self) -> usize {
        let changed: Vec<PathBuf> = self
            .stamps
            .iter()
            .filter(|(p, s)| matches!(self.map.get(*p), Some(ThumbState::Ready(..)) | Some(ThumbState::Failed)) && file_stamp(p) != **s)
            .map(|(p, _)| p.clone())
            .collect();
        for p in &changed {
            self.invalidate(p);
        }
        changed.len()
    }

    /// Keep memory bounded: drop thumbnails not in `keep`.
    pub fn retain(&mut self, keep: &[PathBuf]) {
        if self.map.len() > 250 {
            let set: std::collections::HashSet<&PathBuf> = keep.iter().collect();
            self.map.retain(|k, _| set.contains(k));
        }
    }
}

// ---------------------------------------------------------------------------
// Folder listing
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub modified: std::time::SystemTime,
}

fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = ai.peek().copied().filter(|c| c.is_ascii_digit()) {
                    na.push(c);
                    ai.next();
                }
                let mut nb = String::new();
                while let Some(c) = bi.peek().copied().filter(|c| c.is_ascii_digit()) {
                    nb.push(c);
                    bi.next();
                }
                let na2 = na.trim_start_matches('0');
                let nb2 = nb.trim_start_matches('0');
                let o = na2.len().cmp(&nb2.len()).then(na2.cmp(nb2));
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(&y);
                }
                ai.next();
                bi.next();
            }
        }
    }
}

pub fn list_folder(dir: &Path, sort: SortMode, desc: bool, include_projects: bool) -> Vec<Entry> {
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            let ok = imaging::is_image_path(&p) || (include_projects && imaging::is_project_path(&p));
            if !ok {
                continue;
            }
            let Ok(m) = e.metadata() else { continue };
            if !m.is_file() {
                continue;
            }
            v.push(Entry {
                name: e.file_name().to_string_lossy().to_string(),
                path: p,
                size: m.len(),
                modified: m.modified().unwrap_or(std::time::UNIX_EPOCH),
            });
        }
    }
    sort_entries(&mut v, sort, desc);
    v
}

pub fn sort_entries(v: &mut [Entry], sort: SortMode, desc: bool) {
    v.sort_by(|a, b| {
        let o = match sort {
            SortMode::Name => natural_cmp(&a.name, &b.name),
            SortMode::Modified => a.modified.cmp(&b.modified).then_with(|| natural_cmp(&a.name, &b.name)),
            SortMode::Size => a.size.cmp(&b.size).then_with(|| natural_cmp(&a.name, &b.name)),
            SortMode::Type => imaging::ext_of(&a.path).cmp(&imaging::ext_of(&b.path)).then_with(|| natural_cmp(&a.name, &b.name)),
        };
        if desc { o.reverse() } else { o }
    });
}
