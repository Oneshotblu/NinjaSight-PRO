#![windows_subsystem = "windows"]
#![allow(dead_code)]
//! NinjaSight Pro: offline photo viewer, annotation editor and batch image resizer.

mod annot;
mod annot_ui;
mod app;
mod app_edit;
mod app_files;
mod app_frame;
mod batch;
mod batch_ui;
mod bench;
mod browser;
mod burst;
mod canvas;
mod chrome;
mod dialogs;
mod doc;
mod dup_ui;
mod duplicates;
mod edit;
mod explorer;
mod fonts;
mod formats;
mod i18n;
mod icon_art;
mod icons;
mod imaging;
mod instance;
mod pdf;
mod print;
mod project;
mod render;
mod resize_collect;
mod restore;
mod retouch;
mod screenshot;
mod selftest;
mod services;
mod settings;
mod settings_ui;
mod shotd;
mod shotnative;
mod shortcuts;
mod slides;
mod sphere;
mod symbols;
mod uitest;
mod updates;
mod watermark;
mod winsys;

use eframe::egui;
use std::path::PathBuf;
use std::sync::Arc;

fn attach_console() {
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Console::AttachConsole(u32::MAX);
    }
}

fn message_box(text: &str) {
    #[cfg(windows)]
    {
        let t: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let c: Vec<u16> = "NinjaSight Pro".encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), 0x40);
        }
    }
    #[cfg(not(windows))]
    eprintln!("{text}");
}

/// Options for opening the window, from the command line (also what the
/// Explorer right-click commands run).
pub fn parse_start(args: &[std::ffi::OsString]) -> app::StartOptions {
    let mut opts = app::StartOptions { files: Vec::new(), screenshot: None, resize: false, batch: false, installer: false, annotate_demo: false, show: None, shot: None, edit: false, save_shot: None };
    let mut i = 0;
    while i < args.len() {
        let a = args[i].to_string_lossy().to_string();
        match a.as_str() {
            "--screenshot" => {
                opts.screenshot = args.get(i + 1).map(PathBuf::from);
                i += 1;
            }
            "--resize" => opts.resize = true,
            "--batch" => opts.batch = true,
            "--installer" => opts.installer = true,
            "--demo-annotate" => opts.annotate_demo = true,
            "--show" => {
                opts.show = args.get(i + 1).map(|s| s.to_string_lossy().to_string());
                i += 1;
            }
            "--shot" => {
                opts.shot = Some(args.get(i + 1).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "menu".into()));
                i += 1;
            }
            "--edit" => {
                if let Some(f) = args.get(i + 1) {
                    opts.files.push(PathBuf::from(f));
                    opts.edit = true;
                }
                i += 1;
            }
            "--save-shot" => {
                opts.save_shot = args.get(i + 1).map(PathBuf::from);
                i += 1;
            }
            "--new-window" => {}
            // Developer benchmark: --bench-browse <folder> [report.txt] [ms between pictures, default 700]
            "--bench-browse" => {
                if let Some(f) = args.get(i + 1) {
                    let report = args.get(i + 2).filter(|r| !r.to_string_lossy().starts_with("--")).map(PathBuf::from);
                    let iv = args.get(i + 3).and_then(|v| v.to_string_lossy().parse::<f64>().ok()).unwrap_or(700.0);
                    i += 1 + report.is_some() as usize + (report.is_some() && args.get(i + 3).is_some()) as usize;
                    let _ = bench::CONFIG.set((PathBuf::from(f), report.unwrap_or_else(|| std::env::temp_dir().join("nsp-bench.txt")), iv / 1000.0));
                    opts.files.push(PathBuf::from(f));
                }
            }
            s if s.starts_with("--") => {}
            _ => opts.files.push(PathBuf::from(&args[i])),
        }
        i += 1;
    }
    opts
}

/// Writes any unexpected error to `crash.log` in the settings folder (newest
/// first, kept short) so a crash can be looked into afterwards.
fn install_crash_log() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let bt = std::backtrace::Backtrace::force_capture();
        let line = format!("{} v{}: {info}\n{bt}\n\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), env!("CARGO_PKG_VERSION"));
        let path = settings::data_dir().join("crash.log");
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        let mut text = line + &old;
        if text.len() > 200_000 {
            let mut cut = 200_000;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
        }
        let _ = std::fs::write(&path, text);
        prev(info);
    }));
}

