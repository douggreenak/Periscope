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
        let raw = rawler::decode_file(path).ok()?;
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

fn turn(picture: &mut DynamicImage, orientation: Orientation) {
    use image::metadata::Orientation as Turn;
    if let Some(turn) = Turn::from_exif(orientation.to_u16() as u8) {
        picture.apply_orientation(turn);
    }
}

/// Whether `data` is a TIFF-like file and no picture in it claims to be larger
/// than a camera could make.
fn sizes_are_sane(data: &[u8]) -> bool {
    // The library reads no sizes from these before the check of the header.
    if crate::preview::is_ciff(data) {
        return true;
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
