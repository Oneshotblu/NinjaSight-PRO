//! NinjaSight Project (.pvp): a ZIP container holding
//!   mimetype, manifest.json, original_image/<file>, annotations.json,
//!   metadata.json, preview.jpg
//! with SHA-256 integrity data, schema versioning, safe (atomic) saving and
//! recovery from interrupted writes.

use crate::annot::{Annotation, Group};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

pub const FORMAT_NAME: &str = "NinjaSight Project";
pub const MIMETYPE: &str = "application/x-ninjasight-project";
/// Version of the container layout and JSON schemas written by this build.
pub const FORMAT_VERSION: u32 = 1;
/// Projects with a higher `min_reader_version` cannot be opened safely.
pub const READER_VERSION: u32 = 1;
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct FileEntry {
    pub sha256: String,
    pub size: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Manifest {
    pub format: String,
    pub format_version: u32,
    pub min_reader_version: u32,
    pub app_name: String,
    pub app_version: String,
    pub created: String,
    pub modified: String,
    pub original_image: String,
    pub files: BTreeMap<String, FileEntry>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for Manifest {
    fn default() -> Self {
        Self {
            format: FORMAT_NAME.into(),
            format_version: FORMAT_VERSION,
            min_reader_version: 1,
            app_name: "NinjaSight Pro".into(),
            app_version: APP_VERSION.into(),
            created: String::new(),
            modified: String::new(),
            original_image: String::new(),
            files: BTreeMap::new(),
            extra: Default::default(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct AnnotationsFile {
    pub schema_version: u32,
    /// Size of the displayed (rotated) picture the coordinates refer to.
    pub image_width: u32,
    pub image_height: u32,
    /// Quarter turns clockwise applied to the original picture.
    pub rotation: u8,
    pub next_id: u64,
    pub annotations: Vec<Annotation>,
    pub groups: Vec<Group>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ResizeRecord {
    pub from: [u32; 2],
    pub to: [u32; 2],
    pub at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct ProjectMeta {
    pub title: String,
    pub author: String,
    pub notes: String,
    pub created: String,
    pub modified: String,
    pub source_path: Option<String>,
    pub source_name: String,
    pub source_format: String,
    pub source_size: u64,
    pub original_width: u32,
    pub original_height: u32,
    pub exif_orientation_applied: u8,
    pub asset_resized: Vec<ResizeRecord>,
    /// Photo corrections applied to the stored picture (crop, curves, ...).
    pub edits: Vec<String>,
    pub exif_summary: Vec<(String, String)>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

pub struct ProjectData {
    pub manifest: Manifest,
    pub original_name: String,
    pub original_bytes: Vec<u8>,
    pub annotations: AnnotationsFile,
    pub meta: ProjectMeta,
    pub warnings: Vec<String>,
}

pub fn now_iso() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

fn sha_hex(data: &[u8]) -> String {
    let d = Sha256::digest(data);
    d.iter().map(|b| format!("{b:02x}")).collect()
}

fn safe_name(name: &str) -> String {
    let n: String = name
        .chars()
        .map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c })
        .collect();
    if n.trim().is_empty() { "image".into() } else { n }
}

/// Builds the project file in memory.
pub fn build(
    manifest_in: &Manifest,
    original_name: &str,
    original_bytes: &[u8],
    ann: &AnnotationsFile,
    meta: &ProjectMeta,
    preview_jpeg: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    use zip::write::SimpleFileOptions;
    let deflate = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let err = |e: zip::result::ZipError| format!("Cannot build project: {e}");
    let ioerr = |e: std::io::Error| format!("Cannot build project: {e}");

    let mut ann = ann.clone();
    ann.schema_version = FORMAT_VERSION;
    let ann_json = serde_json::to_vec_pretty(&ann).map_err(|e| e.to_string())?;
    let meta_json = serde_json::to_vec_pretty(meta).map_err(|e| e.to_string())?;
    let orig_path = format!("original_image/{}", safe_name(original_name));

    let mut manifest = manifest_in.clone();
    manifest.format = FORMAT_NAME.into();
    manifest.format_version = FORMAT_VERSION;
    manifest.min_reader_version = manifest.min_reader_version.max(1);
    manifest.app_version = APP_VERSION.into();
    manifest.original_image = orig_path.clone();
    manifest.files.clear();
    manifest.files.insert(orig_path.clone(), FileEntry { sha256: sha_hex(original_bytes), size: original_bytes.len() as u64 });
    manifest.files.insert("annotations.json".into(), FileEntry { sha256: sha_hex(&ann_json), size: ann_json.len() as u64 });
    manifest.files.insert("metadata.json".into(), FileEntry { sha256: sha_hex(&meta_json), size: meta_json.len() as u64 });
    if let Some(p) = preview_jpeg {
        manifest.files.insert("preview.jpg".into(), FileEntry { sha256: sha_hex(p), size: p.len() as u64 });
    }
    let manifest_json = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;

    let mut zw = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zw.start_file("mimetype", stored).map_err(err)?;
    zw.write_all(MIMETYPE.as_bytes()).map_err(ioerr)?;
    zw.start_file("manifest.json", deflate).map_err(err)?;
    zw.write_all(&manifest_json).map_err(ioerr)?;
    zw.start_file(orig_path.as_str(), stored).map_err(err)?;
    zw.write_all(original_bytes).map_err(ioerr)?;
    zw.start_file("annotations.json", deflate).map_err(err)?;
    zw.write_all(&ann_json).map_err(ioerr)?;
    zw.start_file("metadata.json", deflate).map_err(err)?;
    zw.write_all(&meta_json).map_err(ioerr)?;
    if let Some(p) = preview_jpeg {
        zw.start_file("preview.jpg", stored).map_err(err)?;
        zw.write_all(p).map_err(ioerr)?;
    }
    let cur = zw.finish().map_err(err)?;
    Ok(cur.into_inner())
}

/// Saves safely: write `name.pvp.tmp`, verify it, keep the previous version as
/// `name.pvp.bak` during the swap, then rename into place.
pub fn save_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = sidecar(path, "tmp");
    let bak = sidecar(path, "bak");
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| format!("Cannot write {}: {e}", tmp.display()))?;
        f.write_all(bytes).map_err(|e| format!("Write failed: {e}"))?;
        f.sync_all().map_err(|e| format!("Write failed: {e}"))?;
    }
    // Verify what was written can be read back with intact checksums.
    let written = std::fs::read(&tmp).map_err(|e| e.to_string())?;
    if let Err(e) = parse(&written) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("Verification of the saved project failed: {e}"));
    }
    if path.exists() {
        let _ = std::fs::remove_file(&bak);
        std::fs::rename(path, &bak).map_err(|e| format!("Cannot replace {}: {e}", path.display()))?;
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        // Put the previous version back.
        if bak.exists() {
            let _ = std::fs::rename(&bak, path);
        }
        return Err(format!("Cannot save {}: {e}", path.display()));
    }
    let _ = std::fs::remove_file(&bak);
    Ok(())
}

pub fn sidecar(path: &Path, ext: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(format!(".{ext}"));
    PathBuf::from(s)
}

/// Leftovers of an interrupted save next to `path` (newest first).
pub fn recovery_candidates(path: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = ["tmp", "bak"]
        .iter()
        .map(|e| sidecar(path, e))
        .filter(|p| p.exists() && std::fs::read(p).ok().map(|b| parse(&b).is_ok()).unwrap_or(false))
        .collect();
    v.sort_by_key(|p| std::cmp::Reverse(std::fs::metadata(p).and_then(|m| m.modified()).ok()));
    v
}

pub fn load(path: &Path) -> Result<ProjectData, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Cannot read the project: {e}"))?;
    parse(&bytes)
}

fn read_entry(ar: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> Option<Vec<u8>> {
    let mut f = ar.by_name(name).ok()?;
    let mut v = Vec::new();
    f.read_to_end(&mut v).ok()?;
    Some(v)
}

pub fn parse(bytes: &[u8]) -> Result<ProjectData, String> {
    let mut ar = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| format!("This is not a valid NinjaSight project (damaged ZIP container: {e})."))?;
    let mut warnings = Vec::new();
    let manifest: Manifest = match read_entry(&mut ar, "manifest.json") {
        Some(m) => serde_json::from_slice(&m).map_err(|e| format!("The project manifest is damaged: {e}"))?,
        None => return Err("The project has no manifest.json; it is not a NinjaSight project.".into()),
    };
    // Projects saved under the previous product name keep opening.
    if manifest.format != FORMAT_NAME && manifest.format != "PixelView Project" {
        return Err(format!("Unknown project format '{}'.", manifest.format));
    }
    if manifest.min_reader_version > READER_VERSION {
        return Err(format!(
            "This project was saved by a newer NinjaSight Pro ({}), format version {}. Please update the application.",
            manifest.app_version, manifest.format_version
        ));
    }
    if manifest.format_version > FORMAT_VERSION {
        warnings.push(format!(
            "Project written by a newer version ({}). Unknown data is preserved but may not be shown.",
            manifest.app_version
        ));
    }
    let check = |name: &str, data: &[u8], warnings: &mut Vec<String>| -> bool {
        if let Some(e) = manifest.files.get(name) {
            if e.sha256 != sha_hex(data) {
                warnings.push(format!("Integrity check failed for {name}: the data may be damaged."));
                return false;
            }
        }
        true
    };
    let orig_name_full = if manifest.original_image.is_empty() {
        // Fall back to the first entry inside original_image/.
        ar.file_names()
            .filter_map(|n| n.ok().map(|s| s.to_string()))
            .find(|n| n.starts_with("original_image/") && !n.ends_with('/'))
            .unwrap_or_default()
    } else {
        manifest.original_image.clone()
    };
    let original_bytes = read_entry(&mut ar, &orig_name_full)
        .ok_or_else(|| "The original picture is missing from the project.".to_string())?;
    check(&orig_name_full, &original_bytes, &mut warnings);
    let annotations: AnnotationsFile = match read_entry(&mut ar, "annotations.json") {
        Some(a) => {
            check("annotations.json", &a, &mut warnings);
            serde_json::from_slice(&a).map_err(|e| format!("annotations.json is damaged: {e}"))?
        }
        None => {
            warnings.push("annotations.json missing: the project opens without annotations.".into());
            AnnotationsFile::default()
        }
    };
    let meta: ProjectMeta = match read_entry(&mut ar, "metadata.json") {
        Some(m) => {
            check("metadata.json", &m, &mut warnings);
            serde_json::from_slice(&m).unwrap_or_else(|e| {
                warnings.push(format!("metadata.json is damaged ({e}); defaults used."));
                ProjectMeta::default()
            })
        }
        None => ProjectMeta::default(),
    };
    let original_name = orig_name_full.trim_start_matches("original_image/").to_string();
    Ok(ProjectData { manifest, original_name, original_bytes, annotations, meta, warnings })
}

pub fn read_preview(bytes: &[u8]) -> Option<RgbaImage> {
    let mut ar = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let p = read_entry(&mut ar, "preview.jpg")?;
    image::load_from_memory(&p).ok().map(|i| i.into_rgba8())
}

pub fn preview_jpeg(img: &RgbaImage) -> Option<Vec<u8>> {
    let t = crate::imaging::fit_thumbnail(img, 512);
    let s = crate::imaging::EncodeSettings {
        format: crate::imaging::OutFormat::Jpeg,
        jpeg_quality: 82,
        keep_exif: false,
        keep_icc: false,
        ..Default::default()
    };
    crate::imaging::encode(&t, &s, &Default::default()).ok()
}
