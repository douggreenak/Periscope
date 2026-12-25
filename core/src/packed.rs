//! Models and scans stored packed: LAZ, E57, Alembic, binary USD and binary
//! G-code.

use std::collections::HashMap;
use std::fmt::Write;
use std::io::{Cursor, Read};

use crate::bytes::Bytes;
use crate::decode::{failed, told, Error};
use crate::mesh::Point;
use crate::models::{multiply, single, transform, Drawing, Matrix, UNMOVED};
use crate::packages::lz4_block;
use crate::shapes::{cloud, damaged, moved, scaled, turn, usd, xml, Tag};

/// The most that any one part may unpack to.
const MAX_PART: usize = 512 * 1024 * 1024;
const MAX_POINTS: u64 = 60_000_000;

// ---- LAZ ----

pub(crate) fn laz(d: &[u8]) -> Option<Result<Drawing, Error>> {
    let mut at = usize::from(d.le16(94)?);
    let mut packing = None;
    for _ in 0..d.le32(100)?.min(1000) {
        let size = usize::from(d.le16(at + 20)?);
        if d.words(at + 2, 16)? == "laszip encoded" && d.le16(at + 18)? == 22204 {
            packing = laz::LazVlr::from_buffer(d.part(at + 54, size)?).ok();
        }
        at = at.checked_add(54 + size)?;
    }
    let packing = packing?;
    let step = usize::try_from(packing.items_size()).ok()?;
    if !(20..=65_535).contains(&step) {
        return None;
    }
    let mut count = u64::from(d.le32(107)?);
    if d.u8(25)? >= 4 {
        count = count.max(d.le64(247)?);
    }
    let part = |at: usize| Some([d.f64(at)?, d.f64(at + 8)?, d.f64(at + 16)?]);
    let (scale, offset) = (part(131)?, part(155)?);
    let mut source = Cursor::new(d);
    source.set_position(d.le32(96)?.into());
    let mut points = laz::LasZipDecompressor::new(source, packing).ok()?;
    let mut point = vec![0; step];
    Some(cloud((0..count.min(MAX_POINTS)).map_while(move |_| {
        points.decompress_one(&mut point).ok()?;
        let v = |i: usize| Some(f64::from(point.le32(i * 4)? as i32) * scale[i] + offset[i]);
        Some([v(0)?, v(1)?, v(2)?])
    })))
}

// ---- E57 ----

/// One number of each point, as it is stored.
struct Stream {
    name: String,
    /// Bits to each value, and whether they are a floating-point number.
    bits: usize,
    float: bool,
    low: f64,
    scale: f64,
    offset: f64,
    data: Vec<u8>,
}

impl Stream {
    fn new(t: &Tag) -> Option<Stream> {
        let number = |k: &str| t.get(k).trim().parse::<f64>().ok();
        let kind = t.get("type");
        let float = kind == "Float";
        let low = number("minimum");
        let whole = |k: &str, or: i64| t.get(k).trim().parse::<i64>().unwrap_or(or);
        let bits = if float {
            if t.get("precision") == "single" {
                32
            } else {
                64
            }
        } else {
            let range =
                i128::from(whole("maximum", i64::MAX)) - i128::from(whole("minimum", i64::MIN));
            128 - u128::try_from(range).ok()?.leading_zeros() as usize
        };
        Some(Stream {
            name: t.name.clone(),
            bits,
            float,
            low: if float {
                0.0
            } else {
                low.unwrap_or(i64::MIN as f64)
            },
            scale: number("scale").unwrap_or(1.0),
            offset: number("offset").unwrap_or(0.0),
            data: Vec::new(),
        })
    }

    fn value(&self, i: usize) -> Option<f64> {
        if self.float {
            return if self.bits == 32 {
                self.data.f32(i * 4).map(f64::from)
            } else {
                self.data.f64(i * 8)
            };
        }
        let mut raw = 0u128;
        if self.bits > 0 {
            let first = i * self.bits;
            let last = (first + self.bits - 1) / 8;
            let bytes = self.data.get(first / 8..=last)?;
            for (n, &b) in bytes.iter().enumerate() {
                raw |= u128::from(b) << (n * 8);
            }
            raw = (raw >> (first % 8)) & ((1 << self.bits) - 1);
        }
        Some((raw as f64 + self.low) * self.scale + self.offset)
    }
}

