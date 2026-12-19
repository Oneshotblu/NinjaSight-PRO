//! Windows platform helpers: monitors, screen capture, a global hotkey thread,
//! administrator elevation and launching other programs.

use image::RgbaImage;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Monitor {
    /// Full monitor rectangle in physical pixels (virtual-screen coordinates).
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// Work area (without the taskbar).
    pub wx: i32,
    pub wy: i32,
    pub ww: i32,
    pub wh: i32,
    pub primary: bool,
}

impl Monitor {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    pub fn label(&self, i: usize) -> String {
        format!("Monitor {}{} ({} × {})", i + 1, if self.primary { " · main" } else { "" }, self.w, self.h)
    }
}

/// A keyboard shortcut usable system-wide ("Ctrl+Shift+X", "F9", "PrintScreen", ...).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub vk: u32,
}

impl Hotkey {
    pub fn parse(s: &str) -> Option<Hotkey> {
        let mut h = Hotkey { ctrl: false, alt: false, shift: false, win: false, vk: 0 };
        for part in s.split('+').map(|p| p.trim()).filter(|p| !p.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => h.ctrl = true,
                "alt" => h.alt = true,
                "shift" => h.shift = true,
                "win" | "windows" | "super" => h.win = true,
                k => h.vk = vk_of(k)?,
            }
        }
        if h.vk == 0 { None } else { Some(h) }
    }
}

