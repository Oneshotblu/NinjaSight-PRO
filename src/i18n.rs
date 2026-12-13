//! Minimal localisation layer. English text is the key; other languages map
//! English strings to translations. Extra languages can be added as JSON files
//! (`lang/<code>.json`, an object of "English": "Translation") next to the
//! executable or in the settings folder.

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

struct State {
    lang: String,
    table: HashMap<String, String>,
}

fn state() -> &'static RwLock<State> {
    static S: OnceLock<RwLock<State>> = OnceLock::new();
    S.get_or_init(|| RwLock::new(State { lang: "en".into(), table: HashMap::new() }))
}

/// Built-in Italian translation of the most visible strings.
const IT: &[(&str, &str)] = &[
    ("Viewer", "Visualizza"),
    ("View", "Visualizza"),
    ("Find", "Trova"),
    ("Find duplicates", "Trova duplicati"),
    ("Screenshot", "Screenshot"),
    ("Recent projects", "Progetti recenti"),
    ("Annotate", "Annota"),
    ("Resize", "Ridimensiona"),
    ("Previous image", "Immagine precedente"),
    ("Next image", "Immagine successiva"),
    ("Zoom in", "Ingrandisci"),
    ("Zoom out", "Riduci"),
    ("Fit to window", "Adatta alla finestra"),
    ("Rotate", "Ruota"),
    ("Save", "Salva"),
    ("More options", "Altre opzioni"),
    ("Open image", "Apri immagine"),
    ("Open folder", "Apri cartella"),
    ("Open project", "Apri progetto"),
    ("Batch resize", "Ridimensionamento multiplo"),
    ("Settings", "Impostazioni"),
    ("Close", "Chiudi"),
    ("Export", "Esporta"),
    ("Undo", "Annulla"),
    ("Redo", "Ripeti"),
    ("Delete", "Elimina"),
    ("Text", "Testo"),
    ("Arrow", "Freccia"),
    ("Rectangle", "Rettangolo"),
    ("Ellipse", "Ellisse"),
    ("Line", "Linea"),
    ("Pen", "Penna"),
    ("Highlighter", "Evidenziatore"),
    ("Blur", "Sfoca"),
    ("Pixelate", "Pixel"),
    ("Select", "Seleziona"),
    ("Recent files", "File recenti"),
    ("Recent projects", "Progetti recenti"),
    ("Favorites", "Preferiti"),
    ("Fullscreen", "Schermo intero"),
    ("Objects", "Oggetti"),
    ("Language", "Lingua"),
];

pub fn set_language(code: &str) {
    let mut table: HashMap<String, String> = HashMap::new();
    if code == "it" {
        for (k, v) in IT {
            table.insert(k.to_string(), v.to_string());
        }
    }
    // External files override built-in strings.
    let mut dirs = vec![crate::settings::data_dir().join("lang")];
    if let Some(d) = crate::settings::exe_dir() {
        dirs.push(d.join("lang"));
    }
    for d in dirs {
        if let Ok(b) = std::fs::read(d.join(format!("{code}.json"))) {
            if let Ok(m) = serde_json::from_slice::<HashMap<String, String>>(&b) {
                table.extend(m);
            }
        }
    }
    let mut s = state().write().unwrap();
    s.lang = code.to_string();
    s.table = table;
}

pub fn languages() -> Vec<(String, String)> {
    let mut v = vec![("en".to_string(), "English".to_string()), ("it".to_string(), "Italiano".to_string())];
    let mut dirs = vec![crate::settings::data_dir().join("lang")];
    if let Some(d) = crate::settings::exe_dir() {
        dirs.push(d.join("lang"));
    }
    for d in dirs {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().map(|e| e == "json").unwrap_or(false) {
                    let code = p.file_stem().unwrap().to_string_lossy().to_string();
                    if !v.iter().any(|(c, _)| *c == code) {
                        v.push((code.clone(), code));
                    }
                }
            }
        }
    }
    v
}

/// Translates an English UI string.
pub fn tr(s: &str) -> String {
    let st = state().read().unwrap();
    if st.lang == "en" {
        return s.to_string();
    }
    st.table.get(s).cloned().unwrap_or_else(|| s.to_string())
}
