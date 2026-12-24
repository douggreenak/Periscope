//! What a photographer wants to know about a file.

use std::io::Cursor;
use std::path::Path;

use exif::{Exif, In, Reader, Tag, Value};

use crate::decode::read_capped;

/// Metadata sits near the start of a file, so only this much is read.
const HEAD_BYTES: u64 = 4 * 1024 * 1024;

/// The EXIF blocks of a file, including RAW layouts the parser does not know.
pub(crate) fn exif_blocks(data: &[u8]) -> Vec<Exif> {
    let reader = Reader::new();
    // Olympus and Panasonic RAW are TIFF with their own magic number.
    if data.starts_with(b"IIRO") || data.starts_with(b"IIRS") || data.starts_with(b"IIU\0") {
        let mut tiff = data[..data.len().min(HEAD_BYTES as usize)].to_vec();
        tiff[2..4].copy_from_slice(&[0x2a, 0]);
        return reader.read_raw(tiff).into_iter().collect();
    }
    if let Ok(exif) = reader.read_from_container(&mut Cursor::new(data)) {
        return vec![exif];
    }
    // Fuji keeps its details inside the embedded JPEG.
    if data.starts_with(b"FUJIFILM") {
        let embedded = crate::preview::jpeg_starts(data).find_map(|at| {
            reader
                .read_from_container(&mut Cursor::new(&data[at..]))
                .ok()
        });
        return embedded.into_iter().collect();
    }
    // Canon CR3 keeps its TIFF blocks in boxes of their own.
    let head = &data[..data.len().min(HEAD_BYTES as usize)];
    [b"CMT1", b"CMT2"]
        .iter()
        .filter_map(|tag| {
            let at = head.windows(4).position(|w| w == *tag)? + 4;
            let block = head[at..head.len().min(at + 64 * 1024)].to_vec();
            reader.read_raw(block).ok()
        })
        .collect()
}

/// Goes by the contents, as a file may carry the wrong extension. Only for
/// names the decoder knows: a RAW file would report its thumbnail's size.
fn dimensions(path: &Path) -> Option<(u32, u32)> {
    image::ImageFormat::from_path(path).ok()?;
    let reader = image::ImageReader::open(path).ok()?;
    reader.with_guessed_format().ok()?.into_dimensions().ok()
}

/// Label and value pairs, ready to show.
pub fn info(path: &Path) -> Vec<(&'static str, String)> {
    let mut rows = Vec::new();
    if let Some(name) = path.file_name() {
        rows.push(("Name", name.to_string_lossy().into_owned()));
    }
    if let Ok(meta) = std::fs::metadata(path) {
        rows.push(("Size", readable_size(meta.len())));
    }
    if !crate::preview::is_raw(path) {
        if let Some((w, h)) = dimensions(path) {
            let megapixels = w as f64 * h as f64 / 1e6;
            rows.push(("Dimensions", format!("{w} × {h} ({megapixels:.1} MP)")));
        }
    }

    let Ok(data) = read_capped(path, HEAD_BYTES) else {
        return rows;
    };
    add_exif(&mut rows, &exif_blocks(&data));
    rows
}

/// Finds a tag by number: CR3's blocks file camera settings as plain TIFF tags.
fn find(blocks: &[Exif], tag: Tag) -> Option<&Value> {
    blocks.iter().find_map(|exif| {
        let field = exif.get_field(tag, In::PRIMARY).or_else(|| {
            exif.fields()
                .find(|f| f.tag.number() == tag.number() && f.ifd_num == In::PRIMARY)
        })?;
        Some(&field.value)
    })
}

/// The first string of a text tag, without the junk some cameras pad it with.
fn text(blocks: &[Exif], tag: Tag) -> Option<String> {
    let Value::Ascii(parts) = find(blocks, tag)? else {
        return None;
    };
    let clean: String = String::from_utf8_lossy(parts.first()?)
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let clean = clean.trim();
    (!clean.is_empty()).then(|| clean.to_string())
}

fn number(blocks: &[Exif], tag: Tag) -> Option<f64> {
    let value = match find(blocks, tag)? {
        Value::Rational(v) => v.first()?.to_f64(),
        Value::SRational(v) => v.first()?.to_f64(),
        other => other.get_uint(0)? as f64,
    };
    value.is_finite().then_some(value)
}

/// Up to two decimals, without trailing zeros.
fn trim(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Degrees, minutes and seconds to a signed decimal, if the tag is well formed.
fn coordinate(blocks: &[Exif], tag: Tag, reference: Tag, sides: [&str; 2]) -> Option<f64> {
    let Value::Rational(parts) = find(blocks, tag)? else {
        return None;
    };
    let [degrees, minutes, seconds] = parts.as_slice() else {
        return None;
    };
    let value = degrees.to_f64() + minutes.to_f64() / 60.0 + seconds.to_f64() / 3600.0;
    let side = text(blocks, reference)?;
    let sign = match sides.iter().position(|s| *s == side)? {
        0 => 1.0,
        _ => -1.0,
    };
    (value.is_finite() && value <= 180.0).then_some(sign * value)
}

fn add_exif(rows: &mut Vec<(&'static str, String)>, blocks: &[Exif]) {
    let mut add = |label, value: Option<String>| {
        if let Some(value) = value {
            rows.push((label, value));
        }
    };
    add(
        "Taken",
        // EXIF writes dates as 2026:01:31; show them as 2026-01-31.
        text(blocks, Tag::DateTimeOriginal).map(|d| match d.split_once(' ') {
            Some((day, time)) => format!("{} {time}", day.replace(':', "-")),
            None => d,
        }),
    );
    add(
        "Camera",
        match (text(blocks, Tag::Make), text(blocks, Tag::Model)) {
            // Many models already start with the maker's name.
            (Some(make), Some(model)) => {
                let brand = make.split_whitespace().next().unwrap_or_default();
                if model.to_lowercase().starts_with(&brand.to_lowercase()) {
                    Some(model)
                } else {
                    Some(format!("{make} {model}"))
                }
            }
            (make, model) => model.or(make),
        },
    );
    add("Lens", text(blocks, Tag::LensModel));
    add(
        "Shutter",
        number(blocks, Tag::ExposureTime)
            .filter(|&t| t > 0.0)
            .map(|t| {
                if t < 0.3 {
                    format!("1/{:.0} s", 1.0 / t)
                } else {
                    format!("{} s", trim(t))
                }
            }),
    );
    add(
        "Aperture",
        number(blocks, Tag::FNumber)
            .filter(|&f| f > 0.0)
            .map(|f| format!("f/{}", trim(f))),
    );
    add(
        "ISO",
        number(blocks, Tag::PhotographicSensitivity)
            .filter(|&i| i > 0.0)
            .map(trim),
    );
    add(
        "Focal length",
        number(blocks, Tag::FocalLength)
            .filter(|&f| f > 0.0)
            .map(|f| format!("{} mm", trim(f))),
    );
    add(
        "Exposure bias",
        number(blocks, Tag::ExposureBiasValue).map(|b| format!("{} EV", trim(b))),
    );
    let latitude = coordinate(blocks, Tag::GPSLatitude, Tag::GPSLatitudeRef, ["N", "S"]);
    let longitude = coordinate(blocks, Tag::GPSLongitude, Tag::GPSLongitudeRef, ["E", "W"]);
    if let (Some(latitude), Some(longitude)) = (latitude, longitude) {
        add("Location", Some(format!("{latitude:.5}, {longitude:.5}")));
    }
}

fn readable_size(bytes: u64) -> String {
    match bytes {
        0..=999 => format!("{bytes} bytes"),
        1_000..=999_999 => format!("{:.1} kB", bytes as f64 / 1e3),
        1_000_000..=999_999_999 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.2} GB", bytes as f64 / 1e9),
    }
}
