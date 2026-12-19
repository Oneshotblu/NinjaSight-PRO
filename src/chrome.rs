//! Floating viewer chrome: information overlay, mode switch, window buttons,
//! bottom toolbar, thumbnail strip, toasts and menus.

use crate::app::*;
use crate::i18n::tr;
use crate::icons::{self, Icon, icon_button};
use crate::imaging;
use crate::shortcuts::Action;
use eframe::egui::{self, Align2, Color32, CornerRadius, Id, Order, Pos2, Rect, Stroke, StrokeKind, Vec2, pos2, vec2};

pub fn chrome_frame(dark: bool) -> egui::Frame {
    let pal = icons::palette(dark);
    egui::Frame::new()
        .fill(pal.chrome)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::symmetric(6, 5))
        .shadow(egui::epaint::Shadow { offset: [0, 4], blur: 18, spread: 0, color: Color32::from_black_alpha(70) })
}

/// Close X for the hidden interface (space): it appears only when the pointer
/// comes near the top-right corner, in the same place as the normal one.
fn instance_badge(ui: &mut egui::Ui, n: u32) {
    let pal = icons::palette(ui.visuals().dark_mode);
    let (rect, resp) = ui.allocate_exact_size(vec2(26.0, 34.0), egui::Sense::hover());
    let galley = ui.painter().layout_no_wrap(n.to_string(), icons::semibold(11.5), pal.text);
    let w = (galley.size().x + 12.0).clamp(22.0, 26.0);
    let b = Rect::from_center_size(rect.center(), vec2(w, 20.0));
    let p = ui.painter();
    p.rect(b, CornerRadius::same(7), pal.hover, Stroke::new(1.0, pal.chrome_border), StrokeKind::Inside);
    p.galley(pos2(b.center().x - galley.size().x / 2.0, b.center().y - galley.size().y / 2.0), galley, pal.text_dim);
    resp.on_hover_text(format!("Instance {n} of NinjaSight Pro"));
}

fn hidden_close(app: &mut App, ctx: &egui::Context, full: Rect) {
    if !app.chrome_hidden || (app.doc.is_some() && app.mode != Mode::View) {
        return;
    }
    let near = ctx
        .input(|i| i.pointer.hover_pos())
        .map(|p| p.distance(pos2(full.max.x, full.min.y)) <= 140.0)
        .unwrap_or(false);
    let alpha = ctx.animate_bool_with_time(Id::unique("hidden-close-alpha"), near, 0.15);
    // Far away: nothing drawn, and nothing asks for frames once the fade is over.
    if alpha <= 0.001 {
        return;
    }
    let rect = app.close_btn_rect.unwrap_or_else(|| {
        Rect::from_min_size(pos2(full.max.x - 16.0 - 30.0, full.min.y + 14.0), vec2(30.0, 30.0))
    });
    let dark = app.dark();
    egui::Area::new(Id::unique("hidden-close"))
        .order(Order::Foreground)
        .fixed_pos(rect.center())
        .pivot(Align2::CENTER_CENTER)
        .show(ctx, |ui| {
            ui.set_opacity(alpha);
            chrome_frame(dark).show(ui, |ui| {
                if icon_button(ui, Icon::Close, "Close (Esc)", false, true).clicked() {
                    app.guarded(ctx, Pending::Quit);
                }
            });
        });
}

fn chrome_alpha(app: &App, ctx: &egui::Context) -> f32 {
    let now = App::now(ctx);
    let canvas = app.view.canvas;
    let near_edge = ctx
        .input(|i| i.pointer.hover_pos())
        .map(|p| p.y > canvas.max.y - 190.0 || p.y < canvas.min.y + 70.0)
        .unwrap_or(false);
    let dialogs = app.show_settings || app.batch.open || app.export.open || app.show_browser || app.confirm.is_some();
    let visible = !app.chrome_hidden
        && (app.doc.is_none()
            || app.mode != Mode::View
            || !app.s.toolbar_autohide
            || now - app.last_activity < app.s.autohide_secs as f64
            || near_edge
            || dialogs
            || ctx.is_pointer_over_egui());
    ctx.animate_bool_with_time(Id::unique("chrome-visible"), visible, 0.25)
}

/// Borderless window: drag the window edges to resize when not maximized.
pub fn edge_resize(app: &App, ctx: &egui::Context) {
    if app.maximized || app.fullscreen || app.screenshot.is_some() {
        return;
    }
    let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    let r = ctx.content_rect();
    let m = 6.0;
    let (l, rt, t, b) = (p.x - r.min.x < m, r.max.x - p.x < m, p.y - r.min.y < m, r.max.y - p.y < m);
    use egui::ResizeDirection as D;
    let dir = match (l, rt, t, b) {
        (true, _, true, _) => D::NorthWest,
        (_, true, true, _) => D::NorthEast,
        (true, _, _, true) => D::SouthWest,
        (_, true, _, true) => D::SouthEast,
        (true, _, _, _) => D::West,
        (_, true, _, _) => D::East,
        (_, _, true, _) => D::North,
        (_, _, _, true) => D::South,
        _ => return,
    };
    let cursor = match dir {
        D::NorthWest | D::SouthEast => egui::CursorIcon::ResizeNwSe,
        D::NorthEast | D::SouthWest => egui::CursorIcon::ResizeNeSw,
        D::West | D::East => egui::CursorIcon::ResizeHorizontal,
        _ => egui::CursorIcon::ResizeVertical,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
    }
}

/// Top margin that makes a right-hand side panel start below the window
/// controls (the quick menu at the top right).
pub fn panel_top_margin(app: &App, ctx: &egui::Context) -> egui::Margin {
    let top = (app.winctl_bottom - ctx.content_rect().min.y + 8.0).clamp(0.0, 120.0);
    egui::Margin { left: 0, right: 0, top: top as i8, bottom: 0 }
}

/// Small gap at the top of a side panel (the panel itself already starts below the window controls).
pub fn below_window_controls(_app: &App, ui: &mut egui::Ui) {
    ui.add_space(2.0);
}

/// Area for dialog windows: below the window controls.
pub fn dialog_area(ctx: &egui::Context) -> Rect {
    let r = ctx.content_rect();
    Rect::from_min_max(pos2(r.min.x + 10.0, r.min.y + 66.0), pos2(r.max.x - 10.0, r.max.y - 10.0))
}

fn big_dialog_open(app: &App) -> bool {
    app.show_settings || app.batch.open || app.export.open || app.show_browser || app.show_help || app.show_about || app.dups.open
}