pub(crate) fn e57(d: &[u8]) -> Option<Result<Drawing, Error>> {
    if !d.starts_with(b"ASTM-E57") {
        return None;
    }
    // Every page ends in a checksum that is no part of the contents.
    let page = usize::try_from(d.le64(40)?).ok()?;
    if !(64..=1 << 20).contains(&page) {
        return None;
    }
    let plain: Vec<u8> = d
        .chunks(page)
        .flat_map(|p| &p[..p.len().min(page - 4)])
        .copied()
        .collect();
    let place = |at: u64| {
        let at = usize::try_from(at).ok()?;
        Some(at / page * (page - 4) + at % page)
    };
    let text = plain.part(place(d.le64(24)?)?, usize::try_from(d.le64(32)?).ok()?)?;
    let root = xml(text).ok()?;
    let mut scans = Vec::new();
    root.walk(&mut |t| {
        if t.name == "data3D" {
            scans.extend(t.all("vectorChild"));
        }
    });
    let mut all: Vec<[f64; 3]> = Vec::new();
    for scan in scans {
        // A scan that cannot be read leaves the others.
        let _ = scan_points(&plain, scan, &place, &mut all);
    }
    (!all.is_empty()).then(|| cloud(all.into_iter()))
}

fn scan_points(
    d: &[u8],
    scan: &Tag,
    place: &impl Fn(u64) -> Option<usize>,
    out: &mut Vec<[f64; 3]>,
) -> Option<()> {
    let list = scan.one("points")?;
    let mut streams: Vec<Stream> = list
        .one("prototype")?
        .inside
        .iter()
        .map(Stream::new)
        .collect::<Option<_>>()?;
    let head = place(list.get("fileOffset").trim().parse().ok()?)?;
    let end = head.checked_add(usize::try_from(d.le64(head + 8)?).ok()?)?;
    let mut at = place(d.le64(head + 16)?)?;
    while at < end.min(d.len()) {
        let size = usize::from(d.le16(at + 2)?) + 1;
        if d.u8(at)? == 1 {
            let count = usize::from(d.le16(at + 4)?);
            let mut from = at + 6 + count * 2;
            for i in 0..count {
                let length = usize::from(d.le16(at + 6 + i * 2)?);
                if let Some(s) = streams.get_mut(i) {
                    s.data.extend_from_slice(d.part(from, length)?);
                }
                from += length;
            }
        }
        at += size.max(4);
    }
    let find = |n: &str| streams.iter().find(|s| s.name == n);
    let across = [find("cartesianX"), find("cartesianY"), find("cartesianZ")];
    let round = [
        find("sphericalRange"),
        find("sphericalAzimuth"),
        find("sphericalElevation"),
    ];
    let flawed = find("cartesianInvalidState").or(find("sphericalInvalidState"));
    let mut m = UNMOVED;
    if let Some(pose) = scan.one("pose") {
        let part = |of: &str, k: &str, or: f64| {
            let text = pose.one(of).and_then(|t| t.one(k));
            text.map_or(or, |t| t.text.trim().parse().unwrap_or(0.0))
        };
        let p = ["x", "y", "z"].map(|k| part("translation", k, 0.0));
        let axis = ["x", "y", "z"].map(|k| part("rotation", k, 0.0));
        let w: f64 = part("rotation", "w", 1.0);
        m = multiply(&moved(p), &turn(axis, 2.0 * w.clamp(-1.0, 1.0).acos()));
    }
    let count: u64 = list.get("recordCount").trim().parse().ok()?;
    for i in 0..count.min(MAX_POINTS) as usize {
        if out.len() as u64 >= MAX_POINTS {
            break;
        }
        let p = if let [Some(x), Some(y), Some(z)] = across {
            [x.value(i)?, y.value(i)?, z.value(i)?]
        } else {
            let [Some(r), Some(a), Some(e)] = round else {
                return None;
            };
            let (r, a, e) = (r.value(i)?, a.value(i)?, e.value(i)?);
            [r * e.cos() * a.cos(), r * e.cos() * a.sin(), r * e.sin()]
        };
        if flawed.and_then(|f| f.value(i)).is_none_or(|v| v == 0.0) {
            out.push(transform(&m, p));
        }
    }
    Some(())
}

// ---- Alembic ----

const DATA: u64 = 1 << 63;

struct Alembic<'a> {
    d: &'a [u8],
    out: Drawing,
    placed: usize,
}

