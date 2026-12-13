//! Duplicate finder: scans one or more folders and groups files that are
//! identical (same content), visually similar, or share name / size / date taken.
//! Duplicates can be sent to the Recycle Bin or moved to another folder.

use crate::app::*;
use crate::imaging;
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Criterion {
    /// Byte-for-byte identical files (size + SHA-256).
    Identical,
    /// Pictures that look the same (resized, re-saved, converted copies).
    Similar,
    /// Same file name.
    Name,
    /// Same size.
    Size,
    /// Same date and time taken (EXIF), e.g. the same shot in JPG and HEIC.
    DateTaken,
}

impl Criterion {
    pub const ALL: [Criterion; 5] = [Criterion::Identical, Criterion::Similar, Criterion::Name, Criterion::Size, Criterion::DateTaken];
    pub fn label(self) -> &'static str {
        match self {
            Criterion::Identical => "Identical content (exact copies)",
            Criterion::Similar => "Visually similar pictures",
            Criterion::Name => "Same file name",
            Criterion::Size => "Same file size",
            Criterion::DateTaken => "Same date/time taken (EXIF)",
        }
    }
}

#[derive(Clone)]
pub struct Options {
    pub folders: Vec<PathBuf>,
    pub recursive: bool,
    /// Every ticked criterion must match (they can be combined).
    pub criteria: Vec<Criterion>,
    pub images_only: bool,
    pub min_kb: u64,
    pub ignore_ext: bool,
    /// Similar pictures: maximum different bits of the 64-bit picture fingerprint.
    pub threshold: u32,
}

impl Options {
    pub fn has(&self, c: Criterion) -> bool {
        self.criteria.contains(&c)
    }
}

impl Default for Options {
    fn default() -> Self {
        Self { folders: Vec::new(), recursive: true, criteria: vec![Criterion::Identical], images_only: true, min_kb: 0, ignore_ext: true, threshold: 6 }
    }
}
#[derive(Clone, Debug)]
pub struct FileInfo {
    pub path: PathBuf,
    pub size: u64,
    pub modified: std::time::SystemTime,
}

pub struct Progress {
    pub stage: Mutex<String>,
    pub total: AtomicUsize,
    pub done: AtomicUsize,
    pub cancel: AtomicBool,
    pub finished: AtomicBool,
    pub result: Mutex<Option<Result<Vec<Vec<FileInfo>>, String>>>,
}

fn scan(dir: &Path, o: &Options, out: &mut Vec<FileInfo>, seen: &mut HashSet<PathBuf>, p: &Progress) {
    if p.cancel.load(Ordering::Relaxed) {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let path = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if o.recursive {
                scan(&path, o, out, seen, p);
            }
            continue;
        }
        if !ft.is_file() || (o.images_only && !imaging::is_image_path(&path)) {
            continue;
        }
        let Ok(m) = e.metadata() else { continue };
        if m.len() < o.min_kb * 1024 || !seen.insert(path.clone()) {
            continue;
        }
        out.push(FileInfo { path, size: m.len(), modified: m.modified().unwrap_or(std::time::UNIX_EPOCH) });
        if out.len() % 200 == 0 {
            *p.stage.lock().unwrap() = format!("Scanning… {} files", out.len());
        }
    }
}

/// Runs `f` on every item on several threads, with progress.
fn par_map<T: Send>(items: &[FileInfo], p: &Progress, f: impl Fn(&FileInfo) -> Option<T> + Sync) -> Vec<Option<T>> {
    let next = AtomicUsize::new(0);
    let out: Vec<Mutex<Option<T>>> = items.iter().map(|_| Mutex::new(None)).collect();
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                if p.cancel.load(Ordering::Relaxed) {
                    break;
                }
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= items.len() {
                    break;
                }
                *out[i].lock().unwrap() = f(&items[i]);
                p.done.fetch_add(1, Ordering::Relaxed);
            });
        }
    });
    out.into_iter().map(|m| m.into_inner().unwrap()).collect()
}

fn file_sha(path: &Path) -> Option<[u8; 32]> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(h.finalize().into())
}

