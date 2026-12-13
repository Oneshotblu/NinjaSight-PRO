//! Image decoding (JPEG, PNG, BMP, GIF, TIFF, WEBP, HEIC/HEIF), encoding,
//! resizing, sharpening and metadata handling.

use image::{DynamicImage, ImageDecoder, ImageEncoder, RgbaImage};
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::path::{Path, PathBuf};

/// Extensions the application can open.
pub const IMAGE_EXTS: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "png", "bmp", "dib", "gif", "tif", "tiff", "webp", "heic",
    "heif", "hif", "avif", "tga", "jp2", "j2k", "j2c", "jpf", "jpx", "jpc",
    // Camera RAW (rawler); see formats::RAW_EXTS.
    "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "orf", "rw2", "raf", "pef", "srw", "erf", "kdc", "dcr",
    "mrw", "3fr", "iiq", "mos", "mef", "rwl", "ari",
];
pub const PROJECT_EXT: &str = "pvp";

pub fn ext_of(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn is_image_path(path: &Path) -> bool {
    IMAGE_EXTS.contains(&ext_of(path).as_str())
}

pub fn is_project_path(path: &Path) -> bool {
    ext_of(path) == PROJECT_EXT
}

pub fn is_openable(path: &Path) -> bool {
    is_image_path(path) || is_project_path(path)
}

/// True when the bytes look like a HEIF container carrying HEVC (HEIC) images.
pub fn is_heif_bytes(b: &[u8]) -> bool {
    if b.len() < 16 || &b[4..8] != b"ftyp" {
        return false;
    }
    let size = u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize;
    let end = size.min(b.len()).max(16);
    let mut brands: Vec<&[u8]> = vec![&b[8..12]];
    let mut i = 16;
    while i + 4 <= end {
        brands.push(&b[i..i + 4]);
        i += 4;
    }
    let heif = [
        &b"heic"[..], b"heix", b"hevc", b"hevx", b"heim", b"heis", b"hevm", b"hevs", b"mif1",
        b"msf1", b"mif2", b"miaf",
    ];
    brands.iter().any(|br| heif.contains(br))
}

fn is_avif_bytes(b: &[u8]) -> bool {
    b.len() >= 12 && &b[4..8] == b"ftyp" && (&b[8..12] == b"avif" || &b[8..12] == b"avis")
}

/// A decoded picture, ready to show.
pub struct Decoded {
    pub image: RgbaImage,
    /// Human readable format name ("JPEG", "HEIC", ...).
    pub format: String,
    /// Raw EXIF (TIFF structure, starting with II* or MM*), if any.
    pub exif: Option<Vec<u8>>,
    /// Embedded ICC profile, if it still describes the pixels.
    pub icc: Option<Vec<u8>>,
    /// The EXIF orientation that was applied while decoding (1 = none).
    pub orientation: u8,
    /// Number of frames / images in a sequence (1 for still pictures).
    pub frame_count: usize,
    pub has_alpha: bool,
}

#[derive(Clone, Copy)]
pub struct DecodeOptions {
    pub apply_orientation: bool,
    pub frame: usize,
}

impl Default for DecodeOptions {
    fn default() -> Self {
        Self { apply_orientation: true, frame: 0 }
    }
}

pub fn load_path(path: &Path) -> Result<(Decoded, Vec<u8>), String> {
    load_path_with(path, DecodeOptions::default())
}

pub fn load_path_with(path: &Path, opts: DecodeOptions) -> Result<(Decoded, Vec<u8>), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Cannot read the file: {e}"))?;
    let d = decode_bytes(&bytes, &ext_of(path), opts)?;
    Ok((d, bytes))
}

pub fn decode_bytes(bytes: &[u8], ext_hint: &str, opts: DecodeOptions) -> Result<Decoded, String> {
    if bytes.is_empty() {
        return Err("The file is empty.".into());
    }
    if is_heif_bytes(bytes) && !is_avif_bytes(bytes) {
        return decode_heif(bytes, opts);
    }
    if is_avif_bytes(bytes) {
        let (image, has_alpha) = crate::formats::decode_avif(bytes)?;
        let exif = heifer::read_metadata(bytes).ok().and_then(|m| m.exif).map(normalize_exif);
        return Ok(Decoded { image, format: "AVIF".into(), exif, icc: None, orientation: 1, frame_count: 1, has_alpha });
    }
    if crate::formats::is_j2k_bytes(bytes) {
        let (image, has_alpha) = crate::formats::decode_j2k(bytes)?;
        return Ok(Decoded { image, format: "JPEG 2000".into(), exif: None, icc: None, orientation: 1, frame_count: 1, has_alpha });
    }
    if matches!(ext_hint, "heic" | "heif" | "hif") {
        return Err("The file has a HEIC/HEIF extension but its content is not a valid HEIF container. It may be damaged or misnamed.".into());
    }
    if crate::formats::is_raw_ext(ext_hint) {
        // Camera RAW: developed with rawler; some DNGs are plain TIFFs, so the
        // standard decoder is the fallback.
        match crate::formats::decode_raw(bytes) {
            Ok(image) => {
                let fmt = if ext_hint == "dng" { "DNG".to_string() } else { format!("RAW ({})", ext_hint.to_ascii_uppercase()) };
                return Ok(Decoded { image, format: fmt, exif: None, icc: None, orientation: 1, frame_count: 1, has_alpha: false });
            }
            Err(e) => return decode_standard(bytes, opts).map_err(|_| e),
        }
    }
    if ext_hint == "tga" {
        let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Tga).map_err(|e| format!("This TGA file cannot be decoded: {e}"))?;
        let has_alpha = img.color().has_alpha();
        return Ok(Decoded { image: img.into_rgba8(), format: "TGA".into(), exif: None, icc: None, orientation: 1, frame_count: 1, has_alpha });
    }
    decode_standard(bytes, opts)
}

