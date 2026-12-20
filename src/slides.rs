//! "Slides": pictures opened in their own floating windows (movable and
//! resizable), and a collage maker that combines them into one picture.

use crate::app::*;
use crate::i18n::tr;
use crate::icons;
use crate::imaging::{self, EncodeSettings, Filter, OutFormat};
use crossbeam_channel::Receiver;
use eframe::egui::{self, Align2, Color32, CornerRadius, Id, Order, Pos2, Rect, Stroke, StrokeKind, TextureHandle, pos2, vec2};
use image::RgbaImage;
use std::path::{Path, PathBuf};

const PREVIEW_MAX: u32 = 2048;

pub struct Slide {
    pub id: u64,
    pub path: PathBuf,
    pub name: String,
    pub tex: Option<TextureHandle>,
    pub size: [u32; 2],
    pub error: Option<String>,
    pub open: bool,
    pub in_collage: bool,
    /// Where the picture was drawn on screen last frame (for "as arranged" collages).
    pub screen_rect: Option<Rect>,
    /// Window position and size, changed only by the user (size keeps the photo's proportions).
    pub pos: Option<Pos2>,
    pub view_size: Option<egui::Vec2>,
    /// Screen cell assigned by open_many; the window is fitted into it once the size is known.
    pub cell: Option<Rect>,
    /// Normalised centre of the visible part in "Fill (crop)", and its zoom (1..=8).
    pub crop_center: Pos2,
    pub crop_zoom: f32,
    rx: Option<Receiver<Result<(egui::ColorImage, [u32; 2]), String>>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Grid,
    Row,
    Column,
    Arranged,
}

#[derive(Clone, Copy)]
pub struct CollageOpts {
    pub layout: Layout,
    pub columns: u32,
    pub width: u32,
    pub gap: u32,
    pub background: [u8; 3],
    pub fill_cells: bool,
    pub png: bool,
    pub quality: u8,
}

impl Default for CollageOpts {
    fn default() -> Self {
        Self { layout: Layout::Grid, columns: 0, width: 3000, gap: 16, background: [255, 255, 255], fill_cells: true, png: false, quality: 92 }
    }
}

#[derive(Default)]
pub struct Slides {
    pub list: Vec<Slide>,
    next_id: u64,
    pub collage_open: bool,
    pub collage: CollageOpts,
    /// Slide (index in `list`) being dragged in the collage preview.
    drag_from: Option<usize>,
    /// "As arranged on screen": leave out the picture shown in the centre.
    pub exclude_main: bool,
    /// Collages made in this session (for {counter} in the name).
    pub collage_counter: u32,
}

/// The picture shown in the centre of the viewer, as seen on screen: its
/// visible part (`uv`, 0..1 of the picture) and where that part is drawn.
#[derive(Clone, Copy)]
pub struct MainOnScreen {
    pub screen: Rect,
    pub uv: Rect,
    pub size: [u32; 2],
}

/// Where the centre picture is drawn (only its visible part inside the canvas).
pub fn main_on_screen(app: &App) -> Option<MainOnScreen> {
    let d = app.doc.as_ref()?;
    let img = crate::canvas::image_rect(app);
    let vis = img.intersect(app.view.canvas);
    if !vis.is_positive() || img.width() < 1.0 || img.height() < 1.0 {
        return None;
    }
    let uv = Rect::from_min_max(
        pos2((vis.min.x - img.min.x) / img.width(), (vis.min.y - img.min.y) / img.height()),
        pos2((vis.max.x - img.min.x) / img.width(), (vis.max.y - img.min.y) / img.height()),
    );
    Some(MainOnScreen { screen: vis, uv, size: [d.display.width(), d.display.height()] })
}

/// Visible part of an image (`uv` in 0..1) when it fills a box and is cropped.
pub fn fill_crop_uv(a_img: f32, a_box: f32, zoom: f32, center: Pos2) -> Rect {
    let (mut w, mut h) = if a_img > a_box { (a_box / a_img, 1.0) } else { (1.0, a_img / a_box) };
    let z = zoom.clamp(1.0, 8.0);
    w /= z;
    h /= z;
    let min_x = (center.x - w / 2.0).clamp(0.0, 1.0 - w);
    let min_y = (center.y - h / 2.0).clamp(0.0, 1.0 - h);
    Rect::from_min_size(pos2(min_x, min_y), vec2(w, h))
}

/// True when each picture can be zoomed/panned inside its cell (Grid "Fill", Row, Column).
fn zoomable_cells(o: &CollageOpts) -> bool {
    matches!(o.layout, Layout::Row | Layout::Column) || (o.layout == Layout::Grid && o.fill_cells)
}

/// Crops `img` to the normalised rectangle `uv`.
fn crop_uv(img: &RgbaImage, uv: Rect) -> RgbaImage {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let x0 = (uv.min.x * w).floor().clamp(0.0, w - 1.0) as u32;
    let y0 = (uv.min.y * h).floor().clamp(0.0, h - 1.0) as u32;
    let x1 = (uv.max.x * w).ceil().clamp(x0 as f32 + 1.0, w) as u32;
    let y1 = (uv.max.y * h).ceil().clamp(y0 as f32 + 1.0, h) as u32;
    if x0 == 0 && y0 == 0 && x1 == img.width() && y1 == img.height() {
        return img.clone();
    }
    image::imageops::crop_imm(img, x0, y0, x1 - x0, y1 - y0).to_image()
}

