//! Watermarks for resized / batch-processed pictures: a text or a picture,
//! placed once (nine anchors), tiled, or repeated diagonally.

use crate::annot::{Annotation, R, Shape, Style, TextAlign};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tiny_skia::{Pixmap, PixmapPaint, Transform};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum WmKind {
    #[default]
    Text,
    Image,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum WmPattern {
    /// One watermark at the chosen corner / edge / centre.
    #[default]
    Single,
    /// Repeated in a grid over the whole picture.
    Tiled,
    /// Repeated along diagonal lines (rotated).
    Diagonal,
    /// Along the bottom edge, repeated horizontally.
    Strip,
}

impl WmPattern {
    pub const ALL: [WmPattern; 4] = [WmPattern::Single, WmPattern::Tiled, WmPattern::Diagonal, WmPattern::Strip];
    pub fn label(self) -> &'static str {
        match self {
            WmPattern::Single => "Single",
            WmPattern::Tiled => "Tiled grid",
            WmPattern::Diagonal => "Diagonal repeat",
            WmPattern::Strip => "Bottom strip",
        }
    }
}

pub const ANCHORS: [&str; 9] = ["Top left", "Top", "Top right", "Left", "Centre", "Right", "Bottom left", "Bottom", "Bottom right"];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Watermark {
    pub enabled: bool,
    pub kind: WmKind,
    pub text: String,
    pub font: String,
    pub bold: bool,
    /// Text height as a percentage of the picture's shorter side.
    pub size_pct: f32,
    pub color: [u8; 4],
    pub opacity: f32,
    pub shadow: bool,
    pub image: Option<PathBuf>,
    /// Picture watermark width as a percentage of the picture width.
    pub image_pct: f32,
    pub pattern: WmPattern,
    pub anchor: u8,
    pub margin_pct: f32,
    pub rotation: f32,
    /// Gap between repeats as a percentage of the watermark size.
    pub spacing_pct: f32,
}

impl Default for Watermark {
    fn default() -> Self {
        Self {
            enabled: false,
            kind: WmKind::Text,
            text: "© NinjaSight".into(),
            font: "Segoe UI".into(),
            bold: true,
            size_pct: 4.0,
            color: [255, 255, 255, 255],
            opacity: 0.55,
            shadow: true,
            image: None,
            image_pct: 18.0,
            pattern: WmPattern::Single,
            anchor: 8,
            margin_pct: 2.5,
            rotation: 0.0,
            spacing_pct: 120.0,
        }
    }
}

impl Watermark {
    /// Defaults of the second watermark: top left, so it does not sit on the first one.
    pub fn second() -> Self {
        Self { anchor: 0, ..Self::default() }
    }
}

/// Renders the watermark element (text or picture) as a premultiplied pixmap.
fn element(wm: &Watermark, img_w: u32, img_h: u32) -> Option<Pixmap> {
    let short = img_w.min(img_h) as f32;
    match wm.kind {
        WmKind::Text => {
            let text = if wm.text.trim().is_empty() { "© NinjaSight" } else { wm.text.as_str() };
            let size = (short * wm.size_pct / 100.0).max(6.0);
            let mut st = Style { font: wm.font.clone(), bold: wm.bold, font_size: size, text_color: wm.color, text_bg: [0, 0, 0, 0], border: false, padding: size * 0.25, shadow: false, align: TextAlign::Center, opacity: 1.0, ..Style::default() };
            st.number = None;
            let font = crate::fonts::font(&wm.font, wm.bold, false)?;
            let lay = crate::fonts::layout(&font, size, text, f32::MAX / 4.0);
            let w = lay.max_width() + 2.0 * st.padding;
            let h = lay.height() + 2.0 * st.padding;
            let a = Annotation::new(0, Shape::Text { rect: R { x: 0.0, y: 0.0, w, h }, text: text.to_string() }, st);
            let pm = crate::render::render_textlike(&a, 1.0)?.pixmap;
            if wm.shadow { drop_shadow(pm, size) } else { Some(pm) }
        }
        WmKind::Image => {
            let p = wm.image.as_ref()?;
            let (d, _) = crate::imaging::load_path(p).ok()?;
            let tw = (img_w as f32 * wm.image_pct / 100.0).max(4.0) as u32;
            let th = ((tw as f32 * d.image.height() as f32 / d.image.width().max(1) as f32).round() as u32).max(1);
            let small = crate::imaging::resize_rgba(&d.image, tw, th, None, crate::imaging::Filter::Lanczos);
            crate::render::pixmap_from_rgba(&small)
        }
    }
}

