//! Fonts in wrappings and formats the text library does not read.

use std::collections::HashMap;
use std::fmt::Write;
use std::io::Read;

use crate::bytes::Bytes;

const MAX: u64 = 64 * 1024 * 1024;

/// An ordinary font from a web font of either later kind.
pub(crate) fn unwrap(d: &[u8]) -> Option<Vec<u8>> {
    if d.starts_with(b"wOF2") {
        return woff2(d);
    }
    // Internet Explorer's: a header, then the font, which may be scrambled.
    if d.part(34, 2)? == b"LP" {
        let (size, flags) = (d.le32(4)? as usize, d.le32(12)?);
        if flags & 4 != 0 {
            return None;
        }
        let mut font = d.get(d.len().checked_sub(size)?..)?.to_vec();
        if flags & 0x1000_0000 != 0 {
            font.iter_mut().for_each(|b| *b ^= 0x50);
        }
        return Some(font);
    }
    None
}

fn base128(d: &[u8], at: &mut usize) -> Option<usize> {
    let mut v = 0usize;
    for _ in 0..5 {
        let b = d.u8(*at)?;
        *at += 1;
        v = v << 7 | usize::from(b & 0x7f);
        if b & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// Reads from a stream of its own, one of several side by side.
struct Stream<'a>(&'a [u8], usize);

impl Stream<'_> {
    fn u8(&mut self) -> Option<u8> {
        self.1 += 1;
        self.0.u8(self.1 - 1)
    }
    fn u16(&mut self) -> Option<u16> {
        self.1 += 2;
        self.0.be16(self.1 - 2)
    }
    fn short(&mut self) -> Option<usize> {
        Some(match self.u8()? {
            253 => self.u16()?.into(),
            254 => usize::from(self.u8()?) + 506,
            255 => usize::from(self.u8()?) + 253,
            v => v.into(),
        })
    }
}

fn woff2(d: &[u8]) -> Option<Vec<u8>> {
    const NAMES: &[u8] = b"cmapheadhheahmtxmaxpnameOS/2postcvt fpgmglyflocaprepCFF VORGEBDTEBLCgasphdmxkernLTSHPCLTVDMXvheavmtxBASEGDEFGPOSGSUBEBSCJSTFMATHCBDTCBLCCOLRCPALSVG sbixacntavarbdatblocbslncvarfdscfeatfmtxfvargvarhstyjustlcarmortmorxopbdproptrakZapfSilfGlatGlocFeatSill";
    if d.be32(4)? == u32::from_be_bytes(*b"ttcf") {
        return None;
    }
    let count = usize::from(d.be16(12)?);
    let packed = d.be32(20)? as usize;
    let mut at = 48;
    let mut tables: Vec<([u8; 4], usize, bool)> = Vec::new();
    for _ in 0..count {
        let flags = d.u8(at)?;
        at += 1;
        let i = usize::from(flags & 63);
        let name: [u8; 4] = if i == 63 {
            at += 4;
            d.part(at - 4, 4)?.try_into().ok()?
        } else {
            NAMES.part(i * 4, 4)?.try_into().ok()?
        };
        let size = base128(d, &mut at)?;
        let outline = matches!(&name, b"glyf" | b"loca");
        // For the outlines the usual mark means the opposite.
        let changed = if outline {
            flags >> 6 == 0
        } else {
            flags >> 6 != 0
        };
        let size = if changed { base128(d, &mut at)? } else { size };
        tables.push((name, size, changed));
    }
    let mut body = Vec::new();
    brotli_decompressor::Decompressor::new(d.part(at, packed)?, 4096)
        .take(MAX)
        .read_to_end(&mut body)
        .ok()?;
    let mut done: Vec<([u8; 4], Vec<u8>)> = Vec::new();
    let mut from = 0;
    let mut sides = None;
    let mut widths: Option<(usize, &[u8])> = None;
    for (name, size, changed) in &tables {
        let table = body.part(from, *size)?;
        from += size;
        match (name, changed) {
            (b"glyf", true) => {
                let (glyf, loca, long, left) = outlines(table)?;
                done.push((*b"glyf", glyf));
                done.push((*b"loca", loca));
                sides = Some((long, left));
            }
            (b"loca", true) => {}
            (b"hmtx", true) => widths = Some((done.len(), table)),
            _ => done.push((*name, table.to_vec())),
        }
    }
    if let Some((at, table)) = widths {
        // The side bearings were left out, being the outlines' own edges.
        let hhea = &done.iter().find(|t| &t.0 == b"hhea")?.1;
        let full = usize::from(hhea.as_slice().be16(34)?);
        let left = &sides.as_ref()?.1;
        let flags = table.u8(0)?;
        let mut out = Vec::new();
        let rest = left.len().checked_sub(full)?;
        let mut stored = 1 + full * 2;
        for (i, &x) in left.iter().enumerate() {
            if i < full {
                out.extend_from_slice(table.part(1 + i * 2, 2)?);
            }
            let kept = if i < full {
                flags & 1 == 0
            } else {
                flags & 2 == 0
            };
            if kept {
                out.extend_from_slice(table.part(stored, 2)?);
                stored += 2;
            } else {
                out.extend(x.to_be_bytes());
            }
        }
        let _ = rest;
        done.insert(at, (*b"hmtx", out));
    }
    if let Some((long, _)) = sides {
        let head = &mut done.iter_mut().find(|t| &t.0 == b"head")?.1;
        *head.get_mut(51)? = long.into();
    }
    done.sort_by_key(|t| t.0);
    let mut font = d.part(4, 4)?.to_vec();
    font.extend((done.len() as u16).to_be_bytes());
    font.extend([0; 6]);
    let mut place = 12 + done.len() * 16;
    for (name, table) in &done {
        font.extend(name);
        font.extend([0; 4]);
        font.extend((place as u32).to_be_bytes());
        font.extend((table.len() as u32).to_be_bytes());
        place += table.len().next_multiple_of(4);
    }
    for (_, table) in done {
        font.extend(table);
        font.resize(font.len().next_multiple_of(4), 0);
    }
    Some(font)
}