/// What a property is called, and how its values are stored.
struct Property {
    name: String,
    compound: bool,
    scalar: bool,
    pod: u32,
    /// The group its values are in.
    group: u64,
}

pub(crate) fn alembic(d: &[u8]) -> Option<Result<Drawing, Error>> {
    if d.starts_with(b"\x89HDF") {
        return Some(Err(told(
            "this Alembic file is of the older kind, stored as HDF5, which Periscope cannot draw",
        )));
    }
    if !d.starts_with(b"Ogawa") {
        return None;
    }
    let mut reader = Alembic {
        d,
        out: Drawing::default(),
        placed: 0,
    };
    let top = reader.child(d.le64(8)?, 2)?;
    if let Err(e) = reader.object(top, &UNMOVED, 0) {
        return Some(Err(e));
    }
    Some(Ok(reader.out))
}

impl<'a> Alembic<'a> {
    fn count(&self, group: u64) -> u64 {
        if group == 0 || group & DATA != 0 {
            return 0;
        }
        self.d
            .le64(group as usize)
            .unwrap_or(0)
            .min(self.d.len() as u64 / 8)
    }

    fn child(&self, group: u64, i: u64) -> Option<u64> {
        if i >= self.count(group) {
            return None;
        }
        self.d
            .le64((group as usize).checked_add(8 + i as usize * 8)?)
    }

