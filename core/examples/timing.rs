//! Prints how long each file takes to decode.
//! `cargo run --release -p periscope-core --example timing -- FILE...`

fn main() {
    for arg in std::env::args().skip(1) {
        let start = std::time::Instant::now();
        let result = periscope_core::decode(std::path::Path::new(&arg));
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        match result {
            Ok(i) => println!("{ms:8.1} ms  {}x{}  {arg}", i.width, i.height),
            Err(e) => println!("{ms:8.1} ms  {e}  {arg}"),
        }
    }
}
