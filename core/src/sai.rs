//! PaintTool SAI's drawings: the finished picture that the later version keeps
//! beside its layers, and the small one that the first version keeps.
//!
//! The layouts, and the key that the first version hides its files with, were
//! worked out by libsai (Wunkolo, MIT licence).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use image::{DynamicImage, RgbaImage};

use crate::bytes::Bytes;

const MAX_PIXELS: usize = 400_000_000;

fn read(file: &mut File, at: u64, size: u64) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(at)).ok()?;
    let mut out = Vec::new();
    file.take(size).read_to_end(&mut out).ok()?;
    Some(out)
}

pub(crate) fn read_later(path: &Path) -> Option<DynamicImage> {
    let mut file = File::open(path).ok()?;
    let end = file.metadata().ok()?.len();
    let head = read(&mut file, 0, 64)?;
    let d = head.as_slice();
    if d.part(0, 16)? != b"SAI-CANVAS-TYPE0" {
        return None;
    }
    let (width, height) = (d.le32(20)? as usize, d.le32(24)? as usize);
    let list = read(&mut file, 64, u64::from(d.le32(32)?.min(100_000)) * 16)?;
    let parts: Vec<(&[u8], u64)> = list
        .chunks_exact(16)
        .filter_map(|p| Some((&p[..4], p.le64(8)?)))
        .collect();
    let mut part = |name: &[u8]| {
        let i = parts.iter().position(|p| p.0 == name)?;
        let to = parts.get(i + 1).map_or(end, |p| p.1);
        read(&mut file, parts[i].1, to.checked_sub(parts[i].1)?)
    };
    let clear = d.u8(17)? & 7 == 0;
    part(b"intg")
        .and_then(|p| tiles(&p, width, height, if clear { 4 } else { 3 }))
        .or_else(|| photo(&part(b"thum")?))
}

/// Squares of 256 pixels, each row kept as its difference from the one above.
fn tiles(d: &[u8], width: usize, height: usize, channels: usize) -> Option<DynamicImage> {
    const SIDE: usize = 256;
    if d.part(0, 4)? != b"dpcm" || width == 0 || height == 0 {
        return None;
    }
    let (across, down) = (width.div_ceil(SIDE), height.div_ceil(SIDE));
    // A square needs a few bytes at least, so a short file cannot be large.
    let mut at = 4 + across.checked_mul(down)?.checked_mul(4)?;
    if at > d.len() || width.checked_mul(height)? > MAX_PIXELS {
        return None;
    }
    let mut out = vec![0u8; width * height * 4];
    let mut delta = vec![0i16; SIDE * 4];
    for ty in 0..down {
        for tx in 0..across {
            let size = d.le32(4 + (ty * across + tx) * 4)? as usize;
            let mut body = d.part(at, size)?.get(2..)?;
            at += size;
            let wide = SIDE.min(width - tx * SIDE);
            let mut above = [0u8; SIDE * 4];
            for y in ty * SIDE..height.min((ty + 1) * SIDE) {
                let used = row(body, &mut delta, wide, channels)?;
                body = body.get(used..)?;
                let start = (y * width + tx * SIDE) * 4;
                let line = &mut out[start..start + wide * 4];
                for c in 0..channels {
                    let (mut sum, mut corner) = (0u16, 0u16);
                    for x in 0..wide {
                        let up = u16::from(above[x * 4 + c]);
                        let guess = sum.wrapping_add(up).saturating_sub(corner).min(255);
                        sum = guess.wrapping_add(delta[x * 4 + c] as u16);
                        line[x * 4 + c] = (sum as i16).clamp(0, 255) as u8;
                        corner = up;
                    }
                }
                above[..wide * 4].copy_from_slice(line);
            }
        }
        at += 2;
    }
    for p in out.chunks_exact_mut(4) {
        p.swap(0, 2);
        if channels == 3 {
            p[3] = 255;
        }
    }
    RgbaImage::from_raw(width as u32, height as u32, out).map(DynamicImage::ImageRgba8)
}