type Outlines = (Vec<u8>, Vec<u8>, bool, Vec<i16>);

/// Puts outlines back together from streams of their counts, flags, points
/// and so on.
fn outlines(d: &[u8]) -> Option<Outlines> {
    let count = usize::from(d.be16(4)?);
    let long = d.be16(6)? != 0;
    let mut at = 36;
    let mut part = |i: usize| {
        let size = d.be32(8 + i * 4)? as usize;
        at += size;
        d.part(at - size, size)
    };
    let mut shapes = Stream(part(0)?, 0);
    let mut sizes = Stream(part(1)?, 0);
    let mut flags = Stream(part(2)?, 0);
    let mut points = Stream(part(3)?, 0);
    let mut joined = Stream(part(4)?, 0);
    let boxes = part(5)?;
    let mut code = Stream(part(6)?, 0);
    let map = count.div_ceil(32) * 4;
    let mut edges = Stream(boxes, map);
    let (mut glyf, mut places, mut left) = (Vec::new(), vec![0usize], Vec::new());
    for g in 0..count {
        let n = shapes.u16()?;
        let boxed = boxes.u8(g / 8)? >> (7 - g % 8) & 1 != 0;
        let mut x_low = 0;
        if n == 0xffff {
            // Made of other glyphs.
            glyf.extend(n.to_be_bytes());
            for i in 0..4 {
                let v = edges.u16()?;
                if i == 0 {
                    x_low = v as i16;
                }
                glyf.extend(v.to_be_bytes());
            }
            let mut coded = false;
            loop {
                let f = joined.u16()?;
                let mut size = 2 + if f & 1 != 0 { 4 } else { 2 };
                size += if f & 8 != 0 {
                    2
                } else if f & 0x40 != 0 {
                    4
                } else if f & 0x80 != 0 {
                    8
                } else {
                    0
                };
                glyf.extend(f.to_be_bytes());
                glyf.extend_from_slice(joined.0.part(joined.1, size)?);
                joined.1 += size;
                coded |= f & 0x100 != 0;
                if f & 0x20 == 0 {
                    break;
                }
            }
            if coded {
                let size = points.short()?;
                glyf.extend((size as u16).to_be_bytes());
                glyf.extend_from_slice(code.0.part(code.1, size)?);
                code.1 += size;
            }
        } else if n > 0 {
            let mut ends = Vec::new();
            let mut total = 0usize;
            for _ in 0..n {
                total += sizes.short()?;
                ends.push(total.checked_sub(1)? as u16);
            }
            if total > 65535 {
                return None;
            }
            let (mut on, mut xs, mut ys) = (Vec::new(), Vec::new(), Vec::new());
            let (mut x, mut y) = (0i32, 0i32);
            let (mut low, mut high) = ([i32::MAX; 2], [i32::MIN; 2]);
            for _ in 0..total {
                let f = flags.u8()?;
                on.push(f & 0x80 == 0);
                let f = i32::from(f & 0x7f);
                let mut b = || points.u8().map(i32::from);
                let sign = |f: i32, v: i32| if f & 1 != 0 { v } else { -v };
                let (dx, dy) = match f {
                    0..=9 => (0, sign(f, ((f & 14) << 7) + b()?)),
                    10..=19 => (sign(f, (((f - 10) & 14) << 7) + b()?), 0),
                    20..=83 => {
                        let (g, v) = (f - 20, b()?);
                        (
                            sign(f, 1 + (g & 0x30) + (v >> 4)),
                            sign(f >> 1, 1 + ((g & 0xc) << 2) + (v & 15)),
                        )
                    }
                    84..=119 => {
                        let g = f - 84;
                        (
                            sign(f, 1 + ((g / 12) << 8) + b()?),
                            sign(f >> 1, 1 + (((g % 12) >> 2) << 8) + b()?),
                        )
                    }
                    120..=123 => {
                        let (p, q, r) = (b()?, b()?, b()?);
                        (
                            sign(f, (p << 4) + (q >> 4)),
                            sign(f >> 1, ((q & 15) << 8) + r),
                        )
                    }
                    _ => {
                        let (p, q, r, s) = (b()?, b()?, b()?, b()?);
                        (sign(f, (p << 8) + q), sign(f >> 1, (r << 8) + s))
                    }
                };
                x += dx;
                y += dy;
                for (i, v) in [x, y].into_iter().enumerate() {
                    low[i] = low[i].min(v);
                    high[i] = high[i].max(v);
                }
                xs.extend((dx as i16).to_be_bytes());
                ys.extend((dy as i16).to_be_bytes());
            }
            let size = points.short()?;
            glyf.extend(n.to_be_bytes());
            for i in 0..4 {
                let own = [low[0], low[1], high[0], high[1]][i] as i16;
                let v = if boxed { edges.u16()? as i16 } else { own };
                if i == 0 {
                    x_low = v;
                }
                glyf.extend(v.to_be_bytes());
            }
            for e in ends {
                glyf.extend(e.to_be_bytes());
            }
            glyf.extend((size as u16).to_be_bytes());
            glyf.extend_from_slice(code.0.part(code.1, size)?);
            code.1 += size;
            glyf.extend(on.iter().map(|&o| u8::from(o)));
            glyf.extend(xs);
            glyf.extend(ys);
        }
        glyf.resize(glyf.len().next_multiple_of(4), 0);
        if glyf.len() as u64 > MAX {
            return None;
        }
        places.push(glyf.len());
        left.push(x_low);
    }
    let loca = if long {
        places
            .iter()
            .flat_map(|&p| (p as u32).to_be_bytes())
            .collect()
    } else {
        places
            .iter()
            .flat_map(|&p| ((p / 2) as u16).to_be_bytes())
            .collect()
    };
    Some((glyf, loca, long, left))
}

