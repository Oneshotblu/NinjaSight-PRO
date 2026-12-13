//! Annotation editor UI: tool palette, contextual property bar, in-place text
//! editor and the objects panel.

use crate::annot::*;
use crate::app::*;
use crate::canvas::to_screen;
use crate::chrome::chrome_frame;
use crate::i18n::tr;
use crate::icons::{self, Icon, icon_button};
use crate::shortcuts::Action;
use eframe::egui::{self, Align2, Id, Order, pos2, vec2};

const SIZE_FIELDS: usize = 5;

fn sizes(st: &Style) -> [f32; SIZE_FIELDS] {
    [st.width, st.font_size, st.padding, st.border_width, st.corner_radius]
}

fn set_sizes(st: &mut Style, v: [f32; SIZE_FIELDS]) {
    st.width = v[0];
    st.font_size = v[1];
    st.padding = v[2];
    st.border_width = v[3];
    st.corner_radius = v[4];
}

fn scaled(st: &Style, k: f32) -> Style {
    let mut s = st.clone();
    set_sizes(&mut s, sizes(st).map(|v| v * k));
    s
}

/// Copies every field that differs between `before` and `after` into `target`.
fn apply_diff(before: &Style, after: &Style, target: &mut Style, k: f32) {
    macro_rules! f {
        ($($n:ident),*) => { $( if before.$n != after.$n { target.$n = after.$n.clone(); } )* };
    }
    f!(stroke, fill, opacity, font, bold, italic, align, text_color, text_bg, border, border_color, number, number_style, shadow, dash, arrow_head, arrow_tail, head_size, taper, outline, shadow_dist, label_color, number_pos);
    let (b, a) = (sizes(before), sizes(after));
    let mut t = sizes(target);
    for i in 0..SIZE_FIELDS {
        if (b[i] - a[i]).abs() > 1e-6 {
            t[i] = a[i] * k;
        }
    }
    set_sizes(target, t);
}

pub fn toolbars(app: &mut App, ctx: &egui::Context) {
    let canvas = app.view.canvas;
    let dark = app.dark();
    // Tool palette (left).
    let palette = egui::Area::new(Id::unique("tools"))
        .order(Order::Middle)
        // Low enough to clear the property bar even when it wraps to two rows, so
        // the palette stays put while switching tools (only a third row pushes it).
        .fixed_pos(pos2(canvas.min.x + 12.0, (canvas.min.y + 176.0).max(app.props_bottom + 10.0)))
        .pivot(Align2::LEFT_TOP)
        .show(ctx, |ui| {
            chrome_frame(dark).show(ui, |ui| {
                // Columns exactly as wide as the 34 px buttons, so the background is
                // centred on the two rows of icons (the default minimum is wider).
                egui::Grid::new("tool-grid").spacing([2.0, 2.0]).min_col_width(34.0).max_col_width(34.0).show(ui, |ui| {
                    for (i, t) in Tool::ALL.iter().enumerate() {
                        let t = *t;
                        if icon_button(ui, t.icon(), t.label(), app.tool == t, true).clicked() {
                            app.commit_text_edit();
                            app.tool = t;
                            if t != Tool::Select && t != Tool::Eyedropper {
                                app.selection.clear();
                            }
                        }
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                    if Tool::ALL.len() % 2 == 1 {
                        ui.end_row();
                    }
                    if icon_button(ui, Icon::Layers, "Objects panel (O)", app.s.show_objects_panel, true).clicked() {
                        app.s.show_objects_panel = !app.s.show_objects_panel;
                    }
                    if icon_button(ui, Icon::Shutter, "Photo panel: crop, perspective, curves, colour, white balance, save", app.s.show_adjust_panel, true).clicked() {
                        app.s.show_adjust_panel = !app.s.show_adjust_panel;
                    }
                    ui.end_row();
                    let (can_undo, can_redo) = (app.can_undo(), app.can_redo());
                    if icon_button(ui, Icon::Undo, "Undo (Ctrl+Z)", false, can_undo).clicked() {
                        app.do_action(ctx, Action::Undo);
                    }
                    if icon_button(ui, Icon::Redo, "Redo (Ctrl+Y)", false, can_redo).clicked() {
                        app.do_action(ctx, Action::Redo);
                    }
                    ui.end_row();
                    if icon_button(ui, Icon::Delete, "Delete selected (Del)", false, !app.selection.is_empty()).clicked() {
                        app.delete_selection();
                    }
                    if icon_button(ui, Icon::Check, "Done: overwrite the original, save a copy or a project", false, true).clicked() {
                        crate::edit::done(app);
                    }
                    ui.end_row();
                });
            });
        });
    app.palette_rect = palette.response.rect;

    // Property bar (top centre, below the mode switch).
    // Property bar: always at the same place (top-left of the picture area, fixed
    // width, left-aligned), so its controls do not jump around between tools.
    let bar_w = (canvas.width() - 24.0).clamp(300.0, 1500.0);
    let r = egui::Area::new(Id::unique("props"))
        .order(Order::Middle)
        .fixed_pos(pos2(canvas.min.x + 12.0, canvas.min.y + 58.0))
        .pivot(Align2::LEFT_TOP)
        .show(ctx, |ui| {
            chrome_frame(dark).show(ui, |ui| {
                ui.set_width(bar_w - 12.0);
                ui.set_min_height(34.0);
                property_bar(app, ui, ctx);
            });
        });
    app.props_bottom = r.response.rect.max.y;
}

fn kind_of_tool(t: Tool) -> &'static str {
    match t {
        Tool::Text | Tool::Callout => "text",
        Tool::Marker | Tool::Point => "marker",
        Tool::Highlight => "highlight",
        Tool::Spotlight => "spotlight",
        Tool::Blur => "blur",
        Tool::Pixelate => "pixelate",
        Tool::Rect | Tool::Ellipse | Tool::Shape => "shape",
        Tool::Highlighter => "highlighter",
        Tool::Vignette => "vignette",
        Tool::Magnifier => "magnifier",
        Tool::Select => "none",
        Tool::Crop | Tool::Perspective | Tool::WbPick | Tool::Eyedropper | Tool::CloneStamp | Tool::Patch => "phototool",
        _ => "line",
    }
}

fn kind_of(a: &Annotation) -> &'static str {
    match &a.shape {
        Shape::Text { .. } | Shape::Callout { .. } => "text",
        Shape::Marker { .. } => "marker",
        Shape::Highlight { mode: HighlightMode::Color, .. } => "highlight",
        Shape::Highlight { .. } => "spotlight",
        Shape::Blur { .. } => "blur",
        Shape::Pixelate { .. } => "pixelate",
        Shape::Rect { .. } | Shape::Ellipse { .. } | Shape::Polygon { .. } => "shape",
        Shape::Highlighter { .. } => "highlighter",
        Shape::Symbol { .. } => "symbol",
        Shape::Vignette { .. } => "vignette",
        Shape::Magnifier { .. } => "magnifier",
        _ => "line",
    }
}