pub fn overlays(app: &mut App, ctx: &egui::Context) {
    let alpha = chrome_alpha(app, ctx);
    let viewer_alpha = if big_dialog_open(app) { 0.0 } else { alpha };
    let canvas = app.view.canvas;
    let dark = app.dark();
    let pal = icons::palette(dark);
    let full = ctx.content_rect();

    if app.winctl_bottom <= 0.0 {
        app.winctl_bottom = full.min.y + 54.0;
    }
    if alpha > 0.01 {
        // Window controls (top-right of the window).
        let winctl = egui::Area::new(Id::unique("winctl"))
            .order(Order::Middle)
            .fixed_pos(pos2(full.max.x - 10.0, full.min.y + 10.0))
            .pivot(Align2::RIGHT_TOP)
            .show(ctx, |ui| {
                ui.set_opacity(alpha);
                chrome_frame(dark).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        // Red Update button, only when a newer version is published.
                        crate::updates::button(app, ui);
                        if icon_button(ui, Icon::Grid, "Image browser (B)", app.show_browser, true).clicked() {
                            app.show_browser = !app.show_browser;
                        }
                        if icon_button(ui, Icon::Batch, "Batch processor (Ctrl+B)", app.batch.open, true).clicked() {
                            app.batch.open = !app.batch.open;
                        }
                        if icon_button(ui, Icon::Camera, "Screenshot (whole desktop, one monitor or an area)", app.shot.menu_open, true).clicked() {
                            crate::screenshot::trigger(app, ctx);
                        }
                        if app.monitors.len() > 1 {
                            let r = icon_button(ui, Icon::Monitor, "Move to another monitor (Ctrl+Shift+M)", false, true);
                            egui::Popup::menu(&r).show(|ui| {
                                let cur = app.current_monitor(ctx);
                                if let Some(i) = monitor_layout_picker(ui, &app.monitors.clone(), cur) {
                                    app.move_to_monitor(ctx, i);
                                    ui.close();
                                }
                                for (i, m) in app.monitors.clone().iter().enumerate() {
                                    if ui.selectable_label(cur == Some(i), m.label(i)).clicked() {
                                        app.move_to_monitor(ctx, i);
                                        ui.close();
                                    }
                                }
                            });
                        }
                        if icon_button(ui, Icon::Settings, "Settings (Ctrl+,)", app.show_settings, true).clicked() {
                            app.show_settings = !app.show_settings;
                        }
                        if icon_button(ui, Icon::Pin, "Always on top", app.s.always_on_top, true).clicked() {
                            app.s.always_on_top = !app.s.always_on_top;
                        }
                        if let Some(n) = crate::instance::number() {
                            instance_badge(ui, n);
                        }
                        ui.add_space(4.0);
                        if icon_button(ui, Icon::Minimize, "Minimize", false, true).clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                        let (ic, tip) = if app.fullscreen {
                            (Icon::Restore, "Exit fullscreen (F)")
                        } else if app.maximized {
                            (Icon::Restore, "Restore window size")
                        } else {
                            (Icon::Maximize, "Maximize")
                        };
                        if icon_button(ui, ic, tip, false, true).clicked() {
                            if app.fullscreen {
                                app.toggle_fullscreen(ctx);
                            } else {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!app.maximized));
                            }
                        }
                        let close = icon_button(ui, Icon::Close, "Close (Esc)", false, true);
                        app.close_btn_rect = Some(close.rect);
                        if close.clicked() {
                            app.guarded(ctx, Pending::Quit);
                        }
                    });
                });
            });
        app.winctl_bottom = winctl.response.rect.max.y;

        // Mode switch (top centre of the canvas).
        if app.doc.is_some() && (viewer_alpha > 0.01 || (app.dups.open && alpha > 0.01)) {
            egui::Area::new(Id::unique("modes"))
                .order(Order::Middle)
                .fixed_pos(pos2(full.center().x, full.min.y + 10.0))
                .pivot(Align2::CENTER_TOP)
                .show(ctx, |ui| {
                    ui.set_opacity(alpha);
                    chrome_frame(dark).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for (m, label, icon) in [(Mode::View, "View", Icon::Viewer), (Mode::Annotate, "Edit", Icon::Annotate), (Mode::Resize, "Resize", Icon::Resize)] {
                                if mode_tab(ui, icon, &tr(label), app.mode == m && !app.dups.open).clicked() {
                                    app.dups.open = false;
                                    if app.mode != m {
                                        app.commit_text_edit();
                                        app.mode = m;
                                        app.pending_fit = app.view.fit;
                                        if m == Mode::Resize {
                                            app.resize.on_doc_changed(app.doc.as_deref(), &app.s);
                                        }
                                    }
                                }
                            }
                            if mode_tab(ui, Icon::Duplicate, &tr("Find"), app.dups.open).on_hover_text("Find duplicate files (Ctrl+F)").clicked() {
                                app.do_action(ctx, Action::Find);
                            }
                        });
                    });
                });
        }

        // Information overlay (top-left).
        if app.s.show_info && viewer_alpha > 0.01 && (app.doc.is_some() || app.loading.is_some()) {
            info_overlay(app, ctx, alpha, full);
        }

        // Bottom toolbar + thumbnail strip.
        app.bottom_chrome_top = canvas.max.y - 12.0;
        if viewer_alpha > 0.01 && (app.doc.is_some() || app.load_error.is_some() || app.loading.is_some()) {
            let mut bottom = canvas.max.y - 12.0;
            let cx = steady_center_x(app, ctx, 330.0);
            let tb = egui::Area::new(Id::unique("toolbar"))
                .order(Order::Middle)
                .fixed_pos(pos2(cx, bottom))
                .pivot(Align2::CENTER_BOTTOM)
                .show(ctx, |ui| {
                    ui.set_opacity(alpha);
                    chrome_frame(dark).show(ui, |ui| toolbar(app, ui, ctx));
                });
            app.bottom_chrome_top = tb.response.rect.min.y;
            bottom -= 62.0;
            if app.s.show_thumbstrip && app.folder.len() > 1 {
                // The strip (and its frame) stays in the middle of the monitor; side
                // panels only make it narrower.
                let mut sx = full.center().x;
                let mut half = (sx - canvas.min.x).min(canvas.max.x - sx) - 20.0;
                if half < 120.0 {
                    sx = canvas.center().x;
                    half = canvas.width() / 2.0 - 20.0;
                }
                thumbstrip(app, ctx, alpha, Rect::from_min_max(pos2(sx - half, bottom - STRIP_H), pos2(sx + half, bottom)));
                app.bottom_chrome_top = app.bottom_chrome_top.min(bottom - STRIP_H);
            }
        }
    }

    // Close X for the hidden interface (near the top-right corner only).
    hidden_close(app, ctx, full);

    // Toasts and running tasks (always visible): bottom-left, bottom edge at the
    // bottom toolbar's outer margin, stacking upward; same place when the toolbar is hidden.
    let now = App::now(ctx);
    app.toasts.retain(|t| t.until > now);
    let mut y = canvas.max.y - 12.0;
    let tasks: Vec<String> = app.tasks.iter().map(|t| t.label.clone()).collect();
    let mut reveal_click: Option<std::path::PathBuf> = None;
    let mut dismiss: Option<usize> = None;
    for (i, label) in tasks.iter().map(|l| (usize::MAX, l.clone())).chain(app.toasts.iter().enumerate().map(|(i, t)| (i, t.text.clone()))).collect::<Vec<_>>() {
        let is_task = i == usize::MAX;
        // Notices let clicks through to the picture below, unless they offer a link.
        let has_link = !is_task && app.toasts.get(i).map(|t| t.reveal.is_some()).unwrap_or(false);
        let area = egui::Area::new(Id::unique(("toast", i, label.clone())))
            .order(Order::Tooltip)
            .interactable(has_link)
            .fixed_pos(pos2(canvas.min.x + 12.0, y))
            .pivot(Align2::LEFT_BOTTOM)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(if dark { Color32::from_rgb(44, 46, 52) } else { Color32::from_rgb(255, 255, 255) })
                    .stroke(Stroke::new(1.0, pal.chrome_border))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(egui::Margin::symmetric(14, 9))
                    .shadow(egui::epaint::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(80) })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if is_task {
                                ui.add(egui::Spinner::new().size(14.0));
                            } else {
                                icons::paint(ui.painter(), Rect::from_min_size(ui.cursor().min, vec2(16.0, 16.0)), Icon::Check, pal.accent);
                                ui.add_space(20.0);
                            }
                            ui.label(egui::RichText::new(&label).color(pal.text));
                            if !is_task {
                                if let Some(p) = app.toasts.get(i).and_then(|t| t.reveal.clone()) {
                                    if ui.link("Show in folder").clicked() {
                                        reveal_click = Some(p);
                                        dismiss = Some(i);
                                    }
                                }
                            }
                        });
                    });
            });
        y = area.response.rect.min.y - 8.0;
    }
    if let Some(p) = reveal_click {
        crate::explorer::show_in_explorer(&p);
    }
    if let Some(i) = dismiss {
        if i < app.toasts.len() {
            app.toasts.remove(i);
        }
    }

    if app.drop_hover {
        let p = ctx.layer_painter(egui::LayerId::new(Order::Foreground, Id::unique("drop")));
        let r = full.shrink(16.0);
        p.rect(r, CornerRadius::same(16), pal.accent.gamma_multiply(0.12), Stroke::new(2.0, pal.accent), StrokeKind::Inside);
        let text = if app.batch.open { "Drop files or folders to add them to the batch queue" } else { "Drop a picture, project or folder to open it" };
        p.text(r.center(), Align2::CENTER_CENTER, text, icons::semibold(20.0), pal.text);
    }
}

