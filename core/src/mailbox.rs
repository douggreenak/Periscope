//! Outlook's mailbox files: which folders there are, and the messages in them.
//!
//! They can be far larger than memory, so only what is needed is read.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::bytes::Bytes;
use crate::reports::date;
use crate::text::max_text;

/// How the letters are swapped in most of these files.
#[rustfmt::skip]
const SWAP: [u8; 256] = [0x47, 0xf1, 0xb4, 0xe6, 0x0b, 0x6a, 0x72, 0x48, 0x85, 0x4e, 0x9e, 0xeb, 0xe2, 0xf8, 0x94, 0x53, 0xe0, 0xbb, 0xa0, 0x02, 0xe8, 0x5a, 0x09, 0xab, 0xdb, 0xe3, 0xba, 0xc6, 0x7c, 0xc3, 0x10, 0xdd, 0x39, 0x05, 0x96, 0x30, 0xf5, 0x37, 0x60, 0x82, 0x8c, 0xc9, 0x13, 0x4a, 0x6b, 0x1d, 0xf3, 0xfb, 0x8f, 0x26, 0x97, 0xca, 0x91, 0x17, 0x01, 0xc4, 0x32, 0x2d, 0x6e, 0x31, 0x95, 0xff, 0xd9, 0x23, 0xd1, 0x00, 0x5e, 0x79, 0xdc, 0x44, 0x3b, 0x1a, 0x28, 0xc5, 0x61, 0x57, 0x20, 0x90, 0x3d, 0x83, 0xb9, 0x43, 0xbe, 0x67, 0xd2, 0x46, 0x42, 0x76, 0xc0, 0x6d, 0x5b, 0x7e, 0xb2, 0x0f, 0x16, 0x29, 0x3c, 0xa9, 0x03, 0x54, 0x0d, 0xda, 0x5d, 0xdf, 0xf6, 0xb7, 0xc7, 0x62, 0xcd, 0x8d, 0x06, 0xd3, 0x69, 0x5c, 0x86, 0xd6, 0x14, 0xf7, 0xa5, 0x66, 0x75, 0xac, 0xb1, 0xe9, 0x45, 0x21, 0x70, 0x0c, 0x87, 0x9f, 0x74, 0xa4, 0x22, 0x4c, 0x6f, 0xbf, 0x1f, 0x56, 0xaa, 0x2e, 0xb3, 0x78, 0x33, 0x50, 0xb0, 0xa3, 0x92, 0xbc, 0xcf, 0x19, 0x1c, 0xa7, 0x63, 0xcb, 0x1e, 0x4d, 0x3e, 0x4b, 0x1b, 0x9b, 0x4f, 0xe7, 0xf0, 0xee, 0xad, 0x3a, 0xb5, 0x59, 0x04, 0xea, 0x40, 0x55, 0x25, 0x51, 0xe5, 0x7a, 0x89, 0x38, 0x68, 0x52, 0x7b, 0xfc, 0x27, 0xae, 0xd7, 0xbd, 0xfa, 0x07, 0xf4, 0xcc, 0x8e, 0x5f, 0xef, 0x35, 0x9c, 0x84, 0x2b, 0x15, 0xd5, 0x77, 0x34, 0x49, 0xb6, 0x12, 0x0a, 0x7f, 0x71, 0x88, 0xfd, 0x9d, 0x18, 0x41, 0x7d, 0x93, 0xd8, 0x58, 0x2c, 0xce, 0xfe, 0x24, 0xaf, 0xde, 0xb8, 0x36, 0xc8, 0xa1, 0x80, 0xa6, 0x99, 0x98, 0xa8, 0x2f, 0x0e, 0x81, 0x65, 0x73, 0xe4, 0xc2, 0xa2, 0x8a, 0xd4, 0xe1, 0x11, 0xd0, 0x08, 0x8b, 0x2a, 0xf2, 0xed, 0x9a, 0x64, 0x3f, 0xc1, 0x6c, 0xf9, 0xec];

/// More than the longest message shown.
const MAX_BLOCK: usize = 16 * 1024 * 1024;

struct Mailbox {
    file: RefCell<File>,
    /// Since Outlook 2003, with numbers twice as long.
    wide: bool,
    /// Since Outlook 2013, for accounts on a server: larger and packed pieces.
    packed: bool,
    swapped: bool,
    /// Where each block is, its size, and its size once unpacked.
    blocks: HashMap<u64, (u64, usize, usize)>,
}

/// One folder, message or other thing: its data, more data, and its parent.
#[derive(Clone, Copy)]
struct Node {
    data: u64,
    more: u64,
    parent: u32,
}

