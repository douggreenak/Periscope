//! Two old kinds of drawing, redrawn as SVG: PICT from the classic Mac, and
//! WordPerfect's graphics.

use std::fmt::Write;

use image::{Rgba, RgbaImage};

use crate::bytes::Bytes;
use crate::metafile::{base64, escape};

const MAX_SVG: usize = 64 * 1024 * 1024;
const MAX_PIXELS: usize = 100_000_000;

fn put(out: &mut String, p: &RgbaImage, [x, y, w, h]: [f64; 4]) -> Option<()> {
    let mut data = std::io::Cursor::new(Vec::new());
    p.write_to(&mut data, image::ImageFormat::Png).ok()?;
    let data = base64(data.get_ref());
    let _ = write!(
        out,
        r#"<image x="{x}" y="{y}" width="{w}" height="{h}" preserveAspectRatio="none" href="data:image/png;base64,{data}"/>"#
    );
    Some(())
}

fn page(size: [f64; 4], body: &str) -> String {
    let [x, y, w, h] = size;
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="{x} {y} {w} {h}"><rect x="{x}" y="{y}" width="{w}" height="{h}" fill="#ffffff"/>{body}</svg>"##
    )
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// The upper half of the Mac's letters.
const MAC: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»… ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";

fn mac(d: &[u8]) -> String {
    d.iter()
        .filter_map(|&b| {
            if b < 128 {
                Some(b.into())
            } else {
                MAC.chars().nth(usize::from(b) - 128)
            }
        })
        .collect()
}

// ---- PICT ----

struct Pen {
    at: [f64; 2],
    size: f64,
    front: String,
    back: String,
    text: f64,
    face: u8,
    words: [f64; 2],
}

