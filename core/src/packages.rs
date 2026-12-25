//! Lists older archives and Linux app images, and undoes older compression.

use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;

use crate::bytes::Bytes;
use crate::text::{listing, max_text, MAX_ENTRIES};

pub(crate) const EXTENSIONS: &[&str] = &[
    "lz", "lzma", "lz4", "br", "z", "arj", "lzh", "lha", "ace", "zoo", "sit", "squashfs", "snap",
    "appimage",
];

type Rows = Vec<(String, Option<u64>)>;

pub(crate) fn list(path: &Path, format: &str) -> Option<String> {
    if !EXTENSIONS.contains(&format) {
        return None;
    }
    if matches!(format, "lz" | "lzma" | "lz4" | "br" | "z") {
        return compressed(path, format);
    }
    let limit = if format == "appimage" {
        1 << 30
    } else {
        2 << 30
    };
    let mut data = Vec::new();
    File::open(path)
        .ok()?
        .take(limit)
        .read_to_end(&mut data)
        .ok()?;
    let d = data.as_slice();
    let (kind, rows) = match format {
        "arj" => ("ARJ", arj(d)?),
        "lzh" | "lha" => ("LZH", lzh(d)?),
        "ace" => ("ACE", ace(d)?),
        "zoo" => ("ZOO", zoo(d)?),
        "sit" => ("StuffIt", stuffit(d)?),
        _ => {
            // An AppImage is a program with the image after it.
            let at = if d.starts_with(b"\x7fELF") {
                memchr::memmem::find_iter(d, b"hsqs").find(|&at| d.le16(at + 28) == Some(4))?
            } else {
                0
            };
            return Some(listing_of("Linux app image", squashfs(d.get(at..)?)?));
        }
    };
    Some(listing_of(&format!("{kind} archive"), rows))
}

fn listing_of(kind: &str, rows: Rows) -> String {
    listing(format!("{kind}, {} entries", rows.len()), rows)
}

fn compressed(path: &Path, format: &str) -> Option<String> {
    let open = || -> Option<Box<dyn Read>> {
        let mut file = BufReader::new(File::open(path).ok()?);
        Some(match format {
            "lz" => Box::new(lzma_rust2::LzipReader::new(file)),
            "lzma" => Box::new(lzma_rust2::LzmaReader::new_mem_limit(file, 256 * 1024, None).ok()?),
            "br" => Box::new(brotli_decompressor::Decompressor::new(file, 4096)),
            _ => {
                // Small enough to undo in one go; only the start is shown.
                let mut packed = Vec::new();
                file.by_ref().take(64 << 20).read_to_end(&mut packed).ok()?;
                let limit = 16 << 20;
                Box::new(io::Cursor::new(if format == "z" {
                    lzw(&packed, limit)?
                } else {
                    lz4(&packed, limit)?
                }))
            }
        })
    };
    let mut start = Vec::new();
    let _ = open()?.take(max_text() as u64).read_to_end(&mut start);
    if start.is_empty() {
        return None;
    }
    if start.get(257..262) == Some(b"ustar") {
        return crate::text::tar(open()?).ok();
    }
    Some(crate::text::show(&start, start.len() == max_text()))
}

/// What `compress` writes: codes that grow from nine bits, in groups of eight.
fn lzw(d: &[u8], limit: usize) -> Option<Vec<u8>> {
    if d.be16(0)? != 0x1f9d {
        return None;
    }
    let (most, clears) = (u32::from(d.u8(2)? & 31), d.u8(2)? & 0x80 != 0);
    if !(9..=16).contains(&most) {
        return None;
    }
    let mut out: Vec<u8> = Vec::new();
    // Each code past the first 256: the one it follows, and its last byte.
    let mut table: Vec<(u16, u8)> = Vec::new();
    let first = if clears { 257 } else { 256 };
    let (mut width, mut bit, mut group) = (9u32, 24usize, 24usize);
    let mut last: Option<u16> = None;
    let mut ended = 0u8;
    while out.len() < limit {
        let next = first + table.len();
        if next >= 1 << width && width < most {
            // The rest of a group is left unused when the width changes.
            let size = width as usize * 8;
            bit = group + (bit - group).div_ceil(size) * size;
            group = bit;
            width += 1;
        }
        if bit + width as usize > d.len() * 8 {
            break;
        }
        let at = bit / 8;
        let raw = u32::from(d[at])
            | u32::from(d.u8(at + 1).unwrap_or(0)) << 8
            | u32::from(d.u8(at + 2).unwrap_or(0)) << 16;
        let code = (raw >> (bit % 8) & ((1 << width) - 1)) as usize;
        bit += width as usize;
        if clears && code == 256 {
            table.clear();
            let size = width as usize * 8;
            bit = group + (bit - group).div_ceil(size) * size;
            group = bit;
            width = 9;
            last = None;
            continue;
        }
        let start = out.len();
        let mut c = if code < next {
            code
        } else {
            usize::from(last?)
        };
        if code >= next {
            out.push(ended);
        }
        while c >= first {
            let (before, byte) = *table.get(c - first)?;
            out.push(byte);
            c = before.into();
        }
        out.push(c as u8);
        ended = c as u8;
        out[start..].reverse();
        if let Some(l) = last {
            if next < 1 << most {
                table.push((l, ended));
            }
        }
        last = Some(code as u16);
    }
    Some(out)
}

