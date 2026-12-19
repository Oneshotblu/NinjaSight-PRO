//! Windows Explorer integration: "Open with" registration, context-menu commands,
//! .pvp file association, default-apps capabilities, and the installer / uninstaller
//! for one user (no administrator rights) or for all users (Program Files, HKLM,
//! administrator permission).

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

/// Explorer thumbnail provider for .pvp projects (the `thumbs` crate), written next to the installed program.
pub const THUMBS_DLL: &str = "NinjaSightThumbs.dll";
pub const THUMBS_CLSID: &str = "{7B3E9C52-4F1A-4D8B-9E26-5C0A1F3D8B71}";
/// The shell-extension handler that Explorer asks for thumbnails (IThumbnailProvider).
const THUMBS_HANDLER: &str = "{e357fccd-a995-4576-b01f-234630154e96}";
/// The DLL built into this program by build.rs; empty when `thumbs\target\release` had none (feature off).
#[cfg(thumbs_dll)]
pub const THUMBS_BYTES: &[u8] = include_bytes!(env!("THUMBS_DLL_PATH"));
#[cfg(not(thumbs_dll))]
pub const THUMBS_BYTES: &[u8] = &[];

/// Registry values that register the thumbnail provider, as (root, key, value name ("" = default), value):
/// the COM class, then the thumbnail handler on `.pvp` and on its ProgID.
pub fn thumbs_registry(all_users: bool, dll: &Path) -> Vec<(Hive, String, String, String)> {
    let h = hive_for(all_users);
    let class = format!("Software\\Classes\\CLSID\\{THUMBS_CLSID}");
    let handler = |k: &str| (h, format!("Software\\Classes\\{k}\\ShellEx\\{THUMBS_HANDLER}"), String::new(), THUMBS_CLSID.to_string());
    vec![
        (h, class.clone(), String::new(), "NinjaSight Pro PVP Thumbnail Provider".into()),
        (h, format!("{class}\\InprocServer32"), String::new(), dll.display().to_string()),
        (h, format!("{class}\\InprocServer32"), "ThreadingModel".into(), "Apartment".into()),
        handler(".pvp"),
        handler(PROGID_PROJECT),
    ]
}

/// Puts `bytes` in `dir` as the thumbnail provider. A copy that Explorer has loaded cannot be
/// overwritten or deleted but can be renamed, so an older one is moved to `.old-<n>` first;
/// those leftovers are deleted whenever they are no longer in use. Failing is harmless
/// (thumbnails are optional), so nothing is reported.
pub fn write_thumbs_dll(dir: &Path, bytes: &[u8]) {
    let dll = dir.join(THUMBS_DLL);
    if dll.exists() && std::fs::read(&dll).map(|b| b != bytes).unwrap_or(true) {
        if let Some(old) = (1..).map(|n| dir.join(format!("{THUMBS_DLL}.old-{n}"))).find(|p| !p.exists()) {
            let _ = std::fs::rename(&dll, old);
        }
    }
    if !dll.exists() {
        let _ = std::fs::write(&dll, bytes);
    }
    remove_old_thumbs(dir);
}

/// Deletes the `.old-<n>` thumbnail providers left by earlier updates (the ones still loaded stay).
pub fn remove_old_thumbs(dir: &Path) {
    let prefix = format!("{THUMBS_DLL}.old-");
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with(&prefix) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

pub fn exe_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("ninjasight-pro.exe"))
}

static ALL_USERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

thread_local! {
    /// Scope fixed for this thread only (see `with_scope`).
    static SCOPE_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Switches between the per-user scope (HKCU, %LOCALAPPDATA%) and the
/// all-users scope (HKLM, Program Files; needs administrator rights).
pub fn set_all_users(on: bool) {
    ALL_USERS.store(on, std::sync::atomic::Ordering::SeqCst);
}

pub fn all_users() -> bool {
    SCOPE_OVERRIDE.with(|s| s.get()).unwrap_or_else(|| ALL_USERS.load(std::sync::atomic::Ordering::SeqCst))
}

/// Runs `f` with the scope fixed for this thread only, so looking at or removing
/// the other copy never changes what the window (another thread) sees.
pub fn with_scope<T>(all: bool, f: impl FnOnce() -> T) -> T {
    let prev = SCOPE_OVERRIDE.with(|s| s.replace(Some(all)));
    let r = f();
    SCOPE_OVERRIDE.with(|s| s.set(prev));
    r
}

/// The two places the program can be installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hive {
    CurrentUser,
    LocalMachine,
}

