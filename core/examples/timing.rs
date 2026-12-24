//! Prints how long each file takes to decode and to thumbnail.
//! `cargo run --release -p periscope-core --example timing -- FILE...`
//! With THUMBS=dir, the thumbnails are also saved there.

fn main() {
    for arg in std::env::args().skip(1) {
        let path = std::path::Path::new(&arg);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let start = std::time::Instant::now();
        let full = periscope_core::decode(path);
        let full_ms = start.elapsed().as_secs_f64() * 1000.0;
        let start = std::time::Instant::now();
        let small = periscope_core::thumbnail(path, 256);
        let small_ms = start.elapsed().as_secs_f64() * 1000.0;
        let start = std::time::Instant::now();
        let quick = periscope_core::quick_picture(path);
        let quick_ms = start.elapsed().as_secs_f64() * 1000.0;
        let quick = quick.map_or_else(
            |e| e.to_string(),
            |(i, _)| format!("{}x{}", i.width, i.height),
        );
        let full = match full {
            Ok(i) => format!("{}x{}", i.width, i.height),
            Err(e) => e.to_string(),
        };
        println!("{name}: {full_ms:.1} ms {full}; quick {quick_ms:.1} ms {quick}; thumbnail {small_ms:.1} ms");
        if let (Ok(small), Some(dir)) = (small, std::env::var_os("THUMBS")) {
            let pixels = small.frames[0].pixels.clone();
            if let Some(picture) = image::RgbaImage::from_raw(small.width, small.height, pixels) {
                let out = std::path::Path::new(&dir).join(format!("{name}.png"));
                let _ = picture.save(out);
            }
        }
    }
}
