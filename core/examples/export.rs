//! Saves files in other formats, as the Export button does.
//!
//! ```sh
//! cargo run --release -p periscope-core --example export -- FILE               # lists them
//! cargo run --release -p periscope-core --example export -- FILE FOLDER ID...  # or "all"
//! ```

use std::path::Path;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(file) = args.first().map(Path::new) else {
        return eprintln!("usage: export FILE [FOLDER ID...]");
    };
    let targets = periscope_core::targets(file);
    let Some(folder) = args.get(1) else {
        for t in targets {
            println!("{:8} {:30} {}", t.id, t.name, t.download);
        }
        return;
    };
    let wanted: Vec<&str> = match args.get(2).map(String::as_str) {
        Some("all") => targets.iter().map(|t| t.id).collect(),
        _ => args[2..].iter().map(String::as_str).collect(),
    };
    for id in wanted {
        let start = Instant::now();
        let result = periscope_core::export(file, id, Path::new(folder), None, &mut |_| true);
        let ms = start.elapsed().as_millis();
        match result {
            Ok(made) => println!("ok   {id:8} {ms:6} ms  {}", made.display()),
            Err(e) => println!("FAIL {id:8} {ms:6} ms  {e}"),
        }
    }
}
