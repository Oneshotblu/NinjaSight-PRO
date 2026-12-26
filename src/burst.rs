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

/// Thickness of the grab zone around the area (the visible frame is only `FRAME` of it).
pub const HIT: i32 = 8;
/// Length of a corner grip along the zone.
pub const CORNER: i32 = 20;
/// Smallest side of the area while resizing.
pub const MIN_SIDE: i32 = 40;
/// Space between the grab zone and a bar placed outside the area.
pub const BAR_GAP: i32 = 6;

/// What a drag on the frame does: move the area, or pull one edge / corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Move,
    N,
    S,
    W,
    E,
    NW,
    NE,
    SW,
    SE,
}

impl Grip {
    /// (horizontal, vertical) side that moves: -1 = left / top, 1 = right / bottom, 0 = none.
    pub fn dirs(self) -> (i32, i32) {
        match self {
            Grip::Move => (0, 0),
            Grip::N => (0, -1),
            Grip::S => (0, 1),
            Grip::W => (-1, 0),
            Grip::E => (1, 0),
            Grip::NW => (-1, -1),
            Grip::NE => (1, -1),
            Grip::SW => (-1, 1),
            Grip::SE => (1, 1),
        }
    }

    fn from_dirs(h: i32, v: i32) -> Grip {
        match (h, v) {
            (0, -1) => Grip::N,
            (0, 1) => Grip::S,
            (-1, 0) => Grip::W,
            (1, 0) => Grip::E,
            (-1, -1) => Grip::NW,
            (1, -1) => Grip::NE,
            (-1, 1) => Grip::SW,
            (1, 1) => Grip::SE,
            _ => Grip::Move,
        }
    }
}

/// Sides of the area that lie at (or within `HIT` px of) the monitor edge:
/// (left, top, right, bottom).
pub fn inner_sides(a: Rect, mon: Rect) -> (bool, bool, bool, bool) {
    (a.0 - mon.0 <= HIT, a.1 - mon.1 <= HIT, mon.2 - a.2 <= HIT, mon.3 - a.3 <= HIT)
}

/// The inner grab strips (`HIT` px along each side whose band lies inside the area).
pub fn inner_bands(a: Rect, mon: Rect) -> Vec<Rect> {
    let (il, it, ir, ib) = inner_sides(a, mon);
    let mut v = Vec::new();
    if il {
        v.push((a.0, a.1, a.0 + HIT, a.3));
    }
    if it {
        v.push((a.0, a.1, a.2, a.1 + HIT));
    }
    if ir {
        v.push((a.2 - HIT, a.1, a.2, a.3));
    }
    if ib {
        v.push((a.0, a.3 - HIT, a.2, a.3));
    }
    v
}

/// The grab zone rectangles: outside strips on sides with room, inner strips on sides at
/// (or within `HIT` px of) the monitor edge.
pub fn grab_rects(a: Rect, mon: Rect) -> Vec<Rect> {
    let (il, it, ir, ib) = inner_sides(a, mon);
    vec![
        if il { (a.0, a.1, a.0 + HIT, a.3) } else { (a.0 - HIT, a.1 - HIT, a.0, a.3 + HIT) },
        if ir { (a.2 - HIT, a.1, a.2, a.3) } else { (a.2, a.1 - HIT, a.2 + HIT, a.3 + HIT) },
        if it { (a.0, a.1, a.2, a.1 + HIT) } else { (a.0 - HIT, a.1 - HIT, a.2 + HIT, a.1) },
        if ib { (a.0, a.3 - HIT, a.2, a.3) } else { (a.0 - HIT, a.3, a.2 + HIT, a.3 + HIT) },
    ]
}

