//! Pictures in formats too old, simple or specialised for the image library.

use std::io::{Cursor, Read};

use image::{DynamicImage, Rgba, RgbaImage};

use crate::bytes::Bytes;

pub(crate) const EXTENSIONS: &[&str] = &[
    "pcx", "sgi", "rgb", "rgba", "bw", "ras", "sun", "wbmp", "cur", "ani", "icns", "xbm", "xpm",
    "xwd", "pfm", "cin", "dpx", "fits", "fit", "dcm", "miff", "mng", "iff", "lbm", "ilbm", "dds",
    "ktx", "ktx2", "xcf", "aseprite", "ase", "astc", "pvr", "jxr", "wdp", "hdp", "palm", "jp2",
    "j2k", "j2c", "jpc", "jpf", "jpx",
];

/// More than any real picture of these kinds.
const MAX_PIXELS: u64 = 400_000_000;

pub(crate) fn read(data: &[u8], format: &str) -> Option<DynamicImage> {
    match format {
        "pcx" => pcx(data),
        "sgi" | "rgb" | "rgba" | "bw" => sgi(data),
        "ras" | "sun" => sun(data),
        "wbmp" => wbmp(data),
        "cur" => cursor(data),
        "ani" => {
            // The first of its pictures, each a cursor of its own.
            let at =
                memchr::memmem::find(data, b"icon\0\0").or(memchr::memmem::find(data, b"icon"))?;
            let size = data.le32(at + 4)? as usize;
            cursor(data.part(at + 8, size)?)
        }
        "icns" => icns(data),
        "xbm" => xbm(data),
        "xpm" => xpm(data),
        "xwd" => xwd(data),
        "pfm" => pfm(data),
        "cin" | "dpx" => film(data),
        "fits" | "fit" => fits(data),
        "dcm" => dicom(data),
        "miff" => miff(data),
        "mng" => mng(data),
        "iff" | "lbm" | "ilbm" => ilbm(data),
        "dds" => dds(data),
        "ktx" | "ktx2" => ktx(data),
        "astc" => astc(data),
        "pvr" => pvr(data),
        "jxr" | "wdp" | "hdp" => jxr(data),
        "palm" => palm(data),
        "xcf" => xcf(data),
        "aseprite" | "ase" => aseprite(data),
        _ => jpeg2000(data),
    }
}

fn canvas(width: usize, height: usize) -> Option<RgbaImage> {
    let (w, h) = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
    (w > 0 && h > 0 && u64::from(w) * u64::from(h) <= MAX_PIXELS).then(|| RgbaImage::new(w, h))
}

/// A picture from one function of the place. Places past the data stay clear.
fn paint(
    width: usize,
    height: usize,
    at: impl Fn(usize, usize) -> Option<[u8; 4]>,
) -> Option<DynamicImage> {
    let mut out = canvas(width, height)?;
    // A header alone must not cost a huge picture's worth of work.
    at(0, 0)?;
    for (x, y, p) in out.enumerate_pixels_mut() {
        *p = Rgba(at(x as usize, y as usize).unwrap_or([0; 4]));
    }
    Some(DynamicImage::ImageRgba8(out))
}

fn grey(v: u8) -> [u8; 4] {
    [v, v, v, 255]
}

pub(crate) fn library(data: &[u8]) -> Option<DynamicImage> {
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(1024 * 1024 * 1024);
    let mut reader = image::ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    reader.limits(limits);
    reader.decode().ok()
}

/// Room for `width * height * channels` bytes, if that is believable.
fn room(width: usize, height: usize, channels: usize) -> Option<usize> {
    canvas_fits(width, height)?;
    width.checked_mul(height)?.checked_mul(channels)
}

fn canvas_fits(width: usize, height: usize) -> Option<()> {
    (width > 0 && height > 0 && width.checked_mul(height)? as u64 <= MAX_PIXELS).then_some(())
}

fn pcx(d: &[u8]) -> Option<DynamicImage> {
    if d.u8(0)? != 10 {
        return None;
    }
    let bits = usize::from(d.u8(3)?);
    let (x0, y0) = (d.le16(4)?, d.le16(6)?);
    let width = usize::from(d.le16(8)?.checked_sub(x0)?) + 1;
    let height = usize::from(d.le16(10)?.checked_sub(y0)?) + 1;
    let planes = usize::from(d.u8(65)?);
    let line = usize::from(d.le16(66)?);
    let size = room(line, height, planes)?;
    let mut raw = Vec::with_capacity(size.min(d.len() * 64));
    let mut at = 128;
    while raw.len() < size {
        let Some(b) = d.u8(at) else { break };
        at += 1;
        if d.u8(2)? == 1 && b >= 0xc0 {
            let Some(v) = d.u8(at) else { break };
            at += 1;
            raw.extend(std::iter::repeat_n(v, usize::from(b & 0x3f)));
        } else {
            raw.push(b);
        }
    }
    let palette = d
        .len()
        .checked_sub(769)
        .filter(|&p| d[p] == 12)
        .map(|p| &d[p + 1..]);
    paint(width, height, |x, y| {
        let row = |plane: usize| (y * planes + plane) * line;
        match (bits, planes) {
            (8, 3 | 4) => Some([
                *raw.get(row(0) + x)?,
                *raw.get(row(1) + x)?,
                *raw.get(row(2) + x)?,
                255,
            ]),
            (8, 1) => {
                let v = usize::from(*raw.get(row(0) + x)?);
                Some(match palette {
                    Some(p) => [p[v * 3], p[v * 3 + 1], p[v * 3 + 2], 255],
                    None => grey(v as u8),
                })
            }
            (1 | 2 | 4, _) => {
                let mut v = 0;
                for plane in 0..planes {
                    let b = *raw.get(row(plane) + x * bits / 8)?;
                    let part = b >> (8 - bits - x * bits % 8) & ((1 << bits) - 1);
                    v |= usize::from(part) << (plane * bits);
                }
                if bits * planes == 1 {
                    return Some(grey(v as u8 * 255));
                }
                let p = d.part(16 + (v & 15) * 3, 3)?;
                Some([p[0], p[1], p[2], 255])
            }
            _ => None,
        }
    })
}

fn sgi(d: &[u8]) -> Option<DynamicImage> {
    if d.be16(0)? != 474 {
        return None;
    }
    let deep = d.u8(3)? == 2;
    let (width, height, channels) = (
        usize::from(d.be16(6)?),
        usize::from(d.be16(8)?).max(1),
        if d.be16(4)? < 3 {
            1
        } else {
            usize::from(d.be16(10)?)
        },
    );
    room(width, height, channels.min(4))?;
    let step = if deep { 2 } else { 1 };
    let rle = d.u8(2)? == 1;
    let mut raw = Vec::new();
    for row in 0..height * channels.min(4) {
        if !rle {
            let start = 512 + row * width * step;
            raw.extend((0..width).map(|x| d.u8(start + x * step).unwrap_or(0)));
            continue;
        }
        let mut at = d.be32(512 + row * 4)? as usize;
        let end = raw.len() + width;
        // The low byte of a deep count, the high byte of a deep value.
        while raw.len() < end {
            let Some(b) = d.u8(at + step - 1) else { break };
            at += step;
            let n = usize::from(b & 0x7f);
            if n == 0 {
                break;
            }
            if b & 0x80 != 0 {
                raw.extend((0..n).map(|i| d.u8(at + i * step).unwrap_or(0)));
                at += n * step;
            } else {
                raw.extend(std::iter::repeat_n(d.u8(at).unwrap_or(0), n));
                at += step;
            }
        }
        raw.resize(end, 0);
    }
    paint(width, height, |x, y| {
        let get = |c: usize| raw.get((c * height + height - 1 - y) * width + x).copied();
        Some(match channels {
            1 => grey(get(0)?),
            2 => {
                let v = get(0)?;
                [v, v, v, get(1)?]
            }
            3 => [get(0)?, get(1)?, get(2)?, 255],
            _ => [get(0)?, get(1)?, get(2)?, get(3)?],
        })
    })
}

fn sun(d: &[u8]) -> Option<DynamicImage> {
    if d.be32(0)? != 0x59a6_6a95 {
        return None;
    }
    let long = |i: usize| d.be32(i * 4).map(|v| v as usize);
    let (width, height, depth) = (long(1)?, long(2)?, long(3)?);
    let (kind, map) = (long(5)?, long(7)?);
    let line = (width.checked_mul(depth)?.div_ceil(8) + 1) & !1;
    let size = room(line, height, 1)?;
    let packed = d.get(32 + map..)?;
    let unpacked;
    let raw: &[u8] = if kind == 2 {
        let mut out = Vec::new();
        let mut at = 0;
        while let (Some(&b), true) = (packed.get(at), out.len() < size) {
            at += 1;
            if b != 0x80 {
                out.push(b);
                continue;
            }
            let n = usize::from(packed.u8(at)?);
            at += 1;
            if n == 0 {
                out.push(0x80);
            } else {
                out.extend(std::iter::repeat_n(packed.u8(at)?, n + 1));
                at += 1;
            }
        }
        unpacked = out;
        &unpacked
    } else {
        packed
    };
    let colour = |v: usize| {
        let n = map / 3;
        if n == 0 {
            return Some(grey(v as u8));
        }
        Some([d.u8(32 + v)?, d.u8(32 + n + v)?, d.u8(32 + 2 * n + v)?, 255])
    };
    paint(width, height, |x, y| {
        let row = y * line;
        match depth {
            1 => {
                let bit = raw.get(row + x / 8)? >> (7 - x % 8) & 1;
                if map > 0 {
                    colour(bit.into())
                } else {
                    Some(grey(255 * (1 - bit)))
                }
            }
            8 => colour((*raw.get(row + x)?).into()),
            24 | 32 => {
                let n = depth / 8;
                let p = raw.part(row + x * n + n - 3, 3)?;
                // Kind 3 is red first; the others blue first.
                Some(if kind == 3 {
                    [p[0], p[1], p[2], 255]
                } else {
                    [p[2], p[1], p[0], 255]
                })
            }
            _ => None,
        }
    })
}

