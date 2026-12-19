//! Direct screen capture (`--shot area|whole|monitor|monitor:N|menu`): no
//! NinjaSight window is opened. The screen is captured at its real resolution
//! (per-monitor DPI aware, physical pixels), frozen in a light native overlay
//! drawn 1:1, an area is dragged (live W × H px; right button: snapping to 1:1,
//! 3:2, 4:3, 16:9, 32:9…, red frame; middle button: paper sizes, green frame). The
//! finished area can be moved (drag inside) and resized (8 grab points); a bar at
//! its bottom-right, following it, offers Save in “<folder>”, Save as, Copy, Edit
//! and Quick Share.

pub fn run(mode: &str) -> i32 {
    if mode == "burst" {
        return crate::burst::run();
    }
    #[cfg(windows)]
    {
        imp::run(mode)
    }
    #[cfg(not(windows))]
    {
        let _ = mode;
        1
    }
}

/// Self-test: (width of the main monitor as the capture sees it, real width of
/// its display mode). They must match, or captures would be scaled down.
pub fn resolution_check() -> (i32, u32) {
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let seen = crate::winsys::monitors().iter().find(|m| m.primary).map(|m| m.w).unwrap_or(0);
        let mut dm: windows_sys::Win32::Graphics::Gdi::DEVMODEW = std::mem::zeroed();
        dm.dmSize = std::mem::size_of::<windows_sys::Win32::Graphics::Gdi::DEVMODEW>() as u16;
        windows_sys::Win32::Graphics::Gdi::EnumDisplaySettingsW(std::ptr::null(), windows_sys::Win32::Graphics::Gdi::ENUM_CURRENT_SETTINGS, &mut dm);
        (seen, dm.dmPelsWidth)
    }
    #[cfg(not(windows))]
    (0, 0)
}

/// Lets the next process started by us take the keyboard focus (overlay keys).
pub fn allow_foreground() {
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX);
    }
}

/// Marker held while the capture overlay is open: one capture at a time, in every process.
pub const CAPTURE_MARKER: &str = "NinjaSightPro.Shot";

/// Starts the direct capture (`--shot <arg>`) in its own process. No window, no UI frame
/// and nothing to wait for: the shortcut thread, the helper and the menu all use this.
pub fn spawn_capture(arg: &str) -> bool {
    allow_foreground();
    std::process::Command::new(crate::explorer::exe_path()).args(["--shot", arg]).spawn().is_ok()
}

const RATIOS: [(f32, &str); 12] = [
    (1.0, "1:1"),
    (3.0 / 2.0, "3:2"),
    (2.0 / 3.0, "2:3"),
    (4.0 / 3.0, "4:3"),
    (3.0 / 4.0, "3:4"),
    (16.0 / 9.0, "16:9"),
    (9.0 / 16.0, "9:16"),
    (5.0 / 4.0, "5:4"),
    (4.0 / 5.0, "4:5"),
    (16.0 / 10.0, "16:10"),
    (21.0 / 9.0, "21:9"),
    (32.0 / 9.0, "32:9"),
];

/// Common paper sizes (width / height), portrait and landscape: the middle-button
/// drag always gives one of these (A4, A3, A5 share the same shape).
pub const PAPERS: [(f32, &str); 8] = [
    (210.0 / 297.0, "A4 / A3 / A5 · portrait"),
    (297.0 / 210.0, "A4 / A3 / A5 · landscape"),
    (8.5 / 11.0, "Letter · portrait"),
    (11.0 / 8.5, "Letter · landscape"),
    (8.5 / 14.0, "Legal · portrait"),
    (14.0 / 8.5, "Legal · landscape"),
    (11.0 / 17.0, "Tabloid 11×17 · portrait"),
    (17.0 / 11.0, "Tabloid 11×17 · landscape"),
];

/// How a screenshot area drag is shaped: left button = free, right button =
/// common photo/screen ratios (red frame), middle button = paper sizes (green frame).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Snap {
    Free,
    Ratio,
    Paper,
}

/// Nearest paper shape for a width/height ratio.
pub fn nearest_paper(r: f32) -> (f32, &'static str) {
    let mut best = PAPERS[0];
    for p in PAPERS {
        if (r / p.0).ln().abs() < (r / best.0).ln().abs() {
            best = p;
        }
    }
    best
}

/// The 8 grab points of a selection (x0, y0, x1, y1): top-left, top, top-right,
/// right, bottom-right, bottom, bottom-left, left.
pub fn handle_points(r: (i32, i32, i32, i32)) -> [(i32, i32); 8] {
    let (x0, y0, x1, y1) = r;
    let (cx, cy) = ((x0 + x1) / 2, (y0 + y1) / 2);
    [(x0, y0), (cx, y0), (x1, y0), (x1, cy), (x1, y1), (cx, y1), (x0, y1), (x0, cy)]
}

/// Grab point under `p` (within `tol` pixels), if any.
pub fn handle_at(r: (i32, i32, i32, i32), p: (i32, i32), tol: i32) -> Option<u8> {
    // Corners first: on a tiny selection they win over the edge middles.
    [0u8, 2, 4, 6, 1, 3, 5, 7].into_iter().find(|&i| {
        let (hx, hy) = handle_points(r)[i as usize];
        (p.0 - hx).abs() <= tol && (p.1 - hy).abs() <= tol
    })
}

/// Selection after dragging grab point `kind` (0..=7, see `handle_points`) or
/// moving the whole area (`kind` 8) by (dx, dy), kept inside `bounds` (w, h).
pub fn adjust_rect(kind: u8, r: (i32, i32, i32, i32), dx: i32, dy: i32, bounds: (i32, i32)) -> (i32, i32, i32, i32) {
    let (bw, bh) = bounds;
    let (mut x0, mut y0, mut x1, mut y1) = r;
    if kind >= 8 {
        let (w, h) = (x1 - x0, y1 - y0);
        let nx = (x0 + dx).clamp(0, (bw - w).max(0));
        let ny = (y0 + dy).clamp(0, (bh - h).max(0));
        return (nx, ny, nx + w, ny + h);
    }
    if matches!(kind, 0 | 6 | 7) {
        x0 += dx;
    }
    if matches!(kind, 2 | 3 | 4) {
        x1 += dx;
    }
    if matches!(kind, 0 | 1 | 2) {
        y0 += dy;
    }
    if matches!(kind, 4 | 5 | 6) {
        y1 += dy;
    }
    let (x0, x1) = (x0.clamp(0, bw), x1.clamp(0, bw));
    let (y0, y1) = (y0.clamp(0, bh), y1.clamp(0, bh));
    // Dragging an edge past the opposite one flips the area instead of breaking it.
    let (mut ax, mut bx) = (x0.min(x1), x0.max(x1));
    let (mut ay, mut by) = (y0.min(y1), y0.max(y1));
    if bx - ax < 4 {
        if bx + 4 <= bw { bx = ax + 4 } else { ax = bx - 4 }
    }
    if by - ay < 4 {
        if by + 4 <= bh { by = ay + 4 } else { ay = by - 4 }
    }
    (ax, ay, bx, by)
}