fn grip_in(a: Rect, inner: (bool, bool, bool, bool), p: (i32, i32)) -> Option<Grip> {
    let (il, it, ir, ib) = inner;
    // Per axis: -1 on the low side band, 1 on the high side band, 0 outside both bands.
    let axis = |v: i32, lo: i32, hi: i32, in_lo: bool, in_hi: bool| {
        if if in_lo { v >= lo && v < lo + HIT } else { v >= lo - HIT && v < lo } {
            -1
        } else if if in_hi { v >= hi - HIT && v < hi } else { v >= hi && v < hi + HIT } {
            1
        } else {
            0
        }
    };
    let (x, y) = (axis(p.0, a.0, a.2, il, ir), axis(p.1, a.1, a.3, it, ib));
    if x == 0 && y == 0 {
        return None;
    }
    // Along a side: -1 / 1 in the corner grip at its start / end, 0 in the middle half, 2 elsewhere.
    let along = |v: i32, lo: i32, hi: i32| {
        let q = (hi - lo) / 4;
        if v < lo + CORNER {
            -1
        } else if v >= hi - CORNER {
            1
        } else if v >= lo + q && v < hi - q {
            0
        } else {
            2
        }
    };
    let (h, v) = if x == 0 {
        match along(p.0, a.0, a.2) {
            2 => return Some(Grip::Move),
            c => (c, y),
        }
    } else if y == 0 {
        match along(p.1, a.1, a.3) {
            2 => return Some(Grip::Move),
            c => (x, c),
        }
    } else {
        (x, y)
    };
    Some(Grip::from_dirs(h, v))
}

/// The grip under a point of the grab zone (`HIT` pixels outside the area): a corner within
/// `CORNER` of it, an edge along the middle half of a side, the area itself (move) on the
/// rest of the frame. None outside the zone.
pub fn grip_at(a: Rect, p: (i32, i32)) -> Option<Grip> {
    grip_in(a, (false, false, false, false), p)
}

/// The grip under a point for an area on monitor `mon`: sides at (or within `HIT` of) the
/// monitor edge have their grab band inside the area instead of outside.
pub fn grip_at_mon(a: Rect, mon: Rect, p: (i32, i32)) -> Option<Grip> {
    grip_in(a, inner_sides(a, mon), p)
}

fn handle_rects_in(a: Rect, inner: (bool, bool, bool, bool)) -> [Rect; 8] {
    let (il, it, ir, ib) = inner;
    let (cx, cy) = ((a.0 + a.2) / 2, (a.1 + a.3) / 2);
    [
        if il || it { (a.0, a.1, a.0 + HIT, a.1 + HIT) } else { (a.0 - HIT, a.1 - HIT, a.0, a.1) },
        if ir || it { (a.2 - HIT, a.1, a.2, a.1 + HIT) } else { (a.2, a.1 - HIT, a.2 + HIT, a.1) },
        if il || ib { (a.0, a.3 - HIT, a.0 + HIT, a.3) } else { (a.0 - HIT, a.3, a.0, a.3 + HIT) },
        if ir || ib { (a.2 - HIT, a.3 - HIT, a.2, a.3) } else { (a.2, a.3, a.2 + HIT, a.3 + HIT) },
        if it { (cx - 12, a.1, cx + 12, a.1 + HIT) } else { (cx - 12, a.1 - HIT, cx + 12, a.1) },
        if ib { (cx - 12, a.3 - HIT, cx + 12, a.3) } else { (cx - 12, a.3, cx + 12, a.3 + HIT) },
        if il { (a.0, cy - 12, a.0 + HIT, cy + 12) } else { (a.0 - HIT, cy - 12, a.0, cy + 12) },
        if ir { (a.2 - HIT, cy - 12, a.2, cy + 12) } else { (a.2, cy - 12, a.2 + HIT, cy + 12) },
    ]
}

/// The small marks drawn on the frame where the grips are: 4 corner squares and 4 edge middles.
pub fn handle_rects(a: Rect) -> [Rect; 8] {
    handle_rects_in(a, (false, false, false, false))
}

/// The handle marks for an area on monitor `mon`: marks of inner bands sit just inside the edge.
pub fn handle_rects_mon(a: Rect, mon: Rect) -> [Rect; 8] {
    handle_rects_in(a, inner_sides(a, mon))
}