/// Loads a picture (or a project, flattened with its annotations).
pub fn load_full(path: &Path) -> Result<RgbaImage, String> {
    let d = crate::services::load_document(path, 0, None)?;
    if d.annotations.iter().any(|a| a.visible) {
        Ok(d.flatten(d.display.width(), d.display.height(), Filter::Lanczos, true))
    } else {
        Ok((*d.display).clone())
    }
}

impl Slides {
    pub fn add(&mut self, path: &Path, ctx: &egui::Context) {
        self.next_id += 1;
        let (tx, rx) = crossbeam_channel::bounded(1);
        let p = path.to_path_buf();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(|| {
                load_full(&p).map(|img| {
                    let size = [img.width(), img.height()];
                    let small = imaging::fit_thumbnail(&img, PREVIEW_MAX);
                    (egui::ColorImage::from_rgba_unmultiplied([small.width() as usize, small.height() as usize], small.as_raw()), size)
                })
            })
            .unwrap_or_else(|_| Err("The picture could not be decoded.".into()));
            let _ = tx.send(r);
            c.request_repaint();
        });
        self.list.push(Slide {
            id: self.next_id,
            path: path.to_path_buf(),
            name: path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            tex: None,
            size: [0, 0],
            error: None,
            open: true,
            in_collage: true,
            screen_rect: None,
            pos: None,
            view_size: None,
            cell: None,
            crop_center: pos2(0.5, 0.5),
            crop_zoom: 1.0,
            rx: Some(rx),
        });
    }

    fn poll(&mut self, ctx: &egui::Context) {
        for s in self.list.iter_mut() {
            if let Some(rx) = &s.rx {
                if let Ok(r) = rx.try_recv() {
                    match r {
                        Ok((ci, size)) => {
                            s.tex = Some(ctx.load_texture(format!("slide-{}", s.id), ci, crate::services::tex_options()));
                            s.size = size;
                        }
                        Err(e) => s.error = Some(e),
                    }
                    s.rx = None;
                }
            }
        }
    }
}

