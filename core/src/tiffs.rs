//! TIFF files the usual decoder turns down: those with a palette, with 2, 4, 10
//! or 12 bits a colour, or packed with Zstandard. The file is changed in memory
//! into one that can be read.

use std::io::{Cursor, Read};

use image::{DynamicImage, GrayImage, ImageDecoder, ImageReader, Limits, RgbImage, RgbaImage};
use tiff::decoder::DecodingResult;

const WIDTH: u16 = 256;
const HEIGHT: u16 = 257;
const BITS: u16 = 258;
const COMPRESSION: u16 = 259;
const PHOTOMETRIC: u16 = 262;
const STRIP_OFFSETS: u16 = 273;
const SAMPLES: u16 = 277;
const STRIP_SIZES: u16 = 279;
const PLANES: u16 = 284;
const PREDICTOR: u16 = 317;
const COLOUR_MAP: u16 = 320;
const TILE_WIDTH: u16 = 322;
const TILE_OFFSETS: u16 = 324;
const TILE_SIZES: u16 = 325;

struct Tiff {
    data: Vec<u8>,
    little: bool,
    /// Tag, type, count and where the value or its offset is.
    entries: Vec<(u16, u16, usize, usize)>,
}

impl Tiff {
    fn open(data: Vec<u8>) -> Option<Tiff> {
        let little = match data.get(..4)? {
            b"II*\0" => true,
            b"MM\0*" => false,
            _ => return None,
        };
        let mut tiff = Tiff {
            data,
            little,
            entries: Vec::new(),
        };
        let first = tiff.number(4, 4)?;
        for i in 0..tiff.number(first, 2)? {
            let at = first + 2 + i * 12;
            let (tag, kind) = (tiff.number(at, 2)?, tiff.number(at + 2, 2)?);
            let count = tiff.number(at + 4, 4)?;
            tiff.entries.push((tag as u16, kind as u16, count, at + 8));
        }
        Some(tiff)
    }

    fn number(&self, at: usize, size: usize) -> Option<usize> {
        let bytes = self.data.get(at..at.checked_add(size)?)?;
        let add = |total: usize, &b: &u8| total << 8 | b as usize;
        Some(if self.little {
            bytes.iter().rev().fold(0, add)
        } else {
            bytes.iter().fold(0, add)
        })
    }

    fn put(&mut self, at: usize, size: usize, value: usize) -> Option<()> {
        let bytes = self.data.get_mut(at..at.checked_add(size)?)?;
        for (i, b) in bytes.iter_mut().enumerate() {
            let shift = if self.little { i } else { size - 1 - i };
            *b = (value >> (8 * shift)) as u8;
        }
        Some(())
    }

    /// Where a tag's values are, how many bytes each has and how many there are.
    fn place(&self, tag: u16) -> Option<(usize, usize, usize)> {
        let &(_, kind, count, at) = self.entries.iter().find(|e| e.0 == tag)?;
        let size = match kind {
            3 => 2,
            4 => 4,
            _ => return None,
        };
        let at = if size * count <= 4 {
            at
        } else {
            self.number(at, 4)?
        };
        // No more values than there is file.
        (at.checked_add(size.checked_mul(count)?)? <= self.data.len()).then_some((at, size, count))
    }

    fn value(&self, tag: u16) -> Option<usize> {
        let (at, size, _) = self.place(tag)?;
        self.number(at, size)
    }

    fn values(&self, tag: u16) -> Option<Vec<usize>> {
        let (at, size, count) = self.place(tag)?;
        (0..count)
            .map(|i| self.number(at + i * size, size))
            .collect()
    }
}

/// The picture of a TIFF in `data`, if it is of one of those kinds.
pub(crate) fn read(data: Vec<u8>, max_bytes: u64) -> Option<DynamicImage> {
    let mut tiff = Tiff::open(data)?;
    let packed = tiff.value(COMPRESSION) == Some(50_000);
    let palette = tiff.value(PHOTOMETRIC) == Some(3);
    let bits = tiff.value(BITS).unwrap_or(1);
    let odd = !matches!(bits, 1 | 8 | 16 | 32);
    if !packed && !palette && !odd {
        return None;
    }
    if packed {
        unpack(&mut tiff, max_bytes)?;
    }
    let decode = if odd { unpack_bits } else { decode };
    if !palette {
        return decode(tiff, max_bytes);
    }
    let map = tiff.values(COLOUR_MAP)?;
    if bits > 8 || map.len() < 3 << bits || tiff.value(WIDTH)? == 0 {
        return None;
    }
    // Read as greys, whose brightness is then the number of the colour.
    let (at, size, _) = tiff.place(PHOTOMETRIC)?;
    tiff.put(at, size, 1)?;
    let grey = decode(tiff, max_bytes)?.into_luma8();
    let colours = 1usize << bits;
    let table: Vec<[u8; 3]> = (0..256)
        .map(|v| {
            let i = (v * (colours - 1) + 127) / 255;
            [0, 1, 2].map(|c| (map[c * colours + i] >> 8) as u8)
        })
        .collect();
    let (width, height) = grey.dimensions();
    let pixels = grey.as_raw().iter().flat_map(|&v| table[v as usize]);
    RgbImage::from_raw(width, height, pixels.collect()).map(DynamicImage::ImageRgb8)
}

