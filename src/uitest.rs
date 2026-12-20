//! `--uitest <folder>`: drives the real interface headless with simulated
//! mouse input (draw a rectangle, click Undo / Redo in the tool palette).

use crate::app::{App, Mode, StartOptions, Tool};
use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};
use std::path::Path;

struct Driver {
    ctx: egui::Context,
    t: f64,
    /// Modifier keys held down (e.g. Alt for the patch brush).
    mods: Modifiers,
}

impl Driver {
    fn frame(&mut self, app: &mut App, events: Vec<Event>) {
        self.t += 1.0 / 60.0;
        let mut events = events;
        events.insert(0, Event::ModifiersChanged(self.mods));
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 1000.0))), time: Some(self.t), events, ..Default::default() };
        let mut out = self.ctx.run_ui(raw, |ui| app.frame_ui(ui));
        out.textures_delta.clear();
    }
    fn idle(&mut self, app: &mut App, n: usize) {
        for _ in 0..n {
            self.frame(app, vec![]);
        }
    }
    fn click(&mut self, app: &mut App, p: Pos2) {
        self.frame(app, vec![Event::PointerMoved(p)]);
        self.frame(app, vec![Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        self.frame(app, vec![Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
        self.idle(app, 2);
    }
    /// Presses and releases a key.
    fn key(&mut self, app: &mut App, key: egui::Key, modifiers: Modifiers) {
        self.frame(app, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.frame(app, vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers }]);
        self.idle(app, 2);
    }
    fn drag(&mut self, app: &mut App, a: Pos2, b: Pos2) {
        self.frame(app, vec![Event::PointerMoved(a)]);
        self.frame(app, vec![Event::PointerButton { pos: a, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        for i in 1..=12 {
            let p = a + (b - a) * (i as f32 / 12.0);
            self.frame(app, vec![Event::PointerMoved(p)]);
        }
        self.frame(app, vec![Event::PointerButton { pos: b, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
        self.idle(app, 2);
    }
}

pub fn run(dir: &Path) -> i32 {
    let _ = std::fs::create_dir_all(dir);
    let img_path = dir.join("uitest.png");
    let mut img = image::RgbaImage::new(1600, 1200);
    for (x, y, p) in img.enumerate_pixels_mut() {
        *p = image::Rgba([(x / 7) as u8, (y / 5) as u8, 160, 255]);
    }
    img.save(&img_path).unwrap();

    let ctx = egui::Context::default();
    let opts = StartOptions { files: vec![img_path], screenshot: None, resize: false, batch: false, installer: false, annotate_demo: false, show: None, shot: None, edit: false, save_shot: None };
    let mut app = App::with_ctx(ctx.clone(), opts);
    app.ui_test = true;
    app.recovery = None;
    let mut d = Driver { ctx, t: 0.0, mods: Modifiers::NONE };
    let mut pass = 0;
    let mut fail = 0;
    let mut check = |name: &str, ok: bool, detail: String| {
        if ok {
            pass += 1;
            println!("PASS  {name}  {detail}");
        } else {
            fail += 1;
            println!("FAIL  {name}  {detail}");
        }
    };
    for _ in 0..400 {
        d.idle(&mut app, 1);
        if app.doc.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    check("picture loaded", app.doc.is_some(), String::new());
    // Floating only drops the backdrop: same fixed window as Overlay. The frame
    // gets a monitor, as a real window has one, so apply_window_mode has a size
    // to cap against; without a monitor it asks for no size at all.
    {
        let mut raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 1000.0))), time: Some(d.t + 1.0 / 60.0), ..Default::default() };
        raw.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { monitor_size: Some(vec2(1920.0, 1080.0)), ..Default::default() });
        let mut run = |mode: crate::settings::WindowMode| {
            app.s.window_mode = mode;
            app.fullscreen = false;
            let mut out = d.ctx.run_ui(raw.clone(), |ui| app.apply_window_mode(ui.ctx()));
            out.textures_delta.clear();
            out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.commands.clone()).unwrap_or_default()
        };
        let floating = run(crate::settings::WindowMode::Floating);
        let overlay = run(crate::settings::WindowMode::Overlay);
        let ok = floating == overlay && floating.iter().any(|c| matches!(c, egui::ViewportCommand::Maximized(true)));
        check("Floating window mode: same fixed window as Overlay, transparent", ok, format!("floating {} command(s), overlay {} command(s)", floating.len(), overlay.len()));
        app.s.window_mode = crate::settings::WindowMode::Overlay;
    }
    // The top mode switch and bottom bars stay in the middle of the window
    // whatever side panel is open (Resize, Photo, Objects).
    {
        let mut xs = Vec::new();
        for (mode, objects, photo) in [(Mode::View, false, false), (Mode::Resize, false, false), (Mode::Annotate, true, false), (Mode::Annotate, true, true)] {
            app.mode = mode;
            app.s.show_objects_panel = objects;
            app.s.show_adjust_panel = photo;
            d.idle(&mut app, 3);
            let r = d.ctx.memory(|m| m.area_rect(egui::Id::unique("modes")));
            xs.push((r.map(|r| r.center().x).unwrap_or(-1.0), app.view.canvas.width()));
        }
        app.s.show_adjust_panel = false;
        check("mode switch stays in the middle with side panels open", xs.iter().all(|(x, _)| (*x - 800.0).abs() < 0.5), format!("{xs:?}"));
    }
    // Carousel: moving to the next picture slides the strip smoothly.
    app.mode = Mode::Annotate;
    app.s.show_objects_panel = false;
    d.idle(&mut app, 4);
    app.tool = Tool::Rect;
    d.drag(&mut app, pos2(700.0, 420.0), pos2(900.0, 560.0));
    let n = app.doc.as_ref().map(|x| x.annotations.len()).unwrap_or(0);
    let undo = app.doc.as_ref().map(|x| x.undo.len()).unwrap_or(0);
    check("rectangle drawn with the mouse", n == 1, format!("{n} object(s), {undo} undo step(s)"));
    check("undo available after drawing", undo > 0, String::new());

    // Ctrl+C / Ctrl+V / Ctrl+X on the selected object (Windows sends them as
    // Copy / Paste / Cut events).
    let first_id = app.doc.as_ref().and_then(|x| x.annotations.first().map(|a| a.id)).unwrap_or(0);
    app.selection = vec![first_id];
    d.frame(&mut app, vec![Event::Copy]);
    d.frame(&mut app, vec![Event::Paste("NinjaSight objects (1 object(s))".into())]);
    d.idle(&mut app, 2);
    let n_paste = app.doc.as_ref().map(|x| x.annotations.len()).unwrap_or(0);
    check("Ctrl+C, Ctrl+V duplicates the object", n_paste == 2, format!("{n_paste} object(s)"));
    d.frame(&mut app, vec![Event::Cut]);
    d.idle(&mut app, 2);
    let n_cut = app.doc.as_ref().map(|x| x.annotations.len()).unwrap_or(0);
    check("Ctrl+X removes the selected object", n_cut == 1, format!("{n_cut} object(s)"));
    d.frame(&mut app, vec![Event::Paste("NinjaSight objects (1 object(s))".into())]);
    d.idle(&mut app, 2);
    let n_back = app.doc.as_ref().map(|x| x.annotations.len()).unwrap_or(0);
    check("Ctrl+V after Ctrl+X puts it back", n_back == 2, format!("{n_back} object(s)"));
    // Back to one rectangle for the palette tests below.
    if let Some(doc) = app.doc.as_mut() {
        doc.annotations.truncate(1);
        let r = doc.annotations.clone();
        doc.annotations.clear();
        doc.undo.clear();
        doc.checkpoint();
        doc.annotations = r;
    }
    app.selection.clear();
    d.idle(&mut app, 2);

    // Palette geometry: 2 columns of 34 px buttons, 2 px spacing, frame margin 6/5 + 1 px stroke.
    // The palette sits low enough to clear a two-row property bar (see annot_ui::toolbars).
    let top = (app.view.canvas.min.y + 176.0).max(app.props_bottom + 10.0);
    check("tool palette where expected", (app.palette_rect.min.y - top).abs() < 1.5, format!("palette top {} vs {top}", app.palette_rect.min.y));
    let x0 = app.view.canvas.min.x + 12.0 + 1.0 + 6.0 + 17.0;
    let tool_rows = ((Tool::ALL.len() + 1) / 2) as f32;
    let undo_pos = pos2(x0, top + 1.0 + 5.0 + (tool_rows + 1.0) * 36.0 + 17.0);
    d.click(&mut app, undo_pos);
    let n2 = app.doc.as_ref().map(|x| x.annotations.len()).unwrap_or(9);
    let redo_len = app.doc.as_ref().map(|x| x.redo.len()).unwrap_or(0);
    check("Undo button removes the rectangle", n2 == 0, format!("{n2} object(s), {redo_len} redo step(s), clicked {undo_pos:?}"));
    d.click(&mut app, undo_pos + vec2(36.0, 0.0));
    let n3 = app.doc.as_ref().map(|x| x.annotations.len()).unwrap_or(0);
    check("Redo button restores it", n3 == 1, format!("{n3} object(s)"));
    // Keyboard
    d.frame(&mut app, vec![Event::Key { key: egui::Key::Z, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::CTRL }]);
    d.idle(&mut app, 2);
    let n4 = app.doc.as_ref().map(|x| x.annotations.len()).unwrap_or(9);
    check("Ctrl+Z undoes", n4 == 0, format!("{n4} object(s)"));
    // Slider adjustments are undoable from the palette button.
    app.edit.adjust.brightness = 35.0;
    d.idle(&mut app, 4);
    check("adjustment makes Undo available", app.can_undo(), String::new());
    d.click(&mut app, undo_pos);
    check("Undo button reverts the adjustment", app.edit.adjust.brightness == 0.0, format!("brightness {}", app.edit.adjust.brightness));
    d.click(&mut app, undo_pos + vec2(36.0, 0.0));
    check("Redo button re-applies it", app.edit.adjust.brightness == 35.0, String::new());
    // Done asks how to save.
    let done_pos = pos2(x0 + 36.0, top + 1.0 + 5.0 + (tool_rows + 2.0) * 36.0 + 17.0);
    d.click(&mut app, done_pos);
    check("Done offers overwrite / save a copy", app.edit.done_prompt, format!("clicked {done_pos:?}"));
    app.edit.done_prompt = false;
    app.edit.adjust = Default::default();

    // Patch brush: Alt + left button paints the area, left click picks the source.
    {
        app.tool = Tool::Patch;
        app.s.patch_brush = true;
        app.retouch.clear();
        d.idle(&mut app, 2);
        d.mods = Modifiers::ALT;
        d.drag(&mut app, pos2(760.0, 470.0), pos2(820.0, 500.0));
        d.drag(&mut app, pos2(760.0, 520.0), pos2(820.0, 520.0));
        d.mods = Modifiers::NONE;
        let painted = app.retouch.pmask.is_some();
        check("patch brush: Alt + drag paints the area (two passes)", painted, String::new());
        d.click(&mut app, pos2(560.0, 480.0));
        d.idle(&mut app, 2);
        let previewed = app.retouch.pmask.as_ref().map(|m| m.placing).unwrap_or(false) && app.retouch.preview_ready();
        check("patch brush: a left click picks the source and shows the result", previewed, String::new());
        let v0 = app.doc.as_ref().map(|x| x.image_version).unwrap_or(0);
        d.key(&mut app, egui::Key::Enter, Modifiers::NONE);
        let v1 = app.doc.as_ref().map(|x| x.image_version).unwrap_or(0);
        check("patch brush: Enter applies the replacement", v1 > v0, format!("version {v0} -> {v1}"));
        d.key(&mut app, egui::Key::Z, Modifiers::CTRL);
        app.tool = Tool::Select;
        d.idle(&mut app, 2);
    }
    // Crop: dragging a corner shows the "zoom to pixel level" window on that corner.
    {
        app.tool = Tool::Crop;
        app.edit.crop = None;
        d.idle(&mut app, 3);
        let corner = app.edit.crop.map(|c| crate::canvas::to_screen(&app, c.min()));
        let (mut during, mut on_corner, mut panel_ok) = (false, false, false);
        if let Some(a) = corner {
            let b = a + vec2(40.0, 30.0);
            d.frame(&mut app, vec![Event::PointerMoved(a)]);
            d.frame(&mut app, vec![Event::PointerButton { pos: a, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
            for i in 1..=8 {
                d.frame(&mut app, vec![Event::PointerMoved(a + (b - a) * (i as f32 / 8.0))]);
            }
            let ctx_l = d.ctx.clone();
            let p = crate::edit::placing_point(&app, &ctx_l);
            during = p.is_some();
            on_corner = match (p, app.edit.crop) {
                (Some(p), Some(c)) => p.dist(c.min()) < 1.0,
                _ => false,
            };
            let lr = d.ctx.memory(|m| m.area_rect(egui::Id::unique("edit-loupe")));
            // Over the right-hand panel (its left edge is right of the picture area).
            panel_ok = lr.map(|r| r.min.x > app.view.canvas.max.x - 4.0 || r.center().x > 1100.0).unwrap_or(false);
            d.frame(&mut app, vec![Event::PointerButton { pos: b, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
            d.idle(&mut app, 2);
        }
        let ctx_l = d.ctx.clone();
        let after = crate::edit::placing_point(&app, &ctx_l).is_none();
        check("crop corner drag shows the pixel-level zoom on that corner, over the right panel", during && on_corner && panel_ok && after, format!("corner {corner:?}, during {during}, on corner {on_corner}, panel {panel_ok}, gone after {after}"));
        app.tool = Tool::Select;
        app.edit.crop = None;
        d.idle(&mut app, 2);
    }
    // Crop with a fine turn: the result gets the frame's size and is one undo step.
    {
        app.mode = Mode::Annotate;
        app.tool = Tool::Crop;
        let before = app.doc.as_ref().map(|x| x.display.dimensions()).unwrap_or_default();
        app.edit.crop = Some(crate::annot::R { x: 200.0, y: 150.0, w: 600.0, h: 400.0 });
        app.edit.crop_angle = 5.0;
        let ctx_c = d.ctx.clone();
        crate::edit::apply_crop(&mut app, &ctx_c);
        let after = app.doc.as_ref().map(|x| x.display.dimensions()).unwrap_or_default();
        d.frame(&mut app, vec![Event::Key { key: egui::Key::Z, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::CTRL }]);
        d.idle(&mut app, 2);
        let back = app.doc.as_ref().map(|x| x.display.dimensions()).unwrap_or_default();
        check("crop turned by 5°: the picture gets the frame's size, Undo brings it back", after == (600, 400) && back == before, format!("{before:?} -> {after:?} -> {back:?}"));
        app.tool = Tool::Select;
        d.idle(&mut app, 2);
    }
    // Old photos: Repair and Colorize start only when asked, show the loading icon
    // while they work and are one undo step each; pen strokes serve as colour hints.
    {
        let wait = |d: &mut Driver, app: &mut App| {
            for _ in 0..600 {
                d.idle(app, 1);
                if app.edit.restore_job.is_none() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            d.idle(app, 2);
        };
        let v0 = app.doc.as_ref().map(|x| x.image_version).unwrap_or(0);
        let ctx_r = d.ctx.clone();
        crate::edit::start_repair(&mut app, &ctx_r);
        let busy = app.edit.restore_job.is_some() && app.edit.busy;
        d.idle(&mut app, 1);
        let shown = d.ctx.memory(|m| m.area_rect(egui::Id::unique("restore-busy"))).is_some();
        wait(&mut d, &mut app);
        let v1 = app.doc.as_ref().map(|x| x.image_version).unwrap_or(0);
        check("Repair runs in the background with the loading icon, then applies", busy && shown && v1 > v0 && app.edit.restore_job.is_none() && !app.edit.busy, format!("busy {busy}, shown {shown}, version {v0} -> {v1}"));
        // A red pen stroke as a colour hint.
        let mut st = crate::annot::Style::default();
        st.stroke = [210, 40, 40, 255];
        st.width = 30.0;
        let hint = crate::annot::Annotation::new(990_001, crate::annot::Shape::Pen { points: vec![crate::annot::P::new(300.0, 300.0), crate::annot::P::new(500.0, 420.0)] }, st);
        if let Some(doc) = app.doc.as_mut() {
            doc.annotations.push(hint);
        }
        d.idle(&mut app, 2);
        let hints = crate::edit::hint_strokes(&app).len();
        crate::edit::start_colorize(&mut app, &ctx_r);
        wait(&mut d, &mut app);
        let v2 = app.doc.as_ref().map(|x| x.image_version).unwrap_or(0);
        let hint_gone = app.doc.as_ref().map(|x| !x.annotations.iter().any(|a| a.id == 990_001)).unwrap_or(false);
        check("Colorize uses the pen stroke as a colour hint and removes it", hints >= 1 && v2 > v1 && hint_gone, format!("hints {hints}, version {v1} -> {v2}, gone {hint_gone}"));
        // The Colour slider changes the colours live after Colorize (same undo step).
        let undo_len = app.doc.as_ref().map(|x| x.undo.len()).unwrap_or(0);
        // Distance from the picture as it was before Colorize.
        let src = app.doc.as_ref().and_then(|x| x.undo.last().map(|s| s.base.clone()));
        let dist = |app: &App| -> f64 {
            match (app.doc.as_ref(), &src) {
                (Some(x), Some(s)) if s.dimensions() == x.display.dimensions() => {
                    x.display.as_raw().iter().zip(s.as_raw()).step_by(97).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>()
                }
                _ => -1.0,
            }
        };
        let at_one = dist(&app);
        app.edit.colorize_strength = 0.0;
        crate::edit::colorize_live_update(&mut app, &ctx_r, true);
        d.idle(&mut app, 2);
        let at_zero = dist(&app);
        app.edit.colorize_strength = 1.6;
        crate::edit::colorize_live_update(&mut app, &ctx_r, true);
        d.idle(&mut app, 2);
        let at_vivid = dist(&app);
        let same_step = app.doc.as_ref().map(|x| x.undo.len()).unwrap_or(0) == undo_len;
        check(
            "Colour slider after Colorize: 0 = picture before, higher = more colour, same undo step",
            app.edit.colorize_live.is_some() && at_zero == 0.0 && at_one > 0.0 && at_vivid > at_one && same_step,
            format!("difference 100: {at_one:.0}, 0: {at_zero:.0}, 160: {at_vivid:.0}, same step {same_step}"),
        );
        app.edit.colorize_strength = 1.0;
        d.key(&mut app, egui::Key::Z, Modifiers::CTRL);
        let back = app.doc.as_ref().map(|x| x.annotations.iter().any(|a| a.id == 990_001)).unwrap_or(false);
        check("Undo after Colorize brings back the black-and-white picture and the hint", back, String::new());
        d.key(&mut app, egui::Key::Z, Modifiers::CTRL);
        if let Some(doc) = app.doc.as_mut() {
            doc.annotations.retain(|a| a.id != 990_001);
        }
        d.idle(&mut app, 2);
    }
    // A new note left open (nothing typed) followed by mouse drags must not crash.
    for (tool, numbered) in [(Tool::Text, false), (Tool::Text, true), (Tool::Callout, false), (Tool::Callout, true)] {
        app.s.show_objects_panel = numbered;
        if let Some(doc) = app.doc.as_mut() {
            doc.annotations.clear();
        }
        app.selection.clear();
        app.s.ann_style.number = if numbered { Some(1) } else { None };
        app.tool = tool;
        d.idle(&mut app, 2);
        d.click(&mut app, pos2(700.0, 420.0));
        let open = app.editing_text.is_some();
        // Drag starting on the open note, then elsewhere, then a drag-create.
        d.drag(&mut app, pos2(705.0, 425.0), pos2(820.0, 520.0));
        d.drag(&mut app, pos2(400.0, 300.0), pos2(520.0, 380.0));
        d.click(&mut app, pos2(700.0, 420.0));
        d.drag(&mut app, pos2(1000.0, 600.0), pos2(1003.0, 601.0));
        d.drag(&mut app, pos2(710.0, 430.0), pos2(600.0, 330.0));
        // Flat drags (almost no height or width) while a new note is open.
        d.click(&mut app, pos2(300.0, 700.0));
        d.drag(&mut app, pos2(320.0, 760.0), pos2(520.0, 761.0));
        d.click(&mut app, pos2(300.0, 700.0));
        d.drag(&mut app, pos2(900.0, 300.0), pos2(901.0, 500.0));
        d.key(&mut app, egui::Key::Escape, Modifiers::NONE);
        check(&format!("{tool:?} note (numbered {numbered}): drag while open does not crash"), open, String::new());
    }
    app.s.ann_style.number = None;
    app.s.show_objects_panel = false;
    app.tool = Tool::Select;
    if let Some(doc) = app.doc.as_mut() {
        doc.annotations.clear();
    }
    // Clone properties: click the source object, then the target.
    {
        use crate::annot::{Annotation, P, R, Shape, Style};
        let mut s1 = Style::default();
        s1.stroke = [230, 20, 20, 255];
        s1.width = 14.0;
        s1.fill = [20, 200, 60, 255];
        s1.shadow = true;
        let mut s2 = Style::default();
        s2.fill = [0, 0, 0, 0];
        if let Some(doc) = app.doc.as_mut() {
            doc.annotations.clear();
            doc.annotations.push(Annotation::new(901, Shape::Rect { rect: R { x: 200.0, y: 200.0, w: 300.0, h: 200.0 } }, s1.clone()));
            doc.annotations.push(Annotation::new(902, Shape::Rect { rect: R { x: 900.0, y: 600.0, w: 300.0, h: 200.0 } }, s2));
        }
        app.tool = Tool::Select;
        app.selection.clear();
        app.clone_props = Some(None);
        d.idle(&mut app, 3);
        let src = crate::canvas::to_screen(&app, P::new(350.0, 300.0));
        let dst = crate::canvas::to_screen(&app, P::new(900.0, 700.0));
        d.click(&mut app, src);
        let copied = matches!(app.clone_props, Some(Some(_)));
        d.click(&mut app, dst);
        let got = app.doc.as_ref().and_then(|x| x.annotations.iter().find(|a| a.id == 902)).map(|a| a.style.clone());
        check("Clone properties: click copies, next click gives them", copied && got.as_ref() == Some(&s1) && app.clone_props.is_none(), format!("copied {copied}, applied {}", got.as_ref() == Some(&s1)));
        let n = app.doc.as_ref().map(|x| x.annotations.len()).unwrap_or(0);
        check("Clone properties keeps every object", n == 2, format!("{n} object(s)"));
        // Ctrl: several targets in a row.
        if let Some(doc) = app.doc.as_mut() {
            doc.annotations.push(Annotation::new(903, Shape::Rect { rect: R { x: 200.0, y: 700.0, w: 200.0, h: 150.0 } }, Style::default()));
            doc.annotations.push(Annotation::new(904, Shape::Rect { rect: R { x: 1200.0, y: 200.0, w: 200.0, h: 150.0 } }, Style::default()));
        }
        app.clone_props = Some(None);
        d.click(&mut app, src);
        d.mods = Modifiers::CTRL;
        for p in [P::new(200.0, 775.0), P::new(1200.0, 275.0)] {
            let s = crate::canvas::to_screen(&app, p);
            d.frame(&mut app, vec![Event::PointerMoved(s)]);
            d.frame(&mut app, vec![Event::PointerButton { pos: s, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::CTRL }]);
            d.frame(&mut app, vec![Event::PointerButton { pos: s, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::CTRL }]);
            d.idle(&mut app, 2);
        }
        d.mods = Modifiers::NONE;
        let both = app.doc.as_ref().map(|x| x.annotations.iter().filter(|a| a.id == 903 || a.id == 904).all(|a| a.style == s1)).unwrap_or(false);
        check("Clone properties with Ctrl gives them to several objects", both && app.clone_props.is_some(), String::new());
        d.key(&mut app, egui::Key::Escape, Modifiers::NONE);
        check("Esc stops Clone properties (Edit stays open)", app.clone_props.is_none() && app.doc.is_some(), String::new());

        // Clone properties between numbered markers and points.
        for tool in [Tool::Marker, Tool::Point, Tool::Select] {
            let mut m1 = Style::default();
            m1.fill = [20, 60, 230, 255];
            m1.border_color = [255, 230, 0, 255];
            let mut m2 = Style::default();
            m2.fill = [230, 20, 20, 255];
            if let Some(doc) = app.doc.as_mut() {
                doc.annotations.retain(|a| a.id < 905 || a.id > 908);
                doc.annotations.push(Annotation::new(905, Shape::Marker { center: P::new(600.0, 900.0), radius: 30.0, number: 3 }, m1.clone()));
                doc.annotations.push(Annotation::new(906, Shape::Marker { center: P::new(800.0, 900.0), radius: 12.0, number: 0 }, m2));
            }
            app.tool = tool;
            app.selection.clear();
            app.clone_props = Some(None);
            d.idle(&mut app, 2);
            let a = crate::canvas::to_screen(&app, P::new(600.0, 900.0));
            let b = crate::canvas::to_screen(&app, P::new(800.0, 900.0));
            d.click(&mut app, a);
            d.click(&mut app, b);
            let got = app.doc.as_ref().and_then(|x| x.annotations.iter().find(|a| a.id == 906)).map(|a| a.style.fill);
            let n = app.doc.as_ref().map(|x| x.annotations.len()).unwrap_or(0);
            check(&format!("Clone properties marker → point ({tool:?} tool)"), got == Some(m1.fill), format!("{got:?}, {n} objects"));
            let shape = app.doc.as_ref().and_then(|x| x.annotations.iter().find(|a| a.id == 906)).map(|a| a.shape.clone());
            let ok = matches!(shape, Some(Shape::Marker { radius, number: 0, .. }) if (radius - 30.0).abs() < 1e-3);
            check(&format!("Clone properties copies the size, keeps the number ({tool:?} tool)"), ok, format!("{shape:?}"));
        }
        // Renumber all: markers and numbered notes, in order, in the shown style,
        // and it stays that way while one of them is selected.
        {
            use crate::annot::NumberStyle;
            if let Some(doc) = app.doc.as_mut() {
                doc.annotations.retain(|a| a.id < 905 || a.id > 913);
                let mut note = Style::default();
                note.number = Some(40);
                for (id, n) in [(909u64, 7u32), (910, 3), (912, 12)] {
                    doc.annotations.push(Annotation::new(id, Shape::Marker { center: P::new(300.0 + id as f32 * 0.5, 1000.0), radius: 20.0, number: n }, Style::default()));
                }
                // A rectangle with a leftover (invisible) number must not take one.
                doc.annotations.push(Annotation::new(913, Shape::Rect { rect: R { x: 50.0, y: 50.0, w: 60.0, h: 40.0 } }, note.clone()));
                doc.annotations.push(Annotation::new(911, Shape::Text { rect: R { x: 1000.0, y: 900.0, w: 200.0, h: 80.0 }, text: "note".into() }, note));
                doc.annotations.push(Annotation::new(908, Shape::Marker { center: P::new(1300.0, 1000.0), radius: 8.0, number: 0 }, Style::default()));
            }
            app.tool = Tool::Select;
            app.selection = vec![910];
            d.idle(&mut app, 2);
            app.renumber_all(NumberStyle::Letters);
            d.idle(&mut app, 4);
            let nums: Vec<(u64, String)> = app
                .doc
                .as_ref()
                .map(|x| {
                    x.annotations
                        .iter()
                        .filter(|a| (908..=912).contains(&a.id))
                        .map(|a| match &a.shape {
                            Shape::Marker { number, .. } => (a.id, format!("{}{}", number, if *number > 0 { a.style.number_style.format(*number) } else { "-".into() })),
                            _ => (a.id, format!("{:?}{}", a.style.number, a.style.number.map(|n| a.style.number_style.format(n)).unwrap_or_default())),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let want = vec![(909, "1A".to_string()), (910, "2B".into()), (912, "3C".into()), (911, "Some(4)D".into()), (908, "0-".into())];
            check("Renumber all: in order, in the chosen style, points untouched", nums == want, format!("{nums:?}"));
            let rect_num = app.doc.as_ref().and_then(|x| x.annotations.iter().find(|a| a.id == 913)).map(|a| a.style.number);
            check("Renumber all skips objects that show no number", rect_num == Some(None), format!("{rect_num:?}"));
            // A new rectangle never uses up a number, even if the defaults carry one.
            let before_next = app.next_marker_number();
            app.s.ann_style.number = Some(1);
            app.tool = Tool::Rect;
            let (ra, rb) = (crate::canvas::to_screen(&app, P::new(1300.0, 300.0)), crate::canvas::to_screen(&app, P::new(1450.0, 420.0)));
            d.drag(&mut app, ra, rb);
            let last = app.doc.as_ref().and_then(|x| x.annotations.last().cloned());
            check("new shapes do not take marker numbers", app.next_marker_number() == before_next && last.map(|a| a.style.number.is_none()).unwrap_or(false), format!("next {before_next} → {}", app.next_marker_number()));
            app.s.ann_style.number = None;
            app.tool = Tool::Select;
            check("Renumber all: new markers follow on", app.next_marker_number() == 5 && app.s.numbering == NumberStyle::Letters, format!("next {}", app.next_marker_number()));
            app.selection.clear();
        }
        app.tool = Tool::Select;

        // Shift while turning the rotation handle: 15° steps.
        app.selection = vec![901];
        d.idle(&mut app, 2);
        let a = app.doc.as_ref().and_then(|x| x.annotations.iter().find(|a| a.id == 901)).cloned().unwrap();
        let handles = crate::annot::handles(&a, 26.0 / app.view.zoom);
        if let Some((_, hp)) = handles.iter().find(|(h, _)| *h == crate::annot::Handle::Rotate) {
            let start = crate::canvas::to_screen(&app, *hp);
            let c = crate::canvas::to_screen(&app, a.frame().center());
            // About 23° clockwise.
            let ang = 23f32.to_radians();
            let r = start.distance(c);
            let end = pos2(c.x + r * ang.sin(), c.y - r * ang.cos());
            d.mods = Modifiers::SHIFT;
            d.frame(&mut app, vec![Event::PointerMoved(start)]);
            d.frame(&mut app, vec![Event::PointerButton { pos: start, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::SHIFT }]);
            for i in 1..=10 {
                let p = start + (end - start) * (i as f32 / 10.0);
                d.frame(&mut app, vec![Event::PointerMoved(p)]);
            }
            d.frame(&mut app, vec![Event::PointerButton { pos: end, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::SHIFT }]);
            d.mods = Modifiers::NONE;
            d.idle(&mut app, 2);
        }
        let rot = app.doc.as_ref().and_then(|x| x.annotations.iter().find(|a| a.id == 901)).map(|a| a.rotation).unwrap_or(0.0);
        check("Shift + rotation handle turns in 15° steps", rot != 0.0 && (rot / 15.0 - (rot / 15.0).round()).abs() < 1e-3, format!("{rot}°"));

        // Ctrl+click adds to the selection; Shift+click just selects that object.
        {
            let click_with = |d: &mut Driver, app: &mut App, p: Pos2, mods: Modifiers| {
                d.mods = mods;
                d.frame(app, vec![Event::PointerMoved(p)]);
                d.frame(app, vec![Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: mods }]);
                d.frame(app, vec![Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: false, modifiers: mods }]);
                d.idle(app, 2);
                d.mods = Modifiers::NONE;
            };
            app.tool = Tool::Select;
            app.selection.clear();
            d.idle(&mut app, 2);
            let p1 = crate::canvas::to_screen(&app, P::new(350.0, 300.0));
            let p2 = crate::canvas::to_screen(&app, P::new(900.0, 700.0));
            click_with(&mut d, &mut app, p1, Modifiers::NONE);
            click_with(&mut d, &mut app, p2, Modifiers::CTRL);
            let ctrl_sel = app.selection.clone();
            click_with(&mut d, &mut app, p1, Modifiers::SHIFT);
            let shift_sel = app.selection.clone();
            check("Ctrl+click selects several objects", ctrl_sel.len() == 2 && ctrl_sel.contains(&901) && ctrl_sel.contains(&902), format!("{ctrl_sel:?}"));
            check("Shift+click selects just that object", shift_sel == vec![901], format!("{shift_sel:?}"));
            app.selection.clear();
        }

        // The size values in Edit do not depend on the interface being shown.
        let u1 = app.unit();
        app.chrome_hidden = !app.chrome_hidden;
        app.s.show_adjust_panel = !app.s.show_adjust_panel;
        d.idle(&mut app, 4);
        let u2 = app.unit();
        app.chrome_hidden = !app.chrome_hidden;
        app.s.show_adjust_panel = !app.s.show_adjust_panel;
        d.idle(&mut app, 2);
        check("thickness / size values unchanged when the interface hides", (u1 - u2).abs() < 1e-6, format!("{u1} vs {u2}"));
    }

    // Every file choice goes through the image browser.
    {
        let ctx = d.ctx.clone();
        let dir_before = app.folder_dir.clone();
        let n_before = app.folder.len();
        app.pick_folder("Folder for collages", Some(std::env::temp_dir()), |a, _, p| a.s.collage.folder = Some(p));
        d.idle(&mut app, 3);
        check("choosing a folder opens the image browser", app.show_browser && app.picking(), String::new());
        let chosen = dir.to_path_buf();
        app.finish_pick(&ctx, Some(vec![chosen.clone()]));
        d.idle(&mut app, 2);
        check(
            "the choice is used and the viewer's folder is kept",
            app.s.collage.folder.as_ref() == Some(&chosen) && app.folder_dir == dir_before && app.folder.len() == n_before && !app.picking(),
            format!("{:?}", app.s.collage.folder),
        );
        app.s.collage.folder = None;
        app.pick("Open NinjaSight project", crate::browser::PickKind::Open { multi: false, exts: vec!["pvp".into()] }, None, |a, _, _| a.s.collage.folder = Some("WRONG".into()));
        d.idle(&mut app, 2);
        d.key(&mut app, egui::Key::Escape, Modifiers::NONE);
        check("Esc cancels a choice without using it", !app.picking() && app.s.collage.folder.is_none() && app.doc.is_some(), String::new());
    }

    // Collage "as arranged on screen" includes the picture in the centre.
    app.mode = Mode::View;
    d.idle(&mut app, 3);
    let m = crate::slides::main_on_screen(&app);
    check("collage as arranged sees the centre picture", m.map(|m| m.uv.width() > 0.99 && m.screen.width() > 100.0).unwrap_or(false), format!("{:?}", m.map(|m| (m.screen, m.uv))));

    // Rotation in the viewer is undoable.
    app.mode = Mode::View;
    d.idle(&mut app, 3);
    let before = app.doc.as_ref().map(|x| x.display.dimensions()).unwrap_or_default();
    d.frame(&mut app, vec![Event::Key { key: egui::Key::R, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    d.idle(&mut app, 2);
    let rotated = app.doc.as_ref().map(|x| x.display.dimensions()).unwrap_or_default();
    d.frame(&mut app, vec![Event::Key { key: egui::Key::Z, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::CTRL }]);
    d.idle(&mut app, 2);
    let back = app.doc.as_ref().map(|x| x.display.dimensions()).unwrap_or_default();
    check("rotation can be undone", rotated == (before.1, before.0) && back == before, format!("{before:?} -> {rotated:?} -> {back:?}"));

    // Screenshot of an area: drag on the frozen screen, then Enter.
    {
        use crate::screenshot::Stage;
        let full = image::RgbaImage::from_pixel(1600, 1000, image::Rgba([90, 120, 200, 255]));
        let ci = egui::ColorImage::from_rgba_unmultiplied([1600, 1000], full.as_raw());
        let tex = d.ctx.load_texture("test-shot", ci, egui::TextureOptions::LINEAR);
        app.shot.stage = Stage::Area { full: std::sync::Arc::new(full), tex, drag: None, last: None, snap: crate::shotnative::Snap::Free, adjust: None, keep_ratio: false };
        d.idle(&mut app, 3);
        d.drag(&mut app, pos2(300.0, 300.0), pos2(700.0, 553.0));
        let selected = matches!(&app.shot.stage, Stage::Area { last: Some(_), .. });
        check("screenshot area can be selected with the mouse", selected, String::new());
        let area = |app: &App| match &app.shot.stage {
            Stage::Area { last: Some(r), .. } => Some(*r),
            _ => None,
        };
        let before = area(&app);
        // Drag inside the finished area: it moves, same size.
        d.drag(&mut app, pos2(500.0, 420.0), pos2(560.0, 450.0));
        let moved = area(&app);
        check(
            "finished screenshot area moves with a left drag inside it",
            matches!((before, moved), (Some(a), Some(b)) if ((b.min - a.min) - vec2(60.0, 30.0)).length() < 1.5 && (b.size() - a.size()).length() < 1.5),
            format!("{before:?} -> {moved:?}"),
        );
        // Drag the bottom-right grab point: it grows.
        if let Some(m) = moved {
            d.drag(&mut app, m.max, m.max + vec2(-40.0, -20.0));
        }
        let resized = area(&app);
        check(
            "bottom-right grab point resizes the screenshot area",
            matches!((moved, resized), (Some(a), Some(b)) if (a.min - b.min).length() < 1.5 && ((a.size() - b.size()) - vec2(40.0, 20.0)).length() < 1.5),
            format!("{moved:?} -> {resized:?}"),
        );
        // Back to the original size for the check below.
        if let Some(m) = resized {
            d.drag(&mut app, m.max, m.max + vec2(40.0, 20.0));
        }
        d.key(&mut app, egui::Key::Enter, Modifiers::NONE);
        let size = match &app.shot.stage {
            Stage::Result { img, .. } => Some(img.dimensions()),
            _ => None,
        };
        check("Enter keeps the selected area", size.map(|(w, h)| (390..=410).contains(&w) && (240..=270).contains(&h)).unwrap_or(false), format!("{size:?}"));
        d.key(&mut app, egui::Key::Escape, Modifiers::NONE);
        check("Esc closes the screenshot result", matches!(app.shot.stage, Stage::Idle), String::new());
    }

    // Esc never closes the program: picture → start screen.
    d.key(&mut app, egui::Key::Escape, Modifiers::NONE);
    let asked = app.confirm.is_some();
    if asked {
        // Unsaved changes: the question appears first; "Don't save" then goes home.
        app.confirm = None;
        app.perform(&d.ctx.clone(), crate::app::Pending::Home);
        d.idle(&mut app, 2);
    }
    check("Esc in the viewer goes back to the start screen", app.doc.is_none() && !app.allow_close, format!("doc open: {}, asked to save: {asked}, mode {:?}", app.doc.is_some(), app.mode));
    d.key(&mut app, egui::Key::Escape, Modifiers::NONE);
    check("Esc on the start screen after viewing pictures closes the program", app.allow_close, String::new());
    // The rest of the test goes on with the same window.
    app.allow_close = false;

    // Esc on the start screen at launch quits too.
    {
        let ctx_s = egui::Context::default();
        let o_s = StartOptions { files: vec![], screenshot: None, resize: false, batch: false, installer: false, annotate_demo: false, show: None, shot: None, edit: false, save_shot: None };
        let mut a_s = App::with_ctx(ctx_s.clone(), o_s);
        a_s.ui_test = true;
        a_s.recovery = None;
        let mut d_s = Driver { ctx: ctx_s, t: 0.0, mods: Modifiers::NONE };
        d_s.idle(&mut a_s, 3);
        d_s.key(&mut a_s, egui::Key::Escape, Modifiers::NONE);
        check("Esc on the initial splash closes the program", a_s.allow_close && a_s.doc.is_none(), String::new());
    }

    // Right-click "Resize with NinjaSight Pro" and "Batch resize" open those functions.
    {
        let args: Vec<std::ffi::OsString> = vec!["--resize".into(), dir.join("uitest.png").into_os_string()];
        let ctx2 = egui::Context::default();
        let mut a2 = App::with_ctx(ctx2.clone(), crate::parse_start(&args));
        a2.ui_test = true;
        a2.recovery = None;
        let mut d2 = Driver { ctx: ctx2, t: 0.0, mods: Modifiers::NONE };
        for _ in 0..400 {
            d2.idle(&mut a2, 1);
            if a2.doc.is_some() && a2.mode == Mode::Resize {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        check("right-click Resize opens the Resize panel", a2.doc.is_some() && a2.mode == Mode::Resize, format!("{:?}", a2.mode));

        let args: Vec<std::ffi::OsString> = vec!["--batch".into(), dir.to_path_buf().into_os_string()];
        let ctx3 = egui::Context::default();
        let mut a3 = App::with_ctx(ctx3.clone(), crate::parse_start(&args));
        a3.ui_test = true;
        a3.recovery = None;
        let mut d3 = Driver { ctx: ctx3, t: 0.0, mods: Modifiers::NONE };
        d3.idle(&mut a3, 3);
        check("right-click Batch resize opens the batch window with the folder", a3.batch.open && !a3.batch.items.is_empty(), format!("{} file(s) queued", a3.batch.items.len()));

        // Only some pictures chosen: the queue holds exactly those, not the whole folder.
        let pick = dir.join("batch-pick");
        let _ = std::fs::create_dir_all(&pick);
        let five: Vec<std::path::PathBuf> = (1..=5).map(|i| pick.join(format!("foto {i} è.png"))).collect();
        for p in &five {
            let _ = std::fs::copy(dir.join("uitest.png"), p);
        }
        let names = |a: &App| -> Vec<std::path::PathBuf> {
            let mut v: Vec<_> = a.batch.items.iter().map(|i| i.path.clone()).collect();
            v.sort();
            v
        };
        let args: Vec<std::ffi::OsString> = vec!["--batch".into(), five[1].clone().into_os_string(), five[3].clone().into_os_string()];
        let mut a3b = App::with_ctx(egui::Context::default(), crate::parse_start(&args));
        a3b.recovery = None;
        check("Batch resize started with 2 of 5 files queues exactly those 2", a3b.batch.open && names(&a3b) == vec![five[1].clone(), five[3].clone()], format!("{:?}", names(&a3b)));
        check("Batch resize started with 2 files has both selected", a3b.batch.selected.len() == 2 && a3b.batch.selected.contains(&0) && a3b.batch.selected.contains(&1), format!("{:?}", a3b.batch.selected));
        // The viewer's Batch resize with 2 pictures ticked in the image browser.
        a3b.batch.items.clear();
        a3b.batch.selected.clear();
        a3b.folder_dir = Some(pick.clone());
        a3b.browser.selected.insert(five[0].clone());
        a3b.browser.selected.insert(five[4].clone());
        a3b.open_batch_for_choice();
        check("viewer Batch resize with 2 of 5 ticked queues exactly those 2", names(&a3b) == vec![five[0].clone(), five[4].clone()], format!("{:?}", names(&a3b)));
        a3b.batch.items.clear();
        a3b.browser.selected.clear();
        a3b.open_batch_for_choice();
        check("viewer Batch resize with nothing ticked queues the whole folder", a3b.batch.items.len() == 5, format!("{}", a3b.batch.items.len()));

        let args: Vec<std::ffi::OsString> = vec!["--shot".into(), "menu".into()];
        let ctx4 = egui::Context::default();
        let mut a4 = App::with_ctx(ctx4.clone(), crate::parse_start(&args));
        a4.ui_test = true;
        let mut d4 = Driver { ctx: ctx4, t: 0.0, mods: Modifiers::NONE };
        d4.idle(&mut a4, 5);
        check("desktop right-click Screenshot › Choose opens the screenshot menu", a4.shot.menu_open, String::new());

        let args: Vec<std::ffi::OsString> = vec!["--show".into(), "dups".into(), dir.to_path_buf().into_os_string()];
        let ctx5 = egui::Context::default();
        let mut a5 = App::with_ctx(ctx5.clone(), crate::parse_start(&args));
        a5.ui_test = true;
        a5.recovery = None;
        let mut d5 = Driver { ctx: ctx5, t: 0.0, mods: Modifiers::NONE };
        d5.idle(&mut a5, 5);
        let canon = std::fs::canonicalize(dir).map(crate::app::strip_unc).unwrap_or(dir.to_path_buf());
        check(
            "folder right-click Find duplicates opens the search with that folder",
            a5.dups.open && a5.dups.opts.folders.contains(&canon) && a5.doc.is_none() && a5.loading.is_none(),
            format!("{:?}", a5.dups.opts.folders),
        );
        // Comparison grid: a copy is found, shown side by side and zoomed together.
        let _ = std::fs::copy(dir.join("uitest.png"), dir.join("uitest_copy.png"));
        a5.dups.opts.criteria = vec![crate::duplicates::Criterion::Identical];
        a5.dups.opts.recursive = false;
        a5.dups.start_now = true;
        for _ in 0..600 {
            d5.idle(&mut a5, 1);
            if !a5.dups.running() && !a5.dups.groups.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        let found = a5.dups.groups.first().map(|g| g.len()).unwrap_or(0);
        check("duplicate finder finds the copy", found == 2, format!("{} group(s)", a5.dups.groups.len()));
        a5.dups.grid_n = 2;
        for _ in 0..200 {
            d5.idle(&mut a5, 1);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let left = d5.ctx.memory(|m| m.area_rect(egui::Id::unique("modes")));
        let _ = left;
        let grid = a5.view.canvas;
        check("comparison grid sits between the two side panels", grid.min.x > 150.0 && grid.max.x < 1450.0, format!("{grid:?}"));
        // Wheel over the first cell zooms every picture.
        let cell = egui::pos2(grid.min.x + grid.width() * 0.25, grid.center().y);
        d5.frame(&mut a5, vec![Event::PointerMoved(cell)]);
        d5.frame(&mut a5, vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, 120.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Modifiers::NONE }]);
        d5.idle(&mut a5, 20);
        check("wheel zooms the comparison grid", a5.dups.zoom > 1.05, format!("zoom {}", a5.dups.zoom));
        // Pages of the grid hold one group each (groups of 3, 2 and 6 with a grid of 4).
        {
            let fi = |s: &str| crate::duplicates::FileInfo { path: std::path::PathBuf::from(s), size: 1, modified: std::time::SystemTime::UNIX_EPOCH };
            let mut du = crate::dup_ui::DupUi::default();
            du.grid_n = 4;
            du.groups = vec![
                vec![fi("a1"), fi("a2"), fi("a3")],
                vec![fi("b1"), fi("b2")],
                vec![fi("c1"), fi("c2"), fi("c3"), fi("c4"), fi("c5"), fi("c6")],
            ];
            let pages = du.pages();
            let want = vec![(0, 0, 3), (1, 3, 2), (2, 5, 4), (2, 9, 2)];
            check("duplicate grid pages never mix groups", pages == want, format!("{pages:?}"));
            du.grid_start = 4;
            check("a picture inside a group shows that group's page", du.current_page() == Some((1, 3, 2)), format!("{:?}", du.current_page()));
        }
        for (n, cols, rows) in [(2, 2, 1), (6, 3, 2), (10, 4, 3), (16, 4, 4)] {
            let (c, r) = crate::dup_ui::grid_shape(n);
            check(&format!("grid of {n} pictures is {cols} x {rows}"), c == cols && r == rows, format!("{c} x {r}"));
        }
        let _ = std::fs::remove_file(dir.join("uitest_copy.png"));

        // Thumbnail right-click menu stays open while the mouse moves onto it.
        let _ = std::fs::copy(dir.join("uitest.png"), dir.join("uitest_b.png"));
        let ctx6 = egui::Context::default();
        let o6 = StartOptions { files: vec![dir.join("uitest.png")], screenshot: None, resize: false, batch: false, installer: false, annotate_demo: false, show: None, shot: None, edit: false, save_shot: None };
        let mut a6 = App::with_ctx(ctx6.clone(), o6);
        a6.ui_test = true;
        a6.recovery = None;
        a6.s.show_thumbstrip = true;
        a6.s.toolbar_autohide = false;
        let mut d6 = Driver { ctx: ctx6, t: 0.0, mods: Modifiers::NONE };
        for _ in 0..400 {
            d6.idle(&mut a6, 1);
            if a6.doc.is_some() && a6.folder.len() > 1 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        d6.idle(&mut a6, 30);
        let strip = d6.ctx.memory(|m| m.area_rect(egui::Id::unique("thumbstrip")));
        // Dragging the strip to the left shows the next picture (~1.5 thumbnail steps;
        // at full growth the step is about 111 points).
        let mut dragged = false;
        if let Some(s) = strip {
            let p = s.center();
            let before = a6.index();
            d6.drag(&mut a6, p, p - vec2(165.0, 0.0));
            d6.idle(&mut a6, 4);
            dragged = before.is_some() && a6.index() != before;
        }
        check("dragging the thumbnail strip shows the next picture", dragged, format!("index {:?}", a6.index()));
        let mut kept = false;
        let mut used = false;
        if let Some(s) = strip {
            let p = s.center();
            d6.frame(&mut a6, vec![Event::PointerMoved(p)]);
            d6.frame(&mut a6, vec![Event::PointerButton { pos: p, button: PointerButton::Secondary, pressed: true, modifiers: Modifiers::NONE }]);
            d6.frame(&mut a6, vec![Event::PointerButton { pos: p, button: PointerButton::Secondary, pressed: false, modifiers: Modifiers::NONE }]);
            d6.idle(&mut a6, 3);
            if let Some(m) = d6.ctx.memory(|mm| mm.area_rect(egui::Id::unique("strip-menu"))) {
                // Move slowly from the thumbnail onto the menu's button (bottom of the menu).
                let target = egui::pos2(m.center().x, m.max.y - 16.0);
                for k in 1..=15 {
                    let q = p + (target - p) * (k as f32 / 15.0);
                    d6.frame(&mut a6, vec![Event::PointerMoved(q)]);
                }
                kept = a6.strip_menu.is_some();
                let before = a6.slides.list.len();
                d6.click(&mut a6, target);
                used = a6.slides.list.len() > before && a6.strip_menu.is_none();
            }
        }
        check("thumbnail menu stays open while the mouse moves onto it", kept, format!("strip {strip:?}"));
        check("thumbnail menu: Open as slide window works", used, String::new());

        // Spherical view (thumbnail menu › Spherical view 360°): Ctrl + left drag looks around.
        if let Some(cur) = a6.current.clone() {
            let ctx_c = d6.ctx.clone();
            crate::sphere::open(&mut a6, &ctx_c, cur, crate::sphere::Span::Full360);
        }
        d6.idle(&mut a6, 3);
        let on = crate::sphere::active(&a6);
        check("spherical view 360° opens on the current picture", on, format!("sphere {}", a6.sphere.is_some()));
        let c = a6.view.canvas.center();
        // A plain left drag (no Ctrl needed) turns the view.
        d6.drag(&mut a6, c, c + vec2(-200.0, 80.0));
        let (yaw, pitch) = a6.sphere.as_ref().map(|s| (s.yaw, s.pitch)).unwrap_or((0.0, 0.0));
        check("left drag looks around in the spherical view", yaw > 0.2 && pitch > 0.05, format!("yaw {yaw:.3}, pitch {pitch:.3}"));
        d6.frame(&mut a6, vec![Event::PointerMoved(c)]);
        d6.frame(&mut a6, vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, 120.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Modifiers::NONE }]);
        d6.idle(&mut a6, 20);
        let fov = a6.sphere.as_ref().map(|s| s.fov).unwrap_or(0.0);
        check("wheel zooms the spherical view", fov < crate::sphere::FOV_DEFAULT - 1.0, format!("field {fov:.1}°"));
        d6.key(&mut a6, egui::Key::Escape, Modifiers::NONE);
        check("Esc leaves the spherical view and keeps the picture", a6.sphere.is_none() && a6.doc.is_some(), String::new());

        // Image browser: an unreadable file gets a still "no preview" (it was reloaded on every frame).
        {
            let bad = dir.join("uitest_broken.jpg");
            let _ = std::fs::write(&bad, b"this is not a picture");
            a6.show_browser = true;
            a6.browser.show_preview = true;
            a6.browser.preview = Some(bad.clone());
            for _ in 0..60 {
                d6.idle(&mut a6, 1);
                if a6.browser.preview_given_up(&bad) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            d6.idle(&mut a6, 5);
            check("browser: an unreadable file is not reloaded endlessly", a6.browser.preview_given_up(&bad), String::new());
            a6.show_browser = false;
            a6.browser.preview = None;
            d6.idle(&mut a6, 2);
            let _ = std::fs::remove_file(&bad);
        }
        let _ = std::fs::remove_file(dir.join("uitest_b.png"));
    }

    // Hidden interface: the close X appears only near the top-right corner.
    {
        app.mode = Mode::View;
        app.chrome_hidden = true;
        app.close_btn_rect = Some(Rect::from_min_size(pos2(1500.0, 10.0), vec2(34.0, 34.0)));
        let id = egui::Id::unique("hidden-close");
        d.frame(&mut app, vec![Event::PointerMoved(pos2(300.0, 700.0))]);
        d.idle(&mut app, 15);
        let away = d.ctx.memory(|m| m.area_rect(id));
        check("hidden interface: no close X far from the top-right corner", away.is_none(), format!("{away:?}"));
        d.frame(&mut app, vec![Event::PointerMoved(pos2(1560.0, 30.0))]);
        d.idle(&mut app, 15);
        let r = d.ctx.memory(|m| m.area_rect(id));
        let x = app.close_btn_rect.unwrap_or(Rect::NOTHING);
        check(
            "hidden interface: the close X is there, on the normal close button",
            r.map(|r| (r.center() - x.center()).length() < 2.0).unwrap_or(false),
            format!("{r:?} vs {x:?}"),
        );
        app.chrome_hidden = false;
        d.idle(&mut app, 2);
    }
    println!("\n{pass} passed, {fail} failed");
    if fail == 0 { 0 } else { 1 }
}