pub(crate) fn read(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut head = [0; 600];
    file.read_exact(&mut head).ok()?;
    let d = head.as_slice();
    if !d.starts_with(b"!BDN") {
        return None;
    }
    let version = d.le16(10)?;
    let wide = version >= 23;
    let kind = d.u8(if wide { 513 } else { 461 })?;
    if kind > 1 {
        return Some("Outlook mailbox\n\nIt is encrypted.".into());
    }
    let mut mail = Mailbox {
        file: RefCell::new(file),
        wide,
        packed: version >= 36,
        swapped: kind == 1,
        blocks: HashMap::new(),
    };
    let place = |w, n| {
        if wide {
            d.le64(w)
        } else {
            d.le32(n).map(u64::from)
        }
    };
    let mut blocks = Vec::new();
    mail.tree(place(240, 196)?, 0, &mut blocks);
    for b in blocks {
        let (id, at, size) = if wide {
            (b.le64(0)?, b.le64(8)?, b.le16(16)?)
        } else {
            (b.le32(0)?.into(), b.le32(4)?.into(), b.le16(8)?)
        };
        // Packed ones also say how large they become.
        let full = if mail.packed { b.le16(18)? } else { size };
        mail.blocks.insert(id & !1, (at, size.into(), full.into()));
    }
    let mut leaves = Vec::new();
    mail.tree(place(224, 188)?, 0, &mut leaves);
    let mut nodes: BTreeMap<u32, Node> = BTreeMap::new();
    for n in leaves {
        let (id, node) = if wide {
            let node = Node {
                data: n.le64(8)?,
                more: n.le64(16)?,
                parent: n.le32(24)?,
            };
            (n.le32(0)?, node)
        } else {
            let node = Node {
                data: n.le32(4)?.into(),
                more: n.le32(8)?.into(),
                parent: n.le32(12)?,
            };
            (n.le32(0)?, node)
        };
        nodes.insert(id, node);
    }
    Some(mail.report(&nodes))
}

impl Mailbox {
    fn get(&self, at: u64, size: usize) -> Option<Vec<u8>> {
        let mut file = self.file.borrow_mut();
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut out = vec![0; size];
        file.read_exact(&mut out).ok()?;
        Some(out)
    }

    /// The lowest entries of one of the two trees that hold the file together.
    fn tree(&self, at: u64, depth: usize, out: &mut Vec<Vec<u8>>) -> Option<()> {
        if depth > 8 || out.len() > 20_000_000 {
            return None;
        }
        let page = self.get(at, if self.packed { 4096 } else { 512 })?;
        let (count, size, level) = if self.packed {
            (page.le16(4056)?, page.u8(4060)?, page.u8(4061)?)
        } else {
            let foot = if self.wide { 488 } else { 496 };
            let count = page.u8(foot)?.into();
            (count, page.u8(foot + 2)?, page.u8(foot + 3)?)
        };
        for i in 0..usize::from(count) {
            let entry = page.part(i * usize::from(size), size.into())?;
            if level == 0 {
                out.push(entry.to_vec());
            } else {
                let next = if self.wide {
                    entry.le64(16)?
                } else {
                    entry.le32(8)?.into()
                };
                self.tree(next, depth + 1, out);
            }
        }
        Some(())
    }

    fn block(&self, id: u64) -> Option<Vec<u8>> {
        let &(at, size, full) = self.blocks.get(&(id & !1))?;
        let mut d = self.get(at, size)?;
        if full != size {
            let mut out = Vec::new();
            let unpacking = flate2::read::ZlibDecoder::new(d.as_slice());
            unpacking.take(1 << 16).read_to_end(&mut out).ok()?;
            d = out;
        }
        // Those that the file keeps for itself are left as they are.
        if self.swapped && id & 2 == 0 {
            d.iter_mut().for_each(|b| *b = SWAP[usize::from(*b)]);
        }
        Some(d)
    }

    /// The pieces that make up something's data.
    fn pieces(&self, id: u64, depth: usize, out: &mut Vec<Vec<u8>>) -> Option<()> {
        if depth > 3 || out.iter().map(Vec::len).sum::<usize>() > MAX_BLOCK {
            return None;
        }
        let d = self.block(id)?;
        if id & 2 == 0 {
            out.push(d);
            return Some(());
        }
        if d.u8(0)? != 1 {
            return None;
        }
        for i in 0..usize::from(d.le16(2)?) {
            let next = if self.wide {
                d.le64(8 + i * 8)?
            } else {
                d.le32(8 + i * 4)?.into()
            };
            self.pieces(next, depth + 1, out)?;
        }
        Some(())
    }

    /// Finds a part that belongs to one message only.
    fn inside(&self, id: u64, wanted: u32, depth: usize) -> Option<u64> {
        if id == 0 || depth > 3 {
            return None;
        }
        let d = self.block(id)?;
        let (start, unit) = if self.wide { (8, 8) } else { (4, 4) };
        let long = |at: usize| {
            if self.wide {
                d.le64(at)
            } else {
                d.le32(at).map(u64::from)
            }
        };
        let level = d.u8(1)?;
        let step = if level == 0 { 3 * unit } else { 2 * unit };
        for i in 0..usize::from(d.le16(2)?) {
            let at = start + i * step;
            if level == 0 {
                if d.le32(at)? == wanted {
                    return long(at + unit);
                }
            } else if let Some(found) = self.inside(long(at + unit)?, wanted, depth + 1) {
                return Some(found);
            }
        }
        None
    }