pub enum Pick {
    Poly(PolyKind),
    Symbol(&'static str),
}

/// Turns a shape (or another symbol) into a symbol, with the symbol's own colours.
fn to_symbol(a: &mut Annotation, id: &'static str) {
    let f = a.frame();
    let s = f.w.max(f.h);
    let c = f.center();
    a.shape = Shape::Symbol { rect: R { x: c.x - s / 2.0, y: c.y - s / 2.0, w: s, h: s }, kind: id.to_string() };
    if let Some(def) = crate::symbols::find(id) {
        a.style.fill = def.fill;
        a.style.border = def.border.is_some();
        a.style.border_color = def.border.unwrap_or([20, 20, 20, 255]);
        a.style.text_color = def.ink;
    }
}

/// Small picture of a symbol (cached), for the picker.
fn symbol_preview(ctx: &egui::Context, id: &'static str) -> Option<egui::TextureHandle> {
    let key = Id::unique(("symbol-preview", id));
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(key)) {
        return Some(t);
    }
    let def = crate::symbols::find(id)?;
    let n = 56u32;
    let mut pm = tiny_skia::Pixmap::new(n, n)?;
    crate::symbols::draw(&mut pm, id, 2.0, 2.0, n as f32 - 4.0, n as f32 - 4.0, def.fill, def.border, def.ink, 1.0);
    let ci = egui::ColorImage::from_rgba_premultiplied([n as usize, n as usize], pm.data());
    let t = ctx.load_texture(format!("sym-{id}"), ci, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(key, t.clone()));
    Some(t)
}

/// Button that opens the shapes and symbols library (shapes, architecture,
/// industrial safety, road signs, emergency, icons). `poly_label` is the current
/// shape's name ("" when a symbol is current).
fn shape_picker(ui: &mut egui::Ui, ctx: &egui::Context, poly_label: &str, symbol: &str) -> Option<Pick> {
    let mut pick = None;
    let title = if poly_label.is_empty() {
        crate::symbols::find(symbol).map(|d| d.label).unwrap_or("Symbol").to_string()
    } else {
        poly_label.to_string()
    };
    let mut short: String = title.chars().take(18).collect();
    if title.chars().count() > 18 {
        short.push('…');
    }
    let resp = ui.add(egui::Button::new(format!("{short}  ▾")).min_size(vec2(150.0, 0.0))).on_hover_text(format!("{title}: choose a shape or a symbol"));
    egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(384.0);
        // Always a light grey background (also in the dark theme), so the drawings
        // of shapes and symbols keep their contrast.
        let accent = icons::ACCENT;
        let mut v = egui::Visuals::light();
        v.selection.bg_fill = accent.gamma_multiply(0.35);
        v.selection.stroke = egui::Stroke::new(1.5, accent);
        v.override_text_color = Some(egui::Color32::from_gray(30));
        egui::Frame::new().fill(egui::Color32::from_gray(222)).corner_radius(6).inner_margin(8).show(ui, |ui| {
        *ui.visuals_mut() = v;
        egui::ScrollArea::vertical().max_height(460.0).show(ui, |ui| {
            ui.label(egui::RichText::new("Shapes").strong());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
                for pk in PolyKind::ALL {
                    let Some(t) = shape_preview(ctx, pk) else { continue };
                    let img = egui::Image::new(&t).fit_to_exact_size(vec2(30.0, 30.0));
                    if ui.add(egui::Button::image(img).selected(poly_label == pk.label())).on_hover_text(pk.label()).clicked() {
                        pick = Some(Pick::Poly(pk));
                        ui.close();
                    }
                }
            });
            for cat in crate::symbols::CATEGORIES {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(cat).strong());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
                    for def in crate::symbols::SYMBOLS.iter().filter(|d| d.cat == cat) {
                        let Some(t) = symbol_preview(ctx, def.id) else { continue };
                        let img = egui::Image::new(&t).fit_to_exact_size(vec2(30.0, 30.0));
                        let r = ui.add(egui::Button::image(img).selected(def.id == symbol && poly_label.is_empty())).on_hover_text(def.label);
                        if r.clicked() {
                            pick = Some(Pick::Symbol(def.id));
                            ui.close();
                        }
                    }
                });
            }
        });
        });
    });
    pick
}

/// Angle field (degrees). With Ctrl held, dragging it turns in 15° steps.
fn angle_drag(ui: &mut egui::Ui, r: &mut f32) -> egui::Response {
    let ctrl = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
    let resp = ui.add(egui::DragValue::new(r).range(-180.0..=180.0).speed(if ctrl { 1.0 } else { 0.5 }).suffix("°").max_decimals(0));
    if ctrl && resp.changed() {
        *r = (*r / 15.0).round() * 15.0;
    }
    resp.on_hover_text("Ctrl + drag = 15° steps")
}

/// Small drawing of a vector shape (cached), for the picker.
fn shape_preview(ctx: &egui::Context, kind: PolyKind) -> Option<egui::TextureHandle> {
    let key = Id::unique(("shape-preview", kind.label()));
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(key)) {
        return Some(t);
    }
    let n = 56u32;
    let mut pm = tiny_skia::Pixmap::new(n, n)?;
    let r = R { x: 6.0, y: 8.0, w: n as f32 - 12.0, h: n as f32 - 16.0 };
    let r = if matches!(kind, PolyKind::Star | PolyKind::Pentagon | PolyKind::Hexagon | PolyKind::Octagon | PolyKind::Cross | PolyKind::Heart) {
        R { x: 6.0, y: 6.0, w: n as f32 - 12.0, h: n as f32 - 12.0 }
    } else {
        r
    };
    let pts = polygon_points(&r, kind, 0.0, 7.0);
    let path = crate::render::poly_path(&pts, true)?;
    let mut fill = tiny_skia::Paint::default();
    fill.set_color_rgba8(46, 120, 230, 255);
    fill.anti_alias = true;
    pm.fill_path(&path, &fill, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
    let mut stroke = tiny_skia::Paint::default();
    stroke.set_color_rgba8(20, 40, 80, 255);
    stroke.anti_alias = true;
    pm.stroke_path(&path, &stroke, &tiny_skia::Stroke { width: 2.0, line_join: tiny_skia::LineJoin::Round, ..Default::default() }, tiny_skia::Transform::identity(), None);
    let ci = egui::ColorImage::from_rgba_premultiplied([n as usize, n as usize], pm.data());
    let t = ctx.load_texture(format!("shape-{}", kind.label()), ci, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(key, t.clone()));
    Some(t)
}

/// Colour of the number in markers and badges, with an "Auto" choice (white or
/// dark depending on the fill).
fn number_color(ui: &mut egui::Ui, c: &mut [u8; 4]) {
    small_label(ui, "Number");
    let auto = c[3] == 0;
    let mut shown = if auto { [255, 255, 255, 255] } else { *c };
    if ui.color_edit_button_srgba_unmultiplied(&mut shown).on_hover_text(tr("Colour of the number")).changed() {
        *c = [shown[0], shown[1], shown[2], 255];
    }
    if ui.selectable_label(auto, tr("Auto")).on_hover_text("White or dark, whichever reads best on the fill").clicked() {
        *c = if auto { [255, 255, 255, 255] } else { [0, 0, 0, 0] };
    }
}

fn color_btn(ui: &mut egui::Ui, c: &mut [u8; 4], tip: &str) -> bool {
    ui.color_edit_button_srgba_unmultiplied(c).on_hover_text(tr(tip)).changed()
}

