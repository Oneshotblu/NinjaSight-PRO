mod common;

use ninjasight_thumbs::render_thumbnail;

fn is_accent(p: &image::Rgba<u8>) -> bool {
    let near = |a: u8, b: i32| (a as i32 - b).abs() <= 12;
    near(p[0], 47) && near(p[1], 125) && near(p[2], 225)
}

fn has_accent(img: &image::RgbaImage, x0: u32, y0: u32, x1: u32, y1: u32) -> bool {
    (y0..y1).any(|y| (x0..x1).any(|x| is_accent(img.get_pixel(x, y))))
}

fn check(pvp: &[u8]) {
    let img = render_thumbnail(pvp, 256).unwrap();
    assert_eq!(img.dimensions(), (256, 192));
    assert!(img.pixels().all(|p| p[3] == 255), "must be opaque");
    assert!(has_accent(&img, 128, 96, 256, 192), "badge colour near bottom-right");
    assert!(!has_accent(&img, 0, 0, 128, 96), "no badge colour at top-left");
}

#[test]
fn preview_jpg() {
    check(&common::make_pvp(true));
}

#[test]
fn fallback_to_original_image() {
    check(&common::make_pvp(false));
}

#[test]
fn small_sizes_do_not_panic() {
    for cx in [1, 2, 16, 32, 48] {
        let img = render_thumbnail(&common::make_pvp(true), cx).unwrap();
        assert_eq!(img.width().max(img.height()), cx);
    }
}

#[test]
fn errors_instead_of_panics() {
    assert!(render_thumbnail(b"not a zip", 256).is_err());
    assert!(render_thumbnail(&[], 256).is_err());
    assert!(render_thumbnail(&common::make_pvp(true), 0).is_err());
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file("manifest.json", zip::write::SimpleFileOptions::default()).unwrap();
    let empty = zip.finish().unwrap().into_inner();
    assert!(render_thumbnail(&empty, 256).is_err());
}