fn vk_of(k: &str) -> Option<u32> {
    let k = k.to_ascii_lowercase();
    if k.len() == 1 {
        let c = k.as_bytes()[0];
        if c.is_ascii_alphanumeric() {
            return Some(c.to_ascii_uppercase() as u32);
        }
    }
    if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return Some(0x70 + n - 1);
        }
    }
    Some(match k.as_str() {
        "printscreen" | "print" | "snapshot" | "prtsc" => 0x2C,
        "space" => 0x20,
        "insert" => 0x2D,
        "delete" | "del" => 0x2E,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "escape" | "esc" => 0x1B,
        "tab" => 0x09,
        "enter" | "return" => 0x0D,
        "backspace" => 0x08,
        "pause" => 0x13,
        "scrolllock" => 0x91,
        "plus" | "equals" => 0xBB,
        "minus" => 0xBD,
        "comma" => 0xBC,
        "period" => 0xBE,
        "up" | "arrowup" => 0x26,
        "down" | "arrowdown" => 0x28,
        "left" | "arrowleft" => 0x25,
        "right" | "arrowright" => 0x27,
        _ => return None,
    })
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::{LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    unsafe extern "system" fn enum_cb(hmon: HMONITOR, _hdc: HDC, _rc: *mut RECT, data: LPARAM) -> windows_sys::core::BOOL {
        let out = unsafe { &mut *(data as *mut Vec<Monitor>) };
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if unsafe { GetMonitorInfoW(hmon, &mut mi) } != 0 {
            let (m, w) = (mi.rcMonitor, mi.rcWork);
            out.push(Monitor {
                x: m.left,
                y: m.top,
                w: m.right - m.left,
                h: m.bottom - m.top,
                wx: w.left,
                wy: w.top,
                ww: w.right - w.left,
                wh: w.bottom - w.top,
                primary: mi.dwFlags & MONITORINFOF_PRIMARY != 0,
            });
        }
        1
    }

    pub fn monitors() -> Vec<Monitor> {
        let mut v: Vec<Monitor> = Vec::new();
        unsafe {
            EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(enum_cb), &mut v as *mut Vec<Monitor> as LPARAM);
        }
        // Main monitor first, then left to right.
        v.sort_by_key(|m| (!m.primary, m.x, m.y));
        v
    }

    pub fn virtual_screen() -> (i32, i32, i32, i32) {
        unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
                GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
            )
        }
    }

    pub fn capture(x: i32, y: i32, w: i32, h: i32) -> Result<RgbaImage, String> {
        if w <= 0 || h <= 0 {
            return Err("Empty capture area.".into());
        }
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            if screen.is_null() {
                return Err("The screen could not be read.".into());
            }
            let mem = CreateCompatibleDC(screen);
            let bmp = CreateCompatibleBitmap(screen, w, h);
            let old = SelectObject(mem, bmp as _);
            let ok = BitBlt(mem, 0, 0, w, h, screen, x, y, SRCCOPY | CAPTUREBLT);
            let mut info = BITMAPINFO::default();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            info.bmiHeader.biHeight = -h;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
            let lines = if ok != 0 { GetDIBits(mem, bmp, 0, h as u32, buf.as_mut_ptr() as *mut _, &mut info, DIB_RGB_COLORS) } else { 0 };
            SelectObject(mem, old);
            DeleteObject(bmp as _);
            DeleteDC(mem);
            ReleaseDC(std::ptr::null_mut(), screen);
            if ok == 0 || lines == 0 {
                return Err("The screen could not be captured.".into());
            }
            for p in buf.chunks_exact_mut(4) {
                p.swap(0, 2);
                p[3] = 255;
            }
            RgbaImage::from_raw(w as u32, h as u32, buf).ok_or_else(|| "Capture buffer error.".into())
        }
    }

    pub fn is_elevated() -> bool {
        unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Starts `exe` with administrator rights (Windows shows the UAC prompt).
    pub fn run_elevated(exe: &Path, args: &str) -> Result<(), String> {
        let r = unsafe {
            windows_sys::Win32::UI::Shell::ShellExecuteW(
                std::ptr::null_mut(),
                wide("runas").as_ptr(),
                wide(&exe.display().to_string()).as_ptr(),
                wide(args).as_ptr(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if r as usize > 32 { Ok(()) } else { Err("Administrator rights were not granted.".into()) }
    }

    /// Mouse position in physical screen pixels.
    pub fn cursor_pos() -> Option<(i32, i32)> {
        let mut p = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
        let ok = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p) };
        if ok != 0 { Some((p.x, p.y)) } else { None }
    }

    /// Like `run_elevated`, but waits for the program to finish and returns its exit code.
    pub fn run_elevated_wait(exe: &Path, args: &str) -> Result<u32, String> {
        use windows_sys::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
        use windows_sys::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
        let verb = wide("runas");
        let file = wide(&exe.display().to_string());
        let params = wide(args);
        unsafe {
            let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
            info.fMask = SEE_MASK_NOCLOSEPROCESS;
            info.lpVerb = verb.as_ptr();
            info.lpFile = file.as_ptr();
            info.lpParameters = params.as_ptr();
            info.nShow = SW_SHOWNORMAL;
            if ShellExecuteExW(&mut info) == 0 || info.hProcess.is_null() {
                return Err("Administrator rights were not granted.".into());
            }
            WaitForSingleObject(info.hProcess, INFINITE);
            let mut code: u32 = 1;
            GetExitCodeProcess(info.hProcess, &mut code);
            windows_sys::Win32::Foundation::CloseHandle(info.hProcess);
            Ok(code)
        }
    }

    /// Opens a file or program through the shell (like double-clicking it).
    pub fn shell_open(target: &Path, args: &str) -> Result<(), String> {
        let r = unsafe {
            windows_sys::Win32::UI::Shell::ShellExecuteW(
                std::ptr::null_mut(),
                wide("open").as_ptr(),
                wide(&target.display().to_string()).as_ptr(),
                wide(args).as_ptr(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if r as usize > 32 { Ok(()) } else { Err(format!("{} could not be started.", target.display())) }
    }

    static HOTKEY_THREAD: Mutex<Option<u32>> = Mutex::new(None);
    static PENDING_HOTKEY: Mutex<Option<Hotkey>> = Mutex::new(None);

    fn mods_of(h: Hotkey) -> u32 {
        let mut m = MOD_NOREPEAT;
        if h.ctrl {
            m |= MOD_CONTROL;
        }
        if h.alt {
            m |= MOD_ALT;
        }
        if h.shift {
            m |= MOD_SHIFT;
        }
        if h.win {
            m |= MOD_WIN;
        }
        m
    }

    /// Registers a system-wide shortcut on its own thread. Every press sends `()`
    /// on the returned channel. `set_hotkey` changes it later.
    pub fn start_hotkey_thread(initial: Option<Hotkey>, ctx: eframe::egui::Context) -> crossbeam_channel::Receiver<()> {
        start_hotkey_thread_opt(initial, Some(ctx))
    }

    static REGISTERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    /// True while this process holds the system-wide shortcut.
    pub fn hotkey_registered() -> bool {
        REGISTERED.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn wname(s: &str) -> Vec<u16> {
        format!("Local\\{s}").encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Creates (and keeps for the life of the process) a named marker. Returns
    /// false when another process already holds one with the same name.
    pub fn hold_marker(name: &str) -> bool {
        unsafe {
            let h = windows_sys::Win32::System::Threading::CreateMutexW(std::ptr::null(), 0, wname(name).as_ptr());
            let existed = windows_sys::Win32::Foundation::GetLastError() == windows_sys::Win32::Foundation::ERROR_ALREADY_EXISTS;
            !h.is_null() && !existed
        }
    }

    /// A named marker that is given back when this is dropped (see `take_marker`).
    pub struct MarkerGuard(usize);

    impl Drop for MarkerGuard {
        fn drop(&mut self) {
            if self.0 != 0 {
                unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0 as _) };
            }
        }
    }

    /// Like `hold_marker`, but released on drop. None = another holder (or thread) has it.
    /// If the system refuses to create it at all, the caller is let through (nothing to coordinate with).
    pub fn take_marker(name: &str) -> Option<MarkerGuard> {
        unsafe {
            let h = windows_sys::Win32::System::Threading::CreateMutexW(std::ptr::null(), 0, wname(name).as_ptr());
            let existed = windows_sys::Win32::Foundation::GetLastError() == windows_sys::Win32::Foundation::ERROR_ALREADY_EXISTS;
            if existed {
                windows_sys::Win32::Foundation::CloseHandle(h);
                return None;
            }
            Some(MarkerGuard(h as usize))
        }
    }

    /// Is some process holding the named marker?
    pub fn marker_exists(name: &str) -> bool {
        unsafe {
            let h = windows_sys::Win32::System::Threading::OpenMutexW(0x0010_0000, 0, wname(name).as_ptr());
            if h.is_null() {
                false
            } else {
                windows_sys::Win32::Foundation::CloseHandle(h);
                true
            }
        }
    }

    /// A named signal another process can raise (e.g. "stop").
    pub fn create_signal(name: &str) -> usize {
        unsafe { windows_sys::Win32::System::Threading::CreateEventW(std::ptr::null(), 1, 0, wname(name).as_ptr()) as usize }
    }

    pub fn signal_raised(handle: usize) -> bool {
        handle != 0 && unsafe { windows_sys::Win32::System::Threading::WaitForSingleObject(handle as _, 0) == 0 }
    }

    pub fn raise_signal(name: &str) {
        unsafe {
            let h = windows_sys::Win32::System::Threading::OpenEventW(0x0002, 0, wname(name).as_ptr());
            if !h.is_null() {
                windows_sys::Win32::System::Threading::SetEvent(h);
                windows_sys::Win32::Foundation::CloseHandle(h);
            }
        }
    }

    /// Like `start_hotkey_thread`, also usable without a window (background helper).
    pub fn start_hotkey_thread_opt(initial: Option<Hotkey>, ctx: Option<eframe::egui::Context>) -> crossbeam_channel::Receiver<()> {
        let (tx, rx) = crossbeam_channel::unbounded();
        std::thread::Builder::new()
            .name("hotkey".into())
            .spawn(move || unsafe {
                // Make sure this thread owns a message queue before anything is posted to it.
                let mut msg = MSG::default();
                PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
                *HOTKEY_THREAD.lock().unwrap() = Some(windows_sys::Win32::System::Threading::GetCurrentThreadId());
                let mut wanted: Option<Hotkey> = initial;
                let mut current: Option<Hotkey> = None;
                let apply = |h: Option<Hotkey>, wanted: &mut Option<Hotkey>, current: &mut Option<Hotkey>| {
                    *wanted = h;
                    if current.is_some() {
                        UnregisterHotKey(std::ptr::null_mut(), 1);
                    }
                    *current = None;
                    if let Some(h) = h {
                        if RegisterHotKey(std::ptr::null_mut(), 1, mods_of(h), h.vk) != 0 {
                            *current = Some(h);
                        }
                    }
                    REGISTERED.store(current.is_some(), std::sync::atomic::Ordering::SeqCst);
                };
                apply(initial, &mut wanted, &mut current);
                if let Some(p) = PENDING_HOTKEY.lock().unwrap().take() {
                    apply(Some(p), &mut wanted, &mut current);
                }
                // Burst shortcut (id 2): follows `BURST_WANT`, held only while this thread holds the normal one.
                let mut wanted_b: Option<Hotkey> = None;
                let mut current_b: Option<Hotkey> = None;
                // A minimised program does not repaint, so this thread retries by itself (WM_TIMER).
                SetTimer(std::ptr::null_mut(), 0, 1000, None);
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    match msg.message {
                        WM_HOTKEY if msg.wParam == 2 => {
                            // Starts burst mode, or stops it when it is already running.
                            crate::shotnative::spawn_capture("burst");
                        }
                        WM_HOTKEY => {
                            let _ = tx.send(());
                            if let Some(c) = &ctx {
                                c.request_repaint();
                            }
                        }
                        WM_APP => {
                            let p = PENDING_HOTKEY.lock().unwrap().take();
                            apply(p, &mut wanted, &mut current);
                        }
                        WM_TIMER => {
                            if wanted.is_some() && current.is_none() {
                                apply(wanted, &mut wanted, &mut current);
                            }
                            let want_b = *BURST_WANT.lock().unwrap();
                            if want_b != wanted_b || (current.is_none() && current_b.is_some()) {
                                if current_b.take().is_some() {
                                    UnregisterHotKey(std::ptr::null_mut(), 2);
                                }
                                wanted_b = want_b;
                            }
                            if let (Some(h), None, true) = (wanted_b, current_b, current.is_some()) {
                                if RegisterHotKey(std::ptr::null_mut(), 2, mods_of(h), h.vk) != 0 {
                                    current_b = Some(h);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            })
            .ok();
        rx
    }

    pub fn set_hotkey(h: Option<Hotkey>) {
        *PENDING_HOTKEY.lock().unwrap() = h;
        if let Some(tid) = *HOTKEY_THREAD.lock().unwrap() {
            unsafe {
                PostThreadMessageW(tid, WM_APP, 0, 0);
            }
        }
    }

    static BURST_WANT: Mutex<Option<Hotkey>> = Mutex::new(None);

    /// Burst-mode shortcut wanted (None = off); the hotkey thread applies it within a second.
    pub fn set_burst_hotkey(h: Option<Hotkey>) {
        *BURST_WANT.lock().unwrap() = h;
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    pub fn monitors() -> Vec<Monitor> {
        vec![]
    }
    pub fn virtual_screen() -> (i32, i32, i32, i32) {
        (0, 0, 1920, 1080)
    }
    pub fn capture(_x: i32, _y: i32, _w: i32, _h: i32) -> Result<RgbaImage, String> {
        Err("Screen capture is only available on Windows.".into())
    }
    pub fn is_elevated() -> bool {
        false
    }
    pub fn run_elevated(_exe: &Path, _args: &str) -> Result<(), String> {
        Err("Only available on Windows.".into())
    }
    pub fn cursor_pos() -> Option<(i32, i32)> {
        None
    }
    pub fn run_elevated_wait(_exe: &Path, _args: &str) -> Result<u32, String> {
        Err("Only available on Windows.".into())
    }
    pub fn shell_open(_target: &Path, _args: &str) -> Result<(), String> {
        Err("Only available on Windows.".into())
    }
    pub fn start_hotkey_thread(_initial: Option<Hotkey>, _ctx: eframe::egui::Context) -> crossbeam_channel::Receiver<()> {
        crossbeam_channel::unbounded().1
    }
    pub fn start_hotkey_thread_opt(_initial: Option<Hotkey>, _ctx: Option<eframe::egui::Context>) -> crossbeam_channel::Receiver<()> {
        crossbeam_channel::unbounded().1
    }
    pub fn set_hotkey(_h: Option<Hotkey>) {}
    pub fn set_burst_hotkey(_h: Option<Hotkey>) {}
    pub fn hotkey_registered() -> bool {
        false
    }
    pub fn hold_marker(_name: &str) -> bool {
        true
    }
    pub struct MarkerGuard;
    pub fn take_marker(_name: &str) -> Option<MarkerGuard> {
        Some(MarkerGuard)
    }
    pub fn marker_exists(_name: &str) -> bool {
        false
    }
    pub fn create_signal(_name: &str) -> usize {
        0
    }
    pub fn signal_raised(_handle: usize) -> bool {
        false
    }
    pub fn raise_signal(_name: &str) {}
    pub fn other_instances() -> Vec<u32> {
        Vec::new()
    }
    pub fn close_windows_of(_pids: &[u32]) -> usize {
        0
    }
    pub fn terminate(_pids: &[u32]) -> usize {
        0
    }
}

/// Other running NinjaSight Pro programs (every copy: installed, portable,
/// background helper), never this process and never a setup program.
#[cfg(windows)]
pub fn other_instances() -> Vec<u32> {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    let me = std::process::id();
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok {
            let len = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
            let name = String::from_utf16_lossy(&e.szExeFile[..len]).to_ascii_lowercase();
            if e.th32ProcessID != me && is_program_name(&name) {
                out.push(e.th32ProcessID);
            }
            ok = Process32NextW(snap, &mut e) != 0;
        }
        windows_sys::Win32::Foundation::CloseHandle(snap);
    }
    out
}

/// "ninjasightpro.exe", "ninjasightpro-1.2.16.exe", "ninjasight-pro.exe" — not the setup.
pub fn is_program_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("ninjasight") && n.ends_with(".exe") && !n.contains("setup")
}

/// Asks the windows of these programs to close, as the window's close button
/// does: a window with unsaved work asks first. Returns how many were asked.
#[cfg(windows)]
pub fn close_windows_of(pids: &[u32]) -> usize {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    struct Ctx<'a> {
        pids: &'a [u32],
        n: usize,
    }
    unsafe extern "system" fn each(hwnd: HWND, lp: LPARAM) -> i32 {
        unsafe {
            let c = &mut *(lp as *mut Ctx);
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if c.pids.contains(&pid) && IsWindowVisible(hwnd) != 0 && GetWindow(hwnd, GW_OWNER).is_null() {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
                c.n += 1;
            }
            1
        }
    }
    let mut c = Ctx { pids, n: 0 };
    unsafe {
        EnumWindows(Some(each), &mut c as *mut Ctx as LPARAM);
    }
    c.n
}

/// Ends these programs at once (unsaved work is lost; the automatic recovery
/// copy is kept). Returns how many were ended.
#[cfg(windows)]
pub fn terminate(pids: &[u32]) -> usize {
    use windows_sys::Win32::System::Threading::*;
    let mut n = 0;
    for &pid in pids {
        unsafe {
            let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if !h.is_null() {
                if TerminateProcess(h, 1) != 0 {
                    n += 1;
                }
                windows_sys::Win32::Foundation::CloseHandle(h);
            }
        }
    }
    n
}

#[cfg(not(windows))]
pub use imp::{close_windows_of, other_instances, terminate};

pub use imp::{
    capture, create_signal, cursor_pos, hold_marker, hotkey_registered, is_elevated, marker_exists, monitors, raise_signal, run_elevated, run_elevated_wait, set_burst_hotkey, set_hotkey, shell_open,
    signal_raised, start_hotkey_thread, start_hotkey_thread_opt, take_marker, virtual_screen,
};

/// Marker held by every running NinjaSight window (the background helper then
/// leaves the shortcut to it).
pub const APP_MARKER: &str = "NinjaSightPro.App";
/// Marker of the background screenshot helper (only one runs).
pub const HELPER_MARKER: &str = "NinjaSightPro.ShotHelper";
/// Signal that asks the background helper to stop.
pub const HELPER_STOP: &str = "NinjaSightPro.ShotHelper.Stop";

/// Handle of this process's main window (set every frame), used as the owner of
/// file dialogs and message boxes so they always open in front of it, also when
/// it is pinned "Always on top".
static MAIN_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

pub fn set_main_window(frame: &eframe::Frame) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(h) = frame.window_handle() {
        if let RawWindowHandle::Win32(w) = h.as_raw() {
            MAIN_HWND.store(w.hwnd.get(), std::sync::atomic::Ordering::Relaxed);
        }
    }
}

pub fn main_hwnd() -> isize {
    MAIN_HWND.load(std::sync::atomic::Ordering::Relaxed)
}

/// The main window as a dialog owner.
pub struct DialogOwner;

impl raw_window_handle::HasWindowHandle for DialogOwner {
    fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let h = std::num::NonZeroIsize::new(main_hwnd()).ok_or(raw_window_handle::HandleError::Unavailable)?;
        let raw = raw_window_handle::RawWindowHandle::Win32(raw_window_handle::Win32WindowHandle::new(h));
        // SAFETY: the main window lives as long as the app; dialogs are modal to it.
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(raw) })
    }
}

impl raw_window_handle::HasDisplayHandle for DialogOwner {
    fn display_handle(&self) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        Ok(raw_window_handle::DisplayHandle::windows())
    }
}

/// A native file dialog owned by the main window (always in front of it).
pub fn file_dialog() -> rfd::FileDialog {
    let d = rfd::FileDialog::new();
    if main_hwnd() != 0 { d.set_parent(&DialogOwner) } else { d }
}

/// A native message box owned by the main window.
pub fn message_dialog() -> rfd::MessageDialog {
    let d = rfd::MessageDialog::new();
    if main_hwnd() != 0 { d.set_parent(&DialogOwner) } else { d }
}

/// Index of the monitor containing the point (physical pixels).
pub fn monitor_at(mons: &[Monitor], x: i32, y: i32) -> Option<usize> {
    mons.iter().position(|m| m.contains(x, y))
}

/// Rectangle in screen pixels (same meaning as a Win32 RECT: right/bottom exclusive).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IRect {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

/// What to do about the main window's placement (see `plan_window_fix`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WinFix {
    /// Placement is right.
    Ok,
    /// The client area is not where the work area is: put the WINDOW at this rectangle.
    Place(IRect),
    /// The client area is right but the interface disagrees with it: same rectangle, re-applied.
    Resync(IRect),
}

