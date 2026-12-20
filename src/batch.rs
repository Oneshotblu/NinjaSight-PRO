//! Batch processing engine: resizes / converts many pictures on worker threads,
//! with progress, cancellation and safe output writing.

use crate::imaging::{self, DecodeOptions, Metadata, OutFormat};
use crate::settings::{BatchSettings, ConflictPolicy, OutputMode};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq)]
pub enum ItemState {
    Queued,
    Working,
    Done { output: PathBuf, w: u32, h: u32, bytes: u64 },
    Skipped(String),
    Failed(String),
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct QueueItem {
    pub path: PathBuf,
    /// Folder the file was found under (to rebuild sub-folders in the output).
    pub root: Option<PathBuf>,
    pub size: u64,
}

pub struct Progress {
    pub total: usize,
    pub done: AtomicUsize,
    pub failed: AtomicUsize,
    pub skipped: AtomicUsize,
    pub cancel: AtomicBool,
    pub finished: AtomicBool,
    pub current: Mutex<String>,
    pub states: Mutex<Vec<ItemState>>,
    pub started: std::time::Instant,
    pub elapsed_ms: AtomicUsize,
}

impl Progress {
    pub fn completed(&self) -> usize {
        self.done.load(Ordering::Relaxed) + self.failed.load(Ordering::Relaxed) + self.skipped.load(Ordering::Relaxed)
    }
}

/// Lists pictures in a folder (optionally recursive), sorted by name.
pub fn scan_folder(dir: &Path, recursive: bool, out: &mut Vec<QueueItem>, root: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name().to_string_lossy().to_lowercase());
    for e in entries {
        let p = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if recursive {
                scan_folder(&p, true, out, root);
            }
        } else if imaging::is_image_path(&p) {
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            out.push(QueueItem { path: p, root: Some(root.to_path_buf()), size });
        }
    }
}

/// Expands naming-pattern tokens.
pub fn output_name(s: &BatchSettings, src: &Path, w: u32, h: u32, counter: usize, fmt: OutFormat) -> String {
    let stem = src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "image".into());
    let src_ext = imaging::ext_of(src);
    let ext = fmt.ext_for(&src_ext);
    let percent = if s.resize_enabled && s.resize.mode == imaging::SizeMode::Percent {
        format!("{}", s.resize.percent)
    } else {
        String::new()
    };
    let pattern = if s.pattern.trim().is_empty() { "{name}{suffix}" } else { s.pattern.as_str() };
    let name = pattern
        .replace("{name}", &stem)
        .replace("{suffix}", &s.suffix)
        .replace("{width}", &w.to_string())
        .replace("{height}", &h.to_string())
        .replace("{percent}", &percent)
        .replace("{counter}", &format!("{:03}", counter + 1))
        .replace("{date}", &chrono::Local::now().format("%Y-%m-%d").to_string())
        .replace("{format}", fmt.ext())
        .replace("{ext}", &src_ext);
    let clean: String = name.chars().map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
    format!("{clean}.{ext}")
}

pub fn output_path(s: &BatchSettings, item: &QueueItem, w: u32, h: u32, counter: usize, fmt: OutFormat) -> PathBuf {
    let src = &item.path;
    let parent = src.parent().unwrap_or(Path::new(".")).to_path_buf();
    let name = output_name(s, src, w, h, counter, fmt);
    match s.output {
        OutputMode::SameFolder => parent.join(name),
        OutputMode::SubFolder => parent.join(if s.subfolder.trim().is_empty() { "resized" } else { s.subfolder.trim() }).join(name),
        OutputMode::Folder => {
            let base = s.folder.clone().unwrap_or_else(|| parent.join("resized"));
            let rel = if s.keep_structure {
                item.root.as_ref().and_then(|r| parent.strip_prefix(r).ok()).map(Path::to_path_buf).unwrap_or_default()
            } else {
                PathBuf::new()
            };
            base.join(rel).join(name)
        }
        OutputMode::Replace => {
            // Same name; the extension follows the output format.
            let stem = src.file_stem().unwrap_or_default().to_string_lossy().to_string();
            parent.join(format!("{stem}.{}", fmt.ext_for(&imaging::ext_of(src))))
        }
    }
}