/// Soft drop shadow shaped like the glyphs: the element's alpha, shifted down-right and
/// blurred (both scale with `size`), drawn in black under it.
/// shortcut: float mask of the whole element (up to ~8192 px wide), fine for text, tile it if pictures ever get a shadow.
fn drop_shadow(el: Pixmap, size: f32) -> Option<Pixmap> {
    let off = (size * 0.07).round().max(1.0) as usize;
    let r = (size * 0.05).round().max(1.0) as usize;
    let pad = off + 2 * r + 1;
    let (ew, eh) = (el.width() as usize, el.height() as usize);
    let (w, h) = (ew + 2 * pad, eh + 2 * pad);
    let mut a = vec![0.0f32; w * h];
    for y in 0..eh {
        for x in 0..ew {
            a[(y + pad + off) * w + x + pad + off] = el.data()[(y * ew + x) * 4 + 3] as f32 / 255.0;
        }
    }
    let mut tmp = vec![0.0f32; w * h];
    for _ in 0..2 {
        box_blur(&a, &mut tmp, h, w, w, 1, r);
        box_blur(&tmp, &mut a, w, h, 1, w, r);
    }
    let mut out = Pixmap::new(w as u32, h as u32)?;
    let d = out.data_mut();
    for (i, v) in a.iter().enumerate() {
        d[i * 4 + 3] = (v.clamp(0.0, 1.0) * 0.65 * 255.0) as u8;
    }
    // Text over the shadow; the shadow is black, so only the alpha needs mixing (premultiplied).
    for y in 0..eh {
        for x in 0..ew {
            let s = &el.data()[(y * ew + x) * 4..][..4];
            let o = &mut d[((y + pad) * w + x + pad) * 4..][..4];
            o[..3].copy_from_slice(&s[..3]);
            o[3] = (s[3] as u32 + o[3] as u32 * (255 - s[3] as u32) / 255) as u8;
        }
    }
    Some(out)
}

/// One running-sum box blur pass over `lines` lines of `len` values (zeros outside).
fn box_blur(src: &[f32], dst: &mut [f32], lines: usize, len: usize, line_step: usize, step: usize, r: usize) {
    let n = (2 * r + 1) as f32;
    for l in 0..lines {
        let at = |i: usize| l * line_step + i * step;
        let mut sum: f32 = (0..=r.min(len - 1)).map(|i| src[at(i)]).sum();
        for x in 0..len {
            dst[at(x)] = sum / n;
            if x + r + 1 < len {
                sum += src[at(x + r + 1)];
            }
            if x >= r {
                sum -= src[at(x - r)];
            }
        }
    }
}

/// Stamps watermark 1, then watermark 2, onto `img` in place.
pub fn apply_both(img: &mut RgbaImage, first: &Watermark, second: &Watermark) {
    apply(img, first);
    apply(img, second);
}

