//! Windows Explorer integration (per-user, no administrator rights needed):
//! "Open with" registration, context-menu commands, .pvp file association,
//! default-apps capabilities, and a per-user installer / uninstaller.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct IntegrationOptions {
    /// "Screenshot with NinjaSight Pro" on the right-click menu of the desktop
    /// and of the empty area inside folders.
    pub context_shot: bool,
    /// Add NinjaSight Pro to "Open with" for all supported picture types.
    pub open_with: bool,
    /// "Open with NinjaSight Pro" on the right-click menu of pictures.
    pub context_open: bool,
    /// "Resize with NinjaSight Pro" on the right-click menu of pictures.
    pub context_resize: bool,
    /// "Batch resize with NinjaSight Pro" on the right-click menu of folders.
    pub context_folder: bool,
    /// "Find duplicates with NinjaSight Pro" on the right-click menu of folders
    /// (and of the empty area inside a folder).
    pub context_dups: bool,
    /// Associate .pvp project files.
    pub pvp: bool,
}

impl Default for IntegrationOptions {
    fn default() -> Self {
        Self { context_shot: true, open_with: true, context_open: true, context_resize: true, context_folder: true, context_dups: true, pvp: true }
    }
}

/// The screenshot modes offered on the desktop right-click menu: (sub-key, label, `--shot` value).
pub const SHOT_VERBS: [(&str, &str, &str); 3] = [
    ("1area", "Select an area…  (Space = whole desktop, M = monitor)", "area"),
    ("2whole", "Whole work area (all monitors)", "whole"),
    ("3monitor", "Monitor under the mouse", "monitor"),
];

/// Every command NinjaSight Pro puts on the Explorer right-click menus, as
/// (name, command line) with `%1` for the clicked file or folder.
pub fn context_commands(exe: &Path) -> Vec<(String, String)> {
    let e = exe.display().to_string();
    let mut v = vec![
        ("open".to_string(), format!("\"{e}\" \"%1\"")),
        ("resize".to_string(), format!("\"{e}\" --resize \"%1\"")),
        ("batch".to_string(), format!("\"{e}\" --batch \"%1\"")),
        ("dups".to_string(), format!("\"{e}\" --show dups \"%1\"")),
    ];
    for (_, _, mode) in SHOT_VERBS {
        v.push((format!("shot-{mode}"), format!("\"{e}\" --shot {mode}")));
    }
    v
}

/// Command-line flags carrying the integration choices to the elevated installer.
pub fn integration_args(o: &IntegrationOptions) -> String {
    let mut s = String::new();
    for (on, flag) in [
        (o.open_with, "--no-open-with"),
        (o.context_open, "--no-ctx-open"),
        (o.context_resize, "--no-ctx-resize"),
        (o.context_folder, "--no-ctx-folder"),
        (o.context_dups, "--no-ctx-dups"),
        (o.context_shot, "--no-ctx-shot"),
        (o.pvp, "--no-pvp"),
    ] {
        if !on {
            s.push_str(flag);
            s.push(' ');
        }
    }
    s
}

pub fn integration_from_args(args: &[String]) -> IntegrationOptions {
    let has = |f: &str| args.iter().any(|a| a == f);
    let all_off = has("--no-context");
    IntegrationOptions {
        open_with: !has("--no-open-with"),
        context_open: !(all_off || has("--no-ctx-open")),
        context_resize: !(all_off || has("--no-ctx-resize")),
        context_folder: !(all_off || has("--no-ctx-folder")),
        context_dups: !(all_off || has("--no-ctx-dups")),
        context_shot: !(all_off || has("--no-ctx-shot")),
        pvp: !has("--no-pvp"),
    }
}

pub const PROGID_IMAGE: &str = "NinjaSightPro.Image";
pub const PROGID_PROJECT: &str = "NinjaSightPro.Project";
const APP_KEY: &str = "Software\\NinjaSightPro";
const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\NinjaSightPro";

pub fn exe_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("ninjasight-pro.exe"))
}