/// Processes one picture. Returns the output path and final size.
pub fn process_one(s: &BatchSettings, item: &QueueItem, counter: usize) -> Result<ItemState, String> {
    let (decoded, bytes) = imaging::load_path_with(&item.path, DecodeOptions { apply_orientation: s.auto_orient, frame: 0 })?;
    let replacing = s.output == OutputMode::Replace;
    let src_ext = imaging::ext_of(&item.path);
    let fmt = s.encode.format.resolve(&src_ext);
    let mut img = processed(s, decoded.image);
    crate::watermark::apply_both(&mut img, &s.watermark, &s.watermark2);
    let (w, h) = img.dimensions();
    let mut out = output_path(s, item, w, h, counter, fmt);
    let same_as_source = out == item.path;
    if s.output != OutputMode::Replace || !same_as_source {
        if out.exists() {
            match s.conflict {
                ConflictPolicy::Rename => out = imaging::unique_path(&out),
                ConflictPolicy::Overwrite => {}
                ConflictPolicy::Skip => return Ok(ItemState::Skipped(format!("{} already exists", out.display()))),
            }
        }
    }
    let mut enc = s.encode.clone();
    enc.format = fmt;
    if replacing {
        // Replacing the originals keeps everything they carried: EXIF, colour
        // profile and the other metadata (XMP, IPTC, comments).
        enc.keep_exif = true;
        enc.keep_icc = true;
    }
    // With auto-orientation the pixels are upright and the EXIF tag is reset to 1;
    // otherwise the tag is kept so other viewers still rotate the picture.
    let meta = Metadata { exif: decoded.exif.clone(), icc: decoded.icc.clone(), keep_orientation_tag: !s.auto_orient, source: Some(std::sync::Arc::new(bytes)) };
    let data = imaging::encode(&img, &enc, &meta)?;
    if replacing && same_as_source {
        // Same file: swapped in place, keeping its dates, attributes and permissions.
        imaging::replace_keeping_attributes(&out, &data)?;
    } else {
        imaging::write_atomic(&out, &data)?;
        if s.keep_dates || replacing {
            copy_file_dates(&item.path, &out);
        }
        if replacing {
            copy_file_attributes(&item.path, &out);
        }
    }
    Ok(ItemState::Done { output: out, w, h, bytes: data.len() as u64 })
}

/// Upscaling (local) and resizing of one picture, as the batch settings say.
fn processed(s: &BatchSettings, img: image::RgbaImage) -> image::RgbaImage {
    let img = if s.upscale && s.upscale_factor > 1.0 { imaging::upscale_enhanced(&img, s.upscale_factor, s.upscale_detail) } else { img };
    if s.resize_enabled { imaging::apply_resize(&img, &s.resize) } else { img }
}

/// Final size of a picture after upscaling and resizing (without doing them).
pub fn planned_size(s: &BatchSettings, w: u32, h: u32) -> (u32, u32) {
    let (mut w, mut h) = (w, h);
    if s.upscale && s.upscale_factor > 1.0 {
        w = ((w as f32 * s.upscale_factor).round() as u32).max(1);
        h = ((h as f32 * s.upscale_factor).round() as u32).max(1);
    }
    if s.resize_enabled {
        let p = s.resize.plan(w, h);
        (p.width, p.height)
    } else {
        (w, h)
    }
}

/// Approximate output size of one queued picture (decoded, but not processed in full).
pub fn estimate_one(s: &BatchSettings, item: &QueueItem) -> Result<u64, String> {
    let (decoded, _) = imaging::load_path_with(&item.path, DecodeOptions { apply_orientation: s.auto_orient, frame: 0 })?;
    let fmt = s.encode.format.resolve(&imaging::ext_of(&item.path));
    let (w, h) = planned_size(s, decoded.image.width(), decoded.image.height());
    let mut enc = s.encode.clone();
    enc.format = fmt;
    let mut n = imaging::estimate_size(&decoded.image, w, h, &enc);
    if enc.keep_exif {
        n += decoded.exif.as_ref().map(|e| e.len() as u64).unwrap_or(0);
    }
    if enc.keep_icc {
        n += decoded.icc.as_ref().map(|e| e.len() as u64).unwrap_or(0);
    }
    Ok(n)
}