/// Stamps the watermark onto `img` in place.
pub fn apply(img: &mut RgbaImage, wm: &Watermark) {
    if !wm.enabled {
        return;
    }
    let (w, h) = (img.width(), img.height());
    let Some(el) = element(wm, w, h) else { return };
    let Some(mut pm) = crate::render::pixmap_from_rgba(img) else { return };
    let (ew, eh) = (el.width() as f32, el.height() as f32);
    let paint = PixmapPaint { opacity: wm.opacity.clamp(0.0, 1.0), quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
    let margin = w.min(h) as f32 * wm.margin_pct / 100.0;
    let stamp = |pm: &mut Pixmap, cx: f32, cy: f32, rot: f32| {
        let t = Transform::from_rotate_at(rot, cx, cy).pre_translate(cx - ew / 2.0, cy - eh / 2.0);
        pm.draw_pixmap(0, 0, el.as_ref(), &paint, t, None);
    };
    match wm.pattern {
        WmPattern::Single => {
            let col = (wm.anchor % 3) as f32;
            let row = (wm.anchor / 3) as f32;
            let cx = match col as i32 {
                0 => margin + ew / 2.0,
                1 => w as f32 / 2.0,
                _ => w as f32 - margin - ew / 2.0,
            };
            let cy = match row as i32 {
                0 => margin + eh / 2.0,
                1 => h as f32 / 2.0,
                _ => h as f32 - margin - eh / 2.0,
            };
            stamp(&mut pm, cx, cy, wm.rotation);
        }
        WmPattern::Tiled | WmPattern::Diagonal => {
            let rot = if wm.pattern == WmPattern::Diagonal && wm.rotation == 0.0 { -30.0 } else { wm.rotation };
            let gap = ew.max(eh) * wm.spacing_pct / 100.0;
            let (sx, sy) = (ew + gap, eh + gap);
            let diag = ((w * w + h * h) as f32).sqrt();
            let nx = (diag / sx).ceil() as i32 + 2;
            let ny = (diag / sy).ceil() as i32 + 2;
            let (cx0, cy0) = (w as f32 / 2.0, h as f32 / 2.0);
            let (rs, rc) = rot.to_radians().sin_cos();
            for j in -ny..=ny {
                for i in -nx..=nx {
                    let ox = i as f32 * sx + if j % 2 == 0 { 0.0 } else { sx / 2.0 };
                    let oy = j as f32 * sy;
                    let x = cx0 + ox * rc - oy * rs;
                    let y = cy0 + ox * rs + oy * rc;
                    if x > -ew && x < w as f32 + ew && y > -eh && y < h as f32 + eh {
                        stamp(&mut pm, x, y, rot);
                    }
                }
            }
        }
        WmPattern::Strip => {
            let gap = ew * wm.spacing_pct / 100.0;
            let step = ew + gap;
            let cy = h as f32 - margin - eh / 2.0;
            let n = (w as f32 / step).ceil() as i32 + 1;
            for i in 0..n {
                stamp(&mut pm, margin + ew / 2.0 + i as f32 * step, cy, wm.rotation);
            }
        }
    }
    *img = crate::render::rgba_from_pixmap(pm);
}

const PICK_REQUEST: &str = "watermark-pick-request";

/// A watermark widget asked for a picture: choose it in the image browser and
/// give it to that widget's watermark (id "batch-wm-1" / "batch-wm-2" = batch, else Resize).
pub fn poll_pick_request(app: &mut crate::app::App, ctx: &eframe::egui::Context) {
    let key = eframe::egui::Id::unique(PICK_REQUEST);
    let Some(id) = ctx.data_mut(|d| d.remove_temp::<String>(key)) else { return };
    app.pick(
        "Watermark picture",
        crate::browser::PickKind::Open { multi: false, exts: crate::imaging::IMAGE_EXTS.iter().map(|e| e.to_string()).collect() },
        None,
        move |a, _, v| {
            if let Some(p) = v.into_iter().next() {
                let (first, second) = if id.starts_with("batch-wm") { (&mut a.batch.settings.watermark, &mut a.batch.settings.watermark2) } else { (&mut a.s.watermark, &mut a.s.watermark2) };
                (if id.ends_with("-2") { second } else { first }).image = Some(p);
            }
        },
    );
}

/// Settings of both watermarks (a "Watermark 1 / Watermark 2" switch, each with its own
/// "Enabled" box) and one preview showing both. The font picker counts usage (most used first).
/// Returns true when something changed.
pub fn ui_both(ui: &mut eframe::egui::Ui, id: &str, first: &mut Watermark, second: &mut Watermark, usage: &mut std::collections::BTreeMap<String, u32>) -> bool {
    use eframe::egui;
    let before = (first.clone(), second.clone());
    let tab_id = egui::Id::unique(("wm-tab", id));
    let mut tab: usize = ui.data(|d| d.get_temp(tab_id)).unwrap_or(0);
    ui.horizontal(|ui| {
        for (i, w) in [&*first, &*second].into_iter().enumerate() {
            ui.selectable_value(&mut tab, i, format!("Watermark {}{}", i + 1, if w.enabled { " (on)" } else { "" }));
        }
    });
    ui.data_mut(|d| d.insert_temp(tab_id, tab));
    settings_ui(ui, &format!("{id}-{}", tab + 1), if tab == 0 { &mut *first } else { &mut *second }, usage);
    if first.enabled || second.enabled {
        preview_ui(ui, id, first, second);
    }
    (first.clone(), second.clone()) != before
}

/// Settings of one watermark (no preview).
fn settings_ui(ui: &mut eframe::egui::Ui, id: &str, wm: &mut Watermark, usage: &mut std::collections::BTreeMap<String, u32>) {
    use eframe::egui;
    ui.checkbox(&mut wm.enabled, "Enabled");
    if wm.enabled {
        egui::Grid::new(id).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            ui.label("Type");
            ui.horizontal(|ui| {
                ui.radio_value(&mut wm.kind, WmKind::Text, "Text");
                ui.radio_value(&mut wm.kind, WmKind::Image, "Picture (PNG with transparency)");
            });
            ui.end_row();
            match wm.kind {
                WmKind::Text => {
                    ui.label("Text");
                    ui.add(egui::TextEdit::singleline(&mut wm.text).desired_width(200.0));
                    ui.end_row();
                    ui.label("Font");
                    ui.horizontal(|ui| {
                        crate::fonts::font_combo(ui, (id, "font"), &mut wm.font, usage, 150.0);
                        ui.checkbox(&mut wm.bold, "Bold");
                    });
                    ui.end_row();
                    ui.label("Size");
                    ui.add(egui::Slider::new(&mut wm.size_pct, 1.0..=25.0).suffix(" % of the short side"));
                    ui.end_row();
                    ui.label("Colour");
                    ui.horizontal(|ui| {
                        ui.color_edit_button_srgba_unmultiplied(&mut wm.color);
                        ui.checkbox(&mut wm.shadow, "Shadow");
                    });
                    ui.end_row();
                }
                WmKind::Image => {
                    ui.label("Picture");
                    ui.horizontal(|ui| {
                        let name = wm.image.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "(choose…)".into());
                        if ui.button(name).clicked() {
                            // Chosen in the image browser (see `poll_pick_request`).
                            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique(PICK_REQUEST), id.to_string()));
                        }
                        if wm.image.is_some() && ui.small_button("✕").clicked() {
                            wm.image = None;
                        }
                    });
                    ui.end_row();
                    ui.label("Width");
                    ui.add(egui::Slider::new(&mut wm.image_pct, 2.0..=100.0).suffix(" % of the picture"));
                    ui.end_row();
                }
            }
            ui.label("Opacity");
            ui.add(egui::Slider::new(&mut wm.opacity, 0.05..=1.0));
            ui.end_row();
            ui.label("Pattern");
            egui::ComboBox::from_id_salt((id, "pattern")).width(150.0).selected_text(wm.pattern.label()).show_ui(ui, |ui| {
                for p in WmPattern::ALL {
                    ui.selectable_value(&mut wm.pattern, p, p.label());
                }
            });
            ui.end_row();
            if wm.pattern == WmPattern::Single {
                ui.label("Position");
                egui::ComboBox::from_id_salt((id, "anchor")).width(150.0).selected_text(ANCHORS[wm.anchor.min(8) as usize]).show_ui(ui, |ui| {
                    for (i, a) in ANCHORS.iter().enumerate() {
                        ui.selectable_value(&mut wm.anchor, i as u8, *a);
                    }
                });
                ui.end_row();
            } else {
                ui.label("Spacing");
                ui.add(egui::Slider::new(&mut wm.spacing_pct, 0.0..=400.0).suffix(" %"));
                ui.end_row();
            }
            ui.label("Margin");
            ui.add(egui::Slider::new(&mut wm.margin_pct, 0.0..=20.0).suffix(" %"));
            ui.end_row();
            ui.label("Rotation");
            ui.add(egui::Slider::new(&mut wm.rotation, -90.0..=90.0).suffix("°"));
            ui.end_row();
        });
    }
}

