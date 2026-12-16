//! Explorer thumbnail provider for NinjaSight Pro `.pvp` files (in-process COM DLL).
//! Exports only `DllGetClassObject` and `DllCanUnloadNow`; registration is done by the app's installer (HKCU).

mod render;
pub use render::render_thumbnail;

use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use windows::core::{implement, Interface, Ref, BOOL, GUID, HRESULT};
use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_INVALIDARG, E_POINTER, S_FALSE, S_OK,
};
use windows::Win32::Graphics::Gdi::{
    CreateDIBSection, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl, IStream};
use windows::Win32::UI::Shell::PropertiesSystem::{IInitializeWithStream, IInitializeWithStream_Impl};
use windows::Win32::UI::Shell::{IThumbnailProvider, IThumbnailProvider_Impl, WTSAT_RGB, WTS_ALPHATYPE};

/// CLSID of the thumbnail provider, as text (for the installer's registry entries).
pub const CLSID_STR: &str = "{7B3E9C52-4F1A-4D8B-9E26-5C0A1F3D8B71}";
const CLSID_THUMB: GUID = GUID::from_u128(0x7B3E9C52_4F1A_4D8B_9E26_5C0A1F3D8B71);

/// The whole .pvp is read into memory (ZIP needs random access); refuse anything bigger.
const MAX_STREAM: usize = 256 << 20;

/// Live COM objects (provider instances + factories), for `DllCanUnloadNow`.
static LIVE: AtomicUsize = AtomicUsize::new(0);

fn e_fail<T>() -> windows::core::Result<T> {
    Err(E_FAIL.into())
}

#[implement(IThumbnailProvider, IInitializeWithStream)]
struct Provider {
    data: Mutex<Vec<u8>>,
}

impl Provider {
    fn new() -> Self {
        LIVE.fetch_add(1, Ordering::SeqCst);
        Self { data: Mutex::new(Vec::new()) }
    }
}

impl Drop for Provider {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

fn read_stream(stream: &IStream) -> windows::core::Result<Vec<u8>> {
    let mut data = Vec::new();
    let mut chunk = vec![0u8; 1 << 20];
    loop {
        let mut got = 0u32;
        unsafe { stream.Read(chunk.as_mut_ptr() as *mut c_void, chunk.len() as u32, Some(&mut got)).ok()? };
        if got == 0 {
            return Ok(data);
        }
        if data.len() + got as usize > MAX_STREAM {
            return e_fail();
        }
        data.extend_from_slice(&chunk[..got as usize]);
    }
}

impl IInitializeWithStream_Impl for Provider_Impl {
    fn Initialize(&self, pstream: Ref<'_, IStream>, _grfmode: u32) -> windows::core::Result<()> {
        catch_unwind(AssertUnwindSafe(|| {
            let stream = pstream.ok()?;
            let data = read_stream(stream)?;
            *self.data.lock().map_err(|_| windows::core::Error::from(E_FAIL))? = data;
            Ok(())
        }))
        .unwrap_or_else(|_| e_fail())
    }
}

impl IThumbnailProvider_Impl for Provider_Impl {
    fn GetThumbnail(&self, cx: u32, phbmp: *mut HBITMAP, pdwalpha: *mut WTS_ALPHATYPE) -> windows::core::Result<()> {
        catch_unwind(AssertUnwindSafe(|| {
            if phbmp.is_null() || pdwalpha.is_null() {
                return Err(E_POINTER.into());
            }
            let img = {
                let data = self.data.lock().map_err(|_| windows::core::Error::from(E_FAIL))?;
                render_thumbnail(&data, cx.min(4096)).map_err(|_| windows::core::Error::from(E_FAIL))?
            };
            let hbmp = to_hbitmap(&img)?;
            unsafe {
                *phbmp = hbmp;
                *pdwalpha = WTSAT_RGB;
            }
            Ok(())
        }))
        .unwrap_or_else(|_| e_fail())
    }
}

/// 32-bpp top-down DIB section (BGRA), opaque.
fn to_hbitmap(img: &image::RgbaImage) -> windows::core::Result<HBITMAP> {
    let (w, h) = img.dimensions();
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    let hbmp = unsafe { CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)? };
    if bits.is_null() {
        return e_fail();
    }
    let dst = unsafe { std::slice::from_raw_parts_mut(bits as *mut u8, w as usize * h as usize * 4) };
    for (d, s) in dst.chunks_exact_mut(4).zip(img.as_raw().chunks_exact(4)) {
        d.copy_from_slice(&[s[2], s[1], s[0], 255]);
    }
    Ok(hbmp)
}

#[implement(IClassFactory)]
struct Factory;

impl Factory {
    fn new() -> Self {
        LIVE.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for Factory {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Ref<'_, windows::core::IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> windows::core::Result<()> {
        catch_unwind(AssertUnwindSafe(|| {
            if riid.is_null() || ppvobject.is_null() {
                return Err(E_POINTER.into());
            }
            unsafe { *ppvobject = std::ptr::null_mut() };
            if !punkouter.is_null() {
                return Err(CLASS_E_NOAGGREGATION.into());
            }
            let obj: IInitializeWithStream = Provider::new().into();
            unsafe { obj.query(riid, ppvobject).ok() }
        }))
        .unwrap_or_else(|_| e_fail())
    }

    fn LockServer(&self, flock: BOOL) -> windows::core::Result<()> {
        if flock.as_bool() {
            LIVE.fetch_add(1, Ordering::SeqCst);
        } else {
            LIVE.fetch_sub(1, Ordering::SeqCst);
        }
        Ok(())
    }
}

/// # Safety
/// Called by COM with valid (or null) pointers; nulls are rejected.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(rclsid: *const GUID, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    catch_unwind(AssertUnwindSafe(|| unsafe {
        if rclsid.is_null() || riid.is_null() || ppv.is_null() {
            return E_INVALIDARG;
        }
        *ppv = std::ptr::null_mut();
        if *rclsid != CLSID_THUMB {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory: IClassFactory = Factory::new().into();
        factory.query(riid, ppv)
    }))
    .unwrap_or(E_FAIL)
}

#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    catch_unwind(|| if LIVE.load(Ordering::SeqCst) == 0 { S_OK } else { S_FALSE }).unwrap_or(S_FALSE)
}
