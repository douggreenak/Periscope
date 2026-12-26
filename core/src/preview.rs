//! Ready-made small pictures: the previews cameras hide inside files, used for
//! RAW display, thumbnails and something to show while a large file decodes.

use std::io::Cursor;
use std::path::Path;

use image::metadata::Orientation;
use image::{ImageFormat, ImageReader};

use crate::decode::{
    decode_for, finish, jpeg_reduced, read_capped, still, told, Error, Frame, Image, Want,
};
use crate::develop::develop;
use crate::folder::{extension, kind_of, MediaKind};
use crate::pixels;

/// Files larger than this are not scanned.
const MAX_SCAN_BYTES: u64 = 256 * 1024 * 1024;

pub(crate) const RAW_EXTENSIONS: &[&str] = &[
    "3fr", "arw", "cr2", "cr3", "crw", "dcr", "dng", "erf", "iiq", "kdc", "mef", "mos", "mrw",
    "nef", "nrw", "orf", "pef", "raf", "raw", "rw2", "rwl", "sr2", "srf", "srw", "x3f", "gpr",
    "fff", "ari",
];

pub(crate) fn is_raw(path: &Path) -> bool {
    RAW_EXTENSIONS.contains(&extension(path).as_str())
}

#[derive(Clone, Copy)]
struct Jpeg {
    start: usize,
    width: u32,
    height: u32,
}

impl Jpeg {
    fn long(self) -> u32 {
        self.width.max(self.height)
    }

    fn area(self) -> u64 {
        self.width as u64 * self.height as u64
    }

    /// Whether it is the same picture shape, not a padded thumbnail or a mask.
    fn shaped_like(self, other: Jpeg) -> bool {
        let a = self.width as f64 / self.height.max(1) as f64;
        let b = other.width as f64 / other.height.max(1) as f64;
        (a / b - 1.0).abs() < 0.02
    }
}

struct Container {
    data: Vec<u8>,
    /// Every viewable JPEG stored in the file, including the file itself.
    jpegs: Vec<Jpeg>,
}

impl Container {
    fn read(path: &Path) -> Result<Container, Error> {
        let mut data = read_capped(path, MAX_SCAN_BYTES)?;
        // Minolta and Epson spoil the first byte of their previews.
        if matches!(extension(path).as_str(), "mrw" | "erf") {
            for i in 0..data.len().saturating_sub(3) {
                if data[i + 1] == 0xd8 && data[i + 2] == 0xff && is_first_marker(data[i + 3]) {
                    data[i] = 0xff;
                }
            }
        }
        Ok(Container::parse(data))
    }

    fn parse(data: Vec<u8>) -> Container {
        let canon = is_ciff(&data);
        let jpegs = jpeg_starts(&data)
            .filter_map(|start| {
                let (width, height, colours) = jpeg_header(&data[start..])?;
                // Early Canons keep even the sensor data as a grey JPEG.
                if canon && colours == 1 {
                    return None;
                }
                Some(Jpeg {
                    start,
                    width,
                    height,
                })
            })
            .collect();
        Container { data, jpegs }
    }

    /// A ready-made picture smaller than `main` that will do for a thumbnail of
    /// size `max`. Falling a quarter short is not visible in a strip.
    fn small(&self, main: Jpeg, max: u32) -> Option<Image> {
        let usable = |j: &&Jpeg| j.start != main.start && j.long() * 4 >= max * 3;
        let same_shape = self
            .jpegs
            .iter()
            .filter(usable)
            .filter(|j| j.shaped_like(main))
            .min_by_key(|j| j.area());
        // Cameras pad their 4:3 thumbnail with black bars to fit other shapes.
        let padded = || {
            self.jpegs
                .iter()
                .filter(usable)
                .find(|j| j.width * 3 == j.height * 4 && j.area() * 4 < main.area())
        };
        let (chosen, bars) = match same_shape {
            Some(&j) => (j, false),
            None => (*padded()?, true),
        };
        let mut picture = self.open(chosen, None).ok()?;
        if bars {
            trim_bars(&mut picture, main);
        }
        let orientation = container_orientation(&self.data).unwrap_or(Orientation::NoTransforms);
        let frame = picture.frames.first_mut()?;
        let (pixels, width, height) = pixels::orient(
            std::mem::take(&mut frame.pixels),
            picture.width,
            picture.height,
            orientation,
        );
        (frame.pixels, picture.width, picture.height) = (pixels, width, height);
        Some(picture)
    }