/// A sample picture (sky, hills and ground) used to preview the watermark.
fn sample_picture(w: u32, h: u32) -> RgbaImage {
    let mut img = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 / w as f32;
            let fy = y as f32 / h as f32;
            let hill = 0.62 - 0.10 * (fx * 6.0).sin() * 0.6 - 0.05 * (fx * 13.0 + 1.0).sin();
            let c = if fy < hill {
                let t = fy / hill;
                [(70.0 + 120.0 * t) as u8, (130.0 + 90.0 * t) as u8, (210.0 + 30.0 * t) as u8, 255]
            } else {
                let t = (fy - hill) / (1.0 - hill);
                [(70.0 - 30.0 * t) as u8, (125.0 - 50.0 * t) as u8, (60.0 - 20.0 * t) as u8, 255]
            };
            img.put_pixel(x, y, image::Rgba(c));
        }
    }
    // Sun
    let (cx, cy, r) = (w as f32 * 0.78, h as f32 * 0.22, h as f32 * 0.09);
    for y in 0..h {
        for x in 0..w {
            let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
            if d < r {
                img.put_pixel(x, y, image::Rgba([255, 236, 160, 255]));
            }
        }
    }
    img
}

/// Example of the watermark on a sample picture, redrawn when a setting changes.
fn preview_ui(ui: &mut eframe::egui::Ui, id: &str, first: &Watermark, second: &Watermark) {
    use eframe::egui;
    let key = serde_json::to_string(&(first, second)).unwrap_or_default();
    let store = egui::Id::unique(("wm-preview", id));
    let cached: Option<(String, egui::TextureHandle)> = ui.data(|d| d.get_temp(store));
    let tex = match cached {
        Some((k, t)) if k == key => t,
        _ => {
            let mut img = sample_picture(480, 300);
            apply_both(&mut img, first, second);
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            let t = ui.ctx().load_texture(format!("wm-preview-{id}"), ci, egui::TextureOptions::LINEAR);
            ui.data_mut(|d| d.insert_temp(store, (key, t.clone())));
            t
        }
    };
    ui.add_space(4.0);
    ui.label(egui::RichText::new("Preview (example picture)").size(11.5).weak());
    let w = ui.available_width().min(320.0);
    ui.add(egui::Image::new(&tex).fit_to_exact_size(egui::vec2(w, w * 300.0 / 480.0)).corner_radius(6.0));
}