/// Horizontal centre for the top mode switch, the bottom toolbar and the
/// thumbnail strip: the middle of the window (monitor), so they never move when
/// side panels (Photo, Objects, Resize...) open. Only when a panel would cover
/// a bar `half_w` wide there does it fall back to the middle of the free area.
pub fn steady_center_x(app: &App, ctx: &egui::Context, half_w: f32) -> f32 {
    let full = ctx.content_rect();
    let c = app.view.canvas;
    let cx = full.center().x;
    if cx - half_w >= c.min.x - 1.0 && cx + half_w <= c.max.x + 1.0 { cx } else { c.center().x }
}

/// The monitors drawn as Windows arranges them (Settings › Display): each one at
/// its real position and proportions, numbered, the main one marked, the one
/// holding this window highlighted. Click one to move the window there.
pub fn monitor_layout_picker(ui: &mut egui::Ui, mons: &[crate::winsys::Monitor], current: Option<usize>) -> Option<usize> {
    if mons.is_empty() {
        return None;
    }
    let pal = icons::palette(ui.visuals().dark_mode);
    let x0 = mons.iter().map(|m| m.x).min().unwrap_or(0) as f32;
    let y0 = mons.iter().map(|m| m.y).min().unwrap_or(0) as f32;
    let x1 = mons.iter().map(|m| m.x + m.w).max().unwrap_or(1) as f32;
    let y1 = mons.iter().map(|m| m.y + m.h).max().unwrap_or(1) as f32;
    let (vw, vh) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
    let max = vec2(300.0, 150.0);
    let k = (max.x / vw).min(max.y / vh);
    let size = vec2(vw * k, vh * k) + vec2(16.0, 16.0);
    ui.label(egui::RichText::new("Choose a monitor (as arranged in Windows)").size(11.5).color(pal.text_dim));
    let (area, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let mut chosen = None;
    for (i, m) in mons.iter().enumerate() {
        let r = Rect::from_min_size(
            area.min + vec2(8.0 + (m.x as f32 - x0) * k, 8.0 + (m.y as f32 - y0) * k),
            vec2(m.w as f32 * k, m.h as f32 * k),
        )
        .shrink(2.0);
        let resp = ui.interact(r, ui.scope_id().with(("mon-pick", i)), egui::Sense::click());
        let is_cur = current == Some(i);
        let fill = if is_cur {
            pal.accent
        } else if resp.hovered() {
            pal.accent.gamma_multiply(0.45)
        } else {
            pal.hover
        };
        let p = ui.painter();
        p.rect(r, CornerRadius::same(4), fill, Stroke::new(1.0, pal.chrome_border), StrokeKind::Inside);
        // Taskbar side: the part of the monitor outside its work area.
        let wa = Rect::from_min_size(
            area.min + vec2(8.0 + (m.wx as f32 - x0) * k, 8.0 + (m.wy as f32 - y0) * k),
            vec2(m.ww as f32 * k, m.wh as f32 * k),
        );
        for band in [
            Rect::from_min_max(r.min, pos2(r.max.x, wa.min.y)),
            Rect::from_min_max(pos2(r.min.x, wa.max.y), r.max),
            Rect::from_min_max(r.min, pos2(wa.min.x, r.max.y)),
            Rect::from_min_max(pos2(wa.max.x, r.min.y), r.max),
        ] {
            let b = band.intersect(r);
            if b.is_positive() && b.width() > 0.5 && b.height() > 0.5 {
                p.rect_filled(b, 0.0, Color32::from_black_alpha(90));
            }
        }
        let tc = if is_cur { pal.accent_text } else { pal.text };
        p.text(r.center() - vec2(0.0, if m.primary { 6.0 } else { 0.0 }), Align2::CENTER_CENTER, format!("{}", i + 1), icons::semibold((r.height() * 0.38).clamp(12.0, 30.0)), tc);
        if m.primary {
            p.text(pos2(r.center().x, r.max.y - 9.0), Align2::CENTER_CENTER, "main", egui::FontId::proportional(10.0), tc);
        }
        let resp = resp.on_hover_text(format!("{}{}", m.label(i), if is_cur { " · this window is here" } else { "" }));
        if resp.clicked() && !is_cur {
            chosen = Some(i);
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }
    ui.separator();
    chosen
}

fn mode_tab(ui: &mut egui::Ui, icon: Icon, label: &str, selected: bool) -> egui::Response {
    let pal = icons::palette(ui.visuals().dark_mode);
    let galley = ui.painter().layout_no_wrap(label.to_string(), egui::FontId::proportional(14.0), pal.text);
    let size = vec2(galley.size().x + 44.0, 32.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, CornerRadius::same(8), pal.accent);
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(8), pal.hover);
    }
    let c = if selected { pal.accent_text } else { pal.text };
    icons::paint(p, Rect::from_center_size(pos2(rect.min.x + 18.0, rect.center().y), vec2(17.0, 17.0)), icon, c);
    p.galley(pos2(rect.min.x + 32.0, rect.center().y - galley.size().y / 2.0), galley, c);
    resp
}

