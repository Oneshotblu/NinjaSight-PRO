//! Font catalogue (Windows system fonts), loading and text layout shared by the
//! on-screen text rendering and the exporter, so both look identical.

use ab_glyph::{Font, FontVec, GlyphId, PxScale, ScaleFont};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

/// family -> [regular, bold, italic, bold italic]
const CATALOG: &[(&str, [&str; 4])] = &[
    ("Segoe UI", ["segoeui.ttf", "segoeuib.ttf", "segoeuii.ttf", "segoeuiz.ttf"]),
    ("Arial", ["arial.ttf", "arialbd.ttf", "ariali.ttf", "arialbi.ttf"]),
    ("Calibri", ["calibri.ttf", "calibrib.ttf", "calibrii.ttf", "calibriz.ttf"]),
    ("Verdana", ["verdana.ttf", "verdanab.ttf", "verdanai.ttf", "verdanaz.ttf"]),
    ("Tahoma", ["tahoma.ttf", "tahomabd.ttf", "tahoma.ttf", "tahomabd.ttf"]),
    ("Trebuchet MS", ["trebuc.ttf", "trebucbd.ttf", "trebucit.ttf", "trebucbi.ttf"]),
    ("Georgia", ["georgia.ttf", "georgiab.ttf", "georgiai.ttf", "georgiaz.ttf"]),
    ("Times New Roman", ["times.ttf", "timesbd.ttf", "timesi.ttf", "timesbi.ttf"]),
    ("Consolas", ["consola.ttf", "consolab.ttf", "consolai.ttf", "consolaz.ttf"]),
    ("Courier New", ["cour.ttf", "courbd.ttf", "couri.ttf", "courbi.ttf"]),
    ("Comic Sans MS", ["comic.ttf", "comicbd.ttf", "comici.ttf", "comicz.ttf"]),
    ("Impact", ["impact.ttf", "impact.ttf", "impact.ttf", "impact.ttf"]),
];

pub fn fonts_dir() -> PathBuf {
    let win = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Windows"));
    win.join("Fonts")
}

fn file_for(family: &str, bold: bool, italic: bool) -> Option<PathBuf> {
    let idx = match (bold, italic) {
        (false, false) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (true, true) => 3,
    };
    if let Some((_, files)) = CATALOG.iter().find(|(n, _)| n.eq_ignore_ascii_case(family)) {
        let dir = fonts_dir();
        let p = dir.join(files[idx]);
        if p.exists() {
            return Some(p);
        }
        let p = dir.join(files[0]);
        if p.exists() {
            return Some(p);
        }
    }
    // Any other font installed on the computer.
    let sys = system_fonts();
    let files = sys.iter().find(|(n, _)| n.eq_ignore_ascii_case(family)).map(|(_, f)| f)?;
    files[idx].clone().or_else(|| files[0].clone()).or_else(|| files.iter().flatten().next().cloned())
}

/// Every font family installed in Windows (all users and this user), read from
/// the registry: family -> [regular, bold, italic, bold italic].
pub fn system_fonts() -> &'static std::collections::BTreeMap<String, [Option<PathBuf>; 4]> {
    static S: OnceLock<std::collections::BTreeMap<String, [Option<PathBuf>; 4]>> = OnceLock::new();
    S.get_or_init(|| {
        let mut map: std::collections::BTreeMap<String, [Option<PathBuf>; 4]> = std::collections::BTreeMap::new();
        #[cfg(windows)]
        {
            use winreg::RegKey;
            use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
            let dir = fonts_dir();
            for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
                let Ok(k) = RegKey::predef(root).open_subkey("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Fonts") else { continue };
                for (name, value) in k.enum_values().flatten() {
                    let file = value.to_string();
                    let file = file.trim_matches(char::from(0)).trim().to_string();
                    let lower = file.to_ascii_lowercase();
                    if !(lower.ends_with(".ttf") || lower.ends_with(".otf") || lower.ends_with(".ttc")) {
                        continue;
                    }
                    let path = if file.contains('\\') { PathBuf::from(&file) } else { dir.join(&file) };
                    // "Cambria & Cambria Math (TrueType)" -> "Cambria"; "Arial Bold Italic (TrueType)" -> Arial, bold+italic
                    let mut n = name.split(" (").next().unwrap_or(&name).to_string();
                    n = n.split(" & ").next().unwrap_or(&n).trim().to_string();
                    let mut bold = false;
                    let mut italic = false;
                    loop {
                        let l = n.to_ascii_lowercase();
                        if let Some(s) = ["italic", "oblique"].iter().find(|s| l.ends_with(&format!(" {s}"))) {
                            italic = true;
                            n.truncate(n.len() - s.len() - 1);
                        } else if l.ends_with(" bold") {
                            bold = true;
                            n.truncate(n.len() - 5);
                        } else if l.ends_with(" regular") {
                            n.truncate(n.len() - 8);
                        } else {
                            break;
                        }
                    }
                    let n = n.trim().to_string();
                    if n.is_empty() {
                        continue;
                    }
                    let idx = (bold as usize) + 2 * (italic as usize);
                    let e = map.entry(n).or_default();
                    if e[idx].is_none() {
                        e[idx] = Some(path);
                    }
                }
            }
        }
        map
    })
}

