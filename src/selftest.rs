//! `--selftest <folder>`: generates sample pictures in every supported format
//! (including HEIC) and runs the main workflows end to end without the UI:
//! decoding, EXIF orientation, thumbnails, batch resizing/conversion, project
//! save/reopen/edit, project resize, flattened export and PDF export.

use crate::annot::*;
use crate::batch::{self, QueueItem};
use crate::doc::Document;
use crate::imaging::{self, EncodeSettings, Metadata, OutFormat};
use crate::settings::{BatchSettings, OutputMode};
use image::{Rgba, RgbaImage};
use std::path::Path;

fn sample(w: u32, h: u32, seed: u32) -> RgbaImage {
    let mut img = RgbaImage::new(w, h);
    for (x, y, p) in img.enumerate_pixels_mut() {
        let fx = x as f32 / w as f32;
        let fy = y as f32 / h as f32;
        let r = (40.0 + 180.0 * fx) as u8;
        let g = (60.0 + 120.0 * fy) as u8;
        let b = (120 + (seed * 37) % 120) as u8;
        *p = Rgba([r, g, b, 255]);
    }
    // A bright "up" marker in the top-left quarter so orientation can be checked.
    for y in h / 10..h / 4 {
        for x in w / 10..w / 4 {
            img.put_pixel(x, y, Rgba([255, 255, 255, 255]));
        }
    }
    img
}

fn exif_with_orientation(o: u16) -> Vec<u8> {
    let mut v = b"II*\0".to_vec();
    v.extend_from_slice(&8u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&0x0112u16.to_le_bytes());
    v.extend_from_slice(&3u16.to_le_bytes());
    v.extend_from_slice(&1u32.to_le_bytes());
    v.extend_from_slice(&o.to_le_bytes());
    v.extend_from_slice(&[0, 0]);
    v.extend_from_slice(&0u32.to_le_bytes());
    v
}

struct T {
    pass: usize,
    fail: usize,
}

impl T {
    fn check(&mut self, name: &str, ok: bool, detail: String) {
        if ok {
            self.pass += 1;
            println!("PASS  {name}  {detail}");
        } else {
            self.fail += 1;
            println!("FAIL  {name}  {detail}");
        }
    }
}