/// 64-bit difference hash of the picture (robust to resizing and re-compression).
pub fn picture_hash(path: &Path) -> Option<u64> {
    let t = imaging::make_thumbnail(path, 128).ok()?;
    let gray = image::DynamicImage::ImageRgba8(t).to_luma8();
    let small = image::imageops::resize(&gray, 9, 8, image::imageops::FilterType::Triangle);
    let mut h = 0u64;
    for y in 0..8 {
        for x in 0..8 {
            if small.get_pixel(x, y).0[0] < small.get_pixel(x + 1, y).0[0] {
                h |= 1 << (y * 8 + x);
            }
        }
    }
    Some(h)
}

fn date_taken(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let raw = if imaging::is_heif_bytes(&bytes) {
        heifer::read_metadata(&bytes).ok()?.exif?
    } else {
        let ex = exif::Reader::new().read_from_container(&mut std::io::Cursor::new(&bytes)).ok()?;
        let f = ex.get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY)?;
        return Some(f.display_value().to_string());
    };
    let ex = exif::Reader::new().read_raw(imaging::normalize_exif(raw)).ok()?;
    let f = ex.get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY)?;
    Some(f.display_value().to_string())
}

fn name_key(p: &Path, ignore_ext: bool) -> String {
    let n = if ignore_ext { p.file_stem() } else { p.file_name() };
    n.map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn group_by<K: std::hash::Hash + Eq>(files: Vec<FileInfo>, keys: Vec<Option<K>>) -> Vec<Vec<FileInfo>> {
    let mut map: HashMap<K, Vec<FileInfo>> = HashMap::new();
    for (f, k) in files.into_iter().zip(keys) {
        if let Some(k) = k {
            map.entry(k).or_default().push(f);
        }
    }
    map.into_values().filter(|g| g.len() > 1).collect()
}

fn regroup<K: std::hash::Hash + Eq>(groups: Vec<Vec<FileInfo>>, _p: &Progress, _stage: &str, key: impl Fn(&FileInfo) -> Option<K>) -> Vec<Vec<FileInfo>> {
    let mut out = Vec::new();
    for g in groups {
        let keys = g.iter().map(&key).collect();
        out.extend(group_by(g, keys));
    }
    out
}

fn regroup_par<K: std::hash::Hash + Eq + Send>(groups: Vec<Vec<FileInfo>>, p: &Progress, stage: &str, key: impl Fn(&FileInfo) -> Option<K> + Sync) -> Vec<Vec<FileInfo>> {
    let flat: Vec<(usize, FileInfo)> = groups.into_iter().enumerate().flat_map(|(i, g)| g.into_iter().map(move |f| (i, f))).collect();
    let files: Vec<FileInfo> = flat.iter().map(|(_, f)| f.clone()).collect();
    p.total.store(files.len(), Ordering::SeqCst);
    p.done.store(0, Ordering::SeqCst);
    *p.stage.lock().unwrap() = format!("{stage} {} files…", files.len());
    let keys = par_map(&files, p, |f| key(f));
    let tagged: Vec<Option<(usize, K)>> = flat.iter().zip(keys).map(|((i, _), k)| k.map(|k| (*i, k))).collect();
    group_by(files, tagged)
}

fn similar_groups(files: Vec<FileInfo>, threshold: u32, p: &Progress) -> Vec<Vec<FileInfo>> {
    let hashes = par_map(&files, p, |f| picture_hash(&f.path));
    let items: Vec<(FileInfo, u64)> = files.into_iter().zip(hashes).filter_map(|(f, h)| h.map(|h| (f, h))).collect();
    let n = items.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(p: &mut Vec<usize>, mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    for i in 0..n {
        if p.cancel.load(Ordering::Relaxed) {
            break;
        }
        for j in i + 1..n {
            if (items[i].1 ^ items[j].1).count_ones() <= threshold {
                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                if a != b {
                    parent[a] = b;
                }
            }
        }
    }
    let keys: Vec<Option<usize>> = (0..n).map(|i| Some(root(&mut parent, i))).collect();
    group_by(items.into_iter().map(|(f, _)| f).collect(), keys)
}
pub fn find(o: &Options, p: &Progress) -> Result<Vec<Vec<FileInfo>>, String> {
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    *p.stage.lock().unwrap() = "Scanning folders…".into();
    for d in &o.folders {
        scan(d, o, &mut files, &mut seen, p);
    }
    if files.is_empty() {
        return Err("No files matching the filters were found in the chosen folders.".into());
    }
    if o.criteria.is_empty() {
        return Err("Tick at least one criterion.".into());
    }
    // Cheap criteria first, so expensive ones (content, pictures) run only on candidates.
    let mut groups: Vec<Vec<FileInfo>> = vec![files];
    if o.has(Criterion::Size) || o.has(Criterion::Identical) {
        groups = regroup(groups, p, "", |f| Some(f.size));
    }
    if o.has(Criterion::Name) {
        let ig = o.ignore_ext;
        groups = regroup(groups, p, "", move |f| Some(name_key(&f.path, ig)));
    }
    if o.has(Criterion::DateTaken) {
        groups = regroup_par(groups, p, "Reading the date taken of", |f| date_taken(&f.path));
    }
    if o.has(Criterion::Identical) {
        groups = regroup_par(groups, p, "Comparing the content of", |f| file_sha(&f.path));
    }
    if o.has(Criterion::Similar) {
        let n: usize = groups.iter().map(|g| g.len()).sum();
        p.total.store(n, Ordering::SeqCst);
        p.done.store(0, Ordering::SeqCst);
        *p.stage.lock().unwrap() = format!("Analysing {n} pictures…");
        let mut out = Vec::new();
        for g in groups {
            out.extend(similar_groups(g, o.threshold, p));
        }
        groups = out;
    }    if p.cancel.load(Ordering::Relaxed) {
        return Err("Search cancelled.".into());
    }
    for g in groups.iter_mut() {
        g.sort_by(|a, b| a.path.cmp(&b.path));
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.iter().skip(1).map(|f| f.size).sum::<u64>()));
    Ok(groups)
}

/// Sends files to the Windows Recycle Bin (they can be restored from there).
pub fn recycle(paths: &[PathBuf]) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::*;
        let mut from: Vec<u16> = Vec::new();
        for p in paths {
            from.extend(p.as_os_str().encode_wide());
            from.push(0);
        }
        from.push(0);
        let mut op = SHFILEOPSTRUCTW {
            hwnd: std::ptr::null_mut(),
            wFunc: FO_DELETE,
            pFrom: from.as_ptr(),
            pTo: std::ptr::null(),
            fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI) as u16,
            fAnyOperationsAborted: 0,
            hNameMappings: std::ptr::null_mut(),
            lpszProgressTitle: std::ptr::null(),
        };
        let r = unsafe { SHFileOperationW(&mut op) };
        if r != 0 { Err(format!("Windows could not move the files to the Recycle Bin (code {r}).")) } else { Ok(()) }
    }
    #[cfg(not(windows))]
    {
        let _ = paths;
        Err("The Recycle Bin is only available on Windows.".into())
    }
}