/// Families installed on this computer: the usual Windows fonts first, then
/// every other system font in alphabetical order.
pub fn families() -> &'static Vec<String> {
    static F: OnceLock<Vec<String>> = OnceLock::new();
    F.get_or_init(|| {
        let dir = fonts_dir();
        let mut v: Vec<String> = CATALOG.iter().filter(|(_, files)| dir.join(files[0]).exists()).map(|(n, _)| n.to_string()).collect();
        for (n, files) in system_fonts() {
            if files.iter().flatten().next().is_some() && !v.iter().any(|x| x.eq_ignore_ascii_case(n)) {
                v.push(n.clone());
            }
        }
        v
    })
}

/// The `n` most used fonts that are installed.
pub fn top_fonts(usage: &std::collections::BTreeMap<String, u32>, n: usize) -> Vec<String> {
    let mut top: Vec<(&String, &u32)> = usage.iter().filter(|(n, _)| families().iter().any(|f| f == *n)).collect();
    top.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    top.into_iter().take(n).map(|(n, _)| n.clone()).collect()
}

/// Quick buttons for the most used fonts (top of the Edit property bar).
pub fn quick_fonts(ui: &mut eframe::egui::Ui, font: &mut String, usage: &mut std::collections::BTreeMap<String, u32>) -> bool {
    let mut changed = false;
    for f in top_fonts(usage, 3) {
        let short: String = f.chars().take(14).collect();
        if ui.selectable_label(*font == f, eframe::egui::RichText::new(short).size(12.0)).on_hover_text(format!("{f} (one of your most used fonts)")).clicked() && *font != f {
            *font = f.clone();
            *usage.entry(f).or_insert(0) += 1;
            changed = true;
        }
    }
    changed
}

/// Font picker: the 3 most used fonts on top, then every system font (with a
/// search box). Counts the choice in `usage`. Returns true when it changed.
pub fn font_combo(ui: &mut eframe::egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, font: &mut String, usage: &mut std::collections::BTreeMap<String, u32>, width: f32) -> bool {
    use eframe::egui;
    let before = font.clone();
    let top = top_fonts(usage, 3);
    let search_id = egui::Id::unique(("font-search", &id));
    let open_id = egui::Id::unique(("font-popup-open", &id));
    let mut short: String = font.chars().take(22).collect();
    if font.chars().count() > 22 {
        short.push('…');
    }
    let resp = ui.add(egui::Button::new(format!("{short}  ▾")).min_size(egui::vec2(width, 0.0))).on_hover_text(font.as_str());
    // A popup that stays open while typing in the search box (it closes on a
    // choice or a click outside).
    let shown = egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(width.max(240.0));
        let first = !ui.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
        ui.data_mut(|d| d.insert_temp(open_id, true));
        let mut q: String = ui.data_mut(|d| d.get_temp::<String>(search_id).unwrap_or_default());
        let te = ui.add(egui::TextEdit::singleline(&mut q).hint_text("Search system fonts…").desired_width(f32::INFINITY));
        if first {
            te.request_focus();
        }
        ui.data_mut(|d| d.insert_temp(search_id, q.clone()));
        let ql = q.to_lowercase();
        let mut chosen: Option<String> = None;
        egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            if !top.is_empty() && ql.is_empty() {
                ui.label(egui::RichText::new("Most used").size(11.0).weak());
                for f in &top {
                    if ui.selectable_label(*font == *f, egui::RichText::new(f.as_str()).strong()).clicked() {
                        chosen = Some(f.clone());
                    }
                }
                ui.separator();
            }
            let n = families().iter().filter(|f| ql.is_empty() || f.to_lowercase().contains(&ql)).count();
            ui.label(egui::RichText::new(format!("All fonts ({n})")).size(11.0).weak());
            for f in families() {
                if !ql.is_empty() && !f.to_lowercase().contains(&ql) {
                    continue;
                }
                if ui.selectable_label(*font == *f, f.as_str()).clicked() {
                    chosen = Some(f.clone());
                }
            }
        });
        if let Some(f) = chosen {
            *font = f;
            ui.close();
        }
    });
    if shown.is_none() {
        ui.data_mut(|d| {
            d.insert_temp(open_id, false);
            d.remove::<String>(search_id);
        });
    }
    if *font != before {
        *usage.entry(font.clone()).or_insert(0) += 1;
        true
    } else {
        false
    }
}

type Key = (String, bool, bool);

struct Cache {
    bytes: HashMap<Key, Option<Arc<Vec<u8>>>>,
    fonts: HashMap<Key, Option<Arc<FontVec>>>,
}