/// Alignment button drawn like in word processors: four lines of text pushed
/// to the left, centred or to the right.
fn align_button(ui: &mut egui::Ui, cur: &mut TextAlign, a: TextAlign, tip: &str) {
    let pal = icons::palette(ui.visuals().dark_mode);
    let (r, resp) = ui.allocate_exact_size(vec2(26.0, 24.0), egui::Sense::click());
    let sel = *cur == a;
    let p = ui.painter();
    if sel {
        p.rect_filled(r, 5.0, pal.accent);
    } else if resp.hovered() {
        p.rect_filled(r, 5.0, pal.hover);
    }
    let c = if sel { pal.accent_text } else { pal.text };
    let w = 14.0;
    let x0 = r.center().x - w / 2.0;
    for (i, k) in [1.0f32, 0.62, 0.86, 0.5].iter().enumerate() {
        let lw = w * k;
        let y = r.min.y + 6.5 + i as f32 * 3.7;
        let (a0, a1) = match a {
            TextAlign::Left => (x0, x0 + lw),
            TextAlign::Center => (r.center().x - lw / 2.0, r.center().x + lw / 2.0),
            TextAlign::Right => (x0 + w - lw, x0 + w),
        };
        p.line_segment([pos2(a0, y), pos2(a1, y)], egui::Stroke::new(1.6, c));
    }
    if resp.on_hover_text(tip).clicked() {
        *cur = a;
    }
}

/// "No background" switch for text notes: takes the background away in one
/// click (and gives it back), without touching the colour's transparency.
fn no_background_button(ui: &mut egui::Ui, bg: &mut [u8; 4]) {
    let pal = icons::palette(ui.visuals().dark_mode);
    let off = bg[3] == 0;
    let (r, resp) = ui.allocate_exact_size(vec2(26.0, 24.0), egui::Sense::click());
    let p = ui.painter();
    if off {
        p.rect_filled(r, 5.0, pal.accent);
    } else if resp.hovered() {
        p.rect_filled(r, 5.0, pal.hover);
    }
    let c = if off { pal.accent_text } else { pal.text };
    let b = egui::Rect::from_center_size(r.center(), vec2(14.0, 14.0));
    p.rect_stroke(b, 2.0, egui::Stroke::new(1.4, c), egui::StrokeKind::Inside);
    p.line_segment([b.left_bottom(), b.right_top()], egui::Stroke::new(1.8, egui::Color32::from_rgb(230, 70, 60)));
    let mem = egui::Id::unique("text-bg-alpha");
    let resp = resp.on_hover_text(if off { "Background off · click to bring it back" } else { "No background: remove the background of the note" });
    if resp.clicked() {
        if off {
            let a = ui.ctx().data(|d| d.get_temp::<u8>(mem)).filter(|a| *a > 0).unwrap_or(235);
            bg[3] = a;
        } else {
            ui.ctx().data_mut(|d| d.insert_temp(mem, bg[3]));
            bg[3] = 0;
        }
    }
}

/// Where the number badge sits: 8 places around the box (corners and sides).
fn number_pos_picker(ui: &mut egui::Ui, pos: &mut NumberPos, badge: [u8; 4]) {
    let pal = icons::palette(ui.visuals().dark_mode);
    let dot = egui::Color32::from_rgb(badge[0], badge[1], badge[2]);
    let draw = |p: &egui::Painter, r: egui::Rect, at: NumberPos, c: egui::Color32| {
        let b = r.shrink(5.0);
        p.rect_stroke(b, 2.0, egui::Stroke::new(1.2, c), egui::StrokeKind::Inside);
        let (fx, fy) = at.frac();
        p.circle_filled(pos2(b.min.x + b.width() * fx, b.min.y + b.height() * fy), 3.2, dot);
    };
    let (r, resp) = ui.allocate_exact_size(vec2(30.0, 24.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, 5.0, pal.hover);
    }
    draw(ui.painter(), r, *pos, pal.text);
    let resp = resp.on_hover_text(format!("Number position: {}", pos.label()));
    egui::Popup::menu(&resp).show(|ui| {
        ui.label(egui::RichText::new("Number position").size(11.5).color(pal.text_dim));
        egui::Grid::new("numpos-grid").spacing(vec2(4.0, 4.0)).show(ui, |ui| {
            let grid = [[Some(NumberPos::TopLeft), Some(NumberPos::Top), Some(NumberPos::TopRight)], [Some(NumberPos::Left), None, Some(NumberPos::Right)], [Some(NumberPos::BottomLeft), Some(NumberPos::Bottom), Some(NumberPos::BottomRight)]];
            for row in grid {
                for cell in row {
                    let (r, resp) = ui.allocate_exact_size(vec2(40.0, 32.0), egui::Sense::click());
                    if let Some(at) = cell {
                        let sel = *pos == at;
                        if sel {
                            ui.painter().rect_filled(r, 5.0, pal.accent.gamma_multiply(0.35));
                        } else if resp.hovered() {
                            ui.painter().rect_filled(r, 5.0, pal.hover);
                        }
                        draw(ui.painter(), r, at, pal.text);
                        if resp.on_hover_text(at.label()).clicked() {
                            *pos = at;
                            ui.close();
                        }
                    }
                }
                ui.end_row();
            }
        });
    });
}

fn small_label(ui: &mut egui::Ui, t: &str) {
    ui.label(egui::RichText::new(tr(t)).size(12.0).color(icons::palette(ui.visuals().dark_mode).text_dim));
}

