//! What a file is: its name usually says, and its first bytes when it does not.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::folder::{extension, is_known};

/// The format of `path`, named by its usual extension: the file's own when that
/// is one Periscope knows, else what the contents say, else its own again.
pub(crate) fn of(path: &Path) -> String {
    let own = extension(path);
    // Creo numbers each saving of a part, after its name.
    if !own.is_empty() && own.bytes().all(|b| b.is_ascii_digit()) && head(path).starts_with(b"#UGC")
    {
        return "prt".to_string();
    }
    // Compilers also write `.obj`, which is no model.
    if own == "obj" && head(path).contains(&0) {
        return "bin".to_string();
    }
    // Illustrator files are nearly always PDFs under another name.
    if own == "ai" && head(path).starts_with(b"%PDF") {
        return "pdf".to_string();
    }
    // Shared with SystemTap scripts and with NetCDF and other data.
    if matches!(own.as_str(), "stp" | "p21") && !is_step(&head(path)) {
        return "txt".to_string();
    }
    if matches!(own.as_str(), "nc" | "off") && head(path).contains(&0) {
        return "bin".to_string();
    }
    if own == "dgn" && crate::shapes::is_old_dgn(&head(path)) {
        return "dgn7".to_string();
    }
    if is_known(&own) {
        return own;
    }
    sniff(&head(path)).map_or(own, str::to_string)
}

fn is_step(head: &[u8]) -> bool {
    memchr::memmem::find(head, b"ISO-10303").is_some()
}

fn head(path: &Path) -> Vec<u8> {
    let mut data = Vec::new();
    // Opening a pipe or a device could wait for ever.
    if std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        if let Ok(file) = File::open(path) {
            let _ = file.take(512).read_to_end(&mut data);
        }
    }
    data
}

fn sniff(d: &[u8]) -> Option<&'static str> {
    let at = |offset: usize, magic: &[u8]| d.get(offset..offset + magic.len()) == Some(magic);
    let found = match d {
        [0xff, 0xd8, 0xff, ..] => "jpg",
        [0x89, b'P', b'N', b'G', ..] => "png",
        [b'G', b'I', b'F', b'8', ..] => "gif",
        _ if at(0, b"RIFF") && at(8, b"WEBP") => "webp",
        _ if at(0, b"RIFF") && at(8, b"WAVE") => "wav",
        _ if at(0, b"RIFF") && at(8, b"AVI ") => "avi",
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => "tif",
        _ if at(4, b"ftyp") => match d.get(8..12)? {
            b"heic" | b"heix" | b"mif1" => "heic",
            b"avif" => "avif",
            b"M4A " => "m4a",
            b"qt  " => "mov",
            b"crx " => "cr3",
            _ => "mp4",
        },
        [0x1a, 0x45, 0xdf, 0xa3, ..] => "mkv",
        [b'O', b'g', b'g', b'S', ..] => "ogg",
        [b'f', b'L', b'a', b'C', ..] => "flac",
        [b'I', b'D', b'3', ..] => "mp3",
        [b'%', b'P', b'D', b'F', b'-', ..] => "pdf",
        [b'P', b'K', 3, 4, ..] => "zip",
        [b'7', b'z', 0xbc, 0xaf, 0x27, 0x1c, ..] => "7z",
        [b'R', b'a', b'r', b'!', 0x1a, 0x07, ..] => "rar",
        [0x1f, 0x8b, ..] => "gz",
        [b'B', b'Z', b'h', b'1'..=b'9', ..] => "bz2",
        [0xfd, b'7', b'z', b'X', b'Z', 0, ..] => "xz",
        [0x28, 0xb5, 0x2f, 0xfd, ..] => "zst",
        [b'M', b'S', b'C', b'F', ..] => "cab",
        _ if d.starts_with(b"!<arch>\n") => "ar",
        _ if d.starts_with(b"070701") || d.starts_with(b"070702") => "cpio",
        [0xed, 0xab, 0xee, 0xdb, ..] => "rpm",
        _ if at(257, b"ustar") => "tar",
        _ if d.starts_with(b"SQLite format 3\0") => "sqlite",
        _ if d.starts_with(b"{\\rtf") => "rtf",
        _ if d.starts_with(b"AC10") => "dwg",
        _ if d.starts_with(b"BLENDER") => "blend",
        _ if d.starts_with(b"glTF") => "glb",
        _ if d.starts_with(b"ply\n") || d.starts_with(b"ply\r") => "ply",
        _ if d.starts_with(b"ISO-10303-21") => "step",
        _ if d.starts_with(b"AT&TFORM") => "djvu",
        _ if d.starts_with(b"PXR-USDC") => "usdc",
        _ if d.starts_with(b"LASF") => "las",
        _ if d.starts_with(b"ASTM-E57") => "e57",
        _ if d.starts_with(b"Ogawa") => "abc",
        _ if d.starts_with(b"GCDE") => "bgcode",
        _ if d.starts_with(b"FWS") || d.starts_with(b"CWS") => "swf",
        _ if d.starts_with(b"SAI-CANVAS-TYPE0") => "sai2",
        _ if d.starts_with(b"QC4DC4D6") => "c4d",
        _ if d.starts_with(b"II\xbc") => "jxr",
        _ if d.starts_with(b"BPG\xfb") => "bpg",
        _ if d.starts_with(b"ARRI") => "ari",
        _ if d.starts_with(b"!BDN") => "pst",
        _ if d.starts_with(b"ARROW1") => "arrow",
        _ if d.starts_with(b"PAR1") => "parquet",
        _ if d.starts_with(b"\xffWPC") && d.get(9) == Some(&0x16) => "wpg",
        _ if d.starts_with(b"wOFF") => "woff",
        [0, 1, 0, 0, 0, ..] => "ttf",
        [b'O', b'T', b'T', b'O', ..] => "otf",
        _ => return None,
    };
    Some(found)
}
