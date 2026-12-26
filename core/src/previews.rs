//! Pictures that design files carry of themselves, for formats whose real
//! contents only their own program can draw.

use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::Path;

use crate::decode::{failed, finish, told, Error, Image};

const MAX_PICTURE: u64 = 64 * 1024 * 1024;

/// Formats that may carry a picture. A file of these that has none is shown as
/// text or bytes like any other.
pub(crate) const EXTENSIONS: &[&str] = &[
    "f3d",
    "f3z",
    "dwg",
    "sldprt",
    "sldasm",
    "slddrw",
    "ipt",
    "iam",
    "idw",
    "ipn",
    "blend",
    "eps",
    "kra",
    "ora",
    "sketch",
    "pages",
    "numbers",
    "key",
    "fcstd",
    "skp",
    "rvt",
    "rfa",
    "rte",
    "rft",
    "max",
    "catpart",
    "catproduct",
    "catdrawing",
    "par",
    "psm",
    "afphoto",
    "afdesign",
    "afpub",
    "cdr",
    "clip",
    "procreate",
    "xd",
    "fig",
    "pdn",
    "pspimage",
    "indd",
    "3dm",
    "dwf",
    "dwfx",
    "dgn",
    "c4d",
    "prt",
];

/// The stored picture, still encoded.
pub(crate) fn find(path: &Path, format: &str) -> Option<Vec<u8>> {
    match format {
        "f3d" | "f3z" => zipped(path, |name| {
            name.contains("preview") && (name.ends_with(".png") || name.ends_with(".jpg"))
        }),
        "kra" | "ora" => zipped(path, |name| {
            name == "mergedimage.png" || name == "preview.png" || name == "thumbnails/thumbnail.png"
        }),
        "sketch" => zipped(path, |name| name == "previews/preview.png"),
        "pages" | "numbers" | "key" => zipped(path, |name| {
            name == "preview.jpg" || name == "quicklook/thumbnail.jpg"
        }),
        "fcstd" => zipped(path, |name| name == "thumbnails/thumbnail.png"),
        "dwg" => dwg(path),
        "blend" => blend(path),
        "eps" => eps(path),
        // SolidWorks, Inventor and SketchUp files: a picture somewhere inside.
        "clip" | "afphoto" | "afdesign" | "afpub" => pictures_in(path, false),
        "rvt" | "rfa" | "rte" | "rft" | "max" | "dgn" | "par" | "psm" => embedded(path),
        "prt" | "catpart" | "catproduct" | "catdrawing" | "pspimage" => pictures_in(path, true),
        "3dm" => rhino(path),
        "c4d" => cinema(path),
        "procreate" => zipped(path, |name| name == "quicklook/thumbnail.png"),
        "xd" => zipped(path, |name| matches!(name, "preview.png" | "thumbnail.png")),
        "fig" => zipped(path, |name| name == "thumbnail.png"),
        "cdr" => zipped(path, |name| {
            name.starts_with("metadata/thumbnails/") && !name.ends_with('/')
        }),
        "dwf" | "dwfx" => zipped(path, |name| {
            name.ends_with(".png") || name.ends_with(".jpg")
        }),
        "pdn" => written(path, b"<thumb png=\"", b"\""),
        "indd" => written(path, b"<xmpGImg:image>", b"</xmpGImg:image>"),
        "sldprt" | "sldasm" | "slddrw" => solidworks(path).or_else(|| embedded(path)),
        "ipt" | "iam" | "idw" | "ipn" | "skp" => embedded(path),
        _ => None,
    }
}

pub(crate) fn draw(path: &Path, format: &str) -> Result<Image, Error> {
    let data = find(path, format).ok_or_else(|| told("this file holds no preview"))?;
    if crate::metafile::svg(&data).is_some() {
        return crate::scene::metafile(&data, path, crate::scene::LONG);
    }
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(512 * 1024 * 1024);
    let mut reader = image::ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(failed)?;
    reader.limits(limits);
    Ok(finish(reader.decode().map_err(failed)?, None))
}