/// The area after dragging `grip` by `d` since the drag began (`start` is the area then),
/// kept inside the monitor `mon`, at least `MIN_SIDE` wide and high. `Grip::Move` keeps the
/// size. With `keep_aspect` (Shift) the proportions of `start` are kept.
pub fn resize_area(start: Rect, grip: Grip, d: (i32, i32), mon: Rect, keep_aspect: bool) -> Rect {
    let (sw, sh) = (start.2 - start.0, start.3 - start.1);
    if grip == Grip::Move {
        let x0 = (start.0 + d.0).clamp(mon.0, (mon.2 - sw).max(mon.0));
        let y0 = (start.1 + d.1).clamp(mon.1, (mon.3 - sh).max(mon.1));
        return (x0, y0, x0 + sw, y0 + sh);
    }
    let (hx, vy) = grip.dirs();
    let (mut w, mut h) = (sw + hx * d.0, sh + vy * d.1);
    // Room for the new size: from the side that stays to the monitor edge, or both ways from
    // the centre when this axis does not move (Shift on an edge).
    let room = |dir: i32, lo: i32, hi: i32, mlo: i32, mhi: i32| {
        let c = (lo + hi) / 2;
        match dir {
            1 => mhi - lo,
            -1 => hi - mlo,
            _ => 2 * (c - mlo).min(mhi - c),
        }
    };
    let (rw, rh) = (room(hx, start.0, start.2, mon.0, mon.2), room(vy, start.1, start.3, mon.1, mon.3));
    if keep_aspect && sw > 0 && sh > 0 {
        let ratio = sw as f64 / sh as f64;
        let (mut wf, mut hf) = (w.max(1) as f64, h.max(1) as f64);
        if hx != 0 && vy != 0 {
            // Corner: the picture follows the pointer on the axis that grew more.
            if wf / hf > ratio { hf = wf / ratio } else { wf = hf * ratio }
        } else if hx != 0 {
            hf = wf / ratio;
        } else {
            wf = hf * ratio;
        }
        let f = (rw.max(1) as f64 / wf).min(rh.max(1) as f64 / hf).min(1.0);
        let g = (MIN_SIDE as f64 / (wf * f)).max(MIN_SIDE as f64 / (hf * f)).max(1.0);
        (w, h) = ((wf * f * g).round() as i32, (hf * f * g).round() as i32);
    } else {
        w = if hx != 0 { w.min(rw).max(MIN_SIDE.min(rw)) } else { sw };
        h = if vy != 0 { h.min(rh).max(MIN_SIDE.min(rh)) } else { sh };
    }
    // Along an axis: the fixed side stays, or (axis not pulled) the area stays centred.
    let place = |dir: i32, lo: i32, hi: i32, len: i32| match dir {
        1 => (lo, lo + len),
        -1 => (hi - len, hi),
        _ => {
            let o = lo + (hi - lo - len) / 2;
            (o, o + len)
        }
    };
    let (mut x0, mut x1) = place(hx, start.0, start.2, w);
    let (mut y0, mut y1) = place(vy, start.1, start.3, h);
    if hx == 0 && w != sw {
        x0 = x0.clamp(mon.0, (mon.2 - w).max(mon.0));
        x1 = x0 + w;
    }
    if vy == 0 && h != sh {
        y0 = y0.clamp(mon.1, (mon.3 - h).max(mon.1));
        y1 = y0 + h;
    }
    (x0, y0, x1, y1)
}

/// The saved area, if it can be used again: at least 8 px each way, on a monitor that is
/// still connected exactly as it was (`mons` as rectangles) and fully inside it.
pub fn restore_area(saved: Option<crate::settings::SavedArea>, mons: &[Rect]) -> Option<Rect> {
    let s = saved?;
    let (r, m) = (s.rect, (s.monitor.0, s.monitor.1, s.monitor.0 + s.monitor.2, s.monitor.1 + s.monitor.3));
    (r.2 - r.0 >= 8 && r.3 - r.1 >= 8 && mons.contains(&m) && r.0 >= m.0 && r.1 >= m.1 && r.2 <= m.2 && r.3 <= m.3).then_some(r)
}

