//! Saving files in other formats.

use std::fs;
use std::path::{Path, PathBuf};

use periscope_core::{decode, export, info, targets, text, Scene};

fn to(path: &Path, id: &str) -> Result<PathBuf, String> {
    export(path, id, path.parent().unwrap(), None, &mut |_| true)
}

fn ids(path: &Path) -> Vec<&'static str> {
    targets(path).iter().map(|t| t.id).collect()
}

/// Nothing half-made may be left lying about.
fn hidden(folder: &Path) -> usize {
    let names = fs::read_dir(folder).unwrap().flatten();
    names
        .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
        .count()
}

fn picture(folder: &Path, name: &str, alpha: bool) -> PathBuf {
    let path = folder.join(name);
    let pixels = image::RgbaImage::from_fn(60, 40, |x, y| {
        let a = if alpha && x < 30 { 0 } else { 255 };
        image::Rgba([(x * 4) as u8, (y * 6) as u8, 90, a])
    });
    let picture = image::DynamicImage::ImageRgba8(pixels);
    if alpha {
        picture.save(&path).unwrap();
    } else {
        picture.into_rgb8().save(&path).unwrap();
    }
    path
}

#[test]
fn lossless_pictures_keep_every_pixel() {
    let dir = tempfile::tempdir().unwrap();
    for alpha in [false, true] {
        let from = picture(dir.path(), "a.png", alpha);
        let before = decode(&from).unwrap();
        for id in [
            "webp", "jxl", "tiff", "psd", "tga", "qoi", "exr", "ff", "bmp",
        ] {
            let made = to(&from, id).unwrap();
            let after = decode(&made).unwrap();
            assert_eq!((after.width, after.height), (60, 40), "{id}");
            // A flat Photoshop file has no way to say what is see-through.
            if !(alpha && id == "psd") {
                // The JPEG XL reader rounds, though the file itself is exact.
                let slack = u8::from(id == "jxl");
                let mut pairs = before.frames[0].pixels.iter().zip(&after.frames[0].pixels);
                assert!(pairs.all(|(a, b)| a.abs_diff(*b) <= slack), "{id}");
            }
        }
        for id in ["jpg", "gif", "ico", "icns", "ppm", "hdr", "pdf"] {
            let made = to(&from, id).unwrap();
            assert!(decode(&made).is_ok(), "{id}");
        }
    }
    assert_eq!(hidden(dir.path()), 0);
}

#[test]
fn see_through_parts_turn_white_in_a_jpeg() {
    let dir = tempfile::tempdir().unwrap();
    let made = to(&picture(dir.path(), "a.png", true), "jpg").unwrap();
    let after = decode(&made).unwrap();
    assert!(after.frames[0].pixels[..3].iter().all(|v| *v > 245));
}

#[test]
fn nothing_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let from = picture(dir.path(), "a.png", false);
    fs::write(dir.path().join("a.jpg"), "precious").unwrap();
    assert_eq!(to(&from, "jpg").unwrap(), dir.path().join("a (2).jpg"));
    assert_eq!(to(&from, "jpg").unwrap(), dir.path().join("a (3).jpg"));
    assert_eq!(fs::read(dir.path().join("a.jpg")).unwrap(), b"precious");
}

#[test]
fn stopping_or_failing_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let from = picture(dir.path(), "a.png", false);
    let why = export(&from, "jpg", dir.path(), None, &mut |_| false).unwrap_err();
    assert_eq!(why, "cancelled");
    let folder = dir.path().join("album");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("b"), "b").unwrap();
    let why = export(&folder, "zip", dir.path(), None, &mut |_| false).unwrap_err();
    assert_eq!(why, "cancelled");
    let broken = dir.path().join("broken.png");
    fs::write(&broken, "not a picture").unwrap();
    assert!(to(&broken, "jpg").is_err());
    assert!(to(&from, "mp4").is_err());
    assert!(to(&from, "../b").is_err());
    assert!(export(&from, "jpg", &dir.path().join("gone"), None, &mut |_| true).is_err());
    // The three made above, and nothing else.
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
}