fn decode_standard(bytes: &[u8], opts: DecodeOptions) -> Result<Decoded, String> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("Cannot read the image: {e}"))?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(3 * 1024 * 1024 * 1024);
    reader.limits(limits);
    let fmt = reader.format();
    let format = match fmt {
        Some(image::ImageFormat::Jpeg) => "JPEG",
        Some(image::ImageFormat::Png) => "PNG",
        Some(image::ImageFormat::Bmp) => "BMP",
        Some(image::ImageFormat::Gif) => "GIF",
        Some(image::ImageFormat::Tiff) => "TIFF",
        Some(image::ImageFormat::WebP) => "WEBP",
        Some(image::ImageFormat::Ico) => "ICO",
        Some(other) => other.extensions_str().first().copied().unwrap_or("Image"),
        None => return Err("Unknown or unsupported image format. The file may be damaged.".into()),
    }
    .to_ascii_uppercase();
    let mut decoder = reader
        .into_decoder()
        .map_err(|e| format!("This {format} file cannot be decoded: {e}"))?;
    let exif = decoder.exif_metadata().ok().flatten().map(normalize_exif);
    let icc = decoder.icc_profile().ok().flatten();
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder)
        .map_err(|e| format!("This {format} file is damaged or incomplete: {e}"))?;
    let mut applied = 1u8;
    if opts.apply_orientation {
        img.apply_orientation(orientation);
        applied = orientation.to_exif();
    }
    let has_alpha = img.color().has_alpha();
    let image = img.into_rgba8();
    Ok(Decoded { image, format, exif, icc, orientation: applied, frame_count: 1, has_alpha })
}

fn heif_err(e: impl std::fmt::Display) -> String {
    format!(
        "This HEIC/HEIF variant is not supported ({e}). NinjaSight Pro decodes HEIC with its own built-in decoder, \
         so no Windows extension is needed; files using other codecs (AV1, JPEG-in-HEIF) or damaged files cannot be shown."
    )
}

fn decode_heif(bytes: &[u8], opts: DecodeOptions) -> Result<Decoded, String> {
    let seq_len = heifer::read_sequence(bytes)
        .ok()
        .flatten()
        .map(|s| s.frames.len())
        .unwrap_or(0);
    let meta = heifer::read_metadata(bytes).ok();
    let exif = meta.as_ref().and_then(|m| m.exif.clone()).map(normalize_exif);
    let frame_count = seq_len.max(1);
    let options = heifer::Options::default();

    let primary = if opts.frame == 0 {
        match heifer::decode_srgb_rgba8(bytes, &options) {
            Ok(img) => Some(Ok((img.width, img.height, img.has_alpha, img.data))),
            Err(e) => Some(Err(e.to_string())),
        }
    } else {
        None
    };

    let result: Result<(u32, u32, bool, Vec<u8>), String> = match primary {
        Some(Ok(v)) => Ok(v),
        other => {
            let first_err = match other {
                Some(Err(e)) => Some(e),
                _ => None,
            };
            if seq_len > 0 {
                let idx = opts.frame.min(seq_len - 1);
                match heifer::decode_sequence_frame(bytes, idx) {
                    Ok(img) => {
                        let has_alpha = img.has_alpha;
                        let (w, h) = (img.width, img.height);
                        Ok((w, h, has_alpha, img.to_rgba8()))
                    }
                    Err(e) => Err(first_err.unwrap_or_else(|| e.to_string())),
                }
            } else {
                Err(first_err.unwrap_or_else(|| "no decodable image".into()))
            }
        }
    };

    let (w, h, has_alpha, data) = match result {
        Ok(v) => v,
        Err(e1) => {
            // Second, independent decoder.
            match decode_heif_zune(bytes) {
                Ok(v) => v,
                Err(e2) => return Err(heif_err(format!("{e1}; fallback: {e2}"))),
            }
        }
    };
    let image = RgbaImage::from_raw(w, h, data).ok_or_else(|| heif_err("bad pixel buffer"))?;
    // HEIF stores rotation/mirroring in the container (irot/imir), which the decoder
    // has already applied: the EXIF orientation must not be applied a second time.
    let _ = opts.apply_orientation;
    Ok(Decoded {
        image,
        format: "HEIC".into(),
        exif,
        // Pixels were converted to sRGB, so the original profile no longer applies.
        icc: None,
        orientation: 1,
        frame_count,
        has_alpha,
    })
}

fn decode_heif_zune(bytes: &[u8]) -> Result<(u32, u32, bool, Vec<u8>), String> {
    use zune_heic::zune_core::bytestream::ZCursor;
    use zune_heic::zune_core::colorspace::ColorSpace;
    let mut d = zune_heic::HeifDecoder::new(ZCursor::new(bytes));
    let px = d.decode().map_err(|e| format!("{e:?}"))?;
    let w = d.width().ok_or("no width")?;
    let h = d.height().ok_or("no height")?;
    let cs = d.colorspace().ok_or("no colorspace")?;
    let n = w * h;
    let mut out = Vec::with_capacity(n * 4);
    let mut alpha = false;
    match cs {
        ColorSpace::RGBA => {
            out = px;
            alpha = true;
        }
        ColorSpace::RGB => {
            for c in px.chunks_exact(3) {
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        ColorSpace::Luma => {
            for &l in &px {
                out.extend_from_slice(&[l, l, l, 255]);
            }
        }
        ColorSpace::LumaA => {
            alpha = true;
            for c in px.chunks_exact(2) {
                out.extend_from_slice(&[c[0], c[0], c[0], c[1]]);
            }
        }
        other => return Err(format!("unsupported colour space {other:?}")),
    }
    if out.len() != n * 4 {
        return Err("unexpected buffer size".into());
    }
    Ok((w as u32, h as u32, alpha, out))
}

/// Strips the "Exif\0\0" prefix some containers keep.
pub fn normalize_exif(mut v: Vec<u8>) -> Vec<u8> {
    if v.starts_with(b"Exif\0\0") {
        v.drain(0..6);
    }
    v
}

/// Sets the EXIF orientation tag (0x0112) of IFD0 to 1, in place. Used once the
/// pixels have been physically rotated so other viewers do not rotate again.
pub fn exif_reset_orientation(exif: &mut [u8]) {
    if exif.len() < 8 {
        return;
    }
    let le = match &exif[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return,
    };
    let rd16 = |b: &[u8], o: usize| -> u16 {
        if le { u16::from_le_bytes([b[o], b[o + 1]]) } else { u16::from_be_bytes([b[o], b[o + 1]]) }
    };
    let rd32 = |b: &[u8], o: usize| -> u32 {
        if le {
            u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
        } else {
            u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
        }
    };
    let ifd = rd32(exif, 4) as usize;
    if ifd + 2 > exif.len() {
        return;
    }
    let n = rd16(exif, ifd) as usize;
    for i in 0..n {
        let e = ifd + 2 + i * 12;
        if e + 12 > exif.len() {
            return;
        }
        if rd16(exif, e) == 0x0112 {
            let v: [u8; 2] = if le { 1u16.to_le_bytes() } else { 1u16.to_be_bytes() };
            exif[e + 8] = v[0];
            exif[e + 9] = v[1];
            return;
        }
    }
}

/// Writes the picture's real size into the EXIF size tags (PixelXDimension /
/// PixelYDimension in the Exif sub-IFD, ImageWidth / ImageLength in IFD0) when
/// they are present, so a resized picture does not keep the old numbers.
pub fn exif_set_dimensions(exif: &mut [u8], w: u32, h: u32) {
    if exif.len() < 8 {
        return;
    }
    let le = match &exif[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return,
    };
    let rd16 = |b: &[u8], o: usize| -> u16 { if le { u16::from_le_bytes([b[o], b[o + 1]]) } else { u16::from_be_bytes([b[o], b[o + 1]]) } };
    let rd32 = |b: &[u8], o: usize| -> u32 {
        if le { u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) } else { u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) }
    };
    // Rewrites the tags of one IFD; returns the Exif sub-IFD offset when found.
    let patch = |exif: &mut [u8], ifd: usize, tags: [(u16, u32); 2]| -> Option<usize> {
        if ifd + 2 > exif.len() {
            return None;
        }
        let n = rd16(exif, ifd) as usize;
        let mut sub = None;
        for i in 0..n {
            let e = ifd + 2 + i * 12;
            if e + 12 > exif.len() {
                break;
            }
            let tag = rd16(exif, e);
            let typ = rd16(exif, e + 2);
            let count = rd32(exif, e + 4);
            if tag == 0x8769 {
                sub = Some(rd32(exif, e + 8) as usize);
            }
            if let Some((_, v)) = tags.iter().find(|(t, _)| *t == tag) {
                if count != 1 {
                    continue;
                }
                match typ {
                    3 if *v <= u16::MAX as u32 => {
                        let b = if le { (*v as u16).to_le_bytes() } else { (*v as u16).to_be_bytes() };
                        exif[e + 8..e + 10].copy_from_slice(&b);
                    }
                    4 => {
                        let b = if le { v.to_le_bytes() } else { v.to_be_bytes() };
                        exif[e + 8..e + 12].copy_from_slice(&b);
                    }
                    _ => {}
                }
            }
        }
        sub
    };
    let ifd0 = rd32(exif, 4) as usize;
    if let Some(sub) = patch(exif, ifd0, [(0x0100, w), (0x0101, h)]) {
        patch(exif, sub, [(0xA002, w), (0xA003, h)]);
    }
}

