//! The open document: the picture, its rotation, annotations, undo history and
//! the project information needed to save a .pvp file.

use crate::annot::{Annotation, Group};
use crate::imaging::{self, Decoded, DecodeOptions};
use crate::project::{self, AnnotationsFile, Manifest, ProjectData, ProjectMeta, ResizeRecord};
use image::RgbaImage;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone)]
pub struct Snapshot {
    pub annotations: Vec<Annotation>,
    pub groups: Vec<Group>,
    pub rotation: u8,
    pub base: Arc<RgbaImage>,
    pub original_bytes: Arc<Vec<u8>>,
    pub original_name: String,
    pub resized: Vec<ResizeRecord>,
    pub asset_dirty: bool,
}

pub struct Document {
    /// The picture file that was opened (None for projects without source).
    pub path: Option<PathBuf>,
    /// The .pvp file, when the document is (or has been saved as) a project.
    pub project_path: Option<PathBuf>,
    pub original_name: String,
    pub original_bytes: Arc<Vec<u8>>,
    pub format: String,
    pub file_size: u64,
    pub base: Arc<RgbaImage>,
    pub rotation: u8,
    pub display: Arc<RgbaImage>,
    pub annotations: Vec<Annotation>,
    pub groups: Vec<Group>,
    pub next_id: u64,
    pub meta: ProjectMeta,
    pub manifest: Manifest,
    pub exif: Option<Vec<u8>>,
    pub icc: Option<Vec<u8>>,
    pub orientation_applied: u8,
    pub frame_count: usize,
    pub frame: usize,
    pub has_alpha: bool,
    pub dirty: bool,
    /// The picture pixels were edited and differ from original_bytes.
    pub asset_dirty: bool,
    pub undo: Vec<Snapshot>,
    pub redo: Vec<Snapshot>,
    /// Bumped whenever the displayed pixels change.
    pub image_version: u64,
    pub warnings: Vec<String>,
    pub exif_info: Vec<(String, String)>,
}

