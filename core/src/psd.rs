//! Reads the flattened picture Photoshop saves after the layers. Layers are
//! skipped, so their many variations cannot get in the way.

use image::{DynamicImage, RgbaImage};

/// Largest decoded picture.
const MAX_BYTES: u64 = 1024 * 1024 * 1024;

const GRAYSCALE: u16 = 1;
const RGB: u16 = 3;
const CMYK: u16 = 4;

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    /// A big-endian number of `n` bytes.
    fn number(&mut self, n: usize) -> Option<u64> {
        Some(
            self.take(n)?
                .iter()
                .fold(0, |total, &b| total << 8 | b as u64),
        )
    }

    /// A block preceded by its length in `n` bytes.
    fn block(&mut self, n: usize) -> Option<&'a [u8]> {
        let length = self.number(n)?;
        self.take(usize::try_from(length).ok()?)
    }
}

/// The picture and its colour profile.
pub(crate) fn read(data: &[u8]) -> Option<(DynamicImage, Option<Vec<u8>>)> {
    let mut file = Reader(data);
    if file.take(4)? != b"8BPS" {
        return None;
    }
    // Version 2 is the large document format, PSB.
    let large = match file.number(2)? {
        1 => false,
        2 => true,
        _ => return None,
    };
    file.take(6)?;
    let channels = file.number(2)? as usize;
    let height = file.number(4)? as usize;
    let width = file.number(4)? as usize;
    let depth = file.number(2)? as usize;
    let mode = file.number(2)? as u16;
    let colours = match mode {
        GRAYSCALE => 1,
        RGB => 3,
        CMYK => 4,
        _ => return None,
    };
    if !matches!(depth, 8 | 16) || channels < colours || channels > 56 {
        return None;
    }
    let pixels = (width as u64).checked_mul(height as u64)?;
    if pixels == 0 || pixels.checked_mul(4)? > MAX_BYTES {
        return None;
    }

    file.block(4)?; // colour mode data
    let profile = icc_profile(file.block(4)?);
    file.block(if large { 8 } else { 4 })?; // layers and masks

    // One channel after the colours is transparency.
    let used = channels.min(colours + 1);
    let row = width * depth / 8;
    let planes = match file.number(2)? {
        0 => (0..used)
            .map(|_| file.take(row.checked_mul(height)?).map(<[u8]>::to_vec))
            .collect::<Option<Vec<_>>>()?,
        1 => {
            // Packed length of every row of every channel, then the rows.
            let count = if large { 4 } else { 2 };
            let lengths = (0..channels * height)
                .map(|_| file.number(count).map(|n| n as usize))
                .collect::<Option<Vec<_>>>()?;
            let mut planes = Vec::with_capacity(used);
            for channel in 0..used {
                let mut plane = Vec::new();
                for y in 0..height {
                    let packed = file.take(lengths[channel * height + y])?;
                    unpack_bits(packed, row, &mut plane)?;
                }
                planes.push(plane);
            }
            planes
        }
        _ => return None,
    };

    // For 16 bits per channel the high byte is enough for the screen.
    let step = depth / 8;
    let sample = |plane: usize, i: usize| planes[plane][i * step];
    let mut rgba = Vec::with_capacity(width * height * 4);
    for i in 0..width * height {
        let [r, g, b] = match mode {
            GRAYSCALE => [sample(0, i); 3],
            RGB => [sample(0, i), sample(1, i), sample(2, i)],
            // Stored inverted: 255 means no ink.
            _ => [0, 1, 2].map(|c| (sample(c, i) as u32 * sample(3, i) as u32 / 255) as u8),
        };
        let alpha = if used > colours {
            sample(colours, i)
        } else {
            255
        };
        rgba.extend([r, g, b, alpha]);
    }
    let picture = RgbaImage::from_raw(width as u32, height as u32, rgba)?;
    // A CMYK or grey profile cannot be applied to the RGB made here.
    Some((
        DynamicImage::ImageRgba8(picture),
        profile.filter(|_| mode == RGB),
    ))
}

/// Undoes PackBits run-length coding, producing exactly `length` bytes.
fn unpack_bits(mut packed: &[u8], length: usize, out: &mut Vec<u8>) -> Option<()> {
    let end = out.len() + length;
    while out.len() < end {
        let (&head, rest) = packed.split_first()?;
        match head as i8 {
            n @ 0.. => {
                let (literal, rest) = rest.split_at_checked(n as usize + 1)?;
                out.extend_from_slice(literal);
                packed = rest;
            }
            -128 => packed = rest,
            n => {
                let (&byte, rest) = rest.split_first()?;
                // A run of 1 - n copies.
                out.resize(out.len() + (1 - n as isize) as usize, byte);
                packed = rest;
            }
        }
    }
    (out.len() == end).then_some(())
}

/// Image resource 1039 holds the ICC profile.
fn icc_profile(resources: &[u8]) -> Option<Vec<u8>> {
    let mut blocks = Reader(resources);
    while blocks.take(4)? == b"8BIM" {
        let id = blocks.number(2)?;
        // A name, then the data, each padded to an even length.
        let name = blocks.number(1)? as usize;
        blocks.take(name + (name + 1) % 2)?;
        let size = blocks.number(4)? as usize;
        let body = blocks.take(size)?;
        if id == 1039 {
            return Some(body.to_vec());
        }
        blocks.take(size % 2)?;
    }
    None
}