/// Copies the other descriptive metadata of the original JPEG (XMP, extended
/// XMP, IPTC/Photoshop, comments) into a newly encoded JPEG. EXIF and the colour
/// profile are set separately.
fn copy_other_meta_jpeg(new: Vec<u8>, src: &[u8]) -> Vec<u8> {
    let Ok(orig) = img_parts::jpeg::Jpeg::from_bytes(src.to_vec().into()) else { return new };
    let Ok(mut j) = img_parts::jpeg::Jpeg::from_bytes(new.clone().into()) else { return new };
    let keep: Vec<_> = orig
        .segments()
        .iter()
        .filter(|s| {
            let m = s.marker();
            (m == 0xE1 && !s.contents().starts_with(b"Exif\0\0")) || m == 0xED || m == 0xFE
        })
        .cloned()
        .collect();
    if keep.is_empty() {
        return new;
    }
    let pos = j.segments().iter().position(|s| !(0xE0..=0xEF).contains(&s.marker())).unwrap_or(j.segments().len());
    j.segments_mut().splice(pos..pos, keep);
    let mut v = Vec::new();
    if j.encoder().write_to(&mut v).is_ok() { v } else { new }
}

/// Copies the text metadata of the original PNG (tEXt / zTXt / iTXt incl. XMP,
/// tIME, and the pixel density pHYs) into a newly encoded PNG.
fn copy_other_meta_png(new: Vec<u8>, src: &[u8]) -> Vec<u8> {
    let Ok(orig) = img_parts::png::Png::from_bytes(src.to_vec().into()) else { return new };
    let Ok(mut p) = img_parts::png::Png::from_bytes(new.clone().into()) else { return new };
    let has = |p: &img_parts::png::Png, k: &[u8; 4]| p.chunks().iter().any(|c| &c.kind() == k);
    let keep: Vec<_> = orig
        .chunks()
        .iter()
        .filter(|c| {
            let k = c.kind();
            matches!(&k, b"tEXt" | b"zTXt" | b"iTXt" | b"tIME") || (&k == b"pHYs" && !has(&p, b"pHYs"))
        })
        .cloned()
        .collect();
    if keep.is_empty() {
        return new;
    }
    let pos = p.chunks().iter().position(|c| &c.kind() == b"IDAT").unwrap_or(p.chunks().len().saturating_sub(1));
    p.chunks_mut().splice(pos..pos, keep);
    let mut v = Vec::new();
    if p.encoder().write_to(&mut v).is_ok() { v } else { new }
}