/// The largest entry of a zip whose lower-cased name is `wanted`.
fn zipped(path: &Path, wanted: impl Fn(&str) -> bool) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    let mut archive = zip::ZipArchive::new(BufReader::new(file)).ok()?;
    let mut best: Option<(u64, String)> = None;
    for i in 0..archive.len().min(100_000) {
        let entry = archive.by_index_raw(i).ok()?;
        let Ok(name) = entry.name().map(|n| n.into_owned()) else {
            continue;
        };
        if wanted(&name.to_ascii_lowercase()) && best.as_ref().is_none_or(|b| entry.size() > b.0) {
            best = Some((entry.size(), name));
        }
    }
    crate::text::entry(&mut archive, &best?.1, MAX_PICTURE).ok()
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    let b = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(b.try_into().ok()?))
}

fn read_at(file: &mut File, at: u64, length: u64) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(at)).ok()?;
    let mut data = Vec::new();
    file.take(length).read_to_end(&mut data).ok()?;
    Some(data)
}

/// A drawing's header points to its preview, a bitmap or a PNG.
fn dwg(path: &Path) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let header = read_at(&mut file, 0, 32)?;
    let at = u64::from(u32_at(&header, 13)?);
    // A 16-byte marker, the total size, and a count of the pictures.
    let section = read_at(&mut file, at, 4096)?;
    if section.get(..4)? != [0x1f, 0x25, 0x6d, 0x07] {
        return None;
    }
    let count = usize::from(*section.get(20)?);
    for i in 0..count {
        let record = 21 + i * 9;
        let code = *section.get(record)?;
        let start = u64::from(u32_at(&section, record + 1)?);
        let size = u64::from(u32_at(&section, record + 5)?);
        if size == 0 || size > MAX_PICTURE {
            continue;
        }
        match code {
            2 => return bitmap(&read_at(&mut file, start, size)?),
            6 => return read_at(&mut file, start, size),
            _ => {}
        }
    }
    None
}

/// A Windows bitmap without its file header, given one.
pub(crate) fn bitmap(dib: &[u8]) -> Option<Vec<u8>> {
    let header = u32_at(dib, 0)?;
    let bits = u16::from_le_bytes([*dib.get(14)?, *dib.get(15)?]);
    let used = u32_at(dib, 32)?;
    let colours = match (used, bits) {
        (0, 1..=8) => 1u32 << bits,
        (n, _) => n.min(256),
    };
    let pixels = 14u32.checked_add(header)?.checked_add(colours * 4)?;
    let mut file = b"BM".to_vec();
    file.extend((14 + dib.len() as u32).to_le_bytes());
    file.extend([0; 4]);
    file.extend(pixels.to_le_bytes());
    file.extend_from_slice(dib);
    Some(file)
}

/// Blender keeps its thumbnail in a block marked `TEST` near the start.
fn blend(path: &Path) -> Option<Vec<u8>> {
    let mut start = Vec::new();
    File::open(path)
        .ok()?
        .take(4 * 1024 * 1024)
        .read_to_end(&mut start)
        .ok()?;
    // Files may be compressed whole.
    if start.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) || start.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        if start[0] == 0x1f {
            let _ = flate2::read::GzDecoder::new(&start[..])
                .take(4 * 1024 * 1024)
                .read_to_end(&mut out);
        } else {
            let reader = ruzstd::decoding::StreamingDecoder::new(&start[..]).ok()?;
            let _ = reader.take(4 * 1024 * 1024).read_to_end(&mut out);
        }
        start = out;
    }
    if !start.starts_with(b"BLENDER") {
        return None;
    }
    // "_" for 32-bit pointers, "-" for 64, then "v" for little-endian.
    let pointer = match (start.get(7)?, start.get(8)?) {
        (b'_', b'v') => 4,
        (b'-', b'v') => 8,
        _ => return None,
    };
    let mut at = 12;
    while at + 16 + pointer <= start.len() {
        let code = &start[at..at + 4];
        let size = u32_at(&start, at + 4)? as usize;
        let body = at + 16 + pointer;
        if code == b"TEST" {
            let width = u32_at(&start, body)?;
            let height = u32_at(&start, body + 4)?;
            if width == 0 || height == 0 || width > 4096 || height > 4096 {
                return None;
            }
            let length = width as usize * height as usize * 4;
            let pixels = start.get(body + 8..body + 8 + length)?.to_vec();
            let mut picture = image::RgbaImage::from_raw(width, height, pixels)?;
            image::imageops::flip_vertical_in_place(&mut picture);
            let mut png = Cursor::new(Vec::new());
            picture.write_to(&mut png, image::ImageFormat::Png).ok()?;
            return Some(png.into_inner());
        }
        if code == b"ENDB" {
            break;
        }
        at = body.checked_add(size)?;
    }
    None
}

