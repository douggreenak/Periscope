//! The less common formats, from the smallest files that show each working.

use periscope_core::{decode, kind_of, text, MediaKind, Scene};
use std::io::Write;
use std::path::PathBuf;

fn file(name: &str, data: impl AsRef<[u8]>) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, data).unwrap();
    (dir, path)
}

/// The share of the picture that is drawn on, in ten-thousandths.
fn drawn(name: &str, data: impl AsRef<[u8]>) -> usize {
    let (_dir, path) = file(name, data);
    assert_eq!(kind_of(&path), MediaKind::Image, "{name}");
    assert!(Scene::is_for(&path), "{name}");
    let picture = decode(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
    let pixels = &picture.frames[0].pixels;
    pixels.chunks_exact(4).filter(|p| p[3] > 0).count() * 10_000 / (pixels.len() / 4)
}

fn read(name: &str, data: impl AsRef<[u8]>) -> String {
    let (_dir, path) = file(name, data);
    assert_eq!(kind_of(&path), MediaKind::Text, "{name}");
    text(&path)
}

const PLY: &str = "ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\n\
    property float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n\
    0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n";

#[test]
fn contents_decide_when_the_name_does_not() {
    assert!(drawn("scan", PLY) > 200);
    assert!(drawn("scan.unheard-of", PLY) > 200);
    // The same extension, but a SystemTap script and a compiled object.
    assert_eq!(read("probe.stp", "probe begin {}\n"), "probe begin {}\n");
    assert!(read("main.obj", b"\x64\x86\0\0\0").starts_with("Binary file"));
    // A name that promises a preview, without one.
    assert!(read("private.key", "-----BEGIN KEY-----\n").starts_with("-----BEGIN"));
}

#[test]
fn models_with_faces() {
    assert!(drawn("a.off", "OFF\n3 1 0\n0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n") > 200);
    let amf = "<amf><object><mesh><vertices>\
        <vertex><coordinates><x>0</x><y>0</y><z>0</z></coordinates></vertex>\
        <vertex><coordinates><x>1</x><y>0</y><z>0</z></coordinates></vertex>\
        <vertex><coordinates><x>0</x><y>1</y><z>1</z></coordinates></vertex></vertices>\
        <volume><triangle><v1>0</v1><v2>1</v2><v3>2</v3></triangle></volume></mesh></object></amf>";
    assert!(drawn("a.amf", amf) > 200);
    // Three corners of three floats each, in the file itself.
    let gltf = r#"{"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0,"scale":[2,2,2]}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}],
        "bufferViews":[{"buffer":0,"byteLength":36}],
        "buffers":[{"byteLength":36,"uri":"data:;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAA"}]}"#;
    assert!(drawn("a.gltf", gltf) > 200);
    // A model may not reach for files outside its folder.
    let (_dir, path) = file(
        "b.gltf",
        gltf.replace("data:;base64,AAAA", "../../etc/passwd?"),
    );
    assert!(decode(&path).is_err());
}

#[test]
fn drawings_and_paths() {
    // A block holding a circle, placed twice.
    let dxf =
        "0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nB\n10\n0\n20\n0\n0\nCIRCLE\n10\n0\n20\n0\n40\n5\n\
        0\nENDBLK\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nINSERT\n2\nB\n10\n0\n20\n0\n\
        0\nINSERT\n2\nB\n10\n20\n20\n0\n0\nENDSEC\n0\nEOF\n";
    assert!(drawn("a.dxf", dxf) > 5);
    let empty = "0\nSECTION\n2\nENTITIES\n0\nENDSEC\n0\nEOF\n";
    assert!(decode(&file("b.dxf", empty).1).is_err());
    assert!(
        drawn(
            "a.gcode",
            "G1 X0 Y0 Z0.2\nG1 X10 Y0 E1\nG2 X20 Y10 I0 J10 E2 ; arc\n"
        ) > 1
    );
    // No plastic at all: a mill.
    assert!(drawn("a.nc", "G0 X0 Y0\nG1 X10 Y0 Z-1\nG1 X10 Y10\n") > 5);
}

