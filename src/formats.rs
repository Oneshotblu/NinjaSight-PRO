//! Extra picture formats, all with free (non-commercial-licence) libraries:
//! AVIF (avif-parse + rav1d to read, ravif/rav1e through `image` to write),
//! JPEG 2000 (dicom-toolkit-jpeg2000, read and write), camera RAW (rawler, read;
//! edits are saved as DNG, an open royalty-free raw format), TGA and GIF (image).

use image::{DynamicImage, ImageEncoder, RgbaImage};
use std::io::Cursor;

/// Camera RAW extensions read through rawler.
pub const RAW_EXTS: &[&str] = &[
    "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "orf", "rw2", "raf", "pef", "srw", "erf", "kdc", "dcr",
    "mrw", "3fr", "iiq", "mos", "mef", "rwl", "ari",
];

pub fn is_raw_ext(ext: &str) -> bool {
    RAW_EXTS.contains(&ext)
}

pub fn is_j2k_bytes(b: &[u8]) -> bool {
    b.starts_with(b"\x00\x00\x00\x0C\x6A\x50\x20\x20") || b.starts_with(b"\xFF\x4F\xFF\x51")
}

// ---------------------------------------------------------------------------
// AVIF
// ---------------------------------------------------------------------------

struct Av1Frame {
    w: usize,
    h: usize,
    bpc: u32,
    /// 0 = 4:0:0, 1 = 4:2:0, 2 = 4:2:2, 3 = 4:4:4
    layout: u32,
    mtrx: u32,
    full_range: bool,
    planes: [Vec<u16>; 3],
    plane_w: [usize; 3],
}

fn av1_decode(obu: &[u8]) -> Result<Av1Frame, String> {
    use rav1d::include::dav1d::data::Dav1dData;
    use rav1d::include::dav1d::dav1d::{Dav1dContext, Dav1dSettings};
    use rav1d::include::dav1d::picture::Dav1dPicture;
    use rav1d::src::lib::*;
    use std::ptr::NonNull;
    const EAGAIN: i32 = -11;
    if obu.is_empty() {
        return Err("empty AV1 data".into());
    }
    unsafe {
        let mut s = std::mem::MaybeUninit::<Dav1dSettings>::uninit();
        dav1d_default_settings(NonNull::new(s.as_mut_ptr()).unwrap());
        let mut s = s.assume_init();
        s.max_frame_delay = 1;
        s.n_threads = std::thread::available_parallelism().map(|n| n.get().min(8) as i32).unwrap_or(2);
        let mut ctx: Option<Dav1dContext> = None;
        let r = dav1d_open(NonNull::new(&mut ctx), NonNull::new(&mut s));
        if r.0 != 0 || ctx.is_none() {
            return Err(format!("AV1 decoder could not start ({})", r.0));
        }
        let mut data = Dav1dData::default();
        let p = dav1d_data_create(NonNull::new(&mut data), obu.len());
        if p.is_null() {
            dav1d_close(NonNull::new(&mut ctx));
            return Err("out of memory".into());
        }
        std::ptr::copy_nonoverlapping(obu.as_ptr(), p, obu.len());
        let mut pic = Dav1dPicture::default();
        let mut got = false;
        let mut err = None;
        for _ in 0..10_000 {
            if data.sz > 0 {
                let r = dav1d_send_data(ctx, NonNull::new(&mut data));
                if r.0 != 0 && r.0 != EAGAIN {
                    err = Some(format!("AV1 data rejected ({})", r.0));
                    break;
                }
            }
            let r = dav1d_get_picture(ctx, NonNull::new(&mut pic));
            if r.0 == 0 {
                got = true;
                break;
            }
            if r.0 != EAGAIN {
                err = Some(format!("AV1 decoding failed ({})", r.0));
                break;
            }
        }
        if data.sz > 0 {
            dav1d_data_unref(NonNull::new(&mut data));
        }
        if !got {
            dav1d_close(NonNull::new(&mut ctx));
            return Err(err.unwrap_or_else(|| "no picture in the AV1 data".into()));
        }
        let w = pic.p.w.max(0) as usize;
        let h = pic.p.h.max(0) as usize;
        let bpc = pic.p.bpc.max(8) as u32;
        let layout = pic.p.layout as u32;
        let (mtrx, full_range) = match pic.seq_hdr {
            Some(sh) => {
                let sh = sh.as_ref();
                (sh.mtrx as u32, sh.color_range != 0)
            }
            None => (2, false),
        };
        let (ssx, ssy) = match layout {
            1 => (1, 1),
            2 => (1, 0),
            _ => (0, 0),
        };
        let cw = (w + ssx) >> ssx;
        let ch = (h + ssy) >> ssy;
        let hbd = bpc > 8;
        let read_plane = |idx: usize, pw: usize, ph: usize| -> Vec<u16> {
            let Some(base) = pic.data[idx] else { return Vec::new() };
            let stride = pic.stride[if idx == 0 { 0 } else { 1 }] as isize;
            let mut v = Vec::with_capacity(pw * ph);
            for y in 0..ph {
                let row = (base.as_ptr() as *const u8).offset(stride * y as isize);
                if hbd {
                    let r = row as *const u16;
                    for x in 0..pw {
                        v.push(*r.add(x));
                    }
                } else {
                    for x in 0..pw {
                        v.push(*row.add(x) as u16);
                    }
                }
            }
            v
        };
        let y = read_plane(0, w, h);
        let (u, v) = if layout == 0 { (Vec::new(), Vec::new()) } else { (read_plane(1, cw, ch), read_plane(2, cw, ch)) };
        dav1d_picture_unref(NonNull::new(&mut pic));
        dav1d_close(NonNull::new(&mut ctx));
        Ok(Av1Frame { w, h, bpc, layout, mtrx, full_range, planes: [y, u, v], plane_w: [w, cw, cw] })
    }
}