    fn data(&self, group: u64, i: u64) -> Option<&'a [u8]> {
        let at = self.child(group, i)?;
        if at & DATA == 0 {
            return None;
        }
        let at = (at & !DATA) as usize;
        if at == 0 {
            return Some(&[]);
        }
        let d: &'a [u8] = self.d;
        d.part(at.checked_add(8)?, usize::try_from(d.le64(at)?).ok()?)
    }

    /// An object: its own properties first, then what stands under it, and last
    /// a list of their names, which are not needed.
    fn object(&mut self, group: u64, parent: &Matrix, depth: usize) -> Result<(), Error> {
        self.placed += 1;
        if depth > 100 || self.placed > 200_000 {
            return Err(damaged());
        }
        let mut place = *parent;
        if let Some(own) = self.child(group, 0) {
            for p in self.properties(own) {
                match p.name.as_str() {
                    ".xform" => {
                        if let Some(m) = self.moves(p.group) {
                            place = multiply(parent, &m);
                        }
                    }
                    ".geom" => self.shape(p.group, &place)?,
                    _ => {}
                }
            }
        }
        for i in 1..self.count(group).saturating_sub(1) {
            if let Some(at) = self.child(group, i).filter(|a| a & DATA == 0) {
                self.object(at, &place, depth + 1)?;
            }
        }
        Ok(())
    }

    fn properties(&self, group: u64) -> Vec<Property> {
        let mut out = Vec::new();
        let last = self.count(group).saturating_sub(1);
        let Some(d) = self.data(group, last) else {
            return out;
        };
        let mut at = 0;
        for i in 0..last {
            let one = || {
                let info = d.le32(at)?;
                let mut at = at + 4;
                let mut number = || {
                    let (v, size) = match info >> 2 & 3 {
                        0 => (u32::from(d.u8(at)?), 1),
                        1 => (u32::from(d.le16(at)?), 2),
                        _ => (d.le32(at)?, 4),
                    };
                    at += size;
                    Some(v as usize)
                };
                if info & 3 != 0 {
                    // How many samples there are, and which of them differ.
                    number()?;
                    if info & 0x200 != 0 {
                        number()?;
                        number()?;
                    }
                    if info & 0x100 != 0 {
                        number()?;
                    }
                }
                let size = number()?;
                let name = d.words(at, size)?;
                at += size;
                if info >> 20 & 0xff == 0xff {
                    let mut number = || {
                        let (v, size) = match info >> 2 & 3 {
                            0 => (u32::from(d.u8(at)?), 1),
                            1 => (u32::from(d.le16(at)?), 2),
                            _ => (d.le32(at)?, 4),
                        };
                        at += size;
                        Some(v as usize)
                    };
                    let more = number()?;
                    at = at.checked_add(more)?;
                }
                let property = Property {
                    name,
                    compound: info & 3 == 0,
                    scalar: info & 3 == 1,
                    pod: info >> 4 & 15,
                    group: self.child(group, i)?,
                };
                Some((property, at))
            };
            let Some((property, next)) = one() else { break };
            at = next;
            out.push(property);
        }
        out
    }

    /// The first sample. Each starts with a checksum.
    fn numbers(&self, p: &Property) -> Option<Vec<f64>> {
        if p.compound {
            return None;
        }
        let d = self.data(p.group, 0)?;
        let d = if d.is_empty() { d } else { d.get(16..)? };
        let size = match p.pod {
            0..=2 => 1,
            3 | 4 | 9 => 2,
            5 | 6 | 10 => 4,
            7 | 8 | 11 => 8,
            _ => return None,
        };
        let one = |b: &[u8]| {
            Some(match p.pod {
                0 | 1 => b[0].into(),
                2 => (b[0] as i8).into(),
                3 => b.le16(0)?.into(),
                4 => (b.le16(0)? as i16).into(),
                5 => b.le32(0)?.into(),
                6 => (b.le32(0)? as i32).into(),
                7 => b.le64(0)? as f64,
                8 => b.le64(0)? as i64 as f64,
                9 => half(b.le16(0)?),
                10 => b.f32(0)?.into(),
                _ => b.f64(0)?,
            })
        };
        d.chunks_exact(size).map(one).collect()
    }

    fn moves(&self, group: u64) -> Option<Matrix> {
        let list = self.properties(group);
        let find = |n: &str| list.iter().find(|p| p.name == n);
        let kinds = self.numbers(find(".ops")?)?;
        let values = self.numbers(find(".vals")?)?;
        let mut rest = values.as_slice();
        let mut take = |n: usize| {
            let (now, after) = rest.split_at_checked(n)?;
            rest = after;
            Some(now)
        };
        let mut m = UNMOVED;
        for kind in kinds {
            let one = match kind as u8 >> 4 {
                0 => scaled(take(3)?.try_into().ok()?),
                1 => moved(take(3)?.try_into().ok()?),
                2 => {
                    let v = take(4)?;
                    turn([v[0], v[1], v[2]], v[3].to_radians())
                }
                3 => take(16)?.try_into().ok()?,
                4 => turn([1.0, 0.0, 0.0], take(1)?[0].to_radians()),
                5 => turn([0.0, 1.0, 0.0], take(1)?[0].to_radians()),
                6 => turn([0.0, 0.0, 1.0], take(1)?[0].to_radians()),
                _ => return None,
            };
            m = multiply(&m, &one);
        }
        Some(m)
    }

    fn shape(&mut self, group: u64, m: &Matrix) -> Result<(), Error> {
        let list = self.properties(group);
        let get = |n: &str| {
            let p = list.iter().find(|p| p.name == n && !p.scalar)?;
            self.numbers(p)
        };
        let Some(points) = get("P") else {
            return Ok(());
        };
        let points: Vec<[f64; 3]> = points
            .chunks_exact(3)
            .map(|p| transform(m, [p[0], p[1], p[2]]))
            .collect();
        let (counts, order, curves) = (get(".faceCounts"), get(".faceIndices"), get("nVertices"));
        if let (Some(counts), Some(order)) = (counts, order) {
            let mut rest = order.as_slice();
            for n in counts {
                let (face, after) = rest.split_at((n.max(0.0) as usize).min(rest.len()));
                rest = after;
                let face: Vec<Point> = face
                    .iter()
                    .filter_map(|&i| points.get(i as usize).map(|&p| single(p)))
                    .collect();
                self.out.face(&face)?;
            }
        } else if let Some(curves) = curves {
            let mut rest = points.as_slice();
            for n in curves {
                let (line, after) = rest.split_at((n.max(0.0) as usize).min(rest.len()));
                rest = after;
                self.out.path(line)?;
            }
        } else {
            for p in points {
                self.out.line(p, p)?;
            }
        }
        Ok(())
    }
}

pub(crate) fn half(v: u16) -> f64 {
    let sign = if v >> 15 == 1 { -1.0 } else { 1.0 };
    let (power, part) = (i32::from(v >> 10 & 31), f64::from(v & 1023));
    match power {
        0 => sign * part * 2f64.powi(-24),
        31 => f64::NAN,
        _ => sign * (1.0 + part / 1024.0) * 2f64.powi(power - 15),
    }
}

// ---- USD, in binary ----

struct Crate<'a> {
    d: &'a [u8],
    version: u8,
    tokens: Vec<String>,
}

/// The place in the tree that one entry of the file has.
#[derive(Clone, Default)]
struct Place {
    parent: usize,
    name: String,
    property: bool,
    known: bool,
}