fn info_overlay(app: &App, ctx: &egui::Context, alpha: f32, full: Rect) {
    let dark = app.dark();
    let pal = icons::palette(dark);
    egui::Area::new(Id::unique("info"))
        .order(Order::Middle)
        .fixed_pos(pos2(full.min.x + 12.0, full.min.y + 10.0))
        .interactable(false)
        .show(ctx, |ui| {
            ui.set_opacity(alpha);
            // The same two compact lines in View, Edit and Resize.
            egui::Frame::new()
                .fill(pal.chrome.gamma_multiply(0.85))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(9, 4))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.set_max_width(360.0);
                    let name = app
                        .current
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().to_string())
                        .or(app.doc.as_ref().map(|d| d.title()))
                        .unwrap_or_default();
                    let mut short: String = name.chars().take(40).collect();
                    if name.chars().count() > 40 {
                        short.push('…');
                    }
                    let dirty = app.has_unsaved();
                    ui.add(egui::Label::new(egui::RichText::new(format!("{short}{}", if dirty { "  •" } else { "" })).font(icons::semibold(12.5)).color(pal.text)).truncate());
                    let line = if let Some(d) = &app.doc {
                        let zoom = app.view.zoom * ctx.pixels_per_point() * 100.0;
                        let fmt = if d.is_project() { format!("PVP·{}", d.format) } else { d.format.clone() };
                        let mut line = format!("{}×{} · {} · {} · {:.0}%", d.display.width(), d.display.height(), fmt, imaging::human_size(d.file_size), zoom);
                        if let Some(i) = app.index() {
                            line.push_str(&format!(" · {}/{}", i + 1, app.folder.len()));
                        }
                        if d.frame_count > 1 {
                            line.push_str(&format!(" · frame {}/{}", d.frame + 1, d.frame_count));
                        }
                        if !d.annotations.is_empty() {
                            line.push_str(&format!(" · {} obj", d.annotations.len()));
                        }
                        line
                    } else {
                        "Loading…".to_string()
                    };
                    ui.add(egui::Label::new(egui::RichText::new(line).size(11.0).color(pal.text_dim)).truncate());
                });
        });
}
fn toolbar(app: &mut App, ui: &mut egui::Ui, ctx: &egui::Context) {
    let has = app.doc.is_some();
    let many = app.folder.len() > 1;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if icon_button(ui, Icon::ChevronLeft, "Previous image (←)", false, many).clicked() {
            app.do_action(ctx, Action::Prev);
        }
        if icon_button(ui, Icon::ChevronRight, "Next image (→)", false, many).clicked() {
            app.do_action(ctx, Action::Next);
        }
        sep(ui);
        if icon_button(ui, Icon::ZoomOut, "Zoom out (-)", false, has).clicked() {
            app.do_action(ctx, Action::ZoomOut);
        }
        // Spherical view: the field of view instead of the flat zoom.
        let pct = match app.sphere.as_ref().filter(|_| crate::sphere::active(app)) {
            Some(sv) => format!("{:.0}°", sv.fov),
            None => format!("{:.0}%", app.view.zoom * ctx.pixels_per_point() * 100.0),
        };
        let r = ui.add_enabled(has, egui::Button::new(egui::RichText::new(pct).size(12.5)).frame(false).min_size(vec2(48.0, 30.0)));
        if r.on_hover_text("Click: 100%  ·  0: fit").clicked() {
            app.do_action(ctx, Action::Actual);
        }
        if icon_button(ui, Icon::ZoomIn, "Zoom in (+)", false, has).clicked() {
            app.do_action(ctx, Action::ZoomIn);
        }
        if icon_button(ui, Icon::Fit, "Fit to window (0)", app.view.fit, has).clicked() {
            app.do_action(ctx, Action::Fit);
        }
        sep(ui);
        if icon_button(ui, Icon::RotateCcw, "Rotate counterclockwise (Shift+R)", false, has).clicked() {
            app.do_action(ctx, Action::RotateCcw);
        }
        if icon_button(ui, Icon::RotateCw, "Rotate clockwise (R)", false, has).clicked() {
            app.do_action(ctx, Action::RotateCw);
        }
        let (cu, cr) = (app.can_undo(), app.can_redo());
        if icon_button(ui, Icon::Undo, "Undo (Ctrl+Z)", false, cu).clicked() {
            app.do_action(ctx, Action::Undo);
        }
        if icon_button(ui, Icon::Redo, "Redo (Ctrl+Y)", false, cr).clicked() {
            app.do_action(ctx, Action::Redo);
        }
        sep(ui);
        // Edit and Resize are reached from the mode switch at the top (E, Ctrl+R).
        if icon_button(ui, Icon::Export, "Export (Ctrl+E)", false, has).clicked() {
            app.do_action(ctx, Action::Export);
        }
        if icon_button(ui, Icon::Printer, "Print (Ctrl+Shift+P)", false, has).clicked() {
            app.do_action(ctx, Action::Print);
        }
        if icon_button(ui, Icon::Save, "Save project (Ctrl+S)", false, has).clicked() {
            app.do_action(ctx, Action::Save);
        }
        if icon_button(ui, Icon::Fullscreen, "Fullscreen (F / double-click)", app.fullscreen, true).clicked() {
            app.do_action(ctx, Action::Fullscreen);
        }
        sep(ui);
        let more = icon_button(ui, Icon::More, "More options", false, true);
        egui::Popup::menu(&more).show(|ui| {
            ui.set_min_width(240.0);
            more_menu(app, ui, ctx);
        });
    });
}