fn property_bar(app: &mut App, ui: &mut egui::Ui, ctx: &egui::Context) {
    let unit = app.unit();
    let first = app
        .doc
        .as_ref()
        .and_then(|d| d.annotations.iter().find(|a| app.selection.contains(&a.id)).cloned());
    let selection = first.is_some();
    let kind = match &first {
        _ if app.tool.is_photo_tool() => "phototool",
        Some(a) => kind_of(a),
        None if app.tool == Tool::Shape && !app.s.shape_symbol.is_empty() => "symbol",
        None => kind_of_tool(app.tool),
    };
    // Probe style in display units (screen points at "fit").
    let before = match &first {
        Some(a) => scaled(&a.style, 1.0 / unit),
        None => {
            let mut s = app.s.ann_style.clone();
            // One numbering style for everything new (shown here, used by Renumber all).
            s.number_style = app.s.numbering;
            match app.tool {
                Tool::Highlighter => {
                    s.stroke = app.s.highlighter_color;
                    s.opacity = 0.45;
                    s.width = (s.width * 4.0).max(14.0);
                }
                Tool::Highlight => s.fill = app.s.highlight_fill,
                Tool::Marker | Tool::Point => {
                    s.fill = app.s.marker_fill;
                    s.border_color = app.s.marker_border;
                    s.border = app.s.marker_border_on;
                    s.border_width = app.s.marker_border_width;
                }
                _ => {}
            }
            s
        }
    };
    let mut before = before;
    if kind == "marker" && before.fill[3] == 0 {
        // Older marker without its own fill colour: it shows the line colour.
        before.fill = before.stroke;
    }
    let mut st = before.clone();
    let mut shape_change: Option<Box<dyn Fn(&mut Annotation)>> = None;

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let title = match &first {
            Some(a) if app.selection.len() == 1 => a.display_name(),
            Some(_) => format!("{} objects", app.selection.len()),
            None => tr(app.tool.label().split(" (").next().unwrap_or("")),
        };
        // Fixed-width title so the controls after it always start at the same x.
        let mut short: String = title.chars().take(22).collect();
        if title.chars().count() > 22 {
            short.push('…');
        }
        ui.add_sized([150.0, 28.0], egui::Label::new(egui::RichText::new(short).font(icons::semibold(13.0))).truncate()).on_hover_text(title);
        ui.separator();
        if kind != "phototool" {
            // Clone properties: click an object to copy its look, then click others to give it to them.
            let active = app.clone_props.is_some();
            let has_source = matches!(app.clone_props, Some(Some(_)));
            let b = ui
                .add(egui::Button::new(tr("Clone properties")).selected(active))
                .on_hover_text("Click an object to copy its properties (colours, line, fill, font, border, shadow, opacity…), then click another object to give them to it.\nHold Ctrl to give them to several objects · Esc or this button to stop");
            if b.clicked() {
                if active {
                    app.clone_props = None;
                } else if app.selection.len() == 1 {
                    // The selected object is the source.
                    app.clone_props = Some(first.clone());
                } else {
                    app.clone_props = Some(None);
                }
            }
            if active {
                small_label(ui, if has_source { "Click an object to give it these properties · Ctrl+click: several" } else { "Click the object to copy the properties from" });
            }
            ui.separator();
        }
        match kind {
            "phototool" => {
                crate::edit::tool_bar(app, ui, ctx);
            }
            "none" => {
                small_label(ui, "Click an object to select it · drag to select several · Shift adds · Ctrl+drag moves");
            }
            "line" | "shape" | "highlighter" => {
                if kind == "shape" {
                    let poly = match first.as_ref().map(|a| &a.shape) {
                        Some(Shape::Polygon { kind, .. }) => Some(*kind),
                        Some(_) => None,
                        None => (app.tool == Tool::Shape).then_some(app.s.shape_kind),
                    };
                    if let Some(cur) = poly {
                        let k = cur;
                        let shown = if app.tool == Tool::Shape && !selection && !app.s.shape_symbol.is_empty() { "" } else { cur.label() };
                        let pick = shape_picker(ui, ctx, shown, &app.s.shape_symbol);
                        match pick {
                            Some(Pick::Poly(nk)) => {
                                app.s.shape_kind = nk;
                                app.s.shape_symbol.clear();
                                if selection {
                                    shape_change = Some(Box::new(move |a: &mut Annotation| {
                                        if let Shape::Polygon { kind, .. } = &mut a.shape {
                                            *kind = nk;
                                        }
                                    }));
                                }
                            }
                            Some(Pick::Symbol(id)) => {
                                app.s.shape_symbol = id.to_string();
                                if selection {
                                    shape_change = Some(Box::new(move |a: &mut Annotation| to_symbol(a, id)));
                                }
                            }
                            None => {}
                        }
                        if k == PolyKind::RoundedRect {
                            small_label(ui, "Corners");
                            ui.add(egui::DragValue::new(&mut st.corner_radius).range(0.0..=200.0).speed(0.2).max_decimals(0));
                        }
                    }
                }
                color_btn(ui, &mut st.stroke, "Line colour");
                if kind == "shape" {
                    small_label(ui, "Fill");
                    color_btn(ui, &mut st.fill, "Fill colour (transparent = no fill)");
                }
                if kind != "highlighter" {
                    dash_combo(ui, "dash-line", &mut st.dash);
                }
                small_label(ui, "Thickness");
                ui.add(egui::DragValue::new(&mut st.width).range(0.0..=200.0).speed(0.1).max_decimals(1));
                small_label(ui, "Opacity");
                ui.add(egui::Slider::new(&mut st.opacity, 0.05..=1.0).show_value(false));
                let arrow = match first.as_ref().map(|a| &a.shape) {
                    Some(Shape::Arrow { double, .. }) => Some(*double),
                    Some(_) => None,
                    None => match app.tool {
                        Tool::Arrow => Some(false),
                        Tool::DoubleArrow => Some(true),
                        _ => None,
                    },
                };
                if let Some(double) = arrow {
                    ui.separator();
                    small_label(ui, "Tip");
                    egui::ComboBox::from_id_salt("arrow-head").width(100.0).selected_text(st.arrow_head.label()).show_ui(ui, |ui| {
                        for h in ArrowHead::CHOICES {
                            ui.selectable_value(&mut st.arrow_head, h, h.label());
                        }
                    });
                    small_label(ui, "Start");
                    let start_label = if st.arrow_tail == ArrowHead::Auto { if double { "Same as tip" } else { "— None" } } else { st.arrow_tail.label() };
                    egui::ComboBox::from_id_salt("arrow-tail").width(100.0).selected_text(start_label).show_ui(ui, |ui| {
                        ui.selectable_value(&mut st.arrow_tail, ArrowHead::Auto, if double { "Same as tip" } else { "Automatic (none)" });
                        for h in ArrowHead::CHOICES {
                            ui.selectable_value(&mut st.arrow_tail, h, h.label());
                        }
                    });
                    small_label(ui, "Tip size");
                    ui.add(egui::DragValue::new(&mut st.head_size).range(0.3..=4.0).speed(0.02).max_decimals(2).suffix("×"));
                    ui.toggle_value(&mut st.taper, tr("Tapered")).on_hover_text("The line gets thinner towards its start");
                }
                let can_outline = match first.as_ref().map(|a| &a.shape) {
                    Some(Shape::Line { .. }) | Some(Shape::Arrow { .. }) | Some(Shape::Pen { .. }) => true,
                    Some(_) => false,
                    None => matches!(app.tool, Tool::Line | Tool::Arrow | Tool::DoubleArrow | Tool::Pen),
                };
                if can_outline {
                    ui.toggle_value(&mut st.outline, tr("Outline")).on_hover_text("White contour: readable on dark and busy photos");
                }
                ui.checkbox(&mut st.shadow, tr("Shadow"));
                if st.shadow {
                    ui.add(egui::DragValue::new(&mut st.shadow_dist).range(0.2..=5.0).speed(0.02).max_decimals(1).prefix("dist ").suffix("×")).on_hover_text("Shadow distance");
                }
                let is_pen = match first.as_ref().map(|a| &a.shape) {
                    Some(Shape::Pen { .. }) | Some(Shape::Highlighter { .. }) => true,
                    Some(_) => false,
                    None => matches!(app.tool, Tool::Pen | Tool::Highlighter),
                };
                if is_pen {
                    ui.separator();
                    ui.checkbox(&mut app.s.pen_smooth_auto, tr("Auto-normalize")).on_hover_text("New strokes are smoothed automatically when you release the mouse");
                    if selection {
                        let px = 1.0 / app.view.zoom.max(1e-4);
                        if ui.button(tr("Normalize")).on_hover_text("Smooth out the hand tremor of the selected stroke (undo available)").clicked() {
                            shape_change = Some(Box::new(move |a: &mut Annotation| {
                                if let Shape::Pen { points } | Shape::Highlighter { points } = &mut a.shape {
                                    *points = crate::annot::pen_normalize(points, px);
                                }
                                a.curve.clear();
                            }));
                        }
                        let vectorized = first.as_ref().map(|a| !a.curve.is_empty()).unwrap_or(false);
                        if ui
                            .add(egui::Button::new(tr("Vectorize")).selected(vectorized))
                            .on_hover_text("Turn the stroke into a clean vector curve with handles: drag a square point to move it, a round handle to bend the curve (Alt = corner) · undo available")
                            .clicked()
                        {
                            shape_change = Some(Box::new(move |a: &mut Annotation| {
                                if let Shape::Pen { points } | Shape::Highlighter { points } = &mut a.shape {
                                    let base = if a.curve.is_empty() { points.clone() } else { crate::annot::sample_curve(&a.curve, px) };
                                    a.curve = crate::annot::pen_curve(&base, px);
                                    *points = crate::annot::sample_curve(&a.curve, (px * 0.5).max(0.25));
                                }
                            }));
                        }
                        if vectorized && ui.small_button(tr("Remove handles")).on_hover_text("Keep the curve as it is, without its editing handles").clicked() {
                            shape_change = Some(Box::new(|a: &mut Annotation| a.curve.clear()));
                        }
                    }
                }
            }
            "symbol" => {
                let cur = match first.as_ref().map(|a| &a.shape) {
                    Some(Shape::Symbol { kind, .. }) => kind.clone(),
                    _ => app.s.shape_symbol.clone(),
                };
                match shape_picker(ui, ctx, "", &cur) {
                    Some(Pick::Symbol(id)) => {
                        app.s.shape_symbol = id.to_string();
                        if selection {
                            shape_change = Some(Box::new(move |a: &mut Annotation| to_symbol(a, id)));
                        }
                    }
                    Some(Pick::Poly(nk)) => {
                        app.s.shape_kind = nk;
                        app.s.shape_symbol.clear();
                        if selection {
                            shape_change = Some(Box::new(move |a: &mut Annotation| {
                                let f = a.frame();
                                a.shape = Shape::Polygon { rect: f, kind: nk };
                                a.style.stroke = a.style.text_color;
                            }));
                        }
                    }
                    None => {}
                }
                small_label(ui, "Plate");
                color_btn(ui, &mut st.fill, "Plate colour (transparent = none)");
                ui.checkbox(&mut st.border, tr("Border"));
                if st.border {
                    color_btn(ui, &mut st.border_color, "Border and slash colour");
                }
                small_label(ui, "Symbol");
                color_btn(ui, &mut st.text_color, "Symbol colour");
                small_label(ui, "Opacity");
                ui.add(egui::Slider::new(&mut st.opacity, 0.05..=1.0).show_value(false));
                ui.checkbox(&mut st.shadow, tr("Shadow"));
            }
            "vignette" => {
                small_label(ui, "Colour");
                let mut c = [st.fill[0], st.fill[1], st.fill[2], 255];
                if ui.color_edit_button_srgba_unmultiplied(&mut c).on_hover_text("Vignette colour (black darkens, white fades)").changed() {
                    st.fill = [c[0], c[1], c[2], st.fill[3]];
                }
                small_label(ui, "Strength");
                let mut a = st.fill[3] as f32 / 255.0;
                if ui.add(egui::Slider::new(&mut a, 0.05..=1.0).show_value(false)).changed() {
                    st.fill[3] = (a * 255.0).round() as u8;
                }
                small_label(ui, "Softness");
                let cur = match first.as_ref().map(|a| &a.shape) {
                    Some(Shape::Vignette { softness, .. }) => *softness,
                    _ => app.s.vignette_softness,
                };
                let mut v = cur;
                if ui.add(egui::Slider::new(&mut v, 0.05..=1.0).show_value(false)).changed() {
                    app.s.vignette_softness = v;
                    if selection {
                        shape_change = Some(Box::new(move |a: &mut Annotation| {
                            if let Shape::Vignette { softness, .. } = &mut a.shape {
                                *softness = v;
                            }
                        }));
                    }
                }
                if !selection {
                    small_label(ui, "(drag the oval that stays clear; the rest is darkened)");
                }
            }
            "magnifier" => {
                small_label(ui, "Zoom");
                let cur = match first.as_ref().map(|a| &a.shape) {
                    Some(Shape::Magnifier { zoom, .. }) => *zoom,
                    _ => app.s.magnifier_zoom,
                };
                let mut z = cur;
                if ui.add(egui::Slider::new(&mut z, 1.2..=8.0).max_decimals(1).suffix("×")).changed() {
                    app.s.magnifier_zoom = z;
                    if selection {
                        shape_change = Some(Box::new(move |a: &mut Annotation| {
                            if let Shape::Magnifier { zoom, .. } = &mut a.shape {
                                *zoom = z;
                            }
                        }));
                    }
                }
                small_label(ui, "Ring");
                color_btn(ui, &mut st.stroke, "Ring and line colour");
                ui.add(egui::DragValue::new(&mut st.width).range(0.0..=60.0).speed(0.1).max_decimals(1)).on_hover_text("Ring thickness");
                small_label(ui, if selection { "Drag the lens to move it, its corners to resize, the small circle to choose the spot" } else { "Drag from the spot to enlarge to where the lens goes (or click)" });
            }
            "highlight" => {
                small_label(ui, "Colour");
                color_btn(ui, &mut st.fill, "Highlight colour");
                small_label(ui, "Opacity");
                ui.add(egui::Slider::new(&mut st.opacity, 0.05..=1.0).show_value(false));
                ui.checkbox(&mut st.shadow, tr("Shadow"));
            }
            "spotlight" => {
                small_label(ui, "Darkness");
                let mut a = st.fill[3] as f32 / 255.0;
                if ui.add(egui::Slider::new(&mut a, 0.1..=0.95).show_value(false)).changed() {
                    st.fill = [st.fill[0], st.fill[1], st.fill[2], (a * 255.0) as u8];
                }
                color_btn(ui, &mut st.fill, "Shade colour");
                ui.separator();
                small_label(ui, "Area");
                let cur_round = match first.as_ref().map(|a| &a.shape) {
                    Some(Shape::Highlight { mode, .. }) => *mode == HighlightMode::SpotlightRound,
                    _ => app.s.spotlight_round,
                };
                for (round, label) in [(false, "▭ Rectangle"), (true, "◯ Round")] {
                    if ui.selectable_label(cur_round == round, tr(label)).clicked() && cur_round != round {
                        app.s.spotlight_round = round;
                        if selection {
                            shape_change = Some(Box::new(move |a: &mut Annotation| {
                                if let Shape::Highlight { mode, .. } = &mut a.shape {
                                    *mode = if round { HighlightMode::SpotlightRound } else { HighlightMode::Spotlight };
                                }
                            }));
                        }
                    }
                }
                small_label(ui, "(add several areas: the rest is darkened only once)");
            }
            "blur" | "pixelate" => {
                let cur = match first.as_ref().map(|a| &a.shape) {
                    Some(Shape::Blur { radius, .. }) => *radius / unit,
                    Some(Shape::Pixelate { block, .. }) => *block / unit,
                    _ => 9.0,
                };
                let mut v = cur;
                small_label(ui, if kind == "blur" { "Strength" } else { "Block size" });
                if ui.add(egui::Slider::new(&mut v, 1.0..=60.0).show_value(true).max_decimals(0)).changed() && selection {
                    let val = v * unit;
                    shape_change = Some(Box::new(move |a: &mut Annotation| match &mut a.shape {
                        Shape::Blur { radius, .. } => *radius = val,
                        Shape::Pixelate { block, .. } => *block = val,
                        _ => {}
                    }));
                }
                if !selection {
                    small_label(ui, "(drag over the area to hide)");
                }
            }
            "marker" => {
                small_label(ui, "Fill");
                color_btn(ui, &mut st.fill, "Fill colour");
                number_color(ui, &mut st.label_color);
                ui.checkbox(&mut st.border, tr("Border"));
                if st.border {
                    color_btn(ui, &mut st.border_color, "Border colour");
                    ui.add(egui::DragValue::new(&mut st.border_width).range(0.0..=40.0).speed(0.1).max_decimals(1)).on_hover_text("Border thickness");
                }
                if let Some(Shape::Marker { radius, number, .. }) = first.as_ref().map(|a| &a.shape) {
                    let mut r = *radius / unit;
                    let mut n = *number;
                    small_label(ui, "Size");
                    let c1 = ui.add(egui::DragValue::new(&mut r).range(4.0..=200.0).speed(0.2)).changed();
                    small_label(ui, "Number");
                    let c2 = ui.add(egui::DragValue::new(&mut n).range(0..=9999)).on_hover_text("0 = plain point without a number").changed();
                    if c1 {
                        // The chosen size becomes the default for the next markers / points.
                        if n == 0 {
                            app.s.point_radius = r;
                        } else {
                            app.s.marker_radius = r;
                        }
                    }
                    if c1 || c2 {
                        let (rv, nv) = (r * unit, n);
                        shape_change = Some(Box::new(move |a: &mut Annotation| {
                            if let Shape::Marker { radius, number, .. } = &mut a.shape {
                                *radius = rv;
                                *number = nv;
                            }
                        }));
                    }
                }
                if app.tool == Tool::Point && first.is_none() {
                    small_label(ui, "Click to leave a point · type a number later to turn it into a numbered marker");
                } else {
                    numbering_controls(app, ui, selection, st.number_style);
                }
                egui::ComboBox::from_id_salt("numstyle")
                    .width(70.0)
                    .selected_text(match st.number_style {
                        NumberStyle::Numeric => "1, 2, 3",
                        NumberStyle::Letters => "A, B, C",
                        NumberStyle::Roman => "I, II, III",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut st.number_style, NumberStyle::Numeric, "1, 2, 3");
                        ui.selectable_value(&mut st.number_style, NumberStyle::Letters, "A, B, C");
                        ui.selectable_value(&mut st.number_style, NumberStyle::Roman, "I, II, III");
                    });
            }
            _ => {
                // Text and callouts
                crate::fonts::font_combo(ui, "font", &mut st.font, &mut app.s.font_usage, 140.0);
                ui.add(egui::DragValue::new(&mut st.font_size).range(4.0..=400.0).speed(0.2).max_decimals(1).suffix(" pt"));
                ui.toggle_value(&mut st.bold, egui::RichText::new("B").strong()).on_hover_text("Bold");
                ui.toggle_value(&mut st.italic, egui::RichText::new("I").italics()).on_hover_text("Italic");
                align_button(ui, &mut st.align, TextAlign::Left, "Align left");
                align_button(ui, &mut st.align, TextAlign::Center, "Center");
                align_button(ui, &mut st.align, TextAlign::Right, "Align right");
                small_label(ui, "Font colour");
                color_btn(ui, &mut st.text_color, "Colour of the text (notes and callout boxes)");
                small_label(ui, "Background");
                color_btn(ui, &mut st.text_bg, "Background colour (alpha = transparency)");
                no_background_button(ui, &mut st.text_bg);
                ui.checkbox(&mut st.border, tr("Border"));
                if st.border {
                    color_btn(ui, &mut st.border_color, "Border colour");
                    ui.add(egui::DragValue::new(&mut st.border_width).range(0.0..=50.0).speed(0.1).max_decimals(1));
                    dash_combo(ui, "dash-border", &mut st.dash);
                }
                small_label(ui, "Corners");
                ui.add(egui::DragValue::new(&mut st.corner_radius).range(0.0..=100.0).speed(0.2).max_decimals(0));
                ui.checkbox(&mut st.shadow, tr("Shadow"));
                let mut numbered = st.number.is_some();
                if ui.checkbox(&mut numbered, tr("Numbered")).changed() {
                    st.number = if numbered {
                        let n = app.next_marker_number();
                        if selection {
                            app.consume_marker_number(n);
                        }
                        Some(n)
                    } else {
                        None
                    };
                }
                if st.number.is_some() {
                    number_color(ui, &mut st.label_color);
                }
                if st.number.is_some() {
                    number_pos_picker(ui, &mut st.number_pos, st.border_color);
                }
                if let Some(n) = st.number.as_mut() {
                    ui.add(egui::DragValue::new(n).range(1..=9999)).on_hover_text("Badge number (editable)");
                    let ns = st.number_style;
                    numbering_controls(app, ui, selection, ns);
                }
                small_label(ui, "Opacity");
                ui.add(egui::Slider::new(&mut st.opacity, 0.05..=1.0).show_value(false));
            }
        }

        // Angle: rotation of boxes and shapes, direction of lines and arrows,
        // turning of pen strokes.
        if let Some(a) = &first {
            if app.selection.len() == 1 {
                match &a.shape {
                    _ if a.rotatable() => {
                        ui.separator();
                        small_label(ui, "Angle");
                        let mut r = a.rotation;
                        if angle_drag(ui, &mut r).changed() {
                            shape_change = Some(Box::new(move |x: &mut Annotation| x.rotation = r));
                        }
                    }
                    Shape::Line { a: s, b: e } | Shape::Arrow { a: s, b: e, .. } => {
                        ui.separator();
                        small_label(ui, "Angle");
                        let cur = (-(e.y - s.y)).atan2(e.x - s.x).to_degrees();
                        let mut r = cur;
                        if angle_drag(ui, &mut r)
                            .on_hover_text("Direction: 0° points right, 90° points up · Ctrl = 15° steps")
                            .changed()
                        {
                            shape_change = Some(Box::new(move |x: &mut Annotation| {
                                if let Shape::Line { a, b } | Shape::Arrow { a, b, .. } = &mut x.shape {
                                    let mid = P::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
                                    let half = a.dist(*b) / 2.0;
                                    let (sn, cs) = r.to_radians().sin_cos();
                                    let d = P::new(cs * half, -sn * half);
                                    *a = mid.sub(d);
                                    *b = mid.add(d);
                                }
                            }));
                        }
                    }
                    Shape::Pen { .. } | Shape::Highlighter { .. } => {
                        ui.separator();
                        small_label(ui, "Angle");
                        let cur = a.rotation;
                        let mut r = cur;
                        if angle_drag(ui, &mut r).changed() {
                            let delta = r - cur;
                            shape_change = Some(Box::new(move |x: &mut Annotation| {
                                let c = x.frame().center();
                                if let Shape::Pen { points } | Shape::Highlighter { points } = &mut x.shape {
                                    for p in points.iter_mut() {
                                        *p = p.rotate_around(c, delta);
                                    }
                                }
                                x.map_curve(&|p: P| p.rotate_around(c, delta));
                                x.rotation = r;
                            }));
                        }
                    }
                    _ => {}
                }
            }
        }

        if selection {
            ui.separator();
            if icon_button(ui, Icon::Up, "Bring forward (Ctrl+])", false, true).clicked() {
                app.reorder(true, false);
            }
            if icon_button(ui, Icon::Down, "Send backward (Ctrl+[)", false, true).clicked() {
                app.reorder(false, false);
            }
            if icon_button(ui, Icon::Duplicate, "Duplicate (Ctrl+D)", false, true).clicked() {
                app.duplicate_selection();
            }
            let grouped = app.doc.as_ref().map(|d| d.annotations.iter().any(|a| app.selection.contains(&a.id) && a.group.is_some())).unwrap_or(false);
            if icon_button(ui, Icon::Group, "Group (Ctrl+G)", false, app.selection.len() > 1).clicked() {
                app.group_selection();
            }
            if icon_button(ui, Icon::Ungroup, "Ungroup (Ctrl+Shift+G)", false, grouped).clicked() {
                app.ungroup_selection();
            }
            if icon_button(ui, Icon::Delete, "Delete (Del)", false, true).clicked() {
                app.delete_selection();
            }
        }
    });

    let style_changed = st != before;
    if style_changed || shape_change.is_some() {
        if selection {
            app.begin_edit();
            let sel = app.selection.clone();
            if let Some(d) = app.doc.as_mut() {
                for a in d.annotations.iter_mut().filter(|a| sel.contains(&a.id)) {
                    if style_changed {
                        apply_diff(&before, &st, &mut a.style, unit);
                    }
                    if let Some(f) = &shape_change {
                        f(a);
                    }
                    // Grow text boxes so the text stays visible.
                    if let Some(h) = crate::render::text_content_height(a) {
                        if let Shape::Text { rect, .. } | Shape::Callout { rect, .. } = &mut a.shape {
                            if h > rect.h {
                                rect.h = h;
                            }
                        }
                    }
                }
            }
        }
        // New objects use the latest choices too.
        if style_changed {
            match (kind, app.tool) {
                ("highlighter", _) => {
                    app.s.highlighter_color = st.stroke;
                }
                ("highlight", _) => {
                    app.s.highlight_fill = st.fill;
                }
                ("marker", _) => {
                    app.s.marker_fill = st.fill;
                    app.s.marker_border = st.border_color;
                    app.s.marker_border_on = st.border;
                    app.s.marker_border_width = st.border_width;
                    app.s.numbering = st.number_style;
                    app.s.ann_style.number_style = st.number_style;
                }
                ("spotlight", _) | ("blur", _) | ("pixelate", _) | ("symbol", _) | ("magnifier", _) => {}
                ("vignette", _) => app.s.vignette_color = st.fill,
                _ => {
                    let mut d = app.s.ann_style.clone();
                    apply_diff(&before, &st, &mut d, 1.0);
                    app.s.ann_style = d;
                    app.s.numbering = st.number_style;
                }
            }
        }
    }
    let _ = ctx;
}