#[test]
fn step_edges_are_placed_once() {
    // One edge, in a part that is placed ten along X, and again loose.
    let step = "ISO-10303-21;\nDATA;\n\
        #1=CARTESIAN_POINT('it''s',(0.,0.,0.));\n#2=CARTESIAN_POINT('',(0.,0.,1.E0));\n\
        #3=VERTEX_POINT('',#1);\n#4=VERTEX_POINT('',#2);\n\
        #5=DIRECTION('',(0.,0.,1.));\n#6=VECTOR('',#5,1.);\n#7=LINE('',#1,#6);\n\
        #8=EDGE_CURVE('',#3,#4,#7,.T.);\n#9=DIRECTION('',(1.,0.,0.));\n\
        #10=AXIS2_PLACEMENT_3D('',#1,#5,#9);\n#11=CARTESIAN_POINT('',(10.,0.,0.));\n\
        #12=AXIS2_PLACEMENT_3D('',#11,#5,#9);\n#20=SHAPE_REPRESENTATION('',(#10,#8),#99);\n\
        #21=SHAPE_REPRESENTATION('',(#10,#12),#99);\n\
        #22=ITEM_DEFINED_TRANSFORMATION('','',#10,#12);\n\
        #23=(REPRESENTATION_RELATIONSHIP('','',#20,#21)\
        REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#22)SHAPE_REPRESENTATION_RELATIONSHIP());\n\
        #30=SHAPE_REPRESENTATION('',(#8),#99);\nENDSEC;\nEND-ISO-10303-21;\n";
    // Were the loose copy drawn too, the edge would be a tenth as tall.
    let (_dir, path) = file("a.step", step);
    let picture = decode(&path).unwrap();
    let rows = picture.frames[0]
        .pixels
        .chunks_exact(picture.width as usize * 4)
        .filter(|row| row.chunks_exact(4).any(|p| p[3] > 0))
        .count();
    assert!(rows > picture.height as usize / 2, "{rows} rows");
}

#[test]
fn archives_are_listed() {
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), Default::default());
    gz.write_all(b"plain words").unwrap();
    assert_eq!(read("a.txt.gz", gz.finish().unwrap()), "plain words");
    let ar = format!(
        "!<arch>\n{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\nabc\n",
        "x.o/", 0, 0, 0, 644, 3
    );
    assert!(read("a.ar", ar).contains("x.o"));
    let entry = |mode: &str, name: &str, body: &str| {
        let mut out = format!("070701{0:08}{mode:0>8}{0:08}{0:08}{0:08}{0:08}{1:08x}{0:08}{0:08}{0:08}{0:08}{2:08x}{0:08}{name}\0", 0, body.len(), name.len() + 1);
        while out.len() % 4 != 0 {
            out.push('\0');
        }
        out.push_str(body);
        while out.len() % 4 != 0 {
            out.push('\0');
        }
        out
    };
    let cpio = entry("41ed", "dir", "")
        + &entry("81a4", "dir/f.txt", "hello")
        + &entry("0", "TRAILER!!!", "");
    let list = read("a.cpio", cpio);
    assert!(
        list.contains("2 entries") && list.contains("5 bytes  dir/f.txt"),
        "{list}"
    );
    // RAR 5: checksum, size, then type 2, no flags, file flags 0, size 12,
    // attributes, no compression, Unix, and the name.
    let rar = b"Rar!\x1a\x07\x01\x00\0\0\0\0\x0d\x02\x00\x00\x0c\x00\x00\x01\x05a.txt\0\0\0\0\x03\x05\x00\x00";
    assert!(read("a.rar", rar).contains("12 bytes  a.txt"));
}