/// An EPS saved for DOS carries a TIFF beside its PostScript.
fn eps(path: &Path) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let header = read_at(&mut file, 0, 32)?;
    if header.get(..4)? != [0xc5, 0xd0, 0xd3, 0xc6] {
        return None;
    }
    let (at, size) = (u32_at(&header, 20)?, u64::from(u32_at(&header, 24)?));
    if size == 0 || size > MAX_PICTURE {
        return None;
    }
    read_at(&mut file, u64::from(at), size)
}

/// The preview of a file built on Microsoft's compound format, or else the
/// largest PNG found near the start of any file.
fn embedded(path: &Path) -> Option<Vec<u8>> {
    if let Ok(mut compound) = cfb::open(path) {
        let mut names: Vec<_> = compound
            .walk()
            .filter(|e| e.is_stream() && e.len() > 100 && e.len() <= MAX_PICTURE)
            .take(10_000)
            .map(|e| e.path().to_path_buf())
            .collect();
        // Streams named as previews first.
        names.sort_by_key(|n| !n.to_string_lossy().to_lowercase().contains("preview"));
        let mut read = 0;
        for name in names {
            let mut data = Vec::new();
            let Ok(stream) = compound.open_stream(&name) else {
                continue;
            };
            let _ = stream.take(MAX_PICTURE).read_to_end(&mut data);
            read += data.len() as u64;
            if let Some(png) = png_in(&data) {
                return Some(png);
            }
            // A preview stored as a bare bitmap.
            if name.to_string_lossy().to_lowercase().contains("preview")
                && u32_at(&data, 0) == Some(40)
            {
                return bitmap(&data);
            }
            if read > 2 * MAX_PICTURE {
                break;
            }
        }
        // The small picture beside the title and author.
        let mut data = Vec::new();
        let stream = compound.open_stream("\u{5}SummaryInformation").ok()?;
        stream.take(MAX_PICTURE).read_to_end(&mut data).ok()?;
        return match crate::papers::summary_picture(&data)? {
            (8, dib) => bitmap(dib),
            // Its size comes before a metafile.
            (3, wmf) => wmf.get(8..).map(<[u8]>::to_vec),
            (_, other) => other.get(4..).map(<[u8]>::to_vec),
        };
    }
    let mut data = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_PICTURE)
        .read_to_end(&mut data)
        .ok()?;
    // Newer SketchUp files are zips behind a header.
    png_in(&data).or_else(|| zipped(path, |name| name.ends_with(".png")))
}

/// The largest picture among the bytes of a file.
fn pictures_in(path: &Path, jpegs: bool) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    File::open(path)
        .ok()?
        .take(4 * MAX_PICTURE)
        .read_to_end(&mut data)
        .ok()?;
    if let Some(png) = png_in(&data) {
        return Some(png);
    }
    if !jpegs {
        return None;
    }
    let mut best: Option<(u64, Vec<u8>)> = None;
    for at in memchr::memmem::find_iter(&data, b"\xff\xd8\xff").take(64) {
        let rest = &data[at..data.len().min(at + MAX_PICTURE as usize)];
        // Its end mark may also stand in a small picture within it, so whole
        // decoding settles which is which.
        let Ok(reader) = image::ImageReader::new(Cursor::new(rest)).with_guessed_format() else {
            continue;
        };
        let Ok((w, h)) = reader.into_dimensions() else {
            continue;
        };
        let size = u64::from(w) * u64::from(h);
        if size >= 1024 && best.as_ref().is_none_or(|b| size > b.0) {
            best = Some((size, rest.to_vec()));
        }
    }
    best.map(|b| b.1)
}