static ALL_USERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Switches between the per-user scope (HKCU, %LOCALAPPDATA%) and the
/// all-users scope (HKLM, Program Files; needs administrator rights).
pub fn set_all_users(on: bool) {
    ALL_USERS.store(on, std::sync::atomic::Ordering::SeqCst);
}

pub fn all_users() -> bool {
    ALL_USERS.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn user_install_dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("Programs").join("NinjaSight Pro")
}

pub fn machine_install_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("ProgramW6432").or_else(|| std::env::var_os("ProgramFiles")).unwrap_or_else(|| "C:\\Program Files".into())).join("NinjaSight Pro")
}

pub fn install_dir() -> PathBuf {
    if all_users() { machine_install_dir() } else { user_install_dir() }
}

pub fn machine_installed() -> bool {
    machine_install_dir().join("NinjaSightPro.exe").exists()
}

/// Installs for all users: runs this program again with administrator rights
/// (Windows shows its confirmation prompt).
/// Result slot of a background all-users installation.
pub type InstallJob = std::sync::Arc<std::sync::Mutex<Option<Result<PathBuf, String>>>>;

/// Installs for all users in the background: waits for the elevated copy to
/// finish, then puts the desktop shortcut on the desktop of the person who
/// installs (an elevated process may not see that desktop).
pub fn install_all_users_elevated(o: &InstallOptions, ctx: Option<eframe::egui::Context>) -> InstallJob {
    let args = format!("--install-all-users {}{}", if o.start_menu { "--start-menu " } else { "" }, integration_args(&o.integration));
    let job: InstallJob = Default::default();
    let slot = job.clone();
    let desktop = o.desktop;
    std::thread::spawn(move || {
        let r = match crate::winsys::run_elevated_wait(&exe_path(), args.trim()) {
            Ok(0) => {
                let exe = machine_install_dir().join("NinjaSightPro.exe");
                if desktop {
                    user_desktop_shortcut(&exe).map(|_| exe)
                } else {
                    Ok(exe)
                }
            }
            Ok(code) => Err(format!("The installation for all users stopped with error code {code}.")),
            Err(e) => Err(e),
        };
        *slot.lock().unwrap() = Some(r);
        if let Some(c) = ctx {
            c.request_repaint();
        }
    });
    job
}

/// An installation found on this PC (for the seamless update).
#[derive(Clone, Debug)]
pub struct ExistingInstall {
    pub all_users: bool,
    pub version: String,
    pub exe: PathBuf,
    pub options: IntegrationOptions,
    pub start_menu: bool,
    pub desktop: bool,
}

/// Finds an earlier installation (this user first, then all users) with the
/// choices made then, so an update can reuse them without asking again.
pub fn existing_install() -> Option<ExistingInstall> {
    find_install(false).or_else(|| find_install(true))
}

/// Every installation on this PC: the one for the current user and the one for
/// all users can exist side by side, and an update must bring both up to date
/// (otherwise the older one, started by its own shortcuts, keeps asking for it).
pub fn all_installs() -> Vec<ExistingInstall> {
    [find_install(false), find_install(true)].into_iter().flatten().collect()
}

/// The installation for the current user (`machine` false) or for all users.
pub fn find_install(machine: bool) -> Option<ExistingInstall> {
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        let root = if machine { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER };
        let k = RegKey::predef(root).open_subkey(UNINSTALL_KEY).ok()?;
        let version: String = k.get_value("DisplayVersion").unwrap_or_default();
        let dir = if machine { machine_install_dir() } else { user_install_dir() };
        let exe = dir.join("NinjaSightPro.exe");
        if !exe.exists() {
            return None;
        }
        let was = all_users();
        set_all_users(machine);
        let options = current_options().unwrap_or_default();
        let start_menu = start_menu_dir().join("NinjaSight Pro.lnk").exists();
        let desktop = desktop_dir().map(|d| d.join("NinjaSight Pro.lnk").exists()).unwrap_or(false)
            || dirs::desktop_dir().map(|d| d.join("NinjaSight Pro.lnk").exists()).unwrap_or(false);
        set_all_users(was);
        Some(ExistingInstall { all_users: machine, version, exe, options, start_menu, desktop })
    }
    #[cfg(not(windows))]
    {
        let _ = machine;
        None
    }
}