/// Draws every slide window, the slides bar and the collage window.
pub fn show(app: &mut App, ctx: &egui::Context) {
    app.slides.poll(ctx);
    app.slides.list.retain(|s| s.open);
    if app.slides.list.is_empty() {
        app.slides.collage_open = false;
        return;
    }
    let area = ctx.content_rect();
    let mut open_in_viewer: Option<PathBuf> = None;
    for (i, s) in app.slides.list.iter_mut().enumerate() {
        let mut open = s.open;
        let start = pos2(area.min.x + 90.0 + (i % 8) as f32 * 36.0, area.min.y + 90.0 + (i % 8) as f32 * 36.0);
        let aspect = if s.size[0] > 0 { s.size[1] as f32 / s.size[0] as f32 } else { 0.75 };
        // Show the window only once the picture is ready, so it starts with the
        // picture's own proportions.
        if s.tex.is_none() && s.error.is_none() {
            continue;
        }
        if let (Some(cell), None) = (s.cell, s.view_size) {
            // Fit the picture into its cell, keeping its proportions.
            let inner = cell.shrink(6.0);
            let k = (inner.width() / 1.0).min(inner.height() / aspect);
            let size = vec2(k, k * aspect);
            s.view_size = Some(size);
            s.pos = Some(inner.center() - size / 2.0);
            s.cell = None;
        }
        let pos = *s.pos.get_or_insert(start);
        let size = *s.view_size.get_or_insert_with(|| {
            let w = 420.0f32;
            let h = w * aspect;
            let max_h = area.height() * 0.75;
            if h > max_h { vec2(max_h / aspect, max_h) } else { vec2(w, h) }
        });
        let mut new_rect: Option<Rect> = None;
        // Frameless (0 px border, no title bar): the picture fills the window.
        // Moving and resizing follow only the user's input; resizing from any
        // edge or corner always keeps the photo's proportions.
        egui::Area::new(Id::unique(("slide-window", s.id)))
            .order(Order::Middle)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                let r = Rect::from_min_size(pos, size);
                let resp = ui.allocate_rect(r, egui::Sense::click_and_drag());
                if ui.input(|i| i.pointer.any_pressed()) && ui.rect_contains_pointer(r.expand(6.0)) {
                    ui.ctx().move_to_top(ui.layer_id());
                }
                ui.painter().rect_filled(r, CornerRadius::ZERO, Color32::BLACK);
                if resp.dragged() {
                    new_rect = Some(r.translate(resp.drag_delta()));
                }
                // Resize grips on the four edges and corners.
                let g = 7.0;
                let grips: [(i8, i8); 8] = [(-1, -1), (1, -1), (1, 1), (-1, 1), (0, -1), (1, 0), (0, 1), (-1, 0)];
                for (k, (dx, dy)) in grips.iter().enumerate() {
                    let (dx, dy) = (*dx, *dy);
                    let x = match dx {
                        -1 => r.min.x - g..=r.min.x + g,
                        1 => r.max.x - g..=r.max.x + g,
                        _ => r.min.x + g..=r.max.x - g,
                    };
                    let y = match dy {
                        -1 => r.min.y - g..=r.min.y + g,
                        1 => r.max.y - g..=r.max.y + g,
                        _ => r.min.y + g..=r.max.y - g,
                    };
                    let gr = Rect::from_x_y_ranges(x, y);
                    let gresp = ui.interact(gr, ui.scope_id().with(("slide-grip", s.id, k)), egui::Sense::drag());
                    if gresp.hovered() || gresp.dragged() {
                        ui.ctx().set_cursor_icon(match (dx, dy) {
                            (-1, -1) | (1, 1) => egui::CursorIcon::ResizeNwSe,
                            (1, -1) | (-1, 1) => egui::CursorIcon::ResizeNeSw,
                            (0, _) => egui::CursorIcon::ResizeVertical,
                            _ => egui::CursorIcon::ResizeHorizontal,
                        });
                    }
                    if gresp.dragged() {
                        if let Some(p) = ui.ctx().pointer_interact_pos() {
                            new_rect = Some(resize_keep_aspect(r, dx, dy, p, aspect, area));
                        }
                    }
                }
                match (&s.tex, &s.error) {
                    (Some(t), _) => {
                        let sz = t.size_vec2();
                        let k = (r.width() / sz.x).min(r.height() / sz.y);
                        let ir = Rect::from_center_size(r.center(), sz * k);
                        ui.painter().image(t.id(), ir, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                        s.screen_rect = Some(ir);
                    }
                    (None, Some(e)) => {
                        ui.painter().text(r.center(), Align2::CENTER_CENTER, e, egui::FontId::proportional(12.0), Color32::from_rgb(235, 110, 100));
                    }
                    _ => {}
                }
                // Controls appear only while the pointer is over the slide.
                if ui.rect_contains_pointer(r) {
                    let bar = Rect::from_min_size(r.min, vec2(r.width(), 26.0f32.min(r.height())));
                    ui.painter().rect_filled(bar, CornerRadius::ZERO, Color32::from_black_alpha(150));
                    ui.painter().text(
                        bar.left_center() + vec2(8.0, 0.0),
                        Align2::LEFT_CENTER,
                        format!("{}{}", s.name, if s.in_collage { "  ·  collage ✓" } else { "" }),
                        egui::FontId::proportional(12.0),
                        Color32::WHITE,
                    );
                    let x = Rect::from_center_size(bar.right_center() - vec2(14.0, 0.0), vec2(22.0, 22.0));
                    if ui.put(x, egui::Button::new(egui::RichText::new("✕").color(Color32::WHITE)).frame(false)).on_hover_text(tr("Close")).clicked() {
                        open = false;
                    }
                }
                if resp.double_clicked() {
                    open_in_viewer = Some(s.path.clone());
                }
                let size_text = if s.size[0] > 0 { format!("{} × {}", s.size[0], s.size[1]) } else { String::new() };
                resp.on_hover_text(format!("{}  {}\nDrag to move · drag the edges to resize · right-click for options", s.name, size_text))
                    .context_menu(|ui| {
                        ui.checkbox(&mut s.in_collage, tr("In collage"));
                        if ui.button(tr("Open in viewer")).clicked() {
                            open_in_viewer = Some(s.path.clone());
                            ui.close();
                        }
                        if ui.button(tr("Close")).clicked() {
                            open = false;
                            ui.close();
                        }
                    });
            });
        if let Some(nr) = new_rect {
            s.pos = Some(nr.min);
            s.view_size = Some(nr.size());
        }
        s.open = open;
    }
    if let Some(p) = open_in_viewer {
        app.pending_open = Some(p);
    }

    // Slides bar (bottom-left).
    let dark = app.dark();
    let n = app.slides.list.len();
    let sel = app.slides.list.iter().filter(|s| s.in_collage).count();
    egui::Area::new(Id::unique("slides-bar"))
        .order(Order::Middle)
        .fixed_pos(pos2(area.min.x + 12.0, area.max.y - 12.0))
        .pivot(Align2::LEFT_BOTTOM)
        .show(ctx, |ui| {
            crate::chrome::chrome_frame(dark).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("{n} slide(s)")).strong());
                    if ui.add_enabled(sel > 0, egui::Button::new(format!("Collage… ({sel})"))).clicked() {
                        app.slides.collage_open = true;
                    }
                    if ui.button(tr("Add pictures…")).clicked() {
                        pick_slides(app);
                    }
                    if ui.button(tr("Close all")).clicked() {
                        app.slides.list.clear();
                    }
                });
            });
        });

    if app.slides.collage_open {
        collage_window(app, ctx);
    }
}

