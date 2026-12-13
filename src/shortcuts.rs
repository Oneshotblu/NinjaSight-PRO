//! Configurable keyboard shortcuts.

use eframe::egui::{Key, Modifiers};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Action {
    Next,
    Prev,
    First,
    Last,
    Close,
    Fullscreen,
    ZoomIn,
    ZoomOut,
    Fit,
    Actual,
    RotateCw,
    RotateCcw,
    Annotate,
    Resize,
    Save,
    SaveAs,
    Open,
    OpenFolder,
    OpenProject,
    Export,
    Undo,
    Redo,
    Delete,
    ToggleChrome,
    Info,
    Thumbstrip,
    Browser,
    Batch,
    Settings,
    Duplicate,
    SelectAll,
    Group,
    Ungroup,
    BringForward,
    SendBackward,
    Copy,
    Paste,
    NewWindow,
    NextFrame,
    PrevFrame,
    Objects,
    Help,
    Screenshot,
    MoveMonitor,
    Find,
    Print,
}

impl Action {
    pub const ALL: &'static [Action] = &[
        Action::Next, Action::Prev, Action::First, Action::Last, Action::Close, Action::Fullscreen,
        Action::ZoomIn, Action::ZoomOut, Action::Fit, Action::Actual, Action::RotateCw, Action::RotateCcw,
        Action::Annotate, Action::Resize, Action::Save, Action::SaveAs, Action::Open, Action::OpenFolder,
        Action::OpenProject, Action::Export, Action::Undo, Action::Redo, Action::Delete, Action::ToggleChrome,
        Action::Info, Action::Thumbstrip, Action::Browser, Action::Batch, Action::Settings, Action::Duplicate,
        Action::SelectAll, Action::Group, Action::Ungroup, Action::BringForward, Action::SendBackward,
        Action::Copy, Action::Paste, Action::NewWindow, Action::NextFrame, Action::PrevFrame, Action::Objects,
        Action::Help, Action::Screenshot, Action::MoveMonitor, Action::Find, Action::Print,
    ];

    pub fn id(self) -> String {
        format!("{self:?}")
    }

    pub fn label(self) -> &'static str {
        match self {
            Action::Next => "Next image",
            Action::Prev => "Previous image",
            Action::First => "First image in folder",
            Action::Last => "Last image in folder",
            Action::Close => "Close viewer / cancel",
            Action::Fullscreen => "Toggle fullscreen",
            Action::ZoomIn => "Zoom in",
            Action::ZoomOut => "Zoom out",
            Action::Fit => "Fit image to window",
            Action::Actual => "Display at 100%",
            Action::RotateCw => "Rotate clockwise",
            Action::RotateCcw => "Rotate counterclockwise",
            Action::Annotate => "Enter / leave Edit mode (annotate and correct)",
            Action::Resize => "Resize image",
            Action::Save => "Save project",
            Action::SaveAs => "Save project as",
            Action::Open => "Open image or project",
            Action::OpenFolder => "Open folder",
            Action::OpenProject => "Open project",
            Action::Export => "Export",
            Action::Undo => "Undo",
            Action::Redo => "Redo",
            Action::Delete => "Delete selected annotation",
            Action::ToggleChrome => "Hide / show toolbars",
            Action::Info => "Show / hide information",
            Action::Thumbstrip => "Show / hide thumbnail strip",
            Action::Browser => "Image browser",
            Action::Batch => "Batch processor",
            Action::Settings => "Settings",
            Action::Duplicate => "Duplicate annotation",
            Action::SelectAll => "Select all annotations",
            Action::Group => "Group selected annotations",
            Action::Ungroup => "Ungroup",
            Action::BringForward => "Bring forward",
            Action::SendBackward => "Send backward",
            Action::Copy => "Copy annotations",
            Action::Paste => "Paste annotations",
            Action::NewWindow => "Open in a new window",
            Action::NextFrame => "Next frame (image sequences)",
            Action::PrevFrame => "Previous frame (image sequences)",
            Action::Objects => "Show / hide objects panel",
            Action::Help => "Keyboard shortcuts",
            Action::Screenshot => "Take a screenshot (also works system-wide)",
            Action::MoveMonitor => "Move the window to the next monitor",
            Action::Find => "Find duplicate files",
            Action::Print => "Print",
        }
    }

    pub fn defaults(self) -> Vec<&'static str> {
        match self {
            Action::Next => vec!["ArrowRight", "PageDown"],
            Action::Prev => vec!["ArrowLeft", "PageUp"],
            Action::First => vec!["Home"],
            Action::Last => vec!["End"],
            Action::Close => vec!["Escape"],
            Action::Fullscreen => vec!["F", "F11"],
            Action::ZoomIn => vec!["Plus", "Equals", "ArrowUp"],
            Action::ZoomOut => vec!["Minus", "ArrowDown"],
            Action::Fit => vec!["0"],
            Action::Actual => vec!["1"],
            Action::RotateCw => vec!["R"],
            Action::RotateCcw => vec!["Shift+R"],
            Action::Annotate => vec!["E"],
            Action::Resize => vec!["Ctrl+R"],
            Action::Save => vec!["Ctrl+S"],
            Action::SaveAs => vec!["Ctrl+Shift+S"],
            Action::Open => vec!["Ctrl+O"],
            Action::OpenFolder => vec!["Ctrl+Shift+O"],
            Action::OpenProject => vec!["Ctrl+P"],
            Action::Export => vec!["Ctrl+E"],
            Action::Undo => vec!["Ctrl+Z"],
            Action::Redo => vec!["Ctrl+Y", "Ctrl+Shift+Z"],
            Action::Delete => vec!["Delete"],
            Action::ToggleChrome => vec!["Space"],
            Action::Info => vec!["I"],
            Action::Thumbstrip => vec!["T"],
            Action::Browser => vec!["B"],
            Action::Batch => vec!["Ctrl+B"],
            Action::Settings => vec!["Ctrl+Comma"],
            Action::Duplicate => vec!["Ctrl+D"],
            Action::SelectAll => vec!["Ctrl+A"],
            Action::Group => vec!["Ctrl+G"],
            Action::Ungroup => vec!["Ctrl+Shift+G"],
            Action::BringForward => vec!["Ctrl+CloseBracket"],
            Action::SendBackward => vec!["Ctrl+OpenBracket"],
            Action::Copy => vec!["Ctrl+C"],
            Action::Paste => vec!["Ctrl+V"],
            Action::NewWindow => vec!["Ctrl+N"],
            Action::NextFrame => vec!["Ctrl+ArrowRight"],
            Action::PrevFrame => vec!["Ctrl+ArrowLeft"],
            Action::Objects => vec!["O"],
            Action::Help => vec!["F1"],
            Action::Screenshot => vec!["Ctrl+Shift+X"],
            Action::MoveMonitor => vec!["Ctrl+Shift+M"],
            Action::Find => vec!["Ctrl+F"],
            Action::Print => vec!["Ctrl+Shift+P"],
        }
    }
}