/// Decides whether a (logically) maximized window really covers the monitor's work area,
/// from rectangles only: `window` (GetWindowRect), `client` (client area in SCREEN
/// coordinates), `work` (rcWork) and the interface's own idea of the client area
/// (`egui_inner`, in pixels). A window that is not meant to be maximized is never corrected.
/// The target always comes from `work` (plus the window's own non-client border), never from
/// the current window rectangle, so a second pass over the result is `Ok`.
pub fn plan_window_fix(window: IRect, client: IRect, work: IRect, egui_inner: Option<IRect>, maximized: bool) -> WinFix {
    if !maximized {
        return WinFix::Ok;
    }
    let off = |a: IRect, b: IRect| (a.l - b.l).abs().max((a.t - b.t).abs()).max((a.r - b.r).abs()).max((a.b - b.b).abs());
    // The window rectangle that leaves the client area exactly on the work area
    // (keeps whatever non-client border the window has).
    let target = IRect { l: work.l - (client.l - window.l), t: work.t - (client.t - window.t), r: work.r + (window.r - client.r), b: work.b + (window.b - client.b) };
    if off(client, work) > 1 {
        WinFix::Place(target)
    } else if egui_inner.map(|e| off(e, client) > 2).unwrap_or(false) {
        WinFix::Resync(target)
    } else {
        WinFix::Ok
    }
}

