use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use image::{Delay, Frame, ImageFormat, Rgba, RgbaImage};
use periscope_core::{
    decode, info, kind_of, natural_cmp, quick_picture, text, thumbnail, Error, Folder, Loader,
    MediaKind, PixelOrder, Scene, Sort,
};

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

fn names_in(folder: &Folder) -> Vec<&str> {
    folder
        .files
        .iter()
        .map(|p| p.file_name().unwrap().to_str().unwrap())
        .collect()
}

#[test]
fn folder_lists_everything_and_starts_on_the_opened_file() {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        "b10.jpg",
        "b9.png",
        "notes.txt",
        ".hidden.jpg",
        "clip.mkv",
        "b9.xmp",
        "b10.jpg.xmp",
        "alone.xmp",
    ] {
        std::fs::write(dir.path().join(name), b"x").unwrap();
    }
    std::fs::create_dir(dir.path().join("zoo")).unwrap();
    let folder = Folder::open(&dir.path().join("b10.jpg")).unwrap();
    // Folders first; settings files beside a photo stay out of the way.
    assert_eq!(
        names_in(&folder),
        [
            "zoo",
            "alone.xmp",
            "b9.png",
            "b10.jpg",
            "clip.mkv",
            "notes.txt"
        ]
    );
    assert_eq!(folder.index, 3);

    // Opening the folder itself starts on the first file, not a folder.
    assert_eq!(Folder::open(dir.path()).unwrap().index, 1);

    let media = Folder::open_sorted(dir.path(), Sort::Name, false, true).unwrap();
    assert_eq!(names_in(&media), ["b9.png", "b10.jpg", "clip.mkv"]);

    // A settings file asked for by name is shown.
    let asked = Folder::open(&dir.path().join("b9.xmp")).unwrap();
    assert_eq!(names_in(&asked)[asked.index], "b9.xmp");
}

#[test]
fn files_are_sorted_into_kinds() {
    let dir = tempfile::tempdir().unwrap();
    let ts = dir.path().join("code.ts");
    std::fs::write(&ts, "const a = 1;").unwrap();
    for (name, kind) in [
        ("a.JPG", MediaKind::Image),
        ("part.stl", MediaKind::Image),
        ("paper.pdf", MediaKind::Image),
        ("song.flac", MediaKind::Audio),
        ("clip.mp4", MediaKind::Video),
        ("Makefile", MediaKind::Text),
        ("thing.bin", MediaKind::Text),
    ] {
        assert_eq!(kind_of(Path::new(name)), kind, "{name}");
    }
    assert_eq!(kind_of(&ts), MediaKind::Text);
    assert_eq!(kind_of(dir.path()), MediaKind::Folder);
}

#[test]
fn text_is_read_and_binary_is_dumped() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, data: &[u8]| {
        let path = dir.path().join(name);
        std::fs::write(&path, data).unwrap();
        text(&path)
    };
    assert_eq!(write("a.txt", "héllo\n".as_bytes()), "héllo\n");
    assert_eq!(write("b.txt", b"\xff\xfeh\0i\0"), "hi");
    assert_eq!(write("c.txt", b"caf\xe9"), "café");
    assert_eq!(write("empty", b""), "");
    let dumped = write("d.bin", b"\x00\x01AB");
    assert!(dumped.starts_with("Binary file, 4 bytes"), "{dumped}");
    assert!(dumped.contains("00 01 41 42"), "{dumped}");
    let long = write("big.log", &b"line\n".repeat(300_000));
    assert!(
        long.ends_with("of 1.5 MB shown."),
        "{}",
        &long[long.len() - 60..]
    );
    assert!(text(dir.path()).contains("big.log"));
}

