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