pub fn run(dir: &Path) -> i32 {
    let mut t = T { pass: 0, fail: 0 };
    let src = dir.join("samples");
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(&src).unwrap();
    let img = sample(1600, 1200, 1);

    // 1. Write samples in every format.
    let formats = [
        ("photo_a.jpg", OutFormat::Jpeg),
        ("photo_b.png", OutFormat::Png),
        ("photo_c.webp", OutFormat::Webp),
        ("photo_d.bmp", OutFormat::Bmp),
        ("photo_e.tif", OutFormat::Tiff),
        ("photo_f.heic", OutFormat::Heic),
        ("photo_h.avif", OutFormat::Avif),
        ("photo_i.tga", OutFormat::Tga),
        ("photo_j.jp2", OutFormat::Jp2),
        ("photo_k.gif", OutFormat::Gif),
        ("photo_l.dng", OutFormat::Dng),
    ];
    for (name, fmt) in formats {
        let s = EncodeSettings { format: fmt, ..Default::default() };
        let start = std::time::Instant::now();
        let r = imaging::encode(&img, &s, &Metadata::default()).and_then(|b| imaging::write_atomic(&src.join(name), &b));
        t.check(&format!("write {name}"), r.is_ok(), format!("{:?} {} ms", r.err(), start.elapsed().as_millis()));
    }
    // Camera RAW: a grey ramp saved as DNG by our own writer must develop back neutral and as bright as it was
    // (no green cast, no darkening); a DNG is never replaced by its small embedded thumbnail.
    {
        let mut grey = RgbaImage::new(64, 48);
        for (x, _, p) in grey.enumerate_pixels_mut() {
            *p = Rgba([(x * 4) as u8, (x * 4) as u8, (x * 4) as u8, 255]);
        }
        let back = crate::formats::encode_dng(&grey).and_then(|b| crate::formats::decode_raw(&b));
        let ok = back.as_ref().map(|b| b.dimensions() == (64, 48) && b.enumerate_pixels().all(|(x, _, p)| p[0].abs_diff(p[1]) <= 2 && p[1].abs_diff(p[2]) <= 2 && p[1].abs_diff((x * 4) as u8) <= 4)).unwrap_or(false);
        t.check("camera RAW: a grey ramp written as DNG develops back neutral and with the same brightness", ok, format!("{:?}", back.as_ref().map(|b| (b.get_pixel(32, 10).0, b.get_pixel(10, 10).0)).map_err(|e| e.clone())));
    }
    // Camera RAW previews: a synthetic CR2-like TIFF (IFD0 = full-size JPEG strip + Orientation 6, IFD1 = small JPEG
    // thumbnail, IFD2 = a big lossless-JPEG "raw" strip that cannot be shown). The largest showable picture is found
    // without rawler and turned upright, and the file opens through it when rawler cannot read it.
    {
        let jpeg = |w: u32, h: u32| {
            let mut v = Vec::new();
            let im = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(w, h, image::Rgb([200, 60, 30])));
            im.write_to(&mut std::io::Cursor::new(&mut v), image::ImageFormat::Jpeg).unwrap();
            v
        };
        let (big, small) = (jpeg(32, 16), jpeg(8, 4));
        let mut lossless = vec![0xFF, 0xD8, 0xFF, 0xC3, 0, 8, 14, 0, 4, 0, 4, 1, 0xFF, 0xD9];
        lossless.resize(big.len() + 500, 0);
        // IFD0 (4 entries) at 8, IFD1 (2 entries) at 62, IFD2 (2 entries) at 92, then the three pictures.
        let (o_big, o_small) = (122u32, 122 + big.len() as u32);
        let o_raw = o_small + small.len() as u32;
        let mut tf = vec![b'I', b'I', 42, 0, 8, 0, 0, 0];
        let mut ifd = |entries: &[(u16, u16, u32)], next: u32| {
            tf.extend((entries.len() as u16).to_le_bytes());
            for &(tag, typ, val) in entries {
                tf.extend(tag.to_le_bytes());
                tf.extend(typ.to_le_bytes());
                tf.extend(1u32.to_le_bytes());
                tf.extend(val.to_le_bytes());
            }
            tf.extend(next.to_le_bytes());
        };
        ifd(&[(0x103, 3, 6), (0x111, 4, o_big), (0x112, 3, 6), (0x117, 4, big.len() as u32)], 62);
        ifd(&[(0x201, 4, o_small), (0x202, 4, small.len() as u32)], 92);
        ifd(&[(0x111, 4, o_raw), (0x117, 4, lossless.len() as u32)], 0);
        tf.extend(&big);
        tf.extend(&small);
        tf.extend(&lossless);
        let found = crate::formats::embedded_jpeg(&tf);
        t.check("camera RAW preview: the largest showable JPEG in the TIFF is found and turned upright (Orientation 6: 32x16 -> 16x32)", found.as_ref().map(|i| i.dimensions() == (16, 32)).unwrap_or(false), format!("{:?}", found.map(|i| i.dimensions())));
        let opened = crate::formats::decode_raw_via(&tf);
        t.check("camera RAW that rawler cannot read opens through its embedded JPEG", opened.as_ref().map(|(i, how)| i.dimensions() == (16, 32) && how.starts_with("embedded JPEG")).unwrap_or(false), format!("{:?}", opened.map(|(i, how)| (i.dimensions(), how))));
        t.check("camera RAW preview: a file that is not a TIFF has none, and the error is the short friendly one", crate::formats::embedded_jpeg(b"not a picture").is_none() && crate::formats::decode_raw(b"not a picture").err().map(|e| e.contains("can't be decoded") && !e.contains("github")).unwrap_or(false), String::new());
    }
    // Updates: reading the release list and comparing versions.
    {
        let (parsed, cmp, short) = crate::updates::selftest_parse();
        t.check("update check reads the version from the installer name (tag Alba)", parsed, String::new());
        t.check("update check compares versions (1.2.10 > 1.2.9)", cmp && short, String::new());
        t.check("version shown on the start screen and Settings is the package version", crate::updates::version_label() == format!("Version {}", env!("CARGO_PKG_VERSION")), crate::updates::version_label());
        t.check("forced update check ignores the interval, automatic waits for it", crate::updates::should_check(0.0, 100.0, true) && !crate::updates::should_check(0.0, 100.0, false) && crate::updates::should_check(100.0, 100.0, false), String::new());
        // "What's new" of the setup: the README sections after the installed version.
        let new = crate::updates::whats_new_since("1.2.20");
        let vers: Vec<String> = new.iter().map(|(v, _)| v.clone()).collect();
        let wanted = ["1.2.21", "1.2.22", "1.2.23"].iter().all(|w| vers.iter().any(|v| v.as_str() == *w));
        let newer_only = vers.iter().all(|v| crate::updates::version_in(v).map(|v| crate::updates::newer(&v, &[1, 2, 20])).unwrap_or(false));
        let descending = vers.windows(2).all(|w| crate::updates::version_in(&w[0]).zip(crate::updates::version_in(&w[1])).map(|(a, b)| crate::updates::newer(&a, &b)).unwrap_or(false));
        t.check("what's new shows the versions after the installed one, newest first", wanted && newer_only && descending && !vers.is_empty(), format!("{vers:?}"));
        // Versions are compared as numbers (1.3.10 > 1.3.9), also in the installer name and in the CHANGELOG.
        let (v10, v9) = (crate::updates::version_in("NinjaSightPro-Setup-1.3.10.exe"), crate::updates::version_in("v1.3.9"));
        let num = v10.as_deref().zip(v9.as_deref()).map(|(a, b)| a == [1, 3, 10] && crate::updates::newer(a, b) && !crate::updates::newer(b, a)).unwrap_or(false);
        let since9 = crate::updates::whats_new_since("1.3.9");
        t.check(
            "update check: 1.3.10 is newer than 1.3.9 (numbers, not text), and what's new since 1.3.9 starts with 1.3.10",
            num && since9.last().map(|(v, items)| v == "1.3.10" && !items.is_empty()).unwrap_or(false) && !since9.iter().any(|(v, _)| v == "1.3.9"),
            format!("{since9:?}"),
        );
        t.check("what's new is empty for this version", crate::updates::whats_new_since(env!("CARGO_PKG_VERSION")).is_empty(), String::new());
        match crate::updates::selftest_online() {
            Some(r) => t.check("update check reads the real GitHub release list", r.as_ref().map(|r| !r.version.is_empty() && r.asset_url.starts_with("https://")).unwrap_or(false), format!("{:?}", r.map(|r| (r.version, r.asset_name)))),
            None => println!("SKIP  online update check: no internet"),
        }
        if let Some(r) = crate::updates::selftest_download(dir) {
            t.check("update download: the real installer arrives complete", r.is_ok(), format!("{r:?}"));
        }
    }
    // Printing: two pages (fit and fill) to "Microsoft Print to PDF" when installed.
    {
        let out = dir.join("print-test.pdf");
        match crate::print::selftest_pdf(img.clone(), &out) {
            Some(r) => {
                let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
                t.check("print to a Windows printer (Microsoft Print to PDF, 5 pictures at 4 per page = 2 pages)", r.as_ref().map(|n| *n == 2).unwrap_or(false) && size > 10_000, format!("{r:?}, {size} bytes"));
            }
            None => println!("SKIP  print test: Microsoft Print to PDF is not installed"),
        }
        let info = crate::print::PageInfo { w: 210.0, h: 297.0, off_x: 4.0, off_y: 4.0, pw: 202.0, ph: 289.0 };
        for n in crate::print::PER_PAGE {
            let l = crate::print::Layout { per_page: n, margin_mm: 8.0, gap_mm: 4.0, caption: true, placement: crate::print::Placement::Fit, auto_rotate: true };
            let c = crate::print::cells(&info, &l);
            let inside = c.iter().all(|(f, cap)| f.0 >= 8.0 && f.1 >= 8.0 && f.0 + f.2 <= 202.01 && cap.map(|k| k.1 + k.3 <= 289.01).unwrap_or(false));
            t.check(&format!("print layout: {n} frame(s) per page inside the margins"), c.len() == n && inside, format!("{} frames", c.len()));
        }
        let ((dx, dy, dw, dh), _) = crate::print::place(4000.0, 3000.0, 2000.0, 2000.0, false);
        t.check("print fit keeps the proportions, centred", (dw - 2000.0).abs() < 0.5 && (dh - 1500.0).abs() < 0.5 && dx.abs() < 0.5 && (dy - 250.0).abs() < 0.5, format!("{dx} {dy} {dw} {dh}"));
        let (_, (sx, sy, sw, sh)) = crate::print::place(4000.0, 3000.0, 2000.0, 2000.0, true);
        t.check("print fill crops the sides", (sw - 3000.0).abs() < 0.5 && (sh - 3000.0).abs() < 0.5 && (sx - 500.0).abs() < 0.5 && sy.abs() < 0.5, format!("{sx} {sy} {sw} {sh}"));
    }
    // GIF via the image crate.
    let gif = src.join("photo_g.gif");
    let r = image::DynamicImage::ImageRgba8(imaging::fit_thumbnail(&img, 400)).save(&gif);
    t.check("write photo_g.gif", r.is_ok(), String::new());
    // Portrait HEIC with alpha and a JPEG carrying EXIF orientation 6 (rotate 90 cw).
    let portrait = sample(900, 1400, 2);
    let r = imaging::encode(&portrait, &EncodeSettings { format: OutFormat::Heic, ..Default::default() }, &Metadata::default())
        .and_then(|b| imaging::write_atomic(&src.join("portrait.heic"), &b));
    t.check("write portrait.heic", r.is_ok(), format!("{:?}", r.err()));
    let r = imaging::encode(
        &img,
        &EncodeSettings { format: OutFormat::Jpeg, ..Default::default() },
        &Metadata { exif: Some(exif_with_orientation(6)), icc: None, keep_orientation_tag: true, source: None },
    )
    .and_then(|b| imaging::write_atomic(&src.join("rotated_exif6.jpg"), &b));
    t.check("write rotated_exif6.jpg", r.is_ok(), format!("{:?}", r.err()));
    std::fs::write(src.join("broken.heic"), b"\0\0\0\x18ftypheic\0\0\0\0mif1heicgarbage").unwrap();
    std::fs::write(src.join("broken.jpg"), b"\xFF\xD8\xFF\xE0 not really a jpeg").unwrap();

    // 2. Decode everything.
    let mut entries: Vec<_> = std::fs::read_dir(&src).unwrap().flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in &entries {
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let start = std::time::Instant::now();
        let r = imaging::load_path(p);
        let ms = start.elapsed().as_millis();
        if name.starts_with("broken") {
            t.check(&format!("graceful error {name}"), r.is_err(), r.err().unwrap_or_default());
            continue;
        }
        match r {
            Ok((d, _)) => {
                let (w, h) = d.image.dimensions();
                let expect = match name.as_str() {
                    "portrait.heic" => (900, 1400),
                    "rotated_exif6.jpg" => (1200, 1600),
                    "photo_g.gif" => (400, 300),
                    _ => (1600, 1200),
                };
                t.check(&format!("decode {name}"), (w, h) == expect, format!("{} {w}x{h} in {ms} ms", d.format));
                if name == "rotated_exif6.jpg" {
                    // The white marker (top-left in the stored pixels) must now be top-right.
                    let px = d.image.get_pixel(w - w / 6, h / 6).0;
                    t.check("EXIF orientation applied", px[0] > 240 && px[1] > 240, format!("pixel {px:?}"));
                }
            }
            Err(e) => t.check(&format!("decode {name}"), false, e),
        }
    }

    // 3. Thumbnails (HEIC included).
    for p in &entries {
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if name.starts_with("broken") {
            continue;
        }
        let r = imaging::make_thumbnail(p, 256);
        t.check(&format!("thumbnail {name}"), r.as_ref().map(|i| i.width().max(i.height()) <= 256).unwrap_or(false), r.err().unwrap_or_default());
    }

    // 4. Batch: folder with JPG/PNG/WEBP/HEIC -> 800x600 JPEG into an output folder.
    let mut items = Vec::new();
    batch::scan_folder(&src, false, &mut items, &src);
    let items: Vec<QueueItem> = items.into_iter().filter(|i| !i.path.to_string_lossy().contains("broken")).collect();
    let out = dir.join("batch_out");
    let mut bs = BatchSettings::default();
    bs.resize.width = 800;
    bs.resize.height = 600;
    bs.encode.format = OutFormat::Jpeg;
    bs.encode.jpeg_quality = 85;
    bs.output = OutputMode::Folder;
    bs.folder = Some(out.clone());
    bs.pattern = "{name}_{width}".into();
    let before: Vec<(String, u64)> = items.iter().map(|i| (i.path.display().to_string(), std::fs::metadata(&i.path).unwrap().len())).collect();
    let progress = batch::start(items.clone(), bs.clone(), None);
    while !progress.finished.load(std::sync::atomic::Ordering::SeqCst) {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let done = progress.done.load(std::sync::atomic::Ordering::SeqCst);
    t.check("batch processed all", done == items.len(), format!("{done}/{} in {} ms", items.len(), progress.elapsed_ms.load(std::sync::atomic::Ordering::SeqCst)));
    for st in progress.states.lock().unwrap().iter() {
        match st {
            batch::ItemState::Done { output, w, h, .. } => {
                let ok = imaging::load_path(output).map(|(d, _)| d.image.dimensions() == (*w, *h)).unwrap_or(false)
                    && output.extension().unwrap() == "jpg"
                    && (*w <= 800 && *h <= 800);
                t.check(&format!("batch output {}", output.file_name().unwrap().to_string_lossy()), ok, format!("{w}x{h}"));
            }
            other => t.check("batch item", false, format!("{other:?}")),
        }
    }
    let unchanged = before.iter().all(|(p, s)| std::fs::metadata(p).map(|m| m.len() == *s).unwrap_or(false));
    t.check("originals unchanged after batch", unchanged, String::new());
    // HEIC -> PNG, naming suffix in same folder
    let mut bs2 = BatchSettings::default();
    bs2.resize.mode = imaging::SizeMode::Percent;
    bs2.resize.percent = 50.0;
    bs2.encode.format = OutFormat::Png;
    let heic_item = items.iter().find(|i| i.path.extension().unwrap() == "heic").unwrap().clone();
    let r = batch::process_one(&bs2, &heic_item, 0);
    t.check("HEIC -> PNG 50%", matches!(&r, Ok(batch::ItemState::Done { w: 800, h: 600, .. }) | Ok(batch::ItemState::Done { w: 450, h: 700, .. })), format!("{r:?}"));

    // 5. Project workflow (Test C/D/G).
    let heic = src.join("photo_f.heic");
    let (d, bytes) = imaging::load_path(&heic).unwrap();
    let mut doc = Document::from_decoded(Some(heic.clone()), d, bytes);
    let st = Style::default();
    let shapes = vec![
        Shape::Text { rect: R { x: 100.0, y: 100.0, w: 400.0, h: 120.0 }, text: "Inspection note:\ncrack near weld".into() },
        Shape::Arrow { a: P::new(600.0, 600.0), b: P::new(900.0, 400.0), double: false },
        Shape::Arrow { a: P::new(600.0, 700.0), b: P::new(900.0, 800.0), double: true },
        Shape::Rect { rect: R { x: 950.0, y: 300.0, w: 300.0, h: 200.0 } },
        Shape::Ellipse { rect: R { x: 200.0, y: 700.0, w: 300.0, h: 200.0 } },
        Shape::Line { a: P::new(50.0, 1100.0), b: P::new(500.0, 1100.0) },
        Shape::Pen { points: (0..40).map(|i| P::new(1000.0 + i as f32 * 10.0, 900.0 + (i as f32 * 0.3).sin() * 40.0)).collect() },
        Shape::Highlighter { points: vec![P::new(100.0, 400.0), P::new(500.0, 400.0)] },
        Shape::Highlight { rect: R { x: 1200.0, y: 50.0, w: 300.0, h: 100.0 }, mode: HighlightMode::Color },
        Shape::Blur { rect: R { x: 1300.0, y: 600.0, w: 200.0, h: 200.0 }, radius: 12.0 },
        Shape::Pixelate { rect: R { x: 1300.0, y: 850.0, w: 200.0, h: 200.0 }, block: 16.0 },
        Shape::Marker { center: P::new(700.0, 200.0), radius: 30.0, number: 1 },
        Shape::Callout { rect: R { x: 700.0, y: 900.0, w: 300.0, h: 100.0 }, tail: P::new(600.0, 1100.0), text: "Callout".into() },
    ];
    for s in shapes {
        doc.checkpoint();
        let id = doc.alloc_id();
        doc.annotations.push(Annotation::new(id, s, st.clone()));
    }
    // Undo / redo
    let n = doc.annotations.len();
    doc.undo();
    t.check("undo removes last object", doc.annotations.len() == n - 1, String::new());
    doc.redo();
    t.check("redo restores it", doc.annotations.len() == n, String::new());
    doc.annotations[0].rotation = 15.0;
    let pvp = dir.join("project test é.pvp");
    let r = doc.save_project(&pvp);
    t.check("save .pvp (non-ASCII path)", r.is_ok(), format!("{:?}", r.err()));
    let p = crate::project::load(&pvp);
    t.check("reopen .pvp", p.is_ok(), p.as_ref().err().cloned().unwrap_or_default());
    let p = p.unwrap();
    t.check("integrity check clean", p.warnings.is_empty(), format!("{:?}", p.warnings));
    t.check("original image embedded byte-identical", p.original_bytes == std::fs::read(&heic).unwrap(), String::new());
    let mut doc2 = Document::from_project(&pvp, p).unwrap();
    t.check("annotations restored", doc2.annotations == doc.annotations, format!("{} objects", doc2.annotations.len()));
    // Modify, add, save again.
    if let Some(txt) = doc2.annotations[0].text_mut() {
        txt.push_str(" (checked)");
    }
    doc2.annotations[1].translate(P::new(10.0, 10.0));
    let id = doc2.alloc_id();
    doc2.annotations.push(Annotation::new(id, Shape::Rect { rect: R { x: 10.0, y: 10.0, w: 50.0, h: 50.0 } }, st.clone()));
    let r = doc2.save_project(&pvp);
    t.check("save again", r.is_ok(), String::new());
    let doc3 = Document::from_project(&pvp, crate::project::load(&pvp).unwrap()).unwrap();
    t.check("edits persisted & editable", doc3.annotations == doc2.annotations && doc3.annotations[0].text().unwrap().ends_with("(checked)"), String::new());
    // Resize project 50%.
    let mut doc4 = doc3;
    let before_center = doc4.annotations[3].frame().center();
    let r = doc4.resize_project(800, 600, imaging::Filter::Lanczos, 0.0);
    let after_center = doc4.annotations[3].frame().center();
    t.check(
        "resize project scales annotations",
        r.is_ok() && doc4.display.dimensions() == (800, 600) && (after_center.x - before_center.x * 0.5).abs() < 0.01 && (after_center.y - before_center.y * 0.5).abs() < 0.01,
        format!("{before_center:?} -> {after_center:?}"),
    );
    let pvp2 = dir.join("resized.pvp");
    doc4.save_project(&pvp2).unwrap();
    let doc5 = Document::from_project(&pvp2, crate::project::load(&pvp2).unwrap()).unwrap();
    t.check("resized project reopens", doc5.display.dimensions() == (800, 600) && doc5.annotations.len() == doc4.annotations.len(), String::new());
    t.check("source HEIC untouched", std::fs::read(&heic).unwrap() == *doc.original_bytes, String::new());
    // Flattened export at a new resolution.
    let flat = doc5.flatten(400, 300, imaging::Filter::Lanczos, true);
    let r = imaging::encode(&flat, &EncodeSettings { format: OutFormat::Png, ..Default::default() }, &Metadata::default())
        .and_then(|b| imaging::write_atomic(&dir.join("flattened_400.png"), &b));
    t.check("export flattened resized image", r.is_ok() && flat.dimensions() == (400, 300), String::new());
    let full = doc2.flatten(doc2.display.width(), doc2.display.height(), imaging::Filter::Lanczos, true);
    let _ = imaging::encode(&full, &EncodeSettings { format: OutFormat::Png, ..Default::default() }, &Metadata::default())
        .and_then(|b| imaging::write_atomic(&dir.join("flattened_full.png"), &b));
    // PDF
    let imgs = vec![("one".to_string(), flat.clone()), ("two".to_string(), img.clone()), ("three".to_string(), portrait.clone())];
    let r = crate::pdf::write_pdf(
        &dir.join("export.pdf"),
        imgs,
        &crate::pdf::PdfOptions { page: "A4".into(), landscape: None, margin_mm: 10.0, per_page: 2, captions: true, jpeg_quality: 85, title: "Test".into() },
    );
    let pdf_ok = r.is_ok() && std::fs::read(dir.join("export.pdf")).map(|b| b.starts_with(b"%PDF") && b.ends_with(b"%%EOF\n")).unwrap_or(false);
    t.check("PDF export", pdf_ok, format!("{:?}", r.err()));
    // Collage from several pictures in every layout.
    {
        use crate::slides::{CollageOpts, Layout, compose, fill_crop_uv};
        use eframe::egui::pos2;
        let imgs = vec![img.clone(), portrait.clone(), flat.clone()];
        let items: Vec<(f32, Option<eframe::egui::Rect>)> = imgs.iter().map(|i| (i.height() as f32 / i.width() as f32, None)).collect();
        let crops = vec![(pos2(0.5, 0.5), 1.0); imgs.len()];
        for (layout, name) in [(Layout::Grid, "grid"), (Layout::Row, "row"), (Layout::Column, "column"), (Layout::Arranged, "arranged")] {
            let o = CollageOpts { layout, width: 1200, ..Default::default() };
            let c = compose(&imgs, &items, &crops, &o);
            let ok = c.width() == 1200 && c.height() > 100;
            if name == "grid" {
                let _ = c.save(dir.join("collage_grid.png"));
            }
            t.check(&format!("collage {name}"), ok, format!("{}x{}", c.width(), c.height()));
        }
        let r = fill_crop_uv(2.0, 1.0, 1.0, pos2(0.5, 0.5));
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        t.check(
            "fill crop default matches centered crop",
            near(r.min.x, 0.25) && near(r.max.x, 0.75) && near(r.min.y, 0.0) && near(r.max.y, 1.0),
            format!("{r:?}"),
        );
        let r2 = fill_crop_uv(2.0, 1.0, 2.0, pos2(0.5, 0.5));
        t.check(
            "fill crop zoom 2 halves the rect",
            near(r2.width(), r.width() / 2.0) && near(r2.height(), r.height() / 2.0),
            format!("{r2:?}"),
        );
        let r3 = fill_crop_uv(2.0, 1.0, 2.0, pos2(0.0, 0.0));
        t.check(
            "fill crop clamps center to image",
            near(r3.min.x, 0.0) && near(r3.min.y, 0.0) && r3.min.x >= 0.0 && r3.min.y >= 0.0 && r3.max.x <= 1.0 && r3.max.y <= 1.0,
            format!("{r3:?}"),
        );
        let o = CollageOpts { layout: Layout::Grid, width: 1200, ..Default::default() };
        let centered = compose(&imgs, &items, &crops, &o);
        let mut shifted = crops.clone();
        shifted[0] = (pos2(0.0, 0.5), 1.0);
        let moved = compose(&imgs, &items, &shifted, &o);
        t.check(
            "fill crop center changes exported collage",
            moved.dimensions() == centered.dimensions() && moved.as_raw() != centered.as_raw(),
            format!("{:?}", moved.dimensions()),
        );
        // Row/Column: zoom 1 equals the plain fit; zoom 2 changes picture 1's cell only.
        let two = vec![img.clone(), flat.clone()];
        let items2: Vec<(f32, Option<eframe::egui::Rect>)> = two.iter().map(|i| (i.height() as f32 / i.width() as f32, None)).collect();
        for (layout, name) in [(Layout::Row, "row"), (Layout::Column, "column")] {
            let o = CollageOpts { layout, width: 1200, ..Default::default() };
            let g = o.gap as f32;
            // Picture 1's cell, same formulas as the layout: (x0, y0, x1, y1).
            let cell = if layout == Layout::Row {
                let h = (1200.0 - g * 3.0) / items2.iter().map(|i| 1.0 / i.0).sum::<f32>();
                (g, g, g + h / items2[0].0, g + h)
            } else {
                let w = 1200.0 - 2.0 * g;
                (g, g, g + w, g + w * items2[0].0)
            };
            let base = compose(&two, &items2, &[(pos2(0.5, 0.5), 1.0); 2], &o);
            let zoomed = compose(&two, &items2, &[(pos2(0.25, 0.5), 2.0), (pos2(0.5, 0.5), 1.0)], &o);
            let z1 = compose(&two, &items2, &[(pos2(0.25, 0.5), 1.0), (pos2(0.5, 0.5), 1.0)], &o);
            t.check(&format!("collage {name} zoom 1 unchanged"), z1.as_raw() == base.as_raw(), String::new());
            let (mut inside, mut outside) = (false, false);
            for (x, y, p) in base.enumerate_pixels() {
                if zoomed.get_pixel(x, y) != p {
                    let (fx, fy) = (x as f32, y as f32);
                    if fx >= cell.0 - 1.0 && fx <= cell.2 + 1.0 && fy >= cell.1 - 1.0 && fy <= cell.3 + 1.0 {
                        inside = true;
                    } else {
                        outside = true;
                    }
                }
            }
            t.check(
                &format!("collage {name} zoom changes picture 1 cell only"),
                base.dimensions() == zoomed.dimensions() && inside && !outside,
                format!("inside {inside} outside {outside} cell {cell:?}"),
            );
        }
    }
    // Photo corrections (Edit mode).
    {
        use crate::edit::*;
        let id = Adjust::default();
        let luts = id.luts();
        t.check("adjust identity LUT", (0..256).all(|i| luts[0][i] as usize == i && luts[2][i] as usize == i), String::new());
        let mut a = Adjust::default();
        let (b, w) = auto_levels(&img);
        a.black = b;
        a.white = w;
        a.curves[0] = vec![[0.0, 0.0], [0.5, 0.65], [1.0, 1.0]];
        a.temperature = 30.0;
        a.saturation = 20.0;
        let out = a.apply(&img);
        t.check("adjustments change pixels", out.dimensions() == img.dimensions() && out.as_raw() != img.as_raw(), format!("levels {b:?}-{w:?}"));
        t.check("curve passes through points", (eval_curve(&a.curves[0], 0.5) - 0.65).abs() < 1e-4, String::new());
        let wb = auto_wb(&img);
        t.check("auto white balance gains", wb.iter().all(|g| *g > 0.4 && *g < 2.6), format!("{wb:?}"));
        let q = [P::new(100.0, 80.0), P::new(1500.0, 120.0), P::new(1450.0, 1100.0), P::new(150.0, 1150.0)];
        match warp_perspective(&img, q) {
            Ok((wimg, h)) => {
                let m = apply_h(&h, q[2]);
                t.check("perspective warp", wimg.width() > 1000 && (m.x - wimg.width() as f32).abs() < 1.0 && (m.y - wimg.height() as f32).abs() < 1.0, format!("{}x{}", wimg.width(), wimg.height()));
            }
            Err(e) => t.check("perspective warp", false, e),
        }
        let mut d = Document::from_project(&pvp, crate::project::load(&pvp).unwrap()).unwrap();
        let before = d.annotations[3].frame().center();
        let cropped = image::imageops::crop_imm(&*d.display, 100, 50, 800, 600).to_image();
        d.apply_pixel_edit(cropped, Some(&|p: P| P::new(p.x - 100.0, p.y - 50.0)), "Crop");
        let after = d.annotations[3].frame().center();
        t.check("crop moves annotations", d.display.dimensions() == (800, 600) && (after.x - (before.x - 100.0)).abs() < 0.01, String::new());
        let cp = dir.join("cropped.pvp");
        let ok = d.save_project(&cp).is_ok() && Document::from_project(&cp, crate::project::load(&cp).unwrap()).map(|x| x.display.dimensions() == (800, 600)).unwrap_or(false);
        t.check("edited picture saved in project", ok, String::new());
        d.undo();
        t.check("undo crop", d.display.dimensions() == (1600, 1200), String::new());
        // Fine rotation of the crop frame.
        let cr = R { x: 100.0, y: 50.0, w: 800.0, h: 600.0 };
        let plain = image::imageops::crop_imm(&img, 100, 50, 800, 600).to_image();
        let straight = rotated_crop(&img, cr, 0.0);
        t.check("rotated crop at 0° equals the plain crop", straight.dimensions() == (800, 600) && straight.as_raw() == plain.as_raw(), format!("{:?}", straight.dimensions()));
        // A dark line tilted 10° down-right: turning the crop by +10° levels it.
        let mut line = RgbaImage::from_pixel(200, 200, Rgba([250, 250, 250, 255]));
        let (s10, c10) = 10.0f32.to_radians().sin_cos();
        for y in 0..200u32 {
            for x in 0..200u32 {
                let (dx, dy) = (x as f32 + 0.5 - 100.0, y as f32 + 0.5 - 100.0);
                if (dx * s10 - dy * c10).abs() < 1.2 {
                    line.put_pixel(x, y, Rgba([20, 20, 20, 255]));
                }
            }
        }
        let turned = rotated_crop(&line, R { x: 0.0, y: 0.0, w: 200.0, h: 200.0 }, 10.0);
        let best = (0..200).map(|row| (0..200).filter(|x| turned.get_pixel(*x, row).0[0] < 100).count()).max().unwrap_or(0);
        t.check("turning a 10° line by +10° makes it level", best > 160, format!("{best} dark pixels in the fullest row"));
        // A dark dot: the crop's homography must land where the turned crop draws it.
        let mut dots = RgbaImage::from_pixel(200, 200, Rgba([250, 250, 250, 255]));
        let dot = P::new(120.0, 80.0);
        for y in 0..200u32 {
            for x in 0..200u32 {
                if (x as f32 + 0.5 - dot.x).powi(2) + (y as f32 + 0.5 - dot.y).powi(2) <= 9.0 {
                    dots.put_pixel(x, y, Rgba([10, 10, 10, 255]));
                }
            }
        }
        let dr = R { x: 50.0, y: 60.0, w: 100.0, h: 80.0 };
        let q_dot = apply_h(&crop_homography(dr, 30.0), dot);
        let around = rotated_crop(&dots, dr, 30.0);
        let (mut sx, mut sy, mut n) = (0.0f32, 0.0f32, 0.0f32);
        for (x, y, px) in around.enumerate_pixels() {
            if px.0[0] < 128 {
                sx += x as f32 + 0.5;
                sy += y as f32 + 0.5;
                n += 1.0;
            }
        }
        let off = ((sx / n.max(1.0) - q_dot.x).powi(2) + (sy / n.max(1.0) - q_dot.y).powi(2)).sqrt();
        t.check("crop homography matches the turned crop", n > 10.0 && off < 1.0, format!("{off:.2} px apart"));
        // The turn goes from -90° to +90°: a quarter turn gives the whole picture
        // turned, swapped sides and exact corner pixels; 60° stays inside.
        let mut src = RgbaImage::from_pixel(400, 300, Rgba([128, 128, 128, 255]));
        let (tr, br, bl, tl) = (Rgba([250, 10, 10, 255]), Rgba([10, 250, 10, 255]), Rgba([10, 10, 250, 255]), Rgba([250, 250, 10, 255]));
        src.put_pixel(399, 0, tr);
        src.put_pixel(399, 299, br);
        src.put_pixel(0, 299, bl);
        src.put_pixel(0, 0, tl);
        let full = R { x: 0.0, y: 0.0, w: 400.0, h: 300.0 };
        let quarter = |from: f32, to: f32, w: f32, h: f32| {
            let r = crop_frame(R { x: 200.0 - w / 2.0, y: 150.0 - h / 2.0, w, h }, from, to, 400, 300);
            rotated_crop(&src, r, to)
        };
        let cw = quarter(0.0, 90.0, 400.0, 300.0);
        let ccw = quarter(0.0, -90.0, 400.0, 300.0);
        let corners_ok = |img: &RgbaImage, c: [Rgba<u8>; 4]| {
            img.dimensions() == (300, 400) && img.get_pixel(0, 0) == &c[0] && img.get_pixel(299, 0) == &c[1] && img.get_pixel(0, 399) == &c[2] && img.get_pixel(299, 399) == &c[3]
        };
        t.check("crop turned +90° gives the picture 300×400, corners exact", corners_ok(&cw, [tr, br, tl, bl]), format!("{:?}", cw.dimensions()));
        t.check("crop turned -90° gives the picture 300×400, corners the other way", corners_ok(&ccw, [bl, tl, br, tr]), format!("{:?}", ccw.dimensions()));
        let part = quarter(0.0, 90.0, 360.0, 270.0);
        t.check(
            "a 90% frame keeps its share at +90° (270×360, 5% margin)",
            part.dimensions() == (270, 360) && part.get_pixel(0, 0) == src.get_pixel(379, 15) && part.get_pixel(269, 359) == src.get_pixel(20, 284),
            format!("{:?}", part.dimensions()),
        );
        let r60 = crop_frame(full, 0.0, 60.0, 400, 300);
        let c = r60.center();
        let corners_in = r60.corners().iter().all(|p| {
            let q = p.rotate_around(c, 60.0);
            q.x >= -0.01 && q.y >= -0.01 && q.x <= 400.01 && q.y <= 300.01
        });
        let grey = RgbaImage::from_pixel(400, 300, Rgba([130, 140, 150, 255]));
        let turned60 = rotated_crop(&grey, r60, 60.0);
        let solid = turned60.enumerate_pixels().all(|(_, _, p)| p.0 == [130, 140, 150, 255]);
        t.check(
            "crop turned 60° stays inside the picture (no black corners)",
            corners_in && solid && turned60.width() > 2 && turned60.height() > 2 && turned60.width() < 400,
            format!("{:?} frame {:.0}×{:.0}", turned60.dimensions(), r60.w, r60.h),
        );
    }
    // Marker fill/border, vector shapes and dashed lines in the exported picture.
    {
        let white = RgbaImage::from_pixel(300, 300, Rgba([255, 255, 255, 255]));
        let mut ms = Style::default();
        ms.fill = [0, 0, 255, 255];
        ms.border = true;
        ms.border_color = [255, 255, 0, 255];
        ms.border_width = 5.0;
        let marker = Annotation::new(1, Shape::Marker { center: P::new(60.0, 60.0), radius: 30.0, number: 0 }, ms);
        let mut ss = Style::default();
        ss.fill = [0, 200, 0, 255];
        let star = Annotation::new(2, Shape::Polygon { rect: R { x: 160.0, y: 20.0, w: 120.0, h: 120.0 }, kind: PolyKind::Star }, ss);
        let mut ls = Style::default();
        ls.width = 6.0;
        ls.dash = DashStyle::Dashed;
        let line = Annotation::new(3, Shape::Line { a: P::new(20.0, 220.0), b: P::new(280.0, 220.0) }, ls);
        let out = crate::render::flatten(&white, &[marker, star, line], 300, 300, imaging::Filter::Lanczos, true);
        let px = |x: u32, y: u32| out.get_pixel(x, y).0;
        t.check("point fill colour", px(60, 60)[2] > 200 && px(60, 60)[0] < 60, format!("{:?}", px(60, 60)));
        t.check("point border colour", px(60 + 28, 60)[0] > 200 && px(60 + 28, 60)[2] < 80, format!("{:?}", px(88, 60)));
        t.check("star shape filled", px(220, 85)[1] > 150 && px(220, 85)[0] < 80, format!("{:?}", px(220, 85)));
        let row: Vec<bool> = (20..280).map(|x| px(x, 220)[1] < 128).collect();
        let gaps = row.windows(2).filter(|w| w[0] && !w[1]).count();
        t.check("dashed line has gaps", gaps >= 5, format!("{gaps} dashes"));
        let _ = out.save(dir.join("shapes_dashes.png"));
    }
    // Numbers are centred in numbered markers (measured on the drawn ink).
    {
        let mut worst = 0.0f32;
        for (n, style) in [(1u32, NumberStyle::Numeric), (8, NumberStyle::Numeric), (12, NumberStyle::Numeric), (7, NumberStyle::Letters), (4, NumberStyle::Roman)] {
            let bg = RgbaImage::from_pixel(200, 200, Rgba([0, 0, 0, 255]));
            let mut ms = Style::default();
            ms.fill = [200, 30, 30, 255];
            ms.border = true;
            ms.border_color = [0, 0, 0, 255];
            ms.border_width = 4.0;
            ms.number_style = style;
            let m = Annotation::new(1, Shape::Marker { center: P::new(100.0, 100.0), radius: 50.0, number: n }, ms);
            let out = crate::render::flatten(&bg, &[m], 200, 200, imaging::Filter::Lanczos, true);
            // Ink = light pixels inside the circle.
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for (x, y, p) in out.enumerate_pixels() {
                let d = ((x as f32 - 100.0).powi(2) + (y as f32 - 100.0).powi(2)).sqrt();
                if d < 40.0 && p.0[1] > 160 {
                    x0 = x0.min(x as f32);
                    y0 = y0.min(y as f32);
                    x1 = x1.max(x as f32);
                    y1 = y1.max(y as f32);
                }
            }
            let (cx, cy) = ((x0 + x1) / 2.0 + 0.5, (y0 + y1) / 2.0 + 0.5);
            worst = worst.max((cx - 100.0).abs()).max((cy - 100.0).abs());
        }
        t.check("marker numbers centred", worst <= 1.5, format!("worst offset {worst:.2} px"));
    }
    // Duplicate finder.
    {
        use crate::duplicates::*;
        let dd = dir.join("dups");
        let _ = std::fs::create_dir_all(dd.join("sub"));
        std::fs::copy(src.join("photo_a.jpg"), dd.join("a.jpg")).unwrap();
        std::fs::copy(src.join("photo_a.jpg"), dd.join("sub").join("a_copy.jpg")).unwrap();
        std::fs::copy(out.join("photo_a_800.jpg"), dd.join("a_small.jpg")).unwrap();
        // A visually different picture (mirrored gradient with stripes).
        let mut other = image::imageops::flip_horizontal(&img);
        for (x, _, p) in other.enumerate_pixels_mut() {
            if (x / 40) % 2 == 0 {
                p.0 = [p.0[1], p.0[2], p.0[0], 255];
            }
        }
        let _ = imaging::encode(&other, &EncodeSettings { format: OutFormat::Heic, ..Default::default() }, &Metadata::default())
            .and_then(|b| imaging::write_atomic(&dd.join("other.heic"), &b));
        let prog = || Progress {
            stage: std::sync::Mutex::new(String::new()),
            total: Default::default(),
            done: Default::default(),
            cancel: Default::default(),
            finished: Default::default(),
            result: std::sync::Mutex::new(None),
        };
        let mut o = Options { folders: vec![dd.clone()], ..Default::default() };
        let r = find(&o, &prog()).unwrap_or_default();
        t.check("duplicates: identical", r.len() == 1 && r[0].len() == 2, format!("{} group(s)", r.len()));
        o.criteria = vec![Criterion::Similar];
        let r = find(&o, &prog()).unwrap_or_default();
        t.check("duplicates: similar (resized copy)", r.len() == 1 && r[0].len() == 3, format!("{:?}", r.iter().map(|g| g.len()).collect::<Vec<_>>()));
        o.criteria = vec![Criterion::Size];
        let r = find(&o, &prog()).unwrap_or_default();
        t.check("duplicates: same size", r.len() == 1, String::new());
        o.criteria = vec![Criterion::Similar, Criterion::Size];
        let r = find(&o, &prog()).unwrap_or_default();
        t.check("duplicates: similar AND same size (combined)", r.len() == 1 && r[0].len() == 2, format!("{:?}", r.iter().map(|g| g.len()).collect::<Vec<_>>()));
        o.criteria = vec![Criterion::Name, Criterion::Size];
        let r = find(&o, &prog()).unwrap_or_default();
        t.check("duplicates: name AND size (combined)", r.is_empty(), String::new());
        o.recursive = false;
        o.criteria = vec![Criterion::Identical];
        let r = find(&o, &prog());
        t.check("duplicates: without subfolders", r.map(|g| g.is_empty()).unwrap_or(false), String::new());
    }
    // Interrupted write recovery: a leftover .tmp is found.
    std::fs::copy(&pvp, crate::project::sidecar(&pvp2, "tmp")).unwrap();
    t.check("recovery candidates found", !crate::project::recovery_candidates(&pvp2).is_empty(), String::new());

    // Explorer right-click commands: the registered command lines start the right function.
    {
        let exe = std::path::PathBuf::from("C:\\Program Files\\NinjaSight Pro\\NinjaSightPro.exe");
        let pic = dir.join("samples").join("photo à b.jpg");
        let folder = dir.join("samples");
        // Splits a command line like Windows does for simple quoted arguments.
        let split = |cmd: &str| -> Vec<std::ffi::OsString> {
            let mut out = Vec::new();
            let mut cur = String::new();
            let mut quoted = false;
            for c in cmd.chars() {
                match c {
                    '"' => quoted = !quoted,
                    ' ' if !quoted => {
                        if !cur.is_empty() {
                            out.push(std::ffi::OsString::from(std::mem::take(&mut cur)));
                        }
                    }
                    _ => cur.push(c),
                }
            }
            if !cur.is_empty() {
                out.push(cur.into());
            }
            out
        };
        for (name, cmd) in crate::explorer::context_commands(&exe) {
            let target = if name == "batch" || name == "dups" { &folder } else { &pic };
            let line = cmd.replace("%1", &target.display().to_string());
            let args = split(&line);
            let first_ok = args.first().map(|a| std::path::Path::new(a) == exe).unwrap_or(false);
            let o = crate::parse_start(&args[1..]);
            let ok = first_ok
                && match name.as_str() {
                    "open" => o.files == vec![pic.clone()] && !o.resize && !o.batch && o.shot.is_none(),
                    "resize" => o.files == vec![pic.clone()] && o.resize && !o.batch,
                    "batch" => o.files == vec![folder.clone()] && o.batch,
                    "dups" => o.files == vec![folder.clone()] && o.show.as_deref() == Some("dups") && !o.batch,
                    s => s.strip_prefix("shot-").map(|m| o.shot.as_deref() == Some(m) && o.files.is_empty()).unwrap_or(false),
                };
            t.check(&format!("right-click command “{name}”"), ok, line);
        }
        let mut io = crate::explorer::IntegrationOptions::default();
        io.context_shot = false;
        io.pvp = false;
        let flags: Vec<String> = crate::explorer::integration_args(&io).split_whitespace().map(String::from).collect();
        t.check("all-users installer keeps the integration choices", crate::explorer::integration_from_args(&flags) == io, crate::explorer::integration_args(&io));

        // Install for all users / only me (pure helpers: nothing is installed or elevated here).
        {
            use crate::explorer::*;
            use std::path::Path;
            let (local, pf) = (Path::new(r"C:\Users\x\AppData\Local"), Path::new(r"D:\Programmi"));
            t.check("install folder: all users goes to Program Files", dir_for_scope(true, local, pf) == pf.join("NinjaSight Pro"), format!("{}", dir_for_scope(true, local, pf).display()));
            t.check("install folder: only me stays in the user's programs folder", dir_for_scope(false, local, pf) == local.join("Programs").join("NinjaSight Pro"), format!("{}", dir_for_scope(false, local, pf).display()));
            let pf_real = program_files_dir();
            t.check("Program Files comes from Windows, not a fixed path", pf_real.is_absolute() && machine_install_dir() == pf_real.join("NinjaSight Pro"), format!("{}", machine_install_dir().display()));
            t.check("registry root: all users HKLM, only me HKCU", hive_for(true) == Hive::LocalMachine && hive_for(false) == Hive::CurrentUser, String::new());
            let all = |c, u, m| default_all_users(c, u, m);
            t.check(
                "default scope: all users when this account can elevate, else only me",
                all(true, false, false) && !all(false, false, false),
                format!("can elevate now: {}", can_elevate()),
            );
            t.check(
                "default scope follows the existing install (all users wins when both exist)",
                all(false, false, true) && all(true, false, true) && !all(true, true, false) && !all(false, true, false) && all(false, true, true),
                String::new(),
            );
            t.check(
                "old per-user copy is removed only after a successful all-users install",
                should_remove_user_copy(true, true, true)
                    && !should_remove_user_copy(true, false, true)
                    && !should_remove_user_copy(false, true, true)
                    && !should_remove_user_copy(true, true, false),
                String::new(),
            );
            let exe = pf.join("NinjaSight Pro").join("NinjaSightPro.exe");
            t.check(
                "path_under tells the Program Files copy from other folders",
                path_under(&exe, &pf.join("NinjaSight Pro")) && path_under(Path::new("d:/programmi/ninjasight pro/NinjaSightPro.exe"), &pf.join("NinjaSight Pro")) && !path_under(Path::new(r"D:\Programmi\NinjaSight Pro2\a.exe"), &pf.join("NinjaSight Pro")) && !path_under(&pf.join("NinjaSight Pro"), &pf.join("NinjaSight Pro")),
                String::new(),
            );
            t.check("uninstall entry runs --uninstall (it relaunches itself elevated when needed)", uninstall_command(&exe) == format!("\"{}\" --uninstall", exe.display()), uninstall_command(&exe));
            // Thumbnail provider: registry values per scope (pure; nothing is registered here).
            let (dll, class) = (pf.join("NinjaSight Pro").join(THUMBS_DLL), format!("Software\\Classes\\CLSID\\{THUMBS_CLSID}"));
            let handler = |k: &str| format!("Software\\Classes\\{k}\\ShellEx\\{{e357fccd-a995-4576-b01f-234630154e96}}");
            for all in [false, true] {
                let (r, h) = (thumbs_registry(all, &dll), hive_for(all));
                let has = |k: &str, n: &str, v: &str| r.iter().any(|e| e.0 == h && e.1 == k && e.2 == n && e.3 == v);
                t.check(
                    if all { "thumbnail registration: all users (HKLM)" } else { "thumbnail registration: only me (HKCU)" },
                    r.len() == 5
                        && has(&class, "", "NinjaSight Pro PVP Thumbnail Provider")
                        && has(&format!("{class}\\InprocServer32"), "", &dll.display().to_string())
                        && has(&format!("{class}\\InprocServer32"), "ThreadingModel", "Apartment")
                        && has(&handler(".pvp"), "", THUMBS_CLSID)
                        && has(&handler(PROGID_PROJECT), "", THUMBS_CLSID),
                    format!("{r:?}"),
                );
            }
            t.check(
                "embedded thumbnail provider is a DLL (or not built in)",
                THUMBS_BYTES.is_empty() || (THUMBS_BYTES.starts_with(b"MZ") && THUMBS_BYTES.len() > 4096),
                if THUMBS_BYTES.is_empty() { "not embedded".to_string() } else { format!("{} bytes", THUMBS_BYTES.len()) },
            );
            // The delayed delete works with a space in the path (scratch folder inside the test folder).
            let scratch = dir.join("later test").join("NinjaSight Pro copy");
            let _ = std::fs::create_dir_all(&scratch);
            let _ = std::fs::write(scratch.join("x.txt"), b"x");
            run_later(&delayed_remove_cmd(&scratch));
            let t0 = std::time::Instant::now();
            while scratch.exists() && t0.elapsed().as_secs() < 8 {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            t.check("delayed folder removal reaches a path with spaces", !scratch.exists(), format!("{:.1} s", t0.elapsed().as_secs_f32()));
            let _ = std::fs::remove_dir_all(dir.join("later test"));
        }
        // An update must get past a thumbnail provider that Explorer has loaded (the DLL is loaded
        // here from a scratch folder to hold it, as Explorer does). Skipped when no DLL is embedded.
        #[cfg(windows)]
        if !crate::explorer::THUMBS_BYTES.is_empty() {
            use crate::explorer::*;
            use std::os::windows::ffi::OsStrExt;
            let d = dir.join("thumbs test");
            let _ = std::fs::remove_dir_all(&d);
            let _ = std::fs::create_dir_all(&d);
            write_thumbs_dll(&d, THUMBS_BYTES);
            let first = std::fs::read(d.join(THUMBS_DLL)).map(|b| b == THUMBS_BYTES).unwrap_or(false);
            let wide: Vec<u16> = d.join(THUMBS_DLL).as_os_str().encode_wide().chain(Some(0)).collect();
            let lib = unsafe { windows_sys::Win32::System::LibraryLoader::LoadLibraryW(wide.as_ptr()) };
            let newer: Vec<u8> = THUMBS_BYTES.iter().copied().chain([0]).collect();
            write_thumbs_dll(&d, &newer);
            let moved = std::fs::read(d.join(THUMBS_DLL)).map(|b| b == newer).unwrap_or(false) && d.join(format!("{THUMBS_DLL}.old-1")).exists();
            unsafe { windows_sys::Win32::Foundation::FreeLibrary(lib) };
            remove_old_thumbs(&d);
            let cleaned = !d.join(format!("{THUMBS_DLL}.old-1")).exists();
            t.check("thumbnail provider update goes around a loaded copy", !lib.is_null() && first && moved && cleaned, format!("loaded {} first {first} moved {moved} cleaned {cleaned}", !lib.is_null()));
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    // Direct screenshot: real resolution and ratio snapping.
    {
        let (seen, real) = crate::shotnative::resolution_check();
        t.check("screenshot captures real screen pixels (not scaled down)", seen > 0 && seen as u32 == real, format!("capture width {seen} px, display mode {real} px"));
        {
            use crate::shotnative::wrap_parts;
            let parts = ["a", "b", "c", "d"];
            let w = [300, 200, 250, 400];
            let fit = wrap_parts(&parts, &w, 20, 600);
            let roomy = wrap_parts(&parts, &w, 20, 2000);
            let oversized = wrap_parts(&["x", "y"], &[900, 100], 20, 600);
            t.check(
                "screenshot hint wraps to fit the monitor",
                fit == vec![vec![0, 1], vec![2], vec![3]] && roomy == vec![vec![0, 1, 2, 3]] && oversized == vec![vec![0], vec![1]],
                format!("{fit:?} {roomy:?} {oversized:?}"),
            );
        }
        let (x0, y0, x1, y1, l) = crate::shotnative::shape_rect((100, 100), (400, 302), false, crate::shotnative::Snap::Free);
        t.check("left-button drag stays free (no snapping)", l.is_none() && x1 - x0 == 300 && y1 - y0 == 202, format!("{}×{} {l:?}", x1 - x0, y1 - y0));
        let (x0, y0, x1, y1, l) = crate::shotnative::shape_rect((100, 100), (400, 302), false, crate::shotnative::Snap::Ratio);
        t.check("right-button drag snaps to 3:2", l == Some("3:2") && x1 - x0 == 300 && y1 - y0 == 200 && (x0, y0) == (100, 100), format!("{}×{} {l:?}", x1 - x0, y1 - y0));
        let (x0, y0, x1, y1, l) = crate::shotnative::shape_rect((500, 500), (300, 420), true, crate::shotnative::Snap::Free);
        t.check("Shift makes a square (dragging up-left)", l == Some("1:1") && x1 - x0 == 80 && y1 - y0 == 80 && (x1, y1) == (500, 500), format!("{}×{}", x1 - x0, y1 - y0));
        let (_, _, _, _, l) = crate::shotnative::shape_rect((0, 0), (437, 291), false, crate::shotnative::Snap::Ratio);
        t.check("free size when far from a photo ratio", l.is_none() || l == Some("3:2"), format!("{l:?}"));
        let (x0, y0, x1, y1, l) = crate::shotnative::shape_rect((0, 0), (640, 182), false, crate::shotnative::Snap::Ratio);
        t.check("right-button drag snaps to 32:9", l == Some("32:9") && x1 - x0 == 640 && y1 - y0 == 180 && (x0, y0) == (0, 0), format!("{}×{} {l:?}", x1 - x0, y1 - y0));
        let (x0, y0, x1, y1, l) = crate::shotnative::shape_rect((0, 0), (420, 590), false, crate::shotnative::Snap::Paper);
        t.check("middle-button drag gives A4 portrait", l.map(|l| l.starts_with("A4") && l.ends_with("portrait")).unwrap_or(false) && x1 - x0 == 420 && y1 - y0 == 594, format!("{}×{} {l:?}", x1 - x0, y1 - y0));
        let (_, _, x1, y1, l) = crate::shotnative::shape_rect((0, 0), (550, 425), false, crate::shotnative::Snap::Paper);
        {
            use crate::shotnative::{adjust_rect, handle_at};
            let r = (100, 100, 300, 200);
            let grabs: Vec<Option<u8>> = [(100, 100), (200, 100), (300, 100), (300, 150), (300, 200), (200, 200), (100, 200), (100, 150), (200, 150)].iter().map(|&p| handle_at(r, p, 8)).collect();
            t.check("screenshot area has 8 grab points", grabs == vec![Some(0), Some(1), Some(2), Some(3), Some(4), Some(5), Some(6), Some(7), None], format!("{grabs:?}"));
            let moved = adjust_rect(8, r, 50, -30, (1000, 800));
            t.check("screenshot area moves with the left button", moved == (150, 70, 350, 170), format!("{moved:?}"));
            let kept = adjust_rect(8, r, 5000, 5000, (1000, 800));
            t.check("moved area stays on the screen", kept == (800, 700, 1000, 800), format!("{kept:?}"));
            let br = adjust_rect(4, r, 40, 25, (1000, 800));
            let left = adjust_rect(7, r, -20, 99, (1000, 800));
            let top = adjust_rect(1, r, 99, 30, (1000, 800));
            t.check("grab points resize the area", br == (100, 100, 340, 225) && left == (80, 100, 300, 200) && top == (100, 130, 300, 200), format!("{br:?} {left:?} {top:?}"));
            let flipped = adjust_rect(3, r, -300, 0, (1000, 800));
            {
                use crate::shotnative::{adjust_rect_keep, label_ratio};
                // 160 × 90 area (16:9): corner, edge and screen limit keep the ratio.
                let q = (100, 100, 260, 190);
                let k = label_ratio("16:9").unwrap_or(0.0);
                let corner = adjust_rect_keep(4, q, 160, 10, (1000, 800), k);
                let edge = adjust_rect_keep(5, q, 0, 90, (1000, 800), k);
                let limit = adjust_rect_keep(4, q, 5000, 5000, (1000, 800), k);
                let ok_ratio = |r: (i32, i32, i32, i32)| ((r.2 - r.0) as f32 / (r.3 - r.1) as f32 - 16.0 / 9.0).abs() < 0.02;
                t.check(
                    "Keep ratio: grab points keep 16:9",
                    corner == (100, 100, 420, 280) && edge.1 == 100 && edge.3 == 280 && ok_ratio(edge) && ok_ratio(limit) && limit.2 <= 1000 && limit.3 <= 800,
                    format!("{corner:?} {edge:?} {limit:?}"),
                );
                let a4 = label_ratio("A4 / A3 / A5 · portrait").unwrap_or(0.0);
                t.check("paper labels know their ratio", (a4 - 210.0 / 297.0).abs() < 1e-4, format!("{a4}"));
            }
            t.check("dragging an edge past the other flips the area", flipped == (0, 100, 100, 200), format!("{flipped:?}"));
        }
        {
            use crate::sphere::{Span, centre_of_view, lon_lat, project};
            let canvas = eframe::egui::Rect::from_min_size(eframe::egui::Pos2::ZERO, eframe::egui::vec2(1600.0, 1000.0));
            let c = centre_of_view(Span::Full360, 0.0, 0.0, canvas);
            t.check("spherical view: the middle of the panorama is in front", c.map(|p| (p - canvas.center()).length() < 0.5).unwrap_or(false), format!("{c:?}"));
            // Looking 90° right brings the point at 3/4 of the width to the middle.
            let (lon, lat) = lon_lat(Span::Full360, 0.75, 0.5);
            let r = project(lon, lat, std::f32::consts::FRAC_PI_2, 0.0, 75.0, canvas.center(), canvas.size());
            let behind = project(lon_lat(Span::Full360, 0.0, 0.5).0, 0.0, 0.0, 0.0, 75.0, canvas.center(), canvas.size());
            t.check("spherical view: turning right shows the right side, the back is hidden", r.map(|p| (p - canvas.center()).length() < 0.5).unwrap_or(false) && behind.is_none(), format!("{r:?} {behind:?}"));
            // 180°: the right edge of the picture is 90° to the right; looking up puts the zenith ahead.
            let (l180, _) = lon_lat(Span::Half180, 1.0, 0.5);
            let up = project(0.0, std::f32::consts::FRAC_PI_2 - 0.001, 0.0, std::f32::consts::FRAC_PI_2 - 0.01, 75.0, canvas.center(), canvas.size());
            {
                use crate::sphere::classify;
                let xmp360 = br#"<x:xmpmeta><rdf:Description GPano:ProjectionType="equirectangular" GPano:FullPanoWidthPixels="8000" GPano:CroppedAreaImageWidthPixels="8000"/></x:xmpmeta>"#;
                let xmp180 = b"<GPano:ProjectionType>equirectangular</GPano:ProjectionType><GPano:FullPanoWidthPixels>7680</GPano:FullPanoWidthPixels><GPano:CroppedAreaImageWidthPixels>3840</GPano:CroppedAreaImageWidthPixels>";
                let r = [
                    classify(xmp360, "PANO_0001.jpg", Some((8000, 4000))),
                    classify(xmp180, "camera.jpg", Some((3840, 3840))),
                    classify(b"", "beach.jpg", Some((4096, 2048))),
                    classify(b"", "photo.jpg", Some((1600, 1200))),
                    classify(b"", "IMG_0180.jpg", Some((1000, 500))),
                    classify(b"", "trip_vr180.jpg", Some((3000, 3000))),
                ];
                use crate::sphere::Span::*;
                let want = [Some(Full360), Some(Half180), Some(Full360), None, None, Some(Half180)];
                t.check("180° / 360° pictures are recognised (metadata, shape, name)", r == want, format!("{r:?}"));
                let long: String = (1..=30).map(|i| format!("line {i}\n")).collect();
                let (s, cut) = crate::updates::short_notes(&long, 5);
                let (s2, cut2) = crate::updates::short_notes("one\ntwo", 5);
                t.check("long release notes are shortened (no scrolling)", cut && s.lines().count() == 6 && !cut2 && s2 == "one\ntwo", format!("{s:?}"));
            }
            t.check("spherical view 180°: edges at ±90°, looking up shows the top", (l180 - std::f32::consts::FRAC_PI_2).abs() < 1e-5 && up.map(|p| (p - canvas.center()).length() < 20.0).unwrap_or(false), format!("{l180} {up:?}"));
        }
        t.check("middle-button drag gives Letter landscape", l == Some("Letter · landscape") && x1 == 550 && y1 == 425, format!("{x1}×{y1} {l:?}"));
    }

    // Batch queue: exactly the chosen pictures; a folder only when a folder was chosen.
    {
        use std::path::PathBuf;
        let pick = dir.join("queue-pick");
        std::fs::create_dir_all(&pick).unwrap();
        let five: Vec<PathBuf> = (1..=5).map(|i| pick.join(format!("foto {i} è.jpg"))).collect();
        for p in &five {
            std::fs::write(p, b"x").unwrap();
        }
        let new_queue = || crate::batch_ui::BatchUi::new(&crate::settings::Settings::default());
        let paths = |q: &crate::batch_ui::BatchUi| -> Vec<PathBuf> {
            let mut v: Vec<PathBuf> = q.items.iter().map(|i| i.path.clone()).collect();
            v.sort();
            v
        };
        let mut q = new_queue();
        q.seed(&[five[1].clone(), five[3].clone()], Some(&pick));
        t.check("batch queue: 2 of 5 chosen files are exactly those 2", paths(&q) == vec![five[1].clone(), five[3].clone()], format!("{} queued", q.items.len()));
        q.seed(&[five[1].clone()], Some(&pick));
        t.check("batch queue: choosing a file twice does not duplicate it", q.items.len() == 2, format!("{}", q.items.len()));
        q.seed(&[], Some(&pick));
        t.check("batch queue: nothing chosen does not add the folder to a filled queue", q.items.len() == 2, format!("{}", q.items.len()));
        let mut q = new_queue();
        q.seed(&[], Some(&pick));
        t.check("batch queue: nothing chosen, empty queue adds the whole folder", q.items.len() == 5, format!("{}", q.items.len()));
        let mut q = new_queue();
        q.add_path(&pick, false);
        t.check("batch queue: a folder argument adds all its pictures", paths(&q) == five, format!("{}", q.items.len()));

        // Explorer multi-select: several "--resize <file>" processes (here threads sharing the
        // same name and spool folder) end as ONE list in the first one.
        let spool = dir.join("resize-spool");
        let marker = format!("NinjaSightPro.SelfTest.Collect.{}", std::process::id());
        let (idle, max) = (std::time::Duration::from_millis(1200), std::time::Duration::from_secs(10));
        // A leftover of a crashed run, older than the limit, must not join the selection.
        std::fs::create_dir_all(&spool).unwrap();
        let old = spool.join("1-1-1.paths");
        std::fs::write(&old, "C:\\old\\leftover.jpg\n").unwrap();
        let _ = std::fs::File::options().write(true).open(&old).and_then(|f| f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(600)));
        let senders: Vec<_> = [vec![five[3].clone()], vec![five[0].clone(), five[1].clone()], vec![five[3].clone()]]
            .into_iter()
            .enumerate()
            .map(|(i, mine)| {
                let (spool, marker) = (spool.clone(), marker.clone());
                std::thread::spawn(move || {
                    // The first sender starts alone (it becomes the collector), the others come later.
                    std::thread::sleep(std::time::Duration::from_millis(40 * i as u64));
                    crate::resize_collect::gather(&spool, &marker, &mine, idle, max)
                })
            })
            .collect();
        let results: Vec<Option<Vec<PathBuf>>> = senders.into_iter().map(|h| h.join().unwrap()).collect();
        let collectors: Vec<&Vec<PathBuf>> = results.iter().flatten().collect();
        let want = vec![five[0].clone(), five[1].clone(), five[3].clone()];
        t.check(
            "Explorer multi-select: 3 processes give one collector with the merged list, no duplicates, no old leftovers",
            collectors.len() == 1 && *collectors[0] == want && results[1].is_none() && results[2].is_none(),
            format!("{:?}", results.iter().map(|r| r.as_ref().map(|v| v.len())).collect::<Vec<_>>()),
        );
        let left = std::fs::read_dir(&spool).map(|r| r.count()).unwrap_or(99);
        t.check("Explorer multi-select: the spool folder is empty afterwards", left == 0, format!("{left} left"));
        let again = crate::resize_collect::gather(&spool, &marker, &[five[2].clone()], std::time::Duration::from_millis(100), max);
        t.check("Explorer multi-select: a later selection starts a new collection", again == Some(vec![five[2].clone()]), format!("{again:?}"));
    }

    // Background screenshot helper: markers and stop signal work between processes.
    {
        let name = format!("NinjaSightPro.SelfTest.{}", std::process::id());
        let before = crate::winsys::marker_exists(&name);
        let first = crate::winsys::hold_marker(&name);
        let second = crate::winsys::hold_marker(&name);
        t.check("helper runs only once (marker)", !before && first && !second && crate::winsys::marker_exists(&name), format!("{before} {first} {second}"));
        let sig = format!("{name}.Stop");
        let h = crate::winsys::create_signal(&sig);
        let quiet = !crate::winsys::signal_raised(h);
        crate::winsys::raise_signal(&sig);
        t.check("helper stop signal", quiet && crate::winsys::signal_raised(h), String::new());
        t.check("default screenshot keys are valid", crate::winsys::Hotkey::parse(&crate::settings::ShotSettings::default().hotkey).is_some(), crate::settings::ShotSettings::default().hotkey);
    }

    // Shortcut presses start the capture on their own thread (no UI frame), and the next press is
    // accepted as soon as the overlay is closed.
    {
        use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
        static STARTED: AtomicU32 = AtomicU32::new(0);
        static WORKS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
        fn fake(_arg: &str) -> bool {
            STARTED.fetch_add(1, SeqCst);
            WORKS.load(SeqCst)
        }
        let wait = |n: u32| (0..100).any(|_| STARTED.load(SeqCst) >= n || { std::thread::sleep(std::time::Duration::from_millis(10)); false });
        let (tx, rx) = crossbeam_channel::unbounded();
        let ctx = eframe::egui::Context::default();
        let ui_rx = crate::screenshot::bridge_hotkey(rx, ctx.clone(), fake);
        tx.send(()).unwrap();
        let first = wait(1);
        tx.send(()).unwrap();
        tx.send(()).unwrap();
        let again = wait(3);
        t.check("shortcut: every press starts a capture on its own thread, none is ignored", first && again && STARTED.load(SeqCst) == 3, format!("started {}", STARTED.load(SeqCst)));
        t.check("shortcut: the idle window is woken (repaint requested) without a frame", ctx.has_requested_repaint(), String::new());
        t.check("shortcut: the window gets no press when the capture started", ui_rx.try_recv().is_err(), String::new());
        WORKS.store(false, SeqCst);
        tx.send(()).unwrap();
        let fallback = ui_rx.recv_timeout(std::time::Duration::from_secs(1)).is_ok();
        t.check("shortcut: a press that could not start the capture is handed to the window", fallback, String::new());
        // The overlay lock: refused while open, free again the moment it is closed.
        let name = format!("NinjaSightPro.SelfTest.Shot.{}", std::process::id());
        let open = crate::winsys::take_marker(&name);
        let busy = crate::winsys::take_marker(&name).is_none();
        drop(open);
        let freed = crate::winsys::take_marker(&name).is_some();
        t.check("capture lock: refused while the overlay is open, free once it is closed", busy && freed && crate::shotnative::CAPTURE_MARKER == "NinjaSightPro.Shot", format!("{busy} {freed}"));
    }

    // The screenshot shortcut comes back by itself once the helper process lets it go.
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey};
        unsafe {
            let held = RegisterHotKey(std::ptr::null_mut(), 7, MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, 0x86) != 0;
            let _ = crate::winsys::start_hotkey_thread_opt(Some(crate::winsys::Hotkey { ctrl: true, alt: true, shift: true, win: false, vk: 0x86 }), None);
            std::thread::sleep(std::time::Duration::from_millis(300));
            let refused = !crate::winsys::hotkey_registered();
            UnregisterHotKey(std::ptr::null_mut(), 7);
            let mut back = false;
            for _ in 0..30 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                if crate::winsys::hotkey_registered() {
                    back = true;
                    break;
                }
            }
            t.check("screenshot shortcut is taken back by itself once released", refused && back, format!("helper held it {held}, refused {refused}, back {back}"));
        }
        crate::winsys::set_hotkey(None);
    }

    // Burst screenshot mode: names, frame, click test and settings.
    {
        use crate::burst::{BAR_GAP, FRAME, Grip, HIT, MIN_SIDE, area_minus, bar_place, burst_path, catcher_rects, frame_rect, grip_at, grip_at_mon, handle_rects, in_area, in_frame, inner_bands, inner_sides, resize_area, restore_area};
        use crate::settings::{BurstSettings, SavedArea, ShotSettings};
        use std::path::PathBuf;
        let dir = Path::new("C:/shots");
        let none = |_: &Path| false;
        let (p1, n1) = burst_path(dir, "Burst 2026-12-19 10-00-00", "png", 1, &none);
        let (p2, n2) = burst_path(dir, "Burst 2026-12-19 10-00-00", "png", n1 + 1, &none);
        t.check("burst names are sequential (001, 002)", p1.file_name().unwrap() == "Burst 2026-12-19 10-00-00 001.png" && p2.file_name().unwrap() == "Burst 2026-12-19 10-00-00 002.png" && n2 == 2, format!("{p1:?} {p2:?}"));
        let taken = |p: &Path| matches!(p.file_name().and_then(|n| n.to_str()), Some("Burst x 001.jpg" | "Burst x 002.jpg"));
        let (p3, n3) = burst_path(dir, "Burst x", "jpg", 1, &taken);
        t.check("burst names skip files that already exist", p3.file_name().unwrap() == "Burst x 003.jpg" && n3 == 3, format!("{p3:?}"));
        t.check("burst number 1000 keeps counting", burst_path(dir, "B", "png", 1000, &none).0.file_name().unwrap() == "B 1000.png", String::new());
        let area = (100, 200, 500, 400);
        let outer = frame_rect(area, FRAME);
        t.check(
            "burst frame lies outside the area",
            outer.0 == area.0 - FRAME && outer.1 == area.1 - FRAME && outer.2 == area.2 + FRAME && outer.3 == area.3 + FRAME && FRAME > 0,
            format!("{outer:?}"),
        );
        let mut inner_hits = 0;
        for x in area.0 - 5..area.2 + 5 {
            for y in area.1 - 5..area.3 + 5 {
                if in_frame(area, FRAME, (x, y)) && in_area(area, (x, y)) {
                    inner_hits += 1;
                }
            }
        }
        t.check(
            "burst frame never covers a pixel of the area",
            inner_hits == 0 && in_frame(area, FRAME, (area.0 - 1, area.1 - 1)) && in_frame(area, FRAME, (area.2, area.3 - 1)) && !in_frame(area, FRAME, (area.0, area.1)) && !in_frame(area, FRAME, (area.2 + FRAME, area.1)),
            format!("{inner_hits}"),
        );
        t.check(
            "burst click test: inside the area only (right and bottom edges excluded)",
            in_area(area, (100, 200)) && in_area(area, (499, 399)) && !in_area(area, (500, 300)) && !in_area(area, (300, 400)) && !in_area(area, (99, 300)) && !in_area(area, (300, 199)),
            String::new(),
        );
        let d = BurstSettings::default();
        t.check("burst settings default: off, no own folder, Ctrl+Shift+B", !d.enabled && d.folder.is_none() && d.hotkey == "Ctrl+Shift+B" && crate::winsys::Hotkey::parse(&d.hotkey).is_some(), format!("{d:?}"));
        let mut s = ShotSettings::default();
        t.check("burst shortcut is not registered while burst mode is off", s.burst_hotkey().is_none(), String::new());
        s.burst.enabled = true;
        t.check("burst shortcut is registered once it is on", s.burst_hotkey().is_some(), String::new());
        t.check("burst folder: empty means the screenshot folder", s.burst_folder() == crate::screenshot::default_folder(), format!("{:?}", s.burst_folder()));
        s.folder = Some(PathBuf::from("D:/pics"));
        t.check("burst folder follows the screenshot folder", s.burst_folder() == PathBuf::from("D:/pics"), String::new());
        s.burst.folder = Some(PathBuf::new());
        t.check("burst folder: an empty path counts as empty", s.burst_folder() == PathBuf::from("D:/pics"), String::new());
        s.burst.folder = Some(PathBuf::from("E:/burst"));
        t.check("burst folder: its own folder wins", s.burst_folder() == PathBuf::from("E:/burst"), String::new());
        let old: ShotSettings = serde_json::from_str(r#"{"folder":"D:/old","pattern":"Shot","png":false,"quality":80,"hotkey":"F9"}"#).unwrap();
        t.check(
            "old settings without burst fields still load, with burst defaults",
            old.hotkey == "F9" && !old.png && old.quality == 80 && old.burst == BurstSettings::default() && old.burst_folder() == PathBuf::from("D:/old"),
            format!("{:?}", old.burst),
        );
        let round: ShotSettings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        t.check("burst settings survive saving and loading", round.burst == s.burst, String::new());

        // Settings saved by 1.3.9 and older have no remembered area: it loads as none, the rest is kept.
        let old_burst: BurstSettings = serde_json::from_str(r#"{"enabled":true,"folder":null,"hotkey":"F8"}"#).unwrap();
        t.check("old burst settings without the saved area load (no area, rest kept)", old_burst.last_area.is_none() && old_burst.enabled && old_burst.hotkey == "F8", format!("{old_burst:?}"));
        let saved = SavedArea { rect: (2000, 100, 2600, 500), monitor: (1920, 0, 1920, 1080) };
        s.burst.last_area = Some(saved);
        let round: ShotSettings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        t.check("the saved burst area survives saving and loading", round.burst.last_area == Some(saved), format!("{:?}", round.burst.last_area));

        // Remember the area: reused only while it fits a connected monitor exactly as it was.
        let mons = [(0, 0, 1920, 1080), (1920, 0, 3840, 1080)];
        let r = restore_area(Some(saved), &mons);
        t.check("saved area on a connected monitor is restored as it was", r == Some((2000, 100, 2600, 500)), format!("{r:?}"));
        t.check("saved area is dropped when its monitor is gone", restore_area(Some(saved), &mons[..1]).is_none(), String::new());
        let moved = SavedArea { rect: (100, 100, 500, 400), monitor: (0, 0, 2560, 1440) };
        t.check("saved area is dropped when the monitor changed size", restore_area(Some(moved), &mons).is_none(), String::new());
        let half_out = SavedArea { rect: (1800, 100, 2100, 500), monitor: (0, 0, 1920, 1080) };
        t.check("saved area is dropped when it no longer lies fully on the monitor", restore_area(Some(half_out), &mons).is_none(), String::new());
        let tiny = SavedArea { rect: (100, 100, 105, 105), monitor: (0, 0, 1920, 1080) };
        t.check("nothing saved or a tiny saved area means the normal selection", restore_area(None, &mons).is_none() && restore_area(Some(tiny), &mons).is_none(), String::new());

        // The bar: outside the grab zone when there is room (below, above, right, left), else inside a corner.
        let mon = (0, 0, 1920, 1080);
        let bar = (330, 46);
        let gap = HIT + BAR_GAP;
        let (p, inside) = bar_place((660, 340, 1260, 740), mon, bar, gap);
        t.check("bar of a small centred area goes outside, below it", !inside && p.1 == 740 + gap && p.0 + bar.0 <= mon.2, format!("{p:?} {inside}"));
        let (p, inside) = bar_place((660, 900, 1260, 1060), mon, bar, gap);
        t.check("bar goes above the area when there is no room below", !inside && p.1 == 900 - gap - bar.1, format!("{p:?} {inside}"));
        let (p, inside) = bar_place((500, 0, 1400, 1080), mon, bar, gap);
        t.check("bar goes right of a full-height area", !inside && p.0 == 1400 + gap && p.1 >= 0 && p.1 + bar.1 <= 1080, format!("{p:?} {inside}"));
        let (p, inside) = bar_place((700, 0, 1900, 1080), mon, bar, gap);
        t.check("bar goes left of the area when the right is too narrow", !inside && p.0 == 700 - gap - bar.0, format!("{p:?} {inside}"));
        for full in [(0, 0, 1920, 1080), (0, 0, 1920, 1040), (10, 10, 1910, 1070)] {
            let (p, inside) = bar_place(full, mon, bar, gap);
            let br = (p.0, p.1, p.0 + bar.0, p.1 + bar.1);
            let rects = area_minus(full, br);
            let mut bad = 0;
            for x in (full.0..full.2).step_by(5) {
                for y in (full.1..full.3).step_by(5) {
                    let in_region = rects.iter().any(|r| in_area(*r, (x, y)));
                    if in_region == in_area(br, (x, y)) {
                        bad += 1;
                    }
                }
            }
            t.check(
                &format!("bar of a (nearly) full-screen area {full:?} sits inside at a corner and is cut out of the click area"),
                inside && in_area(full, (br.0, br.1)) && in_area(full, (br.2 - 1, br.3 - 1)) && bad == 0 && !rects.iter().any(|r| in_area(*r, (br.0 + 10, br.1 + 10))),
                format!("{p:?} bad {bad}"),
            );
        }
        t.check("click area without a bar overlap stays whole", area_minus((100, 100, 500, 400), (600, 100, 700, 200)) == vec![(100, 100, 500, 400)], String::new());

        // Grips on the frame: corners, edges (middle half of a side), the rest moves.
        let a = (100, 100, 500, 400);
        t.check(
            "frame grips: 4 corners",
            grip_at(a, (95, 95)) == Some(Grip::NW) && grip_at(a, (505, 95)) == Some(Grip::NE) && grip_at(a, (95, 405)) == Some(Grip::SW) && grip_at(a, (505, 405)) == Some(Grip::SE) && grip_at(a, (110, 95)) == Some(Grip::NW) && grip_at(a, (95, 130 + 150)) == Some(Grip::W),
            String::new(),
        );
        t.check(
            "frame grips: 4 edges",
            grip_at(a, (300, 95)) == Some(Grip::N) && grip_at(a, (300, 405)) == Some(Grip::S) && grip_at(a, (95, 250)) == Some(Grip::W) && grip_at(a, (505, 250)) == Some(Grip::E),
            String::new(),
        );
        t.check(
            "frame grips: elsewhere on the frame moves, the area and the outside have none",
            grip_at(a, (130, 95)) == Some(Grip::Move) && grip_at(a, (95, 130)) == Some(Grip::Move) && grip_at(a, (480, 405)) == Some(Grip::SE) && grip_at(a, (300, 250)).is_none() && grip_at(a, (300, 91)).is_none() && grip_at(a, (300, 92)) == Some(Grip::N) && grip_at(a, (50, 50)).is_none(),
            format!("{:?}", grip_at(a, (480, 405))),
        );
        let o = frame_rect(a, HIT);
        t.check("grip marks lie on the frame, never on the area", handle_rects(a).iter().all(|m| m.0 >= o.0 && m.1 >= o.1 && m.2 <= o.2 && m.3 <= o.3 && (m.2 <= a.0 || m.0 >= a.2 || m.3 <= a.1 || m.1 >= a.3)), String::new());

        // Resize and move: min size, monitor limits, Shift keeps the proportions.
        let sz = |r: (i32, i32, i32, i32)| (r.2 - r.0, r.3 - r.1);
        t.check(
            "resize by an edge or a corner",
            resize_area(a, Grip::E, (50, 77), mon, false) == (100, 100, 550, 400) && resize_area(a, Grip::SE, (30, 20), mon, false) == (100, 100, 530, 420) && resize_area(a, Grip::W, (-30, 9), mon, false) == (70, 100, 500, 400) && resize_area(a, Grip::NW, (20, 10), mon, false) == (120, 110, 500, 400) && resize_area(a, Grip::S, (9, -20), mon, false) == (100, 100, 500, 380),
            String::new(),
        );
        let (tiny_e, tiny_nw) = (resize_area(a, Grip::E, (-1000, 0), mon, false), resize_area(a, Grip::NW, (1000, 1000), mon, false));
        t.check("resize never goes below the minimum size (the opposite side stays)", tiny_e == (100, 100, 100 + MIN_SIDE, 400) && tiny_nw == (500 - MIN_SIDE, 400 - MIN_SIDE, 500, 400), format!("{tiny_e:?} {tiny_nw:?}"));
        t.check(
            "resize and move stay on the monitor",
            resize_area(a, Grip::E, (5000, 0), mon, false) == (100, 100, 1920, 400) && resize_area(a, Grip::NW, (-5000, -5000), mon, false) == (0, 0, 500, 400) && resize_area(a, Grip::Move, (-500, 5000), mon, false) == (0, 780, 400, 1080) && resize_area(a, Grip::Move, (30, -20), mon, false) == (130, 80, 530, 380),
            String::new(),
        );
        let (se, se2, e) = (resize_area(a, Grip::SE, (100, 10), mon, true), resize_area(a, Grip::SE, (10, 100), mon, true), resize_area(a, Grip::E, (100, 0), mon, true));
        let (e_w, e_h) = sz(e);
        t.check(
            "Shift keeps the proportions (corner follows the larger change; an edge scales the other side around its middle)",
            se == (100, 100, 600, 475) && sz(se2).1 == 400 && (sz(se2).0 - 533).abs() <= 1 && e_w == 500 && e_h == 375 && ((e.1 + e.3) / 2 - 250).abs() <= 1,
            format!("{se:?} {se2:?} {e:?}"),
        );
        let (big, small) = (resize_area(a, Grip::SE, (5000, 5000), mon, true), resize_area(a, Grip::SE, (-1000, -1000), mon, true));
        let (bw, bh) = sz(big);
        let (sw_, sh_) = sz(small);
        t.check(
            "Shift resize is clamped to the monitor and to the minimum size, proportions kept",
            big.2 <= mon.2 && big.3 <= mon.3 && (bw as f64 / bh as f64 - 4.0 / 3.0).abs() < 0.01 && sw_.min(sh_) == MIN_SIDE && (sw_ as f64 / sh_ as f64 - 4.0 / 3.0).abs() < 0.03,
            format!("{big:?} {small:?}"),
        );

        // Grab bands on sides at (or within 8 px of) the monitor edge move inside the area.
        let full = mon;
        let sides = inner_sides(full, mon);
        let bands = inner_bands(full, mon);
        t.check(
            "burst full-monitor area: all 4 grab bands lie inside",
            sides == (true, true, true, true)
                && bands.len() == 4
                && bands.contains(&(full.0, full.1, full.0 + HIT, full.3))
                && bands.contains(&(full.0, full.1, full.2, full.1 + HIT))
                && bands.contains(&(full.2 - HIT, full.1, full.2, full.3))
                && bands.contains(&(full.0, full.3 - HIT, full.2, full.3)),
            format!("{sides:?} {bands:?}"),
        );
        let (bp, bar_inside) = bar_place(full, mon, bar, gap);
        let br = (bp.0, bp.1, bp.0 + bar.0, bp.1 + bar.1);
        let rects = catcher_rects(full, mon, br);
        let hits = |r: (i32, i32, i32, i32), c: (i32, i32, i32, i32)| r.0 < c.2 && c.0 < r.2 && r.1 < c.3 && c.1 < r.3;
        let area_sum: i32 = rects.iter().map(|r| (r.2 - r.0) * (r.3 - r.1)).sum();
        let expect = (full.2 - full.0 - 2 * HIT) * (full.3 - full.1 - 2 * HIT) - bar.0 * bar.1;
        let left_click = (full.0 + 3, (full.1 + full.3) / 2);
        let centre = ((full.0 + full.2) / 2, (full.1 + full.3) / 2);
        t.check(
            "burst full-monitor catcher excludes the 4 inner strips and the bar",
            bar_inside
                && area_sum == expect
                && rects.iter().all(|r| !hits(*r, br) && bands.iter().all(|b| !hits(*r, *b)))
                && !rects.iter().any(|r| in_area(*r, left_click))
                && !rects.iter().any(|r| in_area(*r, (br.0 + HIT / 2, br.1 + HIT / 2))),
            format!("{rects:?} {area_sum} of {expect}"),
        );
        t.check(
            "burst full-monitor click 3 px inside left edge resizes left, centre takes a shot",
            grip_at_mon(full, mon, left_click) == Some(Grip::W)
                && grip_at_mon(full, mon, centre).is_none()
                && rects.iter().any(|r| in_area(*r, centre)),
            format!("{:?} {:?}", grip_at_mon(full, mon, left_click), grip_at_mon(full, mon, centre)),
        );
        let small = (660, 340, 1260, 740);
        let (bp_s, inside_s) = bar_place(small, mon, bar, gap);
        let br_s = (bp_s.0, bp_s.1, bp_s.0 + bar.0, bp_s.1 + bar.1);
        t.check(
            "burst small centred area: all 4 grab bands stay outside",
            inner_sides(small, mon) == (false, false, false, false)
                && inner_bands(small, mon).is_empty()
                && !inside_s
                && catcher_rects(small, mon, br_s) == vec![small]
                && grip_at_mon(small, mon, (small.0 - 3, (small.1 + small.3) / 2)) == Some(Grip::W)
                && grip_at_mon(small, mon, ((small.0 + small.2) / 2, (small.1 + small.3) / 2)).is_none(),
            format!("{:?} {:?}", inner_sides(small, mon), inner_bands(small, mon)),
        );
        let top = (660, 0, 1260, 400);
        t.check(
            "burst area touching only the top edge: top grab band inside, other three outside",
            inner_sides(top, mon) == (false, true, false, false)
                && inner_bands(top, mon) == vec![(660, 0, 1260, HIT)]
                && grip_at_mon(top, mon, (960, 3)) == Some(Grip::N)
                && grip_at_mon(top, mon, (655, 200)) == Some(Grip::W)
                && grip_at_mon(top, mon, (1265, 200)) == Some(Grip::E)
                && grip_at_mon(top, mon, (960, 405)) == Some(Grip::S),
            format!("{:?} {:?}", inner_sides(top, mon), inner_bands(top, mon)),
        );
    }

    // Spotlights: the rest of the picture is darkened once, however many areas there are.
    {
        use crate::annot::{Annotation, HighlightMode, P, R, Shape, Style};
        let base = image::RgbaImage::from_pixel(200, 100, image::Rgba([200, 200, 200, 255]));
        let st = Style { fill: [0, 0, 0, 150], ..Style::default() };
        let spot = |x: f32, round: bool| Annotation::new(1, Shape::Highlight { rect: R { x, y: 20.0, w: 40.0, h: 40.0 }, mode: if round { HighlightMode::SpotlightRound } else { HighlightMode::Spotlight } }, st.clone());
        let one = crate::render::flatten(&base, &[spot(10.0, false)], 200, 100, crate::imaging::Filter::Lanczos, true);
        let three = crate::render::flatten(&base, &[spot(10.0, false), spot(80.0, true), spot(140.0, false)], 200, 100, crate::imaging::Filter::Lanczos, true);
        let (o, th) = (one.get_pixel(190, 5).0[0], three.get_pixel(190, 5).0[0]);
        t.check("spotlights darken the rest only once", o == th && o < 200, format!("outside {o} vs {th}"));
        t.check("spotlight area stays bright", three.get_pixel(30, 40).0[0] == 200 && three.get_pixel(100, 40).0[0] == 200, String::new());
        t.check("round spotlight corner is shaded", three.get_pixel(81, 21).0[0] < 200, format!("{}", three.get_pixel(81, 21).0[0]));

        // Watermark patterns change the picture.
        let mut wm = crate::watermark::Watermark { enabled: true, ..Default::default() };
        for pat in crate::watermark::WmPattern::ALL {
            wm.pattern = pat;
            let mut img = image::RgbaImage::from_pixel(400, 300, image::Rgba([20, 20, 20, 255]));
            crate::watermark::apply(&mut img, &wm);
            let changed = img.pixels().filter(|p| p.0[0] > 40).count();
            t.check(&format!("watermark {}", pat.label()), changed > 50, format!("{changed} px"));
        }

        // Text shadow follows the letters (white text with shadow on white: only the shadow shows).
        {
            use crate::watermark::{Watermark, apply, apply_both};
            let white = image::RgbaImage::from_pixel(600, 300, image::Rgba([255, 255, 255, 255]));
            let wm = Watermark { enabled: true, text: "I      I".into(), size_pct: 25.0, opacity: 1.0, anchor: 4, margin_pct: 0.0, shadow: true, ..Default::default() };
            let mut ink = white.clone();
            apply(&mut ink, &Watermark { color: [0, 0, 0, 255], shadow: false, ..wm.clone() });
            let mut sh = white.clone();
            apply(&mut sh, &wm);
            // Stems of the two letters on the middle row (from the black, shadowless copy).
            let dark: Vec<u32> = (0..600).filter(|&x| ink.get_pixel(x, 150).0[0] < 128).collect();
            let (first_end, last_start) = (dark.iter().copied().take_while(|&x| x < 300).max().unwrap_or(0), dark.iter().copied().filter(|&x| x >= 300).min().unwrap_or(0));
            let v = |x: u32, y: u32| sh.get_pixel(x, y).0[0];
            t.check("watermark shadow: just right of a stroke is darker", first_end > 0 && v(first_end + 2, 150) < 255, format!("{} at x={}", v(first_end + 2, 150), first_end + 2));
            t.check("watermark shadow: between the letters stays white", last_start > first_end + 40 && v((first_end + last_start) / 2, 150) == 255, format!("{}", v((first_end + last_start) / 2, 150)));
            t.check("watermark shadow: outside the text stays white", v(0, 0) == 255 && v(599, 299) == 255 && v(5, 150) == 255, String::new());
            let (mut n, mut x0, mut x1, mut y0, mut y1) = (0u32, 600u32, 0u32, 300u32, 0u32);
            for (x, y, p) in sh.enumerate_pixels() {
                if p.0[0] < 255 {
                    (n, x0, x1, y0, y1) = (n + 1, x0.min(x), x1.max(x), y0.min(y), y1.max(y));
                }
            }
            let area = ((x1 + 1).saturating_sub(x0) * (y1 + 1).saturating_sub(y0)).max(1);
            t.check("watermark shadow is not a filled box", n > 100 && (n as f32) < area as f32 * 0.4, format!("{n} px of {area}"));

            // Two watermarks at opposite corners both stamp their corner and nothing else.
            let grey = image::RgbaImage::from_pixel(600, 300, image::Rgba([128, 128, 128, 255]));
            let one = Watermark { enabled: true, color: [0, 0, 0, 255], anchor: 0, opacity: 1.0, shadow: false, ..Default::default() };
            let two = Watermark { color: [255, 255, 255, 255], anchor: 8, ..one.clone() };
            let mut img = grey.clone();
            apply_both(&mut img, &one, &two);
            let changed = |x0: u32, y0: u32, x1: u32, y1: u32| (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))).filter(|&(x, y)| img.get_pixel(x, y) != grey.get_pixel(x, y)).count();
            let (tl, br, tr, bl) = (changed(0, 0, 300, 150), changed(300, 150, 600, 300), changed(300, 0, 600, 150), changed(0, 150, 300, 300));
            t.check("two watermarks stamp both corners", tl > 20 && br > 20 && tr == 0 && bl == 0, format!("tl {tl} br {br} tr {tr} bl {bl}"));
            // Look at it: both watermarks, text with shadow, on a coloured picture.
            let mut look = image::RgbaImage::from_fn(600, 300, |x, y| image::Rgba([60 + (x / 4) as u8, 120, 200 - (y / 3) as u8, 255]));
            let big = Watermark { size_pct: 12.0, opacity: 1.0, shadow: true, color: [255, 255, 255, 255], ..one.clone() };
            apply_both(&mut look, &Watermark { text: "Studio One".into(), anchor: 8, ..big.clone() }, &Watermark { text: "Second mark".into(), color: [255, 230, 80, 255], ..big });
            let _ = look.save(dir.join("watermark_both.png"));
            let mut only_one = grey.clone();
            apply_both(&mut only_one, &one, &Watermark { enabled: false, ..two.clone() });
            t.check("a disabled second watermark stamps nothing", only_one.pixels().zip(img.pixels()).filter(|(a, b)| a != b).count() > 20 && (300..600).all(|x| (150..300).all(|y| only_one.get_pixel(x, y) == grey.get_pixel(x, y))), String::new());

            // Old settings (one watermark) load as watermark 1; watermark 2 is off.
            let old: crate::settings::Settings = serde_json::from_str(r#"{"watermark":{"enabled":true,"text":"Old"},"batch":{"watermark":{"enabled":true,"text":"OldB"}}}"#).unwrap();
            t.check("old settings: watermark 1 kept, watermark 2 off", old.watermark.enabled && old.watermark.text == "Old" && !old.watermark2.enabled && old.batch.watermark.text == "OldB" && !old.batch.watermark2.enabled, String::new());
            let prof: crate::settings::BatchProfile = serde_json::from_str(r#"{"name":"p","settings":{"watermark":{"enabled":true,"text":"P"}}}"#).unwrap();
            t.check("old batch profile: watermark 1 kept, watermark 2 off", prof.settings.watermark.text == "P" && prof.settings.watermark.enabled && !prof.settings.watermark2.enabled, String::new());
        }

        // Pen: normalize keeps the ends, vectorize keeps the shape with a clean curve.
        let wobbly: Vec<P> = (0..200).map(|i| P::new(i as f32, 50.0 + if i % 2 == 0 { 1.5 } else { -1.5 })).collect();
        let n = crate::annot::pen_normalize(&wobbly, 1.0);
        let jitter = n[10..n.len() - 10].iter().map(|p| (p.y - 50.0).abs()).fold(0.0f32, f32::max);
        t.check("pen normalize smooths tremor", jitter < 0.6 && n[0].dist(wobbly[0]) < 0.01, format!("max jitter {jitter:.2}"));
        let v = crate::annot::pen_vectorize(&wobbly, 1.0);
        t.check("pen vectorize keeps the ends", v.first().unwrap().dist(wobbly[0]) < 2.0 && v.last().unwrap().dist(*wobbly.last().unwrap()) < 2.0, format!("{} points", v.len()));

        // Vectorized pen: a curve with handles that can be dragged.
        {
            use crate::annot::{Annotation, Handle, Shape, Style};
            let wave: Vec<P> = (0..300).map(|i| P::new(i as f32 * 2.0, 200.0 + (i as f32 * 0.05).sin() * 80.0)).collect();
            let curve = crate::annot::pen_curve(&wave, 1.0);
            let mut a = Annotation::new(1, Shape::Pen { points: crate::annot::sample_curve(&curve, 1.0) }, Style::default());
            a.curve = curve.clone();
            let hs = crate::annot::handles(&a, 10.0);
            let nodes = hs.iter().filter(|(h, _)| matches!(h, Handle::Node(_))).count();
            let ctls = hs.iter().filter(|(h, _)| matches!(h, Handle::CtlIn(_) | Handle::CtlOut(_))).count();
            t.check("vectorized pen shows curve points and handles", nodes >= 3 && nodes < 60 && ctls == 2 * nodes - 2, format!("{nodes} points, {ctls} handles"));
            let follows = wave.iter().step_by(10).all(|p| a.hit(*p, 6.0));
            t.check("the curve follows the stroke", follows, String::new());
            // Drag the outgoing handle of point 1: the curve bends, the incoming handle stays opposite.
            let orig = a.clone();
            let n1 = curve[1];
            let target = P::new(n1.c_out.x + 40.0, n1.c_out.y - 60.0);
            crate::annot::drag_curve(&mut a, &orig, Handle::CtlOut(1), target, false);
            let n = a.curve[1];
            let v_out = P::new(n.c_out.x - n.p.x, n.c_out.y - n.p.y);
            let v_in = P::new(n.c_in.x - n.p.x, n.c_in.y - n.p.y);
            let cross = v_out.x * v_in.y - v_out.y * v_in.x;
            let dot = v_out.x * v_in.x + v_out.y * v_in.y;
            let moved = match (&a.shape, &orig.shape) {
                (Shape::Pen { points: p1 }, Shape::Pen { points: p0 }) => p1 != p0,
                _ => false,
            };
            t.check("dragging a handle bends the curve, smoothly", moved && n.c_out.dist(target) < 0.01 && cross.abs() < 1e-2 * (v_out.dist(P::new(0.0, 0.0)) * v_in.dist(P::new(0.0, 0.0))).max(1.0) && dot < 0.0, format!("cross {cross:.3}"));
            // Moving a point carries its handles; the whole stroke can still be moved.
            let orig = a.clone();
            let to = P::new(orig.curve[2].p.x + 30.0, orig.curve[2].p.y);
            crate::annot::drag_curve(&mut a, &orig, Handle::Node(2), to, false);
            t.check("dragging a curve point carries its handles", (a.curve[2].c_in.x - orig.curve[2].c_in.x - 30.0).abs() < 0.01, String::new());
            let before = a.curve[0].p;
            a.translate(P::new(5.0, 7.0));
            t.check("moving the stroke moves its curve", a.curve[0].p.dist(P::new(before.x + 5.0, before.y + 7.0)) < 0.01, String::new());
            let json = serde_json::to_string(&a).unwrap_or_default();
            let back: Option<Annotation> = serde_json::from_str(&json).ok();
            t.check("the curve is saved in projects", back.map(|b| b.curve == a.curve).unwrap_or(false), String::new());

            // Shift: lines turn in 15° steps around their other end.
            let mut l = Annotation::new(2, Shape::Line { a: P::new(0.0, 0.0), b: P::new(100.0, 37.0) }, Style::default());
            crate::annot::snap_angle_step(&mut l, Handle::End);
            let ang = match &l.shape {
                Shape::Line { a, b } => (b.y - a.y).atan2(b.x - a.x).to_degrees(),
                _ => 0.0,
            };
            t.check("Shift turns lines in 15° steps", (ang / 15.0 - (ang / 15.0).round()).abs() < 1e-3, format!("{ang:.2}°"));
        }

        // Collage file names follow the pattern from the settings.
        let cs = crate::settings::CollageSettings { pattern: "Board {count} {layout}".into(), ..Default::default() };
        t.check("collage name pattern", cs.file_name(1, 3, "grid", "jpg") == "Board 3 grid.jpg", cs.file_name(1, 3, "grid", "jpg"));

        // Thumbnail cache limit: oldest files are deleted first.
        {
            use std::time::{Duration, SystemTime};
            let pd = dir.join("thumbs-prune");
            let _ = std::fs::create_dir_all(&pd);
            let base = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
            for i in 0..5u64 {
                let p = pd.join(format!("t{i}.jpg"));
                let _ = std::fs::write(&p, vec![i as u8; 1000]);
                if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&p) {
                    let _ = f.set_modified(base + Duration::from_secs(i * 60));
                }
            }
            crate::services::prune_thumbs(&pd, 3000);
            let left: Vec<String> = std::fs::read_dir(&pd)
                .map(|rd| rd.flatten().filter_map(|e| e.file_name().into_string().ok()).collect())
                .unwrap_or_default();
            let total: u64 = std::fs::read_dir(&pd).map(|rd| rd.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()).unwrap_or(0);
            let oldest_gone = ["t0.jpg", "t1.jpg", "t2.jpg"].iter().all(|n| !left.iter().any(|l| l == n));
            let newest_kept = ["t3.jpg", "t4.jpg"].iter().all(|n| left.iter().any(|l| l == n));
            t.check("thumbnail cache limit deletes oldest first", left.len() == 2 && oldest_gone && newest_kept && total <= 2700, format!("left {left:?}, {total} bytes"));
        }

        // Patch: a dark blemish is replaced from a clean area with matching colour.
        let mut img = image::RgbaImage::from_fn(200, 100, |x, _| image::Rgba([(100 + x / 4) as u8, 120, 140, 255]));
        for y in 40..50 {
            for x in 40..50 {
                img.put_pixel(x, y, image::Rgba([0, 0, 0, 255]));
            }
        }
        let fixed = crate::retouch::patch_apply(&img, R { x: 36.0, y: 36.0, w: 18.0, h: 18.0 }, P::new(0.0, 30.0));
        let c = fixed.get_pixel(45, 45).0;
        t.check("patch removes the blemish", (c[0] as i32 - 111).abs() < 8 && (c[1] as i32 - 120).abs() < 8, format!("{c:?}"));

        // Brush patch: a painted (round) area, replaced only when asked.
        let mut mask = image::GrayImage::new(200, 100);
        for y in 0..100u32 {
            for x in 0..200u32 {
                let d = ((x as f32 - 45.0).powi(2) + (y as f32 - 45.0).powi(2)).sqrt();
                if d < 9.0 {
                    mask.put_pixel(x, y, image::Luma([255]));
                }
            }
        }
        let (x0, y0, crop) = crate::retouch::patch_apply_mask(&img, &mask, (36, 36, 54, 54), P::new(0.0, 30.0));
        let c = crop.get_pixel(45 - x0, 45 - y0).0;
        t.check("brush patch removes the blemish", (c[0] as i32 - 111).abs() < 8 && (c[1] as i32 - 120).abs() < 8, format!("{c:?}"));
    }

    // New in this round: upscaling, sharpness, HDR fix, arrow styles, dates, estimates.
    {
        let small = sample(400, 300, 3);
        let up = imaging::upscale_enhanced(&small, 2.0, 50.0);
        t.check("upscale 2x", up.dimensions() == (800, 600), format!("{:?}", up.dimensions()));
        let up3 = imaging::upscale_enhanced(&small, 3.0, 50.0);
        t.check("upscale 3x", up3.dimensions() == (1200, 900), format!("{:?}", up3.dimensions()));
        // A washed-out picture (grey blacks, low contrast) gets deeper blacks after the HDR fix.
        let washed = image::RgbaImage::from_fn(300, 200, |x, y| {
            let v = 90 + ((x + y) % 120) as u8;
            image::Rgba([v, v.saturating_add(4), v.saturating_add(8), 255])
        });
        let fixed = crate::edit::hdr_fix(&washed).apply(&washed);
        let min_before = washed.pixels().map(|p| p.0[0]).min().unwrap_or(0);
        let min_after = fixed.pixels().map(|p| p.0[0]).min().unwrap_or(0);
        t.check("HDR screenshot fix deepens blacks", min_after + 40 < min_before, format!("{min_before} -> {min_after}"));
        // ...but never burns colours: a saturated red stays unclipped and close in hue.
        let colourful = image::RgbaImage::from_fn(300, 200, |x, y| {
            let v = 60 + ((x + y) % 150) as u8;
            if x < 150 { image::Rgba([v.saturating_add(40), v / 2, v / 3, 255]) } else { image::Rgba([v, v, v, 255]) }
        });
        let out = crate::edit::hdr_fix(&colourful).apply(&colourful);
        let blown = out.pixels().zip(colourful.pixels()).filter(|(o, i)| o.0[0] == 255 && i.0[0] < 230).count();
        let crushed = out.pixels().zip(colourful.pixels()).filter(|(o, i)| o.0[1] == 0 && i.0[1] > 60).count();
        let off = crate::edit::hdr_fix_strength(&washed, 0.0);
        let strong = crate::edit::hdr_fix_strength(&washed, 100.0).apply(&washed);
        let min_strong = strong.pixels().map(|p| p.0[0]).min().unwrap_or(0);
        t.check("HDR slider: 0 = off, 100 stronger than 50", off.is_identity() && min_strong < min_after, format!("min {min_after} (50) → {min_strong} (100)"));
        t.check("HDR screenshot fix does not burn colours", blown == 0 && crushed == 0, format!("{blown} blown, {crushed} crushed"));
        let mut sharp = small.clone();
        imaging::sharpen_smart(&mut sharp, 60.0);
        t.check("sharpness changes edges", sharp != small, String::new());
        let mut st = crate::annot::Style::default();
        for h in crate::annot::ArrowHead::CHOICES {
            st.arrow_head = h;
            st.taper = h == crate::annot::ArrowHead::Barbed;
            let parts = crate::annot::arrow_parts(P::new(0.0, 0.0), P::new(200.0, 50.0), &st, true);
            let expect = if h == crate::annot::ArrowHead::None { 1 } else { 3 };
            t.check(&format!("arrow tip {h:?}"), parts.len() == expect, format!("{} parts", parts.len()));
        }
        // Batch: keep original dates, upscale, estimate.
        let bdir = dir.join("batch-dates");
        let _ = std::fs::create_dir_all(&bdir);
        let srcf = bdir.join("old.png");
        let _ = imaging::encode(&small, &EncodeSettings { format: OutFormat::Png, ..Default::default() }, &Metadata::default()).and_then(|b| imaging::write_atomic(&srcf, &b));
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000);
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&srcf) {
            let _ = f.set_times(std::fs::FileTimes::new().set_modified(old));
        }
        let mut bs = crate::settings::BatchSettings::default();
        bs.keep_dates = true;
        bs.upscale = true;
        bs.upscale_factor = 2.0;
        bs.resize_enabled = false;
        bs.encode.format = OutFormat::Jpeg;
        let item = batch::QueueItem { path: srcf.clone(), root: Some(bdir.clone()), size: 0 };
        let est = batch::estimate_one(&bs, &item);
        let r = batch::process_one(&bs, &item, 0);
        match &r {
            Ok(batch::ItemState::Done { output, w, h, bytes }) => {
                t.check("batch upscale 2x", (*w, *h) == (800, 600), format!("{w}x{h}"));
                let m = std::fs::metadata(output).and_then(|m| m.modified()).ok();
                t.check("batch keeps original date", m == Some(old), format!("{m:?}"));
                let e = est.as_ref().copied().unwrap_or(0) as f64;
                t.check("batch size estimate close", e > *bytes as f64 * 0.4 && e < *bytes as f64 * 2.5, format!("estimate {e} vs real {bytes}"));
            }
            other => t.check("batch upscale/dates", false, format!("{other:?}")),
        }
        // Batch "Replace the original files": the file keeps its dates, attributes,
        // EXIF (with the new pixel size) and its other metadata (XMP).
        {
            let rf = bdir.join("replace_me.jpg");
            // EXIF: IFD0 = Orientation 1 + Exif sub-IFD pointer; sub-IFD = PixelX/YDimension 400 × 300.
            let mut ex: Vec<u8> = b"II*\0".to_vec();
            ex.extend_from_slice(&8u32.to_le_bytes());
            let entry = |v: &mut Vec<u8>, tag: u16, typ: u16, val: u32| {
                v.extend_from_slice(&tag.to_le_bytes());
                v.extend_from_slice(&typ.to_le_bytes());
                v.extend_from_slice(&1u32.to_le_bytes());
                v.extend_from_slice(&val.to_le_bytes());
            };
            ex.extend_from_slice(&2u16.to_le_bytes());
            entry(&mut ex, 0x0112, 3, 1);
            entry(&mut ex, 0x8769, 4, 38);
            ex.extend_from_slice(&0u32.to_le_bytes());
            ex.extend_from_slice(&2u16.to_le_bytes());
            entry(&mut ex, 0xA002, 4, 400);
            entry(&mut ex, 0xA003, 4, 300);
            ex.extend_from_slice(&0u32.to_le_bytes());
            let meta = Metadata { exif: Some(ex), ..Default::default() };
            let jpg = imaging::encode(&small, &EncodeSettings { format: OutFormat::Jpeg, ..Default::default() }, &meta).unwrap_or_default();
            // An XMP block right after the start of the JPEG.
            let xmp = b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta>NINJA-XMP-TEST</x:xmpmeta>";
            let mut with_xmp = jpg[..2].to_vec();
            with_xmp.extend_from_slice(&[0xFF, 0xE1]);
            with_xmp.extend_from_slice(&((xmp.len() + 2) as u16).to_be_bytes());
            with_xmp.extend_from_slice(xmp);
            with_xmp.extend_from_slice(&jpg[2..]);
            let _ = std::fs::write(&rf, &with_xmp);
            if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&rf) {
                let _ = f.set_times(std::fs::FileTimes::new().set_modified(old).set_accessed(old));
            }
            let before = std::fs::metadata(&rf).ok();
            #[cfg(windows)]
            let wpath: Vec<u16> = {
                use std::os::windows::ffi::OsStrExt;
                rf.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
            };
            #[cfg(windows)]
            unsafe {
                use windows_sys::Win32::Storage::FileSystem::*;
                SetFileAttributesW(wpath.as_ptr(), FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_ARCHIVE);
            }
            let mut rs = crate::settings::BatchSettings::default();
            rs.output = crate::settings::OutputMode::Replace;
            rs.keep_dates = false;
            rs.upscale = true;
            rs.upscale_factor = 2.0;
            rs.resize_enabled = false;
            rs.encode.format = OutFormat::Original;
            rs.encode.keep_exif = false; // replacing keeps it anyway
            let item = batch::QueueItem { path: rf.clone(), root: Some(bdir.clone()), size: 0 };
            let r = batch::process_one(&rs, &item, 0);
            let after = std::fs::metadata(&rf).ok();
            let same_dates = match (&before, &after) {
                (Some(b), Some(a)) => b.modified().ok() == a.modified().ok() && b.created().ok() == a.created().ok(),
                _ => false,
            };
            #[cfg(windows)]
            let attrs_kept = unsafe {
                use windows_sys::Win32::Storage::FileSystem::*;
                let a = GetFileAttributesW(wpath.as_ptr());
                let ok = a != INVALID_FILE_ATTRIBUTES && a & FILE_ATTRIBUTE_READONLY != 0 && a & FILE_ATTRIBUTE_HIDDEN != 0;
                SetFileAttributesW(wpath.as_ptr(), FILE_ATTRIBUTE_NORMAL);
                ok
            };
            #[cfg(not(windows))]
            let attrs_kept = true;
            let bytes = std::fs::read(&rf).unwrap_or_default();
            let replaced = matches!(&r, Ok(batch::ItemState::Done { output, w: 800, h: 600, .. }) if *output == rf);
            t.check("Replace originals: same file, new picture", replaced && bytes != with_xmp, format!("{r:?}"));
            t.check("Replace originals keeps created / modified dates", same_dates, format!("{:?} → {:?}", before.and_then(|m| m.modified().ok()), after.as_ref().and_then(|m| m.modified().ok())));
            t.check("Replace originals keeps the file attributes (read-only, hidden)", attrs_kept, String::new());
            let xmp_kept = bytes.windows(14).any(|w| w == b"NINJA-XMP-TEST");
            let dims = exif::Reader::new().read_from_container(&mut std::io::Cursor::new(&bytes)).ok().map(|e| {
                let g = |tag| e.get_field(tag, exif::In::PRIMARY).and_then(|f| f.value.get_uint(0));
                (g(exif::Tag::PixelXDimension), g(exif::Tag::PixelYDimension))
            });
            t.check("Replace originals keeps EXIF (size tags updated) and XMP", xmp_kept && dims == Some((Some(800), Some(600))), format!("xmp {xmp_kept}, exif size {dims:?}"));
        }
        // Old photos: Repair and Colorize.
        {
            use crate::restore::{Hint, Progress, colorize, repair};
            let prog = Progress::new();
            // A yellowed black-and-white print: smooth gradient, sepia tint, dust specks.
            let (w, h) = (240u32, 180u32);
            let mut old = image::RgbaImage::new(w, h);
            for (x, y, p) in old.enumerate_pixels_mut() {
                let v = 0.35 + 0.3 * (x as f32 / w as f32) + 0.05 * (y as f32 / h as f32);
                p.0 = [(v * 255.0 * 1.0) as u8, (v * 255.0 * 0.92) as u8, (v * 255.0 * 0.72) as u8, 255];
            }
            let specks = [(40u32, 40u32, true), (120, 90, true), (200, 60, false), (80, 140, true), (160, 130, false)];
            for &(x, y, dark) in &specks {
                for dy in 0..2 {
                    for dx in 0..2 {
                        old.put_pixel(x + dx, y + dy, if dark { image::Rgba([15, 12, 10, 255]) } else { image::Rgba([250, 248, 240, 255]) });
                    }
                }
            }
            let (fixed, rep) = repair(&old, &prog);
            let neutral = fixed.pixels().all(|p| p.0[0] == p.0[1] && p.0[1] == p.0[2]);
            let around = |x: u32, y: u32| fixed.get_pixel(x + 5, y).0[0] as i32;
            let gone = specks.iter().all(|&(x, y, _)| (fixed.get_pixel(x, y).0[0] as i32 - around(x, y)).abs() < 30);
            t.check("Repair: a yellowed print becomes neutral black-and-white", rep.monochrome && neutral, format!("monochrome {}", rep.monochrome));
            t.check("Repair: dust specks are removed", gone && rep.spot_pixels >= 16, format!("{} spot pixels", rep.spot_pixels));
            let lo = fixed.pixels().map(|p| p.0[0]).min().unwrap_or(0);
            let hi = fixed.pixels().map(|p| p.0[0]).max().unwrap_or(0);
            t.check("Repair: faded contrast is restored", lo < 40 && hi > 215, format!("range {lo}..{hi}"));

            // Sky (bright and smooth from the top) turns blue, mid greys turn warm.
            let mut bw = image::RgbaImage::new(320, 240);
            for (x, y, p) in bw.enumerate_pixels_mut() {
                let v: f32 = if y < 90 {
                    0.9 - 0.08 * (y as f32 / 90.0)
                } else if (100..220).contains(&x) && y < 200 {
                    0.62
                } else {
                    0.3 + 0.15 * (((x * 7 + y * 13) % 5) as f32 / 4.0)
                };
                let g = (v * 255.0) as u8;
                p.0 = [g, g, g, 255];
            }
            let col = colorize(&bw, 1.0, &[], &prog);
            let sky = col.get_pixel(160, 20).0;
            let mid = col.get_pixel(160, 150).0;
            t.check("Colorize: the sky turns blue, mid greys warm", sky[2] > sky[0] + 8 && mid[0] > mid[2] + 8, format!("sky {sky:?} mid {mid:?}"));

            // A colour hint spreads in its area and stops at an edge.
            let mut two = image::RgbaImage::from_pixel(200, 150, image::Rgba([150, 150, 150, 255]));
            for y in 0..150 {
                for x in 98..102 {
                    two.put_pixel(x, y, image::Rgba([20, 20, 20, 255]));
                }
            }
            let hint = Hint { points: vec![(30.0, 40.0), (40.0, 110.0)], width: 6.0, rgb: [220, 30, 30] };
            let hinted = colorize(&two, 1.0, &[hint], &prog);
            let (left, right) = (hinted.get_pixel(70, 75).0, hinted.get_pixel(150, 75).0);
            t.check("Colorize: a colour hint fills its area and stops at the edge", left[0] as i32 - left[1] as i32 > 25 && (right[0] as i32 - right[1] as i32) < (left[0] as i32 - left[1] as i32) / 2, format!("left {left:?} right {right:?}"));
        }
        t.check("program names (closed before an update)", crate::winsys::is_program_name("NinjaSightPro.exe") && crate::winsys::is_program_name("ninjasight-pro.exe") && !crate::winsys::is_program_name("NinjaSightPro-Setup-1.2.17.exe") && !crate::winsys::is_program_name("explorer.exe"), String::new());
        // Size estimate follows the JPEG quality.
        let big = sample(1600, 1200, 4);
        let lo = imaging::estimate_size(&big, 1600, 1200, &EncodeSettings { format: OutFormat::Jpeg, jpeg_quality: 30, ..Default::default() });
        let hi = imaging::estimate_size(&big, 1600, 1200, &EncodeSettings { format: OutFormat::Jpeg, jpeg_quality: 95, ..Default::default() });
        t.check("estimate follows JPEG quality", hi > lo, format!("q30 {lo} / q95 {hi}"));
        // Symbols: every one draws something; glyphs come from installed fonts.
        let mut missing = Vec::new();
        let mut blank = Vec::new();
        for def in crate::symbols::SYMBOLS {
            if !crate::symbols::glyphs_available(def) {
                missing.push(def.id);
            }
            let mut pm = tiny_skia::Pixmap::new(64, 64).unwrap();
            crate::symbols::draw(&mut pm, def.id, 0.0, 0.0, 64.0, 64.0, def.fill, def.border, def.ink, 1.0);
            if pm.data().chunks_exact(4).filter(|p| p[3] > 0).count() < 20 {
                blank.push(def.id);
            }
        }
        t.check(&format!("symbols draw ({})", crate::symbols::SYMBOLS.len()), blank.is_empty(), format!("blank: {blank:?}"));
        // Contact sheet of every symbol (for a visual check).
        let n = crate::symbols::SYMBOLS.len() as u32;
        let cols = 12u32;
        let cell = 88.0f32;
        if let Some(mut sheet) = tiny_skia::Pixmap::new(cols * cell as u32, n.div_ceil(cols) * cell as u32) {
            sheet.fill(tiny_skia::Color::from_rgba8(235, 235, 235, 255));
            for (i, def) in crate::symbols::SYMBOLS.iter().enumerate() {
                let (cx, cy) = ((i as u32 % cols) as f32 * cell, (i as u32 / cols) as f32 * cell);
                crate::symbols::draw(&mut sheet, def.id, cx + 8.0, cy + 8.0, cell - 16.0, cell - 16.0, def.fill, def.border, def.ink, 1.0);
            }
            let _ = crate::render::rgba_from_pixmap(sheet).save(dir.join("symbols.png"));
        }
        t.check("symbol glyphs installed", missing.is_empty(), format!("missing glyphs (drawn as ?): {missing:?}"));
        // Vignette darkens the corners and leaves the centre.
        let grey = image::RgbaImage::from_pixel(400, 300, image::Rgba([200, 200, 200, 255]));
        let st = crate::annot::Style { fill: [0, 0, 0, 200], ..Default::default() };
        let vig = crate::annot::Annotation::new(1, Shape::Vignette { rect: R { x: 50.0, y: 40.0, w: 300.0, h: 220.0 }, softness: 0.5 }, st.clone());
        let out = crate::render::flatten(&grey, &[vig], 400, 300, imaging::Filter::Lanczos, true);
        let (corner, centre) = (out.get_pixel(2, 2).0[0], out.get_pixel(200, 150).0[0]);
        t.check("vignette darkens edges only", corner < 90 && centre > 190, format!("corner {corner}, centre {centre}"));
        // A saved picture keeps the vignette even with "Include annotations" off.
        let grey2 = image::RgbaImage::from_pixel(200, 160, image::Rgba([128, 128, 128, 255]));
        let st2 = crate::annot::Style { fill: [0, 0, 0, 200], ..Default::default() };
        let vig2 = crate::annot::Annotation::new(4, Shape::Vignette { rect: R { x: 0.0, y: 0.0, w: 200.0, h: 160.0 }, softness: 0.5 }, st2);
        let saved = crate::edit::picture_to_save(&grey2, &[vig2], false);
        let (c2, m2) = (saved.get_pixel(2, 2).0[0], saved.get_pixel(100, 80).0[0]);
        let rect_only = crate::annot::Annotation::new(5, Shape::Rect { rect: R { x: 20.0, y: 20.0, w: 60.0, h: 40.0 } }, crate::annot::Style::default());
        let plain = crate::edit::picture_to_save(&grey2, &[rect_only], false);
        t.check("saved picture keeps the vignette even without annotations", c2 < 128 && m2.abs_diff(128) <= 6 && plain == grey2, format!("corner {c2}, centre {m2}"));
        // Magnifier copies the spot enlarged into the lens.
        let mut spot = image::RgbaImage::from_pixel(400, 300, image::Rgba([255, 255, 255, 255]));
        for y in 45..55 {
            for x in 45..55 {
                spot.put_pixel(x, y, image::Rgba([255, 0, 0, 255]));
            }
        }
        let mag = crate::annot::Annotation::new(2, Shape::Magnifier { rect: R { x: 240.0, y: 100.0, w: 120.0, h: 120.0 }, source: P::new(50.0, 50.0), zoom: 4.0 }, crate::annot::Style { width: 2.0, ..Default::default() });
        let out = crate::render::flatten(&spot, &[mag], 400, 300, imaging::Filter::Lanczos, true);
        let lens_c = out.get_pixel(300, 160).0;
        let lens_off = out.get_pixel(300 + 14, 160).0;
        t.check("magnifier enlarges the spot", lens_c[0] > 200 && lens_c[1] < 60 && lens_off[1] < 60, format!("centre {lens_c:?}, 14 px off {lens_off:?}"));
        // Number colour of markers.
        let ms = crate::annot::Style { fill: [20, 20, 20, 255], label_color: [255, 220, 0, 255], ..Default::default() };
        let m = crate::annot::Annotation::new(3, Shape::Marker { center: P::new(50.0, 50.0), radius: 40.0, number: 8 }, ms);
        let sp = crate::render::render_textlike(&m, 1.0).unwrap();
        let yellow = sp.pixmap.data().chunks_exact(4).filter(|p| p[0] > 200 && p[1] > 180 && p[2] < 60).count();
        t.check("marker number colour", yellow > 30, format!("{yellow} yellow px"));
        // System fonts are listed.
        let fams = crate::fonts::families();
        t.check("system fonts listed", fams.len() >= crate::fonts::system_fonts().len().min(5), format!("{} families", fams.len()));
    }

    // Window placement: a maximized window whose client area is not on the work area is moved there.
    {
        use crate::winsys::{main_ex_fix, main_ex_style, plan_window_fix, IRect, WinFix};
        let r = |l, t, r, b| IRect { l, t, r, b };
        let work = r(0, 0, 1920, 1040);
        let ok = plan_window_fix(r(-8, -8, 1928, 1048), work, work, Some(work), true);
        t.check("window placement: client on the work area needs no fix", ok == WinFix::Ok, format!("{ok:?}"));
        let low = r(0, 18, 1920, 1040);
        let fix = plan_window_fix(low, low, work, Some(low), true);
        t.check("window placement: client 18 px below the work area top is moved to the work area", fix == WinFix::Place(work), format!("{fix:?}"));
        let framed = plan_window_fix(r(-8, -8, 1928, 1048), r(0, 18, 1920, 1040), work, None, true);
        t.check("window placement: a window border is kept when correcting", framed == WinFix::Place(r(-8, -26, 1928, 1048)), format!("{framed:?}"));
        let skew = plan_window_fix(work, work, work, Some(r(0, 18, 1920, 1040)), true);
        t.check("window placement: interface rectangle off by 18 px re-syncs", skew == WinFix::Resync(work), format!("{skew:?}"));
        let near = plan_window_fix(work, r(1, 1, 1919, 1040), work, Some(r(0, 2, 1920, 1040)), true);
        t.check("window placement: 1-2 px rounding is tolerated", near == WinFix::Ok, format!("{near:?}"));
        let floating = plan_window_fix(low, low, work, Some(low), false);
        t.check("window placement: a window that is not maximized is left alone", floating == WinFix::Ok, format!("{floating:?}"));
        // The numbers from window-diagnostics.txt of the PC where the video froze (5120x1440, work area 5120x1400):
        // the target comes from the work area only, so a drifted window goes to it and the result needs no second pass.
        let wk = r(0, 0, 5120, 1400);
        let real = plan_window_fix(r(-9, -9, 5129, 1409), wk, wk, Some(wk), true);
        t.check("window placement: real maximized window (client = work area) needs no fix", real == WinFix::Ok, format!("{real:?}"));
        let short = r(0, 0, 5120, 1396);
        let drift = plan_window_fix(r(-9, -9, 5129, 1405), short, wk, Some(short), true);
        t.check("window placement: a drifted window goes back to the work area (border kept)", drift == WinFix::Place(r(-9, -9, 5129, 1409)), format!("{drift:?}"));
        // Transparent modes: WS_EX_TRANSPARENT (0x20) on, nothing else touched; opaque: off again; never WS_EX_LAYERED (0x80000).
        let cur = 0x0004_0100; // WS_EX_APPWINDOW | WS_EX_WINDOWEDGE
        let on = main_ex_style(cur, true);
        let off = main_ex_style(on, false);
        t.check("main window ex-style: transparent adds only WS_EX_TRANSPARENT", on == cur | 0x20 && on & 0x0008_0000 == 0, format!("{on:#x}"));
        t.check("main window ex-style: opaque removes it again, other bits kept", off == cur && main_ex_style(on, true) == on, format!("{off:#x}"));
        // Re-application: winit rewrites the whole ex-style (0x40110 in window-diagnostics.txt) and the bit is gone.
        let wiped = 0x0004_0110;
        t.check("ex-style fix: bit missing in a transparent mode is added back", main_ex_fix(wiped, true) == Some(wiped | 0x20), format!("{:?}", main_ex_fix(wiped, true)));
        t.check("ex-style fix: bit present in a transparent mode needs nothing", main_ex_fix(wiped | 0x20, true).is_none(), String::new());
        t.check("ex-style fix: opaque mode removes a leftover bit once, then nothing", main_ex_fix(wiped | 0x20, false) == Some(wiped) && main_ex_fix(wiped, false).is_none(), String::new());
        let pass = wiped | 0x20 | 0x0008_0000; // winit's own LAYERED | TRANSPARENT click-through
        t.check("ex-style fix: winit's LAYERED|TRANSPARENT state is left alone in both modes", main_ex_fix(pass, true).is_none() && main_ex_fix(pass, false).is_none(), String::new());
        t.check("ex-style fix: a layered window without the bit does not get it (clicks would fall through)", main_ex_fix(wiped | 0x0008_0000, true).is_none(), String::new());
    }

    // 1.3.2: folder order and annotations defaults, and the one-time settings migration.
    {
        use crate::settings::{Settings, SortMode};
        let d = Settings::default();
        t.check("default folder sort is Name ascending", d.sort == SortMode::Name && !d.sort_desc, format!("{:?} desc={}", d.sort, d.sort_desc));
        t.check("default includes annotations in the picture", d.include_annotations, String::new());
        let mut old = serde_json::to_value(Settings::default()).unwrap();
        old["sort"] = serde_json::json!("Modified");
        old["sort_desc"] = serde_json::json!(true);
        old["include_annotations"] = serde_json::json!(false);
        old["migrated"] = serde_json::json!(2);
        let mut s: Settings = serde_json::from_value(old).unwrap();
        s.migrate();
        t.check("old settings switch to Name ascending and include annotations once", s.sort == SortMode::Name && !s.sort_desc && s.include_annotations, format!("{:?} desc={} include={}", s.sort, s.sort_desc, s.include_annotations));
        s.sort = SortMode::Size;
        s.sort_desc = true;
        s.include_annotations = false;
        let mut again: Settings = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        again.migrate();
        t.check("changed folder order and annotation choice are kept after the migration", again.sort == SortMode::Size && again.sort_desc && !again.include_annotations, format!("{:?} desc={} include={}", again.sort, again.sort_desc, again.include_annotations));
    }

    // Instance numbers: the lowest free named mutex is claimed, and a released one is reused.
    #[cfg(windows)]
    {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let prefix = format!("NinjaSightPro.Selftest.{}.{nanos}.", std::process::id());
        let a = crate::instance::claim_in(&prefix);
        let b = crate::instance::claim_in(&prefix);
        let c = crate::instance::claim_in(&prefix);
        let nums: Vec<Option<u32>> = [a.as_ref(), b.as_ref(), c.as_ref()].iter().map(|x| x.as_ref().map(|(n, _)| *n)).collect();
        t.check("instance numbers: three claims give 1, 2, 3", nums == [Some(1), Some(2), Some(3)], format!("{nums:?}"));
        drop(b);
        let d = crate::instance::claim_in(&prefix);
        let dnum = d.as_ref().map(|(n, _)| *n);
        t.check("instance numbers: releasing 2 makes it the next claim", dnum == Some(2), format!("{dnum:?}"));
        drop((a, c, d));
    }

    // Picture prefetch: wanted window around the current picture and the memory budget.
    {
        use crate::services::{budget_keep_count, wanted_window};
        let w = |i, n, f, idle| wanted_window(i, n, f, idle);
        t.check("prefetch window idle forward 5 of 20", w(5, 20, true, true) == [6, 4, 7, 3, 8, 2], format!("{:?}", w(5, 20, true, true)));
        t.check("prefetch window idle backward 5 of 20", w(5, 20, false, true) == [4, 6, 3, 7, 2, 8], format!("{:?}", w(5, 20, false, true)));
        t.check("prefetch window while browsing is next, previous, then the one after next", w(5, 20, true, false) == [6, 4, 7] && w(5, 20, false, false) == [4, 6, 3] && w(0, 3, true, false) == [1, 2], String::new());
        t.check("prefetch window wraps at index 0 of 5", w(0, 5, true, true) == [1, 4, 2, 3], format!("{:?}", w(0, 5, true, true)));
        t.check("prefetch window in a 3-picture folder has no duplicates and no current", w(0, 3, true, true) == [1, 2] && w(1, 3, false, true) == [0, 2] && w(2, 3, true, true) == [0, 1], String::new());
        t.check("prefetch window in tiny folders", w(0, 1, true, true).is_empty() && w(0, 2, true, true) == [1] && w(0, 0, true, true).is_empty(), String::new());
        t.check("budget keeps all that fit", budget_keep_count(&[100, 200, 300], 600) == 3, String::new());
        t.check("budget drops the farthest first", budget_keep_count(&[100, 200, 300, 400], 650) == 3 && budget_keep_count(&[100, 200, 300, 400], 350) == 2, String::new());
        t.check("budget never drops the nearest picture", budget_keep_count(&[900, 100], 50) == 1 && budget_keep_count(&[0, 900, 100], 50) == 1, String::new());
    }

    println!("\n{} passed, {} failed", t.pass, t.fail);
    if t.fail == 0 { 0 } else { 1 }
}
