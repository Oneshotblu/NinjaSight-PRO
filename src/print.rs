//! Printing on the printers installed in Windows. The Print window shows the
//! pages as they will come out of the chosen printer (its real paper size and
//! printable area), with 1 to 20 pictures per page; pictures are dragged to
//! rearrange them, and each can be turned, fitted or made to fill its frame.
//! Pages are sent in the background.

use crate::app::*;
use crate::icons::{self, Icon, icon_button};
use eframe::egui::{self, Align2, Color32, CornerRadius, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};
use image::RgbaImage;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// Whole picture in its frame (white edges where the shapes differ).
    Fit,
    /// Frame filled, edges of the picture cut off where the shapes differ.
    Fill,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Paper {
    /// Whatever is set for the printer (also after its Properties).
    Printer,
    A4,
    A3,
    A5,
    Letter,
    Legal,
}

impl Paper {
    pub const ALL: [Paper; 6] = [Paper::Printer, Paper::A4, Paper::A3, Paper::A5, Paper::Letter, Paper::Legal];
    pub fn label(self) -> &'static str {
        match self {
            Paper::Printer => "As set for the printer",
            Paper::A4 => "A4 (210 × 297 mm)",
            Paper::A3 => "A3 (297 × 420 mm)",
            Paper::A5 => "A5 (148 × 210 mm)",
            Paper::Letter => "Letter (8.5 × 11 in)",
            Paper::Legal => "Legal (8.5 × 14 in)",
        }
    }
    /// Portrait size in mm.
    pub fn mm(self) -> (f32, f32) {
        match self {
            Paper::Printer | Paper::A4 => (210.0, 297.0),
            Paper::A3 => (297.0, 420.0),
            Paper::A5 => (148.0, 210.0),
            Paper::Letter => (215.9, 279.4),
            Paper::Legal => (215.9, 355.6),
        }
    }
    /// Windows paper code (DMPAPER_*).
    fn code(self) -> i16 {
        match self {
            Paper::Printer => 0,
            Paper::A4 => 9,
            Paper::A3 => 8,
            Paper::A5 => 11,
            Paper::Letter => 1,
            Paper::Legal => 5,
        }
    }
}

/// Pictures per page offered.
pub const PER_PAGE: [usize; 7] = [1, 2, 4, 6, 9, 12, 20];

/// What one picture of the print job comes from.
#[derive(Clone)]
pub enum Src {
    /// The picture open in the viewer (with and without its annotations).
    Current { plain: Arc<RgbaImage>, annotated: Option<Arc<RgbaImage>> },
    File(PathBuf),
}

#[derive(Clone)]
pub struct PrintItem {
    pub src: Src,
    pub name: String,
    /// Extra quarter turns clockwise.
    pub rot: u8,
    /// Fit / fill for this picture only (None = the general choice).
    pub fill: Option<bool>,
}

/// Size of the page and its printable area (mm), as the printer driver says.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PageInfo {
    pub w: f32,
    pub h: f32,
    pub off_x: f32,
    pub off_y: f32,
    pub pw: f32,
    pub ph: f32,
}

impl PageInfo {
    fn from_paper(p: Paper, landscape: bool) -> PageInfo {
        let (mut w, mut h) = p.mm();
        if landscape {
            std::mem::swap(&mut w, &mut h);
        }
        PageInfo { w, h, off_x: 4.0, off_y: 4.0, pw: w - 8.0, ph: h - 8.0 }
    }
}

/// Layout settings shared by the preview and the printer.
#[derive(Clone, Copy)]
pub struct Layout {
    pub per_page: usize,
    pub margin_mm: f32,
    pub gap_mm: f32,
    pub caption: bool,
    pub placement: Placement,
    pub auto_rotate: bool,
}

type Loaded = (String, Option<(egui::ColorImage, [u32; 2])>);

pub struct PrintUi {
    pub open: bool,
    /// Open as soon as the picture has loaded (command line).
    pub open_pending: bool,
    pub items: Vec<PrintItem>,
    pub annotations: bool,
    pub placement: Placement,
    pub auto_rotate: bool,
    pub margin_mm: f32,
    pub gap_mm: f32,
    pub caption: bool,
    pub per_page: usize,
    pub printers: Vec<String>,
    pub printer: String,
    pub paper: Paper,
    pub landscape: bool,
    pub copies: u32,
    /// Printer settings chosen in its Properties window.
    devmode: Option<(String, Vec<u8>)>,
    info: Option<((String, Paper, bool, u64), PageInfo)>,
    pub page: usize,
    pub sel: Option<usize>,
    drag_from: Option<usize>,
    tex: HashMap<String, Option<(egui::TextureHandle, [u32; 2])>>,
    loading: HashSet<String>,
    tx: crossbeam_channel::Sender<Loaded>,
    rx: crossbeam_channel::Receiver<Loaded>,
}

impl Default for PrintUi {
    fn default() -> Self {
        let (tx, rx) = crossbeam_channel::unbounded();
        Self {
            open: false,
            open_pending: false,
            items: Vec::new(),
            annotations: true,
            placement: Placement::Fit,
            auto_rotate: true,
            margin_mm: 8.0,
            gap_mm: 4.0,
            caption: false,
            per_page: 1,
            printers: Vec::new(),
            printer: String::new(),
            paper: Paper::Printer,
            landscape: false,
            copies: 1,
            devmode: None,
            info: None,
            page: 0,
            sel: None,
            drag_from: None,
            tex: HashMap::new(),
            loading: HashSet::new(),
            tx,
            rx,
        }
    }
}

impl PrintUi {
    pub fn layout(&self) -> Layout {
        Layout { per_page: self.per_page.max(1), margin_mm: self.margin_mm, gap_mm: self.gap_mm, caption: self.caption, placement: self.placement, auto_rotate: self.auto_rotate }
    }
    pub fn pages(&self) -> usize {
        self.items.len().div_ceil(self.per_page.max(1)).max(1)
    }
    fn devmode_for(&self) -> Option<&[u8]> {
        self.devmode.as_ref().filter(|(p, _)| *p == self.printer).map(|(_, d)| d.as_slice())
    }
    fn page_info(&mut self) -> PageInfo {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&self.devmode_for().map(|d| d.to_vec()), &mut h);
        let key = (self.printer.clone(), self.paper, self.landscape, std::hash::Hasher::finish(&h));
        if let Some((k, i)) = &self.info {
            if *k == key {
                return *i;
            }
        }
        let i = imp::page_info(&self.printer, self.paper, self.landscape, self.copies, self.devmode_for()).unwrap_or_else(|| PageInfo::from_paper(self.paper, self.landscape));
        self.info = Some((key, i));
        i
    }
}