fn lz4(d: &[u8], limit: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut at = 0;
    // The kind the Linux kernel uses: blocks only.
    if d.le32(0)? == 0x184c_2102 {
        at = 4;
        while let Some(size) = d.le32(at) {
            lz4_block(d.part(at + 4, size as usize)?, &mut out, limit)?;
            at += 4 + size as usize;
            if out.len() >= limit {
                break;
            }
        }
        return Some(out);
    }
    while let Some(mark) = d.le32(at) {
        if mark & 0xffff_fff0 == 0x184d_2a50 {
            at = at.checked_add(8)?.checked_add(d.le32(at + 4)? as usize)?;
            continue;
        }
        if mark != 0x184d_2204 {
            break;
        }
        let flags = d.u8(at + 4)?;
        at += 7 + if flags & 8 != 0 { 8 } else { 0 } + if flags & 1 != 0 { 4 } else { 0 };
        loop {
            let size = d.le32(at)?;
            at += 4;
            if size == 0 {
                break;
            }
            let block = d.part(at, (size & 0x7fff_ffff) as usize)?;
            if size >> 31 != 0 {
                out.extend_from_slice(block);
            } else {
                lz4_block(block, &mut out, limit)?;
            }
            at += block.len() + if flags & 16 != 0 { 4 } else { 0 };
            if out.len() >= limit {
                return Some(out);
            }
        }
        at += if flags & 4 != 0 { 4 } else { 0 };
    }
    Some(out)
}

pub(crate) fn lz4_block(d: &[u8], out: &mut Vec<u8>, limit: usize) -> Option<()> {
    let mut at = 0;
    let long = |at: &mut usize, n: usize| {
        let mut n = n;
        if n == 15 {
            loop {
                let b = d.u8(*at)?;
                *at += 1;
                n += usize::from(b);
                if b != 255 {
                    break;
                }
            }
        }
        Some(n)
    };
    while let Some(&token) = d.get(at) {
        at += 1;
        let n = long(&mut at, usize::from(token >> 4))?;
        out.extend_from_slice(d.part(at, n)?);
        at += n;
        if at >= d.len() || out.len() >= limit {
            break;
        }
        let back = usize::from(d.le16(at)?);
        at += 2;
        let n = long(&mut at, usize::from(token & 15))? + 4;
        let from = out.len().checked_sub(back).filter(|_| back > 0)?;
        for i in from..from + n.min(limit) {
            out.push(out[i]);
        }
    }
    Some(())
}

fn lzh(d: &[u8]) -> Option<Rows> {
    let mut rows = Rows::new();
    let mut at = 0;
    while let Some(size) = d.u8(at).filter(|&s| s != 0) {
        if d.u8(at + 2)? != b'-' || d.u8(at + 6)? != b'-' {
            break;
        }
        let (packed, full) = (d.le32(at + 7)? as usize, d.le32(at + 11)?);
        let level = d.u8(at + 20)?;
        let (mut name, mut folder) = (String::new(), String::new());
        let (mut p, next);
        if level < 2 {
            let n = usize::from(d.u8(at + 21)?);
            name = d.words(at + 22, n)?;
            p = at + 2 + usize::from(size);
            next = p.checked_add(packed)?;
            // Level one ends its header with the size of what follows it.
            if level == 1 {
                p -= 2;
            } else {
                p = usize::MAX;
            }
        } else {
            p = at + 24;
            next = at.checked_add(d.le16(at)?.into())?.checked_add(packed)?;
        }
        while let Some(n) = d.le16(p).map(usize::from).filter(|&n| n > 2) {
            let body = d.part(p + 3, n - 3)?;
            match d.u8(p + 2)? {
                1 => name = body.words(0, body.len())?,
                2 => {
                    folder = body
                        .iter()
                        .map(|&c| if c == 255 { '/' } else { c as char })
                        .collect()
                }
                _ => {}
            }
            p += n;
        }
        let is_folder = d.part(at + 2, 5)? == b"-lhd-";
        // A link is written with what it points to.
        let name = name.replace('\\', "/").replace('|', " → ");
        rows.push((
            format!("{folder}{name}"),
            (!is_folder).then_some(full.into()),
        ));
        if rows.len() >= MAX_ENTRIES || next <= at {
            break;
        }
        at = next;
    }
    (!rows.is_empty()).then_some(rows)
}