/// USD's own packing: LZ4, in more than one piece when large.
fn unpack(d: &[u8], limit: usize) -> Option<Vec<u8>> {
    if limit > MAX_PART {
        return None;
    }
    let mut out = Vec::new();
    match d.u8(0)? {
        0 => lz4_block(&d[1..], &mut out, limit)?,
        pieces => {
            let mut at = 1;
            for _ in 0..pieces {
                let size = d.le32(at)? as usize;
                let mut piece = Vec::new();
                lz4_block(d.part(at + 4, size)?, &mut piece, limit)?;
                out.append(&mut piece);
                if out.len() > limit {
                    return None;
                }
                at += 4 + size;
            }
        }
    }
    Some(out)
}

/// Whole numbers, stored as steps from one to the next.
fn steps(d: &[u8], count: usize) -> Option<Vec<i32>> {
    if count > MAX_PART / 8 {
        return None;
    }
    let plain = unpack(d, count.checked_mul(5)?.checked_add(16)?)?;
    let usual = plain.le32(0)? as i32;
    let mut at = 4 + count.div_ceil(4);
    let mut now = 0i32;
    let mut out = Vec::with_capacity(count.min(plain.len() * 4));
    for i in 0..count {
        let step = match plain.u8(4 + i / 4)? >> (i % 4 * 2) & 3 {
            0 => usual,
            1 => {
                at += 1;
                (plain.u8(at - 1)? as i8).into()
            }
            2 => {
                at += 2;
                (plain.le16(at - 2)? as i16).into()
            }
            _ => {
                at += 4;
                plain.le32(at - 4)? as i32
            }
        };
        now = now.wrapping_add(step);
        out.push(now);
    }
    Some(out)
}

impl Crate<'_> {
    /// A list of numbers that starts with the size it is packed to.
    fn listed(&self, at: &mut usize, count: usize) -> Option<Vec<i32>> {
        let size = usize::try_from(self.d.le64(*at)?).ok()?;
        let out = steps(self.d.part(*at + 8, size)?, count);
        *at += 8 + size;
        out
    }

    fn token(&self, i: u64) -> &str {
        self.tokens.get(i as usize).map_or("", String::as_str)
    }

    /// A value, written the way the text form of USD has it.
    fn value(&self, v: u64, out: &mut String) -> Option<()> {
        let (array, inline, packed) = (v >> 63 == 1, v >> 62 & 1 == 1, v >> 61 & 1 == 1);
        let kind = (v >> 48 & 0xff) as u8;
        let rest = v & 0xffff_ffff_ffff;
        // Numbers to each value, and their size: h half, f float, d double, i int.
        let (each, size) = match kind {
            3 | 4 => (1, b'i'),
            7 => (1, b'h'),
            8 => (1, b'f'),
            9 => (1, b'd'),
            11 => (0, b't'),
            15 => (16, b'd'),
            16 => (4, b'd'),
            17 => (4, b'f'),
            18 => (4, b'h'),
            23 => (3, b'd'),
            24 => (3, b'f'),
            25 => (3, b'h'),
            26 => (3, b'i'),
            _ => return None,
        };
        let quaternion = matches!(kind, 16..=18);
        if kind == 11 {
            if array {
                let (mut at, count) = self.sized(rest)?;
                out.push('[');
                for _ in 0..count {
                    let _ = write!(out, "\"{}\", ", self.token(self.d.le32(at)?.into()));
                    at += 4;
                }
                out.push(']');
            } else {
                let _ = write!(out, "\"{}\"", self.token(rest));
            }
            return Some(());
        }
        if inline {
            let low = rest as u32;
            match (each, size) {
                (1, b'i') => {
                    let _ = write!(out, "{}", low as i32);
                }
                (1, b'h') => {
                    let _ = write!(out, "{}", half(low as u16));
                }
                (1, _) => {
                    let _ = write!(out, "{}", f32::from_bits(low));
                }
                // Small whole numbers are kept in a byte each.
                (3, _) => {
                    let b = low.to_le_bytes().map(|b| b as i8);
                    let _ = write!(out, "({}, {}, {})", b[0], b[1], b[2]);
                }
                (16, _) => {
                    let b = low.to_le_bytes().map(|b| b as i8);
                    for i in 0..16 {
                        let _ = write!(out, "{} ", if i % 5 == 0 { b[i / 5] } else { 0 });
                    }
                }
                _ => return None,
            }
            return Some(());
        }
        let wide = match size {
            b'd' => 8,
            b'h' => 2,
            _ => 4,
        };
        let read = |at: usize| {
            Some(match size {
                b'd' => self.d.f64(at)?,
                b'f' => self.d.f32(at)?.into(),
                b'h' => half(self.d.le16(at)?),
                _ => (self.d.le32(at)? as i32).into(),
            })
        };
        let one = |at: usize, out: &mut String| {
            let mut v = [0.0; 16];
            for (i, v) in v.iter_mut().enumerate().take(each) {
                *v = read(at + i * wide)?;
            }
            // The real part comes last here, and first in the text.
            if quaternion {
                v[..4].rotate_right(1);
            }
            for v in &v[..each] {
                let _ = write!(out, "{v} ");
            }
            Some(())
        };
        if !array {
            return one(usize::try_from(rest).ok()?, out);
        }
        if rest == 0 {
            out.push_str("[]");
            return Some(());
        }
        let (mut at, count) = self.sized(rest)?;
        out.push('[');
        if packed && size == b'i' && each == 1 && count >= 16 {
            for v in self.listed(&mut at, count)? {
                let _ = write!(out, "{v} ");
            }
        } else if packed && count >= 16 {
            return None;
        } else {
            self.d.part(at, count.checked_mul(each * wide)?)?;
            for i in 0..count {
                one(at + i * each * wide, out)?;
            }
        }
        out.push(']');
        Some(())
    }

    /// Where a list starts, and its length.
    fn sized(&self, at: u64) -> Option<(usize, usize)> {
        let mut at = usize::try_from(at).ok()?;
        if self.version < 5 {
            at += 4;
        }
        if self.version < 7 {
            return Some((at + 4, self.d.le32(at)? as usize));
        }
        Some((at + 8, usize::try_from(self.d.le64(at)?).ok()?))
    }

    /// The first of the values that a property has over time.
    fn first(&self, v: u64) -> Option<u64> {
        let at = usize::try_from(v & 0xffff_ffff_ffff).ok()?;
        let after = |at: usize| at.checked_add(usize::try_from(self.d.le64(at)?).ok()?);
        // The times come first, then the values, each behind a step to it.
        let times = after(at)?;
        let values = after(times.checked_add(8)?)?;
        (self.d.le64(values)? > 0).then(|| self.d.le64(values + 8))?
    }
}

