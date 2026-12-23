//! Feeds damaged copies of the given files to every reader and reports crashes.
//! `cargo run --release -p periscope-core --example stress -- ROUNDS FILE...`
//!
//! Cap its memory, so a reader that over-allocates cannot take the machine with
//! it: `(ulimit -v 4000000; cargo run ...)`.

use std::panic::catch_unwind;
use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let rounds: usize = args.next().and_then(|n| n.parse().ok()).unwrap_or(200);
    let dir = std::env::temp_dir().join(format!("periscope-stress-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temporary folder");
    std::panic::set_hook(Box::new(|_| {}));

    // A small deterministic generator, so failures can be repeated.
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below.max(1) as u64) as usize
    };

    for arg in args {
        let path = std::path::Path::new(&arg);
        let Ok(original) = std::fs::read(path) else {
            continue;
        };
        let extension = path.extension().unwrap_or_default().to_string_lossy();
        let target = dir.join(format!("case.{extension}"));
        let (mut panics, mut slowest) = (0, 0.0_f64);
        for round in 0..rounds {
            let mut data = original.clone();
            // Damage mostly the start, where the structure is.
            for _ in 0..=random(8) {
                let span = if random(4) == 0 { data.len() } else { 512 };
                let at = random(span.min(data.len()));
                data[at] = match random(3) {
                    0 => 0xff,
                    1 => 0,
                    _ => random(256) as u8,
                };
            }
            if round % 7 == 0 {
                data.truncate(random(data.len()) + 1);
            }
            std::fs::write(&target, &data).expect("write case");
            let start = Instant::now();
            let ok = catch_unwind(|| {
                let _ = periscope_core::decode(&target);
                let _ = periscope_core::thumbnail(&target, 128);
                let _ = periscope_core::embedded_preview(&target);
                let _ = periscope_core::info(&target);
            });
            slowest = slowest.max(start.elapsed().as_secs_f64());
            if ok.is_err() {
                panics += 1;
                let _ = std::fs::copy(&target, dir.join(format!("panic-{round}.{extension}")));
            }
        }
        println!("{extension}: {rounds} rounds, {panics} panics, slowest {slowest:.2} s");
    }
    println!("cases kept in {}", dir.display());
}