fn av1_to_rgba(f: &Av1Frame) -> RgbaImage {
    let mut img = RgbaImage::new(f.w as u32, f.h as u32);
    let maxv = ((1u32 << f.bpc) - 1) as f32;
    let s = (1u32 << (f.bpc - 8)) as f32;
    let (kr, kb) = match f.mtrx {
        1 => (0.2126, 0.0722),
        9 | 10 => (0.2627, 0.0593),
        _ => (0.299, 0.114),
    };
    let kg = 1.0 - kr - kb;
    let (ssx, ssy) = match f.layout {
        1 => (1, 1),
        2 => (1, 0),
        _ => (0, 0),
    };
    let raw = img.as_mut();
    for y in 0..f.h {
        for x in 0..f.w {
            let yy = f.planes[0][y * f.plane_w[0] + x] as f32;
            let o = (y * f.w + x) * 4;
            let (r, g, b) = if f.layout == 0 {
                let l = if f.full_range { yy / maxv } else { (yy - 16.0 * s) / (219.0 * s) };
                (l, l, l)
            } else {
                let ci = (y >> ssy) * f.plane_w[1] + (x >> ssx);
                let (u, v) = (f.planes[1][ci] as f32, f.planes[2][ci] as f32);
                if f.mtrx == 0 {
                    // Identity (GBR).
                    (v / maxv, yy / maxv, u / maxv)
                } else {
                    let (l, cb, cr) = if f.full_range {
                        (yy / maxv, (u - 128.0 * s) / maxv, (v - 128.0 * s) / maxv)
                    } else {
                        ((yy - 16.0 * s) / (219.0 * s), (u - 128.0 * s) / (224.0 * s), (v - 128.0 * s) / (224.0 * s))
                    };
                    let r = l + 2.0 * (1.0 - kr) * cr;
                    let b = l + 2.0 * (1.0 - kb) * cb;
                    let g = (l - kr * r - kb * b) / kg;
                    (r, g, b)
                }
            };
            raw[o] = (r.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            raw[o + 1] = (g.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            raw[o + 2] = (b.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            raw[o + 3] = 255;
        }
    }
    img
}

pub fn decode_avif(bytes: &[u8]) -> Result<(RgbaImage, bool), String> {
    let data = avif_parse::read_avif(&mut Cursor::new(bytes)).map_err(|e| format!("This AVIF file cannot be read ({e:?})."))?;
    let frame = av1_decode(&data.primary_item).map_err(|e| format!("This AVIF picture cannot be decoded: {e}"))?;
    let mut img = av1_to_rgba(&frame);
    let mut has_alpha = false;
    if let Some(a) = data.alpha_item.as_ref() {
        if let Ok(af) = av1_decode(a) {
            if af.w == frame.w && af.h == frame.h {
                has_alpha = true;
                let maxv = ((1u32 << af.bpc) - 1) as f32;
                let s = (1u32 << (af.bpc - 8)) as f32;
                for (i, px) in img.pixels_mut().enumerate() {
                    let v = af.planes[0][i] as f32;
                    let a = if af.full_range { v / maxv } else { (v - 16.0 * s) / (219.0 * s) }.clamp(0.0, 1.0);
                    if data.premultiplied_alpha && a > 0.0 {
                        for c in 0..3 {
                            px.0[c] = ((px.0[c] as f32 / a).min(255.0)) as u8;
                        }
                    }
                    px.0[3] = (a * 255.0 + 0.5) as u8;
                }
            }
        }
    }
    Ok((img, has_alpha))
}

pub fn encode_avif(img: &RgbaImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let enc = image::codecs::avif::AvifEncoder::new_with_speed_quality(&mut out, 7, quality.clamp(1, 100));
    enc.write_image(img.as_raw(), img.width(), img.height(), image::ExtendedColorType::Rgba8)
        .map_err(|e| format!("AVIF encoding failed: {e}"))?;
    Ok(out)
}

// ---------------------------------------------------------------------------
// JPEG 2000
// ---------------------------------------------------------------------------

pub fn decode_j2k(bytes: &[u8]) -> Result<(RgbaImage, bool), String> {
    use dicom_toolkit_jpeg2000::{ColorSpace, DecodeSettings, Image};
    let im = Image::new(bytes, &DecodeSettings::default()).map_err(|e| format!("This JPEG 2000 file cannot be read ({e:?})."))?;
    let (w, h) = (im.width(), im.height());
    let alpha = im.has_alpha();
    let base = im.color_space().num_channels() as usize;
    let cmyk = matches!(im.color_space(), ColorSpace::CMYK);
    let n = base + if alpha { 1 } else { 0 };
    let buf = im.decode().map_err(|e| format!("This JPEG 2000 picture cannot be decoded ({e:?})."))?;
    if n == 0 || buf.len() < (w as usize) * (h as usize) * n {
        return Err("This JPEG 2000 picture has an unexpected layout.".into());
    }
    let mut out = RgbaImage::new(w, h);
    for (o, p) in out.as_mut().chunks_exact_mut(4).zip(buf.chunks_exact(n)) {
        let a = if alpha { p[n - 1] } else { 255 };
        let (r, g, b) = match base {
            1 | 2 => (p[0], p[0], p[0]),
            4 if cmyk => {
                let k = 255 - p[3] as u32;
                (((255 - p[0] as u32) * k / 255) as u8, ((255 - p[1] as u32) * k / 255) as u8, ((255 - p[2] as u32) * k / 255) as u8)
            }
            _ => (p[0], p[1], p[2]),
        };
        o.copy_from_slice(&[r, g, b, a]);
    }
    Ok((out, alpha))
}

fn jp2_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(payload.len() + 8);
    v.extend_from_slice(&((payload.len() + 8) as u32).to_be_bytes());
    v.extend_from_slice(kind);
    v.extend_from_slice(payload);
    v
}

/// Lossless JPEG 2000 (reversible 5/3 wavelet). `jp2` wraps the codestream in a
/// JP2 file (.jp2); otherwise a raw codestream (.j2k) is written.
pub fn encode_j2k(img: &RgbaImage, jp2: bool, bg: [u8; 3]) -> Result<Vec<u8>, String> {
    let (w, h) = img.dimensions();
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for p in img.as_raw().chunks_exact(4) {
        let a = p[3] as u32;
        for c in 0..3 {
            rgb.push(((p[c] as u32 * a + bg[c] as u32 * (255 - a) + 127) / 255) as u8);
        }
    }
    let opts = dicom_toolkit_jpeg2000::EncodeOptions::default();
    let cs = dicom_toolkit_jpeg2000::encode(&rgb, w, h, 3, 8, false, &opts).map_err(|e| format!("JPEG 2000 encoding failed: {e}"))?;
    if !jp2 {
        return Ok(cs);
    }
    let mut out = Vec::with_capacity(cs.len() + 128);
    out.extend_from_slice(b"\x00\x00\x00\x0C\x6A\x50\x20\x20\x0D\x0A\x87\x0A");
    let mut ftyp = Vec::new();
    ftyp.extend_from_slice(b"jp2 ");
    ftyp.extend_from_slice(&0u32.to_be_bytes());
    ftyp.extend_from_slice(b"jp2 ");
    out.extend(jp2_box(b"ftyp", &ftyp));
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&3u16.to_be_bytes());
    ihdr.extend_from_slice(&[7, 7, 0, 0]);
    let mut colr = vec![1u8, 0, 0];
    colr.extend_from_slice(&16u32.to_be_bytes());
    let mut jp2h = jp2_box(b"ihdr", &ihdr);
    jp2h.extend(jp2_box(b"colr", &colr));
    out.extend(jp2_box(b"jp2h", &jp2h));
    out.extend(jp2_box(b"jp2c", &cs));
    Ok(out)
}

// ---------------------------------------------------------------------------
// Camera RAW / DNG
// ---------------------------------------------------------------------------

pub fn decode_raw(bytes: &[u8]) -> Result<RgbaImage, String> {
    decode_raw_via(bytes).map(|r| r.0)
}

/// Like `decode_raw`, also saying which way the picture was made (for `--raw-test`): rawler develops it,
/// or the camera's own full-size JPEG is shown (sRAW/mRAW, or rawler cannot read the file).
pub fn decode_raw_via(bytes: &[u8]) -> Result<(RgbaImage, String), String> {
    let why = match std::panic::catch_unwind(|| develop_raw(bytes)) {
        Ok(Ok(r)) => return Ok(r),
        Ok(Err(e)) => e,
        Err(_) => "rawler panicked".to_string(),
    };
    match embedded_jpeg(bytes) {
        Some(img) => Ok((img, format!("embedded JPEG (rawler: {why})"))),
        None => Err("This camera RAW file can't be decoded (format not supported yet).".into()),
    }
}

fn develop_raw(bytes: &[u8]) -> Result<(RgbaImage, String), String> {
    use rawler::decoders::{FormatHint, RawDecodeParams};
    use rawler::rawimage::RawPhotometricInterpretation as Ph;
    let src = rawler::rawsource::RawSource::new_from_slice(bytes);
    let p = RawDecodeParams { image_index: 0 };
    // Headers only (no pixels decoded): size and kind of the raw data.
    let head = rawler::global_loader().decode(&src, &p, true).map_err(|e| e.to_string())?;
    let dec = rawler::get_decoder(&src).map_err(|e| e.to_string())?;
    let orient = raw_orientation(&*dec, &src, &p);
    // sRAW/mRAW (3 colours per pixel, not DNG): rawler 0.8 gets their white balance and black level wrong
    // (green, dark picture), so the camera's own full-size JPEG is shown instead, with the camera's colours.
    // shortcut: any 3-colour non-DNG raw takes this path, narrow it per camera if rawler fixes sRAW.
    if matches!(head.photometric, Ph::LinearRaw) && dec.format_hint() != FormatHint::DNG {
        if let Some(pv) = dec.preview_image(&src, &p).ok().flatten() {
            if pv.width() as u64 * pv.height() as u64 * 2 >= head.width as u64 * head.height as u64 {
                let mut pv = pv;
                pv.apply_orientation(orient);
                return Ok((pv.into_rgba8(), "embedded JPEG (sRAW/mRAW)".into()));
            }
        }
    }
    let raw = rawler::decode(&src, &p).map_err(|e| e.to_string())?;
    let dev = rawler::imgop::develop::RawDevelop::default();
    let inter = dev.develop_intermediate(&raw).map_err(|e| format!("cannot be developed: {e}"))?;
    let mut img = inter.to_dynamic_image().ok_or("The developed RAW picture has an unexpected size.")?;
    img.apply_orientation(orient);
    Ok((img.into_rgba8(), "rawler".into()))
}

/// The camera's Orientation tag (rawler leaves `RawImage::orientation` at Normal).
fn raw_orientation(dec: &dyn rawler::decoders::Decoder, src: &rawler::rawsource::RawSource, p: &rawler::decoders::RawDecodeParams) -> image::metadata::Orientation {
    dec.raw_metadata(src, p)
        .ok()
        .and_then(|m| m.exif.orientation)
        .and_then(|o| image::metadata::Orientation::from_exif(o as u8))
        .unwrap_or(image::metadata::Orientation::NoTransforms)
}

/// The camera's embedded preview (fast thumbnails), when it has one.
pub fn raw_preview(bytes: &[u8]) -> Option<RgbaImage> {
    let via_rawler = || {
        let src = rawler::rawsource::RawSource::new_from_slice(bytes);
        let dec = rawler::get_decoder(&src).ok()?;
        let p = rawler::decoders::RawDecodeParams { image_index: 0 };
        let mut img = dec.preview_image(&src, &p).ok().flatten().or_else(|| dec.thumbnail_image(&src, &p).ok().flatten())?;
        img.apply_orientation(raw_orientation(&*dec, &src, &p));
        Some(img.into_rgba8())
    };
    std::panic::catch_unwind(via_rawler).ok().flatten().or_else(|| embedded_jpeg(bytes))
}

/// What a TIFF-based RAW (CR2, NEF, ARW, ...) holds: its JPEG pictures as (offset, length), IFD0's Orientation and
/// whether it is a DNG.
struct TiffJpegs {
    jpegs: Vec<(usize, usize)>,
    orientation: u32,
    dng: bool,
}

/// Walks the TIFF structure without rawler: IFD0, the IFDs chained after it and the SubIFDs, collecting the
/// strips (StripOffsets/StripByteCounts) and thumbnails (JPEGInterchangeFormat/Length) that may hold a JPEG.
fn tiff_jpegs(b: &[u8]) -> Option<TiffJpegs> {
    let le = match b.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |o: usize| b.get(o..o.checked_add(2)?).map(|s| if le { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) } as u32);
    let u32_at = |o: usize| b.get(o..o.checked_add(4)?).map(|s| if le { u32::from_le_bytes([s[0], s[1], s[2], s[3]]) } else { u32::from_be_bytes([s[0], s[1], s[2], s[3]]) });
    if u16_at(2)? != 42 {
        return None;
    }
    let first = u32_at(4)? as usize;
    let mut out = TiffJpegs { jpegs: Vec::new(), orientation: 1, dng: false };
    let (mut todo, mut seen) = (vec![first], Vec::<usize>::new());
    while let Some(ifd) = todo.pop() {
        // A damaged file may loop or point everywhere: a few IFDs are enough.
        if seen.contains(&ifd) || seen.len() >= 16 {
            continue;
        }
        seen.push(ifd);
        let Some(n) = u16_at(ifd) else { continue };
        let (mut strips, mut counts, mut thumb) = (Vec::new(), Vec::new(), (0usize, 0usize));
        for i in 0..n as usize {
            let e = ifd + 2 + 12 * i;
            let (Some(tag), Some(typ), Some(cnt)) = (u16_at(e), u16_at(e + 2), u32_at(e + 4)) else { break };
            let size = if typ == 3 { 2 } else { 4 };
            let at = if cnt as usize * size <= 4 { e + 8 } else { u32_at(e + 8).unwrap_or(0) as usize };
            let vals: Vec<usize> = (0..cnt.min(65536) as usize).filter_map(|k| if size == 2 { u16_at(at + 2 * k) } else { u32_at(at + 4 * k) }).map(|v| v as usize).collect();
            match tag {
                0x111 => strips = vals,
                0x117 => counts = vals,
                0x201 => thumb.0 = vals.first().copied().unwrap_or(0),
                0x202 => thumb.1 = vals.first().copied().unwrap_or(0),
                0x112 if ifd == first => out.orientation = vals.first().copied().unwrap_or(1) as u32,
                0x14A => todo.extend(vals),
                0xC612 => out.dng = true,
                _ => {}
            }
        }
        out.jpegs.extend(strips.into_iter().zip(counts).chain(std::iter::once(thumb)));
        if let Some(next) = u32_at(ifd + 2 + 12 * n as usize).filter(|&x| x != 0) {
            todo.push(next as usize);
        }
    }
    Some(out)
}