fn item_key(it: &PrintItem, annotations: bool) -> String {
    match &it.src {
        Src::Current { annotated, .. } => format!("current:{}", annotations && annotated.is_some()),
        Src::File(p) => format!("{}|{}", p.display(), annotations),
    }
}

/// Columns and rows for `n` pictures on a page area `w` × `h`.
pub fn grid(n: usize, w: f32, h: f32) -> (usize, usize) {
    let wide = w > h;
    match n {
        0..=1 => (1, 1),
        2 => if wide { (2, 1) } else { (1, 2) },
        3..=4 => (2, 2),
        5..=6 => if wide { (3, 2) } else { (2, 3) },
        7..=9 => (3, 3),
        10..=12 => if wide { (4, 3) } else { (3, 4) },
        _ => if wide { (5, 4) } else { (4, 5) },
    }
}

/// The frames of one page, in mm from the top-left corner of the paper:
/// (picture frame x, y, w, h) and the caption line below each.
pub fn cells(info: &PageInfo, l: &Layout) -> Vec<((f32, f32, f32, f32), Option<(f32, f32, f32, f32)>)> {
    let x0 = l.margin_mm.max(info.off_x);
    let y0 = l.margin_mm.max(info.off_y);
    let x1 = (info.w - l.margin_mm).min(info.off_x + info.pw);
    let y1 = (info.h - l.margin_mm).min(info.off_y + info.ph);
    let (aw, ah) = ((x1 - x0).max(10.0), (y1 - y0).max(10.0));
    let (cols, rows) = grid(l.per_page, aw, ah);
    let cw = ((aw - l.gap_mm * (cols as f32 - 1.0)) / cols as f32).max(5.0);
    let ch = ((ah - l.gap_mm * (rows as f32 - 1.0)) / rows as f32).max(5.0);
    let cap = if l.caption { (ch * 0.12).clamp(3.5, 7.0) } else { 0.0 };
    let mut v = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            let x = x0 + c as f32 * (cw + l.gap_mm);
            let y = y0 + r as f32 * (ch + l.gap_mm);
            v.push(((x, y, cw, ch - cap), if l.caption { Some((x, y + ch - cap, cw, cap)) } else { None }));
        }
    }
    v.truncate(l.per_page.max(1));
    v
}

/// Where a `w` × `h` picture goes in a frame `aw` × `ah`: (destination x, y,
/// w, h) inside the frame and the source crop (x, y, w, h).
pub fn place(w: f32, h: f32, aw: f32, ah: f32, fill: bool) -> ((f32, f32, f32, f32), (f32, f32, f32, f32)) {
    let k = if fill { (aw / w).max(ah / h) } else { (aw / w).min(ah / h) };
    if fill {
        let sw = (aw / k).min(w);
        let sh = (ah / k).min(h);
        ((0.0, 0.0, aw, ah), ((w - sw) / 2.0, (h - sh) / 2.0, sw, sh))
    } else {
        let (dw, dh) = (w * k, h * k);
        (((aw - dw) / 2.0, (ah - dh) / 2.0, dw, dh), (0.0, 0.0, w, h))
    }
}

/// Quarter turns a picture gets in a frame: its own turns, plus one when
/// "turn to match" is on and its shape differs from the frame's.
fn turns(it: &PrintItem, size: [u32; 2], frame: (f32, f32), l: &Layout) -> u8 {
    let mut q = it.rot % 4;
    let (w, h) = if q % 2 == 1 { (size[1], size[0]) } else { (size[0], size[1]) };
    if l.auto_rotate && w != h && (w > h) != (frame.0 > frame.1) {
        q = (q + 1) % 4;
    }
    q
}

fn is_fill(it: &PrintItem, l: &Layout) -> bool {
    it.fill.unwrap_or(l.placement == Placement::Fill)
}

/// Point (fractions) of the turned picture → the same point of the original.
fn rot_to_orig(x: f32, y: f32, q: u8) -> Pos2 {
    match q % 4 {
        0 => pos2(x, y),
        1 => pos2(y, 1.0 - x),
        2 => pos2(1.0 - x, 1.0 - y),
        _ => pos2(1.0 - y, x),
    }
}

/// Opens the Print window with the picture on screen (or the folder).
pub fn open(app: &mut App) {
    let p = &mut app.print;
    p.items.clear();
    p.page = 0;
    p.sel = None;
    if let Some(d) = app.doc.as_ref() {
        let plain = d.display.clone();
        let annotated = if d.annotations.is_empty() { None } else { Some(Arc::new(d.flatten(d.display.width(), d.display.height(), crate::imaging::Filter::Lanczos, true))) };
        let name = app.current.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| d.title());
        p.items.push(PrintItem { src: Src::Current { plain, annotated }, name, rot: 0, fill: None });
    } else {
        add_folder(app);
    }
    let p = &mut app.print;
    p.printers = imp::printers();
    if p.printer.is_empty() || !p.printers.contains(&p.printer) {
        p.printer = imp::default_printer().filter(|d| p.printers.contains(d)).or_else(|| p.printers.first().cloned()).unwrap_or_default();
    }
    p.open = true;
}

fn add_folder(app: &mut App) {
    let cur = app.current.clone();
    let has_current = app.print.items.iter().any(|i| matches!(i.src, Src::Current { .. }));
    for e in &app.folder {
        if (crate::imaging::is_image_path(&e.path) || crate::imaging::is_project_path(&e.path)) && !(has_current && Some(&e.path) == cur.as_ref()) {
            let name = e.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            app.print.items.push(PrintItem { src: Src::File(e.path.clone()), name, rot: 0, fill: None });
        }
    }
}