fn decode(tiff: Tiff, max_bytes: u64) -> Option<DynamicImage> {
    let mut reader = ImageReader::with_format(Cursor::new(tiff.data), image::ImageFormat::Tiff);
    let mut limits = Limits::default();
    limits.max_alloc = Some(max_bytes);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    if decoder.total_bytes() > max_bytes {
        return None;
    }
    let turn = decoder.orientation().ok();
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    if let Some(turn) = turn {
        picture.apply_orientation(turn);
    }
    Some(picture)
}

/// A picture of 2, 4, 10 or 12 bits a colour, brought to 8. The decoder is told
/// that each byte is a grey, and the bits are taken apart afterwards.
fn unpack_bits(mut tiff: Tiff, max_bytes: u64) -> Option<DynamicImage> {
    let bits = tiff.value(BITS)?;
    let channels = tiff.value(SAMPLES).unwrap_or(1);
    let width = tiff.value(WIDTH)?;
    let height = tiff.value(HEIGHT)?;
    let photometric = tiff.value(PHOTOMETRIC)?;
    let known = matches!((photometric, channels), (0 | 1, 1) | (2, 3 | 4));
    let plain = tiff.value(PLANES).unwrap_or(1) == 1 && tiff.value(PREDICTOR).unwrap_or(1) == 1;
    let row = width.checked_mul(channels)?;
    if !(2..=15).contains(&bits) || !known || !plain {
        return None;
    }
    if (row as u64).checked_mul(height as u64)? > max_bytes {
        return None;
    }
    let bytes = |pixels: usize| Some((pixels.checked_mul(channels * bits)?).div_ceil(8));
    for (tag, new) in [
        (WIDTH, bytes(width)?),
        (TILE_WIDTH, bytes(tiff.value(TILE_WIDTH).unwrap_or(0))?),
        (SAMPLES, 1),
        (PHOTOMETRIC, 1),
    ] {
        if let Some((at, size, _)) = tiff.place(tag) {
            if size == 2 && new > 0xffff {
                return None;
            }
            tiff.put(at, size, new)?;
        }
    }
    // One depth instead of one for each colour.
    let at = tiff.entries.iter().find(|e| e.0 == BITS)?.3;
    tiff.put(at - 4, 4, 1)?;
    tiff.put(at, 2, 8)?;
    let packed = decode_bytes(tiff.data, max_bytes)?;
    let inverted = photometric == 0;
    let most = (1u32 << bits) - 1;
    let mut pixels = Vec::with_capacity(row * height);
    // Each row starts on a whole byte.
    for line in packed.chunks((row * bits).div_ceil(8).max(1)) {
        for i in 0..row {
            let first = i * bits;
            let byte = |at: usize| u32::from(line.get(at).copied().unwrap_or(0));
            let at = first / 8;
            let three = byte(at) << 16 | byte(at + 1) << 8 | byte(at + 2);
            let v = three >> (24 - bits - first % 8) & most;
            let v = if inverted { most - v } else { v };
            pixels.push(((v * 255 + most / 2) / most) as u8);
        }
    }
    pixels.truncate(row * height);
    let (width, height) = (width as u32, height as u32);
    Some(match channels {
        1 => DynamicImage::ImageLuma8(GrayImage::from_raw(width, height, pixels)?),
        3 => DynamicImage::ImageRgb8(RgbImage::from_raw(width, height, pixels)?),
        _ => DynamicImage::ImageRgba8(RgbaImage::from_raw(width, height, pixels)?),
    })
}

fn decode_bytes(data: Vec<u8>, max_bytes: u64) -> Option<Vec<u8>> {
    let mut limits = tiff::decoder::Limits::default();
    limits.decoding_buffer_size = max_bytes as usize;
    let decoder = tiff::decoder::Decoder::new(Cursor::new(data)).ok()?;
    match decoder.with_limits(limits).read_image().ok()? {
        DecodingResult::U8(bytes) => Some(bytes),
        _ => None,
    }
}

/// Puts the unpacked pieces of the picture at the end of the file.
fn unpack(tiff: &mut Tiff, max_bytes: u64) -> Option<()> {
    let (offsets, sizes) = match tiff.place(STRIP_OFFSETS) {
        Some(at) => (at, tiff.place(STRIP_SIZES)?),
        None => (tiff.place(TILE_OFFSETS)?, tiff.place(TILE_SIZES)?),
    };
    if offsets.2 != sizes.2 || offsets.1 != 4 || sizes.1 != 4 {
        return None;
    }
    let packed = tiff.data.len();
    for i in 0..offsets.2 {
        let from = tiff.number(offsets.0 + i * 4, 4)?;
        let size = tiff.number(sizes.0 + i * 4, 4)?;
        let left = max_bytes.checked_sub((tiff.data.len() - packed) as u64)?;
        let mut piece = Vec::new();
        let source = tiff.data.get(from..from.checked_add(size)?)?;
        ruzstd::decoding::StreamingDecoder::new(source)
            .ok()?
            .take(left)
            .read_to_end(&mut piece)
            .ok()?;
        let at = u32::try_from(tiff.data.len()).ok()? as usize;
        tiff.data.extend_from_slice(&piece);
        tiff.put(offsets.0 + i * 4, 4, at)?;
        tiff.put(sizes.0 + i * 4, 4, piece.len())?;
    }
    let (at, size, _) = tiff.place(COMPRESSION)?;
    tiff.put(at, size, 1)
}