/// Asks every open NinjaSight window to restart on the newly installed version
/// (windows with unsaved work only show a notice and keep running).
pub fn ask_windows_to_restart(new_exe: &Path) {
    let p = crate::app::update_notice_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(p, new_exe.display().to_string());
}

/// Removes the previous program left beside the installed one by an update.
pub fn cleanup_after_update() {
    if let Some(dir) = exe_path().parent() {
        let old = dir.join("NinjaSightPro.exe.old");
        if old.exists() {
            let _ = std::fs::remove_file(old);
        }
    }
}

pub fn installed_exe() -> PathBuf {
    install_dir().join("NinjaSightPro.exe")
}

pub fn is_installed() -> bool {
    installed_exe().exists() || machine_installed()
}

pub fn running_installed() -> bool {
    let a = exe_path().canonicalize().ok();
    [user_install_dir(), machine_install_dir()].iter().any(|d| d.join("NinjaSightPro.exe").canonicalize().ok() == a && a.is_some())
}

#[cfg(windows)]
mod imp {
    use super::*;
    use winreg::RegKey;
    use winreg::enums::*;

    fn hkcu() -> RegKey {
        RegKey::predef(if all_users() { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER })
    }

    fn set(path: &str, name: &str, value: &str) -> Result<(), String> {
        let (k, _) = hkcu().create_subkey(path).map_err(|e| format!("Registry error ({path}): {e}"))?;
        k.set_value(name, &value).map_err(|e| format!("Registry error ({path}): {e}"))
    }

    fn del(path: &str) {
        let _ = hkcu().delete_subkey_all(path);
    }

    fn del_value(path: &str, name: &str) {
        if let Ok(k) = hkcu().open_subkey_with_flags(path, KEY_ALL_ACCESS) {
            let _ = k.delete_value(name);
        }
    }

    fn exists(path: &str) -> bool {
        hkcu().open_subkey(path).is_ok()
    }

    pub fn notify() {
        unsafe {
            windows_sys::Win32::UI::Shell::SHChangeNotify(
                windows_sys::Win32::UI::Shell::SHCNE_ASSOCCHANGED as i32,
                windows_sys::Win32::UI::Shell::SHCNF_IDLIST,
                std::ptr::null(),
                std::ptr::null(),
            );
        }
    }