/// Normalised text for a key press, e.g. "Ctrl+Shift+S".
pub fn combo_text(key: Key, m: Modifiers) -> String {
    let mut s = String::new();
    if m.ctrl || m.command {
        s.push_str("Ctrl+");
    }
    if m.alt {
        s.push_str("Alt+");
    }
    if m.shift {
        s.push_str("Shift+");
    }
    let name = match key {
        Key::Num0 => "0".to_string(),
        Key::Num1 => "1".to_string(),
        Key::Num2 => "2".to_string(),
        Key::Num3 => "3".to_string(),
        Key::Num4 => "4".to_string(),
        Key::Num5 => "5".to_string(),
        Key::Num6 => "6".to_string(),
        Key::Num7 => "7".to_string(),
        Key::Num8 => "8".to_string(),
        Key::Num9 => "9".to_string(),
        k => k.name().to_string(),
    };
    s.push_str(&name);
    s
}

pub fn normalize(s: &str) -> String {
    let parts: Vec<String> = s.split('+').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
    if s.trim().ends_with("++") || s.trim() == "+" {
        // "Ctrl++" means Ctrl + Plus
        let mut m = parts.clone();
        m.push("Plus".into());
        return normalize(&m.join("+"));
    }
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut key = String::new();
    for p in parts {
        match p.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "cmd" => ctrl = true,
            "alt" => alt = true,
            "shift" => shift = true,
            _ => key = p,
        }
    }
    let key = match key.as_str() {
        "Esc" | "esc" => "Escape".to_string(),
        "Del" | "del" => "Delete".to_string(),
        "ArrowRight" => "Right".to_string(),
        "ArrowLeft" => "Left".to_string(),
        "ArrowUp" => "Up".to_string(),
        "ArrowDown" => "Down".to_string(),
        "+" => "Plus".to_string(),
        "-" => "Minus".to_string(),
        "=" => "Equals".to_string(),
        "," => "Comma".to_string(),
        "[" => "OpenBracket".to_string(),
        "]" => "CloseBracket".to_string(),
        k if k.len() == 1 => k.to_ascii_uppercase(),
        k => k.to_string(),
    };
    let mut s = String::new();
    if ctrl {
        s.push_str("Ctrl+");
    }
    if alt {
        s.push_str("Alt+");
    }
    if shift {
        s.push_str("Shift+");
    }
    s.push_str(&key);
    s
}

pub struct Keymap {
    pub map: BTreeMap<String, Action>,
}

impl Keymap {
    pub fn build(overrides: &BTreeMap<String, String>) -> Keymap {
        let mut map = BTreeMap::new();
        for &a in Action::ALL {
            let binds: Vec<String> = match overrides.get(&a.id()) {
                Some(s) => s.split(',').map(normalize).filter(|x| !x.is_empty()).collect(),
                None => a.defaults().iter().map(|s| normalize(s)).collect(),
            };
            for b in binds {
                map.insert(b, a);
            }
        }
        Keymap { map }
    }

    pub fn bindings(overrides: &BTreeMap<String, String>, a: Action) -> String {
        match overrides.get(&a.id()) {
            Some(s) => s.clone(),
            None => a.defaults().join(", "),
        }
    }

    pub fn lookup(&self, key: Key, m: Modifiers) -> Option<Action> {
        self.map.get(&combo_text(key, m)).copied()
    }
}
