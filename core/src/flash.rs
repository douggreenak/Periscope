//! Flash animations: one frame of them, redrawn as SVG. Nothing in them is run.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::io::Read;

use crate::bytes::Bytes;
use crate::metafile::{base64, escape};

const LIMIT: u64 = 256 * 1024 * 1024;
/// Shapes may be used inside one another; this ends a file that overdoes it.
const MAX_SVG: usize = 48 * 1024 * 1024;

type Turn = [f64; 6];
const STILL: Turn = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

struct Bits<'a> {
    d: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn take(&mut self, n: u32) -> Option<u32> {
        let mut v = 0u32;
        if n > 32 {
            return None;
        }
        for _ in 0..n {
            v = v << 1 | u32::from(self.d.u8(self.at / 8)? >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Some(v)
    }
    fn signed(&mut self, n: u32) -> Option<i32> {
        let v = self.take(n)?;
        Some(if n == 0 {
            0
        } else {
            (v << (32 - n)) as i32 >> (32 - n)
        })
    }
    fn flag(&mut self) -> Option<bool> {
        Some(self.take(1)? == 1)
    }
    fn align(&mut self) {
        self.at = self.at.next_multiple_of(8);
    }
    fn byte(&mut self) -> Option<u8> {
        self.align();
        self.at += 8;
        self.d.u8(self.at / 8 - 1)
    }
    fn short(&mut self) -> Option<u16> {
        Some(u16::from(self.byte()?) | u16::from(self.byte()?) << 8)
    }
    fn text(&mut self) -> Option<String> {
        let mut out = Vec::new();
        loop {
            match self.byte()? {
                0 => return Some(String::from_utf8_lossy(&out).into_owned()),
                b => out.push(b),
            }
        }
    }
    fn rect(&mut self) -> Option<[i32; 4]> {
        self.align();
        let n = self.take(5)?;
        let r = [
            self.signed(n)?,
            self.signed(n)?,
            self.signed(n)?,
            self.signed(n)?,
        ];
        self.align();
        Some(r)
    }
    fn turn(&mut self) -> Option<Turn> {
        self.align();
        let mut m = STILL;
        for pair in [[0, 3], [1, 2]] {
            if self.flag()? {
                let n = self.take(5)?;
                for i in pair {
                    m[i] = f64::from(self.signed(n)?) / 65536.0;
                }
            }
        }
        let n = self.take(5)?;
        m[4] = self.signed(n)?.into();
        m[5] = self.signed(n)?.into();
        self.align();
        Some(m)
    }
    fn colour(&mut self, alpha: bool) -> Option<[u8; 4]> {
        let c = [self.byte()?, self.byte()?, self.byte()?];
        Some([c[0], c[1], c[2], if alpha { self.byte()? } else { 255 }])
    }
    /// How a colour changes: only how clear it gets is used.
    fn change(&mut self, alpha: bool) -> Option<f64> {
        self.align();
        let (adds, times) = (self.flag()?, self.flag()?);
        let n = self.take(4)?;
        let count = if alpha { 4 } else { 3 };
        let mut clear = 1.0;
        if times {
            for i in 0..count {
                let v = self.signed(n)?;
                if i == 3 {
                    clear = (f64::from(v) / 256.0).clamp(0.0, 1.0);
                }
            }
        }
        if adds {
            for _ in 0..count {
                self.signed(n)?;
            }
        }
        self.align();
        Some(clear)
    }
}

fn times(m: &Turn) -> String {
    format!(
        "matrix({} {} {} {} {} {})",
        m[0], m[1], m[2], m[3], m[4], m[5]
    )
}

fn ink(name: &str, c: [u8; 4]) -> String {
    let mut s = format!(r##" {name}="#{:02x}{:02x}{:02x}""##, c[0], c[1], c[2]);
    if c[3] < 255 {
        let _ = write!(s, r#" {name}-opacity="{:.3}""#, f64::from(c[3]) / 255.0);
    }
    s
}

#[derive(Clone)]
struct Placed {
    id: u16,
    turn: Turn,
    clear: f64,
    clip: u16,
}

type Frame = BTreeMap<u16, Placed>;

enum Thing {
    /// Finished drawing, and its outline alone for when it is a mask.
    Drawn(String, String),
    Group(Frame),
    /// A font's shapes, and their size.
    Font(Vec<String>, f64),
}

struct Film {
    things: HashMap<u16, Thing>,
    /// Pictures, as data for an `image`, with their size.
    pictures: HashMap<u16, (String, u32, u32)>,
    defs: String,
    made: usize,
    tables: Vec<u8>,
}

pub(crate) fn svg(d: &[u8]) -> Option<String> {
    let mut body = Vec::new();
    match d.part(0, 3)? {
        b"FWS" => body.extend_from_slice(d.get(8..)?),
        b"CWS" => {
            let _ = flate2::read::ZlibDecoder::new(d.get(8..)?)
                .take(LIMIT)
                .read_to_end(&mut body);
        }
        b"ZWS" => {
            // An LZMA stream whose header leaves out its size.
            let mut packed = d.part(12, 5)?.to_vec();
            packed.extend(u64::MAX.to_le_bytes());
            packed.extend_from_slice(d.get(17..)?);
            let _ = lzma_rust2::LzmaReader::new_mem_limit(packed.as_slice(), 256 * 1024, None)
                .ok()?
                .take(LIMIT)
                .read_to_end(&mut body);
        }
        _ => return None,
    }
    let mut b = Bits { d: &body, at: 0 };
    let [left, right, top, bottom] = b.rect()?;
    let start = b.at / 8 + 4;
    let (w, h) = (right.checked_sub(left)?, bottom.checked_sub(top)?);
    if w <= 0 || h <= 0 {
        return None;
    }
    let mut film = Film {
        things: HashMap::new(),
        pictures: HashMap::new(),
        defs: String::new(),
        made: 0,
        tables: Vec::new(),
    };
    let mut back = [255; 4];
    let frame = film.frames(body.get(start..)?, &mut back, 0);
    let mut out = String::new();
    film.draw(&frame, &mut out, 0);
    Some(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{}" height="{}" viewBox="{left} {top} {w} {h}"><defs>{}</defs><rect x="{left}" y="{top}" width="{w}" height="{h}"{}/>{out}</svg>"#,
        f64::from(w) / 20.0,
        f64::from(h) / 20.0,
        film.defs,
        ink("fill", back),
    ))
}

impl Film {
    /// Reads what is defined, and returns the frame with the most in it: the
    /// first is often empty, or a notice that the rest is loading.
    fn frames(&mut self, d: &[u8], back: &mut [u8; 4], depth: usize) -> Frame {
        let (mut now, mut best) = (Frame::new(), Frame::new());
        let mut at = 0;
        let mut shown = 0;
        while let Some(head) = d.le16(at) {
            let (kind, mut size) = (head >> 6, usize::from(head & 63));
            at += 2;
            if size == 63 {
                let Some(long) = d.le32(at) else { break };
                size = long as usize;
                at += 4;
            }
            let end = at.saturating_add(size).min(d.len());
            let body = &d[at..end];
            at = end;
            match kind {
                0 => break,
                1 => {
                    shown += 1;
                    if now.len() > best.len() {
                        best.clone_from(&now);
                    }
                    if shown > 5000 {
                        break;
                    }
                }
                4 | 26 | 70 => {
                    place(body, kind, &mut now);
                }
                5 | 28 => {
                    let depth = if kind == 5 {
                        body.le16(2)
                    } else {
                        body.le16(0)
                    };
                    now.remove(&depth.unwrap_or(0));
                }
                9 if body.len() >= 3 => *back = [body[0], body[1], body[2], 255],
                39 if depth < 8 => {
                    if let Some(id) = body.le16(0) {
                        let inside =
                            self.frames(body.get(4..).unwrap_or_default(), &mut [0; 4], depth + 1);
                        self.things.insert(id, Thing::Group(inside));
                    }
                }
                _ => {
                    self.define(kind, body);
                }
            }
        }
        if now.len() > best.len() {
            best = now;
        }
        best
    }

    fn define(&mut self, kind: u16, d: &[u8]) -> Option<()> {
        if self.defs.len() > MAX_SVG {
            return None;
        }
        let id = d.le16(0)?;
        let mut b = Bits { d, at: 16 };
        match kind {
            2 | 22 | 32 | 83 => {
                b.rect()?;
                if kind == 83 {
                    b.rect()?;
                    b.byte()?;
                }
                let version = match kind {
                    2 => 1,
                    22 => 2,
                    32 => 3,
                    _ => 4,
                };
                let (drawn, outline) = self.shape(&mut b, version)?;
                self.things.insert(id, Thing::Drawn(drawn, outline));
            }
            6 | 21 | 35 | 90 => {
                let from = match kind {
                    35 => 6,
                    90 => 8,
                    _ => 2,
                };
                let mut body = d.get(from..)?;
                let mut alpha = &[][..];
                if from > 2 {
                    (body, alpha) = body.split_at_checked(d.le32(2)? as usize)?;
                }
                let picture = if body.starts_with(&[0xff, 0xd8]) || body.starts_with(&[0xff, 0xd9])
                {
                    let mut whole = if kind == 6 {
                        self.tables.clone()
                    } else {
                        Vec::new()
                    };
                    whole.extend_from_slice(body);
                    image::load_from_memory_with_format(&joined(&whole), image::ImageFormat::Jpeg)
                } else {
                    image::load_from_memory(body)
                };
                let mut picture = picture.ok()?.into_rgba8();
                let mut clear = Vec::new();
                let _ = flate2::read::ZlibDecoder::new(alpha)
                    .take(LIMIT)
                    .read_to_end(&mut clear);
                for (p, a) in picture.pixels_mut().zip(clear) {
                    p[3] = a;
                }
                self.keep(id, &picture);
            }
            8 => self.tables = d.to_vec(),
            20 | 36 => {
                let p = lossless(d, kind == 36)?;
                self.keep(id, &p);
            }
            10 | 48 | 75 => {
                let shapes = font(d, kind)?;
                let size = if kind == 75 { 20_480.0 } else { 1024.0 };
                self.things.insert(id, Thing::Font(shapes, size));
            }
            11 | 33 => {
                let drawn = self.text(&mut b, kind == 33)?;
                self.things.insert(id, Thing::Drawn(drawn, String::new()));
            }
            37 => {
                let drawn = field(&mut b)?;
                self.things.insert(id, Thing::Drawn(drawn, String::new()));
            }
            7 | 34 => {
                // A button as it is before anyone touches it.
                b.at = if kind == 34 { 40 } else { 16 };
                let mut inside = Frame::new();
                loop {
                    let flags = b.byte()?;
                    if flags == 0 {
                        break;
                    }
                    let (id, depth, turn) = (b.short()?, b.short()?, b.turn()?);
                    let clear = if kind == 34 { b.change(true)? } else { 1.0 };
                    if flags & 1 != 0 {
                        inside.insert(
                            depth,
                            Placed {
                                id,
                                turn,
                                clear,
                                clip: 0,
                            },
                        );
                    }
                    if flags & 0x30 != 0 {
                        break;
                    }
                }
                self.things.insert(id, Thing::Group(inside));
            }
            _ => {}
        }
        Some(())
    }

    fn keep(&mut self, id: u16, p: &image::RgbaImage) -> Option<()> {
        let mut data = std::io::Cursor::new(Vec::new());
        p.write_to(&mut data, image::ImageFormat::Png).ok()?;
        let data = format!("data:image/png;base64,{}", base64(data.get_ref()));
        self.pictures.insert(id, (data, p.width(), p.height()));
        Some(())
    }

    fn fill(&mut self, b: &mut Bits, version: u8) -> Option<String> {
        let kind = b.byte()?;
        match kind {
            0 => Some(ink("fill", b.colour(version >= 3)?)),
            0x10 | 0x12 | 0x13 => {
                let m = b.turn()?;
                let count = b.byte()? & 15;
                let mut stops = String::new();
                for _ in 0..count {
                    let at = f64::from(b.byte()?) / 255.0;
                    let c = b.colour(version >= 3)?;
                    let _ = write!(
                        stops,
                        r#"<stop offset="{at:.3}"{}/>"#,
                        ink("stop", c).replacen("stop=", "stop-color=", 1)
                    );
                }
                if kind == 0x13 {
                    b.short()?;
                }
                self.made += 1;
                let n = self.made;
                let (tag, shape) = if kind == 0x10 {
                    ("linearGradient", r#"x1="-16384" x2="16384" y1="0" y2="0""#)
                } else {
                    ("radialGradient", r#"cx="0" cy="0" r="16384""#)
                };
                let _ = write!(
                    self.defs,
                    r#"<{tag} id="g{n}" gradientUnits="userSpaceOnUse" {shape} gradientTransform="{}">{stops}</{tag}>"#,
                    times(&m)
                );
                Some(format!(r##" fill="url(#g{n})""##))
            }
            0x40..=0x43 => {
                let id = b.short()?;
                let m = b.turn()?;
                let Some((data, w, h)) = self.pictures.get(&id) else {
                    return Some(r#" fill="none""#.into());
                };
                if self.defs.len() + data.len() > MAX_SVG {
                    return None;
                }
                self.made += 1;
                let n = self.made;
                let _ = write!(
                    self.defs,
                    r#"<pattern id="g{n}" patternUnits="userSpaceOnUse" width="{w}" height="{h}" patternTransform="{}"><image width="{w}" height="{h}" xlink:href="{data}"/></pattern>"#,
                    times(&m)
                );
                Some(format!(r##" fill="url(#g{n})""##))
            }
            _ => None,
        }
    }

    fn styles(&mut self, b: &mut Bits, version: u8) -> Option<(Vec<String>, Vec<String>)> {
        let count = |b: &mut Bits| {
            let n = b.byte()?;
            Some(if n == 255 { b.short()? } else { n.into() })
        };
        let fills = (0..count(b)?)
            .map(|_| self.fill(b, version))
            .collect::<Option<Vec<_>>>()?;
        let mut lines = Vec::new();
        for _ in 0..count(b)? {
            let width = b.short()?.max(20);
            let mut style = String::new();
            let mut ends = "round";
            if version >= 4 {
                let flags = b.short()?;
                if flags >> 4 & 3 == 2 {
                    b.short()?;
                }
                if flags >> 6 & 3 == 1 {
                    ends = "butt";
                }
                if flags & 8 != 0 {
                    style = self.fill(b, version)?.replacen("fill", "stroke", 2);
                }
            }
            if style.is_empty() {
                style = ink("stroke", b.colour(version >= 3)?);
            }
            lines.push(format!(
                r#"{style} stroke-width="{width}" stroke-linecap="{ends}" stroke-linejoin="round""#
            ));
        }
        Some((fills, lines))
    }

    fn shape(&mut self, b: &mut Bits, version: u8) -> Option<(String, String)> {
        let (mut fills, mut lines) = self.styles(b, version)?;
        let mut out = String::new();
        let mut outline = String::new();
        let mut edges = Edges::default();
        let mut sizes = (b.take(4)?, b.take(4)?);
        let mut now = [0usize; 3];
        let mut at = (0i32, 0i32);
        loop {
            let Some(change) = edge(b, &mut at, now, &mut edges)? else {
                continue;
            };
            if change == 0 {
                break;
            }
            if change & 1 != 0 {
                let n = b.take(5)?;
                at = (b.signed(n)?, b.signed(n)?);
            }
            if change & 2 != 0 {
                now[0] = b.take(sizes.0)? as usize;
            }
            if change & 4 != 0 {
                now[1] = b.take(sizes.0)? as usize;
            }
            if change & 8 != 0 {
                now[2] = b.take(sizes.1)? as usize;
            }
            if change & 16 != 0 {
                std::mem::take(&mut edges).draw(&fills, &lines, &mut out, &mut outline);
                (fills, lines) = self.styles(b, version)?;
                sizes = (b.take(4)?, b.take(4)?);
                now = [0; 3];
            }
            if out.len() > MAX_SVG {
                return None;
            }
        }
        edges.draw(&fills, &lines, &mut out, &mut outline);
        Some((out, outline))
    }

    fn text(&self, b: &mut Bits, alpha: bool) -> Option<String> {
        b.rect()?;
        let whole = b.turn()?;
        let (glyph, step) = (b.byte()?.into(), b.byte()?.into());
        let mut out = format!(r#"<g transform="{}">"#, times(&whole));
        let (mut font, mut size) = (0, 240.0);
        let mut colour = [0, 0, 0, 255];
        let (mut x, mut y) = (0i32, 0i32);
        loop {
            let flags = b.byte()?;
            if flags == 0 {
                break;
            }
            if flags & 8 != 0 {
                font = b.short()?;
            }
            if flags & 4 != 0 {
                colour = b.colour(alpha)?;
            }
            if flags & 1 != 0 {
                x = (b.short()? as i16).into();
            }
            if flags & 2 != 0 {
                y = (b.short()? as i16).into();
            }
            if flags & 8 != 0 {
                size = b.short()?.into();
            }
            let count = b.byte()?;
            for _ in 0..count {
                let (g, by) = (b.take(glyph)?, b.signed(step)?);
                if let Some(Thing::Font(shapes, whole)) = self.things.get(&font) {
                    if let Some(shape) = shapes.get(g as usize).filter(|s| !s.is_empty()) {
                        let s = size / whole;
                        let _ = write!(
                            out,
                            r#"<path transform="matrix({s:.5} 0 0 {s:.5} {x} {y})" d="{shape}"{}/>"#,
                            ink("fill", colour)
                        );
                    }
                }
                x = x.saturating_add(by);
            }
            if out.len() > MAX_SVG {
                return None;
            }
        }
        Some(out + "</g>")
    }

    fn draw(&self, frame: &Frame, out: &mut String, depth: usize) {
        if depth > 12 {
            return;
        }
        // Masks reach up to a height of their own.
        let mut open: Vec<u16> = Vec::new();
        for (&height, p) in frame {
            while open.last().is_some_and(|&h| height > h) {
                open.pop();
                out.push_str("</g>");
            }
            if out.len() > MAX_SVG {
                break;
            }
            let thing = self.things.get(&p.id);
            if p.clip > 0 {
                if let Some(Thing::Drawn(_, outline)) = thing {
                    let n = out.len();
                    let _ = write!(
                        out,
                        r##"<clipPath id="c{depth}x{n}"><path transform="{}" clip-rule="evenodd" d="{outline}"/></clipPath><g clip-path="url(#c{depth}x{n})">"##,
                        times(&p.turn)
                    );
                    open.push(p.clip);
                }
                continue;
            }
            let _ = write!(out, r#"<g transform="{}""#, times(&p.turn));
            if p.clear < 1.0 {
                let _ = write!(out, r#" opacity="{:.3}""#, p.clear);
            }
            out.push('>');
            match thing {
                Some(Thing::Drawn(s, _)) if out.len() + s.len() <= MAX_SVG => out.push_str(s),
                Some(Thing::Group(inside)) => self.draw(inside, out, depth + 1),
                _ => {}
            }
            out.push_str("</g>");
        }
        for _ in open {
            out.push_str("</g>");
        }
    }
}

/// JPEGs here may begin with a stray end, or be tables and picture in turn.
fn joined(d: &[u8]) -> Vec<u8> {
    let mut out = vec![0xff, 0xd8];
    let mut at = 0;
    while let Some(mark) = d.be16(at) {
        match mark {
            0xffd8 | 0xffd9 => at += 2,
            0xffda => break,
            _ => {
                let size = 2 + usize::from(d.be16(at + 2).unwrap_or(0)).max(2);
                out.extend_from_slice(d.part(at, size).unwrap_or_default());
                at += size;
            }
        }
    }
    out.extend_from_slice(d.get(at..).unwrap_or_default());
    out
}

fn lossless(d: &[u8], alpha: bool) -> Option<image::RgbaImage> {
    let kind = d.u8(2)?;
    let (w, h) = (usize::from(d.le16(3)?), usize::from(d.le16(5)?));
    let (count, from) = if kind == 3 {
        (usize::from(d.u8(7)?) + 1, 8)
    } else {
        (0, 7)
    };
    let mut p = Vec::new();
    let _ = flate2::read::ZlibDecoder::new(d.get(from..)?)
        .take(LIMIT)
        .read_to_end(&mut p);
    let each = if alpha { 4 } else { 3 };
    let line = match kind {
        3 => w.next_multiple_of(4),
        4 => (w * 2).next_multiple_of(4),
        5 => w * 4,
        _ => return None,
    };
    if w == 0 || h == 0 || p.is_empty() {
        return None;
    }
    // Colours are stored already darkened by how clear they are.
    let clear = |c: [u8; 4]| {
        let a = u32::from(c[3]);
        if !alpha || a == 0 || a == 255 {
            return c;
        }
        let up = |v: u8| (u32::from(v) * 255 / a).min(255) as u8;
        [up(c[0]), up(c[1]), up(c[2]), c[3]]
    };
    Some(image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
        let (x, y) = (x as usize, y as usize);
        let one = || {
            let row = count * each + y * line;
            Some(match kind {
                3 => {
                    let i = usize::from(p.u8(row + x)?) * each;
                    [
                        p.u8(i)?,
                        p.u8(i + 1)?,
                        p.u8(i + 2)?,
                        if alpha { p.u8(i + 3)? } else { 255 },
                    ]
                }
                4 => {
                    let v = p.be16(row + x * 2)?;
                    let five = |by: u16| ((v >> by & 31) * 255 / 31) as u8;
                    [five(10), five(5), five(0), 255]
                }
                _ => {
                    let c = p.part(row + x * 4, 4)?;
                    [c[1], c[2], c[3], if alpha { c[0] } else { 255 }]
                }
            })
        };
        image::Rgba(clear(one().unwrap_or([0; 4])))
    }))
}

fn place(d: &[u8], kind: u16, now: &mut Frame) -> Option<()> {
    if kind == 4 {
        let mut b = Bits { d, at: 0 };
        let (id, depth) = (b.short()?, b.short()?);
        let turn = b.turn()?;
        let clear = if b.at / 8 < d.len() {
            b.change(false)?
        } else {
            1.0
        };
        now.insert(
            depth,
            Placed {
                id,
                turn,
                clear,
                clip: 0,
            },
        );
        return Some(());
    }
    let mut b = Bits { d, at: 0 };
    let flags = b.byte()?;
    let more = if kind == 70 { b.byte()? } else { 0 };
    let depth = b.short()?;
    if more & 8 != 0 || (more & 16 != 0 && flags & 2 != 0) {
        b.text()?;
    }
    let id = if flags & 2 != 0 {
        Some(b.short()?)
    } else {
        None
    };
    // Without an id this moves what stands there already.
    let mut p = match (id, now.get(&depth)) {
        (Some(id), old) => Placed {
            id,
            turn: old.filter(|_| flags & 1 != 0).map_or(STILL, |o| o.turn),
            clear: old.filter(|_| flags & 1 != 0).map_or(1.0, |o| o.clear),
            clip: 0,
        },
        (None, Some(old)) => old.clone(),
        _ => return None,
    };
    if flags & 4 != 0 {
        p.turn = b.turn()?;
    }
    if flags & 8 != 0 {
        p.clear = b.change(true)?;
    }
    if flags & 16 != 0 {
        b.short()?;
    }
    if flags & 32 != 0 {
        b.text()?;
    }
    if flags & 64 != 0 {
        p.clip = b.short()?;
    }
    now.insert(depth, p);
    Some(())
}

type Spot = (i32, i32);

/// Lines and curves, by what they have on either side.
#[derive(Default)]
struct Edges {
    fills: BTreeMap<usize, Vec<(Spot, Option<Spot>, Spot)>>,
    lines: BTreeMap<usize, String>,
    ends: HashMap<usize, Spot>,
}

impl Edges {
    fn add(&mut self, from: Spot, bend: Option<Spot>, to: Spot, now: [usize; 3]) {
        // One side has it the other way round, so that loops close.
        if now[0] > 0 {
            self.fills.entry(now[0]).or_default().push((to, bend, from));
        }
        if now[1] > 0 {
            self.fills.entry(now[1]).or_default().push((from, bend, to));
        }
        if now[2] > 0 {
            let line = self.lines.entry(now[2]).or_default();
            if self.ends.insert(now[2], to) != Some(from) {
                let _ = write!(line, "M{} {}", from.0, from.1);
            }
            step(line, bend, to);
        }
    }

    fn draw(self, fills: &[String], lines: &[String], out: &mut String, outline: &mut String) {
        for (n, edges) in self.fills {
            let path = loops(&edges);
            let style = fills.get(n - 1).map_or("", String::as_str);
            let _ = write!(out, r#"<path d="{path}" fill-rule="evenodd"{style}/>"#);
            outline.push_str(&path);
        }
        for (n, path) in self.lines {
            let style = lines.get(n - 1).map_or("", String::as_str);
            let _ = write!(out, r#"<path d="{path}" fill="none"{style}/>"#);
        }
    }
}

fn step(out: &mut String, bend: Option<Spot>, to: Spot) {
    let _ = match bend {
        Some(c) => write!(out, "Q{} {} {} {}", c.0, c.1, to.0, to.1),
        None => write!(out, "L{} {}", to.0, to.1),
    };
}

/// Puts edges that arrive in any order end to end.
fn loops(edges: &[(Spot, Option<Spot>, Spot)]) -> String {
    let mut from: HashMap<Spot, Vec<usize>> = HashMap::new();
    for (i, e) in edges.iter().enumerate().rev() {
        from.entry(e.0).or_default().push(i);
    }
    let mut used = vec![false; edges.len()];
    let mut out = String::new();
    for i in 0..edges.len() {
        if used[i] {
            continue;
        }
        let _ = write!(out, "M{} {}", edges[i].0 .0, edges[i].0 .1);
        let mut next = Some(i);
        while let Some(n) = next {
            used[n] = true;
            step(&mut out, edges[n].1, edges[n].2);
            let list = from.get_mut(&edges[n].2);
            next = list.and_then(|l| {
                while let Some(n) = l.pop() {
                    if !used[n] {
                        return Some(n);
                    }
                }
                None
            });
        }
        out.push('Z');
    }
    out
}

/// Reads one edge, or returns what is to change before the next.
fn edge(b: &mut Bits, at: &mut Spot, now: [usize; 3], edges: &mut Edges) -> Option<Option<u32>> {
    if !b.flag()? {
        let flags = b.take(5)?;
        return Some(Some(flags));
    }
    let straight = b.flag()?;
    let n = b.take(4)? + 2;
    let from = *at;
    let by = |p: Spot, x: i32, y: i32| (p.0.wrapping_add(x), p.1.wrapping_add(y));
    if straight {
        let (x, y) = if b.flag()? {
            (b.signed(n)?, b.signed(n)?)
        } else if b.flag()? {
            (0, b.signed(n)?)
        } else {
            (b.signed(n)?, 0)
        };
        *at = by(from, x, y);
        edges.add(from, None, *at, now);
    } else {
        let bend = by(from, b.signed(n)?, b.signed(n)?);
        *at = by(bend, b.signed(n)?, b.signed(n)?);
        edges.add(from, Some(bend), *at, now);
    }
    Some(None)
}

/// The outline of each letter.
fn font(d: &[u8], kind: u16) -> Option<Vec<String>> {
    let (table, count, wide) = if kind == 10 {
        (2, usize::from(d.le16(2)?) / 2, false)
    } else {
        let flags = d.u8(2)?;
        let name = usize::from(d.u8(4)?);
        (7 + name, usize::from(d.le16(5 + name)?), flags & 8 != 0)
    };
    let mut out = Vec::new();
    for i in 0..count {
        let place = if wide {
            d.le32(table + i * 4)? as usize
        } else {
            d.le16(table + i * 2)?.into()
        };
        let mut b = Bits {
            d,
            at: table.checked_add(place)?.checked_mul(8)?,
        };
        let one = || {
            let sizes = (b.take(4)?, b.take(4)?);
            let mut edges = Edges::default();
            let mut at = (0, 0);
            loop {
                let Some(change) = edge(&mut b, &mut at, [0, 1, 0], &mut edges)? else {
                    continue;
                };
                if change == 0 {
                    return Some(edges.fills.get(&1).map_or(String::new(), |e| loops(e)));
                }
                if change & 1 != 0 {
                    let n = b.take(5)?;
                    at = (b.signed(n)?, b.signed(n)?);
                }
                for (bit, size) in [(2, sizes.0), (4, sizes.0), (8, sizes.1)] {
                    if change & bit != 0 {
                        b.take(size)?;
                    }
                }
            }
        };
        out.push({ one }().unwrap_or_default());
    }
    Some(out)
}

/// Words that a program could change, as they start out.
fn field(b: &mut Bits) -> Option<String> {
    let [left, right, top, _] = b.rect()?;
    let (one, two) = (b.byte()?, b.byte()?);
    let mut size = 240;
    if one & 1 != 0 {
        b.short()?;
    }
    if two & 0x80 != 0 {
        b.text()?;
    }
    if one & 1 != 0 || two & 0x80 != 0 {
        size = b.short()?;
    }
    let colour = if one & 4 != 0 {
        b.colour(true)?
    } else {
        [0, 0, 0, 255]
    };
    if one & 2 != 0 {
        b.short()?;
    }
    let mut side = 0;
    if two & 0x20 != 0 {
        side = b.byte()?;
        for _ in 0..4 {
            b.short()?;
        }
    }
    b.text()?;
    let text = if one & 0x80 != 0 {
        b.text()?
    } else {
        String::new()
    };
    // Some have their words marked up like a web page.
    let text = if two & 2 != 0 {
        let mut plain = String::new();
        for part in text.replace("</p>", "\n").replace("<br>", "\n").split('<') {
            plain.push_str(part.split_once('>').map_or(part, |p| p.1));
        }
        plain
    } else {
        text
    };
    let (x, anchor) = match side {
        1 => (right - 40, "end"),
        2 => (left / 2 + right / 2, "middle"),
        _ => (left.saturating_add(40), "start"),
    };
    let mut out = String::new();
    for (i, line) in text.split(['\n', '\r']).take(200).enumerate() {
        let y = f64::from(top) + 40.0 + f64::from(size) * (0.9 + 1.15 * i as f64);
        let _ = write!(
            out,
            r#"<text x="{x}" y="{y}" font-family="sans-serif" font-size="{size}" text-anchor="{anchor}"{}>{}</text>"#,
            ink("fill", colour),
            escape(line)
        );
    }
    Some(out)
}
