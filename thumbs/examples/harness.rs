//! In-process COM check of the built DLL: LoadLibrary -> DllGetClassObject -> IInitializeWithStream
//! -> IThumbnailProvider::GetThumbnail, then dump the bitmap to target\harness.png.
//! Run `cargo build --release` first, then `cargo run --release --example harness`.

#[path = "../tests/common/mod.rs"]
mod common;

use std::ffi::c_void;
use windows::core::{Interface, GUID, HRESULT, PCSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Gdi::{GetObjectW, BITMAP};
use windows::Win32::System::Com::{
    CoInitializeEx, IClassFactory, COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Shell::PropertiesSystem::IInitializeWithStream;
use windows::Win32::UI::Shell::{IThumbnailProvider, SHCreateMemStream, WTSAT_RGB, WTS_ALPHATYPE};

type GetClassObject = unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;
type CanUnload = unsafe extern "system" fn() -> HRESULT;

fn main() {
    let dll = concat!(env!("CARGO_MANIFEST_DIR"), "\\target\\release\\ninjasight_thumbs.dll");
    assert!(std::path::Path::new(dll).exists(), "build the DLL first: cargo build --release");
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let wide: Vec<u16> = dll.encode_utf16().chain([0]).collect();
        let module: HMODULE = LoadLibraryW(windows::core::PCWSTR(wide.as_ptr())).expect("LoadLibraryW");
        let get_class: GetClassObject =
            std::mem::transmute(GetProcAddress(module, PCSTR(b"DllGetClassObject\0".as_ptr())).expect("export DllGetClassObject"));
        let can_unload: CanUnload =
            std::mem::transmute(GetProcAddress(module, PCSTR(b"DllCanUnloadNow\0".as_ptr())).expect("export DllCanUnloadNow"));

        let clsid = GUID::try_from(ninjasight_thumbs::CLSID_STR.trim_matches(|c| c == '{' || c == '}')).expect("CLSID_STR");
        let mut raw: *mut c_void = std::ptr::null_mut();
        get_class(&clsid, &IClassFactory::IID, &mut raw).ok().expect("DllGetClassObject");
        let factory = IClassFactory::from_raw(raw);

        // A foreign CLSID must be refused.
        let mut other: *mut c_void = std::ptr::null_mut();
        assert!(get_class(&GUID::from_u128(1), &IClassFactory::IID, &mut other).is_err());

        let init: IInitializeWithStream = factory.CreateInstance(None).expect("CreateInstance");
        let pvp = common::make_pvp(true);
        let stream = SHCreateMemStream(Some(&pvp)).expect("SHCreateMemStream");
        init.Initialize(&stream, STGM_READ.0).expect("Initialize");
        let thumb: IThumbnailProvider = init.cast().expect("cast IThumbnailProvider");

        let mut hbmp = Default::default();
        let mut alpha = WTS_ALPHATYPE::default();
        thumb.GetThumbnail(256, &mut hbmp, &mut alpha).expect("GetThumbnail");
        assert_eq!(alpha, WTSAT_RGB);

        let mut bm = BITMAP::default();
        let got = GetObjectW(hbmp.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut c_void));
        assert!(got > 0, "GetObjectW");
        println!("HBITMAP {}x{} bpp={}", bm.bmWidth, bm.bmHeight, bm.bmBitsPixel);
        assert_eq!((bm.bmWidth, bm.bmHeight.abs(), bm.bmBitsPixel), (256, 192, 32));

        // Dump BGRA -> RGBA PNG.
        let (w, h) = (bm.bmWidth as usize, bm.bmHeight.unsigned_abs() as usize);
        let bgra = std::slice::from_raw_parts(bm.bmBits as *const u8, w * h * 4);
        let rgba: Vec<u8> = bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
        let out = concat!(env!("CARGO_MANIFEST_DIR"), "\\target\\harness.png");
        let mut enc = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(out).unwrap()), w as u32, h as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&rgba).unwrap();
        println!("wrote {out}");

        // Garbage input must come back as an error, not a crash.
        let bad: IInitializeWithStream = factory.CreateInstance(None).unwrap();
        let junk = SHCreateMemStream(Some(b"definitely not a pvp")).unwrap();
        bad.Initialize(&junk, STGM_READ.0).unwrap();
        let bad_thumb: IThumbnailProvider = bad.cast().unwrap();
        let mut h2 = Default::default();
        assert!(bad_thumb.GetThumbnail(256, &mut h2, &mut alpha).is_err());
        println!("garbage input -> error OK");

        // Everything released -> DLL may unload.
        drop((thumb, init, bad_thumb, bad, factory));
        println!("DllCanUnloadNow = {:?} (S_OK expected)", can_unload());
        assert_eq!(can_unload(), HRESULT(0));
    }
    println!("HARNESS OK");
}