    fn open(&self, jpeg: Jpeg, orientation: Option<Orientation>) -> Result<Image, Error> {
        let reader =
            ImageReader::with_format(Cursor::new(&self.data[jpeg.start..]), ImageFormat::Jpeg);
        still(reader, orientation, None)
    }
}

/// Cuts a padded thumbnail back to the shape of the picture it stands for.
fn trim_bars(picture: &mut Image, shape: Jpeg) {
    let (w, h) = (picture.width, picture.height);
    let fit = |side: u32, num: u32, den: u32| (side as u64 * num as u64 / den.max(1) as u64) as u32;
    let width = fit(h, shape.width, shape.height).clamp(1, w);
    let height = fit(w, shape.height, shape.width).clamp(1, h);
    let (left, top) = ((w - width) / 2, (h - height) / 2);
    let Some(frame) = picture.frames.first_mut() else {
        return;
    };
    let row = w as usize * 4;
    frame.pixels = frame
        .pixels
        .chunks_exact(row)
        .skip(top as usize)
        .take(height as usize)
        .flat_map(|line| &line[left as usize * 4..(left + width) as usize * 4])
        .copied()
        .collect();
    (picture.width, picture.height) = (width, height);
}

/// Whether this is the container early Canon cameras used, for CRW files.
pub(crate) fn is_ciff(data: &[u8]) -> bool {
    data.get(6..14) == Some(b"HEAPCCDR")
}

/// Offsets that look like the start of a JPEG.
pub(crate) fn jpeg_starts(data: &[u8]) -> impl Iterator<Item = usize> + '_ {
    memchr::memmem::find_iter(data, &[0xff, 0xd8, 0xff])
        .filter(|&at| data.get(at + 3).is_some_and(|&b| is_first_marker(b)))
}

fn is_first_marker(byte: u8) -> bool {
    // Quantisation or Huffman table, frame header, APPn or comment.
    matches!(byte, 0xc0 | 0xc4 | 0xdb | 0xe0..=0xef | 0xfe)
}

/// Width, height and number of colours from a JPEG header. Lossless JPEG, used
/// for sensor data, is skipped.
fn jpeg_header(data: &[u8]) -> Option<(u32, u32, u8)> {
    let mut at = 2;
    while at + 10 <= data.len() {
        if data[at] != 0xff {
            return None;
        }
        let marker = data[at + 1];
        if marker == 0xff {
            at += 1;
            continue;
        }
        let length = u16::from_be_bytes([data[at + 2], data[at + 3]]) as usize;
        match marker {
            0xc0..=0xc2 => {
                let height = u16::from_be_bytes([data[at + 5], data[at + 6]]) as u32;
                let width = u16::from_be_bytes([data[at + 7], data[at + 8]]) as u32;
                return (width > 0 && height > 0).then_some((width, height, data[at + 9]));
            }
            0xc3 | 0xd9 | 0xda => return None,
            _ => at += 2 + length,
        }
    }
    None
}

/// The orientation a RAW file records for the whole shot.
fn container_orientation(data: &[u8]) -> Option<Orientation> {
    let tags = crate::info::exif_blocks(data);
    let value = tags.iter().find_map(|e| {
        e.get_field(exif::Tag::Orientation, exif::In::PRIMARY)?
            .value
            .get_uint(0)
    })?;
    Orientation::from_exif(value as u8)
}

/// Camera previews with a shorter long side than this are not worth settling for.
const GOOD_PREVIEW: u32 = 1600;