#[test]
fn details_go_along_but_turning_does_not() {
    use exif::{experimental::Writer, Field, In, Tag, Value};
    use image::ImageEncoder;

    let dir = tempfile::tempdir().unwrap();
    let field = |tag, value| Field {
        tag,
        ifd_num: In::PRIMARY,
        value,
    };
    let fields = [
        field(Tag::Model, Value::Ascii(vec![b"Lighthouse 1".to_vec()])),
        field(Tag::Orientation, Value::Short(vec![6])),
        field(
            Tag::DateTimeOriginal,
            Value::Ascii(vec![b"2024:05:06 07:08:09".to_vec()]),
        ),
    ];
    let mut writer = Writer::new();
    fields.iter().for_each(|f| writer.push_field(f));
    let mut block = std::io::Cursor::new(Vec::new());
    writer.write(&mut block, true).unwrap();
    let mut data = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new(&mut data);
    encoder.set_exif_metadata(block.into_inner()).unwrap();
    encoder
        .write_image(&[128; 60 * 40 * 3], 60, 40, image::ExtendedColorType::Rgb8)
        .unwrap();
    let from = dir.path().join("a.jpg");
    fs::write(&from, data).unwrap();

    for id in ["png", "webp"] {
        let made = to(&from, id).unwrap();
        let after = decode(&made).unwrap();
        assert_eq!((after.width, after.height), (40, 60), "{id}");
        let rows = format!("{:?}", info(&made));
        assert!(rows.contains("Lighthouse 1"), "{id}: {rows}");
        assert!(rows.contains("2024"), "{id}: {rows}");
    }
}

#[test]
fn pages_become_a_folder_of_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let comic = dir.path().join("comic.cb7");
    fs::copy("tests/data/comic.cb7", &comic).unwrap();
    let pages = Scene::open(&comic).unwrap().pages();
    assert!(pages > 1);
    let made = to(&comic, "png").unwrap();
    assert_eq!(fs::read_dir(&made).unwrap().count(), pages);
    for id in ["pdf", "cbz"] {
        let made = to(&comic, id).unwrap();
        assert_eq!(Scene::open(&made).unwrap().pages(), pages, "{id}");
    }
}

#[test]
fn models_stand_the_same_way_up_afterwards() {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("a.obj");
    let corners = "v 0 0 0\nv 3 0 0\nv 0 2 0\nv 0 0 1\n";
    fs::write(
        &from,
        format!("{corners}f 1 3 2\nf 1 2 4\nf 1 4 3\nf 2 3 4\n"),
    )
    .unwrap();
    let before = decode(&from).unwrap();
    for id in ["stl", "3mf", "glb", "ply", "off", "amf", "wrl", "x3d"] {
        let made = to(&from, id).unwrap();
        let after = decode(&made).unwrap();
        let off = before.frames[0].pixels.iter().zip(&after.frames[0].pixels);
        let off = off.filter(|(a, b)| a.abs_diff(**b) > 8).count();
        assert!(off < 2000, "{id}: {off} differ");
    }
}

#[test]
fn drawings_stay_drawings() {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("walk.gpx");
    let point = |lat: f64, lon: f64| format!("<trkpt lat=\"{lat}\" lon=\"{lon}\"/>");
    let points = [point(60.0, 10.0), point(60.1, 10.1), point(60.0, 10.3)].concat();
    fs::write(
        &from,
        format!("<gpx><trk><trkseg>{points}</trkseg></trk></gpx>"),
    )
    .unwrap();
    assert_eq!(ids(&from)[..2], ["svg", "dxf"]);
    for id in ["svg", "dxf"] {
        assert!(decode(&to(&from, id).unwrap()).is_ok(), "{id}");
    }
}