fn arj(d: &[u8]) -> Option<Rows> {
    let mut rows = Rows::new();
    let mut at = 0;
    let mut first = true;
    while d.le16(at) == Some(0xea60) && rows.len() < MAX_ENTRIES {
        let size = usize::from(d.le16(at + 2)?);
        if size == 0 {
            break;
        }
        let head = d.part(at + 4, size)?;
        let own = usize::from(head.u8(0)?);
        let name = head.words(own, size.checked_sub(own)?)?;
        let (packed, full) = (head.le32(12)? as usize, head.le32(16)?);
        let mut next = at + 4 + size + 4;
        while let Some(extra) = d.le16(next).filter(|&n| n != 0) {
            next += usize::from(extra) + 6;
        }
        next += 2;
        if !first {
            rows.push((name, (head.u8(6)? != 3).then_some(full.into())));
            next = next.checked_add(packed)?;
        }
        first = false;
        at = next;
    }
    (!first).then_some(rows)
}

fn ace(d: &[u8]) -> Option<Rows> {
    if d.part(7, 7)? != b"**ACE**" {
        return None;
    }
    let mut rows = Rows::new();
    let mut at = 0;
    while let Some(size) = d.le16(at + 2).map(usize::from) {
        let (kind, flags) = (d.u8(at + 4)?, d.le16(at + 5)?);
        let packed = if flags & 1 != 0 {
            d.le32(at + 7)? as usize
        } else {
            0
        };
        if kind == 1 {
            let folder = d.le32(at + 19)? & 16 != 0;
            let name = d.words(at + 37, usize::from(d.le16(at + 35)?))?;
            rows.push((
                name.replace('\\', "/"),
                (!folder).then_some(d.le32(at + 11)?.into()),
            ));
        }
        at = at.checked_add(4)?.checked_add(size)?.checked_add(packed)?;
        if rows.len() >= MAX_ENTRIES || size == 0 {
            break;
        }
    }
    Some(rows)
}

fn zoo(d: &[u8]) -> Option<Rows> {
    if d.le32(20)? != 0xfdc4_a7dc {
        return None;
    }
    let mut rows = Rows::new();
    let mut at = d.le32(24)? as usize;
    while d.le32(at) == Some(0xfdc4_a7dc) && rows.len() < MAX_ENTRIES {
        let next = d.le32(at + 6)? as usize;
        if next == 0 {
            break;
        }
        // A long name, where there is one, follows the short.
        let long = d
            .u8(at + 56)
            .filter(|_| d.u8(at + 4) == Some(2))
            .map_or(0, usize::from);
        let name = if long > 0 {
            d.words(at + 58, long)?
        } else {
            d.words(at + 38, 13)?
        };
        if d.u8(at + 30)? != 1 {
            rows.push((name, Some(d.le32(at + 20)?.into())));
        }
        if next <= at {
            break;
        }
        at = next;
    }
    Some(rows)
}

fn stuffit(d: &[u8]) -> Option<Rows> {
    let mut rows = Rows::new();
    if d.starts_with(b"SIT!") {
        let mut at = 22;
        let mut folder: Vec<String> = Vec::new();
        while rows.len() < MAX_ENTRIES {
            let Some(head) = d.part(at, 112) else { break };
            let name = head.words(3, usize::from(head.u8(2)?).min(63))?;
            at += 112;
            match head.u8(0)? & 0x7f {
                32 => folder.push(name),
                33 => {
                    folder.pop();
                }
                _ => {
                    let full = u64::from(head.be32(84)?) + u64::from(head.be32(88)?);
                    folder.push(name);
                    rows.push((folder.join("/"), Some(full)));
                    folder.pop();
                    at = at
                        .checked_add(head.be32(92)? as usize)?
                        .checked_add(head.be32(96)? as usize)?;
                }
            }
        }
        return Some(rows);
    }
    if !d.starts_with(b"StuffIt (c)1997") {
        return None;
    }
    // The newer form links its entries together.
    let mut at = d.be32(88)? as usize;
    let mut names: std::collections::HashMap<usize, String> = Default::default();
    while d.be32(at) == Some(0xa5a5_a5a5) && rows.len() < MAX_ENTRIES {
        let flags = d.u8(at + 9)?;
        let (next, parent) = (d.be32(at + 22)? as usize, d.be32(at + 26)? as usize);
        let size = usize::from(d.be16(at + 30)?);
        let folder = flags & 0x40 != 0;
        let extra = if folder {
            0
        } else {
            usize::from(d.u8(at + 47)?)
        };
        let own = d.words(at + 48 + extra, size)?;
        let name = names
            .get(&parent)
            .map_or(own.clone(), |p| format!("{p}/{own}"));
        names.insert(at, name.clone());
        rows.push((name, (!folder).then_some(d.be32(at + 34)?.into())));
        if folder {
            at = d.be32(at + 34)? as usize;
        } else {
            at = next;
        }
        if at == 0 || names.contains_key(&at) {
            break;
        }
    }
    Some(rows)
}