fn sep(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(9.0, 30.0), egui::Sense::hover());
    let c = ui.visuals().widgets.noninteractive.bg_stroke.color;
    ui.painter().vline(r.center().x, r.y_range().shrink(6.0), Stroke::new(1.0, c));
}

/// Largest carousel growth (the picture in the centre frame): +50 %.
const CAROUSEL_GROW: f32 = 0.5;

/// Carousel growth of a thumbnail at distance `d` (in pictures) from the centre
/// frame: up to 1.5 in the frame, easing smoothly back to 1.0 on both sides.
/// `boost` (0..1) fades the whole effect out when the strip rests.
fn carousel_scale(d: f32, boost: f32) -> f32 {
    1.0 + CAROUSEL_GROW * boost * (-(d * d) / CAROUSEL_SPREAD).exp()
}

const CAROUSEL_SPREAD: f32 = 2.2;
const THUMB_W: f32 = 72.0;
const THUMB_H: f32 = 58.0;
const THUMB_GAP: f32 = 8.0;
/// Height of the carousel strip (frame included).
pub const STRIP_H: f32 = THUMB_H * (1.0 + CAROUSEL_GROW) + 22.0;

/// Error function (Abramowitz-Stegun 7.1.26, |error| < 1.5e-7).
fn erf(x: f32) -> f32 {
    let s = x.signum();
    let x = x.abs() as f64;
    let t = 1.0 / (1.0 + 0.3275911 * x);
    let y = 1.0 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * (-x * x).exp();
    s * y as f32
}

/// Distance from the centre to the middle of a thumbnail `d` pictures away: the
/// sum of the (growing) widths in between, so neighbours never overlap.
fn carousel_offset(d: f32, boost: f32) -> f32 {
    let a = CAROUSEL_SPREAD;
    let t = d.abs();
    let grow = CAROUSEL_GROW * boost * THUMB_W * (std::f32::consts::PI * a).sqrt() / 2.0 * erf(t / a.sqrt());
    d.signum() * ((THUMB_W + THUMB_GAP) * t + grow)
}