    /// What is known of a folder or message, by number.
    fn properties(&self, node: Node) -> Option<HashMap<u16, (u16, Vec<u8>)>> {
        let mut heap = Vec::new();
        self.pieces(node.data, 0, &mut heap)?;
        let first = heap.first()?;
        if first.u8(2)? != 0xec || first.u8(3)? != 0xbc {
            return None;
        }
        // Everything in the heap goes by its piece and number.
        let item = |id: u32| {
            // Larger pieces hold more things, so fewer bits tell the piece.
            let bits = if self.packed { 19 } else { 16 };
            let piece: &Vec<u8> = heap.get((id >> bits) as usize)?;
            let map = usize::from(piece.le16(0)?);
            let n = (id >> 5 & ((1 << (bits - 5)) - 1)) as usize;
            let from = usize::from(piece.le16(map + 4 + n.checked_sub(1)? * 2)?);
            let to = usize::from(piece.le16(map + 4 + n * 2)?);
            piece.get(from..to)
        };
        let root = item(first.le32(4)?)?;
        let (levels, mut lists) = (root.u8(3)?, vec![root.le32(4)?]);
        for _ in 0..levels.min(8) {
            let mut next = Vec::new();
            for l in lists {
                next.extend(item(l)?.chunks_exact(6).filter_map(|c| c.le32(2)));
            }
            lists = next;
        }
        let mut out = HashMap::new();
        for l in lists {
            for c in item(l)?.chunks_exact(8) {
                let (number, kind, value) = (c.le16(0)?, c.le16(2)?, c.le32(4)?);
                let data = if matches!(kind, 2 | 3 | 11) {
                    value.to_le_bytes().to_vec()
                } else if value & 31 == 0 {
                    item(value).unwrap_or_default().to_vec()
                } else if matches!(number, 0x37 | 0x1000 | 0x0c1a | 0x3001) {
                    let mut all = Vec::new();
                    if let Some(id) = self.inside(node.more, value, 0) {
                        self.pieces(id, 0, &mut all);
                    }
                    all.concat()
                } else {
                    continue;
                };
                out.insert(number, (kind, data));
            }
        }
        Some(out)
    }

    fn report(&self, nodes: &BTreeMap<u32, Node>) -> String {
        let mut folders: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        let mut mail: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for (&id, n) in nodes {
            match id & 31 {
                2 if n.parent != id => folders.entry(n.parent).or_default().push(id),
                4 => mail.entry(n.parent).or_default().push(id),
                _ => {}
            }
        }
        let total: usize = mail.values().map(Vec::len).sum();
        let mut out = format!("Outlook mailbox of {total} messages\n");
        // Outlook starts every mailbox from this folder.
        let mut todo = vec![(0x122, String::new())];
        let mut met = 0;
        while let Some((id, path)) = todo.pop() {
            met += 1;
            if met > nodes.len() || out.len() > max_text() {
                break;
            }
            let name = nodes
                .get(&id)
                .and_then(|&n| self.properties(n))
                .map_or(String::new(), |p| words(&p, 0x3001));
            let path = match (path.is_empty(), name.is_empty()) {
                (_, true) => path,
                (true, _) => name,
                _ => format!("{path} / {name}"),
            };
            for &f in folders.get(&id).into_iter().flatten().rev() {
                todo.push((f, path.clone()));
            }
            let list = mail.get(&id).map_or(&[][..], Vec::as_slice);
            if list.is_empty() {
                continue;
            }
            let _ = writeln!(out, "\n──── {path} ({}) ────", list.len());
            for m in list {
                if out.len() > max_text() {
                    out.push_str("\n… and more\n");
                    break;
                }
                let Some(p) = self.properties(nodes[m]) else {
                    continue;
                };
                self.message(&p, &mut out);
            }
        }
        out
    }

    fn message(&self, p: &HashMap<u16, (u16, Vec<u8>)>, out: &mut String) {
        let when = p
            .get(&0x0e06)
            .or_else(|| p.get(&0x0039))
            .and_then(|v| v.1.le64(0))
            // Tenths of a microsecond since 1601.
            .map_or(String::new(), |t| {
                date((t / 10_000_000) as i64 - 11_644_473_600)
            });
        let subject = words(p, 0x37);
        // A mark for how much of it is only "Re:".
        let subject = match subject.chars().next() {
            Some('\u{1}') => subject.chars().skip(2).collect(),
            _ => subject,
        };
        let _ = writeln!(out, "\n{subject}\nFrom: {}    {when}", words(p, 0x0c1a));
        let body = words(p, 0x1000);
        let short: String = body.trim().chars().take(2000).collect();
        if !short.is_empty() {
            let _ = writeln!(out, "\n{}", short.replace('\r', ""));
        }
    }
}

fn words(p: &HashMap<u16, (u16, Vec<u8>)>, number: u16) -> String {
    match p.get(&number) {
        Some((0x1f, d)) => {
            let units: Vec<u16> = d
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&units)
        }
        Some((0x1e, d)) => d.iter().map(|&b| b as char).collect(),
        _ => String::new(),
    }
}
