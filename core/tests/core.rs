use std::path::Path;

use image::{Delay, Frame, ImageFormat, Rgba, RgbaImage};
use periscope_core::{decode, natural_cmp, Error, Folder, Loader, PixelOrder};

fn solid(w: u32, h: u32, colour: [u8; 4]) -> RgbaImage {
    RgbaImage::from_pixel(w, h, Rgba(colour))
}

fn save_rgb(path: &Path, w: u32, h: u32, format: ImageFormat) {
    image::DynamicImage::ImageRgba8(solid(w, h, [200, 40, 40, 255]))
        .to_rgb8()
        .save_with_format(path, format)
        .unwrap();
}

#[test]
fn names_sort_like_a_person_would() {
    let mut names = vec!["img10.jpg", "IMG2.jpg", "img1.jpg", "img002b.jpg", "a.png"];
    names.sort_by(|a, b| natural_cmp(a, b));
    assert_eq!(
        names,
        ["a.png", "img1.jpg", "IMG2.jpg", "img002b.jpg", "img10.jpg"]
    );
}

#[test]
fn folder_lists_only_media_and_starts_on_the_opened_file() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["b10.jpg", "b9.png", "notes.txt", ".hidden.jpg", "clip.mkv"] {
        std::fs::write(dir.path().join(name), b"x").unwrap();
    }
    let folder = Folder::open(&dir.path().join("b10.jpg")).unwrap();
    let names: Vec<_> = folder
        .files
        .iter()
        .map(|p| p.file_name().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(names, ["b9.png", "b10.jpg", "clip.mkv"]);
    assert_eq!(folder.index, 1);
}

#[test]
fn common_formats_decode() {
    let dir = tempfile::tempdir().unwrap();
    for (name, format) in [
        ("a.jpg", ImageFormat::Jpeg),
        ("a.png", ImageFormat::Png),
        ("a.bmp", ImageFormat::Bmp),
        ("a.tiff", ImageFormat::Tiff),
        ("a.webp", ImageFormat::WebP),
        ("a.gif", ImageFormat::Gif),
        ("a.tga", ImageFormat::Tga),
        ("a.qoi", ImageFormat::Qoi),
        ("a.ppm", ImageFormat::Pnm),
    ] {
        let path = dir.path().join(name);
        save_rgb(&path, 32, 16, format);
        let picture = decode(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((picture.width, picture.height), (32, 16), "{name}");
        assert!(picture.frames[0].pixels[0] > 150, "{name} is not red");
    }
}

#[test]
fn a_misnamed_file_is_read_by_its_content() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("really-a-png.jpg");
    save_rgb(&path, 4, 4, ImageFormat::Png);
    assert_eq!(decode(&path).unwrap().width, 4);
}

#[test]
fn transparency_is_premultiplied_and_bgra_swaps_channels() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("half.png");
    solid(2, 2, [200, 100, 0, 128]).save(&path).unwrap();
    assert_eq!(
        &decode(&path).unwrap().frames[0].pixels[..4],
        [100, 50, 0, 128]
    );
    let bgra = Loader::new(PixelOrder::Bgra).load(&path).unwrap();
    assert_eq!(&bgra.frames[0].pixels[..4], [0, 50, 100, 128]);
}

#[test]
fn exif_orientation_is_applied() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("turned.jpg");
    save_rgb(&path, 40, 20, ImageFormat::Jpeg);
    // Insert an EXIF block saying "rotate 90 degrees clockwise" after the SOI.
    let jpeg = std::fs::read(&path).unwrap();
    let exif: &[u8] = &[
        0xff, 0xe1, 0x00, 0x22, b'E', b'x', b'i', b'f', 0, 0, b'M', b'M', 0, 42, 0, 0, 0, 8, 0, 1,
        0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0, 0, 0, 0, 0,
    ];
    let mut out = jpeg[..2].to_vec();
    out.extend_from_slice(exif);
    out.extend_from_slice(&jpeg[2..]);
    std::fs::write(&path, &out).unwrap();
    let picture = decode(&path).unwrap();
    assert_eq!((picture.width, picture.height), (20, 40));

    // The same JPEG inside a RAW wrapper is found and shown.
    let big = dir.path().join("big.jpg");
    save_rgb(&big, 800, 600, ImageFormat::Jpeg);
    let mut raw = vec![0u8; 512];
    raw.extend(std::fs::read(&big).unwrap());
    let raw_path = dir.path().join("shot.nef");
    std::fs::write(&raw_path, raw).unwrap();
    assert_eq!(decode(&raw_path).unwrap().width, 800);
}

#[test]
fn animations_keep_their_frames() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("two.gif");
    let file = std::fs::File::create(&path).unwrap();
    let mut encoder = image::codecs::gif::GifEncoder::new(file);
    for colour in [[255, 0, 0, 255], [0, 0, 255, 255]] {
        let frame = Frame::from_parts(solid(8, 8, colour), 0, 0, Delay::from_numer_denom_ms(50, 1));
        encoder.encode_frame(frame).unwrap();
    }
    drop(encoder);
    let picture = decode(&path).unwrap();
    assert_eq!(picture.frames.len(), 2);
    assert_eq!(picture.frames[1].delay_ms, 50);
}

#[test]
fn svg_is_drawn() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.svg");
    std::fs::write(
        &path,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="5"><rect width="10" height="5" fill="#00ff00"/></svg>"##,
    )
    .unwrap();
    let picture = decode(&path).unwrap();
    assert_eq!((picture.width, picture.height), (2048, 1024));
    assert_eq!(&picture.frames[0].pixels[..4], [0, 255, 0, 255]);
}

#[test]
fn bad_files_fail_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let broken = dir.path().join("broken.png");
    std::fs::write(&broken, b"\x89PNG\r\n\x1a\nnot really").unwrap();
    assert!(matches!(decode(&broken), Err(Error::Failed(_))));
    let heic = dir.path().join("a.heic");
    std::fs::write(&heic, b"\0\0\0\x18ftypheic").unwrap();
    assert!(matches!(decode(&heic), Err(Error::Unsupported)));
}