fn zip_of(path: &Path, files: &[(&str, &[u8])]) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, data) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn archives_are_listed_and_documents_are_read() {
    let dir = tempfile::tempdir().unwrap();
    let zipped = dir.path().join("a.zip");
    zip_of(&zipped, &[("one.txt", b"1"), ("sub/two.txt", b"22")]);
    let listing = text(&zipped);
    assert!(listing.starts_with("Zip archive, 2 entries"), "{listing}");
    assert!(listing.contains("sub/two.txt"), "{listing}");

    let docx = dir.path().join("a.docx");
    let body: &[u8] = b"<w:document><w:body><w:p><w:r><w:t>Salt &amp; </w:t></w:r><w:r><w:t>pepper</w:t></w:r></w:p><w:p><w:r><w:t>Next</w:t></w:r></w:p></w:body></w:document>";
    zip_of(&docx, &[("word/document.xml", body)]);
    assert_eq!(text(&docx).trim(), "Salt & pepper\nNext");

    let xlsx = dir.path().join("a.xlsx");
    zip_of(
        &xlsx,
        &[
            ("xl/sharedStrings.xml", b"<sst><si><t>name</t></si></sst>"),
            (
                "xl/worksheets/sheet1.xml",
                b"<worksheet><sheetData><row><c t=\"s\"><v>0</v></c><c><f>1+1</f><v>2</v></c></row></sheetData></worksheet>",
            ),
        ],
    );
    assert_eq!(text(&xlsx).trim(), "name\t2");

    let tarred = dir.path().join("a.tar.gz");
    let gz =
        flate2::write::GzEncoder::new(std::fs::File::create(&tarred).unwrap(), Default::default());
    let mut tar = tar::Builder::new(gz);
    let mut header = tar::Header::new_gnu();
    header.set_size(2);
    tar.append_data(&mut header, "inside.txt", &b"hi"[..])
        .unwrap();
    tar.into_inner().unwrap().finish().unwrap();
    assert!(text(&tarred).contains("inside.txt"));
}

/// Whether anything was drawn in the middle of the picture.
fn drawn_in_the_middle(picture: &periscope_core::Image) -> bool {
    let at = (picture.height / 2 * picture.width + picture.width / 2) as usize * 4;
    picture.frames[0].pixels[at + 3] == 255
}

/// A tetrahedron about the origin.
const CORNERS: [[f32; 3]; 4] = [
    [1.0, 1.0, 1.0],
    [-1.0, -1.0, 1.0],
    [-1.0, 1.0, -1.0],
    [1.0, -1.0, -1.0],
];
const FACES: [[usize; 3]; 4] = [[0, 1, 2], [0, 3, 1], [0, 2, 3], [1, 3, 2]];