fn wbmp(d: &[u8]) -> Option<DynamicImage> {
    if d.le16(0)? != 0 {
        return None;
    }
    let mut at = 2;
    let mut number = || {
        let mut v = 0usize;
        for _ in 0..4 {
            let b = d.u8(at)?;
            at += 1;
            v = v << 7 | usize::from(b & 0x7f);
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    };
    let (width, height) = (number()?, number()?);
    let line = width.div_ceil(8);
    if d.len() < at + line.checked_mul(height)? {
        return None;
    }
    paint(width, height, |x, y| {
        Some(grey(
            (d.u8(at + y * line + x / 8)? >> (7 - x % 8) & 1) * 255,
        ))
    })
}

/// A cursor is an icon with its hot spot in place of the colour depth.
fn cursor(d: &[u8]) -> Option<DynamicImage> {
    let mut icon = d.to_vec();
    if d.le16(0)? != 0 || !matches!(d.le16(2)?, 1 | 2) {
        return None;
    }
    icon[2] = 1;
    for i in 0..usize::from(d.le16(4)?) {
        let entry = icon.get_mut(6 + i * 16 + 4..6 + i * 16 + 8)?;
        entry.fill(0);
    }
    library(&icon)
}

fn icns(d: &[u8]) -> Option<DynamicImage> {
    if !d.starts_with(b"icns") {
        return None;
    }
    let mut best: Option<DynamicImage> = None;
    let mut plain: Option<(usize, Vec<u8>)> = None;
    let mut mask: Option<(usize, &[u8])> = None;
    let mut at = 8;
    while let Some(size) = d.be32(at + 4).map(|v| v as usize).filter(|&v| v >= 8) {
        let Some(body) = d.part(at + 8, size - 8) else {
            break;
        };
        let kind = &d[at..at + 4];
        at += size;
        let modern = if body.starts_with(b"\x89PNG") {
            library(body)
        } else if body.starts_with(b"\0\0\0\x0cjP") || body.starts_with(b"\xff\x4f\xff\x51") {
            jpeg2000(body)
        } else {
            None
        };
        if let Some(p) = modern {
            if best.as_ref().is_none_or(|b| p.width() > b.width()) {
                best = Some(p);
            }
            continue;
        }
        let side = match kind {
            b"is32" | b"s8mk" => 16,
            b"il32" | b"l8mk" => 32,
            b"ih32" | b"h8mk" => 48,
            b"it32" | b"t8mk" => 128,
            _ => continue,
        };
        if kind[1..] == *b"8mk" {
            if mask.is_none_or(|m| side > m.0) {
                mask = Some((side, body));
            }
        } else if plain.as_ref().is_none_or(|p| side > p.0) {
            // Three planes, each packed; the largest has four bytes to skip.
            let mut from = if side == 128 { 4 } else { 0 };
            let mut out = Vec::new();
            while let (Some(b), true) = (body.u8(from), out.len() < side * side * 3) {
                from += 1;
                if b & 0x80 != 0 {
                    out.extend(std::iter::repeat_n(body.u8(from)?, usize::from(b) - 125));
                    from += 1;
                } else {
                    let n = usize::from(b) + 1;
                    out.extend_from_slice(body.part(from, n)?);
                    from += n;
                }
            }
            plain = Some((side, out));
        }
    }
    best.or_else(|| {
        let (side, raw) = plain?;
        paint(side, side, |x, y| {
            let i = y * side + x;
            let n = side * side;
            let a = mask
                .filter(|m| m.0 == side)
                .and_then(|m| m.1.u8(i))
                .unwrap_or(255);
            Some([*raw.get(i)?, *raw.get(n + i)?, *raw.get(2 * n + i)?, a])
        })
    })
}

fn xbm(d: &[u8]) -> Option<DynamicImage> {
    let text = String::from_utf8_lossy(d);
    let define = |name: &str| -> Option<usize> {
        text.lines().find_map(|l| {
            let mut w = l.split_whitespace();
            (w.next()? == "#define" && w.next()?.ends_with(name)).then(|| w.next()?.parse().ok())?
        })
    };
    let (width, height) = (define("width")?, define("height")?);
    let list = text.split_once('{')?.1.split('}').next()?;
    let bits: Vec<u8> = list
        .split(',')
        .filter_map(|v| {
            u8::from_str_radix(
                v.trim().trim_start_matches("0x").trim_start_matches("0X"),
                16,
            )
            .ok()
        })
        .collect();
    let line = width.div_ceil(8);
    paint(width, height, |x, y| {
        Some(grey(
            255 * (1 - (bits.get(y * line + x / 8)? >> (x % 8) & 1)),
        ))
    })
}

fn named(colour: &str) -> Option<[u8; 4]> {
    if colour.eq_ignore_ascii_case("none") {
        return Some([0; 4]);
    }
    if let Some(hex) = colour.strip_prefix('#') {
        let n = hex.len() / 3;
        let get = |i: usize| {
            let v = u32::from_str_radix(hex.get(i * n..i * n + n)?, 16).ok()?;
            Some(match n {
                1 => v * 17,
                2 => v,
                _ => v >> (4 * (n - 2)),
            } as u8)
        };
        return Some([get(0)?, get(1)?, get(2)?, 255]);
    }
    let lower = colour.to_ascii_lowercase();
    if let Some(v) = lower.strip_prefix("gray").or(lower.strip_prefix("grey")) {
        if let Ok(v) = v.parse::<u32>() {
            return Some(grey((v.min(100) * 255 / 100) as u8));
        }
    }
    Some(match lower.as_str() {
        "white" => grey(255),
        "red" => [255, 0, 0, 255],
        "green" => [0, 255, 0, 255],
        "blue" => [0, 0, 255, 255],
        "yellow" => [255, 255, 0, 255],
        "cyan" => [0, 255, 255, 255],
        "magenta" => [255, 0, 255, 255],
        "gray" | "grey" => grey(190),
        "orange" => [255, 165, 0, 255],
        "brown" => [165, 42, 42, 255],
        "navy" => [0, 0, 128, 255],
        _ => grey(0),
    })
}

fn xpm(d: &[u8]) -> Option<DynamicImage> {
    let text = String::from_utf8_lossy(d);
    let mut lines = text.split('"').skip(1).step_by(2);
    let head: Vec<usize> = lines
        .next()?
        .split_whitespace()
        .map_while(|v| v.parse().ok())
        .collect();
    let [width, height, colours, each, ..] = head[..] else {
        return None;
    };
    canvas_fits(width, height)?;
    let mut table = std::collections::HashMap::new();
    for _ in 0..colours {
        let line = lines.next()?;
        let key = line.get(..each)?;
        let words: Vec<&str> = line[each..].split_whitespace().collect();
        let value = words
            .windows(2)
            .find(|w| w[0] == "c")
            .or(words.windows(2).next())?[1];
        table.insert(key, named(value)?);
    }
    let rows: Vec<&str> = lines.take(height).collect();
    paint(width, height, |x, y| {
        table
            .get(rows.get(y)?.get(x * each..x * each + each)?)
            .copied()
    })
}

fn xwd(d: &[u8]) -> Option<DynamicImage> {
    let big = d.be32(4)? == 7;
    let long = |i: usize| d.n32(i * 4, big).map(|v| v as usize);
    if long(1)? != 7 {
        return None;
    }
    let (width, height) = (long(4)?, long(5)?);
    let msb = long(7)? == 1;
    let (bits, line, colours) = (long(11)?, long(12)?, long(19)?);
    let masks = [long(14)? as u32, long(15)? as u32, long(16)? as u32];
    let start = long(0)?.checked_add(colours.checked_mul(12)?)?;
    if bits < 8 {
        return None;
    }
    let step = bits / 8;
    paint(width, height, |x, y| {
        let p = d.part(start + y * line + x * step, step)?;
        if bits == 8 {
            let c = long(0)? + usize::from(p[0]) * 12;
            return Some(if usize::from(p[0]) < colours {
                let part = |i: usize| d.n16(c + 4 + i * 2, big).map(|v| (v >> 8) as u8);
                [part(0)?, part(1)?, part(2)?, 255]
            } else {
                grey(p[0])
            });
        }
        let join = |v: u32, &b: &u8| v << 8 | u32::from(b);
        let v = if msb {
            p.iter().fold(0, join)
        } else {
            p.iter().rev().fold(0, join)
        };
        let part = |m: u32| {
            if m == 0 {
                return 0;
            }
            let top = u64::from(m >> m.trailing_zeros());
            (u64::from((v & m) >> m.trailing_zeros()) * 255 / top) as u8
        };
        Some([part(masks[0]), part(masks[1]), part(masks[2]), 255])
    })
}

fn pfm(d: &[u8]) -> Option<DynamicImage> {
    let mut at = 0;
    let mut word = || {
        while d.u8(at)?.is_ascii_whitespace() {
            at += 1;
        }
        let from = at;
        while !d.u8(at)?.is_ascii_whitespace() {
            at += 1;
        }
        std::str::from_utf8(&d[from..at]).ok()
    };
    let channels = match word()? {
        "PF" => 3,
        "Pf" => 1,
        _ => return None,
    };
    let (width, height): (usize, usize) = (word()?.parse().ok()?, word()?.parse().ok()?);
    let big = word()?.parse::<f32>().ok()? > 0.0;
    let start = at + 1;
    canvas_fits(width, height)?;
    let mut out = image::Rgb32FImage::new(width as u32, height as u32);
    d.part(start, room(width, height, channels * 4)?)?;
    for (x, y, p) in out.enumerate_pixels_mut() {
        let i = start + ((height - 1 - y as usize) * width + x as usize) * channels * 4;
        for c in 0..3 {
            p[c] = f32::from_bits(d.n32(i + c.min(channels - 1) * 4, big)?);
        }
    }
    Some(DynamicImage::ImageRgb32F(out))
}

/// Kodak Cineon and its successor DPX, in their usual ten bits, or 8 or 16.
fn film(d: &[u8]) -> Option<DynamicImage> {
    let cineon = matches!(d.be32(0)?, 0x802a_5fd7 | 0xd75f_2a80);
    let big = matches!(d.be32(0)?, 0x802a_5fd7 | 0x5344_5058);
    if !cineon && !matches!(d.be32(0)?, 0x5344_5058 | 0x5850_4453) {
        return None;
    }
    let long = |at: usize| d.n32(at, big).map(|v| v as usize);
    let start = long(4)?;
    let (width, height, kind, bits, packing, log) = if cineon {
        (long(200)?, long(204)?, 50, d.u8(198)?, 5, true)
    } else {
        let log = matches!(d.u8(801)?, 3 | 1);
        (
            long(772)?,
            long(776)?,
            d.u8(800)?,
            d.u8(803)?,
            d.n16(804, big)?,
            log,
        )
    };
    let channels = match kind {
        50 => 3,
        51 => 4,
        6 => 1,
        _ => return None,
    };
    // Film records density: straight to the screen it looks washed out.
    let show = |v: f32| {
        let v = if log {
            let light = 10f32.powf((v * 1023.0 - 685.0) * 0.002 / 0.6);
            let black = 10f32.powf((95.0 - 685.0) * 0.002 / 0.6);
            ((light - black) / (1.0 - black))
                .clamp(0.0, 1.0)
                .powf(1.0 / 2.2)
        } else {
            v
        };
        (v * 255.0 + 0.5) as u8
    };
    let table: Vec<u8> = (0..1024).map(|v| show(v as f32 / 1023.0)).collect();
    let line = match bits {
        8 => (width.checked_mul(channels)? + 3) & !3,
        10 => width.checked_mul(channels)?.div_ceil(3) * 4,
        16 => (width.checked_mul(channels * 2)? + 3) & !3,
        _ => return None,
    };
    paint(width, height, |x, y| {
        let row = start + y * line;
        let get = |c: usize| {
            let i = x * channels + c;
            Some(match bits {
                8 => table[usize::from(d.u8(row + i)?) * 1023 / 255],
                16 => table[usize::from(d.n16(row + i * 2, big)?) >> 6],
                _ => {
                    let word = d.n32(row + i / 3 * 4, big)?;
                    let pad = if packing == 2 { 0 } else { 2 };
                    table[(word >> (20 - 10 * (i % 3) + pad)) as usize & 1023]
                }
            })
        };
        Some(match channels {
            1 => grey(get(0)?),
            _ => [get(0)?, get(1)?, get(2)?, 255],
        })
    })
}

/// Greys from numbers of any range, the brightest and darkest few cut off.
fn stretched(values: &[f32], width: usize, height: usize, flip: bool) -> Option<DynamicImage> {
    let step = (values.len() / 100_000).max(1);
    let mut sample: Vec<f32> = values
        .iter()
        .step_by(step)
        .copied()
        .filter(|v| v.is_finite())
        .collect();
    if sample.is_empty() {
        return None;
    }
    sample.sort_unstable_by(f32::total_cmp);
    let cut = sample.len() / 200;
    let (low, high) = (sample[cut], sample[sample.len() - 1 - cut]);
    let range = if high > low { high - low } else { 1.0 };
    paint(width, height, |x, y| {
        let y = if flip { height - 1 - y } else { y };
        let level = |plane: usize| {
            let v = values.get(plane * width * height + y * width + x)?;
            Some(((v - low) / range * 255.0).clamp(0.0, 255.0) as u8)
        };
        // Three planes, one after another, are red, green and blue.
        if values.len() / width / height >= 3 {
            return Some([level(0)?, level(1)?, level(2)?, 255]);
        }
        Some(grey(level(0)?))
    })
}

fn fits(d: &[u8]) -> Option<DynamicImage> {
    if !d.starts_with(b"SIMPLE") {
        return None;
    }
    let mut at = 0;
    // The first part that holds a picture.
    for _ in 0..64 {
        let mut head = std::collections::HashMap::new();
        loop {
            let card = d.part(at, 80)?;
            at += 80;
            if card.starts_with(b"END ") {
                break;
            }
            let text = String::from_utf8_lossy(card).into_owned();
            if text.get(8..9) == Some("=") {
                let value = text.get(9..)?.split('/').next()?.trim().to_string();
                head.insert(text[..8].trim().to_string(), value);
            }
        }
        at = at.next_multiple_of(2880);
        let get = |k: &str| head.get(k).and_then(|v| v.parse::<f64>().ok());
        let bits = get("BITPIX")? as i64;
        let axes = get("NAXIS")? as usize;
        let sizes: Vec<usize> = (1..=axes.min(9))
            .filter_map(|i| Some(get(&format!("NAXIS{i}"))? as usize))
            .collect();
        let step = (bits.unsigned_abs() / 8) as usize;
        let mut count = usize::from(axes > 0);
        for s in &sizes {
            count = count.checked_mul(*s)?;
        }
        if axes >= 2 && !head.get("XTENSION").is_some_and(|x| x.contains("TABLE")) {
            let (width, height) = (sizes[0], *sizes.get(1)?);
            canvas_fits(width, height)?;
            let planes = if sizes.get(2) == Some(&3) { 3 } else { 1 };
            d.part(at, room(width, height, step)?.checked_mul(planes)?)?;
            let (zero, scale) = (get("BZERO").unwrap_or(0.0), get("BSCALE").unwrap_or(1.0));
            let values: Option<Vec<f32>> = (0..width * height * planes)
                .map(|i| {
                    let i = at + i * step;
                    let v = match bits {
                        8 => d.u8(i)?.into(),
                        16 => (d.be16(i)? as i16).into(),
                        32 => (d.be32(i)? as i32).into(),
                        -32 => f32::from_bits(d.be32(i)?).into(),
                        -64 => f64::from_bits(d.be64(i)?),
                        _ => return None,
                    };
                    Some((v * scale + zero) as f32)
                })
                .collect();
            return stretched(&values?, width, height, true);
        }
        at = at
            .checked_add(count.checked_mul(step)?)?
            .next_multiple_of(2880);
    }
    None
}

fn dicom(d: &[u8]) -> Option<DynamicImage> {
    let mut at = if d.part(128, 4)? == b"DICM" { 132 } else { 0 };
    let mut syntax = String::new();
    let (mut rows, mut columns, mut samples, mut bits, mut signed) =
        (0usize, 0usize, 1usize, 16usize, false);
    let (mut slope, mut offset, mut inverted, mut planar) = (1.0f32, 0.0f32, false, false);
    let mut window: Option<(f32, f32)> = None;
    let mut centre = None;
    loop {
        let (group, element) = (d.le16(at)?, d.le16(at + 2)?);
        at += 4;
        // The opening part always names its types; the rest may leave them out.
        let explicit = group == 2 || syntax != "1.2.840.10008.1.2";
        let size;
        let kind = d.part(at, 2)?;
        if group == 0xfffe || !explicit || !kind.iter().all(u8::is_ascii_uppercase) {
            size = d.le32(at)?;
            at += 4;
        } else if matches!(
            kind,
            b"OB" | b"OW" | b"OF" | b"SQ" | b"UT" | b"UN" | b"OD" | b"UC" | b"UR" | b"OL"
        ) {
            size = d.le32(at + 4)?;
            at += 8;
        } else {
            size = d.le16(at + 2)?.into();
            at += 4;
        }
        if (group, element) == (0x7fe0, 0x10) {
            if size == u32::MAX {
                // Packed frames: an index, then the pieces of the first one.
                at += 8 + d.le32(at + 4)? as usize;
                let size = d.le32(at + 4)? as usize;
                let frame = d.part(at + 8, size)?;
                if syntax == "1.2.840.10008.1.2.5" {
                    let raw = dicom_rle(frame, room(columns, rows, samples)?, bits / 8)?;
                    if samples == 3 && bits == 8 {
                        let n = rows * columns;
                        return paint(columns, rows, |x, y| {
                            let i = y * columns + x;
                            Some([*raw.get(i)?, *raw.get(n + i)?, *raw.get(2 * n + i)?, 255])
                        });
                    }
                    let values: Vec<f32> = raw
                        .chunks_exact(bits / 8)
                        .map(|c| match (c, signed) {
                            ([v], _) => (*v).into(),
                            ([a, b, ..], true) => i16::from_be_bytes([*a, *b]).into(),
                            ([a, b, ..], _) => u16::from_be_bytes([*a, *b]).into(),
                            _ => 0.0,
                        } * if inverted { -1.0 } else { 1.0 })
                        .collect();
                    return stretched(&values, columns, rows, false);
                }
                // Greys of more than eight bits use only part of their range.
                if samples == 1 && frame.starts_with(b"\xff\x4f") {
                    return grey_jpeg2000(frame, if inverted { -1.0 } else { 1.0 });
                }
                return library(frame).or_else(|| jpeg2000(frame));
            }
            break;
        }
        // Groups of unknown length are walked through item by item.
        if size == u32::MAX || group == 0xfffe {
            continue;
        }
        let value = d.part(at, size as usize)?;
        at += size as usize;
        let text = || {
            String::from_utf8_lossy(value)
                .trim_matches(['\0', ' '])
                .to_string()
        };
        let number = || {
            text()
                .split('\\')
                .next()
                .and_then(|v| v.trim().parse::<f32>().ok())
        };
        let short = || value.le16(0).map(usize::from);
        match (group, element) {
            (2, 0x10) => syntax = text(),
            (0x28, 2) => samples = short()?,
            (0x28, 4) => inverted = text() == "MONOCHROME1",
            (0x28, 6) => planar = short()? == 1,
            (0x28, 0x10) => rows = short()?,
            (0x28, 0x11) => columns = short()?,
            (0x28, 0x100) => bits = short()?,
            (0x28, 0x103) => signed = short()? == 1,
            (0x28, 0x1050) => centre = number(),
            (0x28, 0x1051) => window = centre.zip(number()),
            (0x28, 0x1052) => offset = number().unwrap_or(0.0),
            (0x28, 0x1053) => slope = number().unwrap_or(1.0),
            _ => {}
        }
    }
    if syntax == "1.2.840.10008.1.2.2" || !matches!(bits, 8 | 16) {
        return None;
    }
    let count = room(columns, rows, samples)?;
    d.part(at, count.checked_mul(bits / 8)?)?;
    if samples == 3 && bits == 8 {
        return paint(columns, rows, |x, y| {
            let i = y * columns + x;
            let get = |c: usize| {
                d.u8(at
                    + if planar {
                        c * rows * columns + i
                    } else {
                        i * 3 + c
                    })
            };
            Some([get(0)?, get(1)?, get(2)?, 255])
        });
    }
    let values: Option<Vec<f32>> = (0..rows * columns)
        .map(|i| {
            let v = match (bits, signed) {
                (8, _) => d.u8(at + i)?.into(),
                (_, true) => (d.le16(at + i * 2)? as i16).into(),
                _ => d.le16(at + i * 2)?.into(),
            };
            let v: f32 = v;
            let v = v * slope + offset;
            Some(
                match window {
                    Some((c, w)) => ((v - c) / w.max(1.0) + 0.5).clamp(0.0, 1.0),
                    None => v,
                } * if inverted { -1.0 } else { 1.0 },
            )
        })
        .collect();
    let values = values?;
    if window.is_some() {
        return paint(columns, rows, |x, y| {
            let v = values[y * columns + x];
            Some(grey(((if inverted { 1.0 + v } else { v }) * 255.0) as u8))
        });
    }
    stretched(&values, columns, rows, false)
}

/// Runs of each byte of the values apart, the high ones first.
fn dicom_rle(d: &[u8], count: usize, step: usize) -> Option<Vec<u8>> {
    let parts = d.le32(0)? as usize;
    if parts > 15 || step == 0 {
        return None;
    }
    let mut out = vec![0; count.checked_mul(step)?];
    for part in 0..parts {
        let start = d.le32(4 + part * 4)? as usize;
        let row = packbits(d.get(start..)?, count);
        for (i, v) in row.into_iter().take(count).enumerate() {
            *out.get_mut(i * step + part)? = v;
        }
    }
    Some(out)
}

fn grey_jpeg2000(d: &[u8], sign: f32) -> Option<DynamicImage> {
    use hayro_jpeg2000::{DecodeSettings, DecoderContext, Image};
    let picture = Image::new(d, &DecodeSettings::default()).ok()?;
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    canvas_fits(width, height)?;
    let mut context = DecoderContext::default();
    let decoded = picture.decode(&mut context).ok()?;
    let values: Vec<f32> = decoded
        .components()
        .first()?
        .samples()
        .iter()
        .map(|v| v * sign)
        .collect();
    stretched(&values, width, height, false)
}

fn miff(d: &[u8]) -> Option<DynamicImage> {
    let end = memchr::memmem::find(d.get(..65536.min(d.len()))?, b":\x1a")?;
    let head = String::from_utf8_lossy(&d[..end]).into_owned();
    let get = |k: &str| {
        head.split_whitespace().find_map(|w| {
            let (name, v) = w.split_once('=')?;
            name.eq_ignore_ascii_case(k).then(|| v.to_string())
        })
    };
    let (width, height): (usize, usize) =
        (get("columns")?.parse().ok()?, get("rows")?.parse().ok()?);
    let step = get("depth")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(8)
        / 8;
    if get("class").is_some_and(|c| c.starts_with("Pseudo")) || !matches!(step, 1 | 2) {
        return None;
    }
    let packed = &d[end + 2..];
    let alpha = get("alpha-trait").is_some_and(|v| v != "Undefined")
        || get("matte").is_some_and(|v| v == "True");
    let channels = match get("type").or(get("colorspace")) {
        Some(t) if t.starts_with("Gray") || t == "Bilevel" => 1,
        _ => 3,
    } + usize::from(alpha);
    if get("compression").is_some_and(|c| c != "None" && c != "Undefined") {
        return None;
    }
    paint(width, height, |x, y| {
        let i = (y * width + x) * channels * step;
        let g = |c: usize| packed.u8(i + c * step);
        Some(match channels {
            1 => grey(g(0)?),
            2 => [g(0)?, g(0)?, g(0)?, g(1)?],
            3 => [g(0)?, g(1)?, g(2)?, 255],
            _ => [g(0)?, g(1)?, g(2)?, g(3)?],
        })
    })
}

/// The first picture of a multiple-image PNG, given a PNG's own beginning.
fn mng(d: &[u8]) -> Option<DynamicImage> {
    if d.part(1, 3)? != b"MNG" {
        return None;
    }
    let from = memchr::memmem::find(d, b"IHDR")?.checked_sub(4)?;
    let end = memchr::memmem::find(&d[from..], b"IEND")? + from + 8;
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(d.get(from..end)?);
    library(&png)
}

/// Amiga pictures: bits of each pixel spread over planes.
fn ilbm(d: &[u8]) -> Option<DynamicImage> {
    if !d.starts_with(b"FORM") {
        return None;
    }
    let chunky = d.part(8, 4)? == b"PBM ";
    let (mut head, mut map, mut body, mut mode) = (None, None, None, 0);
    let mut at = 12;
    while let Some(size) = d.be32(at + 4).map(|v| v as usize) {
        let chunk = d.get(at + 8..d.len().min((at + 8).checked_add(size)?))?;
        match &d[at..at + 4] {
            b"BMHD" => head = Some(chunk),
            b"CMAP" => map = Some(chunk),
            b"BODY" => body = Some(chunk),
            b"CAMG" => mode = chunk.be32(0)?,
            _ => {}
        }
        at = (at + 8 + size).next_multiple_of(2);
    }
    let (head, body) = (head?, body?);
    let (width, height) = (usize::from(head.be16(0)?), usize::from(head.be16(2)?));
    let planes = usize::from(head.u8(8)?);
    let all = planes + usize::from(head.u8(9)? == 1);
    let line = if chunky {
        width.next_multiple_of(2)
    } else {
        width.div_ceil(16) * 2
    };
    let size = room(line, height, if chunky { 1 } else { all })?;
    let raw = if head.u8(10)? == 1 {
        packbits(body, size)
    } else {
        body.to_vec()
    };
    let colour = |v: usize| match map {
        Some(m) => {
            // Half-bright pictures use each colour again, darker.
            let half = mode & 0x80 != 0 && v >= 32;
            let p = m.part(if half { v - 32 } else { v } * 3, 3)?;
            let p = if half {
                [p[0] / 2, p[1] / 2, p[2] / 2]
            } else {
                [p[0], p[1], p[2]]
            };
            Some([p[0], p[1], p[2], 255])
        }
        None => Some(grey(
            (v * 255 / ((1usize << planes.min(8)) - 1).max(1)) as u8,
        )),
    };
    let value = |x: usize, y: usize| {
        if chunky {
            return raw.get(y * line + x).map(|&v| usize::from(v));
        }
        let mut v = 0;
        for p in 0..planes.min(24) {
            v |= usize::from(raw.get((y * all + p) * line + x / 8)? >> (7 - x % 8) & 1) << p;
        }
        Some(v)
    };
    if planes == 24 {
        return paint(width, height, |x, y| {
            let v = value(x, y)?;
            Some([v as u8, (v >> 8) as u8, (v >> 16) as u8, 255])
        });
    }
    if mode & 0x800 == 0 {
        return paint(width, height, |x, y| colour(value(x, y)?));
    }
    // Hold-and-modify: each pixel may change one part of the one before.
    let mut out = canvas(width, height)?;
    let low = planes.checked_sub(2).filter(|&l| l <= 6)?;
    for y in 0..height {
        let mut now = [0, 0, 0, 255];
        for x in 0..width {
            let v = value(x, y)?;
            let part = v & ((1 << low) - 1);
            let wide = (part * 255 / ((1 << low) - 1)) as u8;
            match v >> low {
                0 => now = colour(part)?,
                1 => now[2] = wide,
                2 => now[0] = wide,
                _ => now[1] = wide,
            }
            out.put_pixel(x as u32, y as u32, Rgba(now));
        }
    }
    Some(DynamicImage::ImageRgba8(out))
}

fn packbits(d: &[u8], size: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = 0;
    while let (Some(b), true) = (d.u8(at), out.len() < size) {
        at += 1;
        match b {
            0..=127 => {
                let n = usize::from(b) + 1;
                let end = d.len().min(at + n);
                out.extend_from_slice(&d[at..end]);
                at += n;
            }
            128 => {}
            _ => {
                out.extend(std::iter::repeat_n(
                    d.u8(at).unwrap_or(0),
                    257 - usize::from(b),
                ));
                at += 1;
            }
        }
    }
    out
}

// ---- Game textures ----

#[derive(Clone, Copy, PartialEq)]
enum Texture {
    Bc1,
    Bc2,
    Bc3,
    Bc4,
    Bc5,
    Etc,
    /// Bytes to a pixel, and where red, green, blue and alpha are.
    Plain(usize, [usize; 4]),
}

fn texture(d: &[u8], width: usize, height: usize, kind: Texture) -> Option<DynamicImage> {
    let size = match kind {
        Texture::Plain(n, order) => {
            return paint(width, height, |x, y| {
                let p = d.part((y * width + x) * n, n)?;
                Some(order.map(|i| p.get(i).copied().unwrap_or(255)))
            })
        }
        Texture::Bc1 | Texture::Bc4 | Texture::Etc => 8,
        _ => 16,
    };
    let across = width.div_ceil(4);
    let mut out = canvas(width, height)?;
    d.part(0, across * height.div_ceil(4) * size)?;
    for (n, block) in d
        .chunks_exact(size)
        .take(across * height.div_ceil(4))
        .enumerate()
    {
        let tile = match kind {
            Texture::Bc1 => colours(block, true)?,
            Texture::Etc => etc1(block)?,
            Texture::Bc4 => ramp(block)?.map(grey),
            Texture::Bc5 => {
                let (r, g) = (ramp(block)?, ramp(&block[8..])?);
                std::array::from_fn(|i| {
                    let (x, y) = (f32::from(r[i]) / 127.5 - 1.0, f32::from(g[i]) / 127.5 - 1.0);
                    let z = (1.0 - x * x - y * y).max(0.0).sqrt();
                    [r[i], g[i], ((z + 1.0) * 127.5) as u8, 255]
                })
            }
            _ => {
                let mut tile = colours(&block[8..], false)?;
                let alpha = if kind == Texture::Bc3 {
                    ramp(block)?
                } else {
                    std::array::from_fn(|i| (block[i / 2] >> (i % 2 * 4) & 15) * 17)
                };
                for (p, a) in tile.iter_mut().zip(alpha) {
                    p[3] = a;
                }
                tile
            }
        };
        for (i, p) in tile.into_iter().enumerate() {
            let (x, y) = (n % across * 4 + i % 4, n / across * 4 + i / 4);
            if x < width && y < height {
                out.put_pixel(x as u32, y as u32, Rgba(p));
            }
        }
    }
    Some(DynamicImage::ImageRgba8(out))
}

fn colours(b: &[u8], cut: bool) -> Option<[[u8; 4]; 16]> {
    let (a, c) = (b.le16(0)?, b.le16(2)?);
    let wide = |v: u16| {
        let (r, g, b) = (
            u32::from(v >> 11),
            u32::from(v >> 5 & 63),
            u32::from(v & 31),
        );
        [r * 255 / 31, g * 255 / 63, b * 255 / 31]
    };
    let (p, q) = (wide(a), wide(c));
    let mix = |m: u32, n: u32| {
        let [r, g, b] = [0, 1, 2].map(|i| ((p[i] * m + q[i] * n) / (m + n)) as u8);
        [r, g, b, 255]
    };
    let table = if a > c || !cut {
        [mix(1, 0), mix(0, 1), mix(2, 1), mix(1, 2)]
    } else {
        [mix(1, 0), mix(0, 1), mix(1, 1), [0; 4]]
    };
    let bits = b.le32(4)?;
    Some(std::array::from_fn(|i| {
        table[(bits >> (i * 2) & 3) as usize]
    }))
}

fn ramp(b: &[u8]) -> Option<[u8; 16]> {
    let (p, q) = (u32::from(b.u8(0)?), u32::from(b.u8(1)?));
    let bits = b.le64(0)? >> 16;
    Some(std::array::from_fn(|i| {
        let n = (bits >> (i * 3) & 7) as u32;
        (match n {
            0 => p,
            1 => q,
            n if p > q => (p * (8 - n) + q * (n - 1)) / 7,
            6 => 0,
            7 => 255,
            n => (p * (6 - n) + q * (n - 1)) / 5,
        }) as u8
    }))
}

fn etc1(b: &[u8]) -> Option<[[u8; 4]; 16]> {
    const STEPS: [[i32; 2]; 8] = [
        [2, 8],
        [5, 17],
        [9, 29],
        [13, 42],
        [18, 60],
        [24, 80],
        [33, 106],
        [47, 183],
    ];
    let head = b.u8(3)?;
    let base = |second: bool| -> [i32; 3] {
        [0, 1, 2].map(|i| {
            let v = i32::from(b[i]);
            if head & 2 == 0 {
                (if second { v & 15 } else { v >> 4 }) * 17
            } else {
                let change = (v & 7) << 29 >> 29;
                let v = (v >> 3) + if second { change } else { 0 };
                v << 3 | v >> 2
            }
        })
    };
    let bits = b.be32(4)?;
    Some(std::array::from_fn(|i| {
        let (x, y) = (i % 4, i / 4);
        let second = if head & 1 != 0 { y >= 2 } else { x >= 2 };
        let row = STEPS[usize::from(if second { head >> 2 & 7 } else { head >> 5 })];
        let n = x * 4 + y;
        let step = row[(bits >> n & 1) as usize];
        let step = if bits >> (n + 16) & 1 != 0 {
            -step
        } else {
            step
        };
        let [r, g, b] = base(second).map(|v| (v + step).clamp(0, 255) as u8);
        [r, g, b, 255]
    }))
}

fn dds(d: &[u8]) -> Option<DynamicImage> {
    if !d.starts_with(b"DDS ") {
        return None;
    }
    let (height, width) = (d.le32(12)? as usize, d.le32(16)? as usize);
    let code = d.part(84, 4)?;
    let mut start = 128;
    let kind = if d.le32(80)? & 4 != 0 {
        match code {
            b"DXT1" => Texture::Bc1,
            b"DXT2" | b"DXT3" => Texture::Bc2,
            b"DXT4" | b"DXT5" => Texture::Bc3,
            b"ATI1" | b"BC4U" => Texture::Bc4,
            b"ATI2" | b"BC5U" => Texture::Bc5,
            b"DX10" => {
                start = 148;
                match d.le32(128)? {
                    70..=72 => Texture::Bc1,
                    73..=75 => Texture::Bc2,
                    76..=78 => Texture::Bc3,
                    79..=81 => Texture::Bc4,
                    82..=84 => Texture::Bc5,
                    94 | 95 => return blocks(d.get(start..)?, width, height, Blocks::Bc6(false)),
                    96 => return blocks(d.get(start..)?, width, height, Blocks::Bc6(true)),
                    97..=99 => return blocks(d.get(start..)?, width, height, Blocks::Bc7),
                    27..=32 => Texture::Plain(4, [0, 1, 2, 3]),
                    87 | 90 | 91 => Texture::Plain(4, [2, 1, 0, 3]),
                    _ => return None,
                }
            }
            _ => return None,
        }
    } else {
        let step = d.le32(88)? as usize / 8;
        let place = |at: usize| Some(d.le32(at)?.trailing_zeros() as usize / 8);
        let alpha = if d.le32(80)? & 1 != 0 { place(104)? } else { 9 };
        if !matches!(step, 1 | 3 | 4) {
            return None;
        }
        if step == 1 {
            Texture::Plain(1, [0, 0, 0, 9])
        } else {
            Texture::Plain(step, [place(92)?, place(96)?, place(100)?, alpha])
        }
    };
    texture(d.get(start..)?, width, height, kind)
}

/// Newer ways of packing, by the number that each kind of file has for them.
#[derive(Clone, Copy)]
enum Blocks {
    Bc6(bool),
    Bc7,
    Etc2,
    Etc2Hole,
    Etc2Clear,
    Pvr(bool),
    Astc(usize, usize),
}

const ASTC_SIZES: [(usize, usize); 14] = [
    (4, 4),
    (5, 4),
    (5, 5),
    (6, 5),
    (6, 6),
    (8, 5),
    (8, 6),
    (8, 8),
    (10, 5),
    (10, 6),
    (10, 8),
    (10, 10),
    (12, 10),
    (12, 12),
];

fn blocks(d: &[u8], width: usize, height: usize, kind: Blocks) -> Option<DynamicImage> {
    use texture2ddecoder as t;

    canvas_fits(width, height)?;
    // Not worth making room for unless the file is long enough.
    let least = match kind {
        Blocks::Astc(w, h) => width.div_ceil(w) * height.div_ceil(h) * 16,
        _ => width * height / 4,
    };
    if d.len() < least {
        return None;
    }
    let mut out = vec![0u32; width * height];
    match kind {
        Blocks::Bc6(signed) => t::decode_bc6(d, width, height, &mut out, signed),
        Blocks::Bc7 => t::decode_bc7(d, width, height, &mut out),
        Blocks::Etc2 => t::decode_etc2_rgb(d, width, height, &mut out),
        Blocks::Etc2Hole => t::decode_etc2_rgba1(d, width, height, &mut out),
        Blocks::Etc2Clear => t::decode_etc2_rgba8(d, width, height, &mut out),
        Blocks::Pvr(two) => {
            // Its blocks lean on their neighbours, in an order that needs this.
            let fits = |v: usize| v.is_power_of_two() && v >= 8;
            if !fits(width) || !fits(height) {
                return None;
            }
            t::decode_pvrtc(d, width, height, &mut out, two)
        }
        Blocks::Astc(w, h) => t::decode_astc(d, width, height, w, h, &mut out),
    }
    .ok()?;
    paint(width, height, |x, y| {
        let [b, g, r, a] = out[y * width + x].to_le_bytes();
        Some([r, g, b, a])
    })
}

fn astc(d: &[u8]) -> Option<DynamicImage> {
    if d.part(0, 4)? != [0x13, 0xab, 0xa1, 0x5c] || d.u8(6)? != 1 {
        return None;
    }
    let block = (usize::from(d.u8(4)?), usize::from(d.u8(5)?));
    let size = |at: usize| Some(usize::from(d.le16(at)?) | usize::from(d.u8(at + 2)?) << 16);
    ASTC_SIZES.contains(&block).then_some(())?;
    blocks(
        d.get(16..)?,
        size(7)?,
        size(10)?,
        Blocks::Astc(block.0, block.1),
    )
}

fn pvr(d: &[u8]) -> Option<DynamicImage> {
    // The older kind of header says its own size first.
    if d.le32(0)? == 52 && d.part(44, 4)? == b"PVR!" {
        let (height, width) = (d.le32(4)? as usize, d.le32(8)? as usize);
        let body = d.get(52..)?;
        return match d.u8(16)? {
            0x0c | 0x18 => blocks(body, width, height, Blocks::Pvr(true)),
            0x0d | 0x19 => blocks(body, width, height, Blocks::Pvr(false)),
            0x05 | 0x12 => texture(body, width, height, Texture::Plain(4, [0, 1, 2, 3])),
            0x1a => texture(body, width, height, Texture::Plain(4, [2, 1, 0, 3])),
            0x15 => texture(body, width, height, Texture::Plain(3, [0, 1, 2, 9])),
            0x20 => texture(body, width, height, Texture::Bc1),
            0x22 => texture(body, width, height, Texture::Bc2),
            0x24 => texture(body, width, height, Texture::Bc3),
            0x36 => texture(body, width, height, Texture::Etc),
            _ => None,
        };
    }
    if d.part(0, 4)? != b"PVR\x03" {
        return None;
    }
    let (height, width) = (d.le32(24)? as usize, d.le32(28)? as usize);
    let body = d.get(52usize.checked_add(d.le32(48)? as usize)?..)?;
    if d.le32(12)? != 0 {
        // The names of its parts, and then the bits in each.
        let names = d.part(8, 4)?;
        let place = |c: u8| names.iter().position(|&n| n == c);
        let step = names.iter().filter(|&&n| n != 0).count();
        if d.part(12, 4)?.iter().take(step).any(|&b| b != 8) {
            return None;
        }
        let kind = match (place(b'r'), place(b'g'), place(b'b')) {
            (Some(r), Some(g), Some(b)) => [r, g, b, place(b'a').unwrap_or(9)],
            _ => [0, 0, 0, 9],
        };
        return texture(body, width, height, Texture::Plain(step, kind));
    }
    match d.le32(8)? {
        n @ 0..=3 => blocks(body, width, height, Blocks::Pvr(n < 2)),
        6 => texture(body, width, height, Texture::Etc),
        7 => texture(body, width, height, Texture::Bc1),
        8 | 9 => texture(body, width, height, Texture::Bc2),
        10 | 11 => texture(body, width, height, Texture::Bc3),
        12 => texture(body, width, height, Texture::Bc4),
        13 => texture(body, width, height, Texture::Bc5),
        14 => blocks(body, width, height, Blocks::Bc6(false)),
        15 => blocks(body, width, height, Blocks::Bc7),
        22 => blocks(body, width, height, Blocks::Etc2),
        23 => blocks(body, width, height, Blocks::Etc2Clear),
        24 => blocks(body, width, height, Blocks::Etc2Hole),
        n @ 27..=40 => {
            let (w, h) = ASTC_SIZES[n as usize - 27];
            blocks(body, width, height, Blocks::Astc(w, h))
        }
        _ => None,
    }
}

/// JPEG XR, which Windows uses for screenshots with a wide range of light.
fn jxr(d: &[u8]) -> Option<DynamicImage> {
    use jxr::{ChannelLayout as Layout, ColorFormat, DecodedSamples as Samples, PixelFormat as P};

    let view = jxr::JxrView::parse(d).ok()?;
    let info = view.info();
    let (width, height) = (info.width, info.height);
    canvas_fits(width as usize, height as usize)?;
    let clear = info.alpha.is_some();
    let layouts: &[Layout] = match info.primary.color_format {
        ColorFormat::Luma => &[Layout::LumaAlpha, Layout::Luma],
        ColorFormat::Cmyk | ColorFormat::CmykDirect | ColorFormat::YuvK => {
            &[Layout::Cmyka, Layout::Cmyk]
        }
        _ => &[
            Layout::Rgba,
            Layout::Bgra,
            Layout::Rgb,
            Layout::Bgr,
            Layout::Rgbx,
            Layout::Bgrx,
        ],
    };
    let mut kinds: Vec<P> = Vec::new();
    for &l in layouts.iter().filter(|l| l.has_alpha() == clear) {
        kinds.extend([
            P::U8(l),
            P::U16(l),
            P::F16(l),
            P::F32(l),
            P::I16(l),
            P::I32(l),
        ]);
        kinds.push(P::BitPacked(l));
    }
    kinds.extend([P::Rgb555, P::Rgb565, P::Rgb101010, P::Rgbe]);
    // Only the kind that the file holds is accepted, and the rest cost nothing.
    let mut decoder = view.decoder();
    let picture = kinds
        .into_iter()
        .find_map(|kind| decoder.decode_oriented(&jxr::DecodeRequest::new(kind)).ok())?;
    let area = picture.decoded_region;
    let (width, height) = (area.w, area.h);
    let layout = picture.format.channel_layout();
    let steps = layout.map_or(1, |l| usize::from(l.channel_count()));
    let count = width as usize * height as usize;
    // Everything to parts of one, then to order.
    type Get<'a> = Box<dyn Fn(usize) -> f32 + 'a>;
    let mut linear = false;
    let get: Get = match &picture.samples {
        Samples::U8(v) => Box::new(|i| f32::from(v[i]) / 255.0),
        Samples::U16(v) => Box::new(|i| f32::from(v[i]) / 65535.0),
        Samples::I16(v) => {
            linear = true;
            Box::new(|i| f32::from(v[i]) / 8192.0)
        }
        Samples::I32(v) => {
            linear = true;
            Box::new(|i| v[i] as f32 / 16_777_216.0)
        }
        Samples::F16(v) => {
            linear = true;
            Box::new(|i| crate::packed::half(v[i]) as f32)
        }
        Samples::F32(v) => {
            linear = true;
            Box::new(|i| v[i])
        }
        Samples::BitPacked(v) => {
            let line = (width as usize).div_ceil(8);
            let wide = width as usize;
            Box::new(move |i| {
                f32::from(v[i / wide * line + i % wide / 8] >> (7 - i % wide % 8) & 1)
            })
        }
        Samples::Rgb555(_) | Samples::Rgb565(_) | Samples::Rgb101010(_) | Samples::Rgbe(_) => {
            Box::new(|_| 0.0)
        }
    };
    let words = |i: usize| -> Option<[f32; 4]> {
        let part = |v: u32, by: u32, bits: u32| {
            let most = (1 << bits) - 1;
            (v >> by & most) as f32 / most as f32
        };
        Some(match &picture.samples {
            Samples::Rgb555(v) => {
                let v = v[i].into();
                [part(v, 10, 5), part(v, 5, 5), part(v, 0, 5), 1.0]
            }
            Samples::Rgb565(v) => {
                let v = v[i].into();
                [part(v, 11, 5), part(v, 5, 6), part(v, 0, 5), 1.0]
            }
            Samples::Rgb101010(v) => [
                part(v[i], 20, 10),
                part(v[i], 10, 10),
                part(v[i], 0, 10),
                1.0,
            ],
            Samples::Rgbe(v) => {
                let [r, g, b, e] = v[i].to_le_bytes();
                let by = (f32::from(e) - 136.0).exp2();
                [f32::from(r) * by, f32::from(g) * by, f32::from(b) * by, 1.0]
            }
            _ => return None,
        })
    };
    linear |= matches!(picture.samples, Samples::Rgbe(_));
    let mut out: Vec<f32> = Vec::with_capacity(count * 4);
    for i in 0..count {
        let c = |n: usize| get(i * steps + n);
        out.extend(match layout {
            None => words(i)?,
            Some(Layout::Luma) => [c(0), c(0), c(0), 1.0],
            Some(Layout::LumaAlpha) => [c(0), c(0), c(0), c(1)],
            Some(Layout::Bgr | Layout::Bgrx) => [c(2), c(1), c(0), 1.0],
            Some(Layout::Bgra) => [c(2), c(1), c(0), c(3)],
            Some(Layout::Rgba) => [c(0), c(1), c(2), c(3)],
            Some(Layout::Cmyk | Layout::Cmyka) => {
                let k = 1.0 - c(3);
                let alpha = if steps == 5 { c(4) } else { 1.0 };
                [(1.0 - c(0)) * k, (1.0 - c(1)) * k, (1.0 - c(2)) * k, alpha]
            }
            _ => [c(0), c(1), c(2), 1.0],
        });
    }
    if linear {
        soften(&mut out);
        return image::Rgba32FImage::from_raw(width, height, out).map(DynamicImage::ImageRgba32F);
    }
    let out = out.into_iter().map(|v| (v * 255.0).round() as u8).collect();
    image::RgbaImage::from_raw(width, height, out).map(DynamicImage::ImageRgba8)
}

/// Brings light brighter than white back into range, rather than cutting it
/// off, going by the brightest thing that is more than a few dots.
fn soften(pixels: &mut [f32]) {
    let bright = |p: &[f32]| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
    let mut all: Vec<f32> = pixels
        .chunks_exact(4)
        .step_by(7)
        .map(bright)
        .filter(|v| v.is_finite())
        .collect();
    if all.is_empty() {
        return;
    }
    let at = (all.len() - 1) * 999 / 1000;
    let most = *all.select_nth_unstable_by(at, f32::total_cmp).1;
    if most <= 1.05 {
        return;
    }
    for p in pixels.chunks_exact_mut(4) {
        let l = bright(p).max(0.0);
        let by = (1.0 + l / (most * most)) / (1.0 + l);
        p[..3].iter_mut().for_each(|c| *c *= by);
    }
}

/// Palm's own bitmaps.
fn palm(d: &[u8]) -> Option<DynamicImage> {
    let (width, height) = (usize::from(d.be16(0)?), usize::from(d.be16(2)?));
    let line = usize::from(d.be16(4)?);
    let flags = d.be16(6)?;
    let bits = usize::from(d.u8(8)?.max(1));
    let hole = (flags & 0x2000 != 0).then_some(d.u8(12)?);
    room(line, height, 1)?;
    let mut at = 16;
    let mut colours: Vec<[u8; 3]> = Vec::new();
    if flags & 0x4000 != 0 {
        let count = usize::from(d.be16(at)?);
        colours = vec![[0; 3]; 256];
        for c in d.part(at + 2, count * 4)?.chunks_exact(4) {
            colours[usize::from(c[0])] = [c[1], c[2], c[3]];
        }
        at += 2 + count * 4;
    } else if bits == 8 {
        // Steps of green, then blue, then red, all from light to dark.
        let step = |v: usize| 255 - v as u8 * 51;
        for i in 0..216 {
            let half = i / 108;
            let (b, r) = (i / 18 % 6, i / 6 % 3 + half * 3);
            colours.push([step(b), step(i % 6), step(r)]);
        }
        colours.resize(256, [0; 3]);
    } else if bits < 8 {
        let most = (1u32 << bits) - 1;
        colours = (0..=most)
            .map(|v| [255 - (v * 255 / most) as u8; 3])
            .collect();
    } else if bits == 16 {
        at += 8;
    }
    let mut data: Vec<u8> = Vec::new();
    if flags & 0x8000 != 0 {
        let how = d.u8(13)?;
        at += if flags & 0x1000 != 0 { 4 } else { 2 };
        let want = line * height;
        while data.len() < want {
            let n = d.u8(at)?;
            at += 1;
            match how {
                0 => {
                    // Each bit says whether a byte differs from the one above.
                    for i in 0..8 {
                        let x = data.len() % line;
                        if n >> (7 - i) & 1 == 1 {
                            data.push(d.u8(at)?);
                            at += 1;
                        } else {
                            data.push(data.len().checked_sub(line).map_or(0, |i| data[i]));
                        }
                        if x + 1 == line {
                            break;
                        }
                    }
                }
                1 => {
                    data.resize(data.len() + usize::from(n).max(1), d.u8(at)?);
                    at += 1;
                }
                2 if n < 128 => {
                    data.extend_from_slice(d.part(at, usize::from(n) + 1)?);
                    at += usize::from(n) + 1;
                }
                2 if n > 128 => {
                    data.resize(data.len() + 257 - usize::from(n), d.u8(at)?);
                    at += 1;
                }
                2 => {}
                _ => return None,
            }
        }
    } else {
        data.extend_from_slice(d.get(at..)?);
    }
    paint(width, height, |x, y| {
        if bits == 16 {
            let v = data.be16(y * line + x * 2)?;
            let part = |by: u16, most: u16| ((v >> by & most) * 255 / most) as u8;
            return Some([
                part(11, 31),
                ((v >> 5 & 63) as u32 * 255 / 63) as u8,
                part(0, 31),
                255,
            ]);
        }
        let v = data.u8(y * line + x * bits / 8)? >> (8 - bits - x * bits % 8);
        let v = (u32::from(v) & ((1 << bits) - 1)) as u8;
        if hole == Some(v) {
            return Some([0; 4]);
        }
        let c = colours.get(usize::from(v))?;
        Some([c[0], c[1], c[2], 255])
    })
}

fn ktx(d: &[u8]) -> Option<DynamicImage> {
    let second = d.part(1, 6)? == b"KTX 20";
    if second {
        let number = d.le32(12)?;
        let newer = match number {
            143 => Some(Blocks::Bc6(false)),
            144 => Some(Blocks::Bc6(true)),
            145 | 146 => Some(Blocks::Bc7),
            147 | 148 => Some(Blocks::Etc2),
            149 | 150 => Some(Blocks::Etc2Hole),
            151 | 152 => Some(Blocks::Etc2Clear),
            157..=184 => {
                let (w, h) = ASTC_SIZES[(number as usize - 157) / 2];
                Some(Blocks::Astc(w, h))
            }
            _ => None,
        };
        let kind = match number {
            _ if newer.is_some() => Texture::Bc1,
            9 | 15 => Texture::Plain(1, [0, 0, 0, 9]),
            23 | 29 => Texture::Plain(3, [0, 1, 2, 9]),
            37 | 43 => Texture::Plain(4, [0, 1, 2, 3]),
            44 | 50 => Texture::Plain(4, [2, 1, 0, 3]),
            131..=134 => Texture::Bc1,
            135 | 136 => Texture::Bc2,
            137 | 138 => Texture::Bc3,
            139 => Texture::Bc4,
            141 => Texture::Bc5,
            _ => return None,
        };
        let (at, size) = (d.le64(80)? as usize, d.le64(88)? as usize);
        let level = d.part(at, size)?;
        let mut data = Vec::new();
        match d.le32(44)? {
            0 => data.extend_from_slice(level),
            2 => {
                ruzstd::decoding::StreamingDecoder::new(level)
                    .ok()?
                    .take(1 << 30)
                    .read_to_end(&mut data)
                    .ok()?;
            }
            _ => return None,
        }
        if let Some(kind) = newer {
            return blocks(
                &data,
                d.le32(20)? as usize,
                d.le32(24)?.max(1) as usize,
                kind,
            );
        }
        return texture(
            &data,
            d.le32(20)? as usize,
            d.le32(24)?.max(1) as usize,
            kind,
        );
    }
    let big = d.le32(12)? != 0x0403_0201;
    let long = |at: usize| d.n32(at, big);
    let start = 68usize.checked_add(long(60)? as usize)?;
    let newer = match long(28)? {
        0x8e8c | 0x8e8d => Some(Blocks::Bc7),
        0x8e8e => Some(Blocks::Bc6(true)),
        0x8e8f => Some(Blocks::Bc6(false)),
        0x9274 | 0x9275 => Some(Blocks::Etc2),
        0x9276 | 0x9277 => Some(Blocks::Etc2Hole),
        0x9278 | 0x9279 => Some(Blocks::Etc2Clear),
        0x8c01 | 0x8c03 => Some(Blocks::Pvr(true)),
        0x8c00 | 0x8c02 => Some(Blocks::Pvr(false)),
        n @ (0x93b0..=0x93bd | 0x93d0..=0x93dd) => {
            let (w, h) = ASTC_SIZES[(n & 15) as usize];
            Some(Blocks::Astc(w, h))
        }
        _ => None,
    };
    if let Some(kind) = newer {
        let (width, height) = (long(36)? as usize, long(40)?.max(1) as usize);
        return blocks(d.get(start..)?, width, height, kind);
    }
    let kind = match (long(16)?, long(28)?) {
        (_, 0x83f0 | 0x83f1 | 0x8c4c | 0x8c4d) => Texture::Bc1,
        (_, 0x83f2 | 0x8c4e) => Texture::Bc2,
        (_, 0x83f3 | 0x8c4f) => Texture::Bc3,
        (_, 0x8dbb) => Texture::Bc4,
        (_, 0x8dbd) => Texture::Bc5,
        (_, 0x8d64) => Texture::Etc,
        (0x1401, _) => match long(24)? {
            0x1907 => Texture::Plain(3, [0, 1, 2, 9]),
            0x1908 => Texture::Plain(4, [0, 1, 2, 3]),
            0x80e1 => Texture::Plain(4, [2, 1, 0, 3]),
            _ => return None,
        },
        _ => return None,
    };
    texture(
        d.get(start..)?,
        long(36)? as usize,
        long(40)?.max(1) as usize,
        kind,
    )
}

// ---- Layers ----

/// Puts `top` over `below`, neither premultiplied.
fn over(below: &mut Rgba<u8>, top: [u8; 4], opacity: f32) {
    let a = f32::from(top[3]) / 255.0 * opacity;
    let b = f32::from(below[3]) / 255.0 * (1.0 - a);
    let all = a + b;
    if all <= 0.0 {
        return;
    }
    for i in 0..3 {
        below[i] = ((f32::from(top[i]) * a + f32::from(below[i]) * b) / all + 0.5) as u8;
    }
    below[3] = (all * 255.0 + 0.5) as u8;
}

/// GIMP's own files. Layers are stacked in the plain way, whatever their mode.
fn xcf(d: &[u8]) -> Option<DynamicImage> {
    if !d.starts_with(b"gimp xcf ") {
        return None;
    }
    // "file" for the first version, then v001 and up.
    let version: u32 = d.words(9, 4)?.trim_start_matches('v').parse().unwrap_or(0);
    let wide = version >= 11;
    let long = |at: usize| d.be32(at).map(|v| v as usize);
    let pointer = |at: usize| {
        if wide {
            d.be64(at).map(|v| v as usize)
        } else {
            long(at)
        }
    };
    let step = if wide { 8 } else { 4 };
    let (width, height, mode) = (long(14)?, long(18)?, long(22)?);
    let mut at = 26;
    let precision = if version >= 4 {
        at += 4;
        long(26)?
    } else {
        150
    };
    // Bytes to each value. Version 4 numbered them differently.
    let deep = match (version, precision) {
        (4, 0) => 1,
        (4, _) => return None,
        (_, 100 | 150 | 175) => 1,
        (_, 200 | 250 | 275 | 500 | 550 | 575) => 2,
        (_, 300 | 350 | 375 | 600 | 650 | 675) => 4,
        _ => return None,
    };
    let float = precision >= 500;
    let linear = version >= 5 && precision % 100 == 0;
    let mut packing = 1;
    let mut map = Vec::new();
    loop {
        let (kind, size) = (long(at)?, long(at + 4)?);
        at += 8;
        match kind {
            0 => break,
            1 => {
                let n = long(at)?.min(256);
                map = d.part(at + 4, n * 3)?.to_vec();
                at += 4 + n * 3;
                continue;
            }
            17 => packing = d.u8(at)?,
            _ => {}
        }
        at = at.checked_add(size)?;
    }
    let mut layers = Vec::new();
    while let Some(p) = pointer(at).filter(|&p| p != 0) {
        layers.push(p);
        at += step;
        if layers.len() > 10_000 {
            return None;
        }
    }
    let mut out = canvas(width, height)?;
    // The first listed is on top.
    for layer in layers.into_iter().rev() {
        let (w, h, kind) = (long(layer)?, long(layer + 4)?, long(layer + 8)?);
        let name = long(layer + 12)?;
        let mut at = layer.checked_add(16)?.checked_add(name)?;
        let (mut opacity, mut visible, mut x0, mut y0, mut group) =
            (1.0f32, true, 0i64, 0i64, false);
        loop {
            let (kind, size) = (long(at)?, long(at + 4)?);
            at += 8;
            match kind {
                0 => break,
                6 => opacity = long(at)? as f32 / 255.0,
                33 => opacity = f32::from_bits(d.be32(at)?),
                8 => visible = long(at)? != 0,
                15 => {
                    x0 = (d.be32(at)? as i32).into();
                    y0 = (d.be32(at + 4)? as i32).into();
                }
                29 => group = true,
                _ => {}
            }
            at = at.checked_add(size)?;
        }
        if !visible || group {
            continue;
        }
        let tiles = pointer(at)?;
        // The tree's header, then its first level, which is the full size.
        let channels = long(tiles + 8)?;
        let level = pointer(tiles + 12)?;
        if channels == 0 || channels > 4 * deep || w == 0 || h == 0 {
            continue;
        }
        let across = w.div_ceil(64);
        let mut n = 0;
        while let Some(tile) = pointer(level + 8 + n * step).filter(|&t| t != 0) {
            let (tx, ty) = (n % across * 64, n / across * 64);
            if ty >= h {
                break;
            }
            n += 1;
            let (tw, th) = (64.min(w - tx), 64.min(h - ty));
            let size = tw * th * channels;
            let raw = match packing {
                0 => d.part(tile, size)?.to_vec(),
                2 => {
                    let mut raw = Vec::new();
                    let _ = flate2::read::ZlibDecoder::new(d.get(tile..)?)
                        .take(size as u64)
                        .read_to_end(&mut raw);
                    raw.resize(size, 0);
                    raw
                }
                _ => xcf_rows(d.get(tile..)?, tw * th, channels)?,
            };
            let parts = channels / deep;
            for y in 0..th {
                for x in 0..tw {
                    let value = |c: usize| {
                        let i = ((y * tw + x) * parts + c) * deep;
                        let v = match (deep, float) {
                            (1, _) => f32::from(raw[i]) / 255.0,
                            (2, false) => {
                                f32::from(u16::from_be_bytes([raw[i], raw[i + 1]])) / 65535.0
                            }
                            (2, true) => half(u16::from_be_bytes([raw[i], raw[i + 1]])),
                            (_, false) => raw.be32(i).unwrap_or(0) as f32 / u32::MAX as f32,
                            _ => f32::from_bits(raw.be32(i).unwrap_or(0)),
                        };
                        let v = if linear && c + 1 != parts.max(2) && !(c == 3) {
                            v.max(0.0).powf(1.0 / 2.2)
                        } else {
                            v
                        };
                        (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
                    };
                    let p = match (mode, kind, parts) {
                        (2, _, _) => {
                            let c = map
                                .part(usize::from(raw[(y * tw + x) * parts]) * 3, 3)
                                .unwrap_or(&[0; 3]);
                            [c[0], c[1], c[2], if parts > 1 { value(1) } else { 255 }]
                        }
                        (_, _, 1) => grey(value(0)),
                        (_, _, 2) => [value(0), value(0), value(0), value(1)],
                        (_, _, 3) => [value(0), value(1), value(2), 255],
                        _ => [value(0), value(1), value(2), value(3)],
                    };
                    let (px, py) = (x0 + (tx + x) as i64, y0 + (ty + y) as i64);
                    if px >= 0 && py >= 0 && px < width as i64 && py < height as i64 {
                        over(out.get_pixel_mut(px as u32, py as u32), p, opacity);
                    }
                }
            }
        }
    }
    Some(DynamicImage::ImageRgba8(out))
}

fn half(v: u16) -> f32 {
    let (e, m) = (i32::from(v >> 10 & 31), f32::from(v & 1023));
    let n = if e == 0 {
        m * 2f32.powi(-24)
    } else {
        (1.0 + m / 1024.0) * 2f32.powi(e - 15)
    };
    if v & 0x8000 != 0 {
        -n
    } else {
        n
    }
}

/// GIMP packs each byte of every pixel in a run of its own.
fn xcf_rows(d: &[u8], count: usize, channels: usize) -> Option<Vec<u8>> {
    let mut out = vec![0; count * channels];
    let mut at = 0;
    for c in 0..channels {
        let mut i = 0;
        while i < count {
            let b = usize::from(d.u8(at)?);
            at += 1;
            let long = |at: usize| d.be16(at).map(usize::from);
            let (n, same) = match b {
                127 => (long(at)?, true),
                128 => (long(at)?, false),
                0..=126 => (b + 1, true),
                _ => (256 - b, false),
            };
            if matches!(b, 127 | 128) {
                at += 2;
            }
            for k in 0..n.min(count - i) {
                out[(i + k) * channels + c] = d.u8(at + if same { 0 } else { k })?;
            }
            at += if same { 1 } else { n };
            i += n.max(1);
        }
    }
    Some(out)
}

fn aseprite(d: &[u8]) -> Option<DynamicImage> {
    if d.le16(4)? != 0xa5e0 {
        return None;
    }
    let (width, height) = (usize::from(d.le16(8)?), usize::from(d.le16(10)?));
    let depth = usize::from(d.le16(12)?) / 8;
    let clear = d.u8(28)?;
    let mut out = canvas(width, height)?;
    let mut map = vec![[0, 0, 0, 255u8]; 256];
    let mut layers: Vec<(bool, f32)> = Vec::new();
    let mut cels = Vec::new();
    // The first frame, which also describes the layers.
    let old = usize::from(d.le16(128 + 6)?);
    let count = match d.le32(128 + 12)? as usize {
        0 => old,
        n => n,
    };
    let mut at = 128 + 16;
    for _ in 0..count {
        let size = d.le32(at)? as usize;
        let c = d.part(at, size.max(6))?;
        match d.le16(at + 4)? {
            0x2004 => {
                let normal = c.le16(8)? == 0;
                layers.push((c.le16(6)? & 1 != 0 && normal, f32::from(c.u8(18)?) / 255.0));
            }
            0x2019 => {
                let from = c.le32(10)? as usize;
                let to = c.le32(14)? as usize;
                let mut p = 26;
                for i in from..=to.min(255) {
                    let named = c.le16(p)? & 1 != 0;
                    let v = c.part(p + 2, 4)?;
                    map[i.min(255)] = [v[0], v[1], v[2], v[3]];
                    p += 6;
                    if named {
                        p += 2 + usize::from(c.le16(p)?);
                    }
                }
            }
            0x2005 => cels.push(c),
            _ => {}
        }
        at += size.max(6);
    }
    cels.sort_by_key(|c| c.le16(6));
    for c in cels {
        let (visible, opacity) = *layers.get(usize::from(c.le16(6)?))?;
        let kind = c.le16(13)?;
        if !visible || !matches!(kind, 0 | 2) {
            continue;
        }
        let (x0, y0) = (i64::from(c.le16(8)? as i16), i64::from(c.le16(10)? as i16));
        let opacity = opacity * f32::from(c.u8(12)?) / 255.0;
        let (w, h) = (usize::from(c.le16(22)?), usize::from(c.le16(24)?));
        let size = room(w, h, depth)?;
        let mut raw = Vec::new();
        if kind == 2 {
            flate2::read::ZlibDecoder::new(c.get(26..)?)
                .take(size as u64)
                .read_to_end(&mut raw)
                .ok()?;
        } else {
            raw.extend_from_slice(c.get(26..)?);
        }
        for (i, p) in raw.chunks_exact(depth.max(1)).take(w * h).enumerate() {
            let p = match depth {
                4 => [p[0], p[1], p[2], p[3]],
                2 => [p[0], p[0], p[0], p[1]],
                _ if p[0] == clear => continue,
                _ => map[usize::from(p[0])],
            };
            let (x, y) = (x0 + (i % w) as i64, y0 + (i / w) as i64);
            if x >= 0 && y >= 0 && x < width as i64 && y < height as i64 {
                over(out.get_pixel_mut(x as u32, y as u32), p, opacity);
            }
        }
    }
    // Pixel art is tiny: enlarged in whole steps so that it stays sharp.
    let times = (512 / width.max(height)).clamp(1, 16) as u32;
    let out = image::imageops::resize(
        &out,
        out.width() * times,
        out.height() * times,
        image::imageops::FilterType::Nearest,
    );
    Some(DynamicImage::ImageRgba8(out))
}

pub(crate) fn jpeg2000(d: &[u8]) -> Option<DynamicImage> {
    use hayro_jpeg2000::{ColorSpace, DecodeSettings, DecoderContext, Image};

    let picture = Image::new(d, &DecodeSettings::default()).ok()?;
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    canvas_fits(width, height)?;
    let alpha = picture.has_alpha();
    let cmyk = matches!(picture.color_space(), ColorSpace::CMYK);
    let mut context = DecoderContext::default();
    let decoded = picture.decode(&mut context).ok()?;
    let parts = decoded.components().len();
    let raw = decoded.data_u8().ok()?;
    let plain = parts - usize::from(alpha);
    paint(width, height, |x, y| {
        let p = raw.part((y * width + x) * parts, parts)?;
        let a = if alpha { p[parts - 1] } else { 255 };
        if cmyk && plain == 4 {
            let k = 255 - u32::from(p[3]);
            let [r, g, b] = [0, 1, 2].map(|i| ((255 - u32::from(p[i])) * k / 255) as u8);
            return Some([r, g, b, a]);
        }
        Some(if plain < 3 {
            [p[0], p[0], p[0], a]
        } else {
            [p[0], p[1], p[2], a]
        })
    })
}