fn request(p: &mut PrintUi, ctx: &egui::Context, it: &PrintItem) {
    let key = item_key(it, p.annotations);
    if p.tex.contains_key(&key) || p.loading.contains(&key) || p.loading.len() >= 4 {
        return;
    }
    p.loading.insert(key.clone());
    let tx = p.tx.clone();
    let c = ctx.clone();
    let src = it.src.clone();
    let ann = p.annotations;
    std::thread::spawn(move || {
        let r = std::panic::catch_unwind(|| {
            let img = match &src {
                Src::Current { plain, annotated } => if ann { annotated.clone().unwrap_or_else(|| plain.clone()) } else { plain.clone() },
                Src::File(path) => Arc::new(load_for_print(path, ann).ok()?),
            };
            let full = [img.width(), img.height()];
            let k = (900.0 / full[0].max(full[1]) as f32).min(1.0);
            let small = if k < 1.0 {
                crate::imaging::resize_rgba(&img, ((full[0] as f32 * k) as u32).max(1), ((full[1] as f32 * k) as u32).max(1), None, crate::imaging::Filter::Bilinear)
            } else {
                (*img).clone()
            };
            Some((egui::ColorImage::from_rgba_unmultiplied([small.width() as usize, small.height() as usize], small.as_raw()), full))
        })
        .ok()
        .flatten();
        let _ = tx.send((key, r));
        c.request_repaint();
    });
}

