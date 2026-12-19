//! Burst screenshot mode (`--shot burst`, own process): the area is chosen on the live
//! screen (same drag rules as the normal overlay: left = free, Shift = square, right =
//! ratios with a red frame, middle = paper sizes with a green frame), then every left
//! click inside it saves a picture of exactly that area while the video keeps running.
//!
//! No bitmap is frozen. Three small topmost windows, all excluded from screen captures:
//! a click catcher (layered, alpha 1: invisible but it receives the clicks; it covers only
//! the area, or the whole screen while choosing), a thin coloured frame OUTSIDE the area
//! (a ring-shaped window, mouse-transparent) and a small bar (counter, folder, Change area,
//! Stop). Pictures are grabbed at the click and encoded on a worker thread, in click order.
//! Pressing the shortcut / menu entry again, Stop or Esc ends it (the second process just
//! raises a stop signal for the first).

use std::path::{Path, PathBuf};

/// One burst session at a time, in every process (a second start stops the first).
pub const BURST_MARKER: &str = "NinjaSightPro.Burst";
pub const BURST_STOP: &str = "NinjaSightPro.Burst.Stop";
/// Thickness of the coloured frame, drawn outside the area so it is never in the pictures.
pub const FRAME: i32 = 3;

/// (x0, y0, x1, y1), x1 / y1 exclusive.
pub type Rect = (i32, i32, i32, i32);

/// Is the point inside the area (the only place a click takes a picture)?
pub fn in_area(a: Rect, p: (i32, i32)) -> bool {
    p.0 >= a.0 && p.0 < a.2 && p.1 >= a.1 && p.1 < a.3
}

/// Outer rectangle of the frame: the area grown by `t` on every side.
pub fn frame_rect(a: Rect, t: i32) -> Rect {
    (a.0 - t, a.1 - t, a.2 + t, a.3 + t)
}

/// Is the point on the frame (inside its outer rectangle, never inside the area)?
pub fn in_frame(a: Rect, t: i32, p: (i32, i32)) -> bool {
    in_area(frame_rect(a, t), p) && !in_area(a, p)
}

/// File for picture number `n` of a session: "<base> 001.png", "<base> 002.png"…
/// A number whose file already exists is skipped. Returns the path and the number used.
pub fn burst_path(folder: &Path, base: &str, ext: &str, n: u32, exists: &dyn Fn(&Path) -> bool) -> (PathBuf, u32) {
    let mut n = n.max(1);
    loop {
        let p = folder.join(format!("{base} {n:03}.{ext}"));
        if !exists(&p) {
            return (p, n);
        }
        n += 1;
    }
}