#[test]
fn models_are_drawn() {
    let dir = tempfile::tempdir().unwrap();

    let mut binary = vec![0u8; 80];
    binary.extend(4u32.to_le_bytes());
    let mut ascii = String::from("solid t\n");
    let mut obj = String::new();
    let mut xml = String::from("<model><resources><object id=\"1\"><mesh><vertices>");
    for [x, y, z] in CORNERS {
        obj += &format!("v {x} {y} {z}\n");
        xml += &format!("<vertex x=\"{x}\" y=\"{y}\" z=\"{z}\"/>");
    }
    xml += "</vertices><triangles>";
    for face in FACES {
        binary.extend([0u8; 12]);
        ascii += "facet normal 0 0 0\nouter loop\n";
        for [x, y, z] in face.map(|i| CORNERS[i]) {
            for v in [x, y, z] {
                binary.extend(v.to_le_bytes());
            }
            ascii += &format!("vertex {x} {y} {z}\n");
        }
        binary.extend([0u8; 2]);
        ascii += "endloop\nendfacet\n";
        let [a, b, c] = face;
        obj += &format!("f {}/1 {}//2 {}\n", a + 1, b + 1, c + 1);
        xml += &format!("<triangle v1=\"{a}\" v2=\"{b}\" v3=\"{c}\"/>");
    }
    xml += "</triangles></mesh></object><object id=\"2\"><components><component objectid=\"1\" transform=\"1 0 0 0 1 0 0 0 1 5 5 5\"/></components></object></resources><build><item objectid=\"2\"/></build></model>";

    std::fs::write(dir.path().join("binary.stl"), &binary).unwrap();
    std::fs::write(dir.path().join("ascii.stl"), &ascii).unwrap();
    std::fs::write(dir.path().join("a.obj"), &obj).unwrap();
    zip_of(
        &dir.path().join("a.3mf"),
        &[("3D/3dmodel.model", xml.as_bytes())],
    );

    for name in ["binary.stl", "ascii.stl", "a.obj", "a.3mf"] {
        let path = dir.path().join(name);
        let picture = decode(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(drawn_in_the_middle(&picture), "{name}");
        // The background is left clear.
        assert_eq!(picture.frames[0].pixels[3], 0, "{name}");
        let scene = Scene::open(&path).unwrap();
        assert_eq!(scene.pages(), 0);
        let turned = scene.view(2.0, -1.0, 1.5, 300, 200).unwrap();
        assert_eq!((turned.width, turned.height), (300, 200));
        assert!(drawn_in_the_middle(&turned), "{name}");
        assert_eq!(thumbnail(&path, 100).unwrap().width, 100);
    }
}

#[test]
fn damaged_models_fail_without_crashing() {
    let dir = tempfile::tempdir().unwrap();
    let deep = b"<model><resources><object id=\"1\"><components><component objectid=\"1\"/><component objectid=\"1\"/></components></object></resources><build><item objectid=\"1\"/></build></model>";
    zip_of(&dir.path().join("loop.3mf"), &[("3D/3dmodel.model", deep)]);
    std::fs::write(dir.path().join("short.stl"), b"abc").unwrap();
    std::fs::write(dir.path().join("flat.obj"), "f 1 2 3\nv 1e39 0 0\n").unwrap();
    std::fs::write(dir.path().join("a.pdf"), b"%PDF-1.7\n garbage").unwrap();
    std::fs::write(dir.path().join("a.ttf"), b"not a font").unwrap();
    std::fs::write(dir.path().join("a.f3d"), b"not a zip").unwrap();
    for name in [
        "loop.3mf",
        "short.stl",
        "flat.obj",
        "a.pdf",
        "a.ttf",
        "a.f3d",
    ] {
        assert!(decode(&dir.path().join(name)).is_err(), "{name}");
    }
}

#[test]
fn pdf_pages_and_fusion_previews_are_shown() {
    let dir = tempfile::tempdir().unwrap();

    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[3 0 R 4 0 R]/Count 2/MediaBox[0 0 200 100]>>",
        "<</Type/Page/Parent 2 0 R>>",
        "<</Type/Page/Parent 2 0 R>>",
    ];
    let mut pdf = String::from("%PDF-1.7\n");
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf += &format!("{} 0 obj\n{body}\nendobj\n", i + 1);
    }
    let table = pdf.len();
    pdf += "xref\n0 5\n0000000000 65535 f \n";
    for offset in offsets {
        pdf += &format!("{offset:010} 00000 n \n");
    }
    pdf += &format!("trailer\n<</Size 5/Root 1 0 R>>\nstartxref\n{table}\n%%EOF\n");
    let path = dir.path().join("a.pdf");
    std::fs::write(&path, pdf).unwrap();
    let scene = Scene::open(&path).unwrap();
    assert_eq!(scene.pages(), 2);
    let page = scene.page(1, 400).unwrap();
    assert_eq!((page.width, page.height), (400, 200));
    assert_eq!(&page.frames[0].pixels[..4], [255, 255, 255, 255]);
    assert!(scene.page(2, 400).is_err());

    let png = dir.path().join("p.png");
    save_rgb(&png, 40, 30, ImageFormat::Png);
    let design = dir.path().join("a.f3d");
    zip_of(
        &design,
        &[("Previews/preview.png", &std::fs::read(&png).unwrap())],
    );
    assert_eq!(decode(&design).unwrap().width, 40);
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

#[test]
fn thumbnails_fit_the_requested_size() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide.png");
    solid(400, 100, [0, 0, 255, 255]).save(&path).unwrap();
    let small = thumbnail(&path, 128).unwrap();
    assert_eq!((small.width, small.height), (128, 32));
    assert_eq!(&small.frames[0].pixels[..4], [0, 0, 255, 255]);
    assert!(matches!(
        thumbnail(&dir.path().join("a.mp4"), 128),
        Err(Error::Unsupported)
    ));
}

#[test]
fn a_camera_preview_is_used_for_quick_display() {
    let dir = tempfile::tempdir().unwrap();
    let (large, small) = (dir.path().join("l.jpg"), dir.path().join("s.jpg"));
    save_rgb(&large, 3000, 2000, ImageFormat::Jpeg);
    save_rgb(&small, 1200, 800, ImageFormat::Jpeg);
    // With nothing stored beside it, a large picture is decoded reduced.
    let (reduced, complete) = quick_picture(&large).unwrap();
    assert!((reduced.width, complete) == (1500, false));
    let (whole, complete) = quick_picture(&small).unwrap();
    assert!((whole.width, complete) == (1200, true));
    // Cameras append a smaller copy after the main picture.
    let mut both = std::fs::read(&large).unwrap();
    both.extend(std::fs::read(&small).unwrap());
    let path = dir.path().join("camera.jpg");
    std::fs::write(&path, both).unwrap();
    assert_eq!(decode(&path).unwrap().width, 3000);
    assert_eq!(thumbnail(&path, 200).unwrap().width, 200);
}