fn cache() -> &'static Mutex<Cache> {
    static C: OnceLock<Mutex<Cache>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(Cache { bytes: HashMap::new(), fonts: HashMap::new() }))
}

/// Raw font file bytes (also handed to egui for in-place editing).
pub fn font_bytes(family: &str, bold: bool, italic: bool) -> Option<Arc<Vec<u8>>> {
    let key = (family.to_string(), bold, italic);
    let mut c = cache().lock().unwrap();
    if let Some(v) = c.bytes.get(&key) {
        return v.clone();
    }
    let mut v = file_for(family, bold, italic).and_then(|p| std::fs::read(p).ok()).map(Arc::new);
    if v.is_none() {
        for fb in ["Segoe UI", "Arial", "Tahoma", "Verdana"] {
            if let Some(b) = file_for(fb, bold, italic).and_then(|p| std::fs::read(p).ok()) {
                v = Some(Arc::new(b));
                break;
            }
        }
    }
    c.bytes.insert(key, v.clone());
    v
}

pub fn font(family: &str, bold: bool, italic: bool) -> Option<Arc<FontVec>> {
    let key = (family.to_string(), bold, italic);
    {
        let c = cache().lock().unwrap();
        if let Some(f) = c.fonts.get(&key) {
            return f.clone();
        }
    }
    let f = font_bytes(family, bold, italic)
        .and_then(|b| FontVec::try_from_vec((*b).clone()).ok())
        .map(Arc::new);
    cache().lock().unwrap().fonts.insert(key, f.clone());
    f
}

/// ab_glyph scale for an em size in pixels.
pub fn px_scale(font: &FontVec, em_px: f32) -> PxScale {
    let upem = font.units_per_em().unwrap_or(1000.0);
    let h = font.height_unscaled();
    PxScale::from(em_px * h / upem)
}

pub struct Line {
    pub glyphs: Vec<(GlyphId, f32)>,
    pub width: f32,
}

pub struct Layout {
    pub lines: Vec<Line>,
    pub line_height: f32,
    pub ascent: f32,
    pub scale: PxScale,
}

impl Layout {
    pub fn height(&self) -> f32 {
        self.lines.len().max(1) as f32 * self.line_height
    }
    pub fn max_width(&self) -> f32 {
        self.lines.iter().map(|l| l.width).fold(0.0, f32::max)
    }
}

/// Word-wrapping layout. `max_w` in the same pixel unit as `em_px`.
pub fn layout(font: &FontVec, em_px: f32, text: &str, max_w: f32) -> Layout {
    let scale = px_scale(font, em_px.max(1.0));
    let sf = font.as_scaled(scale);
    let line_height = sf.ascent() - sf.descent() + sf.line_gap();
    let ascent = sf.ascent();
    let mut lines = Vec::new();
    let max_w = max_w.max(em_px);

    let measure = |s: &str| -> f32 {
        let mut w = 0.0;
        let mut prev: Option<GlyphId> = None;
        for ch in s.chars() {
            let g = sf.glyph_id(ch);
            if let Some(p) = prev {
                w += sf.kern(p, g);
            }
            w += sf.h_advance(g);
            prev = Some(g);
        }
        w
    };
    let build = |s: &str| -> Line {
        let mut glyphs = Vec::new();
        let mut x = 0.0;
        let mut prev: Option<GlyphId> = None;
        for ch in s.chars() {
            let g = sf.glyph_id(ch);
            if let Some(p) = prev {
                x += sf.kern(p, g);
            }
            glyphs.push((g, x));
            x += sf.h_advance(g);
            prev = Some(g);
        }
        Line { glyphs, width: x }
    };

    for para in text.split('\n') {
        let para = para.trim_end_matches('\r');
        if para.is_empty() {
            lines.push(Line { glyphs: vec![], width: 0.0 });
            continue;
        }
        let mut current = String::new();
        for word in para.split_inclusive(' ') {
            let candidate = format!("{current}{word}");
            if measure(candidate.trim_end()) <= max_w || current.is_empty() {
                if current.is_empty() && measure(word.trim_end()) > max_w {
                    // Break a very long word by characters.
                    let mut chunk = String::new();
                    for ch in word.chars() {
                        let t = format!("{chunk}{ch}");
                        if measure(&t) > max_w && !chunk.is_empty() {
                            lines.push(build(&chunk));
                            chunk = ch.to_string();
                        } else {
                            chunk = t;
                        }
                    }
                    current = chunk;
                } else {
                    current = candidate;
                }
            } else {
                lines.push(build(current.trim_end()));
                current = word.to_string();
            }
        }
        lines.push(build(current.trim_end()));
    }
    if lines.is_empty() {
        lines.push(Line { glyphs: vec![], width: 0.0 });
    }
    Layout { lines, line_height, ascent, scale }
}