/// A few readable EXIF facts for the information overlay.
pub fn exif_summary(exif: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Ok(ex) = exif::Reader::new().read_raw(exif.to_vec()) else {
        return out;
    };
    let tags = [
        (exif::Tag::Make, "Camera make"),
        (exif::Tag::Model, "Camera model"),
        (exif::Tag::DateTimeOriginal, "Taken"),
        (exif::Tag::ExposureTime, "Exposure"),
        (exif::Tag::FNumber, "Aperture"),
        (exif::Tag::PhotographicSensitivity, "ISO"),
        (exif::Tag::FocalLength, "Focal length"),
    ];
    for (tag, label) in tags {
        if let Some(f) = ex.get_field(tag, exif::In::PRIMARY) {
            let v = f.display_value().with_unit(&ex).to_string();
            out.push((label.to_string(), v.trim_matches('"').to_string()));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Encoding
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum OutFormat {
    Original,
    Jpeg,
    Png,
    Webp,
    Bmp,
    Tiff,
    Heic,
    Avif,
    Gif,
    Tga,
    /// JPEG 2000 (lossless, .jp2)
    Jp2,
    /// Digital Negative: the open raw format edited camera RAW pictures are saved in.
    Dng,
}

impl OutFormat {
    pub const ALL: [OutFormat; 12] = [
        OutFormat::Original,
        OutFormat::Jpeg,
        OutFormat::Png,
        OutFormat::Webp,
        OutFormat::Bmp,
        OutFormat::Tiff,
        OutFormat::Heic,
        OutFormat::Avif,
        OutFormat::Gif,
        OutFormat::Tga,
        OutFormat::Jp2,
        OutFormat::Dng,
    ];
    pub fn label(self) -> &'static str {
        match self {
            OutFormat::Original => "Same as original",
            OutFormat::Jpeg => "JPEG",
            OutFormat::Png => "PNG",
            OutFormat::Webp => "WEBP",
            OutFormat::Bmp => "BMP",
            OutFormat::Tiff => "TIFF",
            OutFormat::Heic => "HEIC",
            OutFormat::Avif => "AVIF",
            OutFormat::Gif => "GIF",
            OutFormat::Tga => "TGA",
            OutFormat::Jp2 => "JPEG 2000",
            OutFormat::Dng => "DNG (RAW)",
        }
    }
    pub fn ext(self) -> &'static str {
        match self {
            OutFormat::Original | OutFormat::Jpeg => "jpg",
            OutFormat::Png => "png",
            OutFormat::Webp => "webp",
            OutFormat::Bmp => "bmp",
            OutFormat::Tiff => "tif",
            OutFormat::Heic => "heic",
            OutFormat::Avif => "avif",
            OutFormat::Gif => "gif",
            OutFormat::Tga => "tga",
            OutFormat::Jp2 => "jp2",
            OutFormat::Dng => "dng",
        }
    }
    pub fn supports_alpha(self) -> bool {
        matches!(self, OutFormat::Png | OutFormat::Webp | OutFormat::Tiff | OutFormat::Heic | OutFormat::Avif | OutFormat::Gif | OutFormat::Tga)
    }
    /// Resolves `Original` for a given source file extension. HEIC sources become JPEG,
    /// GIF sources PNG (animated GIF output is not produced).
    pub fn resolve(self, source_ext: &str) -> OutFormat {
        if self != OutFormat::Original {
            return self;
        }
        Self::from_ext(source_ext).unwrap_or(OutFormat::Jpeg)
    }
    pub fn from_ext(ext: &str) -> Option<OutFormat> {
        Some(match ext {
            "jpg" | "jpeg" | "jpe" | "jfif" => OutFormat::Jpeg,
            "png" => OutFormat::Png,
            "gif" => OutFormat::Gif,
            "webp" => OutFormat::Webp,
            "bmp" | "dib" => OutFormat::Bmp,
            "tif" | "tiff" => OutFormat::Tiff,
            "heic" | "heif" | "hif" => OutFormat::Jpeg,
            "avif" => OutFormat::Avif,
            "tga" => OutFormat::Tga,
            "jp2" | "j2k" | "j2c" | "jpf" | "jpx" | "jpc" => OutFormat::Jp2,
            e if crate::formats::is_raw_ext(e) => OutFormat::Dng,
            _ => return None,
        })
    }
    /// Keeps the original extension spelling when the format did not change.
    pub fn ext_for(self, source_ext: &str) -> String {
        if OutFormat::from_ext(source_ext) == Some(self) && !matches!(self, OutFormat::Jp2 | OutFormat::Dng) && !matches!(source_ext, "heic" | "heif" | "hif") {
            source_ext.to_string()
        } else {
            self.ext().to_string()
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct EncodeSettings {
    pub format: OutFormat,
    pub jpeg_quality: u8,
    pub webp_quality: u8,
    pub webp_lossless: bool,
    pub heic_quality: u8,
    pub avif_quality: u8,
    pub keep_exif: bool,
    pub keep_icc: bool,
    /// Background used when transparency is flattened (JPEG, BMP).
    pub background: [u8; 3],
}

impl Default for EncodeSettings {
    fn default() -> Self {
        Self {
            format: OutFormat::Original,
            jpeg_quality: 90,
            webp_quality: 85,
            webp_lossless: false,
            heic_quality: 80,
            avif_quality: 75,
            keep_exif: true,
            keep_icc: true,
            background: [255, 255, 255],
        }
    }
}

#[derive(Default, Clone)]
pub struct Metadata {
    pub exif: Option<Vec<u8>>,
    pub icc: Option<Vec<u8>>,
    /// Keep the EXIF orientation tag (pixels were NOT rotated while decoding).
    pub keep_orientation_tag: bool,
    /// The original file's bytes: its other metadata (XMP, IPTC, comments, PNG
    /// text) is carried over when the output has the same format.
    pub source: Option<std::sync::Arc<Vec<u8>>>,
}

fn has_transparency(img: &RgbaImage) -> bool {
    img.as_raw().chunks_exact(4).any(|p| p[3] < 255)
}

fn flatten_rgb(img: &RgbaImage, bg: [u8; 3]) -> image::RgbImage {
    let mut out = image::RgbImage::new(img.width(), img.height());
    for (o, p) in out.as_mut().chunks_exact_mut(3).zip(img.as_raw().chunks_exact(4)) {
        let a = p[3] as u32;
        for c in 0..3 {
            o[c] = ((p[c] as u32 * a + bg[c] as u32 * (255 - a) + 127) / 255) as u8;
        }
    }
    out
}

/// Encodes `img` with the resolved format in `s.format` (must not be `Original`).
pub fn encode(img: &RgbaImage, s: &EncodeSettings, meta: &Metadata) -> Result<Vec<u8>, String> {
    let (w, h) = img.dimensions();
    let mut out: Vec<u8> = Vec::new();
    let exif = if s.keep_exif {
        meta.exif.clone().map(|mut e| {
            if !meta.keep_orientation_tag {
                exif_reset_orientation(&mut e);
            }
            exif_set_dimensions(&mut e, w, h);
            e
        })
    } else {
        None
    };
    let icc = if s.keep_icc { meta.icc.clone() } else { None };
    match s.format {
        OutFormat::Original | OutFormat::Jpeg => {
            let rgb = flatten_rgb(img, s.background);
            let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, s.jpeg_quality.clamp(1, 100));
            enc.write_image(rgb.as_raw(), w, h, image::ExtendedColorType::Rgb8)
                .map_err(|e| format!("JPEG encoding failed: {e}"))?;
            out = attach_meta_jpeg(out, exif, icc);
            if let (Some(src), true) = (&meta.source, s.keep_exif) {
                out = copy_other_meta_jpeg(out, src);
            }
        }
        OutFormat::Png => {
            let enc = image::codecs::png::PngEncoder::new_with_quality(
                &mut out,
                image::codecs::png::CompressionType::Default,
                image::codecs::png::FilterType::Adaptive,
            );
            if has_transparency(img) {
                enc.write_image(img.as_raw(), w, h, image::ExtendedColorType::Rgba8)
            } else {
                let rgb = flatten_rgb(img, [0, 0, 0]);
                enc.write_image(rgb.as_raw(), w, h, image::ExtendedColorType::Rgb8)
            }
            .map_err(|e| format!("PNG encoding failed: {e}"))?;
            out = attach_meta_png(out, exif, icc);
            if let (Some(src), true) = (&meta.source, s.keep_exif) {
                out = copy_other_meta_png(out, src);
            }
        }
        OutFormat::Webp => {
            let enc = webp::Encoder::from_rgba(img.as_raw(), w, h);
            let mem = if s.webp_lossless {
                enc.encode_lossless()
            } else {
                enc.encode(s.webp_quality.clamp(1, 100) as f32)
            };
            out = mem.to_vec();
            if out.is_empty() {
                return Err("WEBP encoding failed (image too large? WEBP is limited to 16383 x 16383).".into());
            }
            out = attach_meta_webp(out, exif, icc);
        }
        OutFormat::Bmp => {
            let rgb = flatten_rgb(img, s.background);
            let mut cur = Cursor::new(&mut out);
            let mut enc = image::codecs::bmp::BmpEncoder::new(&mut cur);
            enc.encode(rgb.as_raw(), w, h, image::ExtendedColorType::Rgb8)
                .map_err(|e| format!("BMP encoding failed: {e}"))?;
        }
        OutFormat::Tiff => {
            let mut cur = Cursor::new(&mut out);
            let enc = image::codecs::tiff::TiffEncoder::new(&mut cur);
            if has_transparency(img) {
                enc.write_image(img.as_raw(), w, h, image::ExtendedColorType::Rgba8)
            } else {
                let rgb = flatten_rgb(img, [0, 0, 0]);
                enc.write_image(rgb.as_raw(), w, h, image::ExtendedColorType::Rgb8)
            }
            .map_err(|e| format!("TIFF encoding failed: {e}"))?;
        }
        OutFormat::Heic => {
            let opts = heifer::EncodeOptions { quality: s.heic_quality.min(100), ..Default::default() };
            out = heifer::encode_rgba8(w, h, img.as_raw(), &opts).map_err(|e| format!("HEIC encoding failed: {e}"))?;
        }
        OutFormat::Avif => out = crate::formats::encode_avif(img, s.avif_quality)?,
        OutFormat::Gif => out = crate::formats::encode_gif(img)?,
        OutFormat::Tga => out = crate::formats::encode_tga(img)?,
        OutFormat::Jp2 => out = crate::formats::encode_j2k(img, true, s.background)?,
        OutFormat::Dng => out = crate::formats::encode_dng(img)?,
    }
    Ok(out)
}

fn attach_meta_jpeg(data: Vec<u8>, exif: Option<Vec<u8>>, icc: Option<Vec<u8>>) -> Vec<u8> {
    use img_parts::{ImageEXIF, ImageICC};
    if exif.is_none() && icc.is_none() {
        return data;
    }
    match img_parts::jpeg::Jpeg::from_bytes(data.clone().into()) {
        Ok(mut j) => {
            if let Some(e) = exif {
                j.set_exif(Some(e.into()));
            }
            if let Some(i) = icc {
                j.set_icc_profile(Some(i.into()));
            }
            let mut v = Vec::new();
            if j.encoder().write_to(&mut v).is_ok() { v } else { data }
        }
        Err(_) => data,
    }
}

fn attach_meta_png(data: Vec<u8>, exif: Option<Vec<u8>>, icc: Option<Vec<u8>>) -> Vec<u8> {
    use img_parts::{ImageEXIF, ImageICC};
    if exif.is_none() && icc.is_none() {
        return data;
    }
    match img_parts::png::Png::from_bytes(data.clone().into()) {
        Ok(mut p) => {
            if let Some(e) = exif {
                p.set_exif(Some(e.into()));
            }
            if let Some(i) = icc {
                p.set_icc_profile(Some(i.into()));
            }
            let mut v = Vec::new();
            if p.encoder().write_to(&mut v).is_ok() { v } else { data }
        }
        Err(_) => data,
    }
}

fn attach_meta_webp(data: Vec<u8>, exif: Option<Vec<u8>>, icc: Option<Vec<u8>>) -> Vec<u8> {
    use img_parts::{ImageEXIF, ImageICC};
    if exif.is_none() && icc.is_none() {
        return data;
    }
    match img_parts::webp::WebP::from_bytes(data.clone().into()) {
        Ok(mut p) => {
            if let Some(e) = exif {
                p.set_exif(Some(e.into()));
            }
            if let Some(i) = icc {
                p.set_icc_profile(Some(i.into()));
            }
            let mut v = Vec::new();
            if p.encoder().write_to(&mut v).is_ok() { v } else { data }
        }
        Err(_) => data,
    }
}

/// Overwrites an existing original with new contents while keeping everything
/// about the file: its creation, modification and access dates, its attributes
/// (read-only, hidden, archive…), its permissions and other Windows file data
/// (Windows ReplaceFile). The new contents are written to a temporary file
/// first, so an interrupted write never damages the original. A file that does
/// not exist yet is simply written.
pub fn replace_keeping_attributes(path: &Path, data: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let Ok(before) = std::fs::metadata(path) else { return write_atomic(path, data) };
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}.new", std::process::id()));
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| format!("Cannot write {}: {e}", tmp.display()))?;
        f.write_all(data).map_err(|e| format!("Write failed: {e}"))?;
        f.sync_all().ok();
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::*;
        let w = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain(std::iter::once(0)).collect() };
        let (wp, wt) = (w(path), w(&tmp));
        unsafe {
            let attrs = GetFileAttributesW(wp.as_ptr());
            let had = attrs != INVALID_FILE_ATTRIBUTES;
            // A read-only original is unlocked for the swap; its attributes come back after.
            if had && attrs & FILE_ATTRIBUTE_READONLY != 0 {
                SetFileAttributesW(wp.as_ptr(), attrs & !FILE_ATTRIBUTE_READONLY);
            }
            let swapped = ReplaceFileW(wp.as_ptr(), wt.as_ptr(), std::ptr::null(), REPLACEFILE_IGNORE_MERGE_ERRORS | REPLACEFILE_IGNORE_ACL_ERRORS, std::ptr::null(), std::ptr::null()) != 0;
            if !swapped {
                if let Err(e) = std::fs::rename(&tmp, path) {
                    let _ = std::fs::remove_file(&tmp);
                    if had {
                        SetFileAttributesW(wp.as_ptr(), attrs);
                    }
                    return Err(format!("Cannot save {}: {e}", path.display()));
                }
            }
            copy_times(&before, path);
            if had {
                SetFileAttributesW(wp.as_ptr(), attrs);
            }
        }
    }
    #[cfg(not(windows))]
    {
        if let Err(e) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("Cannot save {}: {e}", path.display()));
        }
        copy_times(&before, path);
    }
    Ok(())
}