#[test]
fn a_spoiled_minolta_preview_is_repaired() {
    let dir = tempfile::tempdir().unwrap();
    let jpeg = dir.path().join("p.jpg");
    save_rgb(&jpeg, 640, 480, ImageFormat::Jpeg);
    let mut raw = vec![0u8; 128];
    raw.extend(std::fs::read(&jpeg).unwrap());
    raw[128] = 0x02;
    let path = dir.path().join("a.mrw");
    std::fs::write(&path, raw).unwrap();
    assert_eq!(decode(&path).unwrap().width, 640);
}

#[test]
fn info_reports_size_and_dimensions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.png");
    solid(30, 20, [1, 2, 3, 255]).save(&path).unwrap();
    let rows = info(&path);
    assert!(rows
        .iter()
        .any(|(k, v)| *k == "Dimensions" && v.starts_with("30 × 20")));
    assert!(rows.iter().any(|(k, _)| *k == "Size"));
}

#[test]
fn photoshop_and_jpeg_xl_files_are_read_by_the_core() {
    let dir = tempfile::tempdir().unwrap();
    // A 2x1 RGB Photoshop file with no layers: header, three empty sections,
    // then raw planar pixels.
    let mut psd = b"8BPS".to_vec();
    psd.extend([
        0, 1, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 1, 0, 0, 0, 2, 0, 8, 0, 3,
    ]);
    psd.extend([0; 12]);
    psd.extend([0, 0, 255, 0, 0, 255, 0, 0]);
    let path = dir.path().join("a.psd");
    std::fs::write(&path, psd).unwrap();
    let picture = decode(&path).unwrap();
    assert_eq!((picture.width, picture.height), (2, 1));
    assert_eq!(picture.frames[0].pixels, [255, 0, 0, 255, 0, 255, 0, 255]);

    let broken = dir.path().join("b.jxl");
    std::fs::write(&broken, b"not a jpeg xl file").unwrap();
    assert!(matches!(decode(&broken), Err(Error::Failed(_))));
}

#[test]
fn packed_photoshop_files_skip_their_layers() {
    let dir = tempfile::tempdir().unwrap();
    // 4x2 grey, run-length coded, with a layer section full of nonsense.
    let mut psd = b"8BPS".to_vec();
    psd.extend([
        0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 4, 0, 8, 0, 1,
    ]);
    psd.extend([0; 8]);
    psd.extend([0, 0, 0, 3, 0xde, 0xad, 0xbf]);
    psd.extend([0, 1, 0, 2, 0, 5]);
    psd.extend([0xfd, 7]); // four sevens
    psd.extend([3, 1, 2, 3, 4]); // four literals
    let path = dir.path().join("a.psd");
    std::fs::write(&path, &psd).unwrap();
    let picture = decode(&path).unwrap();
    let grey: Vec<u8> = picture.frames[0].pixels.chunks(4).map(|p| p[0]).collect();
    assert_eq!(grey, [7, 7, 7, 7, 1, 2, 3, 4]);

    // A cut-off file is refused, not read past its end.
    std::fs::write(&path, &psd[..psd.len() - 3]).unwrap();
    assert!(decode(&path).is_err());
}

#[test]
fn an_animation_claiming_a_huge_canvas_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    // A GIF header for a 65535 x 65535 screen with one tiny frame.
    let mut gif = b"GIF89a".to_vec();
    gif.extend([0xff, 0xff, 0xff, 0xff, 0x80, 0, 0, 0, 0, 0, 255, 255, 255]);
    gif.extend([0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 0x01, 0, 0x3b]);
    let path = dir.path().join("huge.gif");
    std::fs::write(&path, gif).unwrap();
    assert!(matches!(decode(&path), Err(Error::Failed(_))));
}

#[test]
fn a_raw_file_claiming_an_impossible_size_is_not_developed() {
    let dir = tempfile::tempdir().unwrap();
    // A TIFF directory saying the picture is four billion pixels wide.
    let mut tiff = b"II*\0\x08\0\0\0\x02\0".to_vec();
    tiff.extend([0x00, 0x01, 4, 0, 1, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]);
    tiff.extend([0x01, 0x01, 4, 0, 1, 0, 0, 0, 0x00, 0x10, 0, 0]);
    tiff.extend([0; 4]);
    let path = dir.path().join("huge.nef");
    std::fs::write(&path, tiff).unwrap();
    assert!(matches!(decode(&path), Err(Error::Unsupported)));
}

#[test]
fn a_tiff_colour_profile_stored_as_undefined_bytes_is_applied() {
    let dir = tempfile::tempdir().unwrap();
    let profile = moxcms::ColorProfile::new_pro_photo_rgb().encode().unwrap();
    // One RGB pixel, with the profile typed as Lightroom types it.
    let entries: [(u16, u16, u32, u32); 9] = [
        (256, 3, 1, 1),
        (257, 3, 1, 1),
        (258, 3, 1, 8),
        (262, 3, 1, 2),
        (273, 4, 1, 122),
        (277, 3, 1, 3),
        (278, 3, 1, 1),
        (279, 4, 1, 3),
        (34675, 7, profile.len() as u32, 126),
    ];
    let mut tiff = b"II*\0\x08\0\0\0".to_vec();
    tiff.extend((entries.len() as u16).to_le_bytes());
    for (tag, kind, count, value) in entries {
        tiff.extend(tag.to_le_bytes());
        tiff.extend(kind.to_le_bytes());
        tiff.extend(count.to_le_bytes());
        tiff.extend(value.to_le_bytes());
    }
    tiff.extend([0; 4]);
    assert_eq!(tiff.len(), 122);
    tiff.extend([159, 63, 207, 0]);
    tiff.extend(&profile);
    let path = dir.path().join("a.tif");
    std::fs::write(&path, tiff).unwrap();
    let pixel = decode(&path).unwrap().frames.remove(0).pixels;
    assert_ne!(pixel[..3], [159, 63, 207], "the profile was ignored");
}

#[test]
fn a_padded_camera_thumbnail_is_used_without_its_bars() {
    use image::{ImageEncoder, Rgb, RgbImage};
    let jpeg = |picture: &RgbImage| {
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95)
            .write_image(
                picture,
                picture.width(),
                picture.height(),
                image::ExtendedColorType::Rgb8,
            )
            .unwrap();
        out
    };
    // A red 3:2 picture whose 4:3 thumbnail is blue with black bars.
    let main = jpeg(&RgbImage::from_pixel(900, 600, Rgb([220, 0, 0])));
    let mut padded = RgbImage::from_pixel(160, 120, Rgb([0, 0, 220]));
    for (_, y, pixel) in padded.enumerate_pixels_mut() {
        if !(7..113).contains(&y) {
            *pixel = Rgb([0, 0, 0]);
        }
    }
    let small = jpeg(&padded);
    // Carry the thumbnail in an application segment, as cameras do.
    let mut file = main[..2].to_vec();
    file.extend([0xff, 0xe2]);
    file.extend((small.len() as u16 + 2).to_be_bytes());
    file.extend(&small);
    file.extend(&main[2..]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.jpg");
    std::fs::write(&path, file).unwrap();

    let got = thumbnail(&path, 160).unwrap();
    assert_eq!((got.width, got.height), (160, 106));
    let pixels = &got.frames[0].pixels;
    for at in [0, pixels.len() - 4] {
        assert!(
            pixels[at + 2] > 150 && pixels[at] < 60,
            "bars or the big picture"
        );
    }
}

#[test]
fn numbers_in_names_compare_by_value() {
    let mut names = vec![
        "s10e2",
        "s2e10",
        "s2e9",
        "s02e11",
        "n99999999999999999999999",
        "n100000000000000000000000",
        "v007",
        "v7",
        "v8",
        "x0",
        "x",
        "x00a",
    ];
    names.sort_by(|a, b| natural_cmp(a, b));
    assert_eq!(
        names,
        [
            "n99999999999999999999999",
            "n100000000000000000000000",
            "s2e9",
            "s2e10",
            "s02e11",
            "s10e2",
            "v007",
            "v7",
            "v8",
            "x",
            "x0",
            "x00a",
        ]
    );
}

#[test]
fn folders_sort_by_date_and_size() {
    let dir = tempfile::tempdir().unwrap();
    let start = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    // Name, length, seconds after the start.
    for (name, length, age) in [("a.jpg", 30, 2), ("b.jpg", 10, 3), ("c.jpg", 20, 1)] {
        let file = std::fs::File::create(dir.path().join(name)).unwrap();
        file.set_len(length).unwrap();
        file.set_modified(start + std::time::Duration::from_secs(age))
            .unwrap();
    }
    let names = |sort, descending| -> String {
        let folder = Folder::open_sorted(dir.path(), sort, descending, false).unwrap();
        let first =
            |p: &std::path::PathBuf| p.file_name().unwrap().to_str().unwrap()[..1].to_string();
        folder.files.iter().map(first).collect()
    };
    assert_eq!(names(Sort::Name, false), "abc");
    assert_eq!(names(Sort::Date, false), "cab");
    assert_eq!(names(Sort::Size, false), "bca");
    assert_eq!(names(Sort::Size, true), "acb");
}

#[test]
fn details_of_a_misnamed_picture_include_its_size() {
    let dir = std::env::temp_dir().join(format!("periscope-misnamed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("really-a-png.jpg");
    image::RgbImage::new(30, 20)
        .save_with_format(&path, image::ImageFormat::Png)
        .unwrap();
    let rows = periscope_core::info(&path);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(rows
        .iter()
        .any(|(k, v)| *k == "Dimensions" && v.starts_with("30 × 20")));
}

#[test]
fn pictures_claiming_impossible_sizes_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    // A BMP header for a 500,000 x 500,000 picture with no pixels behind it.
    let mut bmp = b"BM".to_vec();
    bmp.extend([54, 0, 0, 0, 0, 0, 0, 0, 54, 0, 0, 0, 40, 0, 0, 0]);
    bmp.extend(500_000u32.to_le_bytes());
    bmp.extend(500_000u32.to_le_bytes());
    bmp.extend([1, 0, 24, 0]);
    bmp.extend([0; 24]);
    // The same claim in a PPM.
    let ppm = b"P6 500000 500000 255\n".to_vec();
    for (name, data) in [("huge.bmp", bmp), ("huge.ppm", ppm)] {
        let path = dir.path().join(name);
        std::fs::write(&path, data).unwrap();
        assert!(decode(&path).is_err(), "{name}");
        assert!(periscope_core::thumbnail(&path, 192).is_err(), "{name}");
    }
}

#[test]
fn a_picture_with_no_width_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("empty.pbm");
    std::fs::write(&path, b"P4 0 9\n").unwrap();
    assert!(decode(&path).is_err());
}

#[test]
fn flipping_reads_ahead_and_falls_back() {
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<_> = (0..6)
        .map(|i| dir.path().join(format!("{i}.png")))
        .collect();
    for file in &files {
        solid(2600, 1300, [1, 2, 3, 255]).save(file).unwrap();
    }
    let loader = Loader::new(PixelOrder::Rgba);
    assert!(loader.quick_ready(&files[5]).is_none());
    loader.read_ahead(files.clone());
    let start = std::time::Instant::now();
    while files.iter().any(|f| loader.quick_ready(f).is_none()) {
        assert!(start.elapsed().as_secs() < 30, "read-ahead did not finish");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let (quick, complete) = loader.quick_ready(&files[5]).unwrap();
    assert_eq!((quick.width, quick.height, complete), (2048, 1024, false));
    // The full load is still the full picture.
    assert_eq!(loader.load(&files[5]).unwrap().width, 2600);
    assert!(loader.quick_ready(&files[5]).unwrap().1);

    let other = dir.path().join("a.heic");
    std::fs::write(&other, b"not something the core reads").unwrap();
    assert!(matches!(loader.quick(&other), Err(Error::Unsupported)));
    loader.set_fallback(Box::new(|_, max| {
        let mut image = decode_tiny();
        image.width = max.min(1);
        Some(image)
    }));
    assert_eq!(loader.quick(&other).unwrap().0.width, 1);
}

fn decode_tiny() -> periscope_core::Image {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.png");
    solid(1, 1, [0, 0, 0, 255]).save(&path).unwrap();
    decode(&path).unwrap()
}

#[test]
fn an_animation_is_previewed_from_its_first_frame_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("moving.gif");
    let delay = || Delay::from_numer_denom_ms(50, 1);
    let frame = |c| Frame::from_parts(solid(40, 30, c), 0, 0, delay());
    let mut gif = image::codecs::gif::GifEncoder::new(std::fs::File::create(&path).unwrap());
    gif.encode_frames([frame([255, 0, 0, 255]), frame([0, 0, 255, 255])])
        .unwrap();
    drop(gif);

    let (quick, complete) = periscope_core::quick_picture(&path).unwrap();
    assert!(!complete, "the rest is still to come");
    assert_eq!((quick.width, quick.height, quick.frames.len()), (40, 30, 1));
    // A delay marks a frame at its real size, not to be stretched like a preview.
    assert_eq!(quick.frames[0].delay_ms, 50);
    assert_eq!(&quick.frames[0].pixels[..4], [255, 0, 0, 255]);
    assert_eq!(periscope_core::decode(&path).unwrap().frames.len(), 2);
    assert_eq!(periscope_core::thumbnail(&path, 20).unwrap().width, 20);

    // A GIF that does not move is all there at once.
    let still = dir.path().join("still.gif");
    solid(40, 30, [0, 255, 0, 255]).save(&still).unwrap();
    let (quick, complete) = periscope_core::quick_picture(&still).unwrap();
    assert!(complete);
    assert_eq!(quick.frames[0].delay_ms, 0);
}

#[test]
fn a_large_picture_gets_a_copy_for_the_screen() {
    let dir = tempfile::tempdir().unwrap();
    let large = dir.path().join("large.png");
    save_rgb(&large, 400, 200, ImageFormat::Png);
    let small = dir.path().join("small.png");
    save_rgb(&small, 110, 60, ImageFormat::Png);

    let loader = Loader::new(PixelOrder::Rgba);
    loader.load(&large).unwrap();
    assert!(loader.screen_copy(&large).is_none(), "no screen said yet");
    loader.set_screen(100);
    // One decoded before the screen was known gets its copy when asked.
    let copy = loader.screen_copy(&large).unwrap();
    assert_eq!((copy.width, copy.height), (100, 50));
    assert!(Arc::ptr_eq(&copy, &loader.screen_copy(&large).unwrap()));
    assert_eq!(loader.load(&large).unwrap().width, 400);
    // One hardly larger than the screen is drawn as it is.
    loader.load(&small).unwrap();
    assert!(loader.screen_copy(&small).is_none());
}

#[test]
fn a_heavy_system_decoder_is_asked_once_and_little_at_a_time() {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    static RUNNING: AtomicUsize = AtomicUsize::new(0);
    static MOST: AtomicUsize = AtomicUsize::new(0);
    let dir = tempfile::tempdir().unwrap();
    // Nothing the core reads, like a HEIC on Linux.
    let files: Vec<_> = (0..8)
        .map(|i| {
            let path = dir.path().join(format!("{i}.heic"));
            std::fs::write(&path, b"\0\0\0\x18ftypheic\0\0\0\0mif1heic").unwrap();
            path
        })
        .collect();

    let loader = Loader::new(PixelOrder::Rgba);
    loader.set_heavy_fallback(Box::new(|_, max| {
        CALLS.fetch_add(1, Ordering::SeqCst);
        MOST.fetch_max(RUNNING.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(40));
        RUNNING.fetch_sub(1, Ordering::SeqCst);
        let side = max.min(64);
        Some(periscope_core::Image {
            width: side,
            height: side,
            frames: vec![periscope_core::Frame {
                pixels: vec![255; (side * side * 4) as usize],
                delay_ms: 0,
            }],
        })
    }));

    // The screen asks for one picture three ways at once, as the app does.
    std::thread::scope(|scope| {
        scope.spawn(|| assert_eq!(loader.load(&files[0]).unwrap().width, 64));
        scope.spawn(|| assert!(loader.quick(&files[0]).unwrap().1, "it is all there"));
        scope.spawn(|| loader.system_thumbnail(&files[0], 16).unwrap());
        scope.spawn(|| loader.system_thumbnail(&files[0], 16).unwrap());
    });
    assert_eq!(CALLS.load(Ordering::SeqCst), 2, "one full, one thumbnail");
    loader.load(&files[0]).unwrap();
    loader.system_thumbnail(&files[0], 16).unwrap();
    assert_eq!(CALLS.load(Ordering::SeqCst), 2, "both were kept");

    MOST.store(0, Ordering::SeqCst);
    std::thread::scope(|scope| {
        for file in &files[1..] {
            let loader = &loader;
            scope.spawn(move || loader.system_thumbnail(file, 16).unwrap());
        }
    });
    assert!(MOST.load(Ordering::SeqCst) <= 2);
}