/// Registry root of each choice: "All users" writes under HKLM, "Only me" under HKCU.
pub fn hive_for(all_users: bool) -> Hive {
    if all_users { Hive::LocalMachine } else { Hive::CurrentUser }
}

/// Install folder of each choice, given the user's local data folder and Program Files.
pub fn dir_for_scope(all_users: bool, local_data: &Path, program_files: &Path) -> PathBuf {
    if all_users { program_files.join("NinjaSight Pro") } else { local_data.join("Programs").join("NinjaSight Pro") }
}

/// The wizard's first choice: where NinjaSight Pro is installed now (all users wins when
/// both exist), else all users when this account can ask for administrator permission.
pub fn default_all_users(can_elevate: bool, installed_user: bool, installed_machine: bool) -> bool {
    if installed_machine {
        true
    } else if installed_user {
        false
    } else {
        can_elevate
    }
}

/// The old per-user copy is removed only after an all-users install that succeeded.
pub fn should_remove_user_copy(installed_all_users: bool, succeeded: bool, user_copy_exists: bool) -> bool {
    installed_all_users && succeeded && user_copy_exists
}

/// True when `p` is inside folder `dir` (Windows rules: any case, either slash).
pub fn path_under(p: &Path, dir: &Path) -> bool {
    let n = |x: &Path| x.to_string_lossy().replace('/', "\\").trim_start_matches("\\\\?\\").trim_end_matches('\\').to_lowercase();
    let (p, d) = (n(p), n(dir));
    p.len() > d.len() && p.starts_with(&d) && p.as_bytes()[d.len()] == b'\\'
}

/// The command stored as the uninstall string (Apps & features runs it).
pub fn uninstall_command(exe: &Path) -> String {
    format!("\"{}\" --uninstall", exe.display())
}

/// Shown when the Windows administrator prompt was refused or could not be shown.
pub const ELEVATION_DENIED: &str = "Windows did not give administrator permission (the prompt was refused or could not be shown), so nothing was installed for all users.";

pub fn user_install_dir() -> PathBuf {
    dir_for_scope(false, &dirs::data_local_dir().unwrap_or_else(std::env::temp_dir), Path::new(""))
}

/// The Program Files folder as Windows names it on this PC (in any language).
pub fn program_files_dir() -> PathBuf {
    #[cfg(windows)]
    unsafe {
        use std::os::windows::ffi::OsStringExt;
        use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath};
        #[link(name = "ole32")]
        unsafe extern "system" {
            fn CoTaskMemFree(pv: *const core::ffi::c_void);
        }
        let mut p: *mut u16 = std::ptr::null_mut();
        let hr = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, std::ptr::null_mut(), &mut p);
        let found = if hr >= 0 && !p.is_null() {
            let len = (0..).take_while(|&i| *p.add(i) != 0).count();
            Some(PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(p, len))))
        } else {
            None
        };
        if !p.is_null() {
            CoTaskMemFree(p as *const core::ffi::c_void);
        }
        if let Some(d) = found {
            return d;
        }
    }
    PathBuf::from(std::env::var_os("ProgramW6432").or_else(|| std::env::var_os("ProgramFiles")).unwrap_or_else(|| "C:\\Program Files".into()))
}

pub fn machine_install_dir() -> PathBuf {
    dir_for_scope(true, Path::new(""), &program_files_dir())
}

pub fn install_dir() -> PathBuf {
    if all_users() { machine_install_dir() } else { user_install_dir() }
}

pub fn machine_installed() -> bool {
    machine_install_dir().join("NinjaSightPro.exe").exists()
}

/// True when the running program is the copy installed for all users.
pub fn is_machine_copy(exe: &Path) -> bool {
    path_under(exe, &machine_install_dir())
}

/// True when the copy installed for the current user is there.
pub fn user_copy_exists() -> bool {
    user_install_dir().join("NinjaSightPro.exe").exists()
}