/// Thumbnail strip as a carousel: the frame stays still in the middle of the
/// monitor and the pictures slide through it; the one inside is 30 % larger
/// and its neighbours shrink back smoothly. Wheel = previous / next picture.
fn thumbstrip(app: &mut App, ctx: &egui::Context, alpha: f32, rect: Rect) {
    let dark = app.dark();
    let pal = icons::palette(dark);
    let Some(cur) = app.index() else { return };
    let n = app.folder.len();
    // Slide smoothly towards the current picture (long jumps start close by).
    let target = cur as f32;
    if !app.strip_pos.is_finite() {
        app.strip_pos = target;
    }
    // While the strip is held, the finger/mouse sets the position: no easing.
    if app.strip_drag.is_none() {
        let diff = target - app.strip_pos;
        if diff.abs() > 3.0 {
            app.strip_pos = target - diff.signum() * 3.0;
        }
        // Quick and smooth: most of the way in about a tenth of a second, measured
        // on the real frame time (stable_dt lags behind after an idle pause).
        let dt = ctx.input(|i| i.unstable_dt).clamp(0.001, 1.0 / 30.0);
        app.strip_pos += (target - app.strip_pos) * (1.0 - (-dt * 22.0).exp());
        if (target - app.strip_pos).abs() < 0.003 {
            app.strip_pos = target;
        } else {
            ctx.request_repaint();
        }
    }
    let pos = app.strip_pos;
    // The growth fades out 5 s after the last change of picture (or turn of the
    // wheel / hover on the strip) and comes back at the next one.
    let now = App::now(ctx);
    if app.strip_last != Some(cur) {
        app.strip_last = Some(cur);
        app.strip_active_at = now;
    }
    if app.strip_menu.is_some() {
        app.strip_active_at = now;
    }
    let resting = now - app.strip_active_at > 5.0;
    let boost = ctx.animate_value_with_time(Id::unique("carousel-boost"), if resting { 0.0 } else { 1.0 }, 0.35);
    if !resting {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64((5.05 - (now - app.strip_active_at)).max(0.05)));
    }

    let mut clicked: Option<usize> = None;
    let mut as_slide: Option<std::path::PathBuf> = None;
    let mut as_sphere: Option<(std::path::PathBuf, crate::sphere::Span)> = None;
    let cx = rect.center().x;
    let big = 1.0 + CAROUSEL_GROW;
    let width = rect.width().min(carousel_offset(n as f32, 1.0) * 2.0 + THUMB_W * big + 40.0).max(THUMB_W * big + 40.0);
    let strip = Rect::from_center_size(pos2(cx, rect.max.y - STRIP_H / 2.0), vec2(width, STRIP_H));
    egui::Area::new(Id::unique("thumbstrip"))
        .order(Order::Middle)
        .fixed_pos(strip.min)
        .show(ctx, |ui| {
            ui.set_opacity(alpha);
            let (bg, bg_resp) = ui.allocate_exact_size(strip.size(), egui::Sense::hover());
            // Dragging the whole strip slides it under the finger/mouse; a press
            // without movement still counts as a click on the thumbnail under it.
            let drag = ui.interact(bg, Id::unique("strip-drag"), egui::Sense::drag());
            if drag.drag_started() {
                app.strip_drag = Some(app.strip_pos);
            }
            if drag.dragged() {
                if let Some(start) = app.strip_drag {
                    let total_dx = drag.total_drag_delta().map(|d| d.x).unwrap_or(0.0);
                    let spacing = carousel_offset(1.0, boost);
                    app.strip_pos = (start - total_dx / spacing).clamp(0.0, (n - 1) as f32);
                    app.strip_active_at = now;
                    ctx.request_repaint();
                }
            }
            if drag.drag_stopped() {
                let j = app.strip_pos.round() as usize;
                app.strip_drag = None;
                if j != cur {
                    clicked = Some(j);
                }
            }
            let p = ui.painter().clone();
            // Lighter, more see-through background than the other bars.
            let fr = chrome_frame(dark);
            p.rect_filled(bg, fr.corner_radius, pal.chrome.gamma_multiply(0.42));
            let inner = bg.shrink2(vec2(8.0, 4.0));
            let clip = p.with_clip_rect(inner);
            let cy = inner.center().y;
            // Pictures, farthest first so the larger centre one is drawn last.
            let reach = (0..=n.min(400)).find(|k| carousel_offset(*k as f32, boost) > inner.width() / 2.0 + THUMB_W).unwrap_or(n) as isize + 1;
            let first = ((pos.floor() as isize) - reach).max(0) as usize;
            let last = ((pos.ceil() as isize) + reach).min(n as isize - 1).max(0) as usize;
            let mut order: Vec<usize> = (first..=last).collect();
            order.sort_by(|a, b| (*b as f32 - pos).abs().total_cmp(&(*a as f32 - pos).abs()));
            let hover = ctx.input(|i| i.pointer.hover_pos());
            let mut hovered_item: Option<usize> = None;
            for &i in &order {
                let d = i as f32 - pos;
                let k = carousel_scale(d, boost);
                let r = Rect::from_center_size(pos2(cx + carousel_offset(d, boost), cy), vec2(THUMB_W * k, THUMB_H * k));
                if r.max.x < inner.min.x || r.min.x > inner.max.x {
                    continue;
                }
                let Some(e) = app.folder.get(i) else { continue };
                let path = e.path.clone();
                // Fade towards the ends of the strip.
                let edge = ((inner.width() / 2.0 - (r.center().x - cx).abs()) / 60.0).clamp(0.0, 1.0);
                let near = (1.0 - d.abs() / 3.0).clamp(0.0, 1.0);
                let shade = (150.0 + 105.0 * near) as u8;
                let tint = Color32::from_gray(shade).gamma_multiply(0.25 + 0.75 * edge);
                // Where the picture itself is drawn (the 180°/360° label sits on its corner).
                let mut pic = r.shrink(4.0);
                if let Some((tex, size)) = app.thumbs.get(&path) {
                    let s = vec2(size[0] as f32, size[1] as f32);
                    let kk = (r.width() / s.x).min(r.height() / s.y);
                    let ir = Rect::from_center_size(r.center(), s * kk);
                    pic = ir;
                    clip.image(tex.id(), ir, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), tint);
                } else if app.thumbs.failed(&path) {
                    clip.rect_filled(r.shrink(6.0), CornerRadius::same(4), Color32::from_rgb(70, 40, 42).gamma_multiply(0.25 + 0.75 * edge));
                    icons::paint(&clip, Rect::from_center_size(r.center(), vec2(18.0, 18.0)), Icon::Close, Color32::from_rgb(235, 110, 100));
                } else {
                    clip.rect_filled(r.shrink(6.0), CornerRadius::same(4), Color32::from_gray(60).gamma_multiply(0.25 + 0.75 * edge));
                    let ic = if imaging::is_project_path(&path) { Icon::Project } else { Icon::Image };
                    icons::paint(&clip, Rect::from_center_size(r.center(), vec2(20.0, 20.0)), ic, Color32::from_gray(150));
                }
                if imaging::is_project_path(&path) {
                    clip.text(r.right_bottom() - vec2(3.0, 2.0), Align2::RIGHT_BOTTOM, "PVP", egui::FontId::proportional(9.0), icons::ACCENT);
                }
                // 180° / 360° pictures: a small label in the top-right corner.
                if let Some(span) = app.sphere_kinds.get(ctx, &path) {
                    let g = clip.layout_no_wrap(span.name().to_string(), icons::semibold(9.5), Color32::WHITE);
                    let tr = pic.right_top() + vec2(-2.0, 2.0);
                    let br = Rect::from_min_max(pos2(tr.x - g.size().x - 8.0, tr.y), pos2(tr.x, tr.y + g.size().y + 2.0));
                    clip.rect_filled(br, CornerRadius::same(4), icons::ACCENT.gamma_multiply(0.25 + 0.75 * edge));
                    clip.galley(br.min + vec2(4.0, 1.0), g, Color32::WHITE);
                }
                if hover.map(|h| r.intersect(inner).contains(h)).unwrap_or(false) {
                    // Nearer pictures are drawn later and win.
                    hovered_item = Some(i);
                }
            }
            // The fixed frame in the middle.
            let fk = 1.0 + CAROUSEL_GROW * boost;
            let frame = Rect::from_center_size(pos2(cx, cy), vec2(THUMB_W * fk + 6.0, THUMB_H * fk + 6.0));
            p.rect_stroke(frame, CornerRadius::same(6), Stroke::new(2.5, icons::ACCENT), StrokeKind::Inside);

            if let Some(i) = hovered_item {
                let d = i as f32 - pos;
                let k = carousel_scale(d, boost);
                let r = Rect::from_center_size(pos2(cx + carousel_offset(d, boost), cy), vec2(THUMB_W * k, THUMB_H * k)).intersect(inner);
                let resp = ui.interact(r, Id::unique(("strip-item", i)), egui::Sense::click());
                let name = app.folder.get(i).map(|e| e.name.clone()).unwrap_or_default();
                if i != cur {
                    p.rect_stroke(r, CornerRadius::same(4), Stroke::new(1.0, Color32::from_white_alpha(120)), StrokeKind::Inside);
                }
                if resp.secondary_clicked() {
                    // The menu lives on its own (not on the thumbnail under the mouse),
                    // so it stays open while the mouse moves onto it.
                    let at = resp.interact_pointer_pos().unwrap_or(r.center());
                    app.strip_menu = Some((i, at, ctx.cumulative_frame_nr()));
                } else if app.strip_menu.is_none() {
                    let resp = resp.on_hover_text(name);
                    if resp.clicked() {
                        clicked = Some(i);
                    }
                }
            }
            // Mouse wheel over the strip turns the carousel (previous / next
            // picture): every wheel notch at once, from the raw wheel events
            // (the smoothed scrolling would arrive late and spread out).
            if bg_resp.contains_pointer() && app.strip_menu.is_none() {
                if ctx.input(|i| i.pointer.delta() != Vec2::ZERO) {
                    app.strip_active_at = now;
                }
                let raw: f32 = ctx.input(|i| {
                    i.events
                        .iter()
                        .map(|e| match e {
                            egui::Event::MouseWheel { unit, delta, .. } => {
                                let d = delta.y + delta.x;
                                match unit {
                                    egui::MouseWheelUnit::Point => d,
                                    egui::MouseWheelUnit::Line => d * 40.0,
                                    egui::MouseWheelUnit::Page => d * 400.0,
                                }
                            }
                            _ => 0.0,
                        })
                        .sum()
                });
                ctx.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
                app.strip_wheel += raw;
                let steps = (app.strip_wheel / 40.0).trunc() as isize;
                if steps != 0 {
                    app.strip_wheel -= steps as f32 * 40.0;
                    let j = (cur as isize - steps).clamp(0, n as isize - 1);
                    if j as usize != cur {
                        clicked = Some(j as usize);
                    }
                }
            } else {
                app.strip_wheel = 0.0;
            }
        });
    // Right-click menu of a thumbnail.
    if let Some((i, at, opened)) = app.strip_menu {
        let path = app.folder.get(i).map(|e| e.path.clone());
        let mut close = path.is_none() || alpha < 0.05 || ctx.input(|inp| inp.key_pressed(egui::Key::Escape));
        let menu = egui::Area::new(Id::unique("strip-menu"))
            .order(Order::Foreground)
            .fixed_pos(at)
            .pivot(Align2::LEFT_BOTTOM)
            .constrain(true)
            .show(ctx, |ui| {
                egui::Frame::menu(ui.style()).show(ui, |ui| {
                    ui.set_min_width(190.0);
                    if let Some(name) = app.folder.get(i).map(|e| e.name.clone()) {
                        ui.label(egui::RichText::new(name).size(11.5).weak());
                    }
                    // Spherical view, offered only for pictures recognised as 180° or 360°.
                    if let Some((p, span)) = path.clone().and_then(|p| app.sphere_kinds.known(&p).map(|s| (p, s))) {
                        let (text, tip) = match span {
                            crate::sphere::Span::Full360 => ("Spherical view 360°", "Panorama that goes all the way round"),
                            crate::sphere::Span::Half180 => ("Spherical view 180°", "Half-sphere picture (VR180); side-by-side stereo shows the left eye"),
                        };
                        if ui.button(text).on_hover_text(format!("{tip}\nDrag = look around · wheel = zoom · Esc = normal view")).clicked() {
                            as_sphere = Some((p, span));
                            close = true;
                        }
                        ui.separator();
                    }
                    if ui.button("Open as slide window").clicked() {
                        as_slide = path.clone();
                        close = true;
                    }
                });
            });
        // A click anywhere else closes it (not the click that opened it).
        let outside = ctx.input(|inp| inp.pointer.any_pressed() && inp.pointer.interact_pos().map(|p| !menu.response.rect.contains(p)).unwrap_or(false));
        if outside && ctx.cumulative_frame_nr() > opened {
            close = true;
        }
        if close {
            app.strip_menu = None;
        }
    }
    if let Some(i) = clicked {
        if i != cur {
            app.navigate_to(ctx, i);
        }
    }
    if let Some(p) = as_slide {
        app.slides.add(&p, ctx);
    }
    if let Some((p, span)) = as_sphere {
        crate::sphere::open(app, ctx, p, span);
    }
}
/// Menu entries for slide windows and collages.
pub fn slide_menu_items(app: &mut App, ui: &mut egui::Ui, ctx: &egui::Context) {
    if let Some(p) = app.current.clone() {
        if ui.button("Open as slide window (movable, resizable)").clicked() {
            app.slides.add(&p, ctx);
            ui.close();
        }
    }
    if ui.button("Open pictures as slides…").clicked() {
        let _ = ctx;
        crate::slides::pick_slides(app);
        ui.close();
    }
    if !app.slides.list.is_empty() && ui.button("Collage from slides…").clicked() {
        app.slides.collage_open = true;
        ui.close();
    }
}