/// Starts burst mode in this process (or stops the one already running).
pub fn run() -> i32 {
    #[cfg(windows)]
    {
        imp::run()
    }
    #[cfg(not(windows))]
    {
        1
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::settings::Settings;
    use crate::shotnative::{Snap, shape_rect};
    use crate::winsys;
    use image::RgbaImage;
    use std::cell::RefCell;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const B_CHANGE: usize = 1;
    const B_STOP: usize = 2;
    const HINT: &str = "BURST MODE  -  drag the area to capture; the screen stays live\nLeft drag = free  ·  Shift = square  ·  RIGHT drag = ratios 3:2, 16:9… (red)  ·  MIDDLE drag = paper sizes (green)  ·  Esc = cancel";

    fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
        r as u32 | (g as u32) << 8 | (b as u32) << 16
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct State {
        /// Virtual screen (x, y, w, h) and the monitors.
        v: Rect,
        mons: Vec<winsys::Monitor>,
        catch: HWND,
        ring: HWND,
        bar: HWND,
        font: HFONT,
        stop: usize,
        /// Choosing: the drag (anchor, pointer) and its button's snapping.
        drag: Option<((i32, i32), (i32, i32))>,
        snap: Snap,
        /// Some = a session is running on this area (screen pixels).
        area: Option<Rect>,
        ring_rect: Option<Rect>,
        ring_color: COLORREF,
        flash_until: Option<Instant>,
        last_input: Instant,
        clicks: u32,
        tx: crossbeam_channel::Sender<RgbaImage>,
        failed: Arc<AtomicU32>,
        folder_name: String,
        hint: String,
        bar_label: String,
        bar_label_rect: RECT,
        bar_buttons: Vec<(usize, String, RECT)>,
        hover: Option<usize>,
    }

    thread_local! {
        static ST: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    /// Runs `f` on the state unless it is already in use (a window message sent while a handler runs).
    fn st<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
        ST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
    }

    fn mon_rect(s: &State, p: (i32, i32)) -> Rect {
        winsys::monitor_at(&s.mons, p.0, p.1)
            .and_then(|i| s.mons.get(i).copied())
            .map(|m| (m.x, m.y, m.x + m.w, m.y + m.h))
            .unwrap_or((s.v.0, s.v.1, s.v.0 + s.v.2, s.v.1 + s.v.3))
    }

    /// The rectangle of the running drag, kept inside the monitor where it started.
    fn drag_rect(s: &State) -> Option<(Rect, Option<&'static str>)> {
        let (a, b) = s.drag?;
        let square = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
        let (x0, y0, x1, y1, l) = shape_rect(a, b, square, s.snap);
        let m = mon_rect(s, a);
        Some(((x0.max(m.0), y0.max(m.1), x1.min(m.2), y1.min(m.3)), l))
    }

    unsafe fn place_ring(s: &mut State, r: Option<Rect>) {
        unsafe {
            let r = r.filter(|r| r.2 > r.0 && r.3 > r.1);
            if r == s.ring_rect {
                return;
            }
            s.ring_rect = r;
            let Some(r) = r else {
                ShowWindow(s.ring, SW_HIDE);
                return;
            };
            let o = frame_rect(r, FRAME);
            let (w, h) = (o.2 - o.0, o.3 - o.1);
            SetWindowPos(s.ring, std::ptr::null_mut(), o.0, o.1, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            // Ring-shaped window: the hole is the area itself.
            let outer = CreateRectRgn(0, 0, w, h);
            let inner = CreateRectRgn(FRAME, FRAME, w - FRAME, h - FRAME);
            CombineRgn(outer, outer, inner, RGN_DIFF);
            DeleteObject(inner as HGDIOBJ);
            SetWindowRgn(s.ring, outer, 1);
            InvalidateRect(s.ring, std::ptr::null(), 0);
        }
    }

    unsafe fn set_ring_color(s: &mut State, c: COLORREF) {
        if s.ring_color != c {
            s.ring_color = c;
            unsafe { InvalidateRect(s.ring, std::ptr::null(), 0) };
        }
    }

    fn bar_label(s: &State) -> String {
        let n = s.clicks;
        let failed = s.failed.load(Relaxed);
        let lost = if failed > 0 { format!("  ·  {failed} failed") } else { String::new() };
        format!("●  {n} {}  ·  {}{lost}", if n == 1 { "shot" } else { "shots" }, s.folder_name)
    }

    unsafe fn text_size(hdc: HDC, text: &str) -> (i32, i32) {
        unsafe {
            let t: Vec<u16> = text.encode_utf16().collect();
            let mut size = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(hdc, t.as_ptr(), t.len() as i32, &mut size);
            (size.cx, size.cy)
        }
    }

    /// Lays the bar out (hint text while choosing, counter + buttons in a session) and puts it
    /// on the screen: top centre of the monitor under the mouse, or next to the area.
    unsafe fn place_bar(s: &mut State) {
        unsafe {
            let hdc = GetDC(s.bar);
            let old = SelectObject(hdc, s.font as HGDIOBJ);
            let (w, h);
            s.bar_buttons.clear();
            match s.area {
                None => {
                    let t: Vec<u16> = s.hint.encode_utf16().collect();
                    let mut r = RECT { left: 0, top: 0, right: 640, bottom: 0 };
                    DrawTextW(hdc, t.as_ptr(), t.len() as i32, &mut r, DT_CALCRECT | DT_WORDBREAK);
                    (w, h) = (r.right + 28, r.bottom + 18);
                }
                Some(_) => {
                    let (pad, gap) = (8, 8);
                    s.bar_label = bar_label(s);
                    let (tw, th) = text_size(hdc, &s.bar_label);
                    let bh = th + 8;
                    h = bh + pad * 2;
                    s.bar_label_rect = RECT { left: pad, top: pad, right: pad + tw, bottom: pad + bh };
                    let mut x = pad + tw + 16;
                    for (id, t) in [(B_CHANGE, "Change area"), (B_STOP, "Stop")] {
                        let bw = text_size(hdc, t).0 + 24;
                        s.bar_buttons.push((id, t.to_string(), RECT { left: x, top: pad, right: x + bw, bottom: pad + bh }));
                        x += bw + gap;
                    }
                    w = x - gap + pad;
                }
            }
            SelectObject(hdc, old);
            ReleaseDC(s.bar, hdc);
            let (x, y) = match s.area {
                None => {
                    let (cx, cy) = winsys::cursor_pos().unwrap_or((s.v.0, s.v.1));
                    let m = mon_rect(s, (cx, cy));
                    (m.0 + ((m.2 - m.0 - w) / 2).max(0), m.1 + 16)
                }
                Some(a) => {
                    let m = mon_rect(s, (a.0, a.1));
                    let x = (a.2 - w).clamp(m.0, (m.2 - w).max(m.0));
                    let below = a.3 + FRAME + 6;
                    let above = a.1 - FRAME - 6 - h;
                    if below + h <= m.3 {
                        (x, below)
                    } else if above >= m.1 {
                        (x, above)
                    } else {
                        // No room outside (area fills the screen): inside, top-left (the bar is never captured).
                        (a.0 + 8, a.1 + 8)
                    }
                }
            };
            SetWindowPos(s.bar, std::ptr::null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            InvalidateRect(s.bar, std::ptr::null(), 1);
        }
    }

    /// Back to choosing an area: the catcher covers the whole screen again.
    unsafe fn enter_select(s: &mut State) {
        unsafe {
            s.area = None;
            s.drag = None;
            s.hint = HINT.to_string();
            s.last_input = Instant::now();
            let (x, y, w, h) = s.v;
            SetWindowPos(s.catch, std::ptr::null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            place_ring(s, None);
            place_bar(s);
        }
    }

    /// The area is chosen: the catcher shrinks to it, the frame goes around it, the bar next to it.
    unsafe fn enter_run(s: &mut State, a: Rect) {
        unsafe {
            s.area = Some(a);
            s.drag = None;
            SetWindowPos(s.catch, std::ptr::null_mut(), a.0, a.1, a.2 - a.0, a.3 - a.1, SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            set_ring_color(s, rgb(76, 154, 255));
            place_ring(s, Some(a));
            place_bar(s);
        }
    }

    /// A click inside the area: grab it now (live content), the worker saves it.
    unsafe fn click(s: &mut State, a: Rect) {
        unsafe {
            match winsys::capture(a.0, a.1, a.2 - a.0, a.3 - a.1) {
                Ok(img) => {
                    let _ = s.tx.send(img);
                    s.clicks += 1;
                }
                Err(_) => {
                    s.failed.fetch_add(1, Relaxed);
                }
            }
            set_ring_color(s, rgb(255, 225, 60));
            s.flash_until = Some(Instant::now() + Duration::from_millis(140));
        }
    }

    unsafe fn drag_view(s: &mut State) {
        unsafe {
            let Some((r, label)) = drag_rect(s) else { return };
            set_ring_color(s, match s.snap {
                Snap::Ratio => rgb(235, 52, 52),
                Snap::Paper => rgb(40, 200, 90),
                Snap::Free => rgb(76, 154, 255),
            });
            place_ring(s, Some(r));
            let size = match label {
                Some(l) => format!("{} × {} px  ·  {l}", r.2 - r.0, r.3 - r.1),
                None => format!("{} × {} px", r.2 - r.0, r.3 - r.1),
            };
            let hint = format!("{HINT}\n{size}");
            if hint != s.hint {
                s.hint = hint;
                place_bar(s);
            }
        }
    }

    unsafe fn mouse_down(hwnd: HWND, s: &mut State, msg: u32, p: (i32, i32)) {
        unsafe {
            s.last_input = Instant::now();
            if let Some(a) = s.area {
                if msg == WM_LBUTTONDOWN && in_area(a, p) {
                    click(s, a);
                }
                return;
            }
            if s.drag.is_some() {
                return;
            }
            s.snap = match msg {
                WM_RBUTTONDOWN => Snap::Ratio,
                WM_MBUTTONDOWN => Snap::Paper,
                _ => Snap::Free,
            };
            s.drag = Some((p, p));
            SetCapture(hwnd);
        }
    }

    unsafe fn mouse_up(s: &mut State, msg: u32) {
        unsafe {
            let snap = match msg {
                WM_RBUTTONUP => Snap::Ratio,
                WM_MBUTTONUP => Snap::Paper,
                _ => Snap::Free,
            };
            if s.drag.is_none() || s.snap != snap {
                return;
            }
            let r = drag_rect(s).map(|r| r.0);
            s.drag = None;
            ReleaseCapture();
            match r {
                Some(r) if r.2 - r.0 >= 8 && r.3 - r.1 >= 8 => enter_run(s, r),
                _ => {
                    place_ring(s, None);
                    s.hint = HINT.to_string();
                    place_bar(s);
                }
            }
        }
    }

    /// Every 30 ms: stop signal, Esc, end of the click flash, bar buttons under the mouse, counter text.
    unsafe fn tick(s: &mut State) {
        unsafe {
            let esc = GetAsyncKeyState(VK_ESCAPE as i32) < 0;
            // A forgotten "choose" screen (it blocks the clicks of the whole desktop) closes itself.
            let idle = s.area.is_none() && s.last_input.elapsed() > Duration::from_secs(120);
            if esc || idle || winsys::signal_raised(s.stop) {
                PostQuitMessage(0);
                return;
            }
            if s.flash_until.is_some_and(|t| Instant::now() >= t) {
                s.flash_until = None;
                set_ring_color(s, rgb(76, 154, 255));
            }
            if s.area.is_some() {
                let mut p = POINT { x: 0, y: 0 };
                GetCursorPos(&mut p);
                let mut wr: RECT = std::mem::zeroed();
                GetWindowRect(s.bar, &mut wr);
                let (cx, cy) = (p.x - wr.left, p.y - wr.top);
                let hover = s.bar_buttons.iter().find(|(_, _, r)| cx >= r.left && cx < r.right && cy >= r.top && cy < r.bottom).map(|b| b.0);
                if hover != s.hover {
                    s.hover = hover;
                    InvalidateRect(s.bar, std::ptr::null(), 0);
                }
                if bar_label(s) != s.bar_label {
                    place_bar(s);
                }
            }
        }
    }

    fn lo_hi(lp: LPARAM) -> (i32, i32) {
        ((lp & 0xFFFF) as u16 as i16 as i32, ((lp >> 16) & 0xFFFF) as u16 as i16 as i32)
    }

    unsafe fn screen_pt(hwnd: HWND, lp: LPARAM) -> (i32, i32) {
        let (x, y) = lo_hi(lp);
        let mut p = POINT { x, y };
        unsafe { ClientToScreen(hwnd, &mut p) };
        (p.x, p.y)
    }

    unsafe extern "system" fn catch_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe {
            match msg {
                WM_ERASEBKGND => 1,
                WM_SETCURSOR => {
                    SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_CROSS));
                    1
                }
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                    let p = screen_pt(hwnd, lp);
                    st(|s| mouse_down(hwnd, s, msg, p));
                    0
                }
                WM_MOUSEMOVE => {
                    let p = screen_pt(hwnd, lp);
                    st(|s| {
                        if let Some((a, _)) = s.drag {
                            s.last_input = Instant::now();
                            s.drag = Some((a, p));
                            drag_view(s);
                        }
                    });
                    0
                }
                WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
                    st(|s| mouse_up(s, msg));
                    0
                }
                WM_TIMER => {
                    st(|s| tick(s));
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
    }

    unsafe extern "system" fn ring_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe {
            match msg {
                // Clicks on the thin frame go to the program below.
                WM_NCHITTEST => HTTRANSPARENT as LRESULT,
                WM_ERASEBKGND => 1,
                WM_PAINT => {
                    let mut ps: PAINTSTRUCT = std::mem::zeroed();
                    let hdc = BeginPaint(hwnd, &mut ps);
                    let br = CreateSolidBrush(st(|s| s.ring_color).unwrap_or(rgb(76, 154, 255)));
                    let mut rc: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut rc);
                    FillRect(hdc, &rc, br);
                    DeleteObject(br as HGDIOBJ);
                    EndPaint(hwnd, &ps);
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
    }

    unsafe fn paint_bar(hwnd: HWND) {
        unsafe {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            st(|s| {
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let bg = CreateSolidBrush(rgb(24, 25, 28));
                FillRect(hdc, &rc, bg);
                DeleteObject(bg as HGDIOBJ);
                let edge = CreateSolidBrush(rgb(76, 154, 255));
                FrameRect(hdc, &rc, edge);
                DeleteObject(edge as HGDIOBJ);
                let old = SelectObject(hdc, s.font as HGDIOBJ);
                SetBkMode(hdc, TRANSPARENT as _);
                SetTextColor(hdc, rgb(255, 255, 255));
                if s.area.is_none() {
                    let t: Vec<u16> = s.hint.encode_utf16().collect();
                    let mut r = RECT { left: rc.left + 14, top: rc.top + 9, right: rc.right - 14, bottom: rc.bottom - 9 };
                    DrawTextW(hdc, t.as_ptr(), t.len() as i32, &mut r, DT_WORDBREAK);
                } else {
                    let t: Vec<u16> = s.bar_label.encode_utf16().collect();
                    let mut r = s.bar_label_rect;
                    DrawTextW(hdc, t.as_ptr(), t.len() as i32, &mut r, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                    for (id, text, r) in &s.bar_buttons {
                        let bg = match (*id, s.hover == Some(*id)) {
                            (B_STOP, true) => rgb(190, 50, 45),
                            (_, true) => rgb(70, 73, 80),
                            _ => rgb(42, 44, 49),
                        };
                        let br = CreateSolidBrush(bg);
                        FillRect(hdc, r, br);
                        DeleteObject(br as HGDIOBJ);
                        let t: Vec<u16> = text.encode_utf16().collect();
                        let mut rr = *r;
                        DrawTextW(hdc, t.as_ptr(), t.len() as i32, &mut rr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                    }
                }
                SelectObject(hdc, old);
            });
            EndPaint(hwnd, &ps);
        }
    }

    unsafe extern "system" fn bar_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe {
            match msg {
                WM_ERASEBKGND => 1,
                WM_PAINT => {
                    paint_bar(hwnd);
                    0
                }
                WM_SETCURSOR => {
                    SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_ARROW));
                    1
                }
                WM_LBUTTONDOWN => {
                    let (x, y) = lo_hi(lp);
                    st(|s| {
                        let hit = s.bar_buttons.iter().find(|(_, _, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom).map(|b| b.0);
                        match hit {
                            Some(B_CHANGE) => enter_select(s),
                            Some(_) => PostQuitMessage(0),
                            None => {}
                        }
                    });
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
    }

    unsafe fn make_class(name: &str, proc_: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT) -> Vec<u16> {
        unsafe {
            let class = wide(name);
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(proc_),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null()),
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class.as_ptr(),
            };
            RegisterClassW(&wc);
            class
        }
    }

    /// A hidden topmost window that never takes the focus and is never part of a capture.
    unsafe fn make_window(class: &[u16], ex: u32) -> HWND {
        unsafe {
            let h = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | ex,
                class.as_ptr(),
                wide("NinjaSight Pro burst").as_ptr(),
                WS_POPUP,
                0,
                0,
                16,
                16,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            );
            if !h.is_null() {
                SetWindowDisplayAffinity(h, 0x11); // WDA_EXCLUDEFROMCAPTURE
            }
            h
        }
    }

    pub fn run() -> i32 {
        // Already running: this start is the "stop" (shortcut or menu pressed again).
        let Some(lock) = winsys::take_marker(BURST_MARKER) else {
            winsys::raise_signal(BURST_STOP);
            return 0;
        };
        let stop = winsys::create_signal(BURST_STOP);
        let settings = Settings::load();
        if !settings.shot.burst.enabled {
            return 0;
        }
        unsafe {
            windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let folder = settings.shot.burst_folder();
        let folder_name = folder.file_name().map(|n| n.to_string_lossy().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| folder.display().to_string());
        let (tx, rx) = crossbeam_channel::unbounded::<RgbaImage>();
        let failed = Arc::new(AtomicU32::new(0));
        // Worker: encodes and writes in click order, numbering the files 001, 002…
        let worker = {
            let (failed, shot) = (failed.clone(), settings.shot.clone());
            let base = chrono::Local::now().format("Burst %Y-%m-%d %H-%M-%S").to_string();
            let folder = folder.clone();
            std::thread::spawn(move || {
                let _ = std::fs::create_dir_all(&folder);
                let ext = if shot.png { "png" } else { "jpg" };
                let mut n = 1;
                for img in rx {
                    let img = if shot.hdr_fix { crate::edit::hdr_fix_strength(&img, shot.hdr_strength.clamp(0.0, 100.0).round()).apply(&img) } else { img };
                    let (path, used) = burst_path(&folder, &base, ext, n, &|p| p.exists());
                    n = used + 1;
                    if crate::screenshot::write(&img, &path, shot.quality).is_err() {
                        failed.fetch_add(1, Relaxed);
                    }
                }
            })
        };
        let v = winsys::virtual_screen();
        unsafe {
            let catch_class = make_class("NinjaSightBurstCatch", catch_proc);
            let ring_class = make_class("NinjaSightBurstRing", ring_proc);
            let bar_class = make_class("NinjaSightBurstBar", bar_proc);
            // Created in this order: the bar ends on top, the catcher at the bottom.
            let catch = make_window(&catch_class, WS_EX_LAYERED);
            let ring = make_window(&ring_class, 0);
            let bar = make_window(&bar_class, 0);
            if catch.is_null() || ring.is_null() || bar.is_null() {
                return 1;
            }
            // Alpha 1 of 255: invisible, but it still receives the clicks.
            SetLayeredWindowAttributes(catch, 0, 1, LWA_ALPHA);
            let font = CreateFontW(-16, 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
            ST.with(|c| {
                *c.borrow_mut() = Some(State {
                    v,
                    mons: winsys::monitors(),
                    catch,
                    ring,
                    bar,
                    font,
                    stop,
                    drag: None,
                    snap: Snap::Free,
                    area: None,
                    ring_rect: None,
                    ring_color: rgb(76, 154, 255),
                    flash_until: None,
                    last_input: Instant::now(),
                    clicks: 0,
                    tx,
                    failed,
                    folder_name,
                    hint: HINT.to_string(),
                    bar_label: String::new(),
                    bar_label_rect: RECT { left: 0, top: 0, right: 0, bottom: 0 },
                    bar_buttons: Vec::new(),
                    hover: None,
                });
            });
            st(|s| enter_select(s));
            SetTimer(catch, 1, 30, None);
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            for h in [bar, ring, catch] {
                DestroyWindow(h);
            }
            DeleteObject(font as HGDIOBJ);
        }
        // Dropping the state closes the channel; the worker finishes the queue, then we leave.
        ST.with(|c| c.borrow_mut().take());
        let _ = worker.join();
        drop(lock);
        0
    }
}
