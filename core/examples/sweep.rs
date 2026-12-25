//! Opens every file as the apps do, and prints what each step cost.
//!
//! ```sh
//! ulimit -v 8000000
//! cargo run --release -p periscope-core --example sweep -- FILES... > sweep.tsv
//! ```
//!
//! Columns: file, kind, milliseconds for the first view, the full view, the
//! thumbnail and the details, peak memory in MB, and what came of it. A file is
//! named on standard error before it is opened, so a crash shows which it was.

use periscope_core::{MediaKind, Scene};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::time::Instant;

fn timed<T>(run: impl FnOnce() -> T) -> (f64, Result<T, ()>) {
    let start = Instant::now();
    let result = catch_unwind(AssertUnwindSafe(run)).map_err(|_| ());
    (start.elapsed().as_secs_f64() * 1000.0, result)
}

/// Peak memory since the last call, where Linux tells it.
fn peak() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find(|l| l.starts_with("VmHWM"));
    let peak = line.and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok());
    let _ = std::fs::write("/proc/self/clear_refs", "5");
    peak.unwrap_or(0) / 1024
}

fn main() {
    for file in std::env::args().skip(1) {
        eprintln!("{file}");
        let path = Path::new(&file);
        peak();
        let kind = periscope_core::kind_of(path);
        let size = |r: Result<Result<periscope_core::Image, String>, ()>| match r {
            Ok(Ok(i)) => format!("{}x{}", i.width, i.height),
            Ok(Err(e)) => format!("ERROR {e}"),
            Err(()) => "PANIC".into(),
        };
        let (first, full, what);
        if Scene::is_for(path) {
            let (open, scene) = timed(|| Scene::open(path).map_err(|e| e.to_string()));
            match scene {
                Ok(Ok(scene)) => {
                    let pages = scene.pages();
                    let (draw, picture) = timed(|| {
                        if pages > 0 {
                            scene.page(0, 1600).map_err(|e| e.to_string())
                        } else {
                            scene
                                .view(0.6, 0.4, 1.0, 1600, 1000)
                                .map_err(|e| e.to_string())
                        }
                    });
                    (first, full) = (open + draw, draw);
                    what = format!("{pages} pages {}", size(picture));
                }
                Ok(Err(e)) => (first, full, what) = (open, 0.0, format!("ERROR {e}")),
                Err(()) => (first, full, what) = (open, 0.0, "PANIC".into()),
            }
        } else if kind == MediaKind::Image {
            let (quick, _) = timed(|| periscope_core::quick_picture(path).is_ok());
            let (whole, picture) =
                timed(|| periscope_core::decode(path).map_err(|e| e.to_string()));
            (first, full, what) = (quick, whole, size(picture));
        } else if matches!(kind, MediaKind::Video | MediaKind::Audio) {
            (first, full, what) = (0.0, 0.0, "played by the system".into());
        } else {
            let (time, text) = timed(|| periscope_core::text(path));
            (first, full) = (time, time);
            what = match text {
                Ok(t) => t
                    .chars()
                    .take(70)
                    .collect::<String>()
                    .replace(['\n', '\t'], " | "),
                Err(()) => "PANIC".into(),
            };
        }
        let (thumbnail, small) = timed(|| periscope_core::thumbnail(path, 256).is_ok());
        let (details, info) = timed(|| periscope_core::info(path));
        let bad = match (small.is_err(), info.is_err()) {
            (false, false) => "",
            _ => "PANIC in thumbnail or details; ",
        };
        println!(
            "{file}\t{kind:?}\t{first:.0}\t{full:.0}\t{thumbnail:.0}\t{details:.0}\t{}\t{bad}{what}",
            peak()
        );
    }
}