/// One row of differences, and how many bytes it took.
fn row(d: &[u8], out: &mut [i16], wide: usize, channels: usize) -> Option<usize> {
    let mut at = 0usize;
    // The bits from `at` on, with zeros after the end.
    let bits = |at: usize| {
        let from = at / 8;
        let mut b = [0u8; 8];
        if let Some(left) = d.get(from..) {
            let n = left.len().min(8);
            b[..n].copy_from_slice(&left[..n]);
        }
        u64::from_le_bytes(b) >> (at % 8)
    };
    for c in 0..channels {
        let mut x = 0;
        while x < wide {
            let v = bits(at);
            let zeros = v.trailing_zeros() as usize;
            if zeros > 7 {
                return None;
            }
            let v = v >> (zeros + 1);
            let kind = (2 * zeros) | (v & 1) as usize;
            let v = v >> 1;
            at += 2 + zeros;
            match kind {
                0 => {
                    out[x * 4 + c] = 0;
                    x += 1;
                }
                15 => {
                    let count = (v & 127) as usize + 8;
                    at += 7;
                    for x in x..wide.min(x + count) {
                        out[x * 4 + c] = 0;
                    }
                    x += count;
                }
                n => {
                    let size = ((1u64 << n | v & ((1 << n) - 1)) - 1) as i32;
                    let less = v >> n & 1 == 1;
                    out[x * 4 + c] = if less { -size } else { size } as i16;
                    at += n + 1;
                    x += 1;
                }
            }
        }
    }
    Some(at.div_ceil(8))
}

/// The tables every plain JPEG has, which are left out.
#[rustfmt::skip]
const HUFFMAN: [u8; 416] = [0x00, 0x00, 0x01, 0x05, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x10, 0x00, 0x02, 0x01, 0x03, 0x03, 0x02, 0x04, 0x03, 0x05, 0x05, 0x04, 0x04, 0x00, 0x00, 0x01, 0x7D, 0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xA1, 0x08, 0x23, 0x42, 0xB1, 0xC1, 0x15, 0x52, 0xD1, 0xF0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0A, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9, 0xBA, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA, 0xE1, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA, 0x01, 0x00, 0x03, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x11, 0x00, 0x02, 0x01, 0x02, 0x04, 0x04, 0x03, 0x04, 0x07, 0x05, 0x04, 0x04, 0x00, 0x01, 0x02, 0x77, 0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71, 0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xA1, 0xB1, 0xC1, 0x09, 0x23, 0x33, 0x52, 0xF0, 0x15, 0x62, 0x72, 0xD1, 0x0A, 0x16, 0x24, 0x34, 0xE1, 0x25, 0xF1, 0x17, 0x18, 0x19, 0x1A, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9, 0xBA, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA];

/// The small picture is a JPEG without most of its headings.
fn photo(d: &[u8]) -> Option<DynamicImage> {
    if d.part(8, 4)? != b"jssf" {
        return None;
    }
    let (wide, high, channels) = (d.le16(12)?, d.le16(14)?, d.le16(16)?);
    if !matches!(channels, 1 | 3) {
        return None;
    }
    let colour = channels == 3;
    let tables = if colour { 2 } else { 1 };
    let mut out = vec![0xff, 0xd8, 0xff, 0xdb, 0, 2 + 65 * tables as u8];
    for i in 0..tables {
        out.push(i as u8);
        out.extend_from_slice(d.part(18 + i * 64, 64)?);
    }
    let huffman = &HUFFMAN[..if colour { 416 } else { 208 }];
    out.extend([0xff, 0xc4]);
    out.extend((huffman.len() as u16 + 2).to_be_bytes());
    out.extend_from_slice(huffman);
    let channels = channels as u8;
    out.extend([0xff, 0xc0, 0, 8 + channels * 3, 8]);
    out.extend(high.to_be_bytes());
    out.extend(wide.to_be_bytes());
    out.push(channels);
    for i in 0..channels {
        out.extend([i + 1, 0x11, u8::from(i > 0)]);
    }
    out.extend([0xff, 0xdd, 0, 4]);
    out.extend(wide.div_ceil(8).to_be_bytes());
    out.extend([0xff, 0xda, 0, 6 + channels * 2, channels]);
    for i in 0..channels {
        out.extend([i + 1, if i > 0 { 0x11 } else { 0 }]);
    }
    out.extend([0, 63, 0]);
    let mut at = 18 + tables * 64;
    for i in 0..high.div_ceil(8) {
        if i > 0 {
            out.extend([0xff, 0xd0 | (i - 1) as u8 & 7]);
        }
        let size = usize::from(d.le16(at)?);
        out.extend_from_slice(d.part(at + 2, size)?);
        at += 2 + size;
    }
    out.extend([0xff, 0xd9]);
    crate::rasters::library(&out)
}

// ---- The first version ----

const PAGE: usize = 4096;
const SPAN: u32 = 512;