/// Cameras store a ready-made JPEG inside RAW files. Show the largest one, or
/// develop the sensor data if there is none or it is small.
pub(crate) fn raw(path: &Path) -> Result<Image, Error> {
    let file = Container::read(path)?;
    // Anything smaller is only a thumbnail.
    let preview = file
        .jpegs
        .iter()
        .copied()
        .max_by_key(|j| j.area())
        .filter(|j| j.area() >= 640 * 400);
    let open = |jpeg| file.open(jpeg, container_orientation(&file.data));
    match preview {
        Some(jpeg) if jpeg.long() >= GOOD_PREVIEW => open(jpeg),
        _ => match develop(path, &file.data, false) {
            Some(picture) => Ok(finish(picture, None)),
            None => preview.map_or(Err(Error::Unsupported), open),
        },
    }
}

/// Quick pictures are at most this long, enough to fill most windows.
pub(crate) const QUICK_MAX: u32 = 2048;
/// And at least this long where the file is big enough.
const QUICK_MIN: u32 = 1440;

/// A screen-sized version of a picture, as fast as it can be had. The flag says
/// it is all there is: the full load would show nothing more.
pub fn quick(path: &Path) -> Result<(Image, bool), Error> {
    if !matches!(kind_of(path), MediaKind::Image) {
        return Err(told("a video"));
    }
    let raw = is_raw(path);
    if raw {
        let file = Container::read(path)?;
        if let Some((picture, complete)) = quick_raw(&file) {
            return Ok((shrink_to_quick(picture)?, complete));
        }
        // The camera left nothing to show, and developing takes seconds.
        if let Some(picture) = develop(path, &file.data, true) {
            return Ok((shrink_to_quick(finish(picture, None))?, false));
        }
    } else if matches!(extension(path).as_str(), "jpg" | "jpeg" | "jpe" | "jfif") {
        let file = Container::read(path)?;
        if let Some(picture) = quick_jpeg(&file) {
            return Ok((shrink_to_quick(picture)?, false));
        }
    }
    // Two frames tell an animation from a still, without reading all of it.
    let want = Want {
        frames: 2,
        long: QUICK_MAX,
    };
    let mut picture = decode_for(path, want)?;
    if picture.frames.len() > 1 {
        // The first frame keeps its delay, which says it is shown at its real
        // size, unless it has to be shrunk.
        picture.frames.truncate(1);
        return Ok((shrink_to_quick(picture)?, false));
    }
    if picture.width.max(picture.height) <= QUICK_MAX {
        Ok((picture, true))
    } else {
        Ok((shrink_to_quick(picture)?, false))
    }
}

/// The smallest camera preview that will do, or failing that the largest.
fn quick_raw(file: &Container) -> Option<(Image, bool)> {
    let largest = file
        .jpegs
        .iter()
        .copied()
        .max_by_key(|j| j.area())
        .filter(|j| j.area() >= 640 * 400)?;
    let chosen = file
        .jpegs
        .iter()
        .copied()
        .filter(|j| j.long() >= QUICK_MIN && j.shaped_like(largest))
        .min_by_key(|j| j.area())
        .unwrap_or(largest);
    let orientation = container_orientation(&file.data);
    let picture = jpeg_reduced(&file.data[chosen.start..], QUICK_MIN, orientation)
        .or_else(|| file.open(chosen, orientation).ok())?;
    let complete = chosen.start == largest.start
        && largest.long() >= GOOD_PREVIEW
        && largest.long() <= QUICK_MAX;
    Some((picture, complete))
}

/// For a large JPEG: the preview stored beside it, or a reduced decode.
fn quick_jpeg(file: &Container) -> Option<Image> {
    let main = *file.jpegs.first().filter(|j| j.start == 0)?;
    if main.long() <= QUICK_MAX {
        return None;
    }
    let orientation = container_orientation(&file.data);
    let stored = file
        .jpegs
        .iter()
        .copied()
        .filter(|j| j.start != 0 && j.long() >= QUICK_MIN && j.shaped_like(main))
        .filter(|j| j.area() * 2 < main.area())
        .min_by_key(|j| j.area());
    stored
        .and_then(|j| file.open(j, orientation).ok())
        .or_else(|| jpeg_reduced(&file.data, QUICK_MIN, None))
}