    pub fn register(exe: &Path, o: &IntegrationOptions) -> Result<(), String> {
        let exe_s = exe.display().to_string();
        let open_cmd = format!("\"{exe_s}\" \"%1\"");
        let resize_cmd = format!("\"{exe_s}\" --resize \"%1\"");
        let batch_cmd = format!("\"{exe_s}\" --batch \"%1\"");
        let icon = format!("\"{exe_s}\",0");
        let classes = "Software\\Classes";

        // Always (re)write the ProgIDs so commands point to this executable.
        set(&format!("{classes}\\{PROGID_IMAGE}"), "", "NinjaSight Pro image")?;
        set(&format!("{classes}\\{PROGID_IMAGE}\\DefaultIcon"), "", &icon)?;
        set(&format!("{classes}\\{PROGID_IMAGE}\\shell\\open\\command"), "", &open_cmd)?;
        set(&format!("{classes}\\{PROGID_IMAGE}\\shell\\open"), "FriendlyAppName", "NinjaSight Pro")?;
        set(&format!("{classes}\\Applications\\NinjaSightPro.exe\\shell\\open\\command"), "", &open_cmd)?;
        set(&format!("{classes}\\Applications\\NinjaSightPro.exe"), "FriendlyAppName", "NinjaSight Pro")?;
        set(&format!("{classes}\\Applications\\ninjasight-pro.exe\\shell\\open\\command"), "", &open_cmd)?;
        set(&format!("{classes}\\Applications\\ninjasight-pro.exe"), "FriendlyAppName", "NinjaSight Pro")?;

        // Capabilities shown in Settings > Apps > Default apps.
        set(&format!("{APP_KEY}\\Capabilities"), "ApplicationName", "NinjaSight Pro")?;
        set(&format!("{APP_KEY}\\Capabilities"), "ApplicationDescription", "Photo viewer, annotation editor and batch image resizer")?;
        for ext in crate::imaging::IMAGE_EXTS {
            set(&format!("{APP_KEY}\\Capabilities\\FileAssociations"), &format!(".{ext}"), PROGID_IMAGE)?;
            set(&format!("{classes}\\Applications\\NinjaSightPro.exe\\SupportedTypes"), &format!(".{ext}"), "")?;
            set(&format!("{classes}\\Applications\\ninjasight-pro.exe\\SupportedTypes"), &format!(".{ext}"), "")?;
        }
        set(&format!("{APP_KEY}\\Capabilities\\FileAssociations"), ".pvp", PROGID_PROJECT)?;
        set("Software\\RegisteredApplications", "NinjaSight Pro", &format!("{APP_KEY}\\Capabilities"))?;

        for ext in crate::imaging::IMAGE_EXTS {
            let owp = format!("{classes}\\.{ext}\\OpenWithProgids");
            if o.open_with {
                set(&owp, PROGID_IMAGE, "")?;
            } else {
                del_value(&owp, PROGID_IMAGE);
            }
            let sfa = format!("{classes}\\SystemFileAssociations\\.{ext}\\shell");
            if o.context_open {
                set(&format!("{sfa}\\NinjaSightPro.Open"), "", "Open with NinjaSight Pro")?;
                set(&format!("{sfa}\\NinjaSightPro.Open"), "Icon", &icon)?;
                set(&format!("{sfa}\\NinjaSightPro.Open\\command"), "", &open_cmd)?;
            } else {
                del(&format!("{sfa}\\NinjaSightPro.Open"));
            }
            if o.context_resize {
                set(&format!("{sfa}\\NinjaSightPro.Resize"), "", "Resize with NinjaSight Pro")?;
                set(&format!("{sfa}\\NinjaSightPro.Resize"), "Icon", &icon)?;
                set(&format!("{sfa}\\NinjaSightPro.Resize\\command"), "", &resize_cmd)?;
            } else {
                del(&format!("{sfa}\\NinjaSightPro.Resize"));
            }
        }
        // Desktop and folder background: "Screenshot with NinjaSight Pro" › modes.
        for bg in ["Directory\\Background", "DesktopBackground"] {
            let key = format!("{classes}\\{bg}\\shell\\NinjaSightPro.Shot");
            del(&key);
            if o.context_shot {
                set(&key, "MUIVerb", "Screenshot with NinjaSight Pro")?;
                set(&key, "Icon", &icon)?;
                set(&key, "SubCommands", "")?;
                for (sub, label, mode) in SHOT_VERBS {
                    set(&format!("{key}\\shell\\{sub}"), "MUIVerb", label)?;
                    set(&format!("{key}\\shell\\{sub}\\command"), "", &format!("\"{exe_s}\" --shot {mode}"))?;
                }
            } else {
                del(&key);
            }
        }
        let dir = format!("{classes}\\Directory\\shell\\NinjaSightPro.Batch");
        if o.context_folder {
            set(&dir, "", "Batch resize with NinjaSight Pro")?;
            set(&dir, "Icon", &icon)?;
            set(&format!("{dir}\\command"), "", &batch_cmd)?;
        } else {
            del(&dir);
        }
        // Folders: "Find duplicates with NinjaSight Pro" (the folder clicked, or the
        // folder whose empty area was right-clicked).
        for (bg, arg) in [("Directory", "%1"), ("Directory\\Background", "%V")] {
            let key = format!("{classes}\\{bg}\\shell\\NinjaSightPro.Duplicates");
            if o.context_dups {
                set(&key, "", "Find duplicates with NinjaSight Pro")?;
                set(&key, "Icon", &icon)?;
                set(&format!("{key}\\command"), "", &format!("\"{exe_s}\" --show dups \"{arg}\""))?;
            } else {
                del(&key);
            }
        }
        if o.pvp {
            set(&format!("{classes}\\.pvp"), "", PROGID_PROJECT)?;
            set(&format!("{classes}\\.pvp"), "Content Type", crate::project::MIMETYPE)?;
            set(&format!("{classes}\\{PROGID_PROJECT}"), "", "NinjaSight Project")?;
            set(&format!("{classes}\\{PROGID_PROJECT}\\DefaultIcon"), "", &icon)?;
            set(&format!("{classes}\\{PROGID_PROJECT}\\shell\\open\\command"), "", &open_cmd)?;
        } else {
            del(&format!("{classes}\\{PROGID_PROJECT}"));
            if let Ok(k) = hkcu().open_subkey(format!("{classes}\\.pvp")) {
                let v: String = k.get_value("").unwrap_or_default();
                if v == PROGID_PROJECT {
                    del(&format!("{classes}\\.pvp"));
                }
            }
        }
        set(APP_KEY, "IntegrationOptions", &serde_json::to_string(o).unwrap_or_default())?;
        notify();
        Ok(())
    }