/// Top-left corner of the bar (size `bar`) and whether it ended up inside the area. It goes
/// outside the grab zone, on the first side with room on the monitor: below, above, right,
/// left; when the area leaves no room it goes inside, at the top-left corner of the area.
pub fn bar_place(a: Rect, mon: Rect, bar: (i32, i32), gap: i32) -> ((i32, i32), bool) {
    let (w, h) = bar;
    let x = (a.2 - w).clamp(mon.0, (mon.2 - w).max(mon.0));
    let y = a.1.clamp(mon.1, (mon.3 - h).max(mon.1));
    let tries = [(x, a.3 + gap), (x, a.1 - gap - h), (a.2 + gap, y), (a.0 - gap - w, y)];
    match tries.into_iter().find(|&(px, py)| px >= mon.0 && py >= mon.1 && px + w <= mon.2 && py + h <= mon.3) {
        Some(p) => (p, false),
        None => (((a.0 + 8).clamp(mon.0, (mon.2 - w).max(mon.0)), (a.1 + 8).clamp(mon.1, (mon.3 - h).max(mon.1))), true),
    }
}

/// The area with `cut` taken out, as up to four rectangles (the click catcher's shape while
/// the bar lies inside the area, so a click on the bar never takes a picture).
pub fn area_minus(a: Rect, cut: Rect) -> Vec<Rect> {
    let c = (cut.0.max(a.0), cut.1.max(a.1), cut.2.min(a.2), cut.3.min(a.3));
    if c.2 <= c.0 || c.3 <= c.1 {
        return vec![a];
    }
    [(a.0, a.1, a.2, c.1), (a.0, c.3, a.2, a.3), (a.0, c.1, c.0, c.3), (c.2, c.1, a.2, c.3)].into_iter().filter(|r| r.2 > r.0 && r.3 > r.1).collect()
}