/// The largest picture stored as a JPEG inside a camera RAW (not a DNG), turned upright with the TIFF Orientation
/// tag. Found without rawler, which can fail or panic on a file whose preview is fine.
pub fn embedded_jpeg(bytes: &[u8]) -> Option<RgbaImage> {
    let t = tiff_jpegs(bytes).filter(|t| !t.dng)?;
    let mut found: Vec<&[u8]> = t.jpegs.iter().filter_map(|&(o, l)| bytes.get(o..o.checked_add(l)?)).filter(|j| j.starts_with(&[0xFF, 0xD8])).collect();
    found.sort_by_key(|j| std::cmp::Reverse(j.len()));
    found.into_iter().find_map(|j| {
        let mut img = image::load_from_memory_with_format(j, image::ImageFormat::Jpeg).ok()?;
        img.apply_orientation(image::metadata::Orientation::from_exif(t.orientation as u8).unwrap_or(image::metadata::Orientation::NoTransforms));
        Some(img.into_rgba8())
    })
}

fn srgb_to_linear16(v: u8) -> u16 {
    let c = v as f32 / 255.0;
    let l = if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    (l * 65535.0 + 0.5) as u16
}

/// Saves a picture as a linear-RGB DNG (Adobe's open, royalty-free raw format),
/// readable by raw editors. Used when an edited camera RAW is saved.
pub fn encode_dng(img: &RgbaImage) -> Result<Vec<u8>, String> {
    use rawler::dng::writer::DngWriter;
    use rawler::dng::{DNG_VERSION_V1_4, DngCompression};
    use rawler::formats::tiff::SRational;
    use rawler::imgop::xyz::Illuminant;
    let (w, h) = img.dimensions();
    let lut: Vec<u16> = (0..=255u8).map(srgb_to_linear16).collect();
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for p in img.as_raw().chunks_exact(4) {
        data.extend_from_slice(&[lut[p[0] as usize], lut[p[1] as usize], lut[p[2] as usize]]);
    }
    let mut cur = Cursor::new(Vec::new());
    {
        let mut wr = DngWriter::new(&mut cur, DNG_VERSION_V1_4).map_err(|e| format!("DNG: {e}"))?;
        // XYZ (D65) -> linear sRGB.
        let m = [3.2406f32, -1.5372, -0.4986, -0.9689, 1.8758, 0.0415, 0.0557, -0.2040, 1.0570];
        let mr: Vec<SRational> = m.iter().map(|v| SRational { n: (v * 10000.0).round() as i32, d: 10000 }).collect();
        wr.color_matrix(1, Illuminant::D65, &mr);
        let thumb = DynamicImage::ImageRgba8(img.clone());
        wr.thumbnail(&thumb).map_err(|e| format!("DNG: {e}"))?;
        let mut sf = wr.subframe(0);
        sf.rgb_image_u16(&data, w as usize, h as usize, DngCompression::Lossless, 1).map_err(|e| format!("DNG: {e}"))?;
        sf.finalize().map_err(|e| format!("DNG: {e}"))?;
        wr.close().map_err(|e| format!("DNG: {e}"))?;
    }
    Ok(cur.into_inner())
}

// ---------------------------------------------------------------------------
// TGA / GIF
// ---------------------------------------------------------------------------

pub fn encode_tga(img: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    image::codecs::tga::TgaEncoder::new(&mut out)
        .encode(img.as_raw(), img.width(), img.height(), image::ExtendedColorType::Rgba8)
        .map_err(|e| format!("TGA encoding failed: {e}"))?;
    Ok(out)
}

pub fn encode_gif(img: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut enc = image::codecs::gif::GifEncoder::new_with_speed(&mut out, 10);
        enc.encode(img.as_raw(), img.width(), img.height(), image::ExtendedColorType::Rgba8)
            .map_err(|e| format!("GIF encoding failed: {e}"))?;
    }
    Ok(out)
}