/// Gives `dst` the creation (Windows), modification and access dates in `m`.
pub fn copy_times(m: &std::fs::Metadata, dst: &Path) {
    let mut t = std::fs::FileTimes::new();
    if let Ok(v) = m.modified() {
        t = t.set_modified(v);
    }
    if let Ok(v) = m.accessed() {
        t = t.set_accessed(v);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTimesExt;
        if let Ok(v) = m.created() {
            t = t.set_created(v);
        }
    }
    if let Ok(f) = std::fs::OpenOptions::new().write(true).open(dst) {
        let _ = f.set_times(t);
    }
}

/// Writes bytes safely: to a temporary file in the same folder, flushed, then renamed
/// over the destination. An interrupted write never leaves a half-written target.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| format!("Cannot create folder {}: {e}", dir.display()))?;
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| format!("Cannot write {}: {e}", tmp.display()))?;
        f.write_all(data).map_err(|e| format!("Write failed: {e}"))?;
        f.sync_all().ok();
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Cannot save {}: {e}", path.display())
    })
}

/// Returns a path that does not exist yet: "name.ext", "name (1).ext", ...
pub fn unique_path(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let dir = path.parent().unwrap_or(Path::new("."));
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = path.extension().map(|s| s.to_string_lossy().to_string());
    for i in 1..100000 {
        let name = match &ext {
            Some(e) => format!("{stem} ({i}).{e}"),
            None => format!("{stem} ({i})"),
        };
        let p = dir.join(name);
        if !p.exists() {
            return p;
        }
    }
    path.to_path_buf()
}