/// The click catcher's shape: the area minus the bar and the inner grab bands.
pub fn catcher_rects(a: Rect, mon: Rect, bar: Rect) -> Vec<Rect> {
    let mut rects = vec![a];
    for c in inner_bands(a, mon).into_iter().chain(std::iter::once(bar)) {
        rects = rects.into_iter().flat_map(|r| area_minus(r, c)).collect();
    }
    rects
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
    use crate::settings::{SavedArea, Settings};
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
        /// Invisible grab zone around the area (resize / move by dragging the frame).
        grab: HWND,
        ring: HWND,
        bar: HWND,
        font: HFONT,
        stop: usize,
        /// Choosing: the drag (anchor, pointer) and its button's snapping.
        drag: Option<((i32, i32), (i32, i32))>,
        snap: Snap,
        /// Some = a session is running on this area (screen pixels).
        area: Option<Rect>,
        /// What the ring window shows now: (rectangle, with grip marks).
        ring_key: Option<(Rect, bool)>,
        ring_color: COLORREF,
        /// A resize / move drag of the area in progress.
        op: Option<Op>,
        /// The bar on the screen, and its move grip inside it.
        bar_rect: Rect,
        bar_grip: RECT,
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

    /// A drag on the frame or on the bar's move grip: what is pulled, the area and the pointer
    /// when it began, and the monitor the area stays on.
    #[derive(Clone, Copy)]
    struct Op {
        grip: Grip,
        start: Rect,
        from: (i32, i32),
        mon: Rect,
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

    /// The zone between the window's inset `from` and the hole at inset `HIT` (the area itself).
    unsafe fn ring_rgn(w: i32, h: i32, from: i32) -> HRGN {
        unsafe {
            let outer = CreateRectRgn(from, from, w - from, h - from);
            let inner = CreateRectRgn(HIT, HIT, w - HIT, h - HIT);
            CombineRgn(outer, outer, inner, RGN_DIFF);
            DeleteObject(inner as HGDIOBJ);
            outer
        }
    }

    /// The visible frame: a thin ring just outside the area, plus the grip marks in a session.
    unsafe fn place_ring(s: &mut State, r: Option<Rect>) {
        unsafe {
            let r = r.filter(|r| r.2 > r.0 && r.3 > r.1);
            let key = r.map(|r| (r, s.area.is_some()));
            if key == s.ring_key {
                return;
            }
            s.ring_key = key;
            let Some(r) = r else {
                ShowWindow(s.ring, SW_HIDE);
                return;
            };
            let o = frame_rect(r, HIT);
            let (w, h) = (o.2 - o.0, o.3 - o.1);
            SetWindowPos(s.ring, std::ptr::null_mut(), o.0, o.1, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            let rgn = ring_rgn(w, h, HIT - FRAME);
            if s.area.is_some() {
                let mon = area_mon(s, r);
                for m in handle_rects_mon(r, mon) {
                    let g = CreateRectRgn(m.0 - o.0, m.1 - o.1, m.2 - o.0, m.3 - o.1);
                    CombineRgn(rgn, rgn, g, RGN_OR);
                    DeleteObject(g as HGDIOBJ);
                }
            }
            SetWindowRgn(s.ring, rgn, 1);
            InvalidateRect(s.ring, std::ptr::null(), 0);
        }
    }

    /// The invisible grab zone (`HIT` pixels) around the area; hidden while choosing.
    unsafe fn place_grab(s: &mut State, a: Option<Rect>) {
        unsafe {
            let Some(a) = a else {
                ShowWindow(s.grab, SW_HIDE);
                return;
            };
            let o = frame_rect(a, HIT);
            let (w, h) = (o.2 - o.0, o.3 - o.1);
            SetWindowPos(s.grab, std::ptr::null_mut(), o.0, o.1, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            let mon = area_mon(s, a);
            let rgn = CreateRectRgn(0, 0, 0, 0);
            for g in grab_rects(a, mon) {
                let q = CreateRectRgn(g.0 - o.0, g.1 - o.1, g.2 - o.0, g.3 - o.1);
                CombineRgn(rgn, rgn, q, RGN_OR);
                DeleteObject(q as HGDIOBJ);
            }
            SetWindowRgn(s.grab, rgn, 1);
        }
    }

    /// The click catcher covers the area minus the bar (a click on the bar never takes a picture).
    unsafe fn cut_catcher(s: &mut State) {
        unsafe {
            let rects = s.area.map(|a| (a, catcher_rects(a, area_mon(s, a), s.bar_rect)));
            let Some((a, rects)) = rects.filter(|(a, r)| !(r.len() == 1 && r[0] == *a)) else {
                SetWindowRgn(s.catch, std::ptr::null_mut(), 1);
                return;
            };
            let rgn = CreateRectRgn(0, 0, 0, 0);
            for r in rects {
                let p = CreateRectRgn(r.0 - a.0, r.1 - a.1, r.2 - a.0, r.3 - a.1);
                CombineRgn(rgn, rgn, p, RGN_OR);
                DeleteObject(p as HGDIOBJ);
            }
            SetWindowRgn(s.catch, rgn, 1);
        }
    }

    fn area_mon(s: &State, a: Rect) -> Rect {
        mon_rect(s, ((a.0 + a.2) / 2, (a.1 + a.3) / 2))
    }

    /// Remembers the area (and its monitor) in the settings file.
    fn remember(s: &State, a: Rect) {
        let m = area_mon(s, a);
        let _ = Settings::save_burst_area(SavedArea { rect: a, monitor: (m.0, m.1, m.2 - m.0, m.3 - m.1) });
    }

    /// Puts the catcher, frame, grab zone and bar on this area (a session is running on it).
    unsafe fn apply_area(s: &mut State, a: Rect) {
        unsafe {
            s.area = Some(a);
            SetWindowPos(s.catch, std::ptr::null_mut(), a.0, a.1, a.2 - a.0, a.3 - a.1, SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            place_ring(s, Some(a));
            place_grab(s, Some(a));
            // Last: the bar goes back on top of the catcher, then the catcher is cut around it.
            place_bar(s);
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
            s.bar_grip = RECT { left: 0, top: 0, right: 0, bottom: 0 };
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
                    // Move grip first, then the counter and the buttons.
                    s.bar_grip = RECT { left: pad, top: pad, right: pad + 18, bottom: pad + bh };
                    let lx = pad + 18 + 8;
                    s.bar_label_rect = RECT { left: lx, top: pad, right: lx + tw, bottom: pad + bh };
                    let mut x = lx + tw + 16;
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
                // Outside the area when there is room, else inside at a corner.
                Some(a) => bar_place(a, area_mon(s, a), (w, h), HIT + BAR_GAP).0,
            };
            s.bar_rect = (x, y, x + w, y + h);
            // Always back on top of the other topmost windows (the catcher especially).
            SetWindowPos(s.bar, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            cut_catcher(s);
            InvalidateRect(s.bar, std::ptr::null(), 1);
        }
    }

    /// Back to choosing an area: the catcher covers the whole screen again.
    unsafe fn enter_select(s: &mut State) {
        unsafe {
            s.area = None;
            s.drag = None;
            s.op = None;
            s.hint = HINT.to_string();
            s.last_input = Instant::now();
            let (x, y, w, h) = s.v;
            SetWindowPos(s.catch, std::ptr::null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            place_ring(s, None);
            place_grab(s, None);
            place_bar(s);
        }
    }

    /// The area is chosen: the catcher shrinks to it, the frame goes around it, the bar next to it.
    unsafe fn enter_run(s: &mut State, a: Rect) {
        unsafe {
            s.drag = None;
            set_ring_color(s, rgb(76, 154, 255));
            apply_area(s, a);
            remember(s, a);
        }
    }

    /// A drag on the frame (or the bar's move grip) begins at screen point `p`.
    fn op_start(s: &mut State, grip: Grip, p: (i32, i32)) -> bool {
        let Some(a) = s.area else { return false };
        s.last_input = Instant::now();
        s.op = Some(Op { grip, start: a, from: p, mon: area_mon(s, a) });
        true
    }

    /// The pointer is at `p`: the area follows, live (Shift keeps the proportions).
    unsafe fn op_move(s: &mut State, p: (i32, i32)) {
        unsafe {
            let Some(op) = s.op else { return };
            s.last_input = Instant::now();
            let keep = GetKeyState(VK_SHIFT as i32) < 0;
            let a = resize_area(op.start, op.grip, (p.0 - op.from.0, p.1 - op.from.1), op.mon, keep);
            if s.area != Some(a) {
                apply_area(s, a);
            }
        }
    }

    /// The button is up (or the capture was lost): the area stays and is remembered.
    unsafe fn op_end(s: &mut State) {
        unsafe {
            if s.op.take().is_some() {
                ReleaseCapture();
                if let Some(a) = s.area {
                    remember(s, a);
                }
            }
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

    /// The cursor that goes with a grip (arrow outside every grip).
    fn grip_cursor(g: Option<Grip>) -> windows_sys::core::PCWSTR {
        match g {
            Some(Grip::N | Grip::S) => IDC_SIZENS,
            Some(Grip::W | Grip::E) => IDC_SIZEWE,
            Some(Grip::NW | Grip::SE) => IDC_SIZENWSE,
            Some(Grip::NE | Grip::SW) => IDC_SIZENESW,
            Some(Grip::Move) => IDC_SIZEALL,
            None => IDC_ARROW,
        }
    }

    /// The invisible grab zone around the area: resize cursors and the drag itself.
    unsafe extern "system" fn grab_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe {
            match msg {
                WM_ERASEBKGND => 1,
                WM_SETCURSOR => {
                    let g = st(|s| s.op.map(|o| o.grip).or_else(|| s.area.zip(winsys::cursor_pos()).and_then(|(a, p)| grip_at_mon(a, area_mon(s, a), p)))).flatten();
                    SetCursor(LoadCursorW(std::ptr::null_mut(), grip_cursor(g)));
                    1
                }
                WM_LBUTTONDOWN => {
                    let p = screen_pt(hwnd, lp);
                    st(|s| {
                        if let Some(g) = s.area.and_then(|a| grip_at_mon(a, area_mon(s, a), p)) {
                            if op_start(s, g, p) {
                                SetCapture(hwnd);
                            }
                        }
                    });
                    0
                }
                WM_MOUSEMOVE => {
                    let p = screen_pt(hwnd, lp);
                    st(|s| op_move(s, p));
                    0
                }
                WM_LBUTTONUP | WM_CAPTURECHANGED => {
                    st(|s| op_end(s));
                    0
                }
                // Other buttons do nothing here.
                WM_RBUTTONDOWN | WM_MBUTTONDOWN => 0,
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
                    // Move grip: six dots on a button-coloured square.
                    let g = s.bar_grip;
                    let gb = CreateSolidBrush(rgb(42, 44, 49));
                    FillRect(hdc, &g, gb);
                    DeleteObject(gb as HGDIOBJ);
                    let dot = CreateSolidBrush(rgb(170, 175, 185));
                    let (cx, cy) = ((g.left + g.right) / 2, (g.top + g.bottom) / 2);
                    for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1), (0, 2), (1, 2)] {
                        let (dx, dy) = (cx - 4 + i * 6, cy - 7 + j * 6);
                        FillRect(hdc, &RECT { left: dx, top: dy, right: dx + 2, bottom: dy + 2 }, dot);
                    }
                    DeleteObject(dot as HGDIOBJ);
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
                    // The four-arrow cursor over the move grip (and during a move).
                    let over = st(|s| {
                        let g = s.bar_grip;
                        let p = winsys::cursor_pos().unwrap_or((-1, -1));
                        let (x, y) = (p.0 - s.bar_rect.0, p.1 - s.bar_rect.1);
                        s.op.is_some() || (x >= g.left && x < g.right && y >= g.top && y < g.bottom)
                    })
                    .unwrap_or(false);
                    SetCursor(LoadCursorW(std::ptr::null_mut(), if over { IDC_SIZEALL } else { IDC_ARROW }));
                    1
                }
                WM_LBUTTONDOWN => {
                    let (x, y) = lo_hi(lp);
                    let p = screen_pt(hwnd, lp);
                    st(|s| {
                        let g = s.bar_grip;
                        if s.area.is_some() && x >= g.left && x < g.right && y >= g.top && y < g.bottom {
                            if op_start(s, Grip::Move, p) {
                                SetCapture(hwnd);
                            }
                            return;
                        }
                        let hit = s.bar_buttons.iter().find(|(_, _, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom).map(|b| b.0);
                        match hit {
                            Some(B_CHANGE) => enter_select(s),
                            Some(_) => PostQuitMessage(0),
                            None => {}
                        }
                    });
                    0
                }
                WM_MOUSEMOVE => {
                    let p = screen_pt(hwnd, lp);
                    st(|s| op_move(s, p));
                    0
                }
                WM_LBUTTONUP | WM_CAPTURECHANGED => {
                    st(|s| op_end(s));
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
            let grab_class = make_class("NinjaSightBurstGrab", grab_proc);
            let ring_class = make_class("NinjaSightBurstRing", ring_proc);
            let bar_class = make_class("NinjaSightBurstBar", bar_proc);
            // Created in this order: the bar ends on top, the catcher at the bottom.
            let catch = make_window(&catch_class, WS_EX_LAYERED);
            let grab = make_window(&grab_class, WS_EX_LAYERED);
            let ring = make_window(&ring_class, 0);
            let bar = make_window(&bar_class, 0);
            if catch.is_null() || grab.is_null() || ring.is_null() || bar.is_null() {
                return 1;
            }
            // Alpha 1 of 255: invisible, but they still receive the clicks.
            SetLayeredWindowAttributes(catch, 0, 1, LWA_ALPHA);
            SetLayeredWindowAttributes(grab, 0, 1, LWA_ALPHA);
            let font = CreateFontW(-16, 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
            ST.with(|c| {
                *c.borrow_mut() = Some(State {
                    v,
                    mons: winsys::monitors(),
                    catch,
                    grab,
                    ring,
                    bar,
                    font,
                    stop,
                    drag: None,
                    snap: Snap::Free,
                    area: None,
                    ring_key: None,
                    ring_color: rgb(76, 154, 255),
                    op: None,
                    bar_rect: (0, 0, 0, 0),
                    bar_grip: RECT { left: 0, top: 0, right: 0, bottom: 0 },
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
            // The last area, if it still fits a connected monitor: straight into the session.
            let mons: Vec<Rect> = winsys::monitors().iter().map(|m| (m.x, m.y, m.x + m.w, m.y + m.h)).collect();
            let restored = restore_area(settings.shot.burst.last_area, &mons);
            st(|s| match restored {
                Some(a) => enter_run(s, a),
                None => enter_select(s),
            });
            SetTimer(catch, 1, 30, None);
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            for h in [bar, ring, grab, catch] {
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