fn shrink_to_quick(picture: Image) -> Result<Image, Error> {
    if picture.width.max(picture.height) <= QUICK_MAX {
        Ok(picture)
    } else {
        shrink(picture, QUICK_MAX)
    }
}

/// How much of a JPEG file holds its header and camera thumbnail.
const HEAD_BYTES: u64 = 256 * 1024;

/// A picture no larger than `max` on its long side.
pub fn thumbnail(path: &Path, max: u32) -> Result<Image, Error> {
    if !matches!(kind_of(path), MediaKind::Image) {
        return Err(Error::Unsupported);
    }
    let max = max.clamp(16, 2048);
    if is_raw(path) {
        let file = Container::read(path)?;
        let largest = file.jpegs.iter().copied().max_by_key(|j| j.area());
        if let Some(main) = largest {
            if let Some(picture) = file.small(main, max) {
                return shrink(picture, max);
            }
            // A RAW file has no other picture to fall back on.
            if main.long() >= 160 {
                if let Ok(picture) = file.open(main, container_orientation(&file.data)) {
                    return shrink(picture, max);
                }
            }
        }
        if let Some(picture) = develop(path, &file.data, true) {
            return shrink(finish(picture, None), max);
        }
    } else if matches!(extension(path).as_str(), "jpg" | "jpeg" | "jpe" | "jfif") {
        // The camera's own thumbnail is near the start: try without reading on.
        let head = Container::parse(read_capped(path, HEAD_BYTES)?);
        if let Some(&main) = head.jpegs.first().filter(|j| j.start == 0) {
            if let Some(picture) = head.small(main, max) {
                return shrink(picture, max);
            }
        }
        let data = read_capped(path, MAX_SCAN_BYTES)?;
        if let Some(picture) = jpeg_reduced(&data, max, None) {
            return shrink(picture, max);
        }
    }
    // One frame will do, and a drawing made at twice the size shrinks smoothly.
    let want = Want {
        frames: 1,
        long: max.saturating_mul(2).min(QUICK_MAX),
    };
    // Decoder bugs must show as a broken thumbnail, not take the app down.
    let picture = std::panic::catch_unwind(|| decode_for(path, want))
        .unwrap_or_else(|_| Err(told("the decoder crashed")))?;
    shrink(picture, max)
}

/// As `shrink`, leaving the picture it came from as it was.
pub(crate) fn shrink_first(picture: &Image, max: u32) -> Result<Image, Error> {
    let frame = picture.frames.first().ok_or_else(|| told("no picture"))?;
    let (width, height) = (picture.width, picture.height);
    let long = width.max(height).max(1);
    let scale = |side: u32| ((side as u64 * max.min(long) as u64 / long as u64) as u32).max(1);
    let (to_w, to_h) = (scale(width), scale(height));
    if frame.pixels.len() != width as usize * height as usize * 4 {
        return Err(told("inconsistent picture size"));
    }
    Ok(Image {
        width: to_w,
        height: to_h,
        frames: vec![Frame {
            pixels: pixels::shrink(&frame.pixels, width, height, to_w, to_h),
            delay_ms: 0,
        }],
    })
}

/// Keeps the first frame, scaled down to fit `max`.
fn shrink(mut picture: Image, max: u32) -> Result<Image, Error> {
    let frame = picture.frames.swap_remove(0);
    let long = picture.width.max(picture.height);
    let (mut width, mut height, mut pixels) = (picture.width, picture.height, frame.pixels);
    if long > max {
        let scale = |side: u32| ((side as u64 * max as u64 / long as u64) as u32).max(1);
        if pixels.len() != width as usize * height as usize * 4 {
            return Err(told("inconsistent picture size"));
        }
        let (to_w, to_h) = (scale(width), scale(height));
        pixels = pixels::shrink(&pixels, width, height, to_w, to_h);
        (width, height) = (to_w, to_h);
    }
    Ok(Image {
        width,
        height,
        frames: vec![Frame {
            pixels,
            delay_ms: 0,
        }],
    })
}