// ---- PostScript Type 1 ----

fn decrypt(d: &[u8], mut key: u16, skip: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(d.len());
    for &c in d {
        out.push(c ^ (key >> 8) as u8);
        key = (u16::from(c).wrapping_add(key))
            .wrapping_mul(52845)
            .wrapping_add(22719);
    }
    out.drain(..skip.min(out.len()));
    out
}

struct Type1 {
    subs: HashMap<usize, Vec<u8>>,
    glyphs: HashMap<String, Vec<u8>>,
}

struct Pen {
    path: String,
    at: [f64; 2],
    width: f64,
    stack: Vec<f64>,
    given: Vec<f64>,
    /// While a flex is described its points are only gathered.
    flex: Option<Vec<[f64; 2]>>,
    steps: u32,
}

impl Type1 {
    fn run(&self, code: &[u8], pen: &mut Pen, depth: u32) -> Option<bool> {
        let mut at = 0;
        while let Some(&b) = code.get(at) {
            at += 1;
            pen.steps += 1;
            if depth > 10 || pen.steps > 100_000 || pen.stack.len() > 256 {
                return None;
            }
            match b {
                32..=246 => pen.stack.push(f64::from(b) - 139.0),
                247..=250 => {
                    pen.stack
                        .push((f64::from(b) - 247.0) * 256.0 + f64::from(code.u8(at)?) + 108.0);
                    at += 1;
                }
                251..=254 => {
                    pen.stack
                        .push(-(f64::from(b) - 251.0) * 256.0 - f64::from(code.u8(at)?) - 108.0);
                    at += 1;
                }
                255 => {
                    pen.stack.push(f64::from(code.be32(at)? as i32));
                    at += 4;
                }
                10 => {
                    let n = pen.stack.pop()? as usize;
                    if self.run(self.subs.get(&n)?, pen, depth + 1)? {
                        return Some(true);
                    }
                }
                11 => return Some(false),
                14 => return Some(true),
                12 => {
                    let b = code.u8(at)?;
                    at += 1;
                    match b {
                        12 => {
                            let (y, x) = (pen.stack.pop()?, pen.stack.pop()?);
                            pen.stack.push(x / y);
                        }
                        16 => {
                            let (which, n) = (pen.stack.pop()? as i32, pen.stack.pop()? as usize);
                            let from = pen.stack.len().checked_sub(n)?;
                            pen.given = pen.stack.split_off(from);
                            match which {
                                1 => pen.flex = Some(Vec::new()),
                                0 => {
                                    let f = pen.flex.take()?;
                                    if let [_, a, b, c, d, e, g] = f[..] {
                                        for [p, q, r] in [[a, b, c], [d, e, g]] {
                                            let _ = write!(
                                                pen.path,
                                                "C{} {} {} {} {} {}",
                                                p[0], p[1], q[0], q[1], r[0], r[1]
                                            );
                                        }
                                        pen.at = g;
                                    }
                                    pen.given = vec![pen.at[1], pen.at[0]];
                                }
                                3 => pen.given = vec![3.0],
                                _ => {}
                            }
                        }
                        17 => {
                            let v = pen.given.pop().unwrap_or(0.0);
                            pen.stack.push(v);
                        }
                        7 => {
                            pen.width = *pen.stack.get(2)?;
                            pen.at = [pen.stack[0], pen.stack[1]];
                            pen.stack.clear();
                        }
                        33 => {
                            pen.at = [*pen.stack.first()?, *pen.stack.get(1)?];
                            pen.stack.clear();
                        }
                        _ => pen.stack.clear(),
                    }
                }
                _ => {
                    let s = std::mem::take(&mut pen.stack);
                    let v = |i: usize| s.get(i).copied().unwrap_or(0.0);
                    match b {
                        13 => {
                            pen.at = [v(0), 0.0];
                            pen.width = v(1);
                        }
                        21 | 22 | 4 => {
                            let d = match b {
                                21 => [v(0), v(1)],
                                22 => [v(0), 0.0],
                                _ => [0.0, v(0)],
                            };
                            pen.at = [pen.at[0] + d[0], pen.at[1] + d[1]];
                            match &mut pen.flex {
                                Some(f) => f.push(pen.at),
                                None => {
                                    let _ = write!(pen.path, "M{} {}", pen.at[0], pen.at[1]);
                                }
                            }
                        }
                        5..=7 => {
                            let d = match b {
                                5 => [v(0), v(1)],
                                6 => [v(0), 0.0],
                                _ => [0.0, v(0)],
                            };
                            pen.at = [pen.at[0] + d[0], pen.at[1] + d[1]];
                            let _ = write!(pen.path, "L{} {}", pen.at[0], pen.at[1]);
                        }
                        8 | 30 | 31 => {
                            let d = match b {
                                8 => [v(0), v(1), v(2), v(3), v(4), v(5)],
                                30 => [0.0, v(0), v(1), v(2), v(3), 0.0],
                                _ => [v(0), 0.0, v(1), v(2), 0.0, v(3)],
                            };
                            let _ = write!(pen.path, "C");
                            for p in d.chunks_exact(2) {
                                pen.at = [pen.at[0] + p[0], pen.at[1] + p[1]];
                                let _ = write!(pen.path, "{} {} ", pen.at[0], pen.at[1]);
                            }
                        }
                        9 => pen.path.push('Z'),
                        _ => {}
                    }
                }
            }
        }
        Some(false)
    }
}