fn collage_window(app: &mut App, ctx: &egui::Context) {
    let mut open = app.slides.collage_open;
    let mut create = false;
    let main = main_on_screen(app);
    let main_tiles: Vec<(Rect, egui::TextureId)> = app.tex.as_ref().map(|t| t.tiles.iter().map(|(r, h)| (*r, h.id())).collect()).unwrap_or_default();
    let main_name = app.doc.as_ref().map(|d| d.title()).unwrap_or_default();
    let ask = app.s.collage.ask;
    let collage_folder = app.s.collage_folder();
    let mut open_settings = false;
    egui::Window::new(tr("Collage")).order(egui::Order::Foreground)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .default_pos(crate::chrome::dialog_area(ctx).center())
        .pivot(Align2::CENTER_CENTER)
        .constrain_to(crate::chrome::dialog_area(ctx))
        .show(ctx, |ui| {
            let sl = &mut app.slides;
            let arranged = sl.collage.layout == Layout::Arranged;
            ui.label(egui::RichText::new("Pictures").strong());
            if arranged && main.is_some() {
                let mut inc = !sl.exclude_main;
                ui.checkbox(&mut inc, format!("{main_name}  (picture in the centre)"))
                    .on_hover_text("The picture shown in the viewer, behind the slide windows, as it appears on screen");
                sl.exclude_main = !inc;
            }
            let mut swap: Option<(usize, usize)> = None;
            let n_list = sl.list.len();
            for (i, s) in sl.list.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    if !arranged {
                        if ui.add_enabled(i > 0, egui::Button::new("▲").small()).on_hover_text("Earlier in the collage").clicked() {
                            swap = Some((i, i - 1));
                        }
                        if ui.add_enabled(i + 1 < n_list, egui::Button::new("▼").small()).on_hover_text("Later in the collage").clicked() {
                            swap = Some((i, i + 1));
                        }
                    }
                    ui.checkbox(&mut s.in_collage, &s.name);
                });
            }
            if let Some((a, b)) = swap {
                sl.list.swap(a, b);
            }
            ui.separator();
            let o = &mut sl.collage;
            egui::Grid::new("collage-grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                ui.label("Layout");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut o.layout, Layout::Grid, "Grid");
                    ui.selectable_value(&mut o.layout, Layout::Row, "Row");
                    ui.selectable_value(&mut o.layout, Layout::Column, "Column");
                    ui.selectable_value(&mut o.layout, Layout::Arranged, "As arranged on screen")
                        .on_hover_text("Uses the position and size of the slide windows");
                });
                ui.end_row();
                if o.layout == Layout::Grid {
                    ui.label("Columns");
                    ui.add(egui::DragValue::new(&mut o.columns).range(0..=20).custom_formatter(|v, _| if v == 0.0 { "auto".into() } else { format!("{v}") }));
                    ui.end_row();
                    ui.label("Cells");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut o.fill_cells, true, "Fill (crop)");
                        ui.radio_value(&mut o.fill_cells, false, "Fit (whole picture)");
                    });
                    ui.end_row();
                }
                ui.label("Width");
                ui.add(egui::DragValue::new(&mut o.width).range(200..=20000).suffix(" px"));
                ui.end_row();
                ui.label("Spacing");
                ui.add(egui::DragValue::new(&mut o.gap).range(0..=400).suffix(" px"));
                ui.end_row();
                ui.label("Background");
                ui.color_edit_button_srgb(&mut o.background);
                ui.end_row();
                ui.label("Format");
                ui.horizontal(|ui| {
                    ui.radio_value(&mut o.png, false, "JPEG");
                    ui.radio_value(&mut o.png, true, "PNG");
                    if !o.png {
                        ui.add(egui::Slider::new(&mut o.quality, 1..=100));
                    }
                });
                ui.end_row();
            });
            // Live preview of the collage with the pictures themselves. Except for
            // "As arranged on screen", drag a picture onto another to swap them.
            let o = *o;
            let idxs: Vec<usize> = sl.list.iter().enumerate().filter(|(_, s)| s.in_collage && s.size[0] > 0).map(|(i, _)| i).collect();
            let mut items: Vec<(f32, Option<Rect>)> = idxs.iter().map(|&i| (sl.list[i].size[1] as f32 / sl.list[i].size[0] as f32, sl.list[i].screen_rect)).collect();
            let with_main = arranged && !sl.exclude_main && main.is_some();
            if let (true, Some(m)) = (with_main, main) {
                // Behind every slide window, so first in the collage.
                items.insert(0, (m.screen.height() / m.screen.width().max(1.0), Some(m.screen)));
            }
            let base_w = 360.0f32;
            let all_boxes = layout_boxes(&items, &o, base_w);
            let boxes: Vec<Rect> = all_boxes.iter().skip(with_main as usize).copied().collect();
            if let Some(total) = all_boxes.iter().map(|b| b.max.y).reduce(f32::max) {
                let full_h = total + o.gap as f32 * base_w / o.width.max(1) as f32;
                let k = (380.0 / full_h).min(1.0);
                let (r, _) = ui.allocate_exact_size(vec2(base_w * k, full_h * k), egui::Sense::hover());
                let bg = o.background;
                ui.painter().rect_filled(r, CornerRadius::same(2), Color32::from_rgb(bg[0], bg[1], bg[2]));
                if let (true, Some(m), Some(b)) = (with_main, main, all_boxes.first()) {
                    // The centre picture: its visible part, tile by tile.
                    let br = Rect::from_min_size(r.min + b.min.to_vec2() * k, b.size() * k);
                    let p = ui.painter_at(br);
                    let (iw, ih) = (m.size[0] as f32, m.size[1] as f32);
                    let full = Rect::from_min_size(
                        pos2(br.min.x - m.uv.min.x / m.uv.width() * br.width(), br.min.y - m.uv.min.y / m.uv.height() * br.height()),
                        vec2(br.width() / m.uv.width(), br.height() / m.uv.height()),
                    );
                    for (tr_px, id) in &main_tiles {
                        let tr = Rect::from_min_max(
                            pos2(full.min.x + tr_px.min.x / iw * full.width(), full.min.y + tr_px.min.y / ih * full.height()),
                            pos2(full.min.x + tr_px.max.x / iw * full.width(), full.min.y + tr_px.max.y / ih * full.height()),
                        );
                        if tr.intersects(br) {
                            p.image(*id, tr, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                        }
                    }
                    if main_tiles.is_empty() {
                        p.rect_filled(br, CornerRadius::same(1), icons::ACCENT.gamma_multiply(0.4));
                    }
                }
                let pointer = ui.ctx().pointer_interact_pos();
                let mut hover_target: Option<usize> = None;
                let mut drop: Option<(usize, usize)> = None;
                let fill = zoomable_cells(&o);
                for (n, (b, &li)) in boxes.iter().zip(idxs.iter()).enumerate() {
                    let br = Rect::from_min_size(r.min + b.min.to_vec2() * k, b.size() * k);
                    let s = &sl.list[li];
                    let p = ui.painter_at(r);
                    if let Some(t) = &s.tex {
                        let a_img = s.size[0] as f32 / s.size[1].max(1) as f32;
                        let a_box = br.width() / br.height().max(1.0);
                        if fill {
                            let uv = fill_crop_uv(a_img, a_box, s.crop_zoom, s.crop_center);
                            p.image(t.id(), br, uv, Color32::WHITE);
                        } else {
                            let fit = if a_img > a_box { vec2(br.width(), br.width() / a_img) } else { vec2(br.height() * a_img, br.height()) };
                            p.image(t.id(), Rect::from_center_size(br.center(), fit), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                        }
                    } else {
                        p.rect_filled(br, CornerRadius::same(1), icons::ACCENT.gamma_multiply(0.4));
                    }
                    // Order number.
                    let badge = Rect::from_min_size(br.min + vec2(3.0, 3.0), vec2(18.0, 16.0));
                    p.rect_filled(badge, CornerRadius::same(4), Color32::from_black_alpha(170));
                    p.text(badge.center(), Align2::CENTER_CENTER, format!("{}", n + 1 + with_main as usize), egui::FontId::proportional(11.0), Color32::WHITE);
                    if !arranged {
                        let cell_id = s.id;
                        let resp = ui.interact(br, ui.scope_id().with(("collage-cell", cell_id)), if fill { egui::Sense::click_and_drag() } else { egui::Sense::drag() });
                        let ctrl = ui.input(|i| i.modifiers.ctrl);
                        if fill {
                            if resp.hovered() {
                                let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                                if scroll != 0.0 {
                                    ui.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
                                    let q = ui.ctx().pointer_hover_pos().unwrap_or(br.center());
                                    let s = &mut sl.list[li];
                                    let a_img = s.size[0] as f32 / s.size[1].max(1) as f32;
                                    let a_box = br.width() / br.height().max(1.0);
                                    let old_uv = fill_crop_uv(a_img, a_box, s.crop_zoom, s.crop_center);
                                    let tx = ((q.x - br.min.x) / br.width().max(1.0)).clamp(0.0, 1.0);
                                    let ty = ((q.y - br.min.y) / br.height().max(1.0)).clamp(0.0, 1.0);
                                    let anchor = pos2(old_uv.min.x + tx * old_uv.width(), old_uv.min.y + ty * old_uv.height());
                                    let new_zoom = (s.crop_zoom * 1.1f32.powf(scroll / 40.0)).clamp(1.0, 8.0);
                                    let new_size = old_uv.size() * (s.crop_zoom / new_zoom);
                                    let center = pos2(anchor.x - tx * new_size.x + new_size.x / 2.0, anchor.y - ty * new_size.y + new_size.y / 2.0);
                                    s.crop_zoom = new_zoom;
                                    s.crop_center = fill_crop_uv(a_img, a_box, new_zoom, center).center();
                                }
                            }
                            if resp.double_clicked() {
                                let s = &mut sl.list[li];
                                s.crop_center = pos2(0.5, 0.5);
                                s.crop_zoom = 1.0;
                            }
                            if resp.drag_started() && ctrl {
                                sl.drag_from = Some(li);
                            }
                            if resp.dragged_by(egui::PointerButton::Primary) && !ctrl && sl.drag_from.is_none() {
                                let d = resp.drag_delta();
                                if d != egui::Vec2::ZERO {
                                    let s = &mut sl.list[li];
                                    let a_img = s.size[0] as f32 / s.size[1].max(1) as f32;
                                    let a_box = br.width() / br.height().max(1.0);
                                    let old_uv = fill_crop_uv(a_img, a_box, s.crop_zoom, s.crop_center);
                                    let delta = vec2(-d.x / br.width().max(1.0) * old_uv.width(), -d.y / br.height().max(1.0) * old_uv.height());
                                    let center = pos2(s.crop_center.x + delta.x, s.crop_center.y + delta.y);
                                    s.crop_center = fill_crop_uv(a_img, a_box, s.crop_zoom, center).center();
                                }
                                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                            }
                        } else if resp.drag_started() {
                            sl.drag_from = Some(li);
                        }
                        if resp.hovered() && sl.drag_from.is_none() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                        }
                        if sl.drag_from.is_some() && pointer.map(|q| br.contains(q)).unwrap_or(false) {
                            hover_target = Some(li);
                            if sl.drag_from != Some(li) {
                                p.rect_stroke(br, CornerRadius::same(2), Stroke::new(2.5, icons::ACCENT), StrokeKind::Inside);
                            }
                        }
                        if resp.drag_stopped() {
                            if let (Some(from), Some(to)) = (sl.drag_from, hover_target.or_else(|| {
                                pointer.and_then(|q| boxes.iter().zip(idxs.iter()).find(|(b2, _)| Rect::from_min_size(r.min + b2.min.to_vec2() * k, b2.size() * k).contains(q)).map(|(_, &l)| l))
                            })) {
                                if from != to {
                                    drop = Some((from, to));
                                }
                            }
                            sl.drag_from = None;
                        }
                    }
                }
                if let Some(from) = sl.drag_from {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    if let (Some(q), Some(t)) = (pointer, sl.list.get(from).and_then(|s| s.tex.as_ref())) {
                        let ghost = Rect::from_center_size(q, vec2(54.0, 54.0 * sl.list[from].size[1] as f32 / sl.list[from].size[0].max(1) as f32));
                        ui.ctx().layer_painter(egui::LayerId::new(Order::Tooltip, Id::unique("collage-ghost"))).image(t.id(), ghost, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::from_white_alpha(200));
                    }
                    if !ui.input(|i| i.pointer.any_down()) {
                        sl.drag_from = None;
                    }
                }
                if let Some((a, b)) = drop {
                    sl.list.swap(a, b);
                }
                if fill {
                    ui.label(egui::RichText::new("Drag to recenter · Wheel to zoom · Double-click to reset · Ctrl+drag to swap").size(11.5).weak());
                } else if !arranged {
                    ui.label(egui::RichText::new("Drag a picture onto another to swap them, or use ▲ ▼").size(11.5).weak());
                } else {
                    ui.label(egui::RichText::new("Order and position follow the slide windows on screen").size(11.5).weak());
                }
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let label = if ask { "Create collage…" } else { "Create collage" };
                if ui.add_enabled(!items.is_empty(), egui::Button::new(egui::RichText::new(label).strong()).fill(icons::ACCENT)).clicked() {
                    create = true;
                }
                let where_ = if ask { "Asks where to save it".to_string() } else { format!("Saved in {}", collage_folder.display()) };
                if ui.link(egui::RichText::new(where_).size(11.5)).on_hover_text("Folder and file name: Settings › Collage").clicked() {
                    open_settings = true;
                }
            });
        });
    app.slides.collage_open = open;
    if open_settings {
        app.show_settings = true;
        app.settings_tab = crate::settings_ui::TAB_COLLAGE;
    }
    if create {
        let o = app.slides.collage;
        let ext = if o.png { "png" } else { "jpg" };
        let layout = match o.layout {
            Layout::Grid => "grid",
            Layout::Row => "row",
            Layout::Column => "column",
            Layout::Arranged => "arranged",
        };
        let with_main = o.layout == Layout::Arranged && !app.slides.exclude_main && main.is_some();
        let count = app.slides.list.iter().filter(|s| s.in_collage && s.size[0] > 0).count() + with_main as usize;
        app.slides.collage_counter += 1;
        let name = app.s.collage.file_name(app.slides.collage_counter, count, layout, ext);
        let folder = app.s.collage_folder();
        if app.s.collage.ask {
            app.pick_save("Save collage", folder.join(name), &[ext], |a, c, out| make_collage(a, c, out));
        } else {
            if let Err(e) = std::fs::create_dir_all(&folder) {
                app.error(format!("The collage folder {} cannot be created.\n\n{e}", folder.display()));
                return;
            }
            let out = imaging::unique_path(&folder.join(name));
            make_collage(app, ctx, out);
        }
    }
}