    pub fn unregister() {
        let classes = "Software\\Classes";
        for ext in crate::imaging::IMAGE_EXTS {
            del_value(&format!("{classes}\\.{ext}\\OpenWithProgids"), PROGID_IMAGE);
            del(&format!("{classes}\\SystemFileAssociations\\.{ext}\\shell\\NinjaSightPro.Open"));
            del(&format!("{classes}\\SystemFileAssociations\\.{ext}\\shell\\NinjaSightPro.Resize"));
        }
        del(&format!("{classes}\\Directory\\shell\\NinjaSightPro.Batch"));
        del(&format!("{classes}\\Directory\\shell\\NinjaSightPro.Duplicates"));
        del(&format!("{classes}\\Directory\\Background\\shell\\NinjaSightPro.Duplicates"));
        del(&format!("{classes}\\Directory\\Background\\shell\\NinjaSightPro.Shot"));
        del(&format!("{classes}\\DesktopBackground\\shell\\NinjaSightPro.Shot"));
        del(&format!("{classes}\\{PROGID_IMAGE}"));
        del(&format!("{classes}\\{PROGID_PROJECT}"));
        if let Ok(k) = hkcu().open_subkey(format!("{classes}\\.pvp")) {
            let v: String = k.get_value("").unwrap_or_default();
            if v == PROGID_PROJECT {
                del(&format!("{classes}\\.pvp"));
            }
        }
        del(&format!("{classes}\\Applications\\NinjaSightPro.exe"));
        del(&format!("{classes}\\Applications\\ninjasight-pro.exe"));
        del_value("Software\\RegisteredApplications", "NinjaSight Pro");
        del(APP_KEY);
        notify();
    }

    pub fn current_options() -> Option<IntegrationOptions> {
        let k = hkcu().open_subkey(APP_KEY).ok()?;
        let s: String = k.get_value("IntegrationOptions").ok()?;
        serde_json::from_str(&s).ok()
    }

    pub fn is_registered() -> bool {
        exists(&format!("Software\\Classes\\{PROGID_IMAGE}"))
    }

    pub fn write_uninstall_entry(exe: &Path) -> Result<(), String> {
        let exe_s = exe.display().to_string();
        set(UNINSTALL_KEY, "DisplayName", "NinjaSight Pro")?;
        set(UNINSTALL_KEY, "DisplayVersion", env!("CARGO_PKG_VERSION"))?;
        set(UNINSTALL_KEY, "Publisher", "NinjaSight Pro")?;
        set(UNINSTALL_KEY, "DisplayIcon", &format!("\"{exe_s}\",0"))?;
        set(UNINSTALL_KEY, "InstallLocation", &install_dir().display().to_string())?;
        set(UNINSTALL_KEY, "UninstallString", &format!("\"{exe_s}\" {}", if all_users() { "--uninstall-all-users" } else { "--uninstall" }))?;
        set(UNINSTALL_KEY, "InstallDate", &chrono::Local::now().format("%Y%m%d").to_string())?;
        let (k, _) = hkcu().create_subkey(UNINSTALL_KEY).map_err(|e| e.to_string())?;
        let size_kb = std::fs::metadata(exe).map(|m| (m.len() / 1024) as u32).unwrap_or(0);
        let _ = k.set_value("EstimatedSize", &size_kb);
        let _ = k.set_value("NoModify", &1u32);
        let _ = k.set_value("NoRepair", &1u32);
        Ok(())
    }