/// Draws one page at `k` screen points per mm. Returns the screen frame of
/// each picture slot of the page (with the item index it holds, if any).
fn draw_page(p: &mut PrintUi, ctx: &egui::Context, painter: &egui::Painter, page: usize, rect: Rect, info: &PageInfo, selected: Option<usize>, small: bool) -> Vec<(Rect, usize, Option<usize>)> {
    let l = p.layout();
    let k = rect.width() / info.w;
    painter.rect_filled(rect.translate(vec2(2.0, 3.0)), CornerRadius::same(2), Color32::from_black_alpha(90));
    painter.rect_filled(rect, CornerRadius::same(2), Color32::WHITE);
    let mm = |x: f32, y: f32| pos2(rect.min.x + x * k, rect.min.y + y * k);
    if !small {
        // Printable area of the printer (faint).
        let pr = Rect::from_min_size(mm(info.off_x, info.off_y), vec2(info.pw * k, info.ph * k));
        painter.rect_stroke(pr, 0.0, Stroke::new(1.0, Color32::from_rgba_unmultiplied(120, 150, 200, 70)), StrokeKind::Inside);
    }
    let mut slots = Vec::new();
    for (slot, (f, cap)) in cells(info, &l).into_iter().enumerate() {
        let fr = Rect::from_min_size(mm(f.0, f.1), vec2(f.2 * k, f.3 * k));
        let idx = page * l.per_page + slot;
        let item = p.items.get(idx).cloned();
        slots.push((fr, slot, item.as_ref().map(|_| idx)));
        let Some(it) = item else {
            if !small {
                painter.rect_stroke(fr, CornerRadius::same(3), Stroke::new(1.0, Color32::from_gray(205)), StrokeKind::Inside);
            }
            continue;
        };
        request(p, ctx, &it);
        let key = item_key(&it, p.annotations);
        match p.tex.get(&key) {
            Some(Some((tex, full))) => {
                let q = turns(&it, *full, (f.2, f.3), &l);
                let (w, h) = if q % 2 == 1 { (full[1] as f32, full[0] as f32) } else { (full[0] as f32, full[1] as f32) };
                let ((dx, dy, dw, dh), (sx, sy, sw, sh)) = place(w, h, f.2, f.3, is_fill(&it, &l));
                let dest = Rect::from_min_size(mm(f.0 + dx, f.1 + dy), vec2(dw * k, dh * k));
                let (fx0, fy0, fx1, fy1) = (sx / w, sy / h, (sx + sw) / w, (sy + sh) / h);
                let uvs = [rot_to_orig(fx0, fy0, q), rot_to_orig(fx1, fy0, q), rot_to_orig(fx1, fy1, q), rot_to_orig(fx0, fy1, q)];
                let corners = [dest.left_top(), dest.right_top(), dest.right_bottom(), dest.left_bottom()];
                let mut mesh = egui::Mesh::with_texture(tex.id());
                for (c, uv) in corners.iter().zip(uvs) {
                    mesh.vertices.push(egui::epaint::Vertex { pos: *c, uv, color: Color32::WHITE });
                }
                mesh.add_triangle(0, 1, 2);
                mesh.add_triangle(0, 2, 3);
                painter.add(egui::Shape::mesh(mesh));
            }
            Some(None) => {
                painter.rect_filled(fr, 0.0, Color32::from_rgb(250, 230, 230));
                if !small {
                    painter.text(fr.center(), Align2::CENTER_CENTER, "Cannot read this file", egui::FontId::proportional(11.0), Color32::from_rgb(170, 60, 50));
                }
            }
            None => {
                painter.rect_filled(fr, 0.0, Color32::from_gray(232));
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
        if let Some(c) = cap {
            let cr = Rect::from_min_size(mm(c.0, c.1), vec2(c.2 * k, c.3 * k));
            let size = (c.3 * k * 0.62).max(4.0);
            painter.with_clip_rect(cr).text(cr.center(), Align2::CENTER_CENTER, &it.name, egui::FontId::proportional(size), Color32::from_gray(40));
        }
        if !small && selected == Some(idx) {
            painter.rect_stroke(fr.expand(2.0), CornerRadius::same(3), Stroke::new(2.5, icons::ACCENT), StrokeKind::Outside);
        }
    }
    slots
}

pub fn window(app: &mut App, ctx: &egui::Context) {
    if app.print.open_pending && app.doc.is_some() && !app.folder.is_empty() {
        app.print.open_pending = false;
        open(app);
        app.print.per_page = 4;
        add_folder(app);
    }
    if !app.print.open {
        return;
    }
    // Collect loaded previews.
    while let Ok((key, img)) = app.print.rx.try_recv() {
        app.print.loading.remove(&key);
        let t = img.map(|(ci, full)| (ctx.load_texture(format!("print-{key}"), ci, egui::TextureOptions::LINEAR), full));
        app.print.tex.insert(key, t);
    }
    if app.show_browser {
        // Adding pictures through the image browser: the window waits behind it.
        return;
    }
    let pal = icons::palette(app.dark());
    let area = crate::chrome::dialog_area(ctx);
    let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let mut go = false;
    let mut want_add = false;
    let mut want_props = false;
    let info = app.print.page_info();
    let has_doc = app.doc.is_some();
    let folder_n = app.folder.len();
    egui::Window::new("Print")
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .title_bar(false)
        .fixed_rect(area)
        .frame(egui::Frame::new().fill(pal.chrome.to_opaque()).corner_radius(CornerRadius::same(12)).shadow(egui::epaint::Shadow { offset: [0, 6], blur: 24, spread: 0, color: Color32::from_black_alpha(120) }).inner_margin(egui::Margin::same(12)))
        .show(ctx, |ui| {
            let full = ui.available_rect_before_wrap();
            let side_w = 300.0f32.min(full.width() * 0.4);
            let preview = Rect::from_min_max(full.min, pos2(full.max.x - side_w - 12.0, full.max.y));
            let side = Rect::from_min_max(pos2(preview.max.x + 12.0, full.min.y), full.max);

            // ----- Preview: the page, then the page strip below it.
            let pages = app.print.pages();
            if app.print.page >= pages {
                app.print.page = pages - 1;
            }
            let strip_h = if pages > 1 { 96.0 } else { 0.0 };
            let head = Rect::from_min_size(preview.min, vec2(preview.width(), 30.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(head), |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), egui::Sense::hover());
                    icons::paint(ui.painter(), r, Icon::Printer, pal.accent);
                    ui.label(egui::RichText::new("Print").font(icons::semibold(18.0)));
                    ui.add_space(12.0);
                    let page = app.print.page;
                    if icon_button(ui, Icon::ChevronLeft, "Previous page", false, page > 0).clicked() {
                        app.print.page -= 1;
                    }
                    ui.label(format!("Page {} of {}", page + 1, pages));
                    if icon_button(ui, Icon::ChevronRight, "Next page", false, page + 1 < pages).clicked() {
                        app.print.page += 1;
                    }
                    ui.label(egui::RichText::new(format!("   {:.0} × {:.0} mm · {} picture(s)", info.w, info.h, app.print.items.len())).size(12.0).color(pal.text_dim));
                });
            });
            let page_area = Rect::from_min_max(pos2(preview.min.x, head.max.y + 8.0), pos2(preview.max.x, preview.max.y - strip_h - 8.0));
            let k = ((page_area.width() - 20.0) / info.w).min((page_area.height() - 20.0) / info.h).max(0.1);
            let page_rect = Rect::from_center_size(page_area.center(), vec2(info.w * k, info.h * k));
            ui.painter().rect_filled(page_area, CornerRadius::same(8), Color32::from_black_alpha(60));
            let painter = ui.painter().clone();
            let page = app.print.page;
            let sel = app.print.sel;
            let slots = draw_page(&mut app.print, ctx, &painter, page, page_rect, &info, sel, false);
            // Click to select, drag onto another frame to swap (also an empty one).
            let pointer = ctx.input(|i| i.pointer.interact_pos());
            for (r, slot, idx) in &slots {
                let resp = ui.interact(*r, egui::Id::unique(("print-slot", *slot)), egui::Sense::click_and_drag());
                if resp.hovered() && idx.is_some() && app.print.drag_from.is_none() {
                    painter.rect_stroke(*r, CornerRadius::same(3), Stroke::new(1.5, icons::ACCENT.gamma_multiply(0.6)), StrokeKind::Outside);
                }
                if resp.clicked() {
                    app.print.sel = *idx;
                    if idx.is_none() {
                        want_add = true;
                    }
                }
                if resp.drag_started() {
                    app.print.drag_from = *idx;
                    app.print.sel = *idx;
                }
                let resp = resp.on_hover_text(if idx.is_some() { "Click to select · drag onto another frame or page to move it" } else { "Empty frame · click to add pictures" });
                let _ = resp;
            }
            if let Some(from) = app.print.drag_from {
                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                if let Some(m) = pointer {
                    if let Some((r, _, _)) = slots.iter().find(|(r, _, _)| r.contains(m)) {
                        painter.rect_stroke(*r, CornerRadius::same(3), Stroke::new(2.5, icons::ACCENT), StrokeKind::Outside);
                    }
                    painter.circle_filled(m, 6.0, icons::ACCENT);
                }
                if ctx.input(|i| i.pointer.any_released()) {
                    app.print.drag_from = None;
                    if let Some(m) = pointer {
                        if let Some((_, slot, _)) = slots.iter().find(|(r, _, _)| r.contains(m)) {
                            let to = page * app.print.per_page + slot;
                            let n = app.print.items.len();
                            if to < n && to != from {
                                app.print.items.swap(from, to);
                                app.print.sel = Some(to);
                            } else if to >= n && from < n {
                                let it = app.print.items.remove(from);
                                app.print.items.push(it);
                                app.print.sel = Some(app.print.items.len() - 1);
                            }
                        } else if let Some(pg) = ctx.data(|d| d.get_temp::<Vec<(Rect, usize)>>(egui::Id::unique("print-page-thumbs"))).and_then(|v| v.into_iter().find(|(r, _)| r.contains(m)).map(|(_, p)| p)) {
                            // Dropped on another page: goes to the start of it.
                            let it = app.print.items.remove(from);
                            let at = (pg * app.print.per_page).min(app.print.items.len());
                            app.print.items.insert(at, it);
                            app.print.sel = Some(at);
                            app.print.page = pg;
                        }
                    }
                }
            }
            // Page strip.
            if pages > 1 {
                let strip = Rect::from_min_max(pos2(preview.min.x, preview.max.y - strip_h), preview.max);
                ui.scope_builder(egui::UiBuilder::new().max_rect(strip), |ui| {
                    egui::ScrollArea::horizontal().id_salt("print-pages").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let th = strip_h - 26.0;
                            let tw = th * info.w / info.h;
                            let mut rects = Vec::new();
                            for pg in 0..pages {
                                ui.vertical(|ui| {
                                    let (r, resp) = ui.allocate_exact_size(vec2(tw + 8.0, th + 8.0), egui::Sense::click());
                                    let pr = r.shrink(4.0);
                                    let painter = ui.painter().clone();
                                    draw_page(&mut app.print, ctx, &painter, pg, pr, &info, None, true);
                                    if pg == app.print.page {
                                        painter.rect_stroke(r, CornerRadius::same(4), Stroke::new(2.0, icons::ACCENT), StrokeKind::Inside);
                                    }
                                    if resp.clicked() {
                                        app.print.page = pg;
                                    }
                                    rects.push((r, pg));
                                    ui.label(egui::RichText::new(format!("{}", pg + 1)).size(11.0).color(pal.text_dim));
                                });
                            }
                            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("print-page-thumbs"), rects));
                        });
                    });
                });
            }

            // ----- Options on the right.
            ui.scope_builder(egui::UiBuilder::new().max_rect(side), |ui| {
                egui::ScrollArea::vertical().id_salt("print-options").auto_shrink([false, false]).max_height(side.height() - 52.0).show(ui, |ui| {
                    let p = &mut app.print;
                    ui.label(egui::RichText::new("Printer").strong());
                    if p.printers.is_empty() {
                        ui.label(egui::RichText::new("No printer is installed in Windows.").color(Color32::from_rgb(230, 110, 90)));
                    } else {
                        egui::ComboBox::from_id_salt("printer").width(side.width() - 20.0).selected_text(p.printer.clone()).show_ui(ui, |ui| {
                            for name in p.printers.clone() {
                                ui.selectable_value(&mut p.printer, name.clone(), name);
                            }
                        });
                        ui.horizontal(|ui| {
                            if ui.button("Printer properties…").on_hover_text("The printer's own settings: paper, quality, colour, tray…").clicked() {
                                want_props = true;
                            }
                            ui.label("Copies");
                            ui.add(egui::DragValue::new(&mut p.copies).range(1..=99));
                        });
                    }
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("Paper").strong());
                    egui::ComboBox::from_id_salt("paper").width(side.width() - 20.0).selected_text(p.paper.label()).show_ui(ui, |ui| {
                        for pp in Paper::ALL {
                            ui.selectable_value(&mut p.paper, pp, pp.label());
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut p.landscape, false, "Portrait");
                        ui.selectable_value(&mut p.landscape, true, "Landscape");
                    });
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("Pictures per page").strong());
                    ui.horizontal_wrapped(|ui| {
                        // Seven equal buttons sharing the width (before, "20" wrapped alone).
                        let gap = 4.0;
                        ui.spacing_mut().item_spacing.x = gap;
                        let bw = ((ui.available_width() - gap * (PER_PAGE.len() as f32 - 1.0)) / PER_PAGE.len() as f32).clamp(26.0, 48.0);
                        for n in PER_PAGE {
                            if ui.add(egui::Button::selectable(p.per_page == n, format!("{n}")).min_size(vec2(bw, 28.0))).clicked() {
                                p.per_page = n;
                                p.page = 0;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut p.placement, Placement::Fit, "Whole picture");
                        ui.radio_value(&mut p.placement, Placement::Fill, "Fill the frame");
                    });
                    ui.checkbox(&mut p.auto_rotate, "Turn pictures to match their frame");
                    ui.checkbox(&mut p.annotations, "With notes and drawings");
                    ui.checkbox(&mut p.caption, "File name under each picture");
                    ui.horizontal(|ui| {
                        ui.label("Margins");
                        ui.add(egui::DragValue::new(&mut p.margin_mm).range(0.0..=50.0).speed(0.5).suffix(" mm"));
                        ui.label("Spacing");
                        ui.add(egui::DragValue::new(&mut p.gap_mm).range(0.0..=30.0).speed(0.5).suffix(" mm"));
                    });
                    ui.separator();
                    ui.label(egui::RichText::new(format!("Pictures ({})", p.items.len())).strong());
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Add pictures…").clicked() {
                            want_add = true;
                        }
                        if folder_n > 1 && ui.button("Whole folder").on_hover_text("Add every picture of this folder").clicked() {
                            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("print-add-folder"), true));
                        }
                        if ui.add_enabled(!p.items.is_empty(), egui::Button::new("Remove all")).clicked() {
                            p.items.clear();
                            p.sel = None;
                            p.page = 0;
                        }
                    });
                    let _ = has_doc;
                    ui.add_space(6.0);
                    // The selected picture.
                    if let Some(i) = p.sel.filter(|i| *i < p.items.len()) {
                        egui::Frame::new().fill(pal.hover).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(egui::Label::new(egui::RichText::new(&p.items[i].name).strong()).truncate());
                            ui.horizontal(|ui| {
                                if icon_button(ui, Icon::RotateCcw, "Turn left", false, true).clicked() {
                                    p.items[i].rot = (p.items[i].rot + 3) % 4;
                                }
                                if icon_button(ui, Icon::RotateCw, "Turn right", false, true).clicked() {
                                    p.items[i].rot = (p.items[i].rot + 1) % 4;
                                }
                                let cur = p.items[i].fill;
                                if ui.selectable_label(cur == Some(false), "Whole").on_hover_text("Whole picture in its frame").clicked() {
                                    p.items[i].fill = Some(false);
                                }
                                if ui.selectable_label(cur == Some(true), "Fill").on_hover_text("Fill its frame").clicked() {
                                    p.items[i].fill = Some(true);
                                }
                                if ui.selectable_label(cur.is_none(), "As all").clicked() {
                                    p.items[i].fill = None;
                                }
                            });
                            ui.horizontal(|ui| {
                                if ui.add_enabled(i > 0, egui::Button::new("◀ Earlier")).clicked() {
                                    p.items.swap(i, i - 1);
                                    p.sel = Some(i - 1);
                                    p.page = (i - 1) / p.per_page.max(1);
                                }
                                if ui.add_enabled(i + 1 < p.items.len(), egui::Button::new("Later ▶")).clicked() {
                                    p.items.swap(i, i + 1);
                                    p.sel = Some(i + 1);
                                    p.page = (i + 1) / p.per_page.max(1);
                                }
                                if ui.button("Remove").clicked() {
                                    p.items.remove(i);
                                    p.sel = None;
                                }
                            });
                        });
                    } else {
                        ui.label(egui::RichText::new("Click a picture on the page to turn it, fit or fill its frame, or remove it. Drag pictures onto other frames (or onto a page below) to rearrange them.").size(11.5).color(pal.text_dim));
                    }
                });
                // Buttons at the bottom.
                let b = Rect::from_min_max(pos2(side.min.x, side.max.y - 40.0), side.max);
                ui.scope_builder(egui::UiBuilder::new().max_rect(b), |ui| {
                    ui.horizontal(|ui| {
                        let ok = !app.print.items.is_empty() && !app.print.printer.is_empty();
                        let btn = egui::Button::new(egui::RichText::new("Print").strong().color(pal.accent_text)).fill(icons::ACCENT).min_size(vec2(150.0, 34.0));
                        if ui.add_enabled(ok, btn).clicked() {
                            go = true;
                        }
                        if ui.add(egui::Button::new("Cancel").min_size(vec2(90.0, 34.0))).clicked() {
                            close = true;
                        }
                    });
                });
            });
        });
    if ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::unique("print-add-folder"))).unwrap_or(false) {
        add_folder(app);
    }
    if want_props {
        let p = &mut app.print;
        match imp::properties(&p.printer, p.paper, p.landscape, p.copies, p.devmode_for()) {
            Ok(Some((dm, landscape, copies))) => {
                p.devmode = Some((p.printer.clone(), dm));
                p.landscape = landscape;
                p.copies = copies.max(1);
                p.paper = Paper::Printer;
                p.info = None;
            }
            Ok(None) => {}
            Err(e) => app.error(e),
        }
    }
    if want_add {
        app.pick("Add pictures to print", crate::browser::PickKind::Open { multi: true, exts: vec![] }, app.folder_dir.clone(), |a, _, v| {
            for path in v {
                if crate::imaging::is_image_path(&path) || crate::imaging::is_project_path(&path) {
                    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    a.print.items.push(PrintItem { src: Src::File(path), name, rot: 0, fill: None });
                }
            }
        });
    }
    if close {
        app.print.open = false;
        app.print.drag_from = None;
    }
    if go {
        app.print.open = false;
        start(app, ctx);
    }
}

