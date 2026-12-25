//! Fonts taken out of, and put into, their wrapping for the web.

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use super::{unsaved, whole, List, Output, FONTS};
use crate::bytes::Bytes;

const MAX: u64 = 64 * 1024 * 1024;

pub(super) fn is_font(format: &str) -> bool {
    matches!(format, "ttf" | "otf" | "woff" | "woff2" | "eot")
}

/// The outlines stay as they are, and only one of the two names fits them.
pub(super) fn offered(path: &Path, format: &str) -> List {
    let mut head = [0; 8];
    let read = File::open(path).and_then(|mut f| f.read_exact(&mut head));
    let kind = match format {
        "woff" | "woff2" => &head[4..],
        _ => &head[..4],
    };
    match kind {
        _ if read.is_err() => &[],
        b"OTTO" => &FONTS[1..],
        _ => const { &[FONTS[0], FONTS[2]] },
    }
}

pub(super) fn convert(path: &Path, format: &str, id: &str, out: &mut Output) -> Result<(), String> {
    let data = whole(path, MAX)?;
    let font = match format {
        "woff" => crate::scene::unwrap_woff(&data),
        "woff2" | "eot" => crate::fonts::unwrap(&data),
        _ => Some(data),
    };
    let mut font = font.ok_or("the font is damaged, or locked")?;
    hints(&mut font).ok_or("the font is damaged")?;
    if id == "woff" {
        font = woff(&font).ok_or("the font is damaged")?;
    }
    out.write("", &font)
}

/// Fills in the search hints, which some systems insist on.
fn hints(font: &mut [u8]) -> Option<()> {
    let count = font.be16(4)?;
    if count == 0 {
        return None;
    }
    let power = count.ilog2() as u16;
    let range = (1u16 << power).checked_mul(16)?;
    let rest = count.checked_mul(16)?.checked_sub(range)?;
    for (i, v) in [range, power, rest].into_iter().enumerate() {
        font.get_mut(6 + i * 2..8 + i * 2)?
            .copy_from_slice(&v.to_be_bytes());
    }
    Some(())
}

fn woff(font: &[u8]) -> Option<Vec<u8>> {
    let count = font.be16(4)?;
    let mut size = 12 + 16 * u32::from(count);
    let start = 44 + 20 * usize::from(count);
    let mut list = Vec::new();
    let mut body = Vec::new();
    for i in 0..usize::from(count) {
        let row = font.part(12 + i * 16, 16)?;
        let (at, length) = (row.be32(8)?, row.be32(12)?);
        let table = font.part(at as usize, length as usize)?;
        let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        packed.write_all(table).map_err(unsaved).ok()?;
        let packed = packed.finish().ok()?;
        // Kept as it was if packing gains nothing.
        let kept = if packed.len() < table.len() {
            &packed[..]
        } else {
            table
        };
        list.extend(&row[..4]);
        list.extend(((start + body.len()) as u32).to_be_bytes());
        list.extend((kept.len() as u32).to_be_bytes());
        list.extend(length.to_be_bytes());
        list.extend(&row[4..8]);
        body.extend(kept);
        body.resize(body.len().next_multiple_of(4), 0);
        size = size.checked_add(length.checked_next_multiple_of(4)?)?;
    }
    let mut out = b"wOFF".to_vec();
    out.extend(font.part(0, 4)?);
    out.extend(((start + body.len()) as u32).to_be_bytes());
    out.extend(count.to_be_bytes());
    out.extend([0; 2]);
    out.extend(size.to_be_bytes());
    out.extend([0, 1, 0, 0]);
    out.extend([0; 20]);
    out.extend(list);
    out.extend(body);
    Some(out)
}
