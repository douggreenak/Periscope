//! Shows what Periscope makes of files: their text, or a picture in `OUT`.
//!
//! ```sh
//! cargo run --release -p periscope-core --example show -- OUT FILES...
//! ```
//!
//! `PAGE=3` draws the third page, and `LINES=50` shows more of a text.

use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((out, files)) = args.split_first() else {
        return eprintln!("usage: show OUT FILES...");
    };
    let lines = std::env::var("LINES").ok().and_then(|l| l.parse().ok());
    let lines = lines.unwrap_or(8);
    for file in files {
        let path = Path::new(file);
        let kind = periscope_core::kind_of(path);
        let start = std::time::Instant::now();
        let result = if kind == periscope_core::MediaKind::Image {
            let page = std::env::var("PAGE")
                .ok()
                .and_then(|p| p.parse::<usize>().ok());
            let picture = match page {
                Some(p) => periscope_core::Scene::open(path).and_then(|s| s.page(p - 1, 1600)),
                None => periscope_core::decode(path),
            };
            match picture {
                Ok(p) => {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let target = Path::new(out).join(format!("{name}.png"));
                    let pixels = p.frames[0].pixels.clone();
                    image::RgbaImage::from_raw(p.width, p.height, pixels)
                        .expect("a whole picture")
                        .save(&target)
                        .expect("could not write");
                    format!("{}x{}", p.width, p.height)
                }
                Err(e) => format!("ERROR {e}"),
            }
        } else {
            let text = periscope_core::text(path);
            text.lines()
                .take(lines)
                .map(|l| l.chars().take(110).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n    ")
        };
        println!(
            "{file}: {kind:?} in {} ms: {result}",
            start.elapsed().as_millis()
        );
    }
}