/// What the background printing needs.
pub struct Job {
    pub printer: String,
    pub devmode: Option<Vec<u8>>,
    pub paper: Paper,
    pub landscape: bool,
    pub copies: u32,
    pub items: Vec<PrintItem>,
    pub annotations: bool,
    pub layout: Layout,
    pub title: String,
}

fn start(app: &mut App, ctx: &egui::Context) {
    let p = &app.print;
    let job = Job {
        printer: p.printer.clone(),
        devmode: p.devmode_for().map(|d| d.to_vec()),
        paper: p.paper,
        landscape: p.landscape,
        copies: p.copies,
        items: p.items.clone(),
        annotations: p.annotations,
        layout: p.layout(),
        title: p.items.first().map(|i| i.name.clone()).unwrap_or_else(|| "NinjaSight Pro".into()),
    };
    let n = job.items.len().div_ceil(job.layout.per_page.max(1));
    app.spawn_task(ctx, &format!("Printing {n} page(s)…"), move || match imp::print(&job, None) {
        Ok(pages) => TaskResult::Done { msg: format!("{pages} page(s) sent to {}", job.printer), reveal: None },
        Err(e) => TaskResult::Failed(e),
    });
}

/// Loads a picture (or a project, flattened) for printing.
fn load_for_print(path: &PathBuf, annotations: bool) -> Result<RgbaImage, String> {
    if crate::imaging::is_project_path(path) {
        let p = crate::project::load(path)?;
        let d = crate::doc::Document::from_project(path, p)?;
        let (w, h) = (d.display.width(), d.display.height());
        return Ok(d.flatten(w, h, crate::imaging::Filter::Lanczos, annotations));
    }
    crate::imaging::load_path(path).map(|(d, _)| d.image)
}