pub fn more_menu(app: &mut App, ui: &mut egui::Ui, ctx: &egui::Context) {
    let has = app.doc.is_some();
    if ui.button("Open picture or project…   Ctrl+O").clicked() {
        app.do_action(ctx, Action::Open);
        ui.close();
    }
    if ui.button("Open folder…   Ctrl+Shift+O").clicked() {
        app.do_action(ctx, Action::OpenFolder);
        ui.close();
    }
    if ui.button("Open in new window   Ctrl+N").clicked() {
        app.do_action(ctx, Action::NewWindow);
        ui.close();
    }
    slide_menu_items(app, ui, ctx);
    ui.menu_button("Recent files", |ui| {
        let list = app.s.recent_files.clone();
        if list.is_empty() {
            ui.label("(none)");
        }
        for p in list {
            if ui.button(p.file_name().unwrap_or_default().to_string_lossy()).on_hover_text(p.display().to_string()).clicked() {
                app.pending_open = Some(p);
                ui.close();
            }
        }
    });
    ui.menu_button("Recent projects", |ui| {
        let list = app.s.recent_projects.clone();
        if list.is_empty() {
            ui.label("(none)");
        }
        for p in list {
            if ui.button(p.file_name().unwrap_or_default().to_string_lossy()).on_hover_text(p.display().to_string()).clicked() {
                app.pending_open = Some(p);
                ui.close();
            }
        }
    });
    ui.separator();
    if ui.add_enabled(has, egui::Button::new("Save project   Ctrl+S")).clicked() {
        app.do_action(ctx, Action::Save);
        ui.close();
    }
    if ui.add_enabled(has, egui::Button::new("Save project as…   Ctrl+Shift+S")).clicked() {
        app.do_action(ctx, Action::SaveAs);
        ui.close();
    }
    if ui.add_enabled(has, egui::Button::new("Export…   Ctrl+E")).clicked() {
        app.do_action(ctx, Action::Export);
        ui.close();
    }
    if ui.add_enabled(has || !app.folder.is_empty(), egui::Button::new("Print…   Ctrl+Shift+P")).clicked() {
        app.do_action(ctx, Action::Print);
        ui.close();
    }
    if ui.button("Batch processor…   Ctrl+B").clicked() {
        app.batch.open = true;
        ui.close();
    }
    if ui.button("Image browser   B").clicked() {
        app.show_browser = true;
        ui.close();
    }
    if ui.button("Find duplicate files…").clicked() {
        app.dups.open = true;
        if app.dups.opts.folders.is_empty() {
            if let Some(d) = app.folder_dir.clone() {
                app.dups.opts.folders.push(d);
            }
        }
        ui.close();
    }
    ui.separator();
    if let Some(p) = app.current.clone() {
        if ui.button("Show in Explorer").clicked() {
            crate::explorer::show_in_explorer(&p);
            ui.close();
        }
        if ui.button("Copy file path").clicked() {
            ctx.copy_text(p.display().to_string());
            ui.close();
        }
        let fav_dir = p.parent().map(|d| d.to_path_buf());
        if let Some(d) = fav_dir {
            let is_fav = app.s.favorites.contains(&d);
            if ui.button(if is_fav { "Remove folder from favorites" } else { "Add folder to favorites" }).clicked() {
                if is_fav {
                    app.s.favorites.retain(|x| x != &d);
                } else {
                    app.s.favorites.push(d);
                }
                ui.close();
            }
        }
    }
    ui.menu_button("Sort folder by", |ui| {
        use crate::settings::SortMode;
        let mut changed = false;
        for (m, l) in [(SortMode::Name, "Name"), (SortMode::Modified, "Date modified"), (SortMode::Size, "File size"), (SortMode::Type, "Type")] {
            changed |= ui.radio_value(&mut app.s.sort, m, l).changed();
        }
        changed |= ui.checkbox(&mut app.s.sort_desc, "Descending").changed();
        if changed {
            app.refresh_folder_listing();
        }
    });
    ui.separator();
    ui.checkbox(&mut app.s.show_info, "Show information   I");
    if ui.checkbox(&mut app.s.show_thumbstrip, "Show thumbnail strip   T").changed() {
        app.pending_fit = app.view.fit;
    }
    ui.checkbox(&mut app.s.always_on_top, "Always on top");
    if ui.button("Fullscreen   F").clicked() {
        app.toggle_fullscreen(ctx);
        ui.close();
    }
    ui.separator();
    if ui.button("Settings…   Ctrl+,").clicked() {
        app.show_settings = true;
        ui.close();
    }
    if ui.button("Keyboard shortcuts   F1").clicked() {
        app.show_help = true;
        ui.close();
    }
    if ui.button("About NinjaSight Pro").clicked() {
        app.show_about = true;
        ui.close();
    }
    if ui.button("Exit   Esc").clicked() {
        app.guarded(ctx, Pending::Quit);
        ui.close();
    }
}