    pub fn remove_uninstall_entry() {
        del(UNINSTALL_KEY);
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    pub fn notify() {}
    pub fn register(_exe: &Path, _o: &IntegrationOptions) -> Result<(), String> {
        Err("Explorer integration is only available on Windows.".into())
    }
    pub fn unregister() {}
    pub fn current_options() -> Option<IntegrationOptions> {
        None
    }
    pub fn is_registered() -> bool {
        false
    }
    pub fn write_uninstall_entry(_exe: &Path) -> Result<(), String> {
        Ok(())
    }
    pub fn remove_uninstall_entry() {}
}

pub use imp::{current_options, is_registered, unregister};

pub fn register(o: &IntegrationOptions) -> Result<(), String> {
    imp::register(&exe_path(), o)
}

fn start_menu_dir() -> PathBuf {
    if all_users() {
        return PathBuf::from(std::env::var_os("ProgramData").unwrap_or_else(|| "C:\\ProgramData".into())).join("Microsoft\\Windows\\Start Menu\\Programs");
    }
    dirs::data_dir()
        .unwrap_or_default()
        .join("Microsoft\\Windows\\Start Menu\\Programs")
}

/// Shortcut on the desktop of the current user (also when the program was
/// installed for all users by an elevated process).
pub fn user_desktop_shortcut(target: &Path) -> Result<PathBuf, String> {
    let d = dirs::desktop_dir().ok_or("Cannot find your desktop folder.")?;
    let lnk = d.join("NinjaSight Pro.lnk");
    create_shortcut(&lnk, target)?;
    Ok(lnk)
}

fn desktop_dir() -> Option<PathBuf> {
    if all_users() {
        return Some(PathBuf::from(std::env::var_os("PUBLIC").unwrap_or_else(|| "C:\\Users\\Public".into())).join("Desktop"));
    }
    dirs::desktop_dir()
}

fn create_shortcut(lnk: &Path, target: &Path) -> Result<(), String> {
    // Uses the Windows Script Host COM object through PowerShell (local only).
    let script = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}');$s.TargetPath='{}';$s.WorkingDirectory='{}';$s.Description='NinjaSight Pro';$s.Save()",
        lnk.display().to_string().replace('\'', "''"),
        target.display().to_string().replace('\'', "''"),
        target.parent().unwrap_or(Path::new(".")).display().to_string().replace('\'', "''")
    );
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let st = cmd.status().map_err(|e| format!("Cannot create shortcut: {e}"))?;
    if st.success() { Ok(()) } else { Err("Cannot create the Start menu shortcut.".into()) }
}

#[derive(Clone, Copy, Debug)]
pub struct InstallOptions {
    pub integration: IntegrationOptions,
    pub start_menu: bool,
    pub desktop: bool,
}