/// Gives `dst` the creation, modification and access dates of `src`.
pub fn copy_file_dates(src: &Path, dst: &Path) {
    let Ok(m) = std::fs::metadata(src) else { return };
    imaging::copy_times(&m, dst);
}

/// Gives `dst` the file attributes of `src` (read-only, hidden, archive…).
pub fn copy_file_attributes(src: &Path, dst: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::*;
        let w = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain(std::iter::once(0)).collect() };
        unsafe {
            let a = GetFileAttributesW(w(src).as_ptr());
            if a != INVALID_FILE_ATTRIBUTES {
                SetFileAttributesW(w(dst).as_ptr(), a);
            }
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(m) = std::fs::metadata(src) {
            let _ = std::fs::set_permissions(dst, m.permissions());
        }
    }
}

pub fn start(items: Vec<QueueItem>, settings: BatchSettings, repaint: Option<eframe::egui::Context>) -> Arc<Progress> {
    let total = items.len();
    let progress = Arc::new(Progress {
        total,
        done: AtomicUsize::new(0),
        failed: AtomicUsize::new(0),
        skipped: AtomicUsize::new(0),
        cancel: AtomicBool::new(false),
        finished: AtomicBool::new(false),
        current: Mutex::new(String::new()),
        states: Mutex::new(vec![ItemState::Queued; total]),
        started: std::time::Instant::now(),
        elapsed_ms: AtomicUsize::new(0),
    });
    let p2 = progress.clone();
    std::thread::spawn(move || {
        let items = Arc::new(items);
        let next = Arc::new(AtomicUsize::new(0));
        let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        let threads = if settings.threads > 0 { settings.threads } else { (cpus / 2).clamp(1, 4) };
        let settings = Arc::new(settings);
        let mut handles = Vec::new();
        for _ in 0..threads.min(total.max(1)) {
            let items = items.clone();
            let next = next.clone();
            let p = p2.clone();
            let s = settings.clone();
            let repaint = repaint.clone();
            handles.push(std::thread::spawn(move || loop {
                if p.cancel.load(Ordering::Relaxed) {
                    break;
                }
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= items.len() {
                    break;
                }
                let item = &items[i];
                *p.current.lock().unwrap() = item.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                p.states.lock().unwrap()[i] = ItemState::Working;
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| process_one(&s, item, i)));
                let state = match r {
                    Ok(Ok(st)) => st,
                    Ok(Err(e)) => ItemState::Failed(e),
                    Err(_) => ItemState::Failed("Unexpected internal error while processing this file.".into()),
                };
                match &state {
                    ItemState::Done { .. } => p.done.fetch_add(1, Ordering::SeqCst),
                    ItemState::Skipped(_) => p.skipped.fetch_add(1, Ordering::SeqCst),
                    _ => p.failed.fetch_add(1, Ordering::SeqCst),
                };
                p.states.lock().unwrap()[i] = state;
                p.elapsed_ms.store(p.started.elapsed().as_millis() as usize, Ordering::Relaxed);
                if let Some(c) = &repaint {
                    c.request_repaint();
                }
            }));
        }
        for h in handles {
            let _ = h.join();
        }
        if p2.cancel.load(Ordering::Relaxed) {
            let mut st = p2.states.lock().unwrap();
            for s in st.iter_mut() {
                if matches!(s, ItemState::Queued | ItemState::Working) {
                    *s = ItemState::Cancelled;
                }
            }
        }
        p2.elapsed_ms.store(p2.started.elapsed().as_millis() as usize, Ordering::Relaxed);
        p2.current.lock().unwrap().clear();
        p2.finished.store(true, Ordering::SeqCst);
        if let Some(c) = &repaint {
            c.request_repaint();
        }
    });
    progress
}