#[test]
fn tables_keep_their_cells() {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("a.csv");
    let cells = "name,code,sum\r\n\"Ann, B\",007,2.5\r\n日本,\"a \"\"b\"\"\",-3\r\n";
    fs::write(&from, cells).unwrap();
    for id in ["xlsx", "ods", "tsv"] {
        let folder = dir.path().join(id);
        fs::create_dir(&folder).unwrap();
        let there = to(&from, id).unwrap();
        let back = export(&there, "csv", &folder, None, &mut |_| true).unwrap();
        assert_eq!(fs::read_to_string(back).unwrap(), cells, "{id}");
    }
    let json = fs::read_to_string(to(&from, "json").unwrap()).unwrap();
    assert!(json.contains(r#"{"name": "Ann, B", "code": "007", "sum": 2.5}"#));
}

#[test]
fn documents_keep_their_words() {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("a.txt");
    let words = "One & <two>\n  three\tfour\ncafé 日本 😀 {\\}\n";
    fs::write(&from, words).unwrap();
    for id in ["docx", "odt", "rtf", "epub", "html"] {
        let made = to(&from, id).unwrap();
        let back = to(&made, "txt").unwrap();
        let read = fs::read_to_string(&back).unwrap();
        for word in ["One & <two>", "three", "four", "café 日本 😀 {\\}"] {
            assert!(read.contains(word), "{id}: {read:?}");
        }
    }
    // Longer than is ever shown.
    let long = dir.path().join("long.docx");
    let text_file = dir.path().join("long.txt");
    fs::write(&text_file, "0123456789 end\n".repeat(200_000)).unwrap();
    fs::rename(to(&text_file, "docx").unwrap(), &long).unwrap();
    let back = fs::read_to_string(to(&long, "txt").unwrap()).unwrap();
    assert_eq!(back.matches("0123456789 end").count(), 200_000);
    assert!(text(&long).len() < 1_200_000);
}

#[test]
fn markdown_becomes_a_safe_page() {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("a.md");
    fs::write(&from, "# Hi\n\n*you* <script>x</script>\n").unwrap();
    let page = fs::read_to_string(to(&from, "html").unwrap()).unwrap();
    assert!(page.contains("<h1>Hi</h1>") && page.contains("<em>you</em>"));
    assert!(!page.contains("<script>"));
}

#[test]
fn damaged_documents_are_not_saved_as_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("a.docx");
    fs::write(&from, b"PK\x03\x04\0\x01\x02\xff\xfe\0\0\0".repeat(20)).unwrap();
    assert!(to(&from, "txt").is_err());
}

#[test]
fn archives_carry_everything_over() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("box");
    fs::create_dir_all(folder.join("in/empty")).unwrap();
    fs::write(folder.join("a.txt"), "alpha").unwrap();
    fs::write(folder.join("in/b.bin"), vec![7; 100_000]).unwrap();
    let formats = ["zip", "7z", "tar", "tar.gz", "tar.bz2", "tar.xz"];
    assert_eq!(ids(&folder), formats);
    for first in formats {
        let made = to(&folder, first).unwrap();
        for second in formats.iter().filter(|f| **f != first) {
            let there = dir.path().join(format!("{first}-{second}"));
            fs::create_dir(&there).unwrap();
            let again = export(&made, second, &there, None, &mut |_| true)
                .unwrap_or_else(|e| panic!("{first} to {second}: {e}"));
            assert_eq!(again, there.join(format!("box.{second}")));
            let list = text(&again);
            for name in ["a.txt", "b.bin", "empty"] {
                assert!(list.contains(name), "{first} to {second}: {list}");
            }
        }
    }
    // An archive is not offered as what it is.
    assert!(!ids(&dir.path().join("box.tar.gz")).contains(&"tar.gz"));
}

#[test]
fn an_archive_cannot_reach_outside_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("bad.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&from).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("../../evil.txt", options).unwrap();
    std::io::Write::write_all(&mut zip, b"x").unwrap();
    zip.finish().unwrap();
    let made = to(&from, "tar").unwrap();
    let mut tar = tar::Archive::new(fs::File::open(made).unwrap());
    let names: Vec<_> = tar.entries().unwrap().map(|e| e.unwrap()).collect();
    assert_eq!(names[0].path().unwrap(), Path::new("evil.txt"));
}

#[test]
fn every_kind_is_offered_its_own_kind() {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str, data: &[u8]| {
        let path = dir.path().join(name);
        fs::write(&path, data).unwrap();
        path
    };
    let jpeg = picture(dir.path(), "a.jpeg", false);
    assert!(!ids(&jpeg).contains(&"jpg") && ids(&jpeg).contains(&"png"));
    assert!(!ids(&jpeg).contains(&"mp4"));
    let video = ids(&file("a.mp4", b"\0\0\0\x18ftypmp42"));
    assert!(video.contains(&"mkv") && video.contains(&"webm") && !video.contains(&"mp4"));
    let sound = ids(&file("a.flac", b"fLaC"));
    assert!(sound.contains(&"mp3") && !sound.contains(&"mkv"));
    assert_eq!(ids(&file("a.srt", b"1\n")), ["vtt", "ass"]);
    assert!(ids(&file("a.rs", b"fn main() {}")).contains(&"html"));
    // Anything at all can at least be packed.
    assert_eq!(ids(&file("a.xyzzy", &[0, 159, 146, 150]))[0], "zip");
    assert!(ids(&dir.path().join("gone.bin")).len() < 7);
}

#[test]
fn a_video_nothing_plays_gets_a_copy_that_plays() {
    let mut have = std::process::Command::new("ffmpeg");
    have.args([
        "-v",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "testsrc=s=64x48:d=1",
    ])
    .args([
        "-f", "lavfi", "-i", "sine=d=1", "-c:v", "libvpx", "-c:a", "libopus",
    ]);
    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("a.webm");
    if !have.arg(&video).status().is_ok_and(|s| s.success()) {
        return;
    }
    let made = periscope_core::playable(&video, &mut |_| true).unwrap();
    assert!(made.extension().is_some_and(|e| e == "mp4"));
    assert!(std::fs::metadata(&made).unwrap().len() > 1000);
    // The second time it is there already, and asking to stop does nothing.
    assert_eq!(
        periscope_core::playable(&video, &mut |_| false).unwrap(),
        made
    );
    std::fs::remove_file(made).unwrap();
}