// ---------------------------------------------------------------------------
// Resizing
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    Lanczos,
    Bicubic,
    Bilinear,
    Nearest,
}

impl Filter {
    pub const ALL: [Filter; 4] = [Filter::Lanczos, Filter::Bicubic, Filter::Bilinear, Filter::Nearest];
    pub fn label(self) -> &'static str {
        match self {
            Filter::Lanczos => "Lanczos (best quality)",
            Filter::Bicubic => "Bicubic",
            Filter::Bilinear => "Bilinear (fastest smooth)",
            Filter::Nearest => "Nearest neighbour (pixel art)",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SizeMode {
    /// Fit inside W x H, keep aspect ratio, never crop.
    Fit,
    /// Fill W x H exactly, keep aspect ratio, crop the overflow (centered).
    Fill,
    /// Exactly W x H, aspect ratio may change.
    Stretch,
    /// Given width, height follows the aspect ratio.
    Width,
    /// Given height, width follows the aspect ratio.
    Height,
    /// A percentage of the original size.
    Percent,
    /// The longest side becomes W.
    LongEdge,
}

impl SizeMode {
    pub const ALL: [SizeMode; 7] = [
        SizeMode::Fit,
        SizeMode::Fill,
        SizeMode::Stretch,
        SizeMode::Width,
        SizeMode::Height,
        SizeMode::Percent,
        SizeMode::LongEdge,
    ];
    pub fn label(self) -> &'static str {
        match self {
            SizeMode::Fit => "Fit within (keep ratio, no crop)",
            SizeMode::Fill => "Fill and crop to exact size",
            SizeMode::Stretch => "Exact size (ignore ratio)",
            SizeMode::Width => "Set width (auto height)",
            SizeMode::Height => "Set height (auto width)",
            SizeMode::Percent => "Percentage of original",
            SizeMode::LongEdge => "Longest side",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct ResizeSpec {
    pub mode: SizeMode,
    pub width: u32,
    pub height: u32,
    pub percent: f32,
    /// Do not enlarge pictures already smaller than the target.
    pub no_enlarge: bool,
    /// For portrait pictures, swap the target width and height (landscape presets).
    pub match_orientation: bool,
    pub filter: Filter,
    /// Sharpening after resize, 0 = off, 100 = strong.
    pub sharpen: f32,
}

impl Default for ResizeSpec {
    fn default() -> Self {
        Self {
            mode: SizeMode::Fit,
            width: 1920,
            height: 1080,
            percent: 50.0,
            no_enlarge: true,
            match_orientation: true,
            filter: Filter::Lanczos,
            sharpen: 0.0,
        }
    }
}

/// Planned output: final size and the source crop (x, y, w, h) in source pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResizePlan {
    pub width: u32,
    pub height: u32,
    pub crop: Option<(f64, f64, f64, f64)>,
}

impl ResizeSpec {
    pub fn plan(&self, sw: u32, sh: u32) -> ResizePlan {
        let (sw_f, sh_f) = (sw.max(1) as f64, sh.max(1) as f64);
        let (mut tw, mut th) = (self.width.max(1) as f64, self.height.max(1) as f64);
        if self.match_orientation
            && matches!(self.mode, SizeMode::Fit | SizeMode::Fill | SizeMode::Stretch)
            && ((sh_f > sw_f) != (th > tw))
            && (tw - th).abs() > 0.5
        {
            std::mem::swap(&mut tw, &mut th);
        }
        let mut crop = None;
        let (w, h) = match self.mode {
            SizeMode::Fit => {
                let s = (tw / sw_f).min(th / sh_f);
                let s = if self.no_enlarge { s.min(1.0) } else { s };
                (sw_f * s, sh_f * s)
            }
            SizeMode::Fill => {
                if self.no_enlarge && (tw > sw_f || th > sh_f) {
                    // Shrink the target box proportionally so it fits the source.
                    let k = (sw_f / tw).min(sh_f / th);
                    tw *= k;
                    th *= k;
                }
                let target_ratio = tw / th;
                let src_ratio = sw_f / sh_f;
                let (cw, ch) = if src_ratio > target_ratio {
                    (sh_f * target_ratio, sh_f)
                } else {
                    (sw_f, sw_f / target_ratio)
                };
                crop = Some(((sw_f - cw) / 2.0, (sh_f - ch) / 2.0, cw, ch));
                (tw, th)
            }
            SizeMode::Stretch => {
                if self.no_enlarge {
                    (tw.min(sw_f), th.min(sh_f))
                } else {
                    (tw, th)
                }
            }
            SizeMode::Width => {
                let w = if self.no_enlarge { tw.min(sw_f) } else { tw };
                (w, sh_f * w / sw_f)
            }
            SizeMode::Height => {
                let h = if self.no_enlarge { th.min(sh_f) } else { th };
                (sw_f * h / sh_f, h)
            }
            SizeMode::Percent => {
                let p = (self.percent as f64 / 100.0).max(0.001);
                let p = if self.no_enlarge { p.min(1.0) } else { p };
                (sw_f * p, sh_f * p)
            }
            SizeMode::LongEdge => {
                let long = sw_f.max(sh_f);
                let s = tw / long;
                let s = if self.no_enlarge { s.min(1.0) } else { s };
                (sw_f * s, sh_f * s)
            }
        };
        ResizePlan {
            width: (w.round() as u32).clamp(1, 65000),
            height: (h.round() as u32).clamp(1, 65000),
            crop,
        }
    }

    pub fn describe(&self) -> String {
        match self.mode {
            SizeMode::Percent => format!("{}%", self.percent),
            SizeMode::Width => format!("width {}", self.width),
            SizeMode::Height => format!("height {}", self.height),
            SizeMode::LongEdge => format!("long side {}", self.width),
            _ => format!("{} x {}", self.width, self.height),
        }
    }
}

pub fn resize_rgba(img: &RgbaImage, w: u32, h: u32, crop: Option<(f64, f64, f64, f64)>, filter: Filter) -> RgbaImage {
    use fast_image_resize as fr;
    let (sw, sh) = img.dimensions();
    if crop.is_none() && sw == w && sh == h {
        return img.clone();
    }
    let src = match fr::images::ImageRef::new(sw, sh, img.as_raw(), fr::PixelType::U8x4) {
        Ok(s) => s,
        Err(_) => return image::imageops::resize(img, w, h, image::imageops::FilterType::Lanczos3),
    };
    let mut dst = fr::images::Image::new(w, h, fr::PixelType::U8x4);
    let alg = match filter {
        Filter::Lanczos => fr::ResizeAlg::Convolution(fr::FilterType::Lanczos3),
        Filter::Bicubic => fr::ResizeAlg::Convolution(fr::FilterType::CatmullRom),
        Filter::Bilinear => fr::ResizeAlg::Convolution(fr::FilterType::Bilinear),
        Filter::Nearest => fr::ResizeAlg::Nearest,
    };
    let mut opts = fr::ResizeOptions::new().resize_alg(alg);
    if let Some((x, y, cw, ch)) = crop {
        opts = opts.crop(x, y, cw, ch);
    }
    let mut resizer = fr::Resizer::new();
    if resizer.resize(&src, &mut dst, &opts).is_err() {
        return image::imageops::resize(img, w, h, image::imageops::FilterType::Lanczos3);
    }
    RgbaImage::from_raw(w, h, dst.into_vec()).unwrap_or_else(|| RgbaImage::new(w, h))
}

/// Unsharp mask. `amount` 0..100.
pub fn sharpen(img: &mut RgbaImage, amount: f32) {
    if amount <= 0.0 {
        return;
    }
    let k = amount / 100.0 * 1.6;
    let blurred = image::imageops::blur(img, 1.0);
    for (p, b) in img.as_mut().chunks_exact_mut(4).zip(blurred.as_raw().chunks_exact(4)) {
        for c in 0..3 {
            let v = p[c] as f32 + k * (p[c] as f32 - b[c] as f32);
            p[c] = v.round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// Edge-aware sharpening ("Sharpness"): strengthens real edges and details but
/// leaves flat areas and fine noise alone. `amount` 0..100.
pub fn sharpen_smart(img: &mut RgbaImage, amount: f32) {
    if amount <= 0.0 {
        return;
    }
    let k = amount / 100.0 * 2.2;
    let blurred = image::imageops::blur(img, 1.2);
    for (p, b) in img.as_mut().chunks_exact_mut(4).zip(blurred.as_raw().chunks_exact(4)) {
        let dl = (0.299 * (p[0] as f32 - b[0] as f32) + 0.587 * (p[1] as f32 - b[1] as f32) + 0.114 * (p[2] as f32 - b[2] as f32)).abs();
        // Below ~2 levels it is noise; full strength from ~14 levels of local contrast.
        let t = ((dl - 2.0) / 12.0).clamp(0.0, 1.0);
        let w = t * t * (3.0 - 2.0 * t);
        for c in 0..3 {
            let v = p[c] as f32 + k * w * (p[c] as f32 - b[c] as f32);
            p[c] = v.round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// Enhanced upscaling, computed entirely on this computer (no online service):
/// enlarges in steps of at most 2× with Lanczos and restores edge detail after
/// each step. `factor` > 1, `detail` 0..100.
pub fn upscale_enhanced(img: &RgbaImage, factor: f32, detail: f32) -> RgbaImage {
    let (w, h) = img.dimensions();
    let factor = factor.clamp(1.0, 8.0);
    let tw = ((w as f32 * factor).round() as u32).clamp(1, 65000);
    let th = ((h as f32 * factor).round() as u32).clamp(1, 65000);
    upscale_to(img, tw, th, detail)
}

/// Enlarges to exactly `tw` × `th` with the stepwise detail-preserving method.
pub fn upscale_to(img: &RgbaImage, tw: u32, th: u32, detail: f32) -> RgbaImage {
    let mut cur = img.clone();
    let steps = ((tw as f32 / img.width().max(1) as f32).max(th as f32 / img.height().max(1) as f32)).log2().ceil().max(1.0) as u32;
    let per_step = detail / steps as f32;
    for _ in 0..8 {
        if cur.width() >= tw && cur.height() >= th {
            break;
        }
        let s = (tw as f32 / cur.width() as f32).min(2.0);
        let (nw, nh) = if s < 2.0 { (tw, th) } else { ((cur.width() * 2).min(tw), (cur.height() * 2).min(th)) };
        cur = resize_rgba(&cur, nw, nh, None, Filter::Lanczos);
        sharpen_smart(&mut cur, per_step.max(detail * 0.35));
    }
    if cur.width() != tw || cur.height() != th {
        cur = resize_rgba(&cur, tw, th, None, Filter::Lanczos);
    }
    cur
}

pub fn apply_resize(img: &RgbaImage, spec: &ResizeSpec) -> RgbaImage {
    let plan = spec.plan(img.width(), img.height());
    let mut out = resize_rgba(img, plan.width, plan.height, plan.crop, spec.filter);
    sharpen(&mut out, spec.sharpen);
    out
}

/// Fast thumbnail scaling (bilinear) to fit within `max` x `max`.
pub fn fit_thumbnail(img: &RgbaImage, max: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    if w <= max && h <= max {
        return img.clone();
    }
    let s = (max as f32 / w as f32).min(max as f32 / h as f32);
    let (tw, th) = (((w as f32 * s).round() as u32).max(1), ((h as f32 * s).round() as u32).max(1));
    resize_rgba(img, tw, th, None, Filter::Bilinear)
}

/// Builds a thumbnail quickly, using embedded previews when present.
/// Large pictures decoded at the same time for thumbnails and previews. Each one
/// briefly needs its full size in memory (a 24 MP photo ≈ 100–170 MB), so four
/// thumbnail workers on a folder of big photos used to take over a gigabyte.
const HEAVY_DECODES_AT_ONCE: usize = 2;
static HEAVY: (std::sync::Mutex<usize>, std::sync::Condvar) = (std::sync::Mutex::new(0), std::sync::Condvar::new());

/// Holds one of the large-decode places while alive.
struct HeavySlot;

impl HeavySlot {
    fn take() -> HeavySlot {
        let (m, cv) = &HEAVY;
        let mut n = m.lock().unwrap_or_else(|e| e.into_inner());
        while *n >= HEAVY_DECODES_AT_ONCE {
            n = cv.wait(n).unwrap_or_else(|e| e.into_inner());
        }
        *n += 1;
        HeavySlot
    }
}

impl Drop for HeavySlot {
    fn drop(&mut self) {
        let (m, cv) = &HEAVY;
        let mut n = m.lock().unwrap_or_else(|e| e.into_inner());
        *n = n.saturating_sub(1);
        cv.notify_one();
    }
}

/// Is this picture big enough to count as a large decode (over 8 megapixels;
/// unknown size: over 4 MB on disk)?
fn is_heavy(bytes: &[u8]) -> bool {
    match image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok()) {
        Some((w, h)) => w as u64 * h as u64 > 8_000_000,
        None => bytes.len() > 4 * 1024 * 1024,
    }
}

pub fn make_thumbnail(path: &Path, max: u32) -> Result<RgbaImage, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let _slot = if is_heavy(&bytes) { Some(HeavySlot::take()) } else { None };
    if is_project_path(path) {
        return crate::project::read_preview(&bytes).ok_or_else(|| "no preview".to_string());
    }
    if is_heif_bytes(&bytes) {
        if let Ok(Some(t)) = heifer::decode_thumbnail(&bytes) {
            let (w, h) = (t.width, t.height);
            if w >= max / 2 || h >= max / 2 {
                if let Some(img) = RgbaImage::from_raw(w, h, t.to_rgba8()) {
                    return Ok(fit_thumbnail(&img, max));
                }
            }
        }
    } else if crate::formats::is_raw_ext(&ext_of(path)) {
        if let Some(t) = crate::formats::raw_preview(&bytes) {
            if t.width().max(t.height()) >= max / 2 {
                return Ok(fit_thumbnail(&t, max));
            }
        }
    } else if let Some(t) = exif_jpeg_thumbnail(&bytes, max) {
        return Ok(t);
    }
    let d = decode_bytes(&bytes, &ext_of(path), DecodeOptions::default())?;
    Ok(fit_thumbnail(&d.image, max))
}

fn exif_jpeg_thumbnail(bytes: &[u8], max: u32) -> Option<RgbaImage> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let ex = exif::Reader::new().read_from_container(&mut Cursor::new(bytes)).ok()?;
    let off = ex.get_field(exif::Tag::JPEGInterchangeFormat, exif::In::THUMBNAIL)?.value.get_uint(0)? as usize;
    let len = ex.get_field(exif::Tag::JPEGInterchangeFormatLength, exif::In::THUMBNAIL)?.value.get_uint(0)? as usize;
    let buf = ex.buf();
    let data = buf.get(off..off + len)?;
    let img = image::load_from_memory_with_format(data, image::ImageFormat::Jpeg).ok()?;
    if img.width().max(img.height()) < (max * 2 / 3).min(150) {
        return None;
    }
    let orient = ex
        .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .unwrap_or(1) as u8;
    let mut img = img;
    if let Some(o) = image::metadata::Orientation::from_exif(orient) {
        img.apply_orientation(o);
    }
    Some(fit_thumbnail(&img.into_rgba8(), max))
}

/// Rotates by quarter turns clockwise.
pub fn rotate_quarters(img: &RgbaImage, q: u8) -> RgbaImage {
    match q % 4 {
        1 => image::imageops::rotate90(img),
        2 => image::imageops::rotate180(img),
        3 => image::imageops::rotate270(img),
        _ => img.clone(),
    }
}

pub fn human_size(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.2} GB", b / 1024.0 / 1024.0 / 1024.0)
    } else if b >= 1024.0 * 1024.0 {
        format!("{:.1} MB", b / 1024.0 / 1024.0)
    } else if b >= 1024.0 {
        format!("{:.0} KB", b / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

/// Estimates the encoded size by encoding a reduced copy and scaling by pixel count.
pub fn estimate_size(img: &RgbaImage, out_w: u32, out_h: u32, s: &EncodeSettings) -> u64 {
    let target_px = out_w as f64 * out_h as f64;
    let sample_max = 480u32;
    let sample = if out_w.max(out_h) > sample_max {
        let k = sample_max as f64 / out_w.max(out_h) as f64;
        resize_rgba(img, ((out_w as f64 * k) as u32).max(1), ((out_h as f64 * k) as u32).max(1), None, Filter::Bilinear)
    } else {
        resize_rgba(img, out_w.max(1), out_h.max(1), None, Filter::Bilinear)
    };
    if matches!(s.format, OutFormat::Bmp) {
        return 54 + (out_w as u64 * 3 + 3) / 4 * 4 * out_h as u64;
    }
    if matches!(s.format, OutFormat::Tga) {
        return 18 + out_w as u64 * out_h as u64 * 4;
    }
    if matches!(s.format, OutFormat::Dng) {
        // 16-bit linear RGB, lossless JPEG-92: roughly 60% of the raw samples.
        return (out_w as f64 * out_h as f64 * 6.0 * 0.6) as u64 + 40_000;
    }
    let mut s2 = s.clone();
    s2.keep_exif = false;
    s2.keep_icc = false;
    if s2.format == OutFormat::Heic {
        // HEIC encoding is slow; approximate with JPEG at similar quality * 0.55.
        s2.format = OutFormat::Jpeg;
        s2.jpeg_quality = s.heic_quality;
        let n = encode(&sample, &s2, &Metadata::default()).map(|v| v.len()).unwrap_or(0) as f64;
        let k = target_px / (sample.width() as f64 * sample.height() as f64);
        return (n * k * 0.55) as u64;
    }
    let n = encode(&sample, &s2, &Metadata::default()).map(|v| v.len()).unwrap_or(0) as f64;
    let k = target_px / (sample.width() as f64 * sample.height() as f64).max(1.0);
    // Small samples compress a little worse than large images.
    let factor = if k > 1.0 { 0.85 } else { 1.0 };
    (n * k * factor) as u64
}