/// WS_EX_TRANSPARENT: the window is not an occluder for a browser behind it (Chromium ignores it
/// when it decides a video is fully covered), and mouse input still reaches a top-level window.
pub const WS_EX_TRANSPARENT_BIT: u32 = 0x20;

/// The extended style the main window should have: `WS_EX_TRANSPARENT` set while the backdrop is
/// missing or translucent (`transparent`), cleared when it is opaque; every other bit untouched.
pub fn main_ex_style(cur: u32, transparent: bool) -> u32 {
    if transparent { cur | WS_EX_TRANSPARENT_BIT } else { cur & !WS_EX_TRANSPARENT_BIT }
}

/// The new extended style to write when `cur` is not what `main_ex_style` wants, else `None`.
/// winit rewrites the whole GWL_EXSTYLE whenever one of its window flags changes (maximize, always on
/// top, ...) and so wipes our bit; this is checked every frame. A window that has WS_EX_LAYERED is in
/// winit's own click-through state (LAYERED | TRANSPARENT): left alone (adding TRANSPARENT to a layered window
/// that winit did not make click-through would let clicks fall through).
pub fn main_ex_fix(cur: u32, transparent: bool) -> Option<u32> {
    if cur & 0x0008_0000 != 0 {
        return None;
    }
    Some(main_ex_style(cur, transparent)).filter(|w| *w != cur)
}