fn move_to(paths: &[PathBuf], dir: &Path) -> Result<usize, String> {
    let mut n = 0;
    for p in paths {
        let target = imaging::unique_path(&dir.join(p.file_name().unwrap_or_default()));
        if std::fs::rename(p, &target).is_err() {
            std::fs::copy(p, &target).map_err(|e| format!("{}: {e}", p.display()))?;
            std::fs::remove_file(p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
        n += 1;
    }
    Ok(n)
}

// ---------------------------------------------------------------------------
// Window
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum KeepRule {
    Newest,
    Oldest,
    Largest,
    ShortestPath,
}

pub use crate::dup_ui::{DupUi, window};

/// Moves the selected duplicates to `do_move` (a folder) or to the Recycle Bin.
pub fn remove_selected(app: &mut App, ctx: &egui::Context, do_move: Option<PathBuf>) {
    {
        let paths: Vec<PathBuf> = app.dups.selected.iter().cloned().collect();
        let r = match &do_move {
            Some(dir) => move_to(&paths, dir).map(|n| format!("Moved {n} file(s) to {}", dir.display())),
            None => recycle(&paths).map(|_| format!("{} file(s) moved to the Recycle Bin", paths.len())),
        };
        match r {
            Ok(msg) => {
                let gone: Vec<PathBuf> = paths.into_iter().filter(|p| !p.exists()).collect();
                for p in &gone {
                    app.thumbs.invalidate(p);
                }
                app.dups.remove_paths(&gone);
                app.loader.clear_cache();
                app.refresh_folder_listing();
                app.toast(ctx, msg);
            }
            Err(e) => app.error(e),
        }
    }
}