/// Progressive numbering: automatic on/off, editable next number, start, step,
/// restart and renumber everything.
fn numbering_controls(app: &mut App, ui: &mut egui::Ui, _selection: bool, style: NumberStyle) {
    ui.separator();
    ui.checkbox(&mut app.s.marker_auto, tr("Auto numbering"))
        .on_hover_text("On: every new marker takes the next number automatically.\nOff: new markers use the fixed number you type.");
    small_label(ui, if app.s.marker_auto { "Next" } else { "Number" });
    let mut n = app.next_marker_number();
    if ui.add(egui::DragValue::new(&mut n).range(1..=99999)).on_hover_text("Number for the next marker (click to type)").changed() {
        if app.s.marker_auto {
            app.marker_next = Some(n.max(1));
        } else {
            app.s.marker_manual = n.max(1);
        }
    }
    if app.s.marker_auto {
        small_label(ui, "Start");
        ui.add(egui::DragValue::new(&mut app.s.marker_start).range(1..=99999));
        small_label(ui, "Step");
        ui.add(egui::DragValue::new(&mut app.s.marker_step).range(1..=1000));
        if ui.button(tr("Restart")).on_hover_text("Next marker starts again from the start number").clicked() {
            app.marker_next = Some(app.s.marker_start.max(1));
        }
    }
    if ui.button(tr("Renumber all")).on_hover_text("Renumber every marker and numbered note in order (start, step); undo available").clicked() {
        app.renumber_all(style);
    }
}

