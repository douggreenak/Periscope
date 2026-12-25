//! BPG pictures: HEVC with its headers cut down to the few parts that vary.
//!
//! The headers are written out in full again here, and FFmpeg does the rest.

use std::path::Path;

use image::{DynamicImage, RgbaImage};

use crate::bytes::Bytes;
use crate::decode::{finish, read_capped, told, Error, Frame, Image};

const MAX_BYTES: u64 = 256 * 1024 * 1024;
/// Of all pictures of an animation together.
const MAX_PIXELS: usize = 64 * 1024 * 1024;

/// Writes the bits that HEVC headers are made of.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    used: usize,
}

impl Bits {
    fn put(&mut self, value: u64, count: usize) {
        for i in (0..count).rev() {
            if self.used.is_multiple_of(8) {
                self.out.push(0);
            }
            let bit = (value >> i & 1) as u8;
            *self.out.last_mut().unwrap() |= bit << (7 - self.used % 8);
            self.used += 1;
        }
    }

    /// A number that takes more room the larger it is.
    fn number(&mut self, value: u32) {
        let value = u64::from(value) + 1;
        let length = 64 - value.leading_zeros() as usize;
        self.put(0, length - 1);
        self.put(value, length);
    }

    /// The whole header, marked so that nothing in it looks like a start.
    fn finish(mut self, kind: u8) -> Vec<u8> {
        self.put(1, 1);
        let mut nal = vec![0, 0, 0, 1, kind << 1, 1];
        let mut zeros = 0;
        for b in self.out {
            if zeros == 2 && b <= 3 {
                nal.push(3);
                zeros = 0;
            }
            zeros = if b == 0 { zeros + 1 } else { 0 };
            nal.push(b);
        }
        nal
    }
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn bits(&mut self, count: usize) -> Option<u32> {
        let mut out = 0;
        for _ in 0..count {
            let byte = self.data.get(self.at / 8)?;
            out = out << 1 | u32::from(byte >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Some(out)
    }

    fn number(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bits(1)? == 0 {
            zeros += 1;
            if zeros > 16 {
                return None;
            }
        }
        Some((1 << zeros | self.bits(zeros)?) - 1)
    }
}

/// Seven bits to a byte, the highest first.
fn long(d: &[u8], at: &mut usize) -> Option<usize> {
    let mut out = 0usize;
    for _ in 0..5 {
        let b = d.u8(*at)?;
        *at += 1;
        out = out << 7 | usize::from(b & 0x7f);
        if b & 0x80 == 0 {
            return Some(out);
        }
    }
    None
}

/// The level and kind of coder needed: the highest there are.
fn profile(out: &mut Bits) {
    out.put(4, 8);
    out.put(1 << 27, 32);
    out.put(0, 48);
    out.put(255, 8);
}

/// The headers before the data, and the size of the picture in it.
fn headers(
    d: &[u8],
    chroma: u32,
    depth: u32,
    size: (usize, usize),
) -> Option<(Vec<u8>, usize, usize)> {
    let mut r = Reader { data: d, at: 0 };
    let smallest = r.number()?;
    let blocks = [smallest, r.number()?, r.number()?, r.number()?];
    let deep = r.number()?;
    if smallest > 3 {
        return None;
    }
    let block = 8usize << smallest;
    let wide = size.0.next_multiple_of(block);
    let high = size.1.next_multiple_of(block);

    let mut v = Bits::default();
    v.put(0b0011, 6);
    v.put(0, 6 + 3);
    v.put(1, 1);
    v.put(0xffff, 16);
    profile(&mut v);
    v.put(1, 1);
    for n in [1, 0, 0] {
        v.number(n);
    }
    v.put(0, 6);
    v.number(0);
    v.put(0, 2);

    let mut s = Bits::default();
    s.put(1, 8);
    profile(&mut s);
    s.number(0);
    s.number(chroma);
    if chroma == 3 {
        s.put(0, 1);
    }
    s.number(wide as u32);
    s.number(high as u32);
    s.put(0, 1);
    for n in [depth - 8, depth - 8, 4] {
        s.number(n);
    }
    s.put(1, 1);
    for n in [1, 0, 0] {
        s.number(n);
    }
    for n in blocks {
        s.number(n);
    }
    s.number(deep);
    s.number(deep);
    // No scaling lists, uneven parts allowed.
    s.put(0b01, 2);
    s.put(r.bits(1)?.into(), 1);
    let pcm = r.bits(1)?;
    s.put(pcm.into(), 1);
    if pcm == 1 {
        s.put(r.bits(8)?.into(), 8);
        s.number(r.number()?);
        s.number(r.number()?);
        s.put(r.bits(1)?.into(), 1);
    }
    s.number(0);
    s.put(0b01, 2);
    s.put(r.bits(1)?.into(), 1);
    s.put(0, 1);
    let more = r.bits(1)?;
    s.put(more.into(), 1);
    if more == 1 {
        let which = r.bits(8)?;
        s.put(which.into(), 8);
        if which & 0x80 != 0 {
            s.put(r.bits(9)?.into(), 9);
        }
    }
    let mut out = v.finish(32);
    out.extend(s.finish(33));
    Some((out, wide, high))
}

/// The pieces of the data: which layer each is of, and the piece itself.
fn pieces(data: &[u8]) -> Vec<(u8, Vec<u8>)> {
    // The first has had its mark taken off.
    let mut starts = vec![0];
    starts.extend(memchr::memmem::find_iter(data, &[0, 0, 1]).map(|at| at + 3));
    let mut out = Vec::new();
    for (i, &from) in starts.iter().enumerate() {
        let to = starts.get(i + 1).map_or(data.len(), |n| n - 3);
        let Some([a, b, rest @ ..]) = data.get(from..to) else {
            continue;
        };
        let layer = (a & 1) << 5 | b >> 3;
        let mut piece = vec![0, 0, 0, 1, a & 0xfe, b & 7];
        piece.extend_from_slice(rest);
        out.push((layer, piece));
    }
    out
}

pub(crate) fn read(path: &Path) -> Result<Image, Error> {
    let data = read_capped(path, MAX_BYTES)?;
    if !data.starts_with(b"BPG\xfb") {
        return Err(Error::Unsupported);
    }
    if !crate::export::media::has_tool() {
        return Err(told(
            "pictures of this kind are read by the converter, which comes with the first \
             video that you export",
        ));
    }
    decode(&data).ok_or_else(|| told("the file is damaged"))
}

fn decode(d: &[u8]) -> Option<Image> {
    let (first, second) = (d.u8(4)?, d.u8(5)?);
    let (format, depth) = (first >> 5, u32::from(first & 15) + 8);
    let (alpha1, alpha2) = (first & 16 != 0, second & 4 != 0);
    let (space, limited, animated) = (second >> 4, second & 2 != 0, second & 1 != 0);
    let chroma = match format {
        0..=3 => format,
        4 | 5 => format - 3,
        _ => return None,
    };
    if depth > 14 {
        return None;
    }
    let mut at = 6;
    let (width, height) = (long(d, &mut at)?, long(d, &mut at)?);
    if width == 0 || height == 0 || width.checked_mul(height)? > MAX_PIXELS {
        return None;
    }
    let _length = long(d, &mut at)?;
    let (mut icc, mut period) = (None, 0);
    if second & 8 != 0 {
        let end = long(d, &mut at)?.checked_add(at)?;
        while at < end {
            let (tag, size) = (long(d, &mut at)?, long(d, &mut at)?);
            let body = d.part(at, size)?;
            if tag == 2 {
                icc = Some(body);
            } else if tag == 5 {
                let mut at = 0;
                let (_, num, den) = (
                    long(body, &mut at)?,
                    long(body, &mut at)?,
                    long(body, &mut at)?,
                );
                period = (num * 1000 / den.max(1)) as u32;
            }
            at += size;
        }
        at = end;
    }
    let mut header = || {
        let size = long(d, &mut at)?;
        let part = d.part(at, size)?;
        at += size;
        Some(part)
    };
    let alpha = if alpha1 || alpha2 {
        Some(header()?)
    } else {
        None
    };
    let colour = header()?;
    let pieces = pieces(d.get(at..)?);

    let most = if animated {
        MAX_PIXELS / (width.max(64) * height.max(64))
    } else {
        1
    };
    let frames = |head: &[u8], chroma: u8, layer: u8| -> Option<(Vec<u8>, usize, usize)> {
        let (mut stream, wide, high) = headers(head, chroma.into(), depth, (width, height))?;
        for (of, piece) in &pieces {
            // Another size of its own could be far too large.
            let size = matches!(piece[4] >> 1, 32 | 33);
            if *of == layer && !size {
                stream.extend_from_slice(piece);
            }
        }
        let kind = if chroma == 0 { "gray" } else { "yuv444p" };
        Some((
            crate::export::media::unpack(stream, kind, most)?,
            wide,
            high,
        ))
    };
    let (planes, wide, high) = frames(colour, chroma, 0)?;
    let clear = match alpha {
        Some(head) => Some(frames(head, 0, 1)?.0),
        None => None,
    };

    let area = wide * high;
    let each = if chroma == 0 { area } else { area * 3 };
    // Whole numbers of 65536ths would not be any faster than these.
    let (red, blue) = match space {
        3 => (0.2126, 0.0722),
        4 => (0.2627, 0.0593),
        _ => (0.299, 0.114f32),
    };
    let green = 1.0 - red - blue;
    let mut out = Vec::new();
    for (n, planes) in planes.chunks_exact(each).enumerate() {
        let clear = match &clear {
            Some(all) => Some(all.get(n * area..(n + 1) * area)?),
            None => None,
        };
        let mut pixels = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            for x in 0..width {
                let i = y * wide + x;
                let (scale, base) = if limited {
                    (255.0 / 219.0, 16.0)
                } else {
                    (1.0, 0.0)
                };
                let luma = f32::from(planes[i]);
                let full = |v: f32| (v - base) * scale;
                let rgb = if chroma == 0 {
                    [full(luma); 3]
                } else {
                    let (b, r) = (f32::from(planes[area + i]), f32::from(planes[2 * area + i]));
                    let tint = |v: f32| (v - 128.0) * if limited { 255.0 / 224.0 } else { 1.0 };
                    match space {
                        1 => [full(r), full(luma), full(b)],
                        2 => {
                            let (g, o) = (b - 128.0, r - 128.0);
                            [luma - g + o, luma + g, luma - g - o].map(full)
                        }
                        _ => {
                            let (y, b, r) = (full(luma), tint(b), tint(r));
                            let (r, b) = (y + r * 2.0 * (1.0 - red), y + b * 2.0 * (1.0 - blue));
                            [r, (y - red * r - blue * b) / green, b]
                        }
                    }
                };
                let a = clear.map_or(255, |c| c[i]);
                let part = f32::from(a) / 255.0;
                let rgb = rgb.map(|v| match (alpha1, alpha2) {
                    // The fourth ink, not how clear it is.
                    (false, true) => v * part,
                    (true, true) if a > 0 => v / part,
                    _ => v,
                });
                pixels.extend(rgb.map(|v| v.round().clamp(0.0, 255.0) as u8));
                pixels.push(if alpha1 { a } else { 255 });
            }
        }
        let picture = RgbaImage::from_raw(width as u32, height as u32, pixels)?;
        out.push(finish(DynamicImage::ImageRgba8(picture), icc));
    }
    let mut delays = delays(&pieces);
    let mut first = out.drain(..);
    let mut picture = first.next()?;
    picture.frames.extend(first.flat_map(|p| p.frames));
    if picture.frames.len() > 1 {
        picture.frames.iter_mut().for_each(|f: &mut Frame| {
            f.delay_ms = (period * delays.next().unwrap_or(1)).max(10);
        });
    }
    Some(picture)
}

/// How many periods each picture of an animation stays.
fn delays(pieces: &[(u8, Vec<u8>)]) -> impl Iterator<Item = u32> + '_ {
    let mut next = 1;
    pieces
        .iter()
        .filter(|p| p.0 == 0)
        .filter_map(move |(_, p)| {
            let kind = p.get(4)? >> 1;
            if kind == 39 && p.get(6..9) == Some(&[0xff, 2, 2]) {
                next = u32::from(p.be16(9)?);
            }
            // A picture's first slice.
            (kind < 32 && p.get(6)? & 0x80 != 0).then(|| std::mem::replace(&mut next, 1))
        })
}