fn main() {
    install_crash_log();
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let mut opts = app::StartOptions { files: Vec::new(), screenshot: None, resize: false, batch: false, installer: false, annotate_demo: false, show: None, shot: None, edit: false, save_shot: None };
    let exe_name = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase()))
        .unwrap_or_default();
    if exe_name.contains("setup") {
        opts.installer = true;
    }
    let mut i = 0;
    while i < args.len() {
        let a = args[i].to_string_lossy().to_string();
        match a.as_str() {
            "--selftest" => {
                attach_console();
                let dir = args.get(i + 1).map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("ninjasight-selftest"));
                std::process::exit(selftest::run(&dir));
            }
            "--uitest" => {
                attach_console();
                let dir = args.get(i + 1).map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("ninjasight-uitest"));
                std::process::exit(uitest::run(&dir));
            }
            "--old-photo-test" => {
                // Developer check: Repair and Colorize on a file; writes <in>_repaired.png,
                // <in>_colorized.png and <in>_repaired_colorized.png and prints the timings.
                attach_console();
                let Some(src) = args.get(i + 1).map(PathBuf::from) else { std::process::exit(2) };
                let img = match imaging::load_path(&src) {
                    Ok((d, _)) => d.image,
                    Err(e) => {
                        println!("cannot open: {e}");
                        std::process::exit(1)
                    }
                };
                let stem = src.with_extension("");
                let prog = restore::Progress::new();
                let t = std::time::Instant::now();
                let (rep, report) = restore::repair(&img, &prog);
                println!("repair: {:.2} s, monochrome {}, spot pixels {}", t.elapsed().as_secs_f32(), report.monochrome, report.spot_pixels);
                let _ = rep.save(format!("{}_repaired.png", stem.display()));
                let t = std::time::Instant::now();
                let col = restore::colorize(&img, 1.0, &[], &prog);
                println!("colorize: {:.2} s", t.elapsed().as_secs_f32());
                let _ = col.save(format!("{}_colorized.png", stem.display()));
                let both = restore::colorize(&rep, 1.0, &[], &prog);
                let _ = both.save(format!("{}_repaired_colorized.png", stem.display()));
                std::process::exit(0);
            }
            "--raw-test" => {
                // Developer check: opens a picture as the viewer does and as the thumbnail does, prints the
                // time and the mean RGB of both, writes <out> (viewer) and <out>_thumb.png.
                attach_console();
                let (Some(src), Some(out)) = (args.get(i + 1).map(PathBuf::from), args.get(i + 2).map(PathBuf::from)) else { std::process::exit(2) };
                let mean = |im: &image::RgbaImage| {
                    let mut s = [0u64; 3];
                    im.pixels().for_each(|p| (0..3).for_each(|c| s[c] += p[c] as u64));
                    let n = (im.width() as u64 * im.height() as u64).max(1) as f64;
                    format!("mean RGB {:.1} {:.1} {:.1}", s[0] as f64 / n, s[1] as f64 / n, s[2] as f64 / n)
                };
                let t = std::time::Instant::now();
                let img = match imaging::load_path(&src) {
                    Ok((d, _)) => d.image,
                    Err(e) => {
                        println!("cannot open: {e}");
                        std::process::exit(1)
                    }
                };
                println!("viewer: {} ms, {}x{}, {}", t.elapsed().as_millis(), img.width(), img.height(), mean(&img));
                if let Some(b) = std::fs::read(&src).ok().filter(|_| formats::is_raw_ext(&imaging::ext_of(&src))) {
                    if let Ok((_, how)) = formats::decode_raw_via(&b) {
                        println!("path: {how}");
                    }
                    println!("tiff preview: {}", formats::embedded_jpeg(&b).map(|p| format!("{}x{}, {}", p.width(), p.height(), mean(&p))).unwrap_or_else(|| "none".into()));
                    // Third argument "rawler": also tries rawler's own full decode (slow), to see why a file fails.
                    if args.get(i + 3).is_some_and(|a| a == "rawler") {
                        let r = std::panic::catch_unwind(|| rawler::decode(&rawler::rawsource::RawSource::new_from_slice(&b), &rawler::decoders::RawDecodeParams { image_index: 0 }).map(|r| (r.width, r.height)));
                        println!("rawler full decode: {:?}", r.map_err(|_| "panic"));
                    }
                }
                let _ = img.save(&out);
                if let Ok(th) = imaging::make_thumbnail(&src, 1200) {
                    println!("thumbnail: {}x{}, {}", th.width(), th.height(), mean(&th));
                    let _ = th.save(out.with_file_name(format!("{}_thumb.png", out.file_stem().unwrap_or_default().to_string_lossy())));
                }
                std::process::exit(0);
            }
            "--make-icon" => {
                attach_console();
                let dir = args.get(i + 1).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("assets"));
                let r = icon_art::write_icon_files(&dir);
                println!("{r:?}");
                std::process::exit(if r.is_ok() { 0 } else { 1 });
            }
            "--shot" => {
                // Direct capture: no NinjaSight window, real screen resolution.
                let mode = args.get(i + 1).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "area".into());
                std::process::exit(shotnative::run(&mode));
            }
            "--screenshot" | "--show" | "--edit" | "--save-shot" => i += 1,
            "--install" => {
                attach_console();
                // An update keeps the choices of the earlier per-user installation.
                let existing = explorer::existing_install().filter(|e| !e.all_users);
                let o = match &existing {
                    Some(e) => explorer::InstallOptions { integration: e.options, start_menu: e.start_menu, desktop: e.desktop },
                    None => explorer::InstallOptions { integration: Default::default(), start_menu: true, desktop: false },
                };
                let was_installed = existing.is_some();
                match explorer::install(&o) {
                    Ok(p) => {
                        if was_installed {
                            explorer::ask_windows_to_restart(&p);
                        }
                        println!("Installed to {}", p.display());
                        std::process::exit(0)
                    }
                    Err(e) => {
                        eprintln!("{e}");
                        std::process::exit(1)
                    }
                }
            }
            "--install-all-users" => {
                // Started with administrator rights by the installer ("For all users").
                if !winsys::is_elevated() {
                    let rest: Vec<String> = args[i..].iter().map(|a| a.to_string_lossy().to_string()).collect();
                    let _ = winsys::run_elevated(&explorer::exe_path(), &rest.join(" "));
                    std::process::exit(0);
                }
                explorer::set_all_users(true);
                let rest: Vec<String> = args[i + 1..].iter().map(|a| a.to_string_lossy().to_string()).collect();
                let integration = explorer::integration_from_args(&rest);
                let o =explorer::InstallOptions { integration, start_menu: rest.iter().any(|a| a == "--start-menu"), desktop: rest.iter().any(|a| a == "--desktop") };
                match explorer::install(&o) {
                    Ok(_) => std::process::exit(0),
                    Err(e) => {
                        message_box(&format!("NinjaSight Pro could not be installed for all users:\n{e}"));
                        std::process::exit(1)
                    }
                }
            }
            "--shot-helper" => std::process::exit(shotd::run()),
            "--uninstall" | "--uninstall-all-users" => {
                // The copy in Program Files (all users) is removed with administrator permission:
                // this program starts itself again elevated; the per-user copy needs none.
                let exe = explorer::exe_path();
                if a == "--uninstall-all-users" || explorer::is_machine_copy(&exe) {
                    if !winsys::is_elevated() {
                        if winsys::run_elevated(&exe, &a).is_err() {
                            message_box("Administrator permission was not given, so NinjaSight Pro for all users was not removed.");
                        }
                        std::process::exit(0);
                    }
                    explorer::set_all_users(true);
                }
                let r = explorer::uninstall();
                message_box(match (r, explorer::all_users()) {
                    (Ok(()), true) => "NinjaSight Pro has been removed for all users. Your pictures and projects were not touched.",
                    (Ok(()), false) => "NinjaSight Pro has been removed from this computer. Your pictures and projects were not touched.",
                    (Err(_), _) => "NinjaSight Pro could not be removed completely.",
                });
                std::process::exit(0);
            }
            "--register" => {
                attach_console();
                let r = explorer::register(&Default::default());
                println!("{r:?}");
                std::process::exit(if r.is_ok() { 0 } else { 1 });
            }
            "--unregister" => {
                explorer::unregister();
                std::process::exit(0);
            }
            _ => {}
        }
        i += 1;
    }
    let installer = opts.installer;
    opts = parse_start(&args);
    opts.installer |= installer;
    // Explorer starts "Resize" once per selected picture: the first process gathers the
    // paths of the others (they exit) and opens ONE batch window with only those pictures.
    if opts.resize && !opts.batch && opts.screenshot.is_none() && opts.show.is_none() && !opts.files.is_empty() {
        match resize_collect::collect(&opts.files) {
            None => std::process::exit(0),
            Some(all) if all.is_empty() => std::process::exit(0), // another collector took ours
            Some(all) => {
                // One picture: today's Resize panel; several: the batch window.
                opts.batch = all.len() > 1;
                opts.resize = !opts.batch;
                opts.files = all;
            }
        }
    }

    // Every open main window shows its instance number; helpers, setup and --screenshot do not.
    if !opts.installer && opts.screenshot.is_none() {
        instance::claim();
    }

    let s = settings::Settings::load();
    let mut vp = egui::ViewportBuilder::default()
        .with_title("NinjaSight Pro")
        .with_app_id("NinjaSightPro")
        .with_icon(Arc::new(icons::app_icon()))
        .with_drag_and_drop(true)
        .with_min_inner_size([420.0, 320.0])
        .with_inner_size([1280.0, 800.0]);
    if opts.installer {
        // The height then follows the content and the screen (see installer_ui).
        vp = vp.with_inner_size([660.0, 560.0]).with_resizable(false).with_decorations(true).with_title("NinjaSight Pro Setup");
    } else {
        // Not created maximized: an undecorated window that starts maximized can get
        // its input offset from what is drawn on some Windows setups (clicks land a
        // little above the buttons). The overlay is maximized on the first frame instead.
        vp = vp.with_decorations(false).with_transparent(true);
        let _ = s.window_mode;
    }
    if opts.screenshot.is_some() {
        vp = vp.with_active(false);
        #[cfg(windows)]
        {
            vp = vp.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    let native = eframe::NativeOptions { viewport: vp, renderer: eframe::Renderer::Glow, centered: true, ..Default::default() };
    let r = eframe::run_native("NinjaSight Pro", native, Box::new(move |cc| Ok(Box::new(app::App::new(cc, opts)))));
    if let Err(e) = r {
        message_box(&format!("NinjaSight Pro could not start its window: {e}"));
    }
}