/// True when this account is an administrator (already elevated, or able to confirm the
/// Windows prompt with a click); a standard account can only type another account's password.
pub fn can_elevate() -> bool {
    #[cfg(windows)]
    unsafe {
        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn OpenProcessToken(process: *mut core::ffi::c_void, access: u32, token: *mut *mut core::ffi::c_void) -> i32;
            fn GetTokenInformation(token: *mut core::ffi::c_void, class: i32, info: *mut core::ffi::c_void, len: u32, ret: *mut u32) -> i32;
        }
        if windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 {
            return true;
        }
        let mut tok: *mut core::ffi::c_void = std::ptr::null_mut();
        // TOKEN_QUERY = 8; class 18 = TokenElevationType; 3 = limited (an administrator with the prompt on).
        if OpenProcessToken(windows_sys::Win32::System::Threading::GetCurrentProcess(), 8, &mut tok) == 0 {
            return false;
        }
        let (mut kind, mut n) = (0i32, 0u32);
        let ok = GetTokenInformation(tok, 18, &mut kind as *mut i32 as *mut core::ffi::c_void, 4, &mut n);
        windows_sys::Win32::Foundation::CloseHandle(tok);
        ok != 0 && kind == 3
    }
    #[cfg(not(windows))]
    false
}

/// Result slot of a background all-users installation: the installed program and
/// whether the old per-user copy was removed.
pub type InstallJob = std::sync::Arc<std::sync::Mutex<Option<Result<(PathBuf, bool), String>>>>;