/// Installation into %LOCALAPPDATA%\Programs\NinjaSight Pro (current user) or
/// Program Files\NinjaSight Pro (all users, see set_all_users).
pub fn install(o: &InstallOptions) -> Result<PathBuf, String> {
    let dir = install_dir();
    // An older background screenshot helper is stopped; the installer starts the new one.
    crate::shotd::stop();
    std::fs::create_dir_all(&dir).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            format!("Cannot create {}: administrator rights are needed. Choose “For all users” to be asked for them, or install for the current user only.", dir.display())
        } else {
            format!("Cannot create {}: {e}", dir.display())
        }
    })?;
    let target = installed_exe();
    let src = exe_path();
    if src.canonicalize().ok() != target.canonicalize().ok() {
        let tmp = dir.join("NinjaSightPro.exe.new");
        std::fs::copy(&src, &tmp).map_err(|e| format!("Cannot copy the program: {e}"))?;
        if target.exists() {
            let old = dir.join("NinjaSightPro.exe.old");
            let _ = std::fs::remove_file(&old);
            let _ = std::fs::rename(&target, &old);
        }
        std::fs::rename(&tmp, &target).map_err(|e| format!("Cannot install the program: {e}"))?;
    }
    // Documentation travels with the program when available.
    if let Some(sd) = src.parent() {
        for f in ["README.md", "SHORTCUTS.md", "CHANGELOG.md", "LICENSE"] {
            let p = sd.join(f);
            if p.exists() {
                let _ = std::fs::copy(&p, dir.join(f));
            }
        }
    }
    imp::register(&target, &o.integration)?;
    imp::write_uninstall_entry(&target)?;
    if o.start_menu {
        create_shortcut(&start_menu_dir().join("NinjaSight Pro.lnk"), &target)?;
    }
    if o.desktop {
        if let Some(d) = desktop_dir() {
            let _ = create_shortcut(&d.join("NinjaSight Pro.lnk"), &target);
        }
    }
    Ok(target)
}

pub fn uninstall() -> Result<(), String> {
    // Stop the background screenshot helper so its program can be removed.
    crate::shotd::stop();
    let _ = crate::shotd::set_autostart(None);
    std::thread::sleep(std::time::Duration::from_millis(900));
    imp::unregister();
    imp::remove_uninstall_entry();
    let _ = std::fs::remove_file(start_menu_dir().join("NinjaSight Pro.lnk"));
    for d in [desktop_dir(), dirs::desktop_dir()].into_iter().flatten() {
        let lnk = d.join("NinjaSight Pro.lnk");
        // Our own shortcut (all-users desktop and the current user's desktop).
        if lnk.exists() {
            let _ = std::fs::remove_file(lnk);
        }
    }
    let dir = install_dir();
    if dir.exists() {
        // The running program cannot delete itself: remove the folder shortly after exit.
        let mut cmd = std::process::Command::new("cmd.exe");
        cmd.args(["/C", &format!("ping -n 3 127.0.0.1 >nul & rmdir /S /Q \"{}\"", dir.display())]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let _ = cmd.spawn();
    }
    imp::notify();
    Ok(())
}

pub fn open_default_apps() {
    let _ = std::process::Command::new("explorer.exe").arg("ms-settings:defaultapps").spawn();
}

/// Opens the containing folder in File Explorer with the file selected.
///
/// Explorer does not understand `"/select,C:\a b\c.jpg"` (the whole argument in
/// quotes, which is how Rust quotes an argument with spaces): it then opened the
/// Documents folder instead. The working form is `/select,"C:\a b\c.jpg"`, so the
/// command line is written raw. Long-path prefixes and forward slashes are removed.
pub fn show_in_explorer(path: &Path) {
    let mut p = if path.is_absolute() { path.to_path_buf() } else { std::env::current_dir().map(|d| d.join(path)).unwrap_or_else(|_| path.to_path_buf()) };
    let mut s = p.to_string_lossy().replace('/', "\\");
    if let Some(rest) = s.strip_prefix("\\\\?\\UNC\\") {
        s = format!("\\\\{rest}");
    } else if let Some(rest) = s.strip_prefix("\\\\?\\") {
        s = rest.to_string();
    }
    p = std::path::PathBuf::from(&s);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let r = if p.is_file() || p.exists() && !p.is_dir() {
            std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{s}\"")).spawn()
        } else {
            // A folder (or a file that is gone): open the folder itself.
            let dir = if p.is_dir() { p.clone() } else { p.parent().map(Path::to_path_buf).unwrap_or(p.clone()) };
            std::process::Command::new("explorer.exe").raw_arg(format!("\"{}\"", dir.display())).spawn()
        };
        let _ = r;
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(p.parent().unwrap_or(&p)).spawn();
    }
}