/// The read-only file system of snaps and AppImages.
fn squashfs(d: &[u8]) -> Option<Rows> {
    if !d.starts_with(b"hsqs") || d.le16(28)? != 4 {
        return None;
    }
    let packing = d.le16(20)?;
    let (root, inodes, folders) = (d.le64(32)?, d.le64(64)? as usize, d.le64(72)? as usize);
    let end = d.le64(80)? as usize;
    // Both tables are blocks of 8 kB, each packed by itself.
    let unpack =
        |from: usize, to: usize| -> Option<(Vec<u8>, std::collections::HashMap<usize, usize>)> {
            let mut out = Vec::new();
            let mut places = std::collections::HashMap::new();
            let mut at = from;
            while at < to && out.len() < 256 << 20 {
                places.insert(at - from, out.len());
                let head = d.le16(at)?;
                let block = d.part(at + 2, usize::from(head & 0x7fff))?;
                if head & 0x8000 != 0 {
                    out.extend_from_slice(block);
                } else {
                    match packing {
                        1 => {
                            flate2::read::ZlibDecoder::new(block)
                                .take(8192)
                                .read_to_end(&mut out)
                                .ok()?;
                        }
                        2 => {
                            lzma_rust2::LzmaReader::new_mem_limit(block, 64 * 1024, None)
                                .ok()?
                                .take(8192)
                                .read_to_end(&mut out)
                                .ok()?;
                        }
                        4 => {
                            lzma_rust2::XzReader::new_mem_limit(block, false, 64 * 1024)
                                .take(8192)
                                .read_to_end(&mut out)
                                .ok()?;
                        }
                        5 => {
                            let start = out.len();
                            let mut own = Vec::new();
                            lz4_block(block, &mut own, 8192)?;
                            out.truncate(start);
                            out.extend(own);
                        }
                        6 => {
                            ruzstd::decoding::StreamingDecoder::new(block)
                                .ok()?
                                .take(8192)
                                .read_to_end(&mut out)
                                .ok()?;
                        }
                        _ => return None,
                    }
                }
                at += 2 + block.len();
            }
            Some((out, places))
        };
    let (nodes, node_at) = unpack(inodes, folders)?;
    let (names, name_at) = unpack(folders, end)?;
    let (nodes, names) = (nodes.as_slice(), names.as_slice());
    let mut rows = Rows::new();
    let mut waiting = vec![(root, String::new())];
    while let Some((node, path)) = waiting.pop() {
        let at = node_at.get(&((node >> 16) as usize))? + (node & 0xffff) as usize;
        let (block, size, offset) = match nodes.le16(at)? {
            1 => (
                nodes.le32(at + 16)?,
                u32::from(nodes.le16(at + 24)?),
                nodes.le16(at + 26)?,
            ),
            8 => (
                nodes.le32(at + 24)?,
                nodes.le32(at + 20)?,
                nodes.le16(at + 34)?,
            ),
            _ => continue,
        };
        let mut p = name_at.get(&(block as usize))? + usize::from(offset);
        let end = p + (size as usize).saturating_sub(3);
        while p < end {
            let (count, start) = (names.le32(p)?, names.le32(p + 4)?);
            p += 12;
            for _ in 0..=count.min(255) {
                let (offset, kind, size) = (
                    names.le16(p)?,
                    names.le16(p + 4)?,
                    usize::from(names.le16(p + 6)?) + 1,
                );
                let name = format!(
                    "{path}{}",
                    String::from_utf8_lossy(names.part(p + 8, size)?)
                );
                p += 8 + size;
                let child = u64::from(start) << 16 | u64::from(offset);
                if kind == 1 {
                    waiting.push((child, format!("{name}/")));
                    rows.push((format!("{name}/"), None));
                } else {
                    let own = node_at.get(&(start as usize))? + usize::from(offset);
                    let full = match nodes.le16(own)? {
                        2 => Some(nodes.le32(own + 28)?.into()),
                        9 => Some(nodes.le64(own + 24)?),
                        _ => None,
                    };
                    rows.push((name, full));
                }
                if rows.len() >= MAX_ENTRIES {
                    return Some(rows);
                }
            }
        }
    }
    Some(rows)
}