fn item_image(it: &PrintItem, annotations: bool) -> Option<RgbaImage> {
    match &it.src {
        Src::Current { plain, annotated } => Some(if annotations { (**annotated.as_ref().unwrap_or(plain)).clone() } else { (**plain).clone() }),
        Src::File(p) => load_for_print(p, annotations).ok(),
    }
}

/// Self-test: prints `img` on two pages (1 per page, then 4 per page with
/// captions) to "Microsoft Print to PDF" into `out`. None when that printer is
/// not installed.
pub fn selftest_pdf(img: RgbaImage, out: &std::path::Path) -> Option<Result<usize, String>> {
    let name = "Microsoft Print to PDF".to_string();
    if !imp::printers().contains(&name) {
        return None;
    }
    let a = Arc::new(img);
    let it = |n: &str, rot: u8, fill: Option<bool>| PrintItem { src: Src::Current { plain: a.clone(), annotated: None }, name: n.into(), rot, fill };
    let mut job = Job {
        printer: name,
        devmode: None,
        paper: Paper::A4,
        landscape: false,
        copies: 1,
        items: vec![it("one.png", 0, None), it("two.png", 1, Some(true)), it("three.png", 0, Some(true)), it("four.png", 2, None), it("five.png", 0, None)],
        annotations: false,
        layout: Layout { per_page: 4, margin_mm: 8.0, gap_mm: 4.0, caption: true, placement: Placement::Fit, auto_rotate: true },
        title: "NinjaSight self-test".into(),
    };
    let _ = std::fs::remove_file(out);
    let r = imp::print(&job, Some(out));
    job.items.clear();
    Some(r)
}