#[rustfmt::skip]
const KEY: [u32; 256] = [0x9913D29E, 0x83F58D3D, 0xD0BE1526, 0x86442EB7, 0x7EC69BFB, 0x89D75F64, 0xFB51B239, 0xFF097C56, 0xA206EF1E, 0x973D668D, 0xC383770D, 0x1CB4CCEB, 0x36F7108B, 0x40336BCD, 0x84D123BD, 0xAFEF5DF3, 0x90326747, 0xCBFFA8DD, 0x25B94703, 0xD7C5A4BA, 0xE40A17A0, 0xEADAE6F2, 0x6B738250, 0x76ECF24A, 0x6F2746CC, 0x9BF95E24, 0x1ECA68C5, 0xE71C5929, 0x7817E56C, 0x2F99C471, 0x395A32B9, 0x61438343, 0x5E3E4F88, 0x80A9332C, 0x1879C69F, 0x7A03D354, 0x12E89720, 0xF980448E, 0x03643576, 0x963C1D7B, 0xBBED01D6, 0xC512A6B1, 0x51CB492B, 0x44BADEC9, 0xB2D54BC1, 0x4E7C2893, 0x1531C9A3, 0x43A32CA5, 0x55B25A87, 0x70D9FA79, 0xEF5B4AE3, 0x8AE7F495, 0x923A8505, 0x1D92650C, 0xC94A9A5C, 0x27D4BB14, 0x1372A9F7, 0x0C19A7FE, 0x64FA1A53, 0xF1A2EB6D, 0x9FEB910F, 0x4CE10C4E, 0x20825601, 0x7DFC98C4, 0xA046C808, 0x8E90E7BE, 0x601DE357, 0xF360F37C, 0x00CD6F77, 0xCC6AB9D4, 0x24CC4E78, 0xAB1E0BFC, 0x6A8BC585, 0xFD70ABF0, 0xD4A75261, 0x1ABF5834, 0x45DCFE17, 0x5F67E136, 0x948FD915, 0x65AD9EF5, 0x81AB20E9, 0xD36EAF42, 0x0F7F45C7, 0x1BAE72D9, 0xBE116AC6, 0xDF58B4D5, 0x3F0B960E, 0xC2613F98, 0xB065F8B0, 0x6259F975, 0xC49AEE84, 0x29718963, 0x0B6D991D, 0x09CF7A37, 0x692A6DF8, 0x67B68B02, 0x2E10DBC2, 0x6C34E93C, 0xA84B50A1, 0xAC6FC0BB, 0x5CA6184C, 0x34E46183, 0x42B379A9, 0x79883AB6, 0x08750921, 0x35AF2B19, 0xF7AA886A, 0x49F281D3, 0xA1768059, 0x14568CFD, 0x8B3625F6, 0x3E1B2D9D, 0xF60E14CE, 0x1157270A, 0xDB5C7EB3, 0x738A0AFA, 0x19C248E5, 0x590CBD62, 0x7B37C312, 0xFC00B148, 0xD808CF07, 0xD6BD1C82, 0xBD50F1D8, 0x91DEA3B8, 0xFA86B340, 0xF5DF2A80, 0x9A7BEA6E, 0x1720B8F1, 0xED94A56B, 0xBF02BE28, 0x0D419FA8, 0x073B4DBC, 0x829E3144, 0x029F43E1, 0x71E6D51F, 0xA9381F09, 0x583075E0, 0xE398D789, 0xF0E31106, 0x75073EB5, 0x5704863E, 0x6EF1043B, 0xBC407F33, 0x8DBCFB25, 0x886C8F22, 0x5AF4DD7A, 0x2CEACA35, 0x8FC969DC, 0x9DB8D6B4, 0xC65EDC2F, 0xE60F9316, 0x0A84519A, 0x3A294011, 0xDCF3063F, 0x41621623, 0x228CB75B, 0x28E9D166, 0xAE631B7F, 0x06D8C267, 0xDA693C94, 0x54A5E860, 0x7C2170F4, 0xF2E294CB, 0x5B77A0F9, 0xB91522A6, 0xEC549500, 0x10DD78A7, 0x3823E458, 0x77D3635A, 0x018E3069, 0xE039D055, 0xD5C341BF, 0x9C2400EA, 0x85C0A1D1, 0x66059C86, 0x0416FF1A, 0xE27E05C8, 0xB19C4C2D, 0xFE4DF58F, 0xD2F0CE2A, 0x32E013C0, 0xEED637D7, 0xE9FEC1E8, 0xA4890DCA, 0xF4180313, 0x7291738C, 0xE1B053A2, 0x9801267E, 0x2DA15BDB, 0xADC4DA4F, 0xCF95D474, 0xC0265781, 0x1F226CED, 0xA7472952, 0x3C5F0273, 0xC152BA68, 0xDD66F09B, 0x93C7EDCF, 0x4F147404, 0x3193425D, 0x26B5768A, 0x0E683B2E, 0x952FDF30, 0x2A6BAE46, 0xA3559270, 0xB781D897, 0xEB4ECB51, 0xDE49394D, 0x483F629C, 0x2153845E, 0xB40D64E2, 0x47DB0ED0, 0x302D8E4B, 0x4BF8125F, 0x2BD2B0AC, 0x3DC836EC, 0xC7871965, 0xB64C5CDE, 0x9EA8BC27, 0xD1853490, 0x3B42EC6F, 0x63A4FD91, 0xAA289D18, 0x4D2B1E49, 0xB8A060AD, 0xB5F6C799, 0x6D1F7D1C, 0xBA8DAAE6, 0xE51A0FC3, 0xD94890E7, 0x167DF6D2, 0x879BCD41, 0x5096AC1B, 0x05ACB5DA, 0x375D24EE, 0x7F2EB6AA, 0xA535F738, 0xCAD0AD10, 0xF8456E3A, 0x23FD5492, 0xB3745532, 0x53C1A272, 0x469DFCDF, 0xE897BF7D, 0xA6BBE2AE, 0x68CE38AF, 0x5D783D0B, 0x524F21E4, 0x4A257B31, 0xCE7A07B2, 0x562CE045, 0x33B708A4, 0x8CEE8AEF, 0xC8FB71FF, 0x74E52FAB, 0xCDB18796];