pub(crate) fn any_usd(d: &[u8]) -> Result<Drawing, Error> {
    if d.starts_with(b"PXR-USDC") {
        let text = usdc(d).ok_or_else(damaged)?;
        return usd(text.as_bytes());
    }
    if d.starts_with(b"PK\x03\x04") {
        let mut zip = zip::ZipArchive::new(Cursor::new(d)).map_err(failed)?;
        for i in 0..zip.len() {
            let mut file = zip.by_index(i).map_err(failed)?;
            let name = file.name().map_err(failed)?.to_ascii_lowercase();
            // The first is the one that says what the others are for.
            if name.ends_with(".usdc") || name.ends_with(".usda") || name.ends_with(".usd") {
                let mut inner = Vec::new();
                file.by_ref()
                    .take(MAX_PART as u64)
                    .read_to_end(&mut inner)
                    .map_err(failed)?;
                if inner.starts_with(b"PK") {
                    return Err(damaged());
                }
                return any_usd(&inner);
            }
        }
        return Err(told("there is no scene in it"));
    }
    usd(d)
}

/// The text that would say the same, of the parts that [`usd`] reads.
fn usdc(d: &[u8]) -> Option<String> {
    let mut file = Crate {
        d,
        version: d.u8(9)?,
        tokens: Vec::new(),
    };
    if d.u8(8)? != 0 || file.version < 4 {
        return None;
    }
    let toc = usize::try_from(d.le64(16)?).ok()?;
    let mut sections = HashMap::new();
    for i in 0..d.le64(toc)?.min(64) as usize {
        let at = toc.checked_add(8 + i * 32)?;
        sections.insert(d.words(at, 16)?, usize::try_from(d.le64(at + 16)?).ok()?);
    }
    let at = *sections.get("TOKENS")?;
    let (size, packed) = (d.le64(at + 8)?, d.le64(at + 16)?);
    let names = unpack(
        d.part(at + 24, usize::try_from(packed).ok()?)?,
        usize::try_from(size).ok()?,
    )?;
    file.tokens = names
        .split(|&b| b == 0)
        .map(|n| String::from_utf8_lossy(n).replace(['"', '\n'], ""))
        .collect();

    let count = |at: usize| {
        usize::try_from(d.le64(at)?)
            .ok()
            .filter(|&n| n <= MAX_PART / 8)
    };
    let mut at = *sections.get("FIELDS")?;
    let fields = count(at)?;
    at += 8;
    let field_names = file.listed(&mut at, fields)?;
    let packed = usize::try_from(d.le64(at)?).ok()?;
    let field_values = unpack(d.part(at + 8, packed)?, fields.checked_mul(8)?)?;

    let mut at = *sections.get("FIELDSETS")?;
    let total = count(at)?;
    at += 8;
    let sets = file.listed(&mut at, total)?;

    let mut at = *sections.get("PATHS")?;
    let total = count(at)?;
    at += 16;
    let place = file.listed(&mut at, total)?;
    let element = file.listed(&mut at, total)?;
    let jumps = file.listed(&mut at, total)?;
    let mut paths = vec![Place::default(); total];
    // Each entry says whether something stands under it and beside it.
    let mut waiting = vec![(0usize, usize::MAX)];
    let mut met = 0;
    while let Some((mut i, mut parent)) = waiting.pop() {
        while i < total && met <= total {
            met += 1;
            let own = place[i] as usize;
            let slot = paths.get_mut(own)?;
            if parent != usize::MAX {
                *slot = Place {
                    parent,
                    name: file.token(element[i].unsigned_abs().into()).to_string(),
                    property: element[i] < 0,
                    known: true,
                };
            } else {
                *slot = Place {
                    parent: own,
                    known: true,
                    ..Default::default()
                };
            }
            match jumps[i] {
                0 => {}
                -1 => parent = own,
                j if j > 0 => {
                    waiting.push((i + j as usize, parent));
                    parent = own;
                }
                _ => break,
            }
            i += 1;
        }
    }

    let mut at = *sections.get("SPECS")?;
    let total = count(at)?;
    at += 8;
    let spec_paths = file.listed(&mut at, total)?;
    let spec_fields = file.listed(&mut at, total)?;
    let field = |spec: usize, name: &str| {
        let from = usize::try_from(*spec_fields.get(spec)?).ok()?;
        sets.get(from..)?
            .iter()
            .take_while(|&&f| f >= 0)
            .find(|&&f| {
                let token = field_names.get(f as usize).copied().unwrap_or(-1);
                token >= 0 && file.token(token as u64) == name
            })
            .and_then(|&f| field_values.le64(f as usize * 8))
    };
    let mut spec_of = vec![usize::MAX; paths.len()];
    for (i, &p) in spec_paths.iter().enumerate() {
        *spec_of.get_mut(p as usize)? = i;
    }
    let mut under: Vec<Vec<usize>> = vec![Vec::new(); paths.len()];
    let mut root = None;
    for (i, p) in paths.iter().enumerate().filter(|(_, p)| p.known) {
        if p.parent == i {
            root = Some(i);
        } else {
            under[p.parent].push(i);
        }
    }

    let mut out = String::new();
    let root = root?;
    if let Some(up) = field(spec_of[root], "upAxis") {
        out.push_str("upAxis = ");
        file.value(up, &mut out);
        out.push('\n');
    }
    enum Step {
        Into(usize),
        Close,
    }
    let mut todo: Vec<Step> = under[root].iter().rev().map(|&i| Step::Into(i)).collect();
    while let Some(step) = todo.pop() {
        let Step::Into(i) = step else {
            out.push_str("}\n");
            continue;
        };
        let spec = spec_of[i];
        if paths[i].property || spec == usize::MAX {
            continue;
        }
        // Patterns for others to copy are not drawn themselves.
        if field(spec, "specifier").is_some_and(|v| v & 0xff == 2) {
            continue;
        }
        let kind = field(spec, "typeName").map_or("", |v| file.token(v & 0xffff_ffff_ffff));
        let _ = write!(out, "def {kind} \"\"\n{{\n");
        let mut order = None;
        for &c in under[i].iter().filter(|&&c| paths[c].property) {
            let name = paths[c].name.as_str();
            let wanted = matches!(
                name,
                "points" | "faceVertexCounts" | "faceVertexIndices" | "size" | "radius" | "height"
            );
            let value = || {
                field(spec_of[c], "default")
                    .or_else(|| file.first(field(spec_of[c], "timeSamples")?))
            };
            if name == "xformOpOrder" {
                order = value();
            } else if wanted || name.starts_with("xformOp:") {
                let Some(v) = value() else { continue };
                let before = out.len();
                let _ = write!(out, "{name} = ");
                if file.value(v, &mut out).is_none() {
                    out.truncate(before);
                }
                out.push('\n');
            }
            if out.len() > 2 * MAX_PART {
                return None;
            }
        }
        // It is of use only once the steps it lists are known.
        if let Some(v) = order {
            out.push_str("xformOpOrder = ");
            file.value(v, &mut out);
            out.push('\n');
        }
        todo.push(Step::Close);
        todo.extend(
            under[i]
                .iter()
                .rev()
                .filter(|&&c| !paths[c].property)
                .map(|&c| Step::Into(c)),
        );
    }
    Some(out)
}

