//! Feeds randomly damaged copies of sample files to every reader.
//!
//! ```sh
//! ulimit -v 3000000   # a runaway allocation then fails instead of swapping
//! RUSTFLAGS="-C overflow-checks=on" cargo run --release -p periscope-core \
//!     --example fuzz -- SAMPLES WORK SECONDS SEED
//! ```
//!
//! `SAMPLES` is a folder of good files under 400 kB. Panics and slow inputs are
//! copied into `WORK`. If the process dies, the input that killed it is the
//! newest `current.*` there.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

fn mutate(data: &mut Vec<u8>, r: &mut Rng) {
    for _ in 0..1 + r.next(8) {
        let len = data.len();
        if len < 8 {
            return;
        }
        // Headers matter most, so aim near the start half the time.
        let at = if r.next(2) == 0 {
            r.next(len.min(512))
        } else {
            r.next(len)
        };
        match r.next(6) {
            0 => data[at] ^= 1 << r.next(8),
            1 => data[at] = r.next(256) as u8,
            2 => {
                let v: [u32; 6] = [0, 1, 0x7fff_ffff, 0xffff_ffff, 0x8000_0000, 0xffff];
                let v = v[r.next(6)];
                let bytes = if r.next(2) == 0 {
                    v.to_le_bytes()
                } else {
                    v.to_be_bytes()
                };
                let end = (at + 2 + 2 * r.next(2)).min(len);
                data[at..end].copy_from_slice(&bytes[..end - at]);
            }
            3 => data.truncate(at.max(8)),
            4 => {
                let end = (at + r.next(64)).min(len);
                data.drain(at..end);
            }
            _ => {
                let from = r.next(len);
                let chunk = data[from..(from + r.next(64)).min(len)].to_vec();
                data.splice(at..at, chunk);
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 5 {
        eprintln!("usage: fuzz SAMPLES WORK SECONDS SEED");
        std::process::exit(2);
    }
    let (seeds, work, seconds) = (
        &args[1],
        PathBuf::from(&args[2]),
        args[3].parse::<u64>().unwrap(),
    );
    let mut r = Rng(args[4].parse::<u64>().unwrap() * 0x9e37_79b9 + 1);
    std::fs::create_dir_all(&work).unwrap();
    static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
    std::panic::set_hook(Box::new(|p| {
        let at = p
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let msg = p
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| p.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        *LAST.lock().unwrap() = format!("{at} {}", &msg[..msg.len().min(100)]);
    }));
    let mut files: Vec<(PathBuf, Vec<u8>)> = std::fs::read_dir(seeds)
        .unwrap()
        .filter_map(|e| {
            let p = e.ok()?.path();
            let d = std::fs::read(&p).ok()?;
            (d.len() < 400_000).then_some((p, d))
        })
        .collect();
    files.sort();
    let start = Instant::now();
    let mut seen: HashMap<String, u32> = HashMap::new();
    let (mut rounds, mut slow) = (0u64, 0);
    while start.elapsed().as_secs() < seconds {
        let (name, data) = &files[r.next(files.len())];
        let mut data = data.clone();
        mutate(&mut data, &mut r);
        let ext = name.extension().and_then(|e| e.to_str()).unwrap_or("bin");
        let path = work.join(format!("current.{ext}"));
        std::fs::write(&path, &data).unwrap();
        rounds += 1;
        for (what, run) in [
            ("decode", 0),
            ("thumbnail", 1),
            ("quick", 2),
            ("info", 3),
            ("text", 4),
        ] {
            let t = Instant::now();
            let result = std::panic::catch_unwind(|| match run {
                0 => drop(periscope_core::decode(&path)),
                1 => drop(periscope_core::thumbnail(&path, 192)),
                2 => drop(periscope_core::quick_picture(&path)),
                3 => drop(periscope_core::info(&path)),
                _ => drop(periscope_core::text(&path)),
            });
            if t.elapsed().as_secs_f32() > 3.0 {
                slow += 1;
                let kept = work.join(format!("slow-{slow}.{ext}"));
                std::fs::write(&kept, &data).unwrap();
                println!(
                    "SLOW {what} {:.1}s {} from {}",
                    t.elapsed().as_secs_f32(),
                    kept.display(),
                    name.display()
                );
            }
            if result.is_err() {
                let msg = LAST.lock().unwrap().clone();
                let key = format!("{what} {}", msg.split(' ').next().unwrap_or(""));
                let n = seen.entry(key).or_default();
                *n += 1;
                if *n == 1 {
                    let kept = work.join(format!("panic-{}.{ext}", seen.len()));
                    std::fs::write(&kept, &data).unwrap();
                    println!(
                        "PANIC {what} {msg} | {} from {}",
                        kept.display(),
                        name.display()
                    );
                }
            }
        }
    }
    println!("DONE rounds={rounds} slow={slow} panics={:?}", seen);
}
