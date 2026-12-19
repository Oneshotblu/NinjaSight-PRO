//! Explorer starts "Resize with NinjaSight Pro" once per selected picture, each in its
//! own process. The first process becomes the collector: the others leave their path in a
//! small spool folder and exit; when no new path has arrived for a moment, the collector
//! gets the whole selection and opens ONE batch window with exactly those pictures.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Named mutex: held by the collector while it waits.
const MARKER: &str = "NinjaSightPro.ResizeCollector";
/// No new path for this long = the selection is complete.
pub const IDLE: Duration = Duration::from_millis(600);
/// Never wait longer than this in total (a few hundred pictures start slowly).
pub const MAX: Duration = Duration::from_secs(15);
/// A hand-over file older than this is left over from a crashed run, not part of the selection.
const STALE: Duration = Duration::from_secs(30);

fn spool_dir() -> PathBuf {
    std::env::temp_dir().join("NinjaSightPro-resize")
}

/// Hands `mine` to the collector. None = another process collects (this one must exit);
/// Some(all) = this process is the collector and `all` is the whole selection, sorted by name.
pub fn collect(mine: &[PathBuf]) -> Option<Vec<PathBuf>> {
    gather(&spool_dir(), MARKER, mine, IDLE, MAX)
}

pub fn gather(dir: &Path, marker: &str, mine: &[PathBuf], idle: Duration, max: Duration) -> Option<Vec<PathBuf>> {
    let _ = std::fs::create_dir_all(dir);
    // If the hand-over cannot be written, nobody could collect it: go on alone.
    if !hand_over(dir, mine) {
        return Some(mine.to_vec());
    }
    let guard = crate::winsys::take_marker(marker)?;
    let start = Instant::now();
    let (mut last, mut seen) = (start, 0);
    loop {
        std::thread::sleep(Duration::from_millis(20));
        let n = pending(dir);
        if n != seen {
            (seen, last) = (n, Instant::now());
        }
        if last.elapsed() >= idle || start.elapsed() >= max {
            break;
        }
    }
    // Released before the last read: a process that lost the race wrote its file before
    // it looked at the marker, so that file is already there to be read.
    drop(guard);
    Some(drain(dir))
}

fn fresh(e: &std::fs::DirEntry) -> bool {
    e.metadata().and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok()).map(|age| age < STALE).unwrap_or(true)
}

fn spool_files(dir: &Path) -> impl Iterator<Item = std::fs::DirEntry> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "paths"))
}

fn pending(dir: &Path) -> usize {
    spool_files(dir).filter(fresh).count()
}

fn hand_over(dir: &Path, paths: &[PathBuf]) -> bool {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let name = format!("{}-{nanos}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    // shortcut: paths with unpaired UTF-16 surrogates would be altered; not seen in real file names.
    let text: String = paths.iter().map(|p| format!("{}\n", p.display())).collect();
    let tmp = dir.join(format!("{name}.tmp"));
    std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, dir.join(format!("{name}.paths"))).is_ok()
}

/// Reads and removes every hand-over (old leftovers are removed, not read); sorted, no duplicates.
fn drain(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for e in spool_files(dir) {
        let (text, new) = (std::fs::read_to_string(e.path()).unwrap_or_default(), fresh(&e));
        // Removed first, so a path is taken by one collector only.
        if std::fs::remove_file(e.path()).is_err() || !new {
            continue;
        }
        for q in text.lines().filter(|l| !l.is_empty()).map(PathBuf::from) {
            if !out.contains(&q) {
                out.push(q);
            }
        }
    }
    out.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    out
}
