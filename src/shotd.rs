//! Background screenshot helper (`--shot-helper`): a tiny window-less process
//! started with Windows that waits for the screenshot shortcut even when
//! NinjaSight Pro is closed. When a NinjaSight window is open, the shortcut is
//! left to that window. The helper stops when "Always ready" is switched off,
//! when it is asked to (uninstall, update) or when its program is removed.

use crate::settings::Settings;
use crate::winsys::{self, Hotkey};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const FLAG: &str = "--shot-helper";
const RUN_VALUE: &str = "NinjaSight Pro Screenshot";

pub fn run() -> i32 {
    if !winsys::hold_marker(winsys::HELPER_MARKER) {
        return 0; // already running
    }
    let stop = winsys::create_signal(winsys::HELPER_STOP);
    let s = Settings::load();
    if !s.shot.always_ready {
        return 0;
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let mut hotkey_text = s.shot.hotkey.clone();
    let app_open = || winsys::marker_exists(winsys::APP_MARKER);
    let rx = winsys::start_hotkey_thread_opt(if app_open() { None } else { Hotkey::parse(&hotkey_text) }, None);
    let mut ticks = 0u32;
    loop {
        match rx.recv_timeout(Duration::from_millis(700)) {
            Ok(()) => {
                // Direct capture (area; Space = whole desktop, M = monitor), no NinjaSight window.
                crate::shotnative::allow_foreground();
                let _ = std::process::Command::new(&exe).args(["--shot", "area"]).spawn();
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(_) => return 0,
        }
        if winsys::signal_raised(stop) || !exe.exists() {
            return 0;
        }
        // A NinjaSight window handles the shortcut itself while it is open.
        let wanted = !app_open();
        if wanted != winsys::hotkey_registered() {
            winsys::set_hotkey(if wanted { Hotkey::parse(&hotkey_text) } else { None });
        }
        ticks += 1;
        if ticks % 4 == 0 {
            let s = Settings::load();
            if !s.shot.always_ready {
                return 0;
            }
            if s.shot.hotkey != hotkey_text {
                hotkey_text = s.shot.hotkey.clone();
                if wanted {
                    winsys::set_hotkey(Hotkey::parse(&hotkey_text));
                }
            }
        }
    }
}

/// Starts the helper now (if not running) from `exe`.
pub fn start(exe: &Path) {
    if winsys::marker_exists(winsys::HELPER_MARKER) {
        return;
    }
    let _ = std::process::Command::new(exe).arg(FLAG).spawn();
}

/// Asks a running helper to stop.
pub fn stop() {
    winsys::raise_signal(winsys::HELPER_STOP);
}

/// Starts the helper with Windows for the current user (or removes it).
pub fn set_autostart(exe: Option<&Path>) -> Result<(), String> {
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::*;
        let (k, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
            .map_err(|e| format!("Cannot set the start with Windows: {e}"))?;
        match exe {
            Some(p) => k.set_value(RUN_VALUE, &format!("\"{}\" {FLAG}", p.display())).map_err(|e| format!("Cannot set the start with Windows: {e}"))?,
            None => {
                let _ = k.delete_value(RUN_VALUE);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = exe;
    Ok(())
}

/// Program the helper should run from: the installed copy when there is one.
pub fn helper_exe() -> PathBuf {
    let user = crate::explorer::user_install_dir().join("NinjaSightPro.exe");
    let machine = crate::explorer::machine_install_dir().join("NinjaSightPro.exe");
    let me = crate::explorer::exe_path();
    if crate::explorer::running_installed() {
        me
    } else if user.exists() {
        user
    } else if machine.exists() {
        machine
    } else {
        me
    }
}

/// Applies the "Always ready" choice: start with Windows + start now, or stop.
pub fn apply(enabled: bool, exe: &Path) -> Result<(), String> {
    if enabled {
        set_autostart(Some(exe))?;
        start(exe);
    } else {
        set_autostart(None)?;
        stop();
    }
    Ok(())
}