// ---- Binary G-code ----

/// The ordinary G-code inside.
pub(crate) fn plain_gcode(d: &[u8]) -> Option<Vec<u8>> {
    if !d.starts_with(b"GCDE") {
        return None;
    }
    let sums = usize::from(d.le16(8)? == 1) * 4;
    let mut at = 10;
    let mut out = Vec::new();
    while let Some(kind) = d.le16(at) {
        let method = d.le16(at + 2)?;
        let whole = d.le32(at + 4)? as usize;
        let size = if method == 0 {
            whole
        } else {
            d.le32(at + 8)? as usize
        };
        at += if method == 0 { 8 } else { 12 };
        // A thumbnail has two more numbers.
        let encoding = d.le16(at)?;
        at += if kind == 5 { 6 } else { 2 };
        if kind == 1 {
            let body = d.part(at, size)?;
            let body = match method {
                0 => body.to_vec(),
                1 => {
                    let mut plain = Vec::new();
                    let _ = flate2::read::ZlibDecoder::new(body)
                        .take(whole as u64)
                        .read_to_end(&mut plain);
                    plain
                }
                2 => heatshrink(body, 11, 4, whole),
                3 => heatshrink(body, 12, 4, whole),
                _ => return None,
            };
            if encoding == 0 {
                out.extend(body);
            } else {
                meatpack(&body, &mut out);
            }
            if out.len() > MAX_PART {
                return None;
            }
        }
        at = at.checked_add(size)?.checked_add(sums)?;
    }
    Some(out)
}