pub fn context_menu(app: &mut App, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let has = app.doc.is_some();
    ui.set_min_width(230.0);
    if app.folder.len() > 1 {
        if ui.button("Next image   →").clicked() {
            app.do_action(&ctx, Action::Next);
            ui.close();
        }
        if ui.button("Previous image   ←").clicked() {
            app.do_action(&ctx, Action::Prev);
            ui.close();
        }
        ui.separator();
    }
    if has {
        if ui.button("Fit to window   0").clicked() {
            app.fit();
            ui.close();
        }
        if ui.button("Actual size (100%)   1").clicked() {
            app.actual_size(&ctx);
            ui.close();
        }
        if ui.button("Rotate clockwise   R").clicked() {
            app.rotate(&ctx, true);
            ui.close();
        }
        if ui.button("Rotate counterclockwise   Shift+R").clicked() {
            app.rotate(&ctx, false);
            ui.close();
        }
        ui.separator();
        if ui.button(if app.mode == Mode::Annotate { "Leave Edit mode   E" } else { "Edit   E" }).clicked() {
            app.do_action(&ctx, Action::Annotate);
            ui.close();
        }
        if app.mode == Mode::Annotate && !app.selection.is_empty() {
            if ui.button("Duplicate   Ctrl+D").clicked() {
                app.duplicate_selection();
                ui.close();
            }
            if ui.button("Bring to front").clicked() {
                app.reorder(true, true);
                ui.close();
            }
            if ui.button("Send to back").clicked() {
                app.reorder(false, true);
                ui.close();
            }
            if ui.button("Delete   Del").clicked() {
                app.delete_selection();
                ui.close();
            }
        }
        if ui.button("Resize image…   Ctrl+R").clicked() {
            app.mode = Mode::Resize;
            app.resize.on_doc_changed(app.doc.as_deref(), &app.s);
            ui.close();
        }
        if ui.button("Batch resize…   Ctrl+B").clicked() {
            app.open_batch_for_choice();
            ui.close();
        }
        if ui.button("Export…   Ctrl+E").clicked() {
            app.export.open = true;
            ui.close();
        }
        if ui.button("Save project   Ctrl+S").clicked() {
            app.save_project(&ctx, false, None);
            ui.close();
        }
        ui.separator();
    }
    if ui.button("Open…   Ctrl+O").clicked() {
        app.action_open_dialog();
        ui.close();
    }
    if ui.button("Open in new window   Ctrl+N").clicked() {
        app.new_window(app.current.clone());
        ui.close();
    }
    slide_menu_items(app, ui, &ctx);
    ui.separator();
    if let Some(p) = app.current.clone() {
        if ui.button("Show in Explorer").clicked() {
            crate::explorer::show_in_explorer(&p);
            ui.close();
        }
        if ui.button("Copy file path").clicked() {
            ctx.copy_text(p.display().to_string());
            ui.close();
        }
        if app.mode == Mode::View {
            if ui.button(egui::RichText::new("Delete file…   Del").color(Color32::from_rgb(225, 95, 90))).clicked() {
                app.delete_confirm = Some(p.clone());
                ui.close();
            }
        }
    }
    if app.monitors.len() > 1 {
        ui.menu_button("Move to monitor", |ui| {
            let cur = app.current_monitor(&ctx);
            if let Some(i) = monitor_layout_picker(ui, &app.monitors.clone(), cur) {
                app.move_to_monitor(&ctx, i);
                ui.close();
            }
            for (i, m) in app.monitors.clone().iter().enumerate() {
                if ui.selectable_label(cur == Some(i), m.label(i)).clicked() {
                    app.move_to_monitor(&ctx, i);
                    ui.close();
                }
            }
        });
    }
    if ui.button("Screenshot…   Ctrl+Shift+X").clicked() {
        crate::screenshot::trigger(app, &ctx);
        ui.close();
    }
    ui.separator();
    if ui.button(if app.fullscreen { "Exit fullscreen   F" } else { "Fullscreen   F" }).clicked() {
        app.toggle_fullscreen(&ctx);
        ui.close();
    }
    if ui.checkbox(&mut app.s.always_on_top, "Always on top").clicked() {
        ui.close();
    }
    if ui.button("Settings…").clicked() {
        app.show_settings = true;
        ui.close();
    }
    if ui.button("Close   Esc").clicked() {
        app.guarded(&ctx, Pending::Quit);
        ui.close();
    }
}

pub fn _unused(_: Vec2) {}