/// In-place text editing on top of the text box.
pub fn text_editor(app: &mut App, ctx: &egui::Context, id: u64) {
    let Some(a) = app.doc.as_ref().and_then(|d| d.annotations.iter().find(|a| a.id == id)).cloned() else {
        app.editing_text = None;
        return;
    };
    let Some(text) = a.text().cloned() else {
        app.editing_text = None;
        return;
    };
    let st = &a.style;
    let rect = match &a.shape {
        Shape::Text { rect, .. } | Shape::Callout { rect, .. } => *rect,
        _ => return,
    };
    let z = app.view.zoom;
    let family = app.ensure_egui_font(ctx, &st.font.clone(), st.bold, st.italic);
    let top_left = to_screen(app, P::new(rect.x + st.padding, rect.y + st.padding));
    let width = ((rect.w - 2.0 * st.padding) * z).max(30.0);
    let tc = st.text_color;
    let color = egui::Color32::from_rgba_unmultiplied(tc[0], tc[1], tc[2], 255);
    let font = egui::FontId::new((st.font_size * z).max(4.0), family);
    let mut buf = text.clone();
    let focus = app.edit_focus_pending;
    app.edit_focus_pending = false;
    let align = match st.align {
        TextAlign::Left => egui::Align::LEFT,
        TextAlign::Center => egui::Align::Center,
        TextAlign::Right => egui::Align::RIGHT,
    };
    let out = egui::Area::new(Id::unique(("text-edit", id)))
        .order(Order::Middle)
        .fixed_pos(top_left)
        .show(ctx, |ui| {
            let te = egui::TextEdit::multiline(&mut buf)
                .font(font)
                .text_color(color)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .align(egui::Align2([align, egui::Align::TOP]))
                .desired_width(width)
                .desired_rows(1)
                .hint_text("Type your note…");
            let r = ui.add(te);
            if focus {
                r.request_focus();
            } else if app.refocus_text && !ctx.input(|i| i.pointer.any_down()) {
                // Back to typing after a click on the property bar (line style,
                // shadow, numbering…), unless another text field took the keyboard.
                let other_text = ctx.memory(|m| m.focused()).map(|f| f != r.id && egui::TextEdit::load_state(ctx, f).is_some()).unwrap_or(false);
                if !other_text {
                    r.request_focus();
                }
                app.refocus_text = false;
            }
            r
        })
        .inner;
    if buf != text {
        app.begin_edit();
        if let Some(d) = app.doc.as_mut() {
            if let Some(x) = d.annotations.iter_mut().find(|x| x.id == id) {
                if let Some(t) = x.text_mut() {
                    *t = buf;
                }
                if let Some(h) = crate::render::text_content_height(x) {
                    if let Shape::Text { rect, .. } | Shape::Callout { rect, .. } = &mut x.shape {
                        if h > rect.h {
                            rect.h = h;
                        }
                    }
                }
            }
        }
    }
    if out.lost_focus() && !focus {
        // A click on a toolbar, the property bar, a menu or a panel keeps the box
        // open; only a click on the picture (or Esc) closes it.
        let on_controls = ctx
            .pointer_latest_pos()
            .and_then(|p| ctx.layer_id_at(p))
            .map(|l| l.order != Order::Background && l.order != Order::Middle)
            .unwrap_or(false);
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if on_controls && !escape {
            app.refocus_text = true;
        } else {
            app.commit_text_edit();
        }
    }
}