/// Gives the window the extended style `main_ex_fix` wants (a cheap read when nothing is to be done).
/// Returns the style before and after when it changed it. No WS_EX_LAYERED here.
#[cfg(windows)]
pub fn apply_main_ex_style(hwnd: isize, transparent: bool) -> Option<(u32, u32)> {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER};
    let h = hwnd as HWND;
    unsafe {
        let cur = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let want = main_ex_fix(cur, transparent)?;
        SetWindowLongPtrW(h, GWL_EXSTYLE, want as isize);
        SetWindowPos(h, std::ptr::null_mut(), 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        Some((cur, want))
    }
}

/// What Windows says about a window: its rectangle, its client area in screen
/// coordinates, the monitor it is on, its DPI and its style bits.
#[cfg(windows)]
pub struct WinGeom {
    pub window: IRect,
    pub client: IRect,
    pub monitor: IRect,
    pub work: IRect,
    pub dpi: u32,
    pub style: u32,
    pub ex_style: u32,
    /// IsZoomed: Windows' own idea of "maximized".
    pub zoomed: bool,
}

#[cfg(windows)]
pub fn window_geom(hwnd: isize) -> Option<WinGeom> {
    use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{ClientToScreen, GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowLongPtrW, GetWindowRect, IsZoomed, GWL_EXSTYLE, GWL_STYLE};
    let h = hwnd as HWND;
    let zero = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let (mut w, mut c, mut o) = (zero, zero, POINT { x: 0, y: 0 });
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        if GetWindowRect(h, &mut w) == 0 || GetClientRect(h, &mut c) == 0 || ClientToScreen(h, &mut o) == 0 {
            return None;
        }
        if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi) == 0 {
            return None;
        }
        let r = |r: RECT| IRect { l: r.left, t: r.top, r: r.right, b: r.bottom };
        Some(WinGeom {
            window: r(w),
            client: IRect { l: o.x, t: o.y, r: o.x + c.right - c.left, b: o.y + c.bottom - c.top },
            monitor: r(mi.rcMonitor),
            work: r(mi.rcWork),
            dpi: GetDpiForWindow(h),
            style: GetWindowLongPtrW(h, GWL_STYLE) as u32,
            ex_style: GetWindowLongPtrW(h, GWL_EXSTYLE) as u32,
            zoomed: IsZoomed(h) != 0,
        })
    }
}

/// Puts the window at `r` (no activation, no z-order change) and makes Windows
/// recompute its frame. With `strip_caption` a leftover caption is removed first
/// (winit keeps WS_CAPTION on undecorated windows and hides it in WM_NCCALCSIZE).
#[cfg(windows)]
pub fn place_window(hwnd: isize, r: IRect, strip_caption: bool) -> bool {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_STYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER, WS_CAPTION};
    let h = hwnd as HWND;
    unsafe {
        let st = GetWindowLongPtrW(h, GWL_STYLE);
        if strip_caption && st & WS_CAPTION as isize != 0 {
            SetWindowLongPtrW(h, GWL_STYLE, st & !(WS_CAPTION as isize));
        }
        SetWindowPos(h, std::ptr::null_mut(), r.l, r.t, r.r - r.l, r.b - r.t, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED) != 0
    }
}