#[test]
fn documents_give_their_words() {
    assert_eq!(
        read(
            "a.rtf",
            br"{\rtf1{\fonttbl{\f0 Arial;}}\f0 caf\'e9 \u8212?\par two}"
        ),
        "café —\ntwo"
    );
    let mail = "From: =?utf-8?B?Sm9zw6k=?= <j@example.com>\nSubject: =?utf-8?Q?Caf=C3=A9_plan?=\n\
        Content-Type: multipart/mixed; boundary=\"B\"\n\n--B\nContent-Type: text/html\n\n\
        <style>x</style><p>Tea &amp; <b>cake</b></p>\n--B\nContent-Type: image/png; name=\"x.png\"\n\nAA\n--B--\n";
    let mail = read("a.eml", mail);
    for expected in [
        "From: José",
        "Subject: Café plan",
        "Tea & cake",
        "Attached: x.png",
    ] {
        assert!(mail.contains(expected), "{expected} not in {mail}");
    }
}

/// The colour at one place, of a picture made for the test.
fn colour(name: &str, data: impl AsRef<[u8]>, x: usize, y: usize) -> [u8; 4] {
    let (_dir, path) = file(name, data);
    assert_eq!(kind_of(&path), MediaKind::Image, "{name}");
    let p = decode(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
    let at = (y * p.width as usize + x) * 4;
    p.frames[0].pixels[at..at + 4].try_into().unwrap()
}

#[test]
fn old_pictures() {
    const RED: [u8; 4] = [255, 0, 0, 255];
    let xpm = "/* XPM */ char *a[] = {\"2 1 2 1\", \"a c #ff0000\", \"b c None\", \"ab\"};";
    assert_eq!(colour("a.xpm", xpm, 0, 0), RED);
    assert_eq!(colour("a.xpm", xpm, 1, 0), [0; 4]);
    let xbm = "#define a_width 8\n#define a_height 1\nstatic char a[] = {0x01};";
    assert_eq!(colour("a.xbm", xbm, 0, 0), [0, 0, 0, 255]);
    assert_eq!(colour("a.xbm", xbm, 1, 0), [255; 4]);
    // A Sun raster of one pixel, blue first.
    let mut sun = Vec::new();
    for v in [0x59a6_6a95u32, 1, 1, 24, 4, 1, 0, 0] {
        sun.extend(v.to_be_bytes());
    }
    sun.extend([0, 0, 255, 0]);
    assert_eq!(colour("a.ras", &sun, 0, 0), RED);
    // Two lines of floats, stored from the bottom up.
    let mut pfm = b"PF\n1 2\n-1.0\n".to_vec();
    for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0] {
        pfm.extend(v.to_le_bytes());
    }
    assert_eq!(colour("a.pfm", &pfm, 0, 0), RED);
    // A FITS of two by one in three planes, against a black neighbour.
    let mut fits = String::new();
    for card in [
        "SIMPLE  = T",
        "BITPIX  = 8",
        "NAXIS   = 3",
        "NAXIS1  = 2",
        "NAXIS2  = 1",
        "NAXIS3  = 3",
        "END",
    ] {
        fits += &format!("{card:<80}");
    }
    let mut fits = format!("{fits:<2880}").into_bytes();
    fits.extend([255, 0, 0, 0, 0, 0]);
    assert_eq!(colour("a.fits", &fits, 0, 0), RED);
    // Wrong or cut-off files say so.
    for name in ["a.pcx", "a.xcf", "a.dcm", "a.icns", "a.jp2", "a.ktx2"] {
        let (_dir, path) = file(name, b"nonsense");
        assert!(decode(&path).is_err(), "{name}");
    }
}