impl Document {
    pub fn from_decoded(path: Option<PathBuf>, d: Decoded, bytes: Vec<u8>) -> Document {
        let name = path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "image.png".into());
        let exif_info = d.exif.as_deref().map(imaging::exif_summary).unwrap_or_default();
        let base = Arc::new(d.image);
        let now = project::now_iso();
        let meta = ProjectMeta {
            title: path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
            created: now.clone(),
            modified: now.clone(),
            source_path: path.as_ref().map(|p| p.display().to_string()),
            source_name: name.clone(),
            source_format: d.format.clone(),
            source_size: bytes.len() as u64,
            original_width: base.width(),
            original_height: base.height(),
            exif_orientation_applied: d.orientation,
            exif_summary: exif_info.clone(),
            ..Default::default()
        };
        let manifest = Manifest { created: now.clone(), modified: now, ..Default::default() };
        Document {
            path,
            project_path: None,
            original_name: name,
            file_size: bytes.len() as u64,
            original_bytes: Arc::new(bytes),
            format: d.format,
            display: base.clone(),
            base,
            rotation: 0,
            annotations: Vec::new(),
            groups: Vec::new(),
            next_id: 1,
            meta,
            manifest,
            exif: d.exif,
            icc: d.icc,
            orientation_applied: d.orientation,
            frame_count: d.frame_count,
            frame: 0,
            has_alpha: d.has_alpha,
            dirty: false,
            asset_dirty: false,
            undo: Vec::new(),
            redo: Vec::new(),
            image_version: 1,
            warnings: Vec::new(),
            exif_info,
        }
    }

    pub fn from_project(path: &Path, p: ProjectData) -> Result<Document, String> {
        let ext = Path::new(&p.original_name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let d = imaging::decode_bytes(&p.original_bytes, &ext, DecodeOptions::default())
            .map_err(|e| format!("The picture inside the project cannot be decoded: {e}"))?;
        let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let mut doc = Document::from_decoded(None, d, p.original_bytes);
        doc.original_name = p.original_name;
        doc.project_path = Some(path.to_path_buf());
        doc.path = None;
        doc.file_size = file_size;
        doc.meta = p.meta;
        doc.manifest = p.manifest;
        if !doc.meta.exif_summary.is_empty() && doc.exif_info.is_empty() {
            doc.exif_info = doc.meta.exif_summary.clone();
        }
        doc.warnings = p.warnings;
        let a = p.annotations;
        doc.rotation = a.rotation % 4;
        if doc.rotation != 0 {
            doc.display = Arc::new(imaging::rotate_quarters(&doc.base, doc.rotation));
        }
        // Coordinates refer to image_width x image_height; adapt if the asset differs.
        if a.image_width > 0 && a.image_height > 0 && (a.image_width != doc.display.width() || a.image_height != doc.display.height()) {
            doc.warnings.push("The stored picture size differs from the annotation data; annotations were scaled to fit.".into());
        }
        let sx = if a.image_width > 0 { doc.display.width() as f32 / a.image_width as f32 } else { 1.0 };
        let sy = if a.image_height > 0 { doc.display.height() as f32 / a.image_height as f32 } else { 1.0 };
        doc.annotations = a.annotations;
        if (sx - 1.0).abs() > 1e-4 || (sy - 1.0).abs() > 1e-4 {
            for an in doc.annotations.iter_mut() {
                an.scale(sx, sy);
            }
        }
        doc.groups = a.groups;
        doc.next_id = a.next_id.max(doc.annotations.iter().map(|x| x.id).max().unwrap_or(0) + 1);
        Ok(doc)
    }

    pub fn title(&self) -> String {
        if let Some(p) = &self.project_path {
            return p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        }
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| self.original_name.clone())
    }

    /// The file this document came from (project or picture).
    pub fn file_path(&self) -> Option<&PathBuf> {
        self.project_path.as_ref().or(self.path.as_ref())
    }

    pub fn is_project(&self) -> bool {
        self.project_path.is_some()
    }

    pub fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            annotations: self.annotations.clone(),
            groups: self.groups.clone(),
            rotation: self.rotation,
            base: self.base.clone(),
            original_bytes: self.original_bytes.clone(),
            original_name: self.original_name.clone(),
            resized: self.meta.asset_resized.clone(),
            asset_dirty: self.asset_dirty,
        }
    }

    /// Call before every modification.
    pub fn checkpoint(&mut self) {
        let s = self.snapshot();
        self.undo.push(s);
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
    }

    /// Drops the last checkpoint when nothing was changed after all.
    pub fn discard_checkpoint_if_unchanged(&mut self) {
        if let Some(last) = self.undo.last() {
            if last.annotations == self.annotations && last.rotation == self.rotation && Arc::ptr_eq(&last.base, &self.base) && last.groups == self.groups {
                self.undo.pop();
            }
        }
    }

    fn restore(&mut self, s: Snapshot) {
        let image_changed = !Arc::ptr_eq(&s.base, &self.base) || s.rotation != self.rotation;
        self.annotations = s.annotations;
        self.groups = s.groups;
        self.rotation = s.rotation;
        self.base = s.base;
        self.original_bytes = s.original_bytes;
        self.original_name = s.original_name;
        self.meta.asset_resized = s.resized;
        self.asset_dirty = s.asset_dirty;
        if image_changed {
            self.display = Arc::new(imaging::rotate_quarters(&self.base, self.rotation));
            self.image_version += 1;
        }
        self.dirty = true;
    }

    pub fn undo(&mut self) -> bool {
        if let Some(s) = self.undo.pop() {
            let cur = self.snapshot();
            self.redo.push(cur);
            self.restore(s);
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        if let Some(s) = self.redo.pop() {
            let cur = self.snapshot();
            self.undo.push(cur);
            self.restore(s);
            true
        } else {
            false
        }
    }

    /// Rotates the picture (and annotations) by a quarter turn.
    pub fn rotate(&mut self, cw: bool) {
        // Always undoable (also for plain pictures).
        let was_dirty = self.dirty;
        self.checkpoint();
        if self.annotations.is_empty() && !self.is_project() {
            self.dirty = was_dirty;
        }
        let (w, h) = (self.display.width() as f32, self.display.height() as f32);
        for a in self.annotations.iter_mut() {
            a.rotate_quarter(cw, w, h);
        }
        self.rotation = (self.rotation + if cw { 1 } else { 3 }) % 4;
        self.display = Arc::new(if cw { image::imageops::rotate90(&*self.display) } else { image::imageops::rotate270(&*self.display) });
        self.image_version += 1;
    }

    /// Operation 1 - Resize Project: replaces the embedded picture by a resized
    /// copy and scales every annotation so it keeps its relative position.
    pub fn resize_project(&mut self, new_w: u32, new_h: u32, filter: imaging::Filter, sharpen: f32) -> Result<(), String> {
        let (dw, dh) = (self.display.width(), self.display.height());
        if new_w == 0 || new_h == 0 {
            return Err("Invalid size.".into());
        }
        self.checkpoint();
        // Resize the unrotated base so rotation stays an independent edit.
        let (bw, bh) = if self.rotation % 2 == 1 { (new_h, new_w) } else { (new_w, new_h) };
        let mut resized = imaging::resize_rgba(&self.base, bw, bh, None, filter);
        imaging::sharpen(&mut resized, sharpen);
        let src_ext = Path::new(&self.original_name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let (fmt, ext) = match src_ext.as_str() {
            "jpg" | "jpeg" | "jpe" | "jfif" | "heic" | "heif" | "hif" => (imaging::OutFormat::Jpeg, "jpg"),
            _ => (imaging::OutFormat::Png, "png"),
        };
        let enc = imaging::EncodeSettings { format: fmt, jpeg_quality: 95, keep_exif: true, keep_icc: true, ..Default::default() };
        let meta = imaging::Metadata { exif: self.exif.clone(), icc: self.icc.clone(), keep_orientation_tag: false, source: None };
        let bytes = imaging::encode(&resized, &enc, &meta)?;
        let stem = Path::new(&self.original_name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "image".into());
        self.original_name = format!("{stem}.{ext}");
        self.original_bytes = Arc::new(bytes);
        self.base = Arc::new(resized);
        self.display = Arc::new(imaging::rotate_quarters(&self.base, self.rotation));
        let sx = self.display.width() as f32 / dw as f32;
        let sy = self.display.height() as f32 / dh as f32;
        for a in self.annotations.iter_mut() {
            a.scale(sx, sy);
        }
        self.meta.asset_resized.push(ResizeRecord { from: [dw, dh], to: [self.display.width(), self.display.height()], at: project::now_iso() });
        self.image_version += 1;
        self.dirty = true;
        Ok(())
    }

    /// Replaces the picture with an edited version (crop, curves, perspective, ...).
    /// `map` moves annotation coordinates to the new picture. Undo is available.
    pub fn apply_pixel_edit(&mut self, img: RgbaImage, map: Option<&dyn Fn(crate::annot::P) -> crate::annot::P>, label: &str) {
        self.checkpoint();
        if let Some(f) = map {
            for a in self.annotations.iter_mut() {
                a.map_points(f);
            }
        }
        self.base = Arc::new(img);
        self.display = self.base.clone();
        self.rotation = 0;
        self.asset_dirty = true;
        self.meta.edits.push(format!("{label} ({})", project::now_iso()));
        self.image_version += 1;
        self.dirty = true;
    }

    /// Replaces the pictured pixels as part of the last edit (no new undo step):
    /// used while the Colour slider fine-tunes a Colorize.
    pub fn replace_pixels_same_step(&mut self, img: RgbaImage) {
        self.base = Arc::new(img);
        self.display = self.base.clone();
        self.rotation = 0;
        self.asset_dirty = true;
        self.image_version += 1;
        self.dirty = true;
    }

    pub fn annotations_file(&self) -> AnnotationsFile {
        AnnotationsFile {
            schema_version: project::FORMAT_VERSION,
            image_width: self.display.width(),
            image_height: self.display.height(),
            rotation: self.rotation,
            next_id: self.next_id,
            annotations: self.annotations.clone(),
            groups: self.groups.clone(),
            extra: Default::default(),
        }
    }

    pub fn flatten(&self, out_w: u32, out_h: u32, filter: imaging::Filter, with_annotations: bool) -> RgbaImage {
        crate::render::flatten(&self.display, &self.annotations, out_w, out_h, filter, with_annotations)
    }

    /// Prepares a closure that builds the .pvp bytes (can run on another thread).
    pub fn project_builder(&mut self) -> impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static {
        let now = project::now_iso();
        if self.manifest.created.is_empty() {
            self.manifest.created = now.clone();
        }
        self.manifest.modified = now.clone();
        if self.meta.created.is_empty() {
            self.meta.created = now.clone();
        }
        self.meta.modified = now;
        let manifest = self.manifest.clone();
        let name = self.original_name.clone();
        let bytes = self.original_bytes.clone();
        let edited = if self.asset_dirty { Some((self.base.clone(), self.exif.clone(), self.icc.clone())) } else { None };
        let ann = self.annotations_file();
        let meta = self.meta.clone();
        let display = self.display.clone();
        let anns = self.annotations.clone();
        move || {
            let (w, h) = (display.width(), display.height());
            let k = (512.0 / w.max(h) as f32).min(1.0);
            let pw = ((w as f32 * k) as u32).max(1);
            let ph = ((h as f32 * k) as u32).max(1);
            let img = crate::render::flatten(&display, &anns, pw, ph, imaging::Filter::Bilinear, true);
            let preview = project::preview_jpeg(&img);
            // Edited pixels are stored as the project's picture.
            let (name, bytes) = match edited {
                Some((base, exif, icc)) => encode_asset(&base, &name, exif, icc)?,
                None => (name, (*bytes).clone()),
            };
            project::build(&manifest, &name, &bytes, &ann, &meta, preview.as_deref())
        }
    }

    /// Serializes the document as a .pvp project.
    pub fn project_bytes(&mut self) -> Result<Vec<u8>, String> {
        let f = self.project_builder();
        f()
    }

    pub fn save_project(&mut self, path: &Path) -> Result<(), String> {
        let bytes = self.project_bytes()?;
        project::save_atomic(path, &bytes)?;
        self.project_path = Some(path.to_path_buf());
        self.dirty = false;
        Ok(())
    }
}

/// Encodes an edited picture for storage in a project, in the original format
/// family (JPEG for JPEG/HEIC sources, PNG otherwise).
pub fn encode_asset(img: &RgbaImage, name: &str, exif: Option<Vec<u8>>, icc: Option<Vec<u8>>) -> Result<(String, Vec<u8>), String> {
    let ext = Path::new(name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let (fmt, new_ext) = match ext.as_str() {
        "jpg" | "jpeg" | "jpe" | "jfif" | "heic" | "heif" | "hif" => (imaging::OutFormat::Jpeg, "jpg"),
        _ => (imaging::OutFormat::Png, "png"),
    };
    let enc = imaging::EncodeSettings { format: fmt, jpeg_quality: 95, keep_exif: true, keep_icc: true, ..Default::default() };
    let meta = imaging::Metadata { exif, icc, keep_orientation_tag: false, source: None };
    let bytes = imaging::encode(img, &enc, &meta)?;
    let stem = Path::new(name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "image".into());
    Ok((format!("{stem}.{new_ext}"), bytes))
}