const SAMPLE: [(f64, &str); 7] = [
    (72.0, "ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
    (72.0, "abcdefghijklmnopqrstuvwxyz"),
    (72.0, "0123456789 !?&@#$%()[]{}.,:;"),
    (96.0, "The quick brown fox jumps"),
    (64.0, "over the lazy dog. Sphinx of black quartz,"),
    (
        48.0,
        "judge my vow. Pack my box with five dozen liquor jugs.",
    ),
    (32.0, "How vexingly quick daft zebras jump! 1234567890"),
];

fn glyph_name(c: char) -> String {
    const NAMES: [(char, &str); 32] = [
        (' ', "space"),
        ('0', "zero"),
        ('1', "one"),
        ('2', "two"),
        ('3', "three"),
        ('4', "four"),
        ('5', "five"),
        ('6', "six"),
        ('7', "seven"),
        ('8', "eight"),
        ('9', "nine"),
        ('!', "exclam"),
        ('?', "question"),
        ('&', "ampersand"),
        ('@', "at"),
        ('#', "numbersign"),
        ('$', "dollar"),
        ('%', "percent"),
        ('(', "parenleft"),
        (')', "parenright"),
        ('[', "bracketleft"),
        (']', "bracketright"),
        ('{', "braceleft"),
        ('}', "braceright"),
        ('.', "period"),
        (',', "comma"),
        (':', "colon"),
        (';', "semicolon"),
        ('-', "hyphen"),
        ('+', "plus"),
        ('*', "asterisk"),
        ('/', "slash"),
    ];
    NAMES
        .iter()
        .find(|n| n.0 == c)
        .map_or_else(|| c.to_string(), |n| n.1.to_string())
}

/// A sample of a Type 1 font, as SVG.
pub(crate) fn type1(d: &[u8]) -> Option<String> {
    // The binary form cuts the file into marked pieces.
    let mut data = Vec::new();
    if d.u8(0)? == 0x80 {
        let mut at = 0;
        while matches!(d.u8(at + 1), Some(1 | 2)) {
            let size = d.le32(at + 2)? as usize;
            data.extend_from_slice(d.part(at + 6, size)?);
            at += 6 + size;
        }
    } else {
        data.extend_from_slice(d);
    }
    if !data.starts_with(b"%!") {
        return None;
    }
    let at = memchr::memmem::find(&data, b"eexec")? + 5;
    let clear = String::from_utf8_lossy(&data[..at]).into_owned();
    let mut secret = data[at..].trim_ascii_start().to_vec();
    if secret.get(..4)?.iter().all(u8::is_ascii_hexdigit) {
        let digits: Vec<u8> = secret
            .iter()
            .filter_map(|&c| (c as char).to_digit(16).map(|v| v as u8))
            .collect();
        secret = digits.chunks_exact(2).map(|p| p[0] << 4 | p[1]).collect();
    }
    let p = decrypt(&secret, 55665, 4);
    let after = |text: &str, key: &str| -> Option<String> {
        Some(text.split(key).nth(1)?.trim_start().to_string())
    };
    let skip = memchr::memmem::find(&p, b"/lenIV")
        .and_then(|at| {
            String::from_utf8_lossy(p.get(at + 6..at + 12)?)
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })
        .unwrap_or(4);
    let mut font = Type1 {
        subs: HashMap::new(),
        glyphs: HashMap::new(),
    };
    // Both lists give a length, a word such as "RD", one space and the bytes.
    let glyphs_at = memchr::memmem::find(&p, b"/CharStrings")?;
    let mut words: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    while at < p.len() {
        if p[at].is_ascii_whitespace() {
            at += 1;
            continue;
        }
        let end = p[at..]
            .iter()
            .position(u8::is_ascii_whitespace)
            .map_or(p.len(), |n| at + n);
        let word = &p[at..end];
        words.push((at, end));
        at = end;
        if matches!(word, b"RD" | b"-|") && words.len() >= 3 {
            let text = |n: usize| {
                words
                    .get(words.len() - n)
                    .map(|w| String::from_utf8_lossy(&p[w.0..w.1]).into_owned())
            };
            let (key, size) = (text(3)?, text(2)?);
            let Ok(size) = size.parse::<usize>() else {
                continue;
            };
            let Some(body) = p.part(end + 1, size) else {
                break;
            };
            let code = decrypt(body, 4330, skip);
            if let Some(name) = key.strip_prefix('/') {
                font.glyphs.insert(name.to_string(), code);
            } else if at < glyphs_at {
                font.subs.insert(key.parse().ok()?, code);
            }
            at = end + 1 + size;
        }
    }
    let matrix = after(&clear, "/FontMatrix").and_then(|m| {
        m.trim_start_matches(['[', '{'])
            .split_whitespace()
            .next()?
            .parse::<f64>()
            .ok()
    });
    let em = matrix.filter(|&m| m > 0.0).unwrap_or(0.001);
    let name = after(&clear, "/FontName").map(|n| {
        n.split_whitespace()
            .next()
            .unwrap_or("")
            .trim_matches('/')
            .to_string()
    });
    let mut out = String::from(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="1600" height="1100"><rect width="1600" height="1100" fill="#fff"/>"##,
    );
    let title = name.unwrap_or_default();
    // A font of symbols has none of these letters: show what it does have.
    let letters = font.glyphs.contains_key("A") && font.glyphs.contains_key("a");
    let mut symbols: Vec<&String> = font.glyphs.keys().filter(|k| *k != ".notdef").collect();
    symbols.sort();
    let mut lines: Vec<(f64, Vec<String>)> = Vec::new();
    if letters {
        lines.push((90.0, title.chars().map(glyph_name).collect()));
        lines.extend(
            SAMPLE
                .iter()
                .map(|(s, t)| (*s, t.chars().map(glyph_name).collect())),
        );
    } else {
        lines.extend(
            symbols
                .chunks(18)
                .take(11)
                .map(|c| (72.0, c.iter().map(|s| s.to_string()).collect())),
        );
    }
    let mut y = 30.0;
    for (size, names) in lines {
        y += size * 1.35;
        let mut x = 60.0;
        for name in names {
            let Some(code) = font.glyphs.get(&name) else {
                continue;
            };
            let mut pen = Pen {
                path: String::new(),
                at: [0.0; 2],
                width: 0.0,
                stack: Vec::new(),
                given: Vec::new(),
                flex: None,
                steps: 0,
            };
            font.run(code, &mut pen, 0);
            let scale = size * em;
            if pen.path.starts_with('M') {
                let _ = write!(
                    out,
                    r##"<path transform="translate({x:.2} {y:.2}) scale({scale} -{scale})" d="{}" fill="#111"/>"##,
                    pen.path
                );
            }
            x += pen.width * scale + if letters { 0.0 } else { 12.0 };
        }
    }
    out.push_str("</svg>");
    Some(out)
}

/// A sample of a font made of dots.
/// By code: width to the next, box (width, height, x, y), and rows of dots.
type Dots = HashMap<u32, (i32, [i32; 4], Vec<u32>)>;

/// Windows' bitmap fonts: one alone, or several sizes in a 16-bit library.
pub(crate) fn fnt(d: &[u8]) -> Option<image::DynamicImage> {
    if !d.starts_with(b"MZ") {
        return one_fnt(d);
    }
    let head = d.le32(60)? as usize;
    if d.part(head, 2)? != b"NE" {
        return None;
    }
    let table = head + usize::from(d.le16(head + 36)?);
    let shift = u32::from(d.le16(table)?).min(16);
    let mut at = table + 2;
    let mut best: Option<&[u8]> = None;
    loop {
        let (kind, count) = (d.le16(at)?, usize::from(d.le16(at + 2)?));
        if kind == 0 {
            break;
        }
        at += 8;
        for i in 0..count {
            let entry = at + i * 12;
            let from = usize::from(d.le16(entry)?) << shift;
            let size = usize::from(d.le16(entry + 2)?) << shift;
            let font = d.get(from..(from + size).min(d.len()))?;
            // The largest shows the most.
            let tall = |f: &[u8]| f.le16(88).filter(|&h| h <= 32);
            if kind == 0x8008 && best.is_none_or(|b| tall(b) < tall(font)) {
                best = Some(font);
            }
        }
        at += count * 12;
    }
    one_fnt(best?)
}

fn one_fnt(d: &[u8]) -> Option<image::DynamicImage> {
    let version = d.le16(0)?;
    if !matches!(version, 0x200 | 0x300) || d.le16(66)? & 1 != 0 {
        return None;
    }
    let (up, tall) = (i32::from(d.le16(74)?), i32::from(d.le16(88)?));
    let (first, last) = (d.u8(95)?, d.u8(96)?);
    let mut glyphs = Dots::new();
    for (i, code) in (first..=last).enumerate() {
        let (wide, from) = if version == 0x300 {
            (d.le16(148 + i * 6)?, d.le32(150 + i * 6)? as usize)
        } else {
            (d.le16(118 + i * 4)?, d.le16(120 + i * 4)?.into())
        };
        // Strips eight dots wide, each from top to bottom.
        let strips = usize::from(wide).div_ceil(8).min(4);
        let high = tall.clamp(0, 256) as usize;
        let rows = (0..high)
            .map(|y| {
                (0..strips).fold(0, |v, s| {
                    let b = d.u8(from + s * high + y).unwrap_or(0);
                    v | u32::from(b) << (24 - 8 * s)
                })
            })
            .collect();
        let size = [wide.into(), tall, 0, up - tall];
        glyphs.insert(code.into(), (wide.into(), size, rows));
    }
    sheet(&glyphs, up, tall - up)
}

pub(crate) fn bdf(d: &[u8]) -> Option<image::DynamicImage> {
    let text = String::from_utf8_lossy(d);
    if !text.starts_with("STARTFONT") {
        return None;
    }
    let mut glyphs = Dots::new();
    let (mut code, mut step, mut size, mut rows) = (0, 0, [0; 4], None::<Vec<u32>>);
    let (mut up, mut down) = (0, 0);
    for line in text.lines() {
        let mut w = line.split_whitespace();
        let key = w.next().unwrap_or("");
        let mut n = || w.next().and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
        match key {
            "ENCODING" => code = n().max(0) as u32,
            "DWIDTH" => step = n(),
            "BBX" => size = [n(), n(), n(), n()],
            "BITMAP" => rows = Some(Vec::new()),
            "ENDCHAR" => {
                up = up.max(size[1].saturating_add(size[3]));
                down = down.max(-size[3]);
                glyphs.insert(code, (step, size, rows.take().unwrap_or_default()));
            }
            _ => {
                if let Some(rows) = &mut rows {
                    let digits = key.len().min(8);
                    let v = u32::from_str_radix(key.get(..digits)?, 16).ok()?;
                    rows.push(v << (32 - 4 * digits.max(1)));
                }
            }
        }
    }
    sheet(&glyphs, up, down)
}

/// The sample, in letters made of dots.
fn sheet(glyphs: &Dots, up: i32, down: i32) -> Option<image::DynamicImage> {
    // A font of symbols has few of these letters: show what it does have.
    let known = |t: &str| {
        t.chars()
            .filter(|&c| c != ' ' && glyphs.contains_key(&(c as u32)))
            .count()
    };
    let mut lines: Vec<Vec<u32>> = SAMPLE
        .iter()
        .map(|(_, t)| t.chars().map(u32::from).collect())
        .collect();
    if SAMPLE.iter().map(|(_, t)| known(t)).sum::<usize>() < 100 {
        let mut all: Vec<u32> = glyphs.keys().copied().collect();
        all.sort_unstable();
        lines = all.chunks(16).take(16).map(<[u32]>::to_vec).collect();
    }
    let high = (up + down).clamp(1, 200);
    let wide = lines
        .iter()
        .map(|l| {
            l.iter()
                .filter_map(|c| glyphs.get(c))
                .map(|g| g.0.clamp(0, 200))
                .sum::<i32>()
        })
        .max()?;
    if wide == 0 {
        return None;
    }
    let (w, h) = (wide + 16, (high + 4) * lines.len() as i32 + 12);
    let mut out = image::RgbaImage::from_pixel(w as u32, h as u32, image::Rgba([255; 4]));
    for (i, line) in lines.iter().enumerate() {
        let mut x = 8;
        let base = 8 + (high + 4) * i as i32 + up;
        for (step, [_, tall, dx, dy], rows) in line.iter().filter_map(|c| glyphs.get(c)) {
            for (r, row) in rows.iter().enumerate() {
                for c in 0..32 {
                    let (px, py) = (x + dx + c, base - dy - tall + r as i32);
                    if row >> (31 - c) & 1 != 0 && px >= 0 && py >= 0 && px < w && py < h {
                        out.put_pixel(px as u32, py as u32, image::Rgba([17, 17, 17, 255]));
                    }
                }
            }
            x += (*step).clamp(0, 200);
        }
    }
    let times = (1600 / w).clamp(1, 8) as u32;
    let out = image::imageops::resize(
        &out,
        w as u32 * times,
        h as u32 * times,
        image::imageops::FilterType::Nearest,
    );
    Some(image::DynamicImage::ImageRgba8(out))
}