/// Groups the indices of `parts` into lines: a part joins the current line
/// while the line stays within `max_w` (widths measured, `sep_w` between two
/// parts); a part wider than `max_w` stays alone on its line.
pub fn wrap_parts(parts: &[&str], widths: &[i32], sep_w: i32, max_w: i32) -> Vec<Vec<usize>> {
    let mut lines: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    let mut used = 0;
    for (i, _) in parts.iter().enumerate() {
        let w = widths.get(i).copied().unwrap_or(0);
        let add = if cur.is_empty() { w } else { used + sep_w + w };
        if !cur.is_empty() && add > max_w {
            lines.push(std::mem::take(&mut cur));
            used = w;
        } else {
            used = add;
        }
        cur.push(i);
        if cur.len() == 1 && used > max_w {
            lines.push(std::mem::take(&mut cur));
            used = 0;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// Exact width/height of a ratio or paper label ("16:9", "Letter · portrait"…).
pub fn label_ratio(name: &str) -> Option<f32> {
    RATIOS.iter().chain(PAPERS.iter()).find(|(_, n)| *n == name).map(|(r, _)| *r)
}

/// Like `adjust_rect`, but a grab point keeps the width/height `ratio`: a corner
/// pivots on the opposite corner, an edge point on the opposite edge (centred),
/// and the area shrinks to stay on the screen.
pub fn adjust_rect_keep(kind: u8, r: (i32, i32, i32, i32), dx: i32, dy: i32, bounds: (i32, i32), ratio: f32) -> (i32, i32, i32, i32) {
    if kind >= 8 {
        return adjust_rect(kind, r, dx, dy, bounds);
    }
    let ratio = ratio.clamp(0.01, 100.0);
    let (bw, bh) = (bounds.0 as f32, bounds.1 as f32);
    let (x0, y0, x1, y1) = (r.0 as f32, r.1 as f32, r.2 as f32, r.3 as f32);
    let (dx, dy) = (dx as f32, dy as f32);
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (nx0, ny0, nx1, ny1) = match kind {
        0 | 2 | 4 | 6 => {
            // Corner: the opposite corner stays put.
            let (ax, px) = if matches!(kind, 0 | 6) { (x1, x0 + dx) } else { (x0, x1 + dx) };
            let (ay, py) = if matches!(kind, 0 | 2) { (y1, y0 + dy) } else { (y0, y1 + dy) };
            let sx = if px >= ax { 1.0 } else { -1.0 };
            let sy = if py >= ay { 1.0 } else { -1.0 };
            let (mut w, mut h) = ((px - ax).abs(), (py - ay).abs());
            if w / ratio >= h { h = w / ratio } else { w = h * ratio }
            // Room left on the screen in that direction.
            let room_w = if sx > 0.0 { bw - ax } else { ax };
            let room_h = if sy > 0.0 { bh - ay } else { ay };
            let k = (room_w / w.max(1.0)).min(room_h / h.max(1.0)).min(1.0);
            let (w, h) = ((w * k).max(4.0), (h * k).max(4.0));
            let (ex, ey) = (ax + sx * w, ay + sy * h);
            (ax.min(ex), ay.min(ey), ax.max(ex), ay.max(ey))
        }
        1 | 5 => {
            // Top or bottom edge: the other edge stays, the width follows, centred.
            let (ay, py) = if kind == 1 { (y1, y0 + dy) } else { (y0, y1 + dy) };
            let sy = if py >= ay { 1.0 } else { -1.0 };
            let mut h = (py - ay).abs();
            let room_h = if sy > 0.0 { bh - ay } else { ay };
            h = h.min(room_h).min(bw / ratio).max(4.0);
            let w = (h * ratio).max(4.0);
            let left = (cx - w / 2.0).clamp(0.0, (bw - w).max(0.0));
            let ey = ay + sy * h;
            (left, ay.min(ey), left + w, ay.max(ey))
        }
        _ => {
            // Left or right edge: the other edge stays, the height follows, centred.
            let (ax, px) = if kind == 7 { (x1, x0 + dx) } else { (x0, x1 + dx) };
            let sx = if px >= ax { 1.0 } else { -1.0 };
            let mut w = (px - ax).abs();
            let room_w = if sx > 0.0 { bw - ax } else { ax };
            w = w.min(room_w).min(bh * ratio).max(4.0);
            let h = (w / ratio).max(4.0);
            let top = (cy - h / 2.0).clamp(0.0, (bh - h).max(0.0));
            let ex = ax + sx * w;
            (ax.min(ex), top, ax.max(ex), top + h)
        }
    };
    (nx0.round() as i32, ny0.round() as i32, nx1.round() as i32, ny1.round() as i32)
}

/// Rectangle from the drag (anchor `a`, pointer `b`): free, square with Shift,
/// snapped to a common photo ratio when close (`Snap::Ratio`, right button) or
/// always shaped as the nearest paper size (`Snap::Paper`, middle button).
/// Returns (x0, y0, x1, y1, label).
pub fn shape_rect(a: (i32, i32), b: (i32, i32), square: bool, snap: Snap) -> (i32, i32, i32, i32, Option<&'static str>) {
    let (w, h) = ((b.0 - a.0).abs(), (b.1 - a.1).abs());
    let sx = if b.0 >= a.0 { 1 } else { -1 };
    let sy = if b.1 >= a.1 { 1 } else { -1 };
    let mk = |w: i32, h: i32| {
        let (x0, x1) = if sx > 0 { (a.0, a.0 + w) } else { (a.0 - w, a.0) };
        let (y0, y1) = if sy > 0 { (a.1, a.1 + h) } else { (a.1 - h, a.1) };
        (x0, y0, x1, y1)
    };
    if snap == Snap::Paper && w >= 8 && h >= 8 {
        let (q, name) = nearest_paper(w as f32 / h as f32);
        let nh = (w as f32 / q).round() as i32;
        let (x0, y0, x1, y1) = mk(w, nh);
        return (x0, y0, x1, y1, Some(name));
    }
    if square {
        let s = w.min(h);
        let (x0, y0, x1, y1) = mk(s, s);
        return (x0, y0, x1, y1, Some("1:1"));
    }
    if snap == Snap::Ratio && w >= 8 && h >= 8 {
        let r = w as f32 / h as f32;
        let best = RATIOS.iter().filter(|(q, _)| ((r - q).abs() / q) < 0.035).min_by(|x, y| ((r - x.0).abs() / x.0).total_cmp(&((r - y.0).abs() / y.0)));
        if let Some((q, name)) = best {
            let nh = (w as f32 / q).round() as i32;
            let (x0, y0, x1, y1) = mk(w, nh);
            return (x0, y0, x1, y1, Some(name));
        }
    }
    let (x0, y0, x1, y1) = mk(w, h);
    (x0, y0, x1, y1, None)
}

#[cfg(windows)]
mod imp {
    use crate::settings::Settings;
    use crate::winsys;
    use image::RgbaImage;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const ACT_SAVE: usize = 1;
    const ACT_SAVE_AS: usize = 2;
    const ACT_COPY: usize = 3;
    const ACT_EDIT: usize = 4;
    const ACT_SHARE: usize = 5;
    const ACT_AGAIN: usize = 6;
    const ACT_CANCEL: usize = 7;
    /// Switch in the bar: the grab points keep the area's ratio (does not close the overlay).
    const ACT_RATIO: usize = 8;

    struct State {
        w: i32,
        h: i32,
        vx: i32,
        vy: i32,
        bright: HDC,
        dim: HDC,
        font: HFONT,
        drag: Option<((i32, i32), (i32, i32))>,
        /// Button of the drag: left = free, right = ratios (red), middle = paper (green).
        snap_drag: crate::shotnative::Snap,
        sel: Option<(i32, i32, i32, i32)>,
        label: Option<&'static str>,
        result: Option<(usize, (i32, i32, i32, i32))>,
        auto_copy: bool,
        full: *const RgbaImage,
        /// Off-screen frame: everything is drawn here first, then copied to the
        /// window in one go (no flicker, no tearing of the frame while dragging).
        back: HDC,
        back_bmp: HBITMAP,
        /// Monitors (cached: asking Windows on every paint slows the drag down).
        mons: Vec<winsys::Monitor>,
        /// What the last paint drew besides the picture (frame + size label, hint),
        /// so only the parts that change are repainted.
        last_dirty: Option<RECT>,
        hint_rect: Option<RECT>,
        hint_monitor: Option<usize>,
        /// Moving (8) or resizing by a grab point (0..=7) the finished selection:
        /// (kind, mouse at the start, selection at the start).
        adjust: Option<(u8, (i32, i32), (i32, i32, i32, i32))>,
        /// Button of the action bar under the mouse.
        bar_hover: Option<usize>,
        /// Text of the quick-save button (Save in “folder”).
        save_text: String,
        /// Smaller font of the action bar.
        bar_font: HFONT,
        /// Small font of the hint line (wraps to the monitor width).
        hint_font: HFONT,
        /// "Keep ratio" switch: on by default after a right or middle drag, off after a left drag.
        keep_ratio: bool,
        /// Width/height kept while resizing with the switch on.
        ratio: f32,
    }

    /// Ratio to keep for the current area: the exact snapped ratio when it has
    /// one, otherwise its present shape.
    fn area_ratio(s: &State) -> f32 {
        let from_label = s.label.and_then(crate::shotnative::label_ratio);
        from_label.or_else(|| s.sel.map(|(x0, y0, x1, y1)| (x1 - x0).max(1) as f32 / (y1 - y0).max(1) as f32)).unwrap_or(1.0)
    }

    /// Buttons of the action bar shown at the bottom-right of the finished selection.
    fn bar_items(s: &State) -> [(usize, String); 8] {
        [
            (ACT_RATIO, "Keep ratio".into()),
            (ACT_SAVE, s.save_text.clone()),
            (ACT_SAVE_AS, "Save as…".into()),
            (ACT_COPY, "Copy".into()),
            (ACT_EDIT, "Edit".into()),
            (ACT_SHARE, "Quick Share".into()),
            (ACT_AGAIN, "Select again".into()),
            (ACT_CANCEL, "Cancel".into()),
        ]
    }

    /// Size of `text` in the action-bar font.
    unsafe fn bar_text_size(s: &State, text: &str) -> (i32, i32) {
        unsafe {
            let old = SelectObject(s.back, s.bar_font as HGDIOBJ);
            let t: Vec<u16> = text.encode_utf16().collect();
            let mut size = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(s.back, t.as_ptr(), t.len() as i32, &mut size);
            SelectObject(s.back, old);
            (size.cx, size.cy)
        }
    }

    /// The action bar (whole box) and its buttons, under the bottom-right corner
    /// of the selection (inside it when there is no room below), kept on the
    /// monitor of that corner. Follows the selection when it moves or changes size.
    unsafe fn bar_layout(s: &State) -> Option<(RECT, Vec<(usize, String, RECT)>)> {
        if s.drag.is_some() {
            return None;
        }
        let (_, y0, x1, y1) = s.sel?;
        let items = bar_items(s);
        let (pad, gap) = (6, 4);
        let mut sizes = Vec::new();
        let mut total = pad * 2 - gap;
        let mut bh = 0;
        for (id, t) in &items {
            let (tw, th) = unsafe { bar_text_size(s, t) };
            // The switch has a tick box before its text.
            let extra = if *id == ACT_RATIO { 22 } else { 0 };
            sizes.push(tw + 24 + extra);
            total += tw + 24 + extra + gap;
            bh = bh.max(th + 14);
        }
        let box_h = bh + pad * 2;
        // Monitor of the bottom-right corner (the virtual screen may have holes).
        let corner = (x1 - 1 + s.vx, y1 - 1 + s.vy);
        let (mx0, my0, mx1, my1) = winsys::monitor_at(&s.mons, corner.0, corner.1)
            .and_then(|i| s.mons.get(i).copied())
            .map(|m| (m.x - s.vx, m.y - s.vy, m.x - s.vx + m.w, m.y - s.vy + m.h))
            .unwrap_or((0, 0, s.w, s.h));
        let right = x1.min(mx1 - 4).max(mx0 + total + 4);
        let left = right - total;
        let mut top = y1 + 10;
        if top + box_h > my1 - 4 {
            // No room below: inside the selection, at its bottom-right.
            top = (y1 - box_h - 10).max(my0 + 4).max(y0.min(my1 - box_h - 4));
        }
        let bar = RECT { left, top, right, bottom: top + box_h };
        let mut x = left + pad;
        let mut out = Vec::new();
        for ((id, t), w) in items.into_iter().zip(sizes) {
            out.push((id, t, RECT { left: x, top: top + pad, right: x + w, bottom: top + pad + bh }));
            x += w + gap;
        }
        Some((bar, out))
    }

    unsafe fn draw_bar(s: &State, b: HDC) {
        unsafe {
            let Some((bar, buttons)) = bar_layout(s) else { return };
            let br = CreateSolidBrush(rgb(24, 25, 28));
            FillRect(b, &bar, br);
            DeleteObject(br as HGDIOBJ);
            let old_brush = SelectObject(b, GetStockObject(NULL_BRUSH));
            let pen = CreatePen(PS_SOLID, 1, rgb(76, 154, 255));
            let old_pen = SelectObject(b, pen as HGDIOBJ);
            Rectangle(b, bar.left, bar.top, bar.right, bar.bottom);
            SelectObject(b, old_pen);
            SelectObject(b, old_brush);
            DeleteObject(pen as HGDIOBJ);
            let old_font = SelectObject(b, s.bar_font as HGDIOBJ);
            SetBkMode(b, TRANSPARENT as _);
            SetTextColor(b, rgb(255, 255, 255));
            for (id, t, r) in buttons {
                let hover = s.bar_hover == Some(id);
                let bg = match (id, hover) {
                    (ACT_RATIO, h) if s.keep_ratio => if h { rgb(45, 160, 95) } else { rgb(30, 130, 75) },
                    (ACT_SAVE, false) => rgb(46, 120, 230),
                    (ACT_SAVE, true) => rgb(76, 150, 255),
                    (ACT_CANCEL, true) => rgb(190, 50, 45),
                    (_, true) => rgb(70, 73, 80),
                    _ => rgb(42, 44, 49),
                };
                let br = CreateSolidBrush(bg);
                FillRect(b, &r, br);
                DeleteObject(br as HGDIOBJ);
                let w: Vec<u16> = t.encode_utf16().collect();
                let mut rr = r;
                if id == ACT_RATIO {
                    // Tick box, ticked when the switch is on.
                    let cy = (r.top + r.bottom) / 2;
                    let bx = RECT { left: r.left + 10, top: cy - 7, right: r.left + 24, bottom: cy + 7 };
                    let white = CreateSolidBrush(rgb(255, 255, 255));
                    FrameRect(b, &bx, white);
                    DeleteObject(white as HGDIOBJ);
                    if s.keep_ratio {
                        let tick = CreatePen(PS_SOLID, 2, rgb(255, 255, 255));
                        let old = SelectObject(b, tick as HGDIOBJ);
                        MoveToEx(b, bx.left + 3, cy, std::ptr::null_mut());
                        LineTo(b, bx.left + 6, cy + 3);
                        LineTo(b, bx.right - 3, cy - 4);
                        SelectObject(b, old);
                        DeleteObject(tick as HGDIOBJ);
                    }
                    rr.left += 22;
                }
                DrawTextW(b, w.as_ptr(), w.len() as i32, &mut rr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            }
            SelectObject(b, old_font);
        }
    }

    unsafe fn draw_handles(b: HDC, r: (i32, i32, i32, i32)) {
        unsafe {
            let br = CreateSolidBrush(rgb(255, 255, 255));
            let edge = CreateSolidBrush(rgb(46, 120, 230));
            for (hx, hy) in crate::shotnative::handle_points(r) {
                let outer = RECT { left: hx - 5, top: hy - 5, right: hx + 5, bottom: hy + 5 };
                FillRect(b, &outer, edge);
                let inner = RECT { left: hx - 3, top: hy - 3, right: hx + 3, bottom: hy + 3 };
                FillRect(b, &inner, br);
            }
            DeleteObject(br as HGDIOBJ);
            DeleteObject(edge as HGDIOBJ);
        }
    }

    /// What is under the mouse once the selection is finished.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Hit {
        Button(usize),
        Handle(u8),
        Inside,
        Outside,
    }

    unsafe fn hit_test(s: &State, p: (i32, i32)) -> Hit {
        if s.drag.is_some() {
            return Hit::Outside;
        }
        let Some(sel) = s.sel else { return Hit::Outside };
        if let Some((_, buttons)) = unsafe { bar_layout(s) } {
            for (id, _, r) in buttons {
                if p.0 >= r.left && p.0 < r.right && p.1 >= r.top && p.1 < r.bottom {
                    return Hit::Button(id);
                }
            }
        }
        if let Some(h) = crate::shotnative::handle_at(sel, p, 8) {
            return Hit::Handle(h);
        }
        if p.0 > sel.0 && p.0 < sel.2 && p.1 > sel.1 && p.1 < sel.3 {
            return Hit::Inside;
        }
        Hit::Outside
    }

    /// Runs a button of the action bar (or its key).
    unsafe fn do_action(hwnd: HWND, id: usize) {
        unsafe {
            match id {
                ACT_RATIO => {
                    let bar = ST.with(|st| {
                        let mut st = st.borrow_mut();
                        let s = st.as_mut()?;
                        s.keep_ratio = !s.keep_ratio;
                        if s.keep_ratio {
                            s.ratio = area_ratio(s);
                        }
                        bar_layout(s).map(|(b, _)| b)
                    });
                    invalidate(hwnd, bar);
                }
                ACT_AGAIN => {
                    ST.with(|st| {
                        if let Some(s) = st.borrow_mut().as_mut() {
                            s.sel = None;
                            s.label = None;
                            s.bar_hover = None;
                            s.adjust = None;
                            s.keep_ratio = false;
                        }
                    });
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                ACT_CANCEL => {
                    DestroyWindow(hwnd);
                }
                id => {
                    let (has, auto_copy) = ST.with(|st| st.borrow().as_ref().map(|s| (s.sel.is_some(), s.auto_copy)).unwrap_or((false, false)));
                    if !has {
                        return;
                    }
                    if id == ACT_COPY || auto_copy {
                        copy_selection(hwnd);
                    }
                    ST.with(|st| {
                        if let Some(s) = st.borrow_mut().as_mut() {
                            if let Some(r) = s.sel {
                                s.result = Some((id, r));
                            }
                        }
                    });
                    DestroyWindow(hwnd);
                }
            }
        }
    }

    thread_local! {
        static ST: RefCell<Option<State>> = const { RefCell::new(None) };
        static LAST_INPUT: std::cell::Cell<std::time::Instant> = std::cell::Cell::new(std::time::Instant::now());
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
        r as u32 | (g as u32) << 8 | (b as u32) << 16
    }

    /// Crosshair pointer in the blue of the selection frame, with a thin dark
    /// edge so it stays visible on light and dark backgrounds (made once).
    pub(super) fn blue_cross() -> HCURSOR {
        thread_local! {
            static CUR: std::cell::Cell<HCURSOR> = const { std::cell::Cell::new(std::ptr::null_mut()) };
        }
        CUR.with(|c| {
            if !c.get().is_null() {
                return c.get();
            }
            let made = unsafe { make_blue_cross() };
            let h = if made.is_null() { unsafe { LoadCursorW(std::ptr::null_mut(), IDC_CROSS) } } else { made };
            c.set(h);
            h
        })
    }

    unsafe fn make_blue_cross() -> HCURSOR {
        const N: i32 = 32;
        const C: i32 = 15;
        // Coverage: 2 = blue line, 1 = dark edge, 0 = transparent.
        let mut cov = [[0u8; N as usize]; N as usize];
        let arm = |cov: &mut [[u8; 32]; 32], x: i32, y: i32, v: u8| {
            if (0..N).contains(&x) && (0..N).contains(&y) && cov[y as usize][x as usize] < v {
                cov[y as usize][x as usize] = v;
            }
        };
        for t in 0..N {
            let gap = (t - C).abs() <= 3 || (t - C - 1).abs() <= 3;
            if gap {
                continue;
            }
            for w in [C, C + 1] {
                arm(&mut cov, t, w, 2);
                arm(&mut cov, w, t, 2);
            }
            for w in [C - 1, C + 2] {
                arm(&mut cov, t, w, 1);
                arm(&mut cov, w, t, 1);
            }
        }
        // Small centre dot.
        for (x, y) in [(C, C), (C + 1, C), (C, C + 1), (C + 1, C + 1)] {
            arm(&mut cov, x, y, 2);
        }
        let mut px = vec![0u8; (N * N * 4) as usize];
        for y in 0..N as usize {
            for x in 0..N as usize {
                let i = (y * N as usize + x) * 4;
                let (b, g, r, a) = match cov[y][x] {
                    2 => (255, 154, 76, 255),
                    1 => (16, 12, 10, 200),
                    _ => (0, 0, 0, 0),
                };
                // Premultiplied BGRA.
                px[i] = (b as u32 * a / 255) as u8;
                px[i + 1] = (g as u32 * a / 255) as u8;
                px[i + 2] = (r as u32 * a / 255) as u8;
                px[i + 3] = a as u8;
            }
        }
        unsafe {
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = N;
            bi.bmiHeader.biHeight = -N;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            bi.bmiHeader.biCompression = 0;
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let color = CreateDIBSection(std::ptr::null_mut(), &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            if color.is_null() || bits.is_null() {
                return std::ptr::null_mut();
            }
            std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u8, px.len());
            let mask_bits = vec![0u8; (N * N / 8) as usize];
            let mask = CreateBitmap(N, N, 1, 1, mask_bits.as_ptr() as *const core::ffi::c_void);
            let ii = ICONINFO { fIcon: 0, xHotspot: C as u32, yHotspot: C as u32, hbmMask: mask, hbmColor: color };
            let h = CreateIconIndirect(&ii);
            DeleteObject(color as HGDIOBJ);
            DeleteObject(mask as HGDIOBJ);
            h as HCURSOR
        }
    }

    /// A memory DC holding a 32-bit top-down copy of the picture (optionally darkened).
    unsafe fn dib_dc(img: &RgbaImage, shade: f32) -> HDC {
        unsafe {
            let (w, h) = (img.width() as i32, img.height() as i32);
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = w;
            bmi.bmiHeader.biHeight = -h;
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB;
            let screen = GetDC(std::ptr::null_mut());
            let dc = CreateCompatibleDC(screen);
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bmp = CreateDIBSection(screen, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            ReleaseDC(std::ptr::null_mut(), screen);
            if bmp.is_null() || bits.is_null() {
                return dc;
            }
            let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
            let k = (shade * 256.0) as u32;
            for (d, s) in dst.chunks_exact_mut(4).zip(img.as_raw().chunks_exact(4)) {
                d[0] = ((s[2] as u32 * k) >> 8) as u8;
                d[1] = ((s[1] as u32 * k) >> 8) as u8;
                d[2] = ((s[0] as u32 * k) >> 8) as u8;
                d[3] = 255;
            }
            SelectObject(dc, bmp as HGDIOBJ);
            dc
        }
    }

    const HINT: &str = "Drag = free area  ·  RIGHT drag = 1:1, 3:2, 4:3, 16:9, 32:9… (red frame)  ·  MIDDLE (wheel) drag = paper A4, Letter, Legal… portrait/landscape (green frame)  ·  Shift = square  ·  Space = whole desktop  ·  M = this monitor  ·  Esc = cancel";
    /// Hint once an area is chosen.
    const HINT_SEL: &str = "Drag inside the area = move  ·  drag one of the 8 points = resize (Keep ratio in the bar)  ·  arrows = nudge (Shift = 10 px)  ·  drag outside = new area (left free · right ratios · middle paper)  ·  Enter = save  ·  Esc = cancel";

    fn hint_text(s: &State) -> &'static str {
        if s.sel.is_some() && s.drag.is_none() { HINT_SEL } else { HINT }
    }

    /// Size of `text` in the overlay font (the back buffer always has it selected).
    unsafe fn text_size(s: &State, text: &str) -> (i32, i32) {
        unsafe {
            let t: Vec<u16> = text.encode_utf16().collect();
            let mut size = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(s.back, t.as_ptr(), t.len() as i32, &mut size);
            (size.cx + 20, size.cy + 10)
        }
    }

    /// Box of a label wanted at (x, y), kept inside the screen.
    unsafe fn text_rect(s: &State, x: i32, y: i32, text: &str) -> RECT {
        let (pw, ph) = unsafe { text_size(s, text) };
        let x = x.min(s.w - pw).max(0);
        let y = y.min(s.h - ph).max(0);
        RECT { left: x, top: y, right: x + pw, bottom: y + ph }
    }

    unsafe fn draw_text_box(hdc: HDC, r: &RECT, text: &str, bg: COLORREF) {
        unsafe {
            let t: Vec<u16> = text.encode_utf16().collect();
            let br = CreateSolidBrush(bg);
            FillRect(hdc, r, br);
            DeleteObject(br as HGDIOBJ);
            SetBkMode(hdc, TRANSPARENT as _);
            SetTextColor(hdc, rgb(255, 255, 255));
            TextOutW(hdc, r.left + 10, r.top + 5, t.as_ptr(), t.len() as i32);
        }
    }

    fn current_rect(s: &State) -> Option<(i32, i32, i32, i32, Option<&'static str>)> {
        if let Some((a, b)) = s.drag {
            let square = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
            let (x0, y0, x1, y1, l) = crate::shotnative::shape_rect(a, b, square, s.snap_drag);
            return Some((x0.max(0), y0.max(0), x1.min(s.w), y1.min(s.h), l));
        }
        s.sel.map(|(x0, y0, x1, y1)| (x0, y0, x1, y1, s.label))
    }

    fn size_text(x0: i32, y0: i32, x1: i32, y1: i32, label: Option<&str>) -> String {
        match label {
            Some(l) => format!("{} × {} px  ·  {l}", x1 - x0, y1 - y0),
            None => format!("{} × {} px", x1 - x0, y1 - y0),
        }
    }

    /// The size label under (or above) the selection.
    unsafe fn size_label_rect(s: &State, x0: i32, y0: i32, y1: i32, text: &str) -> RECT {
        let (_, ph) = unsafe { text_size(s, text) };
        let ty = if s.drag.is_none() && s.sel.is_some() {
            // Finished area: above its top-left corner (the action bar is under the bottom-right).
            if y0 - ph - 10 >= 0 { y0 - ph - 10 } else { y0 + 10 }
        } else if y1 + ph + 14 < s.h {
            y1 + 8
        } else {
            (y0 - ph - 8).max(0)
        };
        unsafe { text_rect(s, x0, ty, text) }
    }

    fn union(a: RECT, b: RECT) -> RECT {
        RECT { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) }
    }

    /// Everything the selection draws (frame and size label).
    unsafe fn selection_bounds(s: &State) -> Option<RECT> {
        let (x0, y0, x1, y1, label) = current_rect(s)?;
        // The grab points stick out of the frame by 6 px.
        let frame = RECT { left: x0 - 7, top: y0 - 7, right: x1 + 7, bottom: y1 + 7 };
        let text = size_text(x0, y0, x1, y1, label);
        let all = union(frame, unsafe { size_label_rect(s, x0, y0, y1, &text) });
        Some(match unsafe { bar_layout(s) } {
            Some((bar, _)) => union(all, RECT { left: bar.left - 1, top: bar.top - 1, right: bar.right + 1, bottom: bar.bottom + 1 }),
            None => all,
        })
    }

    /// Size of `text` in the hint font (the back buffer keeps its own font selected).
    unsafe fn hint_measure(s: &State, text: &str) -> (i32, i32) {
        unsafe {
            let old = SelectObject(s.back, s.hint_font as HGDIOBJ);
            let t: Vec<u16> = text.encode_utf16().collect();
            let mut size = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(s.back, t.as_ptr(), t.len() as i32, &mut size);
            SelectObject(s.back, old);
            (size.cx, size.cy)
        }
    }

    /// Hint split into lines that fit the monitor under the mouse, with the box
    /// (margins 10 × 6) centred on that monitor below its top edge.
    struct HintLayout {
        idx: Option<usize>,
        rect: RECT,
        lines: Vec<String>,
        text_h: i32,
    }

    unsafe fn hint_layout(s: &State) -> HintLayout {
        let (cx, cy) = winsys::cursor_pos().unwrap_or((s.vx, s.vy));
        let idx = winsys::monitor_at(&s.mons, cx, cy);
        let (mx, my, mw, mh) = idx
            .and_then(|i| s.mons.get(i).copied())
            .map(|m| (m.x - s.vx, m.y - s.vy, m.w, m.h))
            .unwrap_or((0, 0, s.w, s.h));
        let parts: Vec<&str> = hint_text(s).split("  ·  ").collect();
        let mut widths = Vec::new();
        let mut part_h = 0;
        for part in &parts {
            let (w, h) = unsafe { hint_measure(s, part) };
            widths.push(w);
            part_h = part_h.max(h);
        }
        let (sep_w, _) = unsafe { hint_measure(s, "  ·  ") };
        let groups = crate::shotnative::wrap_parts(&parts, &widths, sep_w, (mw - 48).max(1));
        let mut lines = Vec::new();
        let mut box_w = 0;
        let mut text_h = part_h;
        for g in &groups {
            let line: String = g.iter().map(|&i| parts[i]).collect::<Vec<_>>().join("  ·  ");
            let (w, h) = unsafe { hint_measure(s, &line) };
            box_w = box_w.max(w);
            text_h = text_h.max(h);
            lines.push(line);
        }
        let th = text_h.max(1);
        let (bw, bh) = (box_w + 20, (lines.len().max(1) as i32 - 1) * (th + 2) + th + 12);
        // Centred on the monitor, then kept inside that monitor (not the whole desktop).
        let x = (mx + (mw - bw) / 2).min(mx + mw - bw).max(mx);
        let y = (my + 16).min(my + mh - bh).max(my);
        HintLayout { idx, rect: RECT { left: x, top: y, right: x + bw, bottom: y + bh }, lines, text_h: th }
    }

    /// Monitor under the mouse (index) and the hint box on it.
    unsafe fn hint_box(s: &State) -> (Option<usize>, RECT) {
        let l = unsafe { hint_layout(s) };
        (l.idx, l.rect)
    }

    /// The hint: dark box, one small white line per group of parts.
    unsafe fn draw_hint(s: &State, hdc: HDC) -> (Option<usize>, RECT) {
        unsafe {
            let l = hint_layout(s);
            let br = CreateSolidBrush(rgb(24, 25, 28));
            FillRect(hdc, &l.rect, br);
            DeleteObject(br as HGDIOBJ);
            let old = SelectObject(hdc, s.hint_font as HGDIOBJ);
            SetBkMode(hdc, TRANSPARENT as _);
            SetTextColor(hdc, rgb(255, 255, 255));
            for (n, line) in l.lines.iter().enumerate() {
                let t: Vec<u16> = line.encode_utf16().collect();
                TextOutW(hdc, l.rect.left + 10, l.rect.top + 6 + n as i32 * (l.text_h + 2), t.as_ptr(), t.len() as i32);
            }
            SelectObject(hdc, old);
            (l.idx, l.rect)
        }
    }

    unsafe fn invalidate(hwnd: HWND, r: Option<RECT>) {
        if let Some(r) = r {
            unsafe { InvalidateRect(hwnd, &r, 0) };
        }
    }

    unsafe fn paint(hwnd: HWND) {
        unsafe {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            ST.with(|st| {
                let mut st = st.borrow_mut();
                let Some(s) = st.as_mut() else { return };
                let pr = ps.rcPaint;
                let b = s.back;
                // Only the part that changed is drawn (into the back buffer), then
                // copied to the window in a single step.
                SaveDC(b);
                IntersectClipRect(b, pr.left, pr.top, pr.right, pr.bottom);
                match current_rect(s) {
                    Some((x0, y0, x1, y1, label)) if x1 > x0 && y1 > y0 => {
                        // Darkened outside, real pixels inside.
                        BitBlt(b, 0, 0, s.w, y0, s.dim, 0, 0, SRCCOPY);
                        BitBlt(b, 0, y1, s.w, s.h - y1, s.dim, 0, y1, SRCCOPY);
                        BitBlt(b, 0, y0, x0, y1 - y0, s.dim, 0, y0, SRCCOPY);
                        BitBlt(b, x1, y0, s.w - x1, y1 - y0, s.dim, x1, y0, SRCCOPY);
                        BitBlt(b, x0, y0, x1 - x0, y1 - y0, s.bright, x0, y0, SRCCOPY);
                        // Frame: thin dark outline + accent line, readable on any picture.
                        let old_brush = SelectObject(b, GetStockObject(NULL_BRUSH));
                        let dark = CreatePen(PS_SOLID, 1, rgb(10, 12, 16));
                        let old_pen = SelectObject(b, dark as HGDIOBJ);
                        Rectangle(b, x0 - 3, y0 - 3, x1 + 3, y1 + 3);
                        use crate::shotnative::Snap;
                        let kind = if s.drag.is_some() { s.snap_drag } else { Snap::Free };
                        let pen = CreatePen(PS_SOLID, 2, match kind { Snap::Ratio => rgb(235, 52, 52), Snap::Paper => rgb(40, 200, 90), Snap::Free => rgb(76, 154, 255) });
                        SelectObject(b, pen as HGDIOBJ);
                        Rectangle(b, x0 - 1, y0 - 1, x1 + 1, y1 + 1);
                        SelectObject(b, old_pen);
                        SelectObject(b, old_brush);
                        DeleteObject(pen as HGDIOBJ);
                        DeleteObject(dark as HGDIOBJ);
                        let text = size_text(x0, y0, x1, y1, label);
                        let bg = match kind {
                            Snap::Ratio => rgb(200, 40, 40),
                            Snap::Paper => rgb(30, 150, 70),
                            Snap::Free if label.is_some() => rgb(46, 120, 230),
                            Snap::Free => rgb(24, 25, 28),
                        };
                        let r = size_label_rect(s, x0, y0, y1, &text);
                        draw_text_box(b, &r, &text, bg);
                        if s.drag.is_none() {
                            draw_handles(b, (x0, y0, x1, y1));
                        }
                    }
                    _ => {
                        BitBlt(b, 0, 0, s.w, s.h, s.dim, 0, 0, SRCCOPY);
                    }
                }
                // Hint, centred on the monitor under the mouse.
                if s.drag.is_none() {
                    let (idx, r) = draw_hint(s, b);
                    s.hint_rect = Some(r);
                    s.hint_monitor = idx;
                } else {
                    s.hint_rect = None;
                }
                // Action bar on top of everything, at the selection's bottom-right.
                draw_bar(s, b);
                RestoreDC(b, -1);
                BitBlt(hdc, pr.left, pr.top, pr.right - pr.left, pr.bottom - pr.top, b, pr.left, pr.top, SRCCOPY);
            });
            EndPaint(hwnd, &ps);
        }
    }

    fn monitor_rect_under_cursor(s: &State) -> (i32, i32, i32, i32) {
        let mons = winsys::monitors();
        let (cx, cy) = winsys::cursor_pos().unwrap_or((s.vx, s.vy));
        match winsys::monitor_at(&mons, cx, cy).and_then(|i| mons.get(i).copied()) {
            Some(m) => (m.x - s.vx, m.y - s.vy, m.x - s.vx + m.w, m.y - s.vy + m.h),
            None => (0, 0, s.w, s.h),
        }
    }

    /// Settings › Screenshot › "Correct captures from HDR monitors".
    static HDR_FIX: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    static HDR_STRENGTH: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(50);

    fn crop(full: &RgbaImage, r: (i32, i32, i32, i32)) -> RgbaImage {
        let x0 = r.0.clamp(0, full.width() as i32 - 1) as u32;
        let y0 = r.1.clamp(0, full.height() as i32 - 1) as u32;
        let w = ((r.2 - r.0).max(1) as u32).min(full.width() - x0);
        let h = ((r.3 - r.1).max(1) as u32).min(full.height() - y0);
        let img = image::imageops::crop_imm(full, x0, y0, w, h).to_image();
        if HDR_FIX.load(std::sync::atomic::Ordering::Relaxed) {
            let k = HDR_STRENGTH.load(std::sync::atomic::Ordering::Relaxed) as f32;
            crate::edit::hdr_fix_strength(&img, k).apply(&img)
        } else {
            img
        }
    }

    unsafe fn copy_selection(hwnd: HWND) {
        let img = ST.with(|st| st.borrow().as_ref().and_then(|s| s.sel.map(|r| crop(unsafe { &*s.full }, r))));
        if let Some(img) = img {
            unsafe { copy_image(hwnd, &img) };
        }
    }

    /// Puts the picture on the clipboard (CF_DIB, full resolution).
    pub unsafe fn copy_image(hwnd: HWND, img: &RgbaImage) -> bool {
        use windows_sys::Win32::System::DataExchange::*;
        use windows_sys::Win32::System::Memory::*;
        unsafe {
            let (w, h) = (img.width() as i32, img.height() as i32);
            let hdr = std::mem::size_of::<BITMAPINFOHEADER>();
            let size = hdr + (w * h * 4) as usize;
            let mem = GlobalAlloc(GMEM_MOVEABLE, size);
            if mem.is_null() {
                return false;
            }
            let p = GlobalLock(mem) as *mut u8;
            let mut bih: BITMAPINFOHEADER = std::mem::zeroed();
            bih.biSize = hdr as u32;
            bih.biWidth = w;
            bih.biHeight = h; // bottom-up
            bih.biPlanes = 1;
            bih.biBitCount = 32;
            bih.biCompression = BI_RGB;
            std::ptr::copy_nonoverlapping(&bih as *const _ as *const u8, p, hdr);
            let px = std::slice::from_raw_parts_mut(p.add(hdr), (w * h * 4) as usize);
            let raw = img.as_raw();
            for y in 0..h as usize {
                let src = &raw[y * w as usize * 4..(y + 1) * w as usize * 4];
                let dst = &mut px[(h as usize - 1 - y) * w as usize * 4..(h as usize - y) * w as usize * 4];
                for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                    d[0] = s[2];
                    d[1] = s[1];
                    d[2] = s[0];
                    d[3] = 255;
                }
            }
            GlobalUnlock(mem);
            if OpenClipboard(hwnd) == 0 {
                return false;
            }
            EmptyClipboard();
            let ok = !SetClipboardData(windows_sys::Win32::System::Ole::CF_DIB as u32, mem as HANDLE).is_null();
            CloseClipboard();
            ok
        }
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe {
            let pt = || ((lp & 0xFFFF) as u16 as i16 as i32, ((lp >> 16) & 0xFFFF) as u16 as i16 as i32);
            if matches!(msg, WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_KEYDOWN | WM_APP) {
                LAST_INPUT.with(|l| l.set(std::time::Instant::now()));
            }
            match msg {
                WM_TIMER => {
                    if LAST_INPUT.with(|l| l.get().elapsed().as_secs()) >= 120 {
                        DestroyWindow(hwnd);
                    }
                    0
                }
                WM_PAINT => {
                    paint(hwnd);
                    0
                }
                WM_ERASEBKGND => 1,
                WM_SETCURSOR => {
                    // Move / resize / hand pointers over the finished selection and its bar.
                    let mut cp = POINT { x: 0, y: 0 };
                    GetCursorPos(&mut cp);
                    let hit = ST.with(|st| {
                        st.borrow().as_ref().map(|s| if s.adjust.is_some() { Hit::Outside } else { hit_test(s, (cp.x - s.vx, cp.y - s.vy)) }).unwrap_or(Hit::Outside)
                    });
                    let sys = |id| LoadCursorW(std::ptr::null_mut(), id);
                    SetCursor(match hit {
                        Hit::Button(_) => sys(IDC_HAND),
                        Hit::Inside => sys(IDC_SIZEALL),
                        Hit::Handle(0 | 4) => sys(IDC_SIZENWSE),
                        Hit::Handle(2 | 6) => sys(IDC_SIZENESW),
                        Hit::Handle(1 | 5) => sys(IDC_SIZENS),
                        Hit::Handle(_) => sys(IDC_SIZEWE),
                        Hit::Outside => blue_cross(),
                    });
                    1
                }
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                    let p = pt();
                    let kind = match msg {
                        WM_RBUTTONDOWN => crate::shotnative::Snap::Ratio,
                        WM_MBUTTONDOWN => crate::shotnative::Snap::Paper,
                        _ => crate::shotnative::Snap::Free,
                    };
                    // Left button on the finished selection: action bar, move or resize.
                    if msg == WM_LBUTTONDOWN {
                        let hit = ST.with(|st| st.borrow().as_ref().map(|s| hit_test(s, p)).unwrap_or(Hit::Outside));
                        match hit {
                            Hit::Button(id) => {
                                do_action(hwnd, id);
                                return 0;
                            }
                            Hit::Handle(_) | Hit::Inside => {
                                let k = if let Hit::Handle(h) = hit { h } else { 8 };
                                ST.with(|st| {
                                    if let Some(s) = st.borrow_mut().as_mut() {
                                        if let Some(r) = s.sel {
                                            s.adjust = Some((k, p, r));
                                            s.last_dirty = selection_bounds(s);
                                        }
                                    }
                                });
                                SetCapture(hwnd);
                                return 0;
                            }
                            _ => {}
                        }
                    }
                    ST.with(|st| {
                        if let Some(s) = st.borrow_mut().as_mut() {
                            // Another button pressed while a drag is running is ignored.
                            if s.drag.is_some() || s.adjust.is_some() {
                                return;
                            }
                            s.bar_hover = None;
                            s.drag = Some((p, p));
                            s.snap_drag = kind;
                            s.sel = None;
                            s.last_dirty = selection_bounds(s);
                        }
                    });
                    SetCapture(hwnd);
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                    0
                }
                WM_MOUSEMOVE => {
                    let p = pt();
                    // Repaint only where the frame was and where it is now.
                    let dirty: Vec<RECT> = ST.with(|st| {
                        let mut st = st.borrow_mut();
                        let Some(s) = st.as_mut() else { return vec![] };
                        if let Some((k, start, r0)) = s.adjust {
                            // Moving or resizing the finished selection (the bar follows it).
                            let r = if s.keep_ratio {
                                crate::shotnative::adjust_rect_keep(k, r0, p.0 - start.0, p.1 - start.1, (s.w, s.h), s.ratio)
                            } else {
                                crate::shotnative::adjust_rect(k, r0, p.0 - start.0, p.1 - start.1, (s.w, s.h))
                            };
                            if Some(r) == s.sel {
                                return vec![];
                            }
                            s.sel = Some(r);
                            // A kept ratio keeps its name (16:9, A4…); a free resize loses it.
                            if !s.keep_ratio && k < 8 {
                                s.label = None;
                            }
                            let new = selection_bounds(s);
                            let old = std::mem::replace(&mut s.last_dirty, new);
                            let (_, hint) = hint_box(s);
                            let old_hint = s.hint_rect.replace(hint);
                            return old.into_iter().chain(new).chain(old_hint).chain(std::iter::once(hint)).collect();
                        }
                        if s.drag.is_none() && s.sel.is_some() {
                            // Highlight of the bar button under the mouse.
                            let hover = match hit_test(s, p) {
                                Hit::Button(id) => Some(id),
                                _ => None,
                            };
                            if hover != s.bar_hover {
                                s.bar_hover = hover;
                                if let Some((bar, _)) = bar_layout(s) {
                                    return vec![bar];
                                }
                            }
                        }
                        if let Some((a, _)) = s.drag {
                            s.drag = Some((a, p));
                            let new = selection_bounds(s);
                            let old = std::mem::replace(&mut s.last_dirty, new);
                            return old.into_iter().chain(new).chain(s.hint_rect.take()).collect();
                        }
                        // The hint follows the mouse to another monitor.
                        let (idx, r) = hint_box(s);
                        if idx != s.hint_monitor {
                            return s.hint_rect.into_iter().chain(std::iter::once(r)).collect();
                        }
                        vec![]
                    });
                    if !dirty.is_empty() {
                        for r in dirty {
                            invalidate(hwnd, Some(r));
                        }
                        UpdateWindow(hwnd);
                    }
                    0
                }
                WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
                    if msg == WM_LBUTTONUP {
                        let adjusting = ST.with(|st| st.borrow_mut().as_mut().map(|s| s.adjust.take().is_some()).unwrap_or(false));
                        if adjusting {
                            ReleaseCapture();
                            InvalidateRect(hwnd, std::ptr::null(), 0);
                            return 0;
                        }
                    }
                    let right = msg == WM_RBUTTONUP;
                    let kind = match msg {
                        WM_RBUTTONUP => crate::shotnative::Snap::Ratio,
                        WM_MBUTTONUP => crate::shotnative::Snap::Paper,
                        _ => crate::shotnative::Snap::Free,
                    };
                    // 0 = nothing, 1 = area picked, 2 = plain right-click (clear / cancel).
                    let outcome = ST.with(|st| {
                        let mut st = st.borrow_mut();
                        let Some(s) = st.as_mut() else { return 0 };
                        // Only the button that started the drag ends it.
                        if s.drag.is_some() && s.snap_drag != kind {
                            return -1;
                        }
                        let r = current_rect(s);
                        let was_drag = s.drag.take().is_some();
                        let drawn_with = s.snap_drag;
                        s.snap_drag = crate::shotnative::Snap::Free;
                        match r {
                            Some((x0, y0, x1, y1, l)) if was_drag && x1 - x0 >= 4 && y1 - y0 >= 4 => {
                                s.sel = Some((x0, y0, x1, y1));
                                s.label = l;
                                // Right (ratios) or middle (paper) drag: keep that ratio by default.
                                s.keep_ratio = drawn_with != crate::shotnative::Snap::Free;
                                s.ratio = area_ratio(s);
                                1
                            }
                            _ if right => 2,
                            _ => 0,
                        }
                    });
                    if outcome >= 0 {
                        ReleaseCapture();
                    }
                    match outcome {
                        1 => {
                            // The area stays adjustable; the action bar appears at its bottom-right.
                            InvalidateRect(hwnd, std::ptr::null(), 0);
                        }
                        2 => {
                            // A right-click without dragging: clears the area, or cancels.
                            let had = ST.with(|st| st.borrow_mut().as_mut().map(|s| s.sel.take().is_some()).unwrap_or(false));
                            if had {
                                InvalidateRect(hwnd, std::ptr::null(), 0);
                            } else {
                                DestroyWindow(hwnd);
                            }
                        }
                        _ => {
                            InvalidateRect(hwnd, std::ptr::null(), 0);
                        }
                    }
                    0
                }
                WM_KEYDOWN => {
                    let key = wp as u32;
                    if key == VK_ESCAPE as u32 {
                        DestroyWindow(hwnd);
                    } else if key == VK_SPACE as u32 || key == 'F' as u32 || key == 'M' as u32 {
                        ST.with(|st| {
                            if let Some(s) = st.borrow_mut().as_mut() {
                                s.drag = None;
                                s.label = None;
                                s.keep_ratio = false;
                                s.sel = Some(if key == 'M' as u32 { monitor_rect_under_cursor(s) } else { (0, 0, s.w, s.h) });
                            }
                        });
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    } else if key == VK_RETURN as u32 {
                        do_action(hwnd, ACT_SAVE);
                    } else if key == 'C' as u32 && GetKeyState(VK_CONTROL as i32) < 0 {
                        do_action(hwnd, ACT_COPY);
                    } else if matches!(key, k if k == VK_LEFT as u32 || k == VK_RIGHT as u32 || k == VK_UP as u32 || k == VK_DOWN as u32) {
                        // Arrows nudge the finished area (Shift = 10 px).
                        let step = if GetKeyState(VK_SHIFT as i32) < 0 { 10 } else { 1 };
                        let (dx, dy) = match key {
                            k if k == VK_LEFT as u32 => (-step, 0),
                            k if k == VK_RIGHT as u32 => (step, 0),
                            k if k == VK_UP as u32 => (0, -step),
                            _ => (0, step),
                        };
                        ST.with(|st| {
                            if let Some(s) = st.borrow_mut().as_mut() {
                                if let (Some(r), None, None) = (s.sel, s.drag, s.adjust) {
                                    s.sel = Some(crate::shotnative::adjust_rect(8, r, dx, dy, (s.w, s.h)));
                                }
                            }
                        });
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                    0
                }
                WM_APP => {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                    0
                }
                WM_DESTROY => {
                    PostQuitMessage(0);
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
    }

    /// A small notice in the corner of the screen for a moment.
    pub fn toast(text: &str) {
        unsafe {
            let mons = winsys::monitors();
            let m = mons.first().copied();
            let (w, h) = (520, 48);
            let (x, y) = m.map(|m| (m.wx + m.ww - w - 24, m.wy + m.wh - h - 24)).unwrap_or((40, 40));
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                wide("STATIC").as_ptr(),
                wide(text).as_ptr(),
                WS_POPUP | WS_VISIBLE | WS_BORDER | 0x0201, // SS_CENTER | SS_CENTERIMAGE
                x,
                y,
                w,
                h,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return;
            }
            // The next capture can start while this notice is still up: keep it out of that picture.
            SetWindowDisplayAffinity(hwnd, 0x11); // WDA_EXCLUDEFROMCAPTURE
            let font = CreateFontW(-18, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
            SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
            let end = std::time::Instant::now() + std::time::Duration::from_millis(1800);
            let mut msg: MSG = std::mem::zeroed();
            while std::time::Instant::now() < end {
                while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            DestroyWindow(hwnd);
            DeleteObject(font as HGDIOBJ);
        }
    }

    fn message(text: &str) {
        unsafe {
            MessageBoxW(std::ptr::null_mut(), wide(text).as_ptr(), wide("NinjaSight Pro").as_ptr(), MB_OK | MB_ICONINFORMATION | MB_TOPMOST);
        }
    }

    pub fn run(mode: &str) -> i32 {
        // Only one overlay at a time: pressing the keys again while one is open does nothing.
        // The lock is given back as soon as the overlay is closed (below), not when the file is
        // saved and the notice has gone: the next shortcut press must start a capture at once.
        let Some(lock) = winsys::take_marker(crate::shotnative::CAPTURE_MARKER) else {
            return 0;
        };
        unsafe {
            // Real pixels on every monitor (no scaled-down, virtualised capture).
            windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        // Let the menu or the shortcut keys disappear from the screen first.
        std::thread::sleep(std::time::Duration::from_millis(180));
        let settings = Settings::load();
        HDR_FIX.store(settings.shot.hdr_fix, std::sync::atomic::Ordering::Relaxed);
        HDR_STRENGTH.store(settings.shot.hdr_strength.clamp(0.0, 100.0).round() as u32, std::sync::atomic::Ordering::Relaxed);
        let (vx, vy, vw, vh) = winsys::virtual_screen();
        let full = match winsys::capture(vx, vy, vw, vh) {
            Ok(i) => i,
            Err(e) => {
                message(&e);
                return 1;
            }
        };
        let mons = winsys::monitors();
        let initial: Option<(i32, i32, i32, i32)> = match mode {
            "whole" => Some((0, 0, vw, vh)),
            m if m.starts_with("monitor") => {
                let idx = m.strip_prefix("monitor:").and_then(|n| n.parse::<usize>().ok()).or_else(|| winsys::cursor_pos().and_then(|(x, y)| winsys::monitor_at(&mons, x, y)));
                Some(idx.and_then(|i| mons.get(i).copied()).map(|m| (m.x - vx, m.y - vy, m.x - vx + m.w, m.y - vy + m.h)).unwrap_or((0, 0, vw, vh)))
            }
            _ => None,
        };
        let result = unsafe {
            let hinst = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
            let class = wide("NinjaSightDirectShot");
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(wndproc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: std::ptr::null_mut(),
                hCursor: blue_cross(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class.as_ptr(),
            };
            RegisterClassW(&wc);
            let font = CreateFontW(-20, 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
            let bar_font = CreateFontW(-17, 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
            let hint_font = CreateFontW(-14, 0, 0, 0, 500, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
            let screen_dc = GetDC(std::ptr::null_mut());
            let back = CreateCompatibleDC(screen_dc);
            let back_bmp = CreateCompatibleBitmap(screen_dc, vw, vh);
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            SelectObject(back, back_bmp as HGDIOBJ);
            SelectObject(back, font as HGDIOBJ);
            ST.with(|st| {
                *st.borrow_mut() = Some(State {
                    w: vw,
                    h: vh,
                    vx,
                    vy,
                    bright: dib_dc(&full, 1.0),
                    dim: dib_dc(&full, 0.5),
                    font,
                    drag: None,
                    sel: initial,
                    label: None,
                    result: None,
                    snap_drag: crate::shotnative::Snap::Free,
                    auto_copy: settings.shot.auto_clipboard,
                    full: &full as *const RgbaImage,
                    back,
                    back_bmp,
                    mons: mons.clone(),
                    last_dirty: None,
                    hint_rect: None,
                    hint_monitor: None,
                    adjust: None,
                    bar_hover: None,
                    save_text: format!("{}  (Enter)", crate::screenshot::save_label(settings.shot.folder.as_deref())),
                    bar_font,
                    hint_font,
                    keep_ratio: false,
                    ratio: 1.0,
                })
            });
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class.as_ptr(),
                wide("NinjaSight Pro screenshot").as_ptr(),
                WS_POPUP | WS_VISIBLE,
                vx,
                vy,
                vw,
                vh,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinst,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                message("The screenshot overlay could not be opened.");
                return 1;
            }
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
            // Safety net: an overlay left alone for 2 minutes closes itself.
            SetTimer(hwnd, 1, 1000, None);
            LAST_INPUT.with(|l| l.set(std::time::Instant::now()));
            if initial.is_some() {
                PostMessageW(hwnd, WM_APP, 0, 0);
            }
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let r = ST.with(|st| st.borrow().as_ref().and_then(|s| s.result));
            ST.with(|st| {
                if let Some(s) = st.borrow_mut().take() {
                    DeleteDC(s.bright);
                    DeleteDC(s.dim);
                    DeleteDC(s.back);
                    DeleteObject(s.back_bmp as HGDIOBJ);
                    DeleteObject(s.font as HGDIOBJ);
                    DeleteObject(s.bar_font as HGDIOBJ);
                    DeleteObject(s.hint_font as HGDIOBJ);
                }
            });
            r
        };
        drop(lock);
        let Some((action, rect)) = result else { return 0 };
        let img = crop(&full, rect);
        drop(full);
        let folder = settings.shot.folder.clone().unwrap_or_else(crate::screenshot::default_folder);
        let name_of = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        match action {
            ACT_SAVE => match crate::screenshot::save_into(&settings.shot, &img, &folder) {
                Ok(p) => toast(&format!("Screenshot saved: {}  ({} × {})", name_of(&p), img.width(), img.height())),
                Err(e) => message(&e),
            },
            ACT_SAVE_AS => {
                // The place and name are chosen in NinjaSight's image browser: the
                // capture waits in a temporary PNG (lossless) until then.
                let tmp_dir = crate::settings::data_dir().join("screenshots").join("save-as");
                let tmp = std::fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string()).and_then(|_| {
                    let p = crate::imaging::unique_path(&tmp_dir.join("capture.png"));
                    crate::screenshot::write(&img, &p, 100).map(|_| p)
                });
                match tmp {
                    Ok(p) => {
                        if !crate::app::send_to_running_window("saveas", &p) {
                            let _ = std::process::Command::new(crate::explorer::exe_path()).arg("--save-shot").arg(&p).spawn();
                        }
                    }
                    Err(e) => message(&e),
                }
            }
            ACT_COPY => toast(&format!("Screenshot copied to the clipboard  ({} × {})", img.width(), img.height())),
            ACT_EDIT => match crate::screenshot::save_into(&settings.shot, &img, &crate::settings::data_dir().join("screenshots")) {
                Ok(p) => {
                    // Reuse the NinjaSight window that is already open instead of starting another one.
                    if !crate::app::send_to_running_window("edit", &p) {
                        let _ = std::process::Command::new(crate::explorer::exe_path()).arg("--edit").arg(&p).spawn();
                    }
                }
                Err(e) => message(&e),
            },
            ACT_SHARE => match crate::screenshot::save_into(&settings.shot, &img, &folder).and_then(|p| crate::screenshot::quick_share(&p)) {
                Ok(()) => {}
                Err(e) => message(&e),
            },
            _ => {}
        }
        0
    }
}