#[cfg(windows)]
mod imp {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::Graphics::Printing::*;
    use windows_sys::Win32::Storage::Xps::{AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn from_wide(p: *const u16) -> String {
        if p.is_null() {
            return String::new();
        }
        unsafe {
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
        }
    }

    pub fn printers() -> Vec<String> {
        unsafe {
            let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
            let mut need = 0u32;
            let mut count = 0u32;
            EnumPrintersW(flags, std::ptr::null(), 4, std::ptr::null_mut(), 0, &mut need, &mut count);
            if need == 0 {
                return Vec::new();
            }
            let mut buf = vec![0u64; (need as usize).div_ceil(8)];
            if EnumPrintersW(flags, std::ptr::null(), 4, buf.as_mut_ptr() as *mut u8, need, &mut need, &mut count) == 0 {
                return Vec::new();
            }
            let infos = std::slice::from_raw_parts(buf.as_ptr() as *const PRINTER_INFO_4W, count as usize);
            let mut v: Vec<String> = infos.iter().map(|i| from_wide(i.pPrinterName)).filter(|s| !s.is_empty()).collect();
            v.sort_by_key(|s| s.to_lowercase());
            v
        }
    }

    pub fn default_printer() -> Option<String> {
        unsafe {
            let mut n = 0u32;
            GetDefaultPrinterW(std::ptr::null_mut(), &mut n);
            if n == 0 {
                return None;
            }
            let mut b = vec![0u16; n as usize];
            if GetDefaultPrinterW(b.as_mut_ptr(), &mut n) == 0 {
                return None;
            }
            Some(from_wide(b.as_ptr()))
        }
    }

    /// The printer's settings with paper, orientation and copies applied
    /// (starting from `base` when given). With `prompt`, the printer's own
    /// Properties window is shown first; None when it was cancelled.
    fn devmode(name: &str, paper: Paper, landscape: bool, copies: u32, base: Option<&[u8]>, prompt: bool) -> Option<Vec<u8>> {
        unsafe {
            let wn = wide(name);
            let mut h: PRINTER_HANDLE = std::mem::zeroed();
            if OpenPrinterW(wn.as_ptr(), &mut h, std::ptr::null()) == 0 {
                return None;
            }
            let size = DocumentPropertiesW(std::ptr::null_mut(), h, wn.as_ptr(), std::ptr::null_mut(), std::ptr::null(), 0);
            if size <= 0 {
                ClosePrinter(h);
                return None;
            }
            let words = (size as usize).div_ceil(8) + 8;
            let mut input = vec![0u64; words];
            let mut out = vec![0u64; words];
            let inp = input.as_mut_ptr() as *mut DEVMODEW;
            match base {
                Some(b) if b.len() <= words * 8 => std::ptr::copy_nonoverlapping(b.as_ptr(), inp as *mut u8, b.len()),
                _ => {
                    DocumentPropertiesW(std::ptr::null_mut(), h, wn.as_ptr(), inp, std::ptr::null(), DM_OUT_BUFFER);
                }
            }
            if !prompt || base.is_none() {
                let dm = &mut *inp;
                dm.Anonymous1.Anonymous1.dmOrientation = if landscape { 2 } else { 1 };
                dm.Anonymous1.Anonymous1.dmCopies = copies.clamp(1, 999) as i16;
                dm.dmFields |= DM_ORIENTATION | DM_COPIES;
                if paper != Paper::Printer {
                    dm.Anonymous1.Anonymous1.dmPaperSize = paper.code();
                    dm.dmFields |= DM_PAPERSIZE;
                }
            }
            let mode = DM_IN_BUFFER | DM_OUT_BUFFER | if prompt { DM_IN_PROMPT } else { 0 };
            let hwnd = if prompt { crate::winsys::main_hwnd() as _ } else { std::ptr::null_mut() };
            let r = DocumentPropertiesW(hwnd, h, wn.as_ptr(), out.as_mut_ptr() as *mut DEVMODEW, inp, mode);
            ClosePrinter(h);
            // IDOK = 1; IDCANCEL = 2.
            if r < 0 || (prompt && r != 1) {
                return None;
            }
            let bytes = std::slice::from_raw_parts(out.as_ptr() as *const u8, size as usize).to_vec();
            Some(bytes)
        }
    }

    /// The printer's Properties window: (settings, landscape, copies).
    pub fn properties(name: &str, paper: Paper, landscape: bool, copies: u32, base: Option<&[u8]>) -> Result<Option<(Vec<u8>, bool, u32)>, String> {
        if name.is_empty() {
            return Err("Choose a printer first.".into());
        }
        let start = match base {
            Some(b) => Some(b.to_vec()),
            None => devmode(name, paper, landscape, copies, None, false),
        };
        let Some(dm) = devmode(name, paper, landscape, copies, start.as_deref(), true) else { return Ok(None) };
        let d = unsafe { &*(dm.as_ptr() as *const DEVMODEW) };
        let (o, c) = unsafe { (d.Anonymous1.Anonymous1.dmOrientation, d.Anonymous1.Anonymous1.dmCopies) };
        Ok(Some((dm.clone(), o == 2, c.max(1) as u32)))
    }

    fn dc(name: &str, dm: Option<&[u8]>, info_only: bool) -> HDC {
        let wn = wide(name);
        let p = dm.map(|d| d.as_ptr() as *const DEVMODEW).unwrap_or(std::ptr::null());
        unsafe {
            if info_only {
                CreateICW(std::ptr::null(), wn.as_ptr(), std::ptr::null(), p)
            } else {
                CreateDCW(std::ptr::null(), wn.as_ptr(), std::ptr::null(), p)
            }
        }
    }

    struct Caps {
        dpi_x: f32,
        dpi_y: f32,
        off_x: f32,
        off_y: f32,
        info: PageInfo,
    }

    fn caps(hdc: HDC) -> Option<Caps> {
        unsafe {
            let g = |i: GET_DEVICE_CAPS_INDEX| GetDeviceCaps(hdc, i as i32) as f32;
            let (dx, dy) = (g(LOGPIXELSX).max(1.0), g(LOGPIXELSY).max(1.0));
            let (pw, ph) = (g(PHYSICALWIDTH), g(PHYSICALHEIGHT));
            if pw <= 0.0 || ph <= 0.0 {
                return None;
            }
            let (ox, oy) = (g(PHYSICALOFFSETX), g(PHYSICALOFFSETY));
            let mm_x = |v: f32| v / dx * 25.4;
            let mm_y = |v: f32| v / dy * 25.4;
            Some(Caps { dpi_x: dx, dpi_y: dy, off_x: ox, off_y: oy, info: PageInfo { w: mm_x(pw), h: mm_y(ph), off_x: mm_x(ox), off_y: mm_y(oy), pw: mm_x(g(HORZRES)), ph: mm_y(g(VERTRES)) } })
        }
    }

    pub fn page_info(name: &str, paper: Paper, landscape: bool, copies: u32, base: Option<&[u8]>) -> Option<PageInfo> {
        if name.is_empty() {
            return None;
        }
        let dm = match base {
            Some(b) => {
                // Properties chosen: still apply a paper picked afterwards.
                if paper == Paper::Printer { Some(b.to_vec()) } else { devmode(name, paper, landscape, copies, Some(b), false) }
            }
            None => devmode(name, paper, landscape, copies, None, false),
        };
        let hdc = dc(name, dm.as_deref(), true);
        if hdc.is_null() {
            return None;
        }
        let c = caps(hdc);
        unsafe {
            DeleteDC(hdc);
        }
        c.map(|c| c.info)
    }

    pub fn print(job: &Job, to_file: Option<&std::path::Path>) -> Result<usize, String> {
        let dm = match &job.devmode {
            Some(b) if job.paper == Paper::Printer => Some(b.clone()),
            b => devmode(&job.printer, job.paper, job.landscape, job.copies, b.as_deref(), false),
        };
        let hdc = dc(&job.printer, dm.as_deref(), false);
        if hdc.is_null() {
            return Err(format!("The printer “{}” could not be opened.", job.printer));
        }
        let Some(c) = caps(hdc) else {
            unsafe { DeleteDC(hdc) };
            return Err("The printer did not tell its paper size.".into());
        };
        unsafe {
            let name = wide(&job.title);
            let out = to_file.map(|p| wide(&p.to_string_lossy()));
            let di = DOCINFOW { cbSize: std::mem::size_of::<DOCINFOW>() as i32, lpszDocName: name.as_ptr(), lpszOutput: out.as_ref().map(|o| o.as_ptr()).unwrap_or(std::ptr::null()), lpszDatatype: std::ptr::null(), fwType: 0 };
            if StartDocW(hdc, &di) <= 0 {
                DeleteDC(hdc);
                return Err("The printer refused the document.".into());
            }
            // mm on the paper → device pixels of the printable area.
            let px = |x: f32| x / 25.4 * c.dpi_x - c.off_x;
            let py = |y: f32| y / 25.4 * c.dpi_y - c.off_y;
            let l = job.layout;
            let slots = cells(&c.info, &l);
            let mut pages = 0;
            for chunk in job.items.chunks(l.per_page.max(1)) {
                if StartPage(hdc) <= 0 {
                    AbortDoc(hdc);
                    DeleteDC(hdc);
                    return Err("The printer stopped the job.".into());
                }
                SetStretchBltMode(hdc, HALFTONE);
                SetBrushOrgEx(hdc, 0, 0, std::ptr::null_mut());
                for (it, (f, cap)) in chunk.iter().zip(slots.iter()) {
                    let Some(mut img) = item_image(it, job.annotations) else { continue };
                    let q = turns(it, [img.width(), img.height()], (f.2, f.3), &l);
                    img = match q {
                        1 => image::imageops::rotate90(&img),
                        2 => image::imageops::rotate180(&img),
                        3 => image::imageops::rotate270(&img),
                        _ => img,
                    };
                    let (iw, ih) = (img.width() as f32, img.height() as f32);
                    let ((dx, dy, dw, dh), (sx, sy, sw, sh)) = place(iw, ih, f.2, f.3, is_fill(it, &l));
                    if sx > 0.5 || sy > 0.5 || sw < iw - 0.5 || sh < ih - 0.5 {
                        img = image::imageops::crop_imm(&img, sx.round() as u32, sy.round() as u32, (sw.round() as u32).max(1), (sh.round() as u32).max(1)).to_image();
                    }
                    let (x0, y0) = (px(f.0 + dx), py(f.1 + dy));
                    let (x1, y1) = (px(f.0 + dx + dw), py(f.1 + dy + dh));
                    let (tw, th) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
                    if tw < img.width() as f32 * 0.98 {
                        img = crate::imaging::resize_rgba(&img, (tw.round() as u32).max(1), (th.round() as u32).max(1), None, crate::imaging::Filter::Lanczos);
                    }
                    let (w, h) = img.dimensions();
                    let mut bgra = vec![0u8; (w * h * 4) as usize];
                    for (i, p) in img.pixels().enumerate() {
                        let a = p[3] as u32;
                        let mix = |c: u8| ((c as u32 * a + 255 * (255 - a)) / 255) as u8;
                        bgra[i * 4] = mix(p[2]);
                        bgra[i * 4 + 1] = mix(p[1]);
                        bgra[i * 4 + 2] = mix(p[0]);
                        bgra[i * 4 + 3] = 255;
                    }
                    let mut bi: BITMAPINFO = std::mem::zeroed();
                    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                    bi.bmiHeader.biWidth = w as i32;
                    bi.bmiHeader.biHeight = -(h as i32);
                    bi.bmiHeader.biPlanes = 1;
                    bi.bmiHeader.biBitCount = 32;
                    StretchDIBits(hdc, x0.round() as i32, y0.round() as i32, tw.round() as i32, th.round() as i32, 0, 0, w as i32, h as i32, bgra.as_ptr() as *const core::ffi::c_void, &bi, DIB_RGB_COLORS, SRCCOPY);
                    if let Some(cp) = cap {
                        let font = CreateFontW(-((cp.3 * 0.6 / 25.4 * c.dpi_y) as i32).max(1), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
                        let old = SelectObject(hdc, font as HGDIOBJ);
                        let mut r = windows_sys::Win32::Foundation::RECT { left: px(cp.0) as i32, top: py(cp.1) as i32, right: px(cp.0 + cp.2) as i32, bottom: py(cp.1 + cp.3) as i32 };
                        let t: Vec<u16> = it.name.encode_utf16().collect();
                        DrawTextW(hdc, t.as_ptr(), t.len() as i32, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
                        SelectObject(hdc, old);
                        DeleteObject(font as HGDIOBJ);
                    }
                }
                EndPage(hdc);
                pages += 1;
            }
            if pages == 0 {
                AbortDoc(hdc);
                DeleteDC(hdc);
                return Err("There is nothing to print.".into());
            }
            EndDoc(hdc);
            DeleteDC(hdc);
            Ok(pages)
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    pub fn printers() -> Vec<String> {
        Vec::new()
    }
    pub fn default_printer() -> Option<String> {
        None
    }
    pub fn properties(_: &str, _: Paper, _: bool, _: u32, _: Option<&[u8]>) -> Result<Option<(Vec<u8>, bool, u32)>, String> {
        Err("Printing is available on Windows.".into())
    }
    pub fn page_info(_: &str, _: Paper, _: bool, _: u32, _: Option<&[u8]>) -> Option<PageInfo> {
        None
    }
    pub fn print(_: &Job, _: Option<&std::path::Path>) -> Result<usize, String> {
        Err("Printing is available on Windows.".into())
    }
}
