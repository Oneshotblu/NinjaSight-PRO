//! Background screenshot helper (`--shot-helper`): a tiny window-less process
//! started with Windows that waits for the screenshot shortcut even when
//! NinjaSight Pro is closed. It keeps the shortcut while a NinjaSight window is
//! open too (the window starts the same direct capture), so a press is never
//! lost in a handover; when it does not hold it (a window has it), it takes it
//! as soon as it is free. The helper stops when "Always ready" is switched off,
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
    let rx = winsys::start_hotkey_thread_opt(Hotkey::parse(&hotkey_text), None);
    winsys::set_burst_hotkey(s.shot.burst_hotkey());
    let mut ticks = 0u32;
    loop {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(()) => {
                // Direct capture (area; Space = whole desktop, M = monitor), no NinjaSight window.
                crate::shotnative::spawn_capture("area");
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(_) => return 0,
        }
        if winsys::signal_raised(stop) || !exe.exists() {
            return 0;
        }
        // A window (or another program) had the shortcut: take it the moment it lets go.
        if !winsys::hotkey_registered() {
            if let Some(h) = Hotkey::parse(&hotkey_text) {
                winsys::set_hotkey(Some(h));
            }
        }
        ticks += 1;
        if ticks % 12 == 0 {
            let s = Settings::load();
            if !s.shot.always_ready {
                return 0;
            }
            winsys::set_burst_hotkey(s.shot.burst_hotkey());
            if s.shot.hotkey != hotkey_text {
                hotkey_text = s.shot.hotkey.clone();
                winsys::set_hotkey(Hotkey::parse(&hotkey_text));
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