/// SolidWorks since 2015: packed parts one after another, each with a header
/// much like a zip's and a name whose half-bytes are swapped.
fn solidworks(path: &Path) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    File::open(path)
        .ok()?
        .take(8 * MAX_PICTURE)
        .read_to_end(&mut data)
        .ok()?;
    let mut bitmap_found = None;
    for at in memchr::memmem::find_iter(&data, b"\x14\x00\x06\x00\x08\x00") {
        let (Some(packed), Some(size), Some(length)) = (
            u32_at(&data, at + 14),
            u32_at(&data, at + 18),
            u32_at(&data, at + 22),
        ) else {
            break;
        };
        let start = at + 26;
        let Some(name) = data.get(start..start.saturating_add(length.min(512) as usize)) else {
            continue;
        };
        let name: String = name.iter().map(|b| b.rotate_left(4) as char).collect();
        let png = name.ends_with("PreviewPNG");
        if !png && !name.ends_with("Preview") {
            continue;
        }
        let from = start + name.len();
        let Some(body) = data.get(from..from.saturating_add(packed as usize)) else {
            continue;
        };
        let mut out = Vec::new();
        let _ = flate2::read::DeflateDecoder::new(body)
            .take(u64::from(size).min(MAX_PICTURE))
            .read_to_end(&mut out);
        if png && out.starts_with(b"\x89PNG") {
            return Some(out);
        }
        if u32_at(&out, 0) == Some(40) {
            bitmap_found = bitmap(&out);
        }
    }
    bitmap_found
}

/// A picture written out as letters, between two marks.
fn written(path: &Path, before: &[u8], after: &[u8]) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    File::open(path)
        .ok()?
        .take(4 * MAX_PICTURE)
        .read_to_end(&mut data)
        .ok()?;
    let start = memchr::memmem::find(&data, before)? + before.len();
    let end = start + memchr::memmem::find(&data[start..], after)?;
    // Line ends are often written as "&#xA;", which are not part of it.
    let text = String::from_utf8_lossy(&data[start..end]).replace("&#xA;", "");
    Some(crate::models::base64(text.as_bytes())).filter(|p| p.len() > 100)
}

/// Rhino packs its bitmap's pixels, after a plain header.
/// Cinema 4D puts a JPEG at the very start, with its size in front.
fn cinema(path: &Path) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let head = read_at(&mut file, 0, 64)?;
    if !head.starts_with(b"QC4DC4D6") {
        return None;
    }
    let at = memchr::memmem::find(&head, &[0xff, 0xd8, 0xff])?;
    let size = head.get(at.checked_sub(3)?..at)?;
    let size = u64::from(u32::from_be_bytes([0, size[0], size[1], size[2]]));
    read_at(&mut file, at as u64, size)
}

fn rhino(path: &Path) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    File::open(path)
        .ok()?
        .take(16 * 1024 * 1024)
        .read_to_end(&mut data)
        .ok()?;
    if !data.starts_with(b"3D Geometry File Format") {
        return None;
    }
    for at in memchr::memmem::find_iter(&data, &[40, 0, 0, 0]).take(1000) {
        let head = data.get(at..at + 40)?;
        let bits = u16::from_le_bytes([head[14], head[15]]);
        let (w, h) = (u32_at(head, 4)?, u32_at(head, 8)?);
        if head[12] != 1
            || !matches!(bits, 24 | 32)
            || !(16..=4096).contains(&w)
            || !(16..=4096).contains(&h)
        {
            continue;
        }
        let size = (w as usize * usize::from(bits) / 8).next_multiple_of(4) * h as usize;
        let body = data.get(at + 40..)?;
        // The packed pixels start within a few bytes of the header.
        for skip in 0..64 {
            if body.get(skip) != Some(&0x78) {
                continue;
            }
            let mut pixels = Vec::new();
            let _ = flate2::read::ZlibDecoder::new(&body[skip..])
                .take(size as u64)
                .read_to_end(&mut pixels);
            if pixels.len() == size {
                let mut dib = head.to_vec();
                dib[16..20].fill(0);
                dib.extend(pixels);
                return bitmap(&dib);
            }
        }
    }
    None
}

/// The largest whole PNG inside `data`.
fn png_in(data: &[u8]) -> Option<Vec<u8>> {
    let mut best: Option<&[u8]> = None;
    let mut from = 0;
    for _ in 0..64 {
        let Some(start) = memchr::memmem::find(&data[from..], b"\x89PNG\r\n\x1a\n") else {
            break;
        };
        let start = from + start;
        let Some(end) = memchr::memmem::find(&data[start..], b"IEND\xae\x42\x60\x82") else {
            break;
        };
        let png = &data[start..start + end + 8];
        if best.is_none_or(|b| png.len() > b.len()) {
            best = Some(png);
        }
        from = start + end + 8;
    }
    best.map(<[u8]>::to_vec)
}