/// Builds the collage of the chosen slides (and, "as arranged on screen", the
/// picture in the centre) and saves it to `out`.
fn make_collage(app: &mut App, ctx: &egui::Context, out: PathBuf) {
    let o = &app.slides.collage;
    let mut picked: Vec<(PathBuf, f32, Option<Rect>, Pos2, f32)> = app
        .slides
        .list
        .iter()
        .filter(|s| s.in_collage && s.size[0] > 0)
        .map(|s| (s.path.clone(), s.size[1] as f32 / s.size[0] as f32, s.screen_rect, s.crop_center, s.crop_zoom))
        .collect();
    // The centre picture (with its annotations), behind every slide window.
    let main = if o.layout == Layout::Arranged && !app.slides.exclude_main { main_on_screen(app) } else { None };
    let main_data = main.and_then(|m| app.doc.as_ref().map(|d| (d.display.clone(), d.annotations.clone(), m)));
    if let Some((_, _, m)) = &main_data {
        picked.insert(0, (PathBuf::new(), m.screen.height() / m.screen.width().max(1.0), Some(m.screen), pos2(0.5, 0.5), 1.0));
    }
    let opts = *o;
    let open_after = app.s.collage.open_after;
    app.slides.collage_open = false;
    {
        app.spawn_task(ctx, "Creating collage…", move || {
            let mut imgs = Vec::new();
            for (i, (p, _, _, _, _)) in picked.iter().enumerate() {
                if i == 0 {
                    if let Some((display, anns, m)) = &main_data {
                        let full = if anns.iter().any(|a| a.visible) {
                            crate::render::flatten(display, anns, display.width(), display.height(), Filter::Lanczos, true)
                        } else {
                            (**display).clone()
                        };
                        imgs.push(crop_uv(&full, m.uv));
                        continue;
                    }
                }
                match load_full(p) {
                    Ok(i) => imgs.push(i),
                    Err(e) => return TaskResult::Failed(format!("{}: {e}", p.display())),
                }
            }
            let items: Vec<(f32, Option<Rect>)> = picked.iter().map(|(_, a, r, _, _)| (*a, *r)).collect();
            let crops: Vec<(Pos2, f32)> = picked.iter().map(|(_, _, _, c, z)| (*c, *z)).collect();
            let img = compose(&imgs, &items, &crops, &opts);
            let enc = EncodeSettings {
                format: if opts.png { OutFormat::Png } else { OutFormat::Jpeg },
                jpeg_quality: opts.quality,
                keep_exif: false,
                keep_icc: false,
                background: opts.background,
                ..Default::default()
            };
            let msg = format!("Collage saved: {} ({} × {})", out.file_name().unwrap_or_default().to_string_lossy(), img.width(), img.height());
            match imaging::encode(&img, &enc, &Default::default()).and_then(|b| imaging::write_atomic(&out, &b)) {
                Ok(()) if open_after => TaskResult::DoneOpen { msg, path: out },
                Ok(()) => TaskResult::Done { msg, reveal: Some(out) },
                Err(e) => TaskResult::Failed(format!("The collage could not be saved.\n\n{e}")),
            }
        });
    }
}