pub fn objects_panel(app: &mut App, ui: &mut egui::Ui) {
    let dark = app.dark();
    let pal = icons::palette(dark);
    egui::Panel::right("objects")
        .show_separator_line(false)
        .resizable(true)
        .default_size(270.0)
        .frame(egui::Frame::new().fill(pal.chrome).inner_margin(egui::Margin::same(10)).outer_margin(crate::chrome::panel_top_margin(app, ui.ctx())).corner_radius(egui::CornerRadius { nw: 12, ne: 0, sw: 0, se: 0 }))
        .show(ui, |ui| {
            crate::chrome::below_window_controls(app, ui);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(tr("Objects")).font(icons::semibold(16.0)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, "Hide panel (O)", false, true).clicked() {
                        app.s.show_objects_panel = false;
                    }
                });
            });
            let Some(doc) = app.doc.as_ref() else { return };
            let n = doc.annotations.len();
            ui.label(egui::RichText::new(format!("{n} object(s) · topmost first")).size(12.0).color(pal.text_dim));
            ui.separator();
            let anns: Vec<Annotation> = doc.annotations.iter().rev().cloned().collect();
            let groups = doc.groups.clone();
            let mut seen_groups: Vec<u64> = Vec::new();
            let mut actions: Vec<Box<dyn FnOnce(&mut App)>> = Vec::new();
            egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 90.0).show(ui, |ui| {
                for a in &anns {
                    if let Some(g) = a.group {
                        if !seen_groups.contains(&g) {
                            seen_groups.push(g);
                            let Some(grp) = groups.iter().find(|x| x.id == g).cloned() else { continue };
                            let members: Vec<&Annotation> = anns.iter().filter(|x| x.group == Some(g)).collect();
                            let all_visible = members.iter().all(|m| m.visible);
                            let all_sel = members.iter().all(|m| app.selection.contains(&m.id));
                            ui.horizontal(|ui| {
                                let arrow = if grp.expanded { "▾" } else { "▸" };
                                if ui.small_button(arrow).clicked() {
                                    actions.push(Box::new(move |app: &mut App| {
                                        if let Some(d) = app.doc.as_mut() {
                                            if let Some(gr) = d.groups.iter_mut().find(|x| x.id == g) {
                                                gr.expanded = !gr.expanded;
                                            }
                                        }
                                    }));
                                }
                                if icon_button(ui, if all_visible { Icon::Eye } else { Icon::EyeOff }, "Show / hide group", false, true).clicked() {
                                    actions.push(Box::new(move |app: &mut App| {
                                        app.begin_edit();
                                        if let Some(d) = app.doc.as_mut() {
                                            for m in d.annotations.iter_mut().filter(|m| m.group == Some(g)) {
                                                m.visible = !all_visible;
                                            }
                                        }
                                    }));
                                }
                                if let Some((rid, buf)) = app.renaming.as_mut().filter(|(rid, _)| *rid == g) {
                                    let _ = rid;
                                    let r = ui.text_edit_singleline(buf);
                                    r.request_focus();
                                    if r.lost_focus() {
                                        let name = buf.clone();
                                        actions.push(Box::new(move |app: &mut App| {
                                            app.begin_edit();
                                            if let Some(d) = app.doc.as_mut() {
                                                if let Some(gr) = d.groups.iter_mut().find(|x| x.id == g) {
                                                    gr.name = name;
                                                }
                                            }
                                            app.renaming = None;
                                        }));
                                    }
                                } else {
                                    let r = ui.selectable_label(all_sel, egui::RichText::new(format!("{}  ({})", grp.name, members.len())).strong());
                                    if r.clicked() {
                                        let ids: Vec<u64> = members.iter().map(|m| m.id).collect();
                                        actions.push(Box::new(move |app: &mut App| app.selection = ids));
                                    }
                                    if r.double_clicked() {
                                        let name = grp.name.clone();
                                        actions.push(Box::new(move |app: &mut App| app.renaming = Some((g, name))));
                                    }
                                    r.on_hover_text("Click: select group · Double-click: rename");
                                }
                            });
                            if grp.expanded {
                                for m in &members {
                                    object_row(app, ui, m, 18.0, &mut actions);
                                }
                            }
                        }
                        continue;
                    }
                    object_row(app, ui, a, 0.0, &mut actions);
                }
                if anns.is_empty() {
                    ui.label(egui::RichText::new("No annotations yet. Pick a tool on the left and draw on the picture.").color(pal.text_dim));
                }
            });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let has = !app.selection.is_empty();
                if ui.add_enabled(app.selection.len() > 1, egui::Button::new("Group")).clicked() {
                    actions.push(Box::new(|app: &mut App| app.group_selection()));
                }
                if ui.add_enabled(has, egui::Button::new("Ungroup")).clicked() {
                    actions.push(Box::new(|app: &mut App| app.ungroup_selection()));
                }
                if ui.add_enabled(has, egui::Button::new("Forward")).clicked() {
                    actions.push(Box::new(|app: &mut App| app.reorder(true, false)));
                }
                if ui.add_enabled(has, egui::Button::new("Backward")).clicked() {
                    actions.push(Box::new(|app: &mut App| app.reorder(false, false)));
                }
                if ui.add_enabled(has, egui::Button::new("To front")).clicked() {
                    actions.push(Box::new(|app: &mut App| app.reorder(true, true)));
                }
                if ui.add_enabled(has, egui::Button::new("To back")).clicked() {
                    actions.push(Box::new(|app: &mut App| app.reorder(false, true)));
                }
                if ui.add_enabled(has, egui::Button::new("Delete")).clicked() {
                    actions.push(Box::new(|app: &mut App| app.delete_selection()));
                }
            });
            for f in actions {
                f(app);
            }
        });
}