#[test]
fn scenes_and_maps() {
    let dae = r##"<COLLADA><library_geometries><geometry id="g"><mesh>
        <source id="p"><float_array>0 0 0 1 0 0 0 1 0</float_array></source>
        <vertices id="v"><input semantic="POSITION" source="#p"/></vertices>
        <triangles><input semantic="VERTEX" source="#v" offset="0"/><p>0 1 2</p></triangles>
        </mesh></geometry></library_geometries><library_visual_scenes><visual_scene>
        <node><instance_geometry url="#g"/></node></visual_scene></library_visual_scenes></COLLADA>"##;
    assert!(drawn("a.dae", dae) > 200);
    let wrl = "#VRML V2.0 utf8\nTransform { translation 1 0 0 children [ Shape { geometry Box { size 1 2 3 } } ] }";
    assert!(drawn("a.wrl", wrl) > 200);
    assert!(
        drawn(
            "a.x3d",
            "<X3D><Scene><Shape><Sphere radius='2'/></Shape></Scene></X3D>"
        ) > 200
    );
    let fbx = "Objects: {\n Geometry: 1, \"Geometry::\", \"Mesh\" {\n Vertices: *9 { a: 0,0,0,1,0,0,0,1,0 }\n\
        PolygonVertexIndex: *3 { a: 0,1,-3 }\n }\n Model: 2, \"Model::\", \"Mesh\" { }\n}\n\
        Connections: {\n C: \"OO\",1,2\n C: \"OO\",2,0\n}\n";
    assert!(drawn("a.fbx", fbx) > 200);
    let usda = "#usda 1.0\ndef Xform \"a\"\n{\n def Cube \"b\"\n {\n double size = 2\n }\n}\n";
    assert!(drawn("a.usda", usda) > 200);
    let map = r#"{"type":"Polygon","coordinates":[[[0,0],[1,0],[1,1],[0,0]]]}"#;
    assert!(drawn("a.geojson", map) > 10);
    assert!(drawn("a.hpgl", "IN;PU0,0;PD100,0,100,100;PU;") > 10);
    let board = "%FSLAX24Y24*%\n%MOIN*%\n%ADD10R,0.5X0.5*%\nD10*\nX0Y0D03*\nX10000Y0D03*\nM02*\n";
    assert!(drawn("a.gbr", board) > 200);
}

#[test]
fn comics_have_pages() {
    let png = |shade: u8| {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(8, 8, image::Rgb([shade; 3]))
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    };
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    // Out of order, and with something that is no page.
    for (name, shade) in [("p10.png", 200), ("p2.png", 100)] {
        zip.start_file(name, options).unwrap();
        zip.write_all(&png(shade)).unwrap();
    }
    zip.start_file("info.xml", options).unwrap();
    let (_dir, path) = file("a.cbz", zip.finish().unwrap().into_inner());
    let scene = Scene::open(&path).unwrap();
    assert_eq!(scene.pages(), 2);
    assert_eq!(scene.page(0, 64).unwrap().frames[0].pixels[0], 100);
    assert_eq!(scene.page(1, 64).unwrap().frames[0].pixels[0], 200);
    assert!(scene.page(2, 64).is_err());
}

#[test]
fn data_told_in_words() {
    let torrent = read("a.torrent", "d4:infod6:lengthi5e4:name5:a.txtee");
    assert!(
        torrent.contains("Torrent: a.txt") && torrent.contains("1 files"),
        "{torrent}"
    );
    assert!(read("a.torrent", "d4:infoi1").starts_with("d4:info"));
    let mut dbf = vec![3, 0, 0, 0, 1, 0, 0, 0, 65, 0, 4, 0];
    dbf.resize(32, 0);
    dbf.extend(b"NAME\0\0\0\0\0\0\0C\0\0\0\0\x03");
    dbf.resize(64, 0);
    dbf.extend(b"\x0d Zoe");
    assert!(read("a.dbf", dbf).contains("NAME\nZoe"));
    let mut npy = b"\x93NUMPY\x01\x00\x3a\x00".to_vec();
    npy.extend(
        format!(
            "{:<58}",
            "{'descr': '<i2', 'fortran_order': False, 'shape': (2,), }"
        )
        .bytes(),
    );
    npy.extend([1, 0, 0xff, 0xff]);
    assert!(read("a.npy", npy).ends_with("1\t-1\n"));
    // Every kind that is told in words shows the bytes of anything else.
    for name in [
        "a.exe", "a.so", "a.class", "a.wasm", "a.h5", "a.mobi", "a.wpd", "a.arj", "a.lzh", "a.vhd",
        "a.msi",
    ] {
        assert!(
            read(name, b"\0\x01\x02nonsense").starts_with("Binary file"),
            "{name}"
        );
    }
}

/// A PICT with a red box, and a line of text.
#[test]
fn pictures_from_old_programs() {
    let mut pict = vec![0u8; 512];
    pict.extend([0, 0, 0, 0, 0, 0, 0, 100, 0, 100, 0, 0x11, 2, 0xff, 0x0c, 0]);
    pict.extend([0u8; 24]);
    pict.extend([0, 0x1a, 0xff, 0xff, 0, 0, 0, 0]);
    pict.extend([0, 0x31, 0, 10, 0, 10, 0, 90, 0, 90, 0, 0xff]);
    assert_eq!(colour("a.pict", &pict, 1000, 1000)[..3], [255, 0, 0]);
    assert_eq!(colour("a.pict", &pict, 50, 50)[..3], [255, 255, 255]);

    // Flash: one square, a hundred across, in blue.
    let mut bits = String::new();
    let mut put = |v: i32, n: usize| {
        let v = v as u32 & if n == 32 { u32::MAX } else { (1 << n) - 1 };
        bits.push_str(&format!("{v:0n$b}"));
    };
    put(12, 5);
    for v in [0, 2000, 0, 2000] {
        put(v, 12);
    }
    let rect = pack(&bits);
    let mut shape = vec![1, 0];
    shape.extend(&rect);
    shape.extend([1, 0, 0, 0, 255, 0, 0x10]);
    let mut bits = String::new();
    // From the corner, with the first colour, round the four sides.
    bits.push_str("0001001");
    for (x, y) in [(2000, 0), (0, 2000), (-2000, 0), (0, -2000)] {
        bits.push_str("11");
        bits.push_str("1010");
        bits.push('1');
        for v in [x, y] {
            bits.push_str(&format!("{:012b}", v & 0xfff));
        }
    }
    bits.push_str("000000");
    shape.extend(pack(&bits));
    let mut swf = b"FWS\x05\0\0\0\0".to_vec();
    swf.extend(&rect);
    swf.extend([0, 12, 1, 0]);
    swf.extend((2u16 << 6 | 63).to_le_bytes());
    swf.extend((shape.len() as u32).to_le_bytes());
    swf.extend(&shape);
    // Placed by number, at a depth, without being moved; then shown.
    swf.extend((26u16 << 6 | 6).to_le_bytes());
    swf.extend([6, 1, 0, 1, 0, 0]);
    swf.extend([0x40, 0, 0, 0]);
    let size = swf.len() as u32;
    swf[4..8].copy_from_slice(&size.to_le_bytes());
    assert_eq!(colour("a.swf", &swf, 500, 500)[..3], [0, 0, 255]);
}

/// Bits written as text, to bytes.
fn pack(bits: &str) -> Vec<u8> {
    bits.as_bytes()
        .chunks(8)
        .map(|c| (0..8).fold(0, |v, i| v << 1 | u8::from(c.get(i) == Some(&b'1'))))
        .collect()
}

#[test]
fn more_data_told_in_words() {
    let hex = ":0D01000048656C6C6F2C20776F726C642169\n:00000001FF\n";
    let shown = read("a.hex", hex);
    assert!(shown.contains("13 bytes"), "{shown}");
    assert!(shown.contains("Hello, world!"), "{shown}");
    assert!(!shown.contains("damaged"), "{shown}");
    // Any other text of that name stays as it is.
    assert_eq!(read("b.hex", "not code"), "not code");

    let creo = "#UGC:2 PART 997 420 \\\n#-END_OF_UGC_HEADER\n@name 4 10\n3 4 Someone\n\
        @bounding_box 22 2\n2 22 [2][3]\n$,,\n$4024,4034,403E\n";
    let creo = creo.replace("$,,", "$0,0,0");
    let shown = read("a.prt", &creo);
    assert!(shown.contains("Creo part"), "{shown}");
    assert!(shown.contains("10.00 × 20.00 × 30.00"), "{shown}");
    // Creo numbers its files.
    assert!(read("a.prt.12", &creo).contains("Someone"));

    let parasolid = "**PART1;\nAPPL=Some CAD;\nUSER=unknown;\n**END_OF_HEADER***\n";
    let shown = read("a.x_b", parasolid);
    assert!(
        shown.contains("Some CAD") && !shown.contains("unknown"),
        "{shown}"
    );

    let mut pyc = 3650u16.to_le_bytes().to_vec();
    pyc[0] = 0x20;
    pyc[1] = 0x0e;
    pyc.extend(b"\r\n\0\0\0\0\0\0\0\0\0\0\0\0\xfa\x05hello");
    assert!(read("a.pyc", pyc).contains("hello"));
}

#[test]
fn seven_zip_comics_have_pages() {
    let (_dir, path) = file("a.cb7", include_bytes!("data/comic.cb7"));
    assert_eq!(kind_of(&path), MediaKind::Image);
    let scene = Scene::open(&path).unwrap();
    assert_eq!(scene.pages(), 3);
    for i in 0..3 {
        let page = scene.page(i, 1000).unwrap();
        assert_eq!((page.width, page.height), (8, 4));
    }
    assert!(scene.page(3, 1000).is_err());
}

/// Settings alone are not movements, and once drew a line far off the bed.
#[test]
fn printer_settings_are_not_drawn() {
    let moves = "G1 X10 Y10 Z1 E1\nG1 X20 Y10 E2\nG1 X20 Y20 E3\nG1 X10 Y20 E4\n";
    let with = format!("M201 X9000 Y9000 Z500 E10000\nM203 X500 Y500\n{moves}");
    assert_eq!(drawn("a.gcode", moves), drawn("a.gcode", with));
}

/// A TIFF of one strip from its tags, all of type "long", and its pixels.
fn tiff(tags: &[(u16, u32)], colours: &[u16], pixels: &[u8]) -> Vec<u8> {
    let count = tags.len() + 3;
    let map_at = 8 + 2 + count * 12 + 4;
    let pixels_at = map_at + colours.len() * 2;
    let mut all: Vec<(u16, u16, u32, u32)> = tags.iter().map(|&(t, v)| (t, 4, 1, v)).collect();
    all.push((273, 4, 1, pixels_at as u32));
    all.push((279, 4, 1, pixels.len() as u32));
    all.push((320, 3, colours.len() as u32, map_at as u32));
    all.sort();
    let mut d = b"II*\0\x08\0\0\0".to_vec();
    d.extend((count as u16).to_le_bytes());
    for (tag, kind, count, value) in all {
        d.extend(tag.to_le_bytes());
        d.extend(kind.to_le_bytes());
        d.extend(count.to_le_bytes());
        d.extend(value.to_le_bytes());
    }
    d.extend([0; 4]);
    d.extend(colours.iter().flat_map(|c| c.to_le_bytes()));
    d.extend(pixels);
    d
}

#[test]
fn tiffs_with_a_palette_or_zstandard() {
    // Sixteen colours, of which 2 is orange and 15 blue.
    let mut colours = [0u16; 48];
    (colours[2], colours[16 + 2]) = (0xffff, 0x8000);
    colours[32 + 15] = 0xffff;
    let tags = |photometric| {
        [
            (256, 2),
            (257, 1),
            (258, 4),
            (259, 1),
            (262, photometric),
            (277, 1),
            (278, 1),
        ]
    };
    let data = tiff(&tags(3), &colours, &[0x2f]);
    assert_eq!(colour("p.tif", &data, 0, 0), [255, 128, 0, 255]);
    assert_eq!(colour("p.tif", &data, 1, 0), [0, 0, 255, 255]);

    // One raw block, saying it holds two bytes.
    let packed = [0x28, 0xb5, 0x2f, 0xfd, 0x20, 2, 0x11, 0, 0, 7, 200];
    let tags = [
        (256, 2),
        (257, 1),
        (258, 8),
        (259, 50_000),
        (262, 1),
        (277, 1),
        (278, 1),
    ];
    let data = tiff(&tags, &[0], &packed);
    assert_eq!(colour("z.tif", &data, 1, 0), [200, 200, 200, 255]);
}

#[test]
fn pictures_with_deep_colour_or_odd_names() {
    let mut data = b"farbfeld\0\0\0\x01\0\0\0\x01".to_vec();
    data.extend([0xff, 0xff, 0x80, 0x80, 0, 0, 0xff, 0xff]);
    assert_eq!(colour("a.ff", &data, 0, 0), [255, 128, 0, 255]);
    data.pop();
    let (_dir, path) = file("cut.ff", &data);
    assert!(decode(&path).is_err());

    // Half the light is not half the number.
    let hdr = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 1\n\x80\x80\x00\x80";
    let [r, g, b, a] = colour("a.hdr", hdr, 0, 0);
    assert!(
        r.abs_diff(188) <= 1 && r == g && b == 0 && a == 255,
        "{r} {g} {b}"
    );

    // A bitmap as on the clipboard, with no header of a file.
    let mut dib = vec![40, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 24, 0];
    dib.resize(40, 0);
    dib.extend([1, 2, 3, 0]);
    assert_eq!(colour("a.dib", &dib, 0, 0), [3, 2, 1, 255]);
    // And one named as something else altogether.
    let mut bmp = b"BM".to_vec();
    bmp.extend([58, 0, 0, 0, 0, 0, 0, 0, 54, 0, 0, 0]);
    bmp.extend(&dib);
    assert_eq!(colour("a.dcm", &bmp, 0, 0), [3, 2, 1, 255]);
}

#[test]
fn hidden_files_are_shown_when_asked_for() {
    let (dir, _) = file("seen.txt", "a");
    std::fs::write(dir.path().join(".unseen.txt"), "b").unwrap();
    let count = || {
        periscope_core::Folder::open(dir.path())
            .unwrap()
            .files
            .len()
    };
    if cfg!(unix) {
        assert_eq!(count(), 1);
        periscope_core::show_hidden(true);
        assert_eq!(count(), 2);
        periscope_core::show_hidden(false);
    }
}

#[test]
fn sensor_data_in_an_early_canon_file_is_no_picture() {
    use image::{DynamicImage, ImageFormat};
    let jpeg = |picture: DynamicImage| {
        let mut out = std::io::Cursor::new(Vec::new());
        picture.write_to(&mut out, ImageFormat::Jpeg).unwrap();
        out.into_inner()
    };
    let mut data = b"II\x1a\0\0\0HEAPCCDR".to_vec();
    data.resize(26, 0);
    // The sensor's is the larger, but grey.
    data.extend(jpeg(DynamicImage::new_luma8(1800, 1200)));
    data.extend(jpeg(DynamicImage::new_rgb8(900, 600)));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.crw");
    std::fs::write(&path, &data).unwrap();
    assert_eq!(periscope_core::decode(&path).unwrap().width, 900);
}

/// Small pictures of one colour each: a still one, and three that take turns.
const BPG: &[u8] = &[
    0x42, 0x50, 0x47, 0xfb, 0x60, 0x00, 0x3c, 0x2c, 0x00, 0x02, 0xb9, 0x35, 0x44, 0x01, 0xc1, 0x73,
    0x18, 0x30, 0x08, 0x90, 0x00, 0x00, 0x01, 0x28, 0x01, 0xaf, 0x05, 0x78, 0x7e, 0xa6, 0x4e, 0x47,
    0xf9, 0xfb, 0xff, 0xff, 0xff, 0x17, 0x1b, 0xdf, 0xff, 0x65, 0xca, 0xa9, 0xc2, 0xda, 0x16, 0xf3,
    0x23, 0xb0, 0x77, 0x80,
];
const BPG_MOVING: &[u8] = &[
    0x42, 0x50, 0x47, 0xfb, 0x60, 0x09, 0x3c, 0x2c, 0x00, 0x05, 0x05, 0x03, 0x00, 0x01, 0x04, 0x02,
    0xb9, 0x35, 0x44, 0x01, 0xc1, 0x73, 0x18, 0x30, 0x08, 0x90, 0x00, 0x00, 0x01, 0x28, 0x01, 0xaf,
    0x05, 0x78, 0x7e, 0xa6, 0x4e, 0x47, 0xf9, 0xfb, 0xff, 0xff, 0xff, 0x17, 0x1b, 0xdf, 0xff, 0x65,
    0xca, 0xa9, 0xc2, 0xda, 0x16, 0xf3, 0x23, 0xb0, 0x77, 0x80, 0x00, 0x00, 0x01, 0x44, 0x01, 0xc1,
    0x73, 0x18, 0x30, 0x08, 0x90, 0x00, 0x00, 0x01, 0x28, 0x01, 0xaf, 0x06, 0xb8, 0x91, 0xd2, 0x3d,
    0x7e, 0x1a, 0xd7, 0xff, 0xff, 0x88, 0x81, 0xff, 0xff, 0xda, 0x65, 0x7c, 0x15, 0xe9, 0x82, 0x9f,
    0x36, 0x2c, 0x67, 0x1e, 0x00, 0x00, 0x01, 0x44, 0x01, 0xc1, 0x73, 0x18, 0x30, 0x08, 0x90, 0x00,
    0x00, 0x01, 0x28, 0x01, 0xaf, 0x06, 0xa8, 0x91, 0xd2, 0x3d, 0x7f, 0xc5, 0xca, 0x6f, 0xd0, 0x7f,
    0x20, 0x0b, 0x7f, 0xff, 0x96, 0x07, 0x70, 0x57, 0xa6, 0x0a, 0x7c, 0xd8, 0xb1, 0x9c, 0x78,
];

#[test]
fn bpg_pictures() {
    let near =
        |pixel: &[u8], colour: [u8; 3]| pixel.iter().zip(colour).all(|(a, b)| a.abs_diff(b) < 4);
    let (_dir, path) = file("a.bpg", BPG);
    assert_eq!(kind_of(&path), MediaKind::Image);
    let still = match decode(&path) {
        Ok(picture) => picture,
        // FFmpeg is not on every computer that runs this.
        Err(e) => {
            assert!(e.to_string().contains("converter"), "{e}");
            return;
        }
    };
    assert_eq!((still.width, still.height, still.frames.len()), (60, 44, 1));
    assert!(near(&still.frames[0].pixels, [200, 60, 30]));
    let (_dir, path) = file("b.bpg", BPG_MOVING);
    let moving = decode(&path).unwrap();
    assert_eq!(moving.frames.len(), 3);
    assert!(near(&moving.frames[1].pixels, [30, 180, 60]));
    assert!(near(&moving.frames[2].pixels, [40, 60, 200]));
    assert_eq!(moving.frames[1].delay_ms, 250);
    // Damage anywhere is an error or an odd picture, not a crash.
    for at in 4..BPG.len() {
        let mut bad = BPG.to_vec();
        bad[at] ^= 0xff;
        let _ = decode(&file("c.bpg", bad).1);
        let _ = decode(&file("d.bpg", &BPG[..at]).1);
    }
}

#[test]
fn a_damaged_arri_picture_is_refused() {
    let mut data = vec![0; 8192];
    data[..4].copy_from_slice(b"ARRI");
    data[8..12].copy_from_slice(&4096u32.to_le_bytes());
    data[20..24].copy_from_slice(&0xffff_fff0u32.to_le_bytes());
    data[24..28].copy_from_slice(&0xffff_fff0u32.to_le_bytes());
    assert!(decode(&file("a.ari", data).1).is_err());
}