/// New slide rectangle when dragging the grip (dx, dy) to `p`: the opposite
/// side stays put and width/height always keep `aspect` (height / width).
fn resize_keep_aspect(r: Rect, dx: i8, dy: i8, p: Pos2, aspect: f32, area: Rect) -> Rect {
    let w_raw = match dx {
        1 => p.x - r.min.x,
        -1 => r.max.x - p.x,
        _ => r.width(),
    };
    let h_raw = match dy {
        1 => p.y - r.min.y,
        -1 => r.max.y - p.y,
        _ => r.height(),
    };
    let mut w = if dx != 0 && dy != 0 {
        w_raw.max(h_raw / aspect)
    } else if dx != 0 {
        w_raw
    } else {
        h_raw / aspect
    };
    let max_w = (area.width() * 0.98).min(area.height() * 0.98 / aspect);
    w = w.clamp(60.0f32.min(max_w), max_w);
    let h = w * aspect;
    let x = match dx {
        1 => r.min.x,
        -1 => r.max.x - w,
        _ => r.center().x - w / 2.0,
    };
    let y = match dy {
        1 => r.min.y,
        -1 => r.max.y - h,
        _ => r.center().y - h / 2.0,
    };
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

/// Computes the box of every picture for an output `width`.
fn layout_boxes(items: &[(f32, Option<Rect>)], o: &CollageOpts, width: f32) -> Vec<Rect> {
    let n = items.len();
    if n == 0 {
        return vec![];
    }
    let g = o.gap as f32 * width / o.width.max(1) as f32;
    match o.layout {
        Layout::Grid => {
            let cols = if o.columns > 0 { o.columns as usize } else { (n as f32).sqrt().ceil() as usize }.clamp(1, n);
            let cw = (width - g * (cols as f32 + 1.0)) / cols as f32;
            let avg = items.iter().map(|i| i.0).sum::<f32>() / n as f32;
            let ch = cw * avg;
            (0..n)
                .map(|i| {
                    let (c, r) = (i % cols, i / cols);
                    Rect::from_min_size(pos2(g + c as f32 * (cw + g), g + r as f32 * (ch + g)), vec2(cw, ch))
                })
                .collect()
        }
        Layout::Row => {
            let sum: f32 = items.iter().map(|i| 1.0 / i.0.max(0.01)).sum();
            let h = (width - g * (n as f32 + 1.0)) / sum;
            let mut x = g;
            items
                .iter()
                .map(|i| {
                    let w = h / i.0.max(0.01);
                    let r = Rect::from_min_size(pos2(x, g), vec2(w, h));
                    x += w + g;
                    r
                })
                .collect()
        }
        Layout::Column => {
            let w = width - 2.0 * g;
            let mut y = g;
            items
                .iter()
                .map(|i| {
                    let h = w * i.0;
                    let r = Rect::from_min_size(pos2(g, y), vec2(w, h));
                    y += h + g;
                    r
                })
                .collect()
        }
        Layout::Arranged => {
            let rects: Vec<Rect> = items.iter().map(|i| i.1.unwrap_or(Rect::from_min_size(Pos2::ZERO, vec2(100.0, 100.0 * i.0)))).collect();
            let bb = rects.iter().copied().reduce(|a, b| a.union(b)).unwrap();
            let k = (width - 2.0 * g) / bb.width().max(1.0);
            rects.iter().map(|r| Rect::from_min_size(pos2(g + (r.min.x - bb.min.x) * k, g + (r.min.y - bb.min.y) * k), r.size() * k)).collect()
        }
    }
}

/// Builds the collage picture. `crops` holds each picture's (centre, zoom) for Fill mode.
pub fn compose(imgs: &[RgbaImage], items: &[(f32, Option<Rect>)], crops: &[(Pos2, f32)], o: &CollageOpts) -> RgbaImage {
    let w = o.width.max(16) as f32;
    let boxes = layout_boxes(items, o, w);
    let g = o.gap as f32;
    let h = boxes.iter().map(|b| b.max.y).fold(0.0f32, f32::max) + g;
    let (cw, ch) = (w.round() as u32, (h.round() as u32).clamp(16, 40000));
    let bg = o.background;
    let mut canvas = RgbaImage::from_pixel(cw, ch, image::Rgba([bg[0], bg[1], bg[2], 255]));
    for (i, (img, b)) in imgs.iter().zip(boxes.iter()).enumerate() {
        let (bw, bh) = ((b.width().round() as u32).max(1), (b.height().round() as u32).max(1));
        let (center, zoom) = crops.get(i).copied().unwrap_or((pos2(0.5, 0.5), 1.0));
        // Row/Column cells already have the picture's aspect: at zoom 1 keep the plain fit (same pixels as before).
        let crop_cell = if matches!(o.layout, Layout::Row | Layout::Column) { zoom > 1.0 } else { zoomable_cells(o) };
        let (tile, x, y) = if crop_cell {
            let (sw, sh) = (img.width() as f32, img.height() as f32);
            let uv = fill_crop_uv(sw / sh.max(1.0), bw as f32 / bh as f32, zoom, center);
            let x0 = (uv.min.x * sw).round().clamp(0.0, sw - 1.0);
            let y0 = (uv.min.y * sh).round().clamp(0.0, sh - 1.0);
            let x1 = (uv.max.x * sw).round().clamp(x0 + 1.0, sw);
            let y1 = (uv.max.y * sh).round().clamp(y0 + 1.0, sh);
            let crop = Some(((x0) as f64, (y0) as f64, (x1 - x0) as f64, (y1 - y0) as f64));
            (imaging::resize_rgba(img, bw, bh, crop, Filter::Lanczos), b.min.x, b.min.y)
        } else {
            let k = (bw as f32 / img.width() as f32).min(bh as f32 / img.height() as f32);
            let (tw, th) = (((img.width() as f32 * k).round() as u32).max(1), ((img.height() as f32 * k).round() as u32).max(1));
            let t = imaging::resize_rgba(img, tw, th, None, Filter::Lanczos);
            (t, b.min.x + (bw - tw.min(bw)) as f32 / 2.0, b.min.y + (bh - th.min(bh)) as f32 / 2.0)
        };
        image::imageops::overlay(&mut canvas, &tile, x.round() as i64, y.round() as i64);
    }
    canvas
}

/// Chooses pictures in the image browser and opens them as slide windows.
pub fn pick_slides(app: &mut App) {
    app.pick("Open pictures as slides", crate::browser::PickKind::Open { multi: true, exts: vec![] }, None, |a, ctx, v| {
        for p in v.into_iter().take(crate::browser::MAX_SLIDES) {
            a.slides.add(&p, ctx);
        }
    });
}

/// Opens several pictures as slide windows spread evenly over the left and
/// right halves of the window (at most `browser::MAX_SLIDES`).
pub fn open_many(app: &mut App, ctx: &egui::Context, paths: Vec<PathBuf>) {
    let paths: Vec<PathBuf> = paths.into_iter().take(crate::browser::MAX_SLIDES).collect();
    let n = paths.len();
    if n == 0 {
        return;
    }
    let area = ctx.content_rect().shrink2(vec2(16.0, 70.0));
    let left_n = n.div_ceil(2);
    let right_n = n - left_n;
    let half_w = area.width() / 2.0;
    let cells_for = |count: usize, x0: f32| -> Vec<Rect> {
        if count == 0 {
            return vec![];
        }
        let cols = (count as f32).sqrt().ceil() as usize;
        let rows = count.div_ceil(cols);
        let cw = half_w / cols as f32;
        let ch = area.height() / rows as f32;
        (0..count).map(|i| Rect::from_min_size(pos2(x0 + (i % cols) as f32 * cw, area.min.y + (i / cols) as f32 * ch), vec2(cw, ch))).collect()
    };
    let mut cells = cells_for(left_n, area.min.x);
    cells.extend(cells_for(right_n, area.min.x + half_w));
    for (p, cell) in paths.iter().zip(cells) {
        app.slides.add(p, ctx);
        if let Some(s) = app.slides.list.last_mut() {
            s.cell = Some(cell);
        }
    }
}