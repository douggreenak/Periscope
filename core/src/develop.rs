//! Develops a picture from a RAW file's sensor data, for files whose camera
//! stored no preview worth showing. Slower and plainer than the camera's own.

use std::path::Path;

use image::{DynamicImage, GrayImage, RgbImage};
use rawler::imgop::develop::{ProcessingStep, RawDevelop};
use rawler::imgop::render::{render, DemosaicQuality, RenderOptions};
use rawler::rawsource::RawSource;
use rawler::Orientation;

/// Larger than any camera's sensor. A damaged file can claim billions.
const MAX_PIXELS: usize = 160_000_000;

/// The developed picture in sRGB, turned the right way up. A `rough` one has half
/// the width and height, and takes a fraction of the time.
pub(crate) fn develop(path: &Path, data: &[u8], rough: bool) -> Option<DynamicImage> {
    // Only TIFF-like files, whose claimed sizes can be checked first. The RAW
    // library allocates whatever they say, and failing to would end the app.
    if !sizes_are_sane(data) {
        return None;
    }
    // The RAW library may panic on files it does not expect.
    std::panic::catch_unwind(|| {
        // Read the header alone first: it allocates nothing, so sizes can be
        // checked before the real decode does.
        let header = rawler::decode_dummy(&RawSource::new(path).ok()?).ok()?;
        if header.width.checked_mul(header.height)? > MAX_PIXELS || header.cpp > 4 {
            return None;
        }
        let mut raw = rawler::decode_file(path).ok()?;
        if data.starts_with(b"ARRI") {
            straighten(&mut raw, data);
        }
        let orientation = raw.orientation;
        // Noise reduction and sharpening double the time, for little on screen.
        let develop = RawDevelop::default()
            .without(ProcessingStep::Denoise)
            .without(ProcessingStep::Sharpen);
        let quality = if rough {
            DemosaicQuality::Preview
        } else {
            DemosaicQuality::default()
        };
        let options = RenderOptions {
            demosaic: quality,
            ..develop.render_options()
        };
        let rendered = render(raw, &options).ok()?;
        let (width, height) = (rendered.width as u32, rendered.height as u32);
        let bytes: Vec<u8> = rendered
            .data
            .iter()
            .map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
            .collect();
        let mut picture = match rendered.channels {
            1 => DynamicImage::ImageLuma8(GrayImage::from_raw(width, height, bytes)?),
            3 => DynamicImage::ImageRgb8(RgbImage::from_raw(width, height, bytes)?),
            _ => return None,
        };
        if let Some(orientation) = orientation {
            turn(&mut picture, orientation);
        }
        Some(picture)
    })
    .ok()
    .flatten()
}

/// ARRI's cameras write brightness in twelve bits, finer for the dark parts: from
/// 1024 on, each 512 steps cover twice as much as those before.
fn straighten(raw: &mut rawler::RawImage, data: &[u8]) {
    const BLACK: u32 = 256;
    let rawler::RawImageData::Integer(pixels) = &mut raw.data else {
        return;
    };
    for v in pixels {
        let t = u32::from(*v).min(4095);
        let plain = if t < 1024 {
            t
        } else {
            (1024 + 2 * (t % 512) + 1) << (t / 512 - 2)
        };
        *v = plain.saturating_sub(BLACK) as u16;
    }
    // Middle grey lies lower the more sensitive the camera was set, and the
    // sensor sees far brighter than a screen shows: the rest goes white.
    let set = data
        .get(0x74..0x78)
        .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()));
    let set = if (50..=12800).contains(&set) {
        set
    } else {
        800
    };
    let white = 0.01 * 65535.0 * 400.0 / set as f32 / 0.18;
    raw.whitelevel.0 = vec![white as u32; raw.whitelevel.0.len()];
}

fn turn(picture: &mut DynamicImage, orientation: Orientation) {
    use image::metadata::Orientation as Turn;
    if let Some(turn) = Turn::from_exif(orientation.to_u16() as u8) {
        picture.apply_orientation(turn);
    }
}

/// Whether an early Canon file claims a camera's size, and lists no more than it
/// could hold. The library takes a copy of every entry it reads.
fn folders_are_sane(data: &[u8]) -> bool {
    let short = |at: usize| Some(u16::from_le_bytes([*data.get(at)?, *data.get(at + 1)?]) as usize);
    let long = |at: usize| Some(short(at)? | short(at + 2)? << 16);
    let Some(start) = long(2) else {
        return false;
    };
    let mut waiting = vec![(start, data.len(), 1)];
    let (mut entries, mut copied) = (0, 0);
    while let Some((start, end, depth)) = waiting.pop() {
        // Where the list is stands in the last four bytes.
        let Some(list) = end.checked_sub(4).and_then(long).map(|at| start + at) else {
            continue;
        };
        for i in 0..short(list).unwrap_or(0) {
            let at = list + 2 + i * 10;
            let Some(tag) = short(at) else {
                break;
            };
            let (from, length) = match tag >> 14 {
                0 => match (long(at + 6), long(at + 2)) {
                    (Some(from), Some(length)) => (start + from, length),
                    _ => break,
                },
                1 => (at + 2, 8),
                _ => break,
            };
            if from + length > data.len() {
                break;
            }
            entries += 1;
            copied += length;
            if entries > 4096 || copied > data.len().saturating_mul(12) {
                return false;
            }
            if tag & 0x3fff == 0x1031 {
                let size = short(from + 2).zip(short(from + 4));
                if size.is_none_or(|(width, height)| width * height > MAX_PIXELS) {
                    return false;
                }
            }
            if matches!(tag & 0x3800, 0x2800 | 0x3000) && depth < 10 {
                waiting.push((from, from + length, depth + 1));
            }
        }
    }
    true
}

/// Whether the blocks at the start of a Minolta file lie inside it, and
/// the size is a camera's. The library goes round for ever on a block whose length
/// wraps around to nothing.
fn blocks_are_sane(data: &[u8]) -> bool {
    let number = |at: usize| -> Option<usize> {
        let bytes = data.get(at..at.checked_add(4)?)?;
        Some(u32::from_be_bytes(bytes.try_into().ok()?) as usize)
    };
    let Some(end) = number(4).filter(|&end| end < data.len()) else {
        return false;
    };
    let mut at = 8;
    while at < end + 8 {
        match number(at + 4) {
            Some(length) if length < data.len() => {
                // The sensor's height and width, two bytes each.
                if data[at..].starts_with(b"\0PRD") {
                    let size = number(at + 16).unwrap_or(usize::MAX);
                    if (size >> 16) * (size & 0xffff) > MAX_PIXELS {
                        return false;
                    }
                }
                at += length + 8;
            }
            _ => return false,
        }
    }
    true
}

/// Whether `data` is a TIFF-like file and no picture in it claims to be larger
/// than a camera could make.
fn sizes_are_sane(data: &[u8]) -> bool {
    // ARRI's cameras write a plain size and 12 bits for each pixel.
    if data.starts_with(b"ARRI") {
        let number = |at: usize| {
            let part: [u8; 4] = data.get(at..at + 4)?.try_into().ok()?;
            Some(u32::from_le_bytes(part) as usize)
        };
        let fits = || {
            let pixels = number(20)?.checked_mul(number(24)?)?;
            let bytes = (pixels / 2).checked_mul(3)?.checked_add(number(8)?)?;
            Some(bytes <= data.len() + 4)
        };
        return fits() == Some(true);
    }
    // Early Canon and Minolta. The library allocates nothing for these before
    // the check of the header.
    if crate::preview::is_ciff(data) {
        return folders_are_sane(data);
    }
    if data.starts_with(b"\0MRM") {
        return blocks_are_sane(data);
    }
    let little = match data.get(..4) {
        // Plain TIFF, then Olympus's and Panasonic's own markers.
        Some(b"II*\0" | b"IIRO" | b"IIRS" | b"IIU\0") => true,
        Some(b"MM\0*" | b"MMOR") => false,
        _ => return false,
    };
    let number = |at: usize, len: usize| -> Option<usize> {
        let bytes = data.get(at..at.checked_add(len)?)?;
        let add = |total: usize, &b: &u8| total << 8 | b as usize;
        Some(if little {
            bytes.iter().rev().fold(0, add)
        } else {
            bytes.iter().fold(0, add)
        })
    };

    // Follow the chain of directories and the ones nested inside them.
    let mut waiting: Vec<usize> = number(4, 4).into_iter().collect();
    for _ in 0..64 {
        let Some(at) = waiting.pop() else {
            break;
        };
        let Some(entries) = number(at, 2) else {
            continue;
        };
        let (mut width, mut height) = (1, 1);
        for i in 0..entries {
            let entry = at + 2 + i * 12;
            let (Some(tag), Some(kind), Some(count), Some(value)) = (
                number(entry, 2),
                number(entry + 2, 2),
                number(entry + 4, 4),
                number(entry + 8, 4),
            ) else {
                break;
            };
            // A short value sits in the first half of the field.
            let value = if kind == 3 {
                number(entry + 8, 2).unwrap_or(0)
            } else {
                value
            };
            match tag {
                // A size is one number. Anything else hides the real value.
                0x100 | 0x101 if count != 1 => return false,
                0x100 => width = value,
                0x101 => height = value,
                // Nested directories: one offset here, or a list elsewhere.
                0x14a if count == 1 => waiting.push(value),
                0x14a => {
                    waiting.extend((0..count.min(16)).filter_map(|n| number(value + n * 4, 4)))
                }
                _ => {}
            }
        }
        if width.saturating_mul(height) > MAX_PIXELS {
            return false;
        }
        waiting.extend(number(at + 2 + entries * 12, 4).filter(|&next| next != 0));
    }
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_early_canon_file_with_an_absurd_size_is_refused() {
        let file = |width: u16, entries: u16| {
            let mut data = b"II\x1a\0\0\0HEAPCCDR".to_vec();
            data.resize(26, 0);
            for v in [34, width, 60000] {
                data.extend(u16::to_le_bytes(v));
            }
            data.extend(entries.to_le_bytes());
            for _ in 0..entries {
                data.extend(0x1031u16.to_le_bytes());
                data.extend(6u32.to_le_bytes());
                data.extend(0u32.to_le_bytes());
            }
            data.extend(6u32.to_le_bytes());
            data
        };
        assert!(super::folders_are_sane(&file(100, 1)));
        assert!(!super::folders_are_sane(&file(60000, 1)));
        assert!(!super::folders_are_sane(&file(100, 5000)));
        assert!(!super::folders_are_sane(b"II"));
    }

    #[test]
    fn a_minolta_block_that_never_ends_is_refused() {
        let mut data = b"\0MRM\0\0\0\x40\0PRD\0\0\0\x18".to_vec();
        data.resize(200, 0);
        assert!(super::blocks_are_sane(&data));
        data[24..28].copy_from_slice(&[0xff; 4]);
        assert!(!super::blocks_are_sane(&data));
        data[24..28].copy_from_slice(&[0; 4]);
        data[12..16].copy_from_slice(&[0xff, 0xff, 0xff, 0xf8]);
        assert!(!super::blocks_are_sane(&data));
        assert!(!super::blocks_are_sane(b"\0MRM"));
    }
}