/// Installs for all users in the background: runs this program again with administrator
/// rights (`--install-all-users`, Windows shows its prompt), waits for it, and reads its exit
/// code. With `move_user_copy`, this (not elevated) process then removes the copy that was
/// installed for the current user, only when the install succeeded.
pub fn install_all_users_elevated(o: &InstallOptions, ctx: Option<eframe::egui::Context>, move_user_copy: bool) -> InstallJob {
    let args = format!(
        "--install-all-users {}{}{}",
        if o.start_menu { "--start-menu " } else { "" },
        if o.desktop { "--desktop " } else { "" },
        integration_args(&o.integration)
    );
    let job: InstallJob = Default::default();
    let slot = job.clone();
    std::thread::spawn(move || {
        let r = match crate::winsys::run_elevated_wait(&exe_path(), args.trim()) {
            Ok(0) => {
                let remove = move_user_copy && should_remove_user_copy(true, true, user_copy_exists());
                if remove {
                    remove_user_copy();
                }
                Ok((machine_install_dir().join("NinjaSightPro.exe"), remove))
            }
            Ok(code) => Err(format!("The installation for all users stopped with error code {code}.")),
            Err(_) => Err(ELEVATION_DENIED.to_string()),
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
        let (options, start_menu, desktop) = with_scope(machine, || {
            (
                current_options().unwrap_or_default(),
                start_menu_dir().join("NinjaSight Pro.lnk").exists(),
                desktop_dir().map(|d| d.join("NinjaSight Pro.lnk").exists()).unwrap_or(false) || dirs::desktop_dir().map(|d| d.join("NinjaSight Pro.lnk").exists()).unwrap_or(false),
            )
        });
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
        remove_old_thumbs(dir);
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
        RegKey::predef(match hive_for(all_users()) {
            Hive::LocalMachine => HKEY_LOCAL_MACHINE,
            Hive::CurrentUser => HKEY_CURRENT_USER,
        })
    }

    fn set(path: &str, name: &str, value: &str) -> Result<(), String> {
        set_in(hive_for(all_users()), path, name, value)
    }

    fn set_in(h: Hive, path: &str, name: &str, value: &str) -> Result<(), String> {
        let root = RegKey::predef(match h {
            Hive::LocalMachine => HKEY_LOCAL_MACHINE,
            Hive::CurrentUser => HKEY_CURRENT_USER,
        });
        let (k, _) = root.create_subkey(path).map_err(|e| format!("Registry error ({path}): {e}"))?;
        k.set_value(name, &value).map_err(|e| format!("Registry error ({path}): {e}"))
    }

    /// Removes the thumbnail provider: its COM class, and its handler on `.pvp` and on the
    /// ProgID only where it is ours (another program may own the `.pvp` one).
    fn thumbs_unregister() {
        del(&format!("Software\\Classes\\CLSID\\{THUMBS_CLSID}"));
        for k in [".pvp", PROGID_PROJECT] {
            let path = format!("Software\\Classes\\{k}\\ShellEx\\{THUMBS_HANDLER}");
            let ours = hkcu().open_subkey(&path).and_then(|s| s.get_value::<String, _>("")).map(|v| v.eq_ignore_ascii_case(THUMBS_CLSID)).unwrap_or(false);
            if ours {
                del(&path);
            }
        }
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

    /// `thumbs`: also register the thumbnail provider when the DLL is next to `exe` (never for a portable copy).
    pub fn register(exe: &Path, o: &IntegrationOptions, thumbs: bool) -> Result<(), String> {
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
                // Several pictures selected: Explorer keeps the command (the default model hides it above 15
                // items) and starts one process per picture; they are merged in resize_collect.rs.
                set(&format!("{sfa}\\NinjaSightPro.Resize"), "MultiSelectModel", "Player")?;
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
            if let Some(dll) = exe.parent().map(|d| d.join(THUMBS_DLL)).filter(|p| thumbs && p.is_file()) {
                for (h, key, name, value) in thumbs_registry(all_users(), &dll) {
                    set_in(h, &key, &name, &value)?;
                }
            }
        } else {
            thumbs_unregister();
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
        thumbs_unregister();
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
        set(UNINSTALL_KEY, "UninstallString", &uninstall_command(exe))?;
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
    pub fn register(_exe: &Path, _o: &IntegrationOptions, _thumbs: bool) -> Result<(), String> {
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
    imp::register(&exe_path(), o, !crate::settings::is_portable())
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

const DOC_FILES: [&str; 4] = ["README.md", "SHORTCUTS.md", "CHANGELOG.md", "LICENSE"];

/// Runs a command line in a hidden `cmd.exe` (used to delete what this program cannot delete
/// while it runs). The whole line goes in one pair of quotes, so paths in quotes inside it
/// (with spaces) reach cmd intact.
pub fn run_later(cmdline: &str) {
    let mut cmd = std::process::Command::new("cmd.exe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.raw_arg(format!("/C \"{cmdline}\"")).creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    cmd.args(["/C", cmdline]);
    let _ = cmd.spawn();
}

/// Command line that removes a folder two seconds from now, and again ten seconds later if
/// the program that started it was still running (the message box kept it alive).
pub fn delayed_remove_cmd(dir: &Path) -> String {
    let d = dir.display();
    format!("ping -n 3 127.0.0.1 >nul & rmdir /S /Q \"{d}\" & if exist \"{d}\" (ping -n 10 127.0.0.1 >nul & rmdir /S /Q \"{d}\")")
}

/// Removes the program files of a copy but never the user's data: only the files
/// the installer puts there, then the folder if it is empty. A program still running
/// from it is removed after it exits.
fn remove_program_files(dir: &Path) {
    for f in ["NinjaSightPro.exe", "NinjaSightPro.exe.new", "NinjaSightPro.exe.old", THUMBS_DLL].into_iter().chain(DOC_FILES) {
        let _ = std::fs::remove_file(dir.join(f));
    }
    remove_old_thumbs(dir);
    let exe = dir.join("NinjaSightPro.exe");
    let dll = dir.join(THUMBS_DLL);
    if std::fs::remove_dir(dir).is_err() && (exe.exists() || dll.exists()) {
        run_later(&format!("ping -n 4 127.0.0.1 >nul & del /F /Q \"{}\" \"{}\" & rmdir \"{}\"", exe.display(), dll.display(), dir.display()));
    }
}

/// Removes the copy installed for the current user (program files, uninstall entry, Explorer
/// registrations and menus, Start menu and desktop shortcuts) after the copy for all users
/// took over. Settings and data in the user profile are not touched.
pub fn remove_user_copy() {
    with_scope(false, || {
        imp::unregister();
        imp::remove_uninstall_entry();
        let _ = std::fs::remove_file(start_menu_dir().join("NinjaSight Pro.lnk"));
        if let Some(d) = dirs::desktop_dir() {
            let _ = std::fs::remove_file(d.join("NinjaSight Pro.lnk"));
        }
        remove_program_files(&user_install_dir());
    });
}

/// Installation into %LOCALAPPDATA%\Programs\NinjaSight Pro (current user) or
/// Program Files\NinjaSight Pro (all users, see set_all_users).
pub fn install(o: &InstallOptions) -> Result<PathBuf, String> {
    let dir = install_dir();
    // An older background screenshot helper is stopped; the installer starts the new one.
    crate::shotd::stop();
    std::fs::create_dir_all(&dir).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            format!("Cannot create {}: administrator permission is needed. Choose “All users” to be asked for it, or “Only me”.", dir.display())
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
        for f in DOC_FILES {
            let p = sd.join(f);
            if p.exists() {
                let _ = std::fs::copy(&p, dir.join(f));
            }
        }
    }
    if !THUMBS_BYTES.is_empty() {
        write_thumbs_dll(&dir, THUMBS_BYTES);
    }
    imp::register(&target, &o.integration, true)?;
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
        run_later(&delayed_remove_cmd(&dir));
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