pub(crate) fn pict(d: &[u8]) -> Option<String> {
    // The first 512 bytes are for the program that made it, and may be missing.
    let looks = |at: usize| {
        let mark = d.part(at + 10, 6)?;
        (mark.starts_with(&[0x11, 1]) || mark.starts_with(&[0, 0x11, 2, 0xff])).then_some(at)
    };
    let start = looks(512).or_else(|| looks(0))?;
    let number = |at: usize| d.be16(at).map(|v| f64::from(v as i16));
    let rect = |at: usize| {
        let (y, x) = (number(at)?, number(at + 2)?);
        Some([x, y, number(at + 6)? - x, number(at + 4)? - y])
    };
    let frame = rect(start + 2)?;
    if frame[2] <= 0.0 || frame[3] <= 0.0 {
        return None;
    }
    let second = d.u8(start + 10)? == 0;
    let mut at = start + if second { 14 } else { 12 };
    let mut out = String::new();
    let mut pen = Pen {
        at: [0.0; 2],
        size: 1.0,
        front: "#000000".into(),
        back: "#ffffff".into(),
        text: 12.0,
        face: 0,
        words: [0.0; 2],
    };
    // The last box, round box, oval and arc, which "the same again" goes by.
    let mut last = [[0.0; 4]; 4];
    let mut corner = 0.0;
    while out.len() < MAX_SVG {
        if second {
            at = start + (at - start).next_multiple_of(2);
        }
        let Some(code) = (if second {
            d.be16(at)
        } else {
            d.u8(at).map(u16::from)
        }) else {
            break;
        };
        at += if second { 2 } else { 1 };
        let long = |at: usize| d.be16(at).map(usize::from);
        // One that is cut short ends the drawing, but what there is still shows.
        let mut one = || -> Option<usize> {
            let paint = |how: u16, pen: &Pen| match how {
                0 => format!(
                    r#" fill="none" stroke="{}" stroke-width="{}""#,
                    pen.front, pen.size
                ),
                2 => format!(r#" fill="{}""#, pen.back),
                3 => r#" fill="none""#.to_string(),
                _ => format!(r#" fill="{}""#, pen.front),
            };
            Some(match code {
                0 | 0x17..=0x19 | 0x1c | 0x1e => 0,
                0x01 => long(at)?,
                0x03 | 0x05 | 0x08 | 0x15 | 0x16 | 0xa0 => 2,
                0x04 => {
                    pen.face = d.u8(at)?;
                    1
                }
                0x07 => {
                    pen.size = number(at)?.max(number(at + 2)?);
                    4
                }
                0x0d => {
                    pen.text = number(at)?.clamp(1.0, 1000.0);
                    2
                }
                0x02 | 0x09 | 0x0a | 0x10 => 8,
                0x0b => {
                    corner = number(at)? / 2.0;
                    4
                }
                0x06 | 0x0c => 4,
                0x0e | 0x0f => {
                    let c = match d.be32(at)? {
                        30 => [255; 3],
                        69 => [252, 243, 5],
                        137 => [242, 8, 132],
                        205 => [221, 8, 6],
                        273 => [2, 171, 234],
                        341 => [0, 128, 17],
                        409 => [0, 0, 212],
                        _ => [0; 3],
                    };
                    *(if code == 0x0e {
                        &mut pen.front
                    } else {
                        &mut pen.back
                    }) = hex(c);
                    4
                }
                0x11 => 1,
                0x12..=0x14 => pattern(d, at)?,
                0x1a | 0x1b => {
                    let c = [d.u8(at)?, d.u8(at + 2)?, d.u8(at + 4)?];
                    *(if code == 0x1a {
                        &mut pen.front
                    } else {
                        &mut pen.back
                    }) = hex(c);
                    6
                }
                0x1d | 0x1f => 6,
                0x20..=0x23 => {
                    let from = if code & 1 == 0 {
                        [number(at + 2)?, number(at)?]
                    } else {
                        pen.at
                    };
                    let next = at + if code & 1 == 0 { 4 } else { 0 };
                    let small = |at: usize| d.u8(at).map(|v| f64::from(v as i8));
                    let (to, size) = if code < 0x22 {
                        ([number(next + 2)?, number(next)?], 4)
                    } else {
                        ([from[0] + small(next)?, from[1] + small(next + 1)?], 2)
                    };
                    // The pen hangs below and to the right of the line.
                    let half = pen.size / 2.0;
                    let _ = write!(
                        out,
                        r#"<path d="M{} {}L{} {}" stroke-linecap="square" stroke="{}" stroke-width="{}"/>"#,
                        from[0] + half,
                        from[1] + half,
                        to[0] + half,
                        to[1] + half,
                        pen.front,
                        pen.size
                    );
                    pen.at = to;
                    next + size - at
                }
                0x28..=0x2b => {
                    let next = match code {
                        0x28 => {
                            pen.words = [number(at + 2)?, number(at)?];
                            at + 4
                        }
                        0x29 | 0x2a => {
                            pen.words[usize::from(code == 0x2a)] += f64::from(d.u8(at)?);
                            at + 1
                        }
                        _ => {
                            pen.words[0] += f64::from(d.u8(at)?);
                            pen.words[1] += f64::from(d.u8(at + 1)?);
                            at + 2
                        }
                    };
                    let size = usize::from(d.u8(next)?);
                    let text = mac(d.part(next + 1, size)?);
                    let bold = if pen.face & 1 != 0 {
                        r#" font-weight="bold""#
                    } else {
                        ""
                    };
                    let lean = if pen.face & 2 != 0 {
                        r#" font-style="italic""#
                    } else {
                        ""
                    };
                    let _ = write!(
                        out,
                        r#"<text xml:space="preserve" x="{}" y="{}" font-family="sans-serif" font-size="{}" fill="{}"{bold}{lean}>{}</text>"#,
                        pen.words[0],
                        pen.words[1],
                        pen.text,
                        pen.front,
                        escape(&text)
                    );
                    next + 1 + size - at
                }
                0x24..=0x27 | 0x2c..=0x2f | 0x92..=0x97 | 0x9c..=0x9f | 0xa2..=0xaf => {
                    2 + long(at)?
                }
                0x30..=0x6f => {
                    let which = usize::from((code >> 4) - 3);
                    let (how, same) = (code & 7, code & 8 != 0);
                    // Boxes and round boxes, ovals, and arcs.
                    let which = [0, 1, 2, 3][which];
                    let mut size = 0;
                    if how <= 4 {
                        if !same {
                            last[which] = rect(at)?;
                            size = 8;
                        }
                        let [mut x, mut y, mut w, mut h] = last[which];
                        let style = paint(how, &pen);
                        if how == 0 {
                            let p = pen.size;
                            (x, y, w, h) = (x + p / 2.0, y + p / 2.0, w - p, h - p);
                        }
                        if which == 3 {
                            let (from, by) = (number(at + size)?, number(at + size + 2)?);
                            size += 4;
                            arc(&mut out, [x, y, w, h], from, by, how == 0, &style);
                        } else if w > 0.0 && h > 0.0 {
                            let round = [0.0, corner, w.max(h) / 2.0][which];
                            let _ = if which == 2 {
                                write!(
                                    out,
                                    r#"<ellipse cx="{}" cy="{}" rx="{}" ry="{}"{style}/>"#,
                                    x + w / 2.0,
                                    y + h / 2.0,
                                    w / 2.0,
                                    h / 2.0
                                )
                            } else {
                                write!(
                                    out,
                                    r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{round}"{style}/>"#
                                )
                            };
                        }
                    } else if !same {
                        size = if which == 3 { 12 } else { 8 };
                    }
                    size
                }
                0x70..=0x77 | 0x80..=0x87 => {
                    let size = long(at)?;
                    if size < 10 {
                        return None;
                    }
                    if code < 0x78 && code & 7 <= 4 {
                        let mut path = String::new();
                        for (i, p) in d.part(at + 10, size - 10)?.chunks_exact(4).enumerate() {
                            let (y, x) = (p.be16(0)? as i16, p.be16(2)? as i16);
                            let _ = write!(path, "{}{x} {y}", if i == 0 { 'M' } else { 'L' });
                        }
                        let _ = write!(out, r#"<path d="{path}"{}/>"#, paint(code & 7, &pen));
                    }
                    size
                }
                0x78..=0x7f | 0x88..=0x8f | 0xb0..=0xcf => 0,
                0x90 | 0x91 | 0x98..=0x9b => {
                    let (p, to, size) = bits(d, at, code)?;
                    put(&mut out, &p, to)?;
                    size
                }
                0xa1 => {
                    // A comment.
                    4 + long(at + 2)?
                }
                0xff => return None,
                0xd0..=0xfe => 4 + d.be32(at)? as usize,
                0x0c00 => 24,
                0x8200 => {
                    // A picture that QuickTime packed, most often a JPEG.
                    let size = d.be32(at)? as usize;
                    let body = d.get(at + 4..(at + 4).checked_add(size)?.min(d.len()))?;
                    let from = memchr::memmem::find(body, &[0xff, 0xd8, 0xff]);
                    if let Some(p) = from.and_then(|i| crate::rasters::library(&body[i..])) {
                        let p = p.into_rgba8();
                        let (w, h) = (f64::from(p.width()), f64::from(p.height()));
                        put(
                            &mut out,
                            &p,
                            [frame[0], frame[1], w.min(frame[2]), h.min(frame[3])],
                        );
                    }
                    4 + size
                }
                0x100..=0x7fff => usize::from(code >> 8) * 2,
                0x8000..=0x80ff => 0,
                _ => 4 + d.be32(at)? as usize,
            })
        };
        let Some(size) = one() else { break };
        at = at.checked_add(size)?;
    }
    (!out.is_empty()).then(|| page(frame, &out))
}

fn arc(out: &mut String, [x, y, w, h]: [f64; 4], from: f64, by: f64, line: bool, style: &str) {
    // Angles go clockwise from the top.
    let spot = |a: f64| {
        let (s, c) = a.to_radians().sin_cos();
        (x + w / 2.0 * (1.0 + s), y + h / 2.0 * (1.0 - c))
    };
    let (a, b) = (spot(from), spot(from + by.clamp(-359.9, 359.9)));
    let (big, way) = (u8::from(by.abs() > 180.0), u8::from(by > 0.0));
    let middle = if line {
        String::new()
    } else {
        format!("L{} {}Z", x + w / 2.0, y + h / 2.0)
    };
    let _ = write!(
        out,
        r#"<path d="M{} {}A{} {} 0 {big} {way} {} {}{middle}"{style}/>"#,
        a.0,
        a.1,
        w.abs() / 2.0,
        h.abs() / 2.0,
        b.0,
        b.1
    );
}

/// The size of a pattern made of pixels, which is not drawn.
fn pattern(d: &[u8], at: usize) -> Option<usize> {
    if d.be16(at)? == 2 {
        return Some(16);
    }
    let map = at + 10;
    let line = usize::from(d.be16(map)? & 0x3fff);
    let high = usize::from(d.be16(map + 6)?.checked_sub(d.be16(map + 2)?)?);
    let colours = usize::from(d.be16(map + 52)?) + 1;
    let start = map + 46 + 8 + colours * 8;
    let (_, size) = lines(d, start, line, high, 1)?;
    Some(start + size - at)
}

/// Rows of pixels, each packed by itself if they are long enough.
fn lines(
    d: &[u8],
    start: usize,
    line: usize,
    high: usize,
    unit: usize,
) -> Option<(Vec<u8>, usize)> {
    if line.checked_mul(high)? > MAX_PIXELS * 4 {
        return None;
    }
    if line < 8 {
        return Some((d.part(start, line * high)?.to_vec(), line * high));
    }
    let mut out = Vec::new();
    let mut at = start;
    for _ in 0..high {
        let size = if line > 250 {
            at += 2;
            usize::from(d.be16(at - 2)?)
        } else {
            at += 1;
            usize::from(d.u8(at - 1)?)
        };
        let row = out.len();
        let mut p = d.part(at, size)?;
        while let Some((&n, rest)) = p.split_first() {
            p = rest;
            if n < 128 {
                let (now, after) = p.split_at(((usize::from(n) + 1) * unit).min(p.len()));
                out.extend_from_slice(now);
                p = after;
            } else if n > 128 {
                let (now, after) = p.split_at(unit.min(p.len()));
                for _ in 0..257 - usize::from(n) {
                    out.extend_from_slice(now);
                }
                p = after;
            }
            if out.len() > row + line {
                break;
            }
        }
        out.resize(row + line, 0);
        at += size;
    }
    Some((out, at - start))
}

/// A picture, where it goes, and the size of it all.
fn bits(d: &[u8], start: usize, code: u16) -> Option<(RgbaImage, [f64; 4], usize)> {
    let direct = code >= 0x9a;
    let mut at = start + if direct { 4 } else { 0 };
    let line = d.be16(at)?;
    let map = line & 0x8000 != 0 || direct;
    let line = usize::from(line & 0x3fff);
    let number = |at: usize| d.be16(at).map(|v| i32::from(v as i16));
    let (top, left) = (number(at + 2)?, number(at + 4)?);
    let high = usize::try_from(number(at + 6)? - top).ok()?;
    let wide = usize::try_from(number(at + 8)? - left).ok()?;
    let (mut depth, mut packing, mut parts) = (1, 0, 0);
    at += 10;
    let mut colours = vec![[255, 255, 255], [0, 0, 0]];
    if map {
        packing = d.be16(at + 2)?;
        depth = d.be16(at + 18)?;
        parts = usize::from(d.be16(at + 20)?);
        at += 36;
        if !direct {
            let own = d.be16(at + 4)? & 0x8000 == 0;
            let count = usize::from(d.be16(at + 6)?) + 1;
            at += 8;
            colours = vec![[0; 3]; 256];
            for i in 0..count {
                let c = d.part(at + i * 8, 8)?;
                let n = if own { usize::from(c.be16(0)?) } else { i };
                if let Some(slot) = colours.get_mut(n) {
                    *slot = [c[2], c[4], c[6]];
                }
            }
            at += count * 8;
        }
    }
    let part = |i: usize| number(at + i * 2).map(f64::from);
    let from = [part(1)?, part(0)?, part(3)?, part(2)?];
    let to = [part(5)?, part(4)?, part(7)? - part(5)?, part(6)? - part(4)?];
    at += 18;
    if code & 1 == 1 {
        at += usize::from(d.be16(at)?);
    }
    if wide == 0 || high == 0 || wide * high > MAX_PIXELS {
        return None;
    }
    let packed = !(code < 0x98 || packing == 1);
    // Whole pixels of four bytes keep each colour in a run of its own.
    let apart = depth == 32 && packed;
    let row = if apart { wide * parts } else { line };
    let (p, size) = if packed && !(depth == 32 && packing == 2) {
        lines(d, at, row, high, if depth == 16 { 2 } else { 1 })?
    } else {
        let row = if depth == 32 && packing == 2 {
            wide * 3
        } else {
            row
        };
        (d.part(at, row.checked_mul(high)?)?.to_vec(), row * high)
    };
    let row = size_of_row(&p, high);
    let picture = RgbaImage::from_fn(wide as u32, high as u32, |x, y| {
        let (x, y) = (x as usize, y as usize);
        let one = || {
            let r = p.get(y * row..)?;
            Some(match depth {
                1 | 2 | 4 | 8 => {
                    let n = usize::from(depth);
                    let v = r.u8(x * n / 8)? >> (8 - n - x * n % 8);
                    *colours.get(usize::from(v) & ((1 << n) - 1))?
                }
                16 => {
                    let v = r.be16(x * 2)?;
                    [10, 5, 0].map(|by| ((v >> by & 31) * 255 / 31) as u8)
                }
                32 if apart && packing != 2 => {
                    let skip = parts.checked_sub(3)?;
                    [0, 1, 2].map(|i| r.u8((skip + i) * wide + x).unwrap_or(0))
                }
                32 if packing == 2 => r.part(x * 3, 3)?.try_into().ok()?,
                32 => r.part(x * 4 + 1, 3)?.try_into().ok()?,
                _ => return None,
            })
        };
        let c = one().unwrap_or([255; 3]);
        Rgba([c[0], c[1], c[2], 255])
    });
    // Often only a part of it is wanted.
    let (x, y) = (from[0] - f64::from(left), from[1] - f64::from(top));
    let (w, h) = (from[2] - from[0], from[3] - from[1]);
    let whole = x <= 0.0 && y <= 0.0 && w >= wide as f64 && h >= high as f64;
    let picture = if whole || w < 1.0 || h < 1.0 {
        picture
    } else {
        image::imageops::crop_imm(
            &picture,
            x.max(0.0) as u32,
            y.max(0.0) as u32,
            w as u32,
            h as u32,
        )
        .to_image()
    };
    if picture.width() == 0 || picture.height() == 0 {
        return None;
    }
    Some((picture, to, at + size - start))
}

fn size_of_row(p: &[u8], high: usize) -> usize {
    p.len() / high.max(1)
}

// ---- WordPerfect graphics ----

const BASIC: [[u8; 3]; 16] = [
    [0, 0, 0],
    [0, 0, 127],
    [0, 127, 0],
    [0, 127, 127],
    [127, 0, 0],
    [127, 0, 127],
    [127, 127, 0],
    [192, 192, 192],
    [127, 127, 127],
    [0, 0, 255],
    [0, 255, 0],
    [0, 255, 255],
    [255, 0, 0],
    [255, 0, 255],
    [255, 255, 0],
    [255, 255, 255],
];

/// Greys, then steps of red, green and blue, until the file says otherwise.
fn usual() -> Vec<[u8; 3]> {
    let mut out = BASIC.to_vec();
    out.extend((0..16).map(|i| [i * 17; 3]));
    out.extend((0..224u32).map(|i| {
        let part = |v: u32| (v * 255 / 5).min(255) as u8;
        [part(i / 36), part(i / 6 % 6), part(i % 6)]
    }));
    out
}

pub(crate) fn wpg(d: &[u8]) -> Option<String> {
    if d.part(0, 4)? != b"\xffWPC" || d.u8(9)? != 0x16 {
        return None;
    }
    let start = d.le32(4)? as usize;
    if d.u8(10)? >= 2 {
        return second(d, start);
    }
    let mut colours = usual();
    let (mut fill, mut line, mut width) = (String::from("none"), String::from("#000000"), 1.0);
    let mut frame = None;
    let mut high = 0.0;
    let mut out = String::new();
    let mut at = start;
    while let Some(kind) = d.u8(at) {
        let mut size = usize::from(d.u8(at + 1)?);
        at += 2;
        if size == 255 {
            size = d.le16(at)?.into();
            at += 2;
            if size & 0x8000 != 0 {
                size = (size & 0x7fff) << 16 | usize::from(d.le16(at)?);
                at += 2;
            }
        }
        let b = d.get(at..at.saturating_add(size).min(d.len()))?;
        at = at.checked_add(size)?;
        let number = |i: usize| b.le16(i).map(|v| f64::from(v as i16));
        // The foot of the page is zero.
        let spot = |i: usize, high: f64| Some((number(i)?, high - number(i + 2)?));
        let style = format!(r#" fill="{fill}" stroke="{line}" stroke-width="{width}""#);
        let one = || {
            match kind {
                1 => {
                    fill = if b.u8(0)? == 0 {
                        "none".into()
                    } else {
                        hex(*colours.get(usize::from(b.u8(1)?))?)
                    };
                }
                2 => {
                    line = if b.u8(0)? == 0 {
                        "none".into()
                    } else {
                        hex(*colours.get(usize::from(b.u8(1)?))?)
                    };
                    width = number(2)?.max(8.0);
                }
                5 => {
                    let (a, b) = (spot(0, high)?, spot(4, high)?);
                    let _ = write!(
                        out,
                        r#"<path d="M{} {}L{} {}"{style}/>"#,
                        a.0, a.1, b.0, b.1
                    );
                }
                6 | 8 => {
                    let mut path = String::new();
                    for i in 0..usize::from(b.le16(0)?) {
                        let p = spot(2 + i * 4, high)?;
                        let _ = write!(path, "{}{} {}", if i == 0 { 'M' } else { 'L' }, p.0, p.1);
                    }
                    let (end, style) = if kind == 8 {
                        ("Z", style)
                    } else {
                        (
                            "",
                            format!(r#" fill="none" stroke="{line}" stroke-width="{width}""#),
                        )
                    };
                    let _ = write!(out, r#"<path d="{path}{end}" fill-rule="evenodd"{style}/>"#);
                }
                7 => {
                    let (p, w, h) = (spot(0, high)?, number(4)?, number(6)?);
                    let _ = write!(
                        out,
                        r#"<rect x="{}" y="{}" width="{w}" height="{h}"{style}/>"#,
                        p.0,
                        p.1 - h
                    );
                }
                9 => {
                    let (p, w, h, turn) = (spot(0, high)?, number(4)?, number(6)?, number(8)?);
                    let (from, to) = (number(10)?, number(12)?);
                    if (to - from).abs() % 360.0 < 1.0 {
                        let _ = write!(
                            out,
                            r#"<ellipse cx="{0}" cy="{1}" rx="{w}" ry="{h}" transform="rotate({2} {0} {1})"{style}/>"#,
                            p.0, p.1, -turn
                        );
                    } else {
                        let by = (to - from).rem_euclid(360.0);
                        let around = [p.0 - w, p.1 - h, 2.0 * w, 2.0 * h];
                        // Counted against the clock here, from the right.
                        arc(&mut out, around, 90.0 - from, -by, b.le16(14)? == 0, &style);
                    }
                }
                0x0b | 0x14 => {
                    let head = if kind == 0x14 { 10 } else { 0 };
                    let (w, h) = (usize::from(b.le16(head)?), usize::from(b.le16(head + 2)?));
                    let depth = usize::from(b.le16(head + 4)?);
                    let p = first_picture(b.get(head + 10..)?, w, h, depth, &colours)?;
                    let to = if kind == 0x14 {
                        let (a, b) = (spot(2, high)?, spot(6, high)?);
                        [
                            a.0.min(b.0),
                            a.1.min(b.1),
                            (a.0 - b.0).abs(),
                            (a.1 - b.1).abs(),
                        ]
                    } else {
                        let dots = |i: usize| number(i).filter(|&v| v > 0.0).unwrap_or(75.0);
                        let (w, h) = (w as f64 * 1200.0 / dots(6), h as f64 * 1200.0 / dots(8));
                        [0.0, 0.0, w, h]
                    };
                    let frame = frame.get_or_insert([0.0, 0.0, to[2], to[3]]);
                    let to = if kind == 0x0b { *frame } else { to };
                    put(&mut out, &p, to)?;
                }
                0x0c => {
                    let text = b.words(6, usize::from(b.le16(0)?))?;
                    let p = spot(2, high)?;
                    let _ = write!(
                        out,
                        r#"<text x="{}" y="{}" font-family="sans-serif" font-size="150">{}</text>"#,
                        p.0,
                        p.1,
                        escape(&text)
                    );
                }
                0x0e => {
                    let first = usize::from(b.le16(0)?);
                    let new: Vec<[u8; 3]> = b
                        .get(4..)?
                        .chunks_exact(3)
                        .take(b.le16(2)?.into())
                        .map(|c| [c[0], c[1], c[2]])
                        .collect();
                    for (i, c) in new.into_iter().enumerate() {
                        if let Some(slot) = colours.get_mut(first + i) {
                            *slot = c;
                        }
                    }
                }
                0x0f => {
                    let (w, h) = (f64::from(b.le16(2)?), f64::from(b.le16(4)?));
                    high = h;
                    if w > 0.0 && h > 0.0 {
                        frame = Some([0.0, 0.0, w, h]);
                    }
                }
                _ => {}
            }
            Some(())
        };
        one();
        if kind == 0x10 || out.len() > MAX_SVG {
            break;
        }
    }
    sized(frame?, &out)
}

/// The units are far finer than pixels.
fn sized([x, y, w, h]: [f64; 4], body: &str) -> Option<String> {
    let by = 1200.0 / w.max(h);
    (!body.is_empty() && by.is_finite()).then(|| {
        page(
            [0.0, 0.0, w * by, h * by],
            &format!(
                r#"<g transform="scale({by}) translate({} {})">{body}</g>"#,
                -x, -y
            ),
        )
    })
}

fn indexed(p: &[u8], w: usize, h: usize, depth: usize, colours: &[[u8; 3]]) -> Option<RgbaImage> {
    if w == 0 || h == 0 || w * h > MAX_PIXELS || !matches!(depth, 1 | 2 | 4 | 8 | 24) {
        return None;
    }
    let line = (w * depth).div_ceil(8);
    Some(RgbaImage::from_fn(w as u32, h as u32, |x, y| {
        let (x, y) = (x as usize, y as usize);
        let one = || {
            if depth == 24 {
                let c = p.part(y * line + x * 3, 3)?;
                return Some([c[2], c[1], c[0]]);
            }
            let v = p.u8(y * line + x * depth / 8)? >> (8 - depth - x * depth % 8);
            let v = usize::from(v) & ((1 << depth) - 1);
            Some(match depth {
                1 => [v as u8 * 255; 3],
                _ => *colours.get(v)?,
            })
        };
        let c = one().unwrap_or([255; 3]);
        Rgba([c[0], c[1], c[2], 255])
    }))
}

fn first_picture(
    mut d: &[u8],
    w: usize,
    h: usize,
    depth: usize,
    colours: &[[u8; 3]],
) -> Option<RgbaImage> {
    let line = (w * depth).div_ceil(8);
    let size = line.checked_mul(h).filter(|&s| s <= MAX_PIXELS * 3)?;
    let mut out: Vec<u8> = Vec::new();
    while out.len() < size {
        let Some((&n, rest)) = d.split_first() else {
            break;
        };
        d = rest;
        let count = usize::from(n & 127);
        match (n >= 128, count) {
            (true, 0) => {
                let more = usize::from(d.u8(0)?);
                d = &d[1..];
                out.resize(out.len() + more, 255);
            }
            (true, _) => {
                let v = d.u8(0)?;
                d = &d[1..];
                out.resize(out.len() + count, v);
            }
            (false, 0) => {
                // The line before, over again.
                let times = d.u8(0)?;
                d = &d[1..];
                let from = out.len().checked_sub(line)?;
                let before = out[from..].to_vec();
                for _ in 0..times {
                    out.extend_from_slice(&before);
                }
            }
            (false, _) => {
                let (now, after) = d.split_at(count.min(d.len()));
                out.extend_from_slice(now);
                d = after;
            }
        }
    }
    indexed(&out, w, h, depth, colours)
}

/// The later kind, of which only the pictures are read.
fn second(d: &[u8], mut at: usize) -> Option<String> {
    let mut colours = usual();
    let mut next = 0f64;
    let (mut wide, mut out) = (1f64, String::new());
    loop {
        let number = |at: &mut usize| {
            let v = d.u8(*at)?;
            *at += 1;
            if v < 255 {
                return Some(usize::from(v));
            }
            let mut size = usize::from(d.le16(*at)?);
            *at += 2;
            if size & 0x8000 != 0 {
                size = (size & 0x7fff) << 16 | usize::from(d.le16(*at)?);
                *at += 2;
            }
            Some(size)
        };
        let Some(kind) = d.u8(at + 1) else { break };
        at += 2;
        let Some(size) = number(&mut at).and_then(|_| number(&mut at)) else {
            break;
        };
        let b = &d[at.min(d.len())..at.saturating_add(size).min(d.len())];
        at = at.checked_add(size)?;
        let mut one = || {
            match kind {
                2 => return None,
                0x0c => {
                    let first = usize::from(b.le16(0)?);
                    for (i, c) in b.get(4..)?.chunks_exact(4).enumerate() {
                        if let Some(slot) = colours.get_mut(first + i) {
                            *slot = [c[0], c[1], c[2]];
                        }
                    }
                }
                0x0e => {
                    let (w, h) = (usize::from(b.le16(0)?), usize::from(b.le16(2)?));
                    let depth = match b.u8(4)? {
                        1 => 1,
                        2 => 2,
                        3 => 4,
                        4 => 8,
                        8 => 24,
                        _ => return Some(()),
                    };
                    let line = (w * depth).div_ceil(8);
                    let data = match b.u8(5)? {
                        0 => b.get(6..)?.to_vec(),
                        1 => second_lines(b.get(6..)?, line, h)?,
                        _ => return Some(()),
                    };
                    let p = indexed(&data, w, h, depth, &colours)?;
                    // Each below the one before, as its place is not read.
                    put(&mut out, &p, [0.0, next, w as f64, h as f64])?;
                    next += h as f64;
                    wide = wide.max(w as f64);
                }
                _ => {}
            }
            Some(())
        };
        one();
        if kind == 2 || out.len() > MAX_SVG {
            break;
        }
    }
    (!out.is_empty()).then(|| page([0.0, 0.0, wide, next], &out))
}

fn second_lines(d: &[u8], line: usize, high: usize) -> Option<Vec<u8>> {
    let size = line
        .checked_mul(high)
        .filter(|&s| s <= MAX_PIXELS * 3 && s > 0)?;
    let mut out: Vec<u8> = Vec::new();
    let mut at = 0;
    let mut unit = 1;
    let mut flip = false;
    let mut last = [0u8; 8];
    while out.len() < size {
        let Some(n) = d.u8(at) else { break };
        at += 1;
        let start = out.len();
        let more = |at: &mut usize| {
            *at += 1;
            d.u8(*at - 1).map(|v| usize::from(v) + 1)
        };
        match n {
            0x7d => {
                unit = more(&mut at)? - 1;
                if !(1..=8).contains(&unit) {
                    return None;
                }
            }
            0x7e => flip = !flip,
            0x7f => {
                let n = more(&mut at)?;
                out.resize(start + n * unit, 0);
            }
            0xfd => {
                for _ in 0..more(&mut at)? {
                    out.extend_from_slice(&last[..unit]);
                }
            }
            0xfe => {
                let from = out.len().checked_sub(line)?;
                let before = out[from..].to_vec();
                for _ in 0..more(&mut at)? {
                    out.extend_from_slice(&before);
                }
            }
            0xff => {
                let n = more(&mut at)?;
                out.resize(start + n * unit, 255);
            }
            _ => {
                let count = usize::from(n & 127) + 1;
                if n >= 128 {
                    last[..unit].copy_from_slice(d.part(at, unit)?);
                    at += unit;
                    for _ in 0..count {
                        out.extend_from_slice(&last[..unit]);
                    }
                } else {
                    let now = d.part(at, count * unit)?;
                    at += now.len();
                    out.extend_from_slice(now);
                    last[..unit].copy_from_slice(&now[now.len() - unit..]);
                }
            }
        }
        // Each line may be given as its difference from the one above.
        if flip && n != 0xfe {
            for i in start.max(line)..out.len() {
                out[i] ^= out[i - line];
            }
        }
    }
    Some(out)
}