fn heatshrink(d: &[u8], window: usize, ahead: usize, limit: usize) -> Vec<u8> {
    let mut at = 0;
    let mut bits = |n: usize| {
        let mut v = 0usize;
        for _ in 0..n {
            v = v << 1 | usize::from(*d.get(at / 8)? >> (7 - at % 8) & 1);
            at += 1;
        }
        Some(v)
    };
    let mut out: Vec<u8> = Vec::new();
    while out.len() < limit {
        if bits(1) == Some(1) {
            let Some(v) = bits(8) else { break };
            out.push(v as u8);
        } else {
            let (Some(back), Some(count)) = (bits(window), bits(ahead)) else {
                break;
            };
            for _ in 0..=count {
                let from = out.len().checked_sub(back + 1);
                out.push(from.map_or(0, |i| out[i]));
            }
        }
    }
    out.truncate(limit);
    out
}

/// Two of the commonest letters to a byte; others follow whole.
fn meatpack(d: &[u8], out: &mut Vec<u8>) {
    let (mut packed, mut tight) = (false, false);
    let mut d = d.iter().copied().peekable();
    while let Some(b) = d.next() {
        if b == 0xff && d.peek() == Some(&0xff) {
            d.next();
            match d.next() {
                Some(251) => packed = true,
                Some(250 | 249) => packed = false,
                Some(247) => tight = true,
                Some(246) => tight = false,
                _ => {}
            }
            continue;
        }
        if !packed {
            out.push(b);
            continue;
        }
        for half in [b & 15, b >> 4] {
            out.push(match half {
                0..=9 => b'0' + half,
                10 => b'.',
                11 if tight => b'E',
                11 => b' ',
                12 => b'\n',
                13 => b'G',
                14 => b'X',
                _ => d.next().unwrap_or(b'\n'),
            });
            // The second half of a line's end only fills the byte.
            if half == 12 && b >> 4 == 12 {
                break;
            }
        }
    }
}