fn object_row(app: &App, ui: &mut egui::Ui, a: &Annotation, indent: f32, actions: &mut Vec<Box<dyn FnOnce(&mut App)>>) {
    let id = a.id;
    ui.horizontal(|ui| {
        ui.add_space(indent);
        if icon_button(ui, if a.visible { Icon::Eye } else { Icon::EyeOff }, "Show / hide", false, true).clicked() {
            actions.push(Box::new(move |app: &mut App| {
                app.begin_edit();
                if let Some(d) = app.doc.as_mut() {
                    if let Some(x) = d.annotations.iter_mut().find(|x| x.id == id) {
                        x.visible = !x.visible;
                    }
                }
                if !app.doc.as_ref().map(|d| d.annotations.iter().any(|x| x.id == id && x.visible)).unwrap_or(true) {
                    app.selection.retain(|s| *s != id);
                }
            }));
        }
        if let Some((_, buf)) = app.renaming.clone().filter(|(rid, _)| *rid == id) {
            let mut b = buf;
            let r = ui.text_edit_singleline(&mut b);
            r.request_focus();
            let done = r.lost_focus();
            actions.push(Box::new(move |app: &mut App| {
                if done {
                    app.begin_edit();
                    if let Some(d) = app.doc.as_mut() {
                        if let Some(x) = d.annotations.iter_mut().find(|x| x.id == id) {
                            x.name = b;
                        }
                    }
                    app.renaming = None;
                } else {
                    app.renaming = Some((id, b));
                }
            }));
        } else {
            let sel = app.selection.contains(&id);
            let r = ui.selectable_label(sel, a.display_name());
            if r.clicked() {
                let additive = ui.input(|i| i.modifiers.ctrl || i.modifiers.shift);
                actions.push(Box::new(move |app: &mut App| {
                    if additive {
                        if app.selection.contains(&id) {
                            app.selection.retain(|x| *x != id);
                        } else {
                            app.selection.push(id);
                        }
                    } else {
                        app.selection = vec![id];
                    }
                    app.tool = Tool::Select;
                }));
            }
            if r.double_clicked() {
                let name = a.display_name();
                actions.push(Box::new(move |app: &mut App| app.renaming = Some((id, name))));
            }
            r.on_hover_text("Click: select · Ctrl+click: add · Double-click: rename");
        }
    });
    let _ = vec2(0.0, 0.0);
}

fn dash_combo(ui: &mut egui::Ui, id: &str, dash: &mut DashStyle) {
    egui::ComboBox::from_id_salt(id)
        .width(150.0)
        .selected_text(dash.label())
        .show_ui(ui, |ui| {
            for d in DashStyle::ALL {
                ui.selectable_value(dash, d, d.label());
            }
        })
        .response
        .on_hover_text("Line style: solid, dashed or dotted");
}