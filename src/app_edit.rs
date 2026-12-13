//! Annotation editing operations and the action dispatcher.

use crate::annot::*;
use crate::app::*;
use crate::shortcuts::Action;
use eframe::egui::{self, Pos2, Vec2, ViewportCommand};
use std::collections::HashSet;

impl App {
    /// Coalesces edits on consecutive frames into one undo step.
    pub fn begin_edit(&mut self) {
        if self.last_edit_frame == 0 || self.last_edit_frame + 1 < self.frame_no {
            if let Some(d) = self.doc.as_mut() {
                d.checkpoint();
            }
        }
        self.last_edit_frame = self.frame_no;
        if let Some(d) = self.doc.as_mut() {
            d.dirty = true;
        }
    }

    pub fn selected_mut(&mut self) -> Vec<&mut Annotation> {
        let sel = self.selection.clone();
        match self.doc.as_mut() {
            Some(d) => d.annotations.iter_mut().filter(|a| sel.contains(&a.id)).collect(),
            None => vec![],
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.edit.adj_undo.is_empty() || self.doc.as_ref().map(|d| !d.undo.is_empty()).unwrap_or(false)
    }

    pub fn can_redo(&self) -> bool {
        !self.edit.adj_redo.is_empty() || self.doc.as_ref().map(|d| !d.redo.is_empty()).unwrap_or(false)
    }

    pub fn prune_selection(&mut self) {
        let ids: HashSet<u64> = self.doc.as_ref().map(|d| d.annotations.iter().map(|a| a.id).collect()).unwrap_or_default();
        self.selection.retain(|id| ids.contains(id));
    }

    pub fn delete_selection(&mut self) {
        if self.selection.is_empty() {
            return;
        }
        let sel = self.selection.clone();
        if let Some(d) = self.doc.as_mut() {
            d.checkpoint();
            d.annotations.retain(|a| !sel.contains(&a.id));
            let used: HashSet<u64> = d.annotations.iter().filter_map(|a| a.group).collect();
            d.groups.retain(|g| used.contains(&g.id));
        }
        self.selection.clear();
        self.editing_text = None;
    }

    pub fn duplicate_selection(&mut self) {
        let sel = self.selection.clone();
        let Some(d) = self.doc.as_mut() else { return };
        if sel.is_empty() {
            return;
        }
        d.checkpoint();
        let off = (d.display.width().max(d.display.height()) as f32 / 80.0).max(8.0);
        let mut new_ids = Vec::new();
        let copies: Vec<Annotation> = d.annotations.iter().filter(|a| sel.contains(&a.id)).cloned().collect();
        for mut a in copies {
            a.id = d.alloc_id();
            a.group = None;
            a.translate(P::new(off, off));
            new_ids.push(a.id);
            d.annotations.push(a);
        }
        self.selection = new_ids;
    }

    pub fn copy_selection(&mut self) {
        if let Some(d) = self.doc.as_ref() {
            let picked: Vec<Annotation> = d.annotations.iter().filter(|a| self.selection.contains(&a.id)).cloned().collect();
            if !picked.is_empty() {
                self.clipboard = picked;
                self.paste_in_place = false;
            }
        }
    }

    /// Ctrl+V with text from another program: a text note in the middle of the view.
    pub fn paste_text_note(&mut self, text: &str) {
        let st = self.creation_style(Tool::Text);
        let k = self.unit();
        let c = crate::canvas::to_image(self, self.view.canvas.center());
        let Some(d) = self.doc.as_mut() else { return };
        let w = 260.0 * k;
        let lines = text.lines().count().max(1) as f32;
        let h = st.font_size * 1.4 * lines + st.padding * 2.0;
        d.checkpoint();
        let id = d.alloc_id();
        let mut a = Annotation::new(id, Shape::Text { rect: R { x: c.x - w / 2.0, y: c.y - h / 2.0, w, h }, text: text.to_string() }, st);
        if let Some(hh) = crate::render::text_content_height(&a) {
            if let Shape::Text { rect, .. } = &mut a.shape {
                rect.h = rect.h.max(hh);
            }
        }
        d.annotations.push(a);
        self.selection = vec![id];
    }

    /// Ctrl+X: copies the selected objects, then removes them (undo available).
    pub fn cut_selection(&mut self) {
        if self.selection.is_empty() {
            return;
        }
        self.copy_selection();
        // The first paste after a cut puts the objects back where they were.
        self.paste_in_place = true;
        self.delete_selection();
    }

    pub fn paste(&mut self) {
        let Some(d) = self.doc.as_mut() else { return };
        if self.clipboard.is_empty() {
            return;
        }
        d.checkpoint();
        let off = if std::mem::take(&mut self.paste_in_place) { 0.0 } else { (d.display.width().max(d.display.height()) as f32 / 80.0).max(8.0) };
        let mut ids = Vec::new();
        for mut a in self.clipboard.clone() {
            a.id = d.alloc_id();
            a.group = None;
            a.translate(P::new(off, off));
            ids.push(a.id);
            d.annotations.push(a);
        }
        self.selection = ids;
    }

    pub fn reorder(&mut self, forward: bool, to_end: bool) {
        let sel = self.selection.clone();
        let Some(d) = self.doc.as_mut() else { return };
        if sel.is_empty() {
            return;
        }
        d.checkpoint();
        let v = &mut d.annotations;
        if to_end {
            let (mut picked, rest): (Vec<_>, Vec<_>) = v.drain(..).partition(|a| sel.contains(&a.id));
            if forward {
                *v = rest;
                v.append(&mut picked);
            } else {
                picked.extend(rest);
                *v = picked;
            }
            return;
        }
        if forward {
            for i in (0..v.len().saturating_sub(1)).rev() {
                if sel.contains(&v[i].id) && !sel.contains(&v[i + 1].id) {
                    v.swap(i, i + 1);
                }
            }
        } else {
            for i in 1..v.len() {
                if sel.contains(&v[i].id) && !sel.contains(&v[i - 1].id) {
                    v.swap(i, i - 1);
                }
            }
        }
    }

    pub fn group_selection(&mut self) {
        let sel = self.selection.clone();
        let Some(d) = self.doc.as_mut() else { return };
        if sel.len() < 2 {
            return;
        }
        d.checkpoint();
        let gid = d.alloc_id();
        let n = d.groups.len() + 1;
        d.groups.push(Group { id: gid, name: format!("Group {n}"), expanded: true });
        for a in d.annotations.iter_mut().filter(|a| sel.contains(&a.id)) {
            a.group = Some(gid);
        }
        // Keep the members together in the stacking order, at the topmost member's place.
        let top = d.annotations.iter().rposition(|a| a.group == Some(gid)).unwrap_or(0);
        let below_top = d.annotations[..=top].iter().filter(|a| a.group != Some(gid)).count();
        let (members, mut rest): (Vec<_>, Vec<_>) = d.annotations.drain(..).partition(|a| a.group == Some(gid));
        let at = below_top.min(rest.len());
        rest.splice(at..at, members);
        d.annotations = rest;
        let used: HashSet<u64> = d.annotations.iter().filter_map(|a| a.group).collect();
        d.groups.retain(|g| used.contains(&g.id));
    }

    pub fn ungroup_selection(&mut self) {
        let sel = self.selection.clone();
        let Some(d) = self.doc.as_mut() else { return };
        let groups: HashSet<u64> = d.annotations.iter().filter(|a| sel.contains(&a.id)).filter_map(|a| a.group).collect();
        if groups.is_empty() {
            return;
        }
        d.checkpoint();
        for a in d.annotations.iter_mut() {
            if a.group.map(|g| groups.contains(&g)).unwrap_or(false) {
                a.group = None;
            }
        }
        d.groups.retain(|g| !groups.contains(&g.id));
    }

    pub fn select_with_group(&mut self, id: u64, additive: bool) {
        let members: Vec<u64> = match self.doc.as_ref() {
            Some(d) => match d.annotations.iter().find(|a| a.id == id).and_then(|a| a.group) {
                Some(g) => d.annotations.iter().filter(|a| a.group == Some(g)).map(|a| a.id).collect(),
                None => vec![id],
            },
            None => vec![],
        };
        if additive {
            if self.selection.contains(&id) {
                self.selection.retain(|x| !members.contains(x));
            } else {
                for m in members {
                    if !self.selection.contains(&m) {
                        self.selection.push(m);
                    }
                }
            }
        } else {
            self.selection = members;
        }
    }

    pub fn commit_text_edit(&mut self) {
        self.refocus_text = false;
        if let Some(id) = self.editing_text.take() {
            if let Some(d) = self.doc.as_mut() {
                // A text box or callout closed without any text leaves no trace.
                let empty = d.annotations.iter().any(|a| a.id == id && a.text().map(|t| t.trim().is_empty()).unwrap_or(false));
                if empty {
                    d.annotations.retain(|a| a.id != id);
                    self.selection.retain(|x| *x != id);
                    d.discard_checkpoint_if_unchanged();
                    let _ = DashStyle::Solid;
                }
            }
        }
    }

    /// Number the next marker / numbered text box will get.
    pub fn next_marker_number(&self) -> u32 {
        if !self.s.marker_auto {
            return self.s.marker_manual.max(1);
        }
        if let Some(n) = self.marker_next {
            return n.max(1);
        }
        let max = self.doc.as_ref().and_then(|d| {
            d.annotations
                .iter()
                .filter_map(|a| match &a.shape {
                    Shape::Marker { number, .. } => Some(*number),
                    // Only numbers that show (notes and callouts) count.
                    Shape::Text { .. } | Shape::Callout { .. } => a.style.number,
                    _ => None,
                })
                .max()
        });
        match max {
            Some(m) => m + self.s.marker_step.max(1),
            None => self.s.marker_start.max(1),
        }
    }

    /// Called after a number was used: automatic numbering moves on.
    pub fn consume_marker_number(&mut self, n: u32) {
        if self.s.marker_auto && n > 0 {
            self.marker_next = Some(n + self.s.marker_step.max(1));
        }
    }

    /// Renumbers every marker and numbered text box in stacking order
    /// (start, start + step, ...) in `style` (the one shown in the property bar,
    /// which also becomes the style of new markers). Undo is available.
    pub fn renumber_all(&mut self, style: crate::annot::NumberStyle) {
        let start = self.s.marker_start.max(1);
        let step = self.s.marker_step.max(1);
        self.s.numbering = style;
        self.s.ann_style.number_style = style;
        let Some(d) = self.doc.as_mut() else { return };
        d.checkpoint();
        let mut n = start;
        for a in d.annotations.iter_mut() {
            let numbered = match &mut a.shape {
                Shape::Marker { number: 0, .. } => false,
                Shape::Marker { number, .. } => {
                    *number = n;
                    true
                }
                // Only text notes and callouts show a number badge; a number left on
                // any other object (it never shows) is cleared instead of counted.
                Shape::Text { .. } | Shape::Callout { .. } => {
                    if a.style.number.is_some() {
                        a.style.number = Some(n);
                        true
                    } else {
                        false
                    }
                }
                _ => {
                    a.style.number = None;
                    false
                }
            };
            if numbered {
                a.style.number_style = style;
                if matches!(a.shape, Shape::Marker { .. }) && a.name.starts_with("Marker ") {
                    a.name = format!("Marker {}", style.format(n));
                }
                n += step;
            }
        }
        self.marker_next = Some(n);
    }

    pub fn insert_demo_annotations(&mut self) {
        let Some(d) = self.doc.as_mut() else { return };
        let (w, h) = (d.display.width() as f32, d.display.height() as f32);
        let k = w.max(h) / 1600.0;
        let mut st = self.s.ann_style.clone();
        st.width *= k;
        st.font_size *= k;
        st.padding *= k;
        st.border_width *= k;
        st.corner_radius *= k;
        let items = vec![
            Shape::Text { rect: R { x: w * 0.06, y: h * 0.07, w: w * 0.3, h: h * 0.12 }, text: "Inspection note:\ncheck the weld seam".into() },
            Shape::Arrow { a: P::new(w * 0.36, h * 0.2), b: P::new(w * 0.52, h * 0.42), double: false },
            Shape::Rect { rect: R { x: w * 0.52, y: h * 0.4, w: w * 0.2, h: h * 0.22 } },
            Shape::Ellipse { rect: R { x: w * 0.12, y: h * 0.55, w: w * 0.18, h: h * 0.2 } },
            Shape::Marker { center: P::new(w * 0.75, h * 0.38), radius: 22.0 * k, number: 1 },
        ];
        for s in items {
            let id = d.alloc_id();
            let mut a = Annotation::new(id, s, st.clone());
            if matches!(a.shape, Shape::Text { .. }) {
                // Numbered note with its badge in the bottom-right corner.
                a.style.number = Some(1);
                a.style.number_pos = NumberPos::BottomRight;
            }
            d.annotations.push(a);
        }
        let id = d.alloc_id();
        let mut hl = st.clone();
        hl.fill = self.s.highlight_fill;
        d.annotations.push(Annotation::new(id, Shape::Highlight { rect: R { x: w * 0.6, y: h * 0.72, w: w * 0.3, h: h * 0.08 }, mode: HighlightMode::Color }, hl));
        let id = d.alloc_id();
        d.annotations.push(Annotation::new(id, Shape::Pixelate { rect: R { x: w * 0.78, y: h * 0.08, w: w * 0.14, h: h * 0.16 }, block: 14.0 * k }, st.clone()));
        // Vector shapes and line styles.
        let mut star = st.clone();
        star.fill = [255, 200, 40, 160];
        star.dash = DashStyle::Dashed;
        let id = d.alloc_id();
        d.annotations.push(Annotation::new(id, Shape::Polygon { rect: R { x: w * 0.36, y: h * 0.62, w: w * 0.14, h: h * 0.18 }, kind: PolyKind::Star }, star));
        let mut heart = st.clone();
        heart.fill = [230, 40, 90, 200];
        heart.dash = DashStyle::Dotted;
        let id = d.alloc_id();
        d.annotations.push(Annotation::new(id, Shape::Polygon { rect: R { x: w * 0.04, y: h * 0.80, w: w * 0.1, h: h * 0.12 }, kind: PolyKind::Heart }, heart));
        let mut dl = st.clone();
        dl.dash = DashStyle::DashDot;
        let id = d.alloc_id();
        d.annotations.push(Annotation::new(id, Shape::Line { a: P::new(w * 0.55, h * 0.9), b: P::new(w * 0.95, h * 0.9) }, dl));
        let mut pt = st.clone();
        pt.fill = [40, 120, 255, 255];
        pt.border = true;
        pt.border_color = [255, 230, 0, 255];
        pt.border_width = 3.0 * k;
        let id = d.alloc_id();
        d.annotations.push(Annotation::new(id, Shape::Marker { center: P::new(w * 0.86, h * 0.38), radius: 18.0 * k, number: 2 }, pt));
        d.dirty = true;
        self.selection = vec![if std::env::var("NINJASIGHT_DEMO_SELECT").map(|v| v == "text").unwrap_or(false) { 1 } else { 3 }];
    }

    // ------------------------------------------------------------------
    // View
    // ------------------------------------------------------------------

    pub fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        self.fullscreen = !self.fullscreen;
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
        self.pending_fit = self.view.fit;
    }

    pub fn rotate(&mut self, ctx: &egui::Context, cw: bool) {
        self.commit_text_edit();
        let Some(d) = self.doc.as_mut() else { return };
        d.rotate(cw);
        self.sprites.clear();
        self.effects.clear();
        self.refresh_texture(ctx);
        self.view.fit = true;
        self.pending_fit = true;
        self.resize.on_doc_changed(self.doc.as_deref(), &self.s);
    }

    pub fn refresh_texture(&mut self, ctx: &egui::Context) {
        if let Some(d) = &self.doc {
            let stale = self.tex.as_ref().map(|t| t.version != d.image_version).unwrap_or(true);
            if stale {
                // Keep the zoom and position when the picture keeps its size
                // (clone stamp, patch, colour edits...): only a new size refits.
                let same_size = self.tex.as_ref().map(|t| t.size == [d.display.width(), d.display.height()]).unwrap_or(false);
                self.tex = Some(crate::services::upload(ctx, &d.display, &format!("doc-{}", d.image_version), d.image_version));
                self.effects.clear();
                self.sprites.clear();
                if !same_size {
                    self.view.fit = true;
                    self.pending_fit = true;
                }
            }
        }
    }

    pub fn img_size(&self) -> Vec2 {
        self.doc.as_ref().map(|d| egui::vec2(d.display.width() as f32, d.display.height() as f32)).unwrap_or(Vec2::splat(1.0))
    }

    pub fn fit_zoom(&self) -> f32 {
        let a = self.view.fit_area;
        let s = self.img_size();
        (a.width() / s.x).min(a.height() / s.y).max(1e-4)
    }

    pub fn fit(&mut self) {
        self.view.fit = true;
        let z = self.fit_zoom();
        self.view.target_zoom = z;
        self.view.anchor = None;
        if !self.s.smooth_zoom {
            self.view.zoom = z;
        }
        self.view.pan = self.view.fit_area.center() - self.view.canvas.center();
    }

    pub fn actual_size(&mut self, ctx: &egui::Context) {
        let ppp = ctx.pixels_per_point();
        let c = self.view.canvas.center();
        self.set_zoom(1.0 / ppp, c);
    }

    pub fn zoom_by(&mut self, factor: f32, at: Option<Pos2>) {
        let at = at.unwrap_or(self.view.canvas.center());
        let z = (self.view.target_zoom * factor).clamp(0.005, 64.0);
        self.set_zoom(z, at);
    }

    /// Zooms keeping the image point under `at` fixed.
    pub fn set_zoom(&mut self, z: f32, at: Pos2) {
        self.view.fit = false;
        let c = self.view.canvas.center();
        let u = (at - (c + self.view.pan)) / self.view.zoom.max(1e-6);
        self.view.target_zoom = z;
        self.view.anchor = Some((at, u));
        if !self.s.smooth_zoom {
            self.view.zoom = z;
            self.view.pan = at - c - u * z;
            self.view.anchor = None;
        }
    }

    pub fn animate_view(&mut self, ctx: &egui::Context) {
        let v = &mut self.view;
        if (v.zoom - v.target_zoom).abs() > v.target_zoom * 1e-4 {
            let dt = ctx.input(|i| i.stable_dt).min(0.05);
            let k = 1.0 - (-dt * 16.0).exp();
            v.zoom += (v.target_zoom - v.zoom) * k;
            if (v.zoom - v.target_zoom).abs() < v.target_zoom * 2e-3 {
                v.zoom = v.target_zoom;
            }
            ctx.request_repaint();
        } else {
            v.zoom = v.target_zoom;
        }
        if let Some((at, u)) = v.anchor {
            let c = v.canvas.center();
            v.pan = at - c - u * v.zoom;
            if v.zoom == v.target_zoom {
                v.anchor = None;
            }
        } else if v.fit {
            v.pan = v.fit_area.center() - v.canvas.center();
        }
    }

    // ------------------------------------------------------------------
    // Actions
    // ------------------------------------------------------------------

    pub fn do_action(&mut self, ctx: &egui::Context, a: Action) {
        match a {
            Action::Next => self.navigate(ctx, 1),
            Action::Prev => self.navigate(ctx, -1),
            Action::First => self.navigate_to(ctx, 0),
            Action::Last => {
                if !self.folder.is_empty() {
                    self.navigate_to(ctx, self.folder.len() - 1)
                }
            }
            // Esc first stops "Clone properties" or a choice in the image browser.
            Action::Close if self.clone_props.is_some() => self.clone_props = None,
            Action::Close if self.picking() => self.finish_pick(ctx, None),
            Action::Close => self.escape(ctx),
            Action::Fullscreen => self.toggle_fullscreen(ctx),
            // In the spherical view +, - and 0 change the field of view.
            Action::ZoomIn if crate::sphere::active(self) => {
                if let Some(sv) = self.sphere.as_mut() {
                    sv.zoom(1.25);
                }
            }
            Action::ZoomOut if crate::sphere::active(self) => {
                if let Some(sv) = self.sphere.as_mut() {
                    sv.zoom(0.8);
                }
            }
            Action::Fit if crate::sphere::active(self) => {
                if let Some(sv) = self.sphere.as_mut() {
                    sv.reset();
                }
            }
            Action::ZoomIn => self.zoom_by(1.25, None),
            Action::ZoomOut => self.zoom_by(0.8, None),
            Action::Fit => self.fit(),
            Action::Actual => self.actual_size(ctx),
            Action::RotateCw | Action::RotateCcw => self.rotate(ctx, a == Action::RotateCw),
            Action::Annotate => {
                if self.mode == Mode::Annotate {
                    self.commit_text_edit();
                    self.mode = Mode::View;
                } else if self.doc.is_some() {
                    self.mode = Mode::Annotate;
                }
                self.pending_fit = self.view.fit;
            }
            Action::Resize => {
                if self.doc.is_some() {
                    self.commit_text_edit();
                    self.mode = if self.mode == Mode::Resize { Mode::View } else { Mode::Resize };
                    self.resize.on_doc_changed(self.doc.as_deref(), &self.s);
                    self.pending_fit = self.view.fit;
                }
            }
            Action::Save => self.save_project(ctx, false, None),
            Action::SaveAs => self.save_project(ctx, true, None),
            Action::Open => self.action_open_dialog(),
            Action::OpenFolder => {
                // The program's own browser with thumbnails (drives and folders inside it).
                if self.folder_dir.is_none() {
                    if let Some(d) = self.s.last_folder.clone().filter(|d| d.is_dir()).or_else(dirs::picture_dir).or_else(dirs::home_dir) {
                        self.browse_folder(&d);
                    }
                }
                self.show_browser = true;
                self.browser_tab = 0;
            }
            Action::Find => {
                self.dups.open = !self.dups.open;
                if self.dups.open && self.dups.opts.folders.is_empty() {
                    if let Some(d) = self.folder_dir.clone() {
                        self.dups.opts.folders.push(d);
                    }
                }
            }
            Action::Screenshot => crate::screenshot::trigger(self, ctx),
            Action::MoveMonitor => {
                let n = self.monitors.len();
                if n > 1 {
                    let cur = self.current_monitor(ctx).unwrap_or(0);
                    self.move_to_monitor(ctx, (cur + 1) % n);
                }
            }
            Action::OpenProject => {
                let start = self.s.recent_projects.first().and_then(|p| p.parent().map(|d| d.to_path_buf())).filter(|d| d.is_dir()).or_else(|| self.dialog_dir());
                self.pick("Open NinjaSight project", crate::browser::PickKind::Open { multi: false, exts: vec!["pvp".into()] }, start, |a, _, v| {
                    a.pending_open = v.into_iter().next();
                });
            }
            Action::Export => {
                self.commit_text_edit();
                self.export.open = true;
            }
            Action::Print => {
                self.commit_text_edit();
                if self.doc.is_some() || !self.folder.is_empty() {
                    crate::print::open(self);
                }
            }
            Action::Undo => {
                self.commit_text_edit();
                // Undo the most recent change: a slider adjustment, unless the
                // picture/annotations changed after it.
                let depth = self.doc.as_ref().map(|d| d.undo.len()).unwrap_or(0);
                let adj_is_latest = self.edit.adj_marks.last().map(|m| *m >= depth).unwrap_or(false);
                if !(adj_is_latest && self.edit.undo_adjust()) {
                    if let Some(d) = self.doc.as_mut() {
                        d.undo();
                    }
                }
                self.prune_selection();
            }
            Action::Redo => {
                let doc_redo = self.doc.as_ref().map(|d| !d.redo.is_empty()).unwrap_or(false);
                if doc_redo && self.edit.adj_redo.is_empty() {
                    if let Some(d) = self.doc.as_mut() {
                        d.redo();
                    }
                } else if !self.edit.redo_adjust() {
                    if let Some(d) = self.doc.as_mut() {
                        d.redo();
                    }
                }
                self.prune_selection();
            }
            Action::Delete => {
                if self.mode == Mode::Annotate || !self.selection.is_empty() {
                    self.delete_selection();
                } else if self.mode == Mode::View && !self.show_browser {
                    if let Some(p) = self.current.clone() {
                        self.delete_confirm = Some(p);
                    }
                }
            }
            Action::ToggleChrome => self.chrome_hidden = !self.chrome_hidden,
            Action::Info => self.s.show_info = !self.s.show_info,
            Action::Thumbstrip => {
                self.s.show_thumbstrip = !self.s.show_thumbstrip;
                self.pending_fit = self.view.fit;
            }
            Action::Browser => self.show_browser = !self.show_browser,
            Action::Batch => self.batch.open = !self.batch.open,
            Action::Settings => self.show_settings = !self.show_settings,
            Action::Duplicate => self.duplicate_selection(),
            Action::SelectAll => {
                if self.mode == Mode::Annotate {
                    self.selection = self.doc.as_ref().map(|d| d.annotations.iter().filter(|a| a.visible).map(|a| a.id).collect()).unwrap_or_default();
                }
            }
            Action::Group => self.group_selection(),
            Action::Ungroup => self.ungroup_selection(),
            Action::BringForward => self.reorder(true, false),
            Action::SendBackward => self.reorder(false, false),
            Action::Copy => self.copy_selection(),
            Action::Paste => {
                if self.mode == Mode::Annotate {
                    self.paste()
                }
            }
            Action::NewWindow => self.new_window(self.current.clone()),
            Action::NextFrame | Action::PrevFrame => {
                if let Some(d) = &self.doc {
                    if d.frame_count > 1 {
                        let n = d.frame_count as i64;
                        let f = (d.frame as i64 + if a == Action::NextFrame { 1 } else { -1 }).rem_euclid(n) as usize;
                        self.reload_frame(f);
                    }
                }
            }
            Action::Objects => self.s.show_objects_panel = !self.s.show_objects_panel,
            Action::Help => self.show_help = !self.show_help,
        }
    }

    pub fn escape(&mut self, ctx: &egui::Context) {
        if self.editing_text.is_some() {
            self.commit_text_edit();
            return;
        }
        if self.drag.is_some() || self.draft.is_some() {
            if let Some(Drag::Move { originals, .. }) = self.drag.take() {
                if let Some(d) = self.doc.as_mut() {
                    for o in originals {
                        if let Some(a) = d.annotations.iter_mut().find(|a| a.id == o.id) {
                            *a = o;
                        }
                    }
                }
            }
            self.drag = None;
            self.draft = None;
            return;
        }
        if self.recording_shortcut.is_some() {
            self.recording_shortcut = None;
            return;
        }
        if self.delete_confirm.is_some() {
            self.delete_confirm = None;
            return;
        }
        if self.shot.menu_open {
            self.shot.menu_open = false;
            return;
        }
        if !matches!(self.shot.stage, crate::screenshot::Stage::Idle) {
            // Esc inside the capture overlays is handled there.
            return;
        }
        if self.confirm.is_some() {
            self.confirm = None;
            return;
        }
        if self.error_modal.is_some() || self.info_modal.is_some() {
            self.error_modal = None;
            self.info_modal = None;
            return;
        }
        // Esc closes one window at a time (the most recent first), back to the previous one.
        if self.show_about {
            self.show_about = false;
            return;
        }
        if self.show_help {
            self.show_help = false;
            return;
        }
        if self.show_settings {
            self.show_settings = false;
            return;
        }
        if self.export.open {
            self.export.open = false;
            return;
        }
        if self.slides.collage_open {
            self.slides.collage_open = false;
            return;
        }
        if self.batch.open && !self.batch.is_running() {
            self.batch.open = false;
            return;
        }
        if self.dups.open && !self.dups.running() {
            self.dups.open = false;
            return;
        }
        if self.show_browser {
            self.show_browser = false;
            return;
        }
        // Spherical view: Esc goes back to the flat picture.
        if self.sphere.take().is_some() {
            return;
        }
        match self.mode {
            Mode::Annotate => {
                if !self.selection.is_empty() {
                    self.selection.clear();
                } else if self.tool != Tool::Select {
                    self.tool = Tool::Select;
                } else {
                    self.mode = Mode::View;
                    self.pending_fit = self.view.fit;
                }
            }
            Mode::Resize => {
                self.mode = Mode::View;
                self.pending_fit = self.view.fit;
            }
            Mode::View => {
                // Never closes the program: back to the browser or the start screen.
                if self.fullscreen {
                    self.toggle_fullscreen(ctx);
                } else if self.doc.is_some() || self.load_error.is_some() || self.loading.is_some() {
                    if self.from_browser && self.folder_dir.is_some() {
                        self.show_browser = true;
                        self.from_browser = false;
                    } else {
                        self.guarded(ctx, Pending::Home);
                    }
                } else {
                    // The start screen (at launch or after coming back to it): Esc quits.
                    self.perform(ctx, Pending::Quit);
                }
            }
        }
    }
}
