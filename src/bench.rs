//! Developer benchmark of browsing speed: `ninjasight-pro --bench-browse <folder> [report.txt]`.
//! Opens the first picture, then goes forward every 700 ms (8 pictures), waits 3 s (idle prefetch),
//! goes forward 3 and back 3, writes a table to the report and exits.

use crate::app::App;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// (folder, report file, seconds between navigations), set by `--bench-browse`.
pub static CONFIG: OnceLock<(PathBuf, PathBuf, f64)> = OnceLock::new();
static ENABLED: AtomicBool = AtomicBool::new(false);
static EPOCH: OnceLock<Instant> = OnceLock::new();
static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());

fn secs() -> f64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_secs_f64()
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// One decode job of the loader thread (filled in by `services::Loader`).
struct Job {
    name: String,
    prefetch: bool,
    end: f64,
    wait_ms: f64,
    decode_ms: f64,
    upload_ms: f64,
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn log_job(path: &Path, prefetch: bool, queued: Instant, started: Instant, decode: Duration, upload: Duration) {
    if let Ok(mut j) = JOBS.lock() {
        j.push(Job {
            name: file_name(path),
            prefetch,
            end: secs(),
            wait_ms: ms(started - queued),
            decode_ms: ms(decode),
            upload_ms: ms(upload),
        });
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

#[derive(Default)]
struct Rec {
    name: String,
    delta: i64,
    hit: Option<bool>,
    cache_n: usize,
    wide: bool,
    t_nav: f64,
    started: Option<Instant>,
    avail_ms: f64,
    install_ms: f64,
    after_ms: f64,
    shown_ms: f64,
    total_ms: f64,
    max_gap_ms: f64,
    installed: bool,
    install_frame: u64,
}

pub struct Bench {
    report: PathBuf,
    t0: Option<Instant>,
    steps: Vec<(f64, i64)>,
    next: usize,
    end_at: f64,
    recs: Vec<Rec>,
    last_frame: Option<Instant>,
    frame_no: u64,
    window: String,
}

impl Bench {
    pub fn new(report: PathBuf, iv: f64) -> Bench {
        ENABLED.store(true, Ordering::Relaxed);
        secs();
        let mut steps: Vec<(f64, i64)> = (1..=8).map(|k| (iv * k as f64, 1)).collect();
        let t = iv * 8.0 + 3.0;
        for (k, d) in [1, 1, 1, -1, -1, -1].into_iter().enumerate() {
            steps.push((t + iv * k as f64, d));
        }
        let end_at = t + iv * 5.0 + 1.5;
        Bench { report, t0: None, steps, next: 0, end_at, recs: Vec::new(), last_frame: None, frame_no: 0, window: String::new() }
    }
}

fn median(v: &mut Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if v.is_empty() { f64::NAN } else { v[v.len() / 2] }
}

fn write_report(b: &Bench) {
    let mut o = String::new();
    o.push_str(&format!("NinjaSight Pro browse benchmark ({} {})\n", env!("CARGO_PKG_VERSION"), if cfg!(debug_assertions) { "debug" } else { "release" }));
    o.push_str(&format!("window {}\n\n", b.window));
    o.push_str("  # dir file         hit  cache wide  t(s)  avail install after  shown  total  maxgap   (ms)\n");
    for (i, r) in b.recs.iter().enumerate() {
        let hit = match r.hit { Some(true) => "HIT ", Some(false) => "miss", None => "?   " };
        let shown = if r.installed { format!("{:6.0} {:6.0}", r.shown_ms, r.total_ms) } else { "  SKIPPED    ".to_string() };
        o.push_str(&format!(
            "{:3} {:+} {:<12} {} {:5} {:>4} {:5.1} {:6.0} {:7.0} {:5.0} {} {:7.0}\n",
            i + 1, r.delta, r.name, hit, r.cache_n, if r.wide { "wide" } else { "" }, r.t_nav, r.avail_ms, r.install_ms, r.after_ms, shown, r.max_gap_ms
        ));
    }
    let shown: Vec<&Rec> = b.recs.iter().filter(|r| r.installed && !r.total_ms.is_nan()).collect();
    let hits = b.recs.iter().filter(|r| r.hit == Some(true)).count();
    let mut tot: Vec<f64> = shown.iter().map(|r| r.total_ms).collect();
    let mut inst: Vec<f64> = shown.iter().map(|r| r.install_ms).collect();
    let mut gap: Vec<f64> = b.recs.iter().map(|r| r.max_gap_ms).collect();
    let worst = |v: &Vec<f64>| v.iter().cloned().fold(0.0, f64::max);
    o.push_str(&format!(
        "\nSUMMARY: navigations {}, shown {}, skipped {}, cache hits {} ({:.0}%)\n  total (nav -> picture presented): median {:.0} ms, worst {:.0} ms\n  install_loaded on UI thread: median {:.0} ms, worst {:.0} ms\n  slowest frame gap while browsing: median {:.0} ms, worst {:.0} ms\n",
        b.recs.len(), shown.len(), b.recs.len() - shown.len(), hits, 100.0 * hits as f64 / b.recs.len().max(1) as f64,
        median(&mut tot), worst(&tot), median(&mut inst), worst(&inst), median(&mut gap), worst(&gap)
    ));
    o.push_str("\nLOADER THREAD JOBS (end time s, queue wait, decode+orientation+Document, ColorImage+load_texture; ms)\n");
    if let Ok(j) = JOBS.lock() {
        for x in j.iter() {
            o.push_str(&format!("{:6.2}  {:<12} {}  wait {:6.0}  decode {:6.0}  upload {:6.0}\n", x.end, x.name, if x.prefetch { "prefetch" } else { "TARGET  " }, x.wait_ms, x.decode_ms, x.upload_ms));
        }
    }
    let _ = std::fs::write(&b.report, o);
}

impl App {
    /// Start of every frame: frame gaps, finishing the record of the last navigation, next scheduled navigation.
    pub fn bench_begin(&mut self, ctx: &egui::Context) {
        let Some(b) = self.bench.as_mut() else { return };
        let now = Instant::now();
        b.frame_no += 1;
        if let Some(l) = b.last_frame {
            if let Some(r) = b.recs.last_mut() {
                r.max_gap_ms = r.max_gap_ms.max(ms(now - l));
            }
        }
        b.last_frame = Some(now);
        if b.window.is_empty() {
            let r = ctx.input(|i| i.viewport().inner_rect.map(|r| r.size()));
            b.window = format!("{:?} px/pt {:.2}", r, ctx.pixels_per_point());
        }
        if let Some(r) = b.recs.last_mut() {
            if r.installed && r.total_ms.is_nan() && b.frame_no > r.install_frame {
                r.total_ms = ms(now - r.started.unwrap());
            }
        }
        if b.t0.is_none() {
            // The first picture is on screen.
            if self.doc.is_some() && self.loading.is_none() {
                b.t0 = Some(now);
            } else {
                ctx.request_repaint_after(Duration::from_millis(50));
                return;
            }
        }
        let el = (now - b.t0.unwrap()).as_secs_f64();
        if b.next < b.steps.len() && el >= b.steps[b.next].0 {
            let delta = b.steps[b.next].1;
            b.next += 1;
            b.recs.push(Rec {
                delta,
                cache_n: self.loader.cache.len(),
                wide: self.loader.wide,
                t_nav: secs(),
                started: Some(now),
                shown_ms: f64::NAN,
                total_ms: f64::NAN,
                ..Default::default()
            });
            self.navigate(ctx, delta);
            ctx.request_repaint();
        } else if b.next >= b.steps.len() && el >= b.end_at {
            write_report(b);
            // Same cleanup the window does on exit (not run in test mode).
            let (_, _, lock) = Self::autosave_paths();
            self.autosave_lock = None;
            let _ = std::fs::remove_file(lock);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            let next = b.steps.get(b.next).map(|s| s.0).unwrap_or(b.end_at);
            ctx.request_repaint_after(Duration::from_secs_f64((next - el).clamp(0.001, 0.016)));
        }
    }

    /// End of every frame: the frame that drew the new picture (before painting and swapping).
    pub fn bench_end(&mut self) {
        let Some(b) = self.bench.as_mut() else { return };
        if let Some(r) = b.recs.last_mut() {
            if r.installed && r.shown_ms.is_nan() {
                r.shown_ms = ms(r.started.unwrap().elapsed());
            }
        }
    }

    /// `open_path` looked in the prefetch cache.
    pub fn bench_opened(&mut self, path: &Path, hit: bool) {
        if let Some(r) = self.bench.as_mut().and_then(|b| b.recs.last_mut()) {
            if r.hit.is_none() {
                r.hit = Some(hit);
                r.name = file_name(path);
            }
        }
    }

    /// `install_loaded` started at `t` and has just finished.
    pub fn bench_installed(&mut self, t: Instant) {
        let Some(b) = self.bench.as_mut() else { return };
        let frame = b.frame_no;
        if let Some(r) = b.recs.last_mut() {
            if !r.installed {
                r.installed = true;
                r.install_frame = frame;
                let start = r.started.unwrap();
                r.avail_ms = ms(t - start);
                r.install_ms = ms(t.elapsed());
            }
        }
    }

    /// `after_open` took `d`.
    pub fn bench_after(&mut self, d: Duration) {
        if let Some(r) = self.bench.as_mut().and_then(|b| b.recs.last_mut()) {
            r.after_ms = ms(d);
        }
    }
}
