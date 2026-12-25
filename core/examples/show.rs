//! Shows what Periscope makes of files: their text, or a picture in `OUT`.
//!
//! ```sh
//! cargo run --release -p periscope-core --example show -- OUT FILES...
//! ```

use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((out, files)) = args.split_first() else {
        return eprintln!("usage: show OUT FILES...");
    };
    for file in files {
        let path = Path::new(file);
        let kind = periscope_core::kind_of(path);
        let start = std::time::Instant::now();
        let result = if kind == periscope_core::MediaKind::Image {
            match periscope_core::decode(path) {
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
                .take(8)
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