fn mix(v: u32) -> u32 {
    v.to_le_bytes()
        .iter()
        .fold(0, |sum: u32, &b| sum.wrapping_add(KEY[usize::from(b)]))
}

/// The first page of every 512 lists the checksums of the others, which their
/// own hiding depends on, and what page follows each.
struct Pages {
    file: File,
    list: Vec<u8>,
    list_at: Option<u32>,
}

impl Pages {
    fn raw(&mut self, page: u32) -> Option<Vec<u8>> {
        let d = read(&mut self.file, u64::from(page) * PAGE as u64, PAGE as u64)?;
        (d.len() == PAGE).then_some(d)
    }

    fn get(&mut self, page: u32) -> Option<(Vec<u8>, u32)> {
        let table = page / SPAN * SPAN;
        if page == table {
            return None;
        }
        if self.list_at != Some(table) {
            let mut d = self.raw(table)?;
            let mut last = table;
            for b in d.chunks_exact_mut(4) {
                let now = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                let plain = (last ^ now ^ mix(last)).rotate_left(16);
                b.copy_from_slice(&plain.to_le_bytes());
                last = now;
            }
            self.list = d;
            self.list_at = Some(table);
        }
        let entry = (page - table) as usize * 8;
        let (sum, next) = (
            self.list.as_slice().le32(entry)?,
            self.list.as_slice().le32(entry + 4)?,
        );
        let mut d = self.raw(page)?;
        let mut last = sum;
        let mut check = 0u32;
        for b in d.chunks_exact_mut(4) {
            let now = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            let plain = now.wrapping_sub(last ^ mix(last));
            b.copy_from_slice(&plain.to_le_bytes());
            check = check.rotate_left(1) ^ plain;
            last = now;
        }
        (check | 1 == sum).then_some((d, next))
    }

    fn whole(&mut self, mut page: u32, size: usize) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        while out.len() < size {
            let (d, next) = self.get(page)?;
            out.extend_from_slice(&d);
            if next == 0 {
                break;
            }
            page = next;
        }
        Some(out)
    }
}

/// The small picture, as a bitmap.
pub(crate) fn preview(path: &Path) -> Option<DynamicImage> {
    let mut pages = Pages {
        file: File::open(path).ok()?,
        list: Vec::new(),
        list_at: None,
    };
    let list = pages.whole(2, 64 * PAGE)?;
    let entry = list
        .chunks_exact(64)
        .take_while(|e| e.le32(0) != Some(0))
        .find(|e| e[4..36].starts_with(b"thumbnail\0"))?;
    let (page, size) = (entry.le32(40)?, entry.le32(44)? as usize);
    let d = pages.whole(page, size.min(64 * 1024 * 1024))?;
    let d = d.as_slice();
    if d.part(8, 4)? != b"BM32" {
        return None;
    }
    let (width, height) = (d.le32(0)?, d.le32(4)?);
    let count = (width as usize).checked_mul(height as usize)?;
    let mut out = d.part(12, count.checked_mul(4)?)?.to_vec();
    for p in out.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    RgbaImage::from_raw(width, height, out).map(DynamicImage::ImageRgba8)
}
