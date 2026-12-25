//! What is inside data files, programs and system files, told in words.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::bytes::Bytes;
use crate::text::max_text;

pub(crate) const EXTENSIONS: &[&str] = &[
    "exe", "dll", "sys", "so", "o", "dylib", "class", "wasm", "lnk", "torrent", "plist", "dbf",
    "npy", "mat", "parquet", "avro", "hdf5", "h5", "pcap", "pcapng", "mid", "midi", "mod", "xm",
    "it", "s3m", "mdb", "accdb", "pkl", "img", "vhd", "vhdx", "vmdk", "vdi", "qcow2", "dmg",
    "evtx", "pst", "ost", "feather", "arrow", "orc", "npz", "pyc", "jt", "x_b", "prt", "asm",
    "sab", "mb", "hex", "ihex", "ihx", "srec", "s19",
];

/// The report on `path`, or `None` if its format is not one of these or the
/// file is not what it claims.
pub(crate) fn read(path: &Path, format: &str) -> Option<String> {
    if !EXTENSIONS.contains(&format) {
        return None;
    }
    if matches!(
        format,
        "img" | "vhd" | "vhdx" | "vmdk" | "vdi" | "qcow2" | "dmg"
    ) {
        return disk(path, format);
    }
    if matches!(format, "pst" | "ost") {
        return crate::mailbox::read(path);
    }
    let mut data = Vec::new();
    File::open(path)
        .ok()?
        .take(256 * 1024 * 1024)
        .read_to_end(&mut data)
        .ok()?;
    let d = data.as_slice();
    match format {
        "exe" | "dll" | "sys" => windows(d),
        "so" | "o" | "dylib" => elf(d).or_else(|| mach(d)),
        "class" => java(d),
        "wasm" => wasm(d),
        "lnk" => shortcut(d),
        "torrent" => torrent(d),
        "plist" => plist(d),
        "dbf" => dbf(d),
        "npy" => npy(d),
        "npz" => arrays(d),
        "feather" | "arrow" => arrow(d),
        "orc" => orc(d),
        "pyc" => python(d),
        "jt" => crate::parts::jt(d),
        "x_b" => crate::parts::parasolid(d),
        "prt" | "asm" => crate::parts::creo(d),
        "sab" => crate::parts::acis(d),
        "mb" => crate::parts::maya(d),
        "hex" | "ihex" | "ihx" | "srec" | "s19" => crate::parts::firmware(d),
        "mat" => mat(d),
        "parquet" => parquet(d),
        "avro" => avro(d),
        "hdf5" | "h5" => hdf5(d),
        "pcap" | "pcapng" => capture(d),
        "mid" | "midi" => midi(d),
        "mod" | "xm" | "it" | "s3m" => tracker(d),
        "mdb" | "accdb" => access(d),
        "pkl" => pickle(d),
        "evtx" => events(d),
        _ => None,
    }
}

fn long(n: u64) -> String {
    crate::text::bytes(n)
}

// ---- Programs ----

fn windows(d: &[u8]) -> Option<String> {
    if !d.starts_with(b"MZ") {
        return None;
    }
    let pe = d.le32(60)? as usize;
    if d.part(pe, 4)? != b"PE\0\0" {
        return Some("DOS program".into());
    }
    let machine = match d.le16(pe + 4)? {
        0x14c => "32-bit Intel",
        0x8664 => "64-bit Intel",
        0xaa64 => "64-bit ARM",
        0x1c4 => "32-bit ARM",
        _ => "another processor",
    };
    let count = usize::from(d.le16(pe + 6)?);
    let flags = d.le16(pe + 22)?;
    let head = pe + 24;
    let wide = d.le16(head)? == 0x20b;
    let kind = match (flags & 0x2000 != 0, d.le16(head + 68)?) {
        (true, _) => "Windows library",
        (_, 1) => "Windows driver",
        (_, 3) => "Windows command-line program",
        _ => "Windows program",
    };
    let mut out = format!("{kind} for {machine}\n");
    let table = head + usize::from(d.le16(pe + 20)?);
    let mut parts = Vec::new();
    for i in 0..count.min(96) {
        let at = table + i * 40;
        parts.push((
            d.words(at, 8)?,
            d.le32(at + 12)?,
            d.le32(at + 16)?,
            d.le32(at + 20)?,
        ));
    }
    let place = |address: u32| -> Option<usize> {
        let p = parts
            .iter()
            .find(|p| address >= p.1 && address - p.1 < p.2)?;
        Some((address - p.1 + p.3) as usize)
    };
    let directory = |i: usize| -> Option<usize> {
        let at = head + if wide { 112 } else { 96 } + i * 8;
        d.le32(at).filter(|&a| a != 0).and_then(place)
    };
    let name = |at: usize| d.words(at, 256.min(d.len().saturating_sub(at)));
    // The version record is a tree of UTF-16 names and values.
    let wide_text = |s: &str| {
        s.encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<u8>>()
    };
    if let Some(at) = memchr::memmem::find(d, &wide_text("StringFileInfo")) {
        let block = &d[at..d.len().min(at + 8192)];
        for key in [
            "FileDescription",
            "ProductName",
            "FileVersion",
            "CompanyName",
            "LegalCopyright",
        ] {
            let Some(from) = memchr::memmem::find(block, &wide_text(key)) else {
                continue;
            };
            let from = from + key.len() * 2;
            let units: Vec<u16> = block[from..]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let value: Vec<u16> = units
                .into_iter()
                .skip_while(|&u| u == 0)
                .take_while(|&u| u != 0)
                .take(300)
                .collect();
            let _ = writeln!(out, "{key}: {}", String::from_utf16_lossy(&value));
        }
    }
    out.push_str("\nParts\n");
    for p in &parts {
        let _ = writeln!(out, "  {:<10}{:>12}", p.0, long(p.2.into()));
    }
    if let Some(mut at) = directory(1) {
        if d.le32(at + 12).is_some_and(|n| n != 0) {
            out.push_str("\nUses\n");
        }
        for _ in 0..500 {
            let Some(n) = d.le32(at + 12).filter(|&n| n != 0).and_then(place) else {
                break;
            };
            let _ = writeln!(out, "  {}", name(n)?);
            at += 20;
        }
    }
    if let Some(at) = directory(0) {
        let count = d.le32(at + 24)? as usize;
        let names = place(d.le32(at + 32)?);
        let _ = writeln!(
            out,
            "\nOffers {count} function{}",
            if count == 1 { "" } else { "s" }
        );
        for i in 0..count.min(2000) {
            let Some(n) = names.and_then(|n| d.le32(n + i * 4)).and_then(place) else {
                break;
            };
            let _ = writeln!(out, "  {}", name(n)?);
        }
    }
    Some(out)
}

fn elf(d: &[u8]) -> Option<String> {
    if !d.starts_with(b"\x7fELF") {
        return None;
    }
    let wide = d.u8(4)? == 2;
    let big = d.u8(5)? == 2;
    let n16 = |at| d.n16(at, big).map(usize::from);
    let n32 = |at| d.n32(at, big).map(|v| v as usize);
    let word = |at: usize| {
        if !wide {
            n32(at)
        } else if big {
            d.be64(at).map(|v| v as usize)
        } else {
            d.le64(at).map(|v| v as usize)
        }
    };
    let kind = match n16(16)? {
        1 => "Compiled part of a Unix program",
        2 => "Unix program",
        3 => "Unix program or library",
        4 => "Memory dump of a Unix program",
        _ => "Unix binary",
    };
    let machine = match n16(18)? {
        3 => "32-bit Intel",
        62 => "64-bit Intel",
        40 => "32-bit ARM",
        183 => "64-bit ARM",
        243 => "RISC-V",
        8 => "MIPS",
        20 | 21 => "PowerPC",
        _ => "another processor",
    };
    let mut out = format!("{kind} for {machine}\n");
    let table = word(if wide { 40 } else { 32 })?;
    let base = if wide { 58 } else { 46 };
    let (step, count, names) = (n16(base)?, n16(base + 2)?, n16(base + 4)?);
    // name, type, offset, size, link
    let part = |i: usize| -> Option<(usize, usize, usize, usize, usize)> {
        let at = table.checked_add(i.checked_mul(step)?)?;
        Some(if wide {
            (
                n32(at)?,
                n32(at + 4)?,
                word(at + 24)?,
                word(at + 32)?,
                n32(at + 40)?,
            )
        } else {
            (
                n32(at)?,
                n32(at + 4)?,
                n32(at + 16)?,
                n32(at + 20)?,
                n32(at + 24)?,
            )
        })
    };
    let text = |table: usize, at: usize| -> Option<String> {
        let at = table.checked_add(at)?;
        d.words(at, 512.min(d.len().checked_sub(at)?))
    };
    let title = part(names).map_or(0, |p| p.2);
    let (mut uses, mut offers, mut parts) = (Vec::new(), Vec::new(), String::new());
    for i in 0..count {
        let Some((name, kind, at, size, link)) = part(i) else {
            break;
        };
        if name != 0 {
            let _ = writeln!(
                parts,
                "  {:<24}{:>12}",
                text(title, name).unwrap_or_default(),
                long(size as u64)
            );
        }
        let strings = part(link).map_or(0, |p| p.2);
        if kind == 6 {
            let step = if wide { 16 } else { 8 };
            for n in 0..size / step {
                let (Some(tag), Some(v)) = (word(at + n * step), word(at + n * step + step / 2))
                else {
                    break;
                };
                if tag == 0 {
                    break;
                }
                if tag == 1 {
                    uses.extend(text(strings, v));
                }
            }
        }
        if kind == 11 {
            let step = if wide { 24 } else { 16 };
            for n in 1..(size / step).min(20_000) {
                let at = at + n * step;
                let (Some(name), Some(place)) = (n32(at), n16(at + if wide { 6 } else { 14 }))
                else {
                    break;
                };
                if place != 0 && offers.len() < 2000 {
                    offers.extend(text(strings, name));
                }
            }
        }
    }
    let _ = write!(out, "\nParts\n{parts}");
    if !uses.is_empty() {
        let _ = write!(out, "\nUses\n  {}\n", uses.join("\n  "));
    }
    if !offers.is_empty() {
        let _ = write!(out, "\nOffers\n  {}\n", offers.join("\n  "));
    }
    Some(out)
}

fn mach(d: &[u8]) -> Option<String> {
    let machine = |kind: u32| match kind {
        7 => "32-bit Intel",
        0x0100_0007 => "64-bit Intel",
        12 => "32-bit ARM",
        0x0100_000c => "64-bit ARM (Apple silicon)",
        _ => "another processor",
    };
    // Several programs in one, for different processors.
    if d.be32(0)? == 0xcafe_babe {
        let mut out = String::from("macOS program for several processors\n");
        for i in 0..(d.be32(4)? as usize).min(16) {
            let at = 8 + i * 20;
            let (start, size) = (d.be32(at + 8)? as usize, d.be32(at + 12)? as usize);
            let _ = writeln!(out, "\n── {} ──", machine(d.be32(at)?));
            out.push_str(&d.part(start, size).and_then(mach).unwrap_or_default());
        }
        return Some(out);
    }
    let start = match d.le32(0)? {
        0xfeed_facf => 32,
        0xfeed_face => 28,
        _ => return None,
    };
    let kind = match d.le32(12)? {
        1 => "Compiled part of a macOS program",
        2 => "macOS program",
        6 => "macOS library",
        8 => "macOS bundle",
        _ => "macOS binary",
    };
    let mut out = format!("{kind} for {}\n", machine(d.le32(4)?));
    let mut at = start;
    let (mut parts, mut uses) = (String::new(), String::new());
    for _ in 0..d.le32(16)?.min(10_000) {
        let (command, size) = (d.le32(at)? & 0x7fff_ffff, d.le32(at + 4)? as usize);
        match command {
            0x19 => {
                let _ = writeln!(
                    parts,
                    "  {:<20}{:>12}",
                    d.words(at + 8, 16)?,
                    long(d.le64(at + 48)?)
                );
            }
            0xc | 0x18 | 0x1f => {
                let name = d.le32(at + 8)? as usize;
                let _ = writeln!(uses, "  {}", d.words(at + name, size.checked_sub(name)?)?);
            }
            _ => {}
        }
        at = at.checked_add(size.max(8))?;
    }
    let _ = write!(out, "\nParts\n{parts}");
    if !uses.is_empty() {
        let _ = write!(out, "\nUses\n{uses}");
    }
    Some(out)
}

fn java(d: &[u8]) -> Option<String> {
    if d.be32(0)? != 0xcafe_babe {
        return None;
    }
    let major = d.be16(6)?;
    let count = usize::from(d.be16(8)?);
    let mut words: HashMap<usize, String> = HashMap::new();
    let mut classes: HashMap<usize, usize> = HashMap::new();
    let (mut at, mut i) = (10, 1);
    while i < count {
        let kind = d.u8(at)?;
        at += 1 + match kind {
            1 => {
                let size = usize::from(d.be16(at + 1)?);
                words.insert(
                    i,
                    String::from_utf8_lossy(d.part(at + 3, size)?).into_owned(),
                );
                2 + size
            }
            7 => {
                classes.insert(i, d.be16(at + 1)?.into());
                2
            }
            8 | 16 | 19 | 20 => 2,
            15 => 3,
            3 | 4 | 9..=12 | 17 | 18 => 4,
            5 | 6 => {
                i += 1;
                8
            }
            _ => return None,
        };
        i += 1;
    }
    let class = |i: u16| {
        classes
            .get(&usize::from(i))
            .and_then(|n| words.get(n))
            .cloned()
            .unwrap_or_default()
            .replace('/', ".")
    };
    let mut out = format!(
        "Compiled Java class, for Java {} and later\n\nclass {}\nextends {}\n",
        major.saturating_sub(44),
        class(d.be16(at + 2)?),
        class(d.be16(at + 4)?)
    );
    at += 6;
    let faces = usize::from(d.be16(at)?);
    for i in 0..faces {
        let _ = writeln!(out, "implements {}", class(d.be16(at + 2 + i * 2)?));
    }
    at += 2 + faces * 2;
    for title in ["Fields", "Methods"] {
        let _ = writeln!(out, "\n{title}");
        let count = d.be16(at)?;
        at += 2;
        for _ in 0..count {
            let get = |at| d.be16(at).and_then(|i| words.get(&usize::from(i)));
            let _ = writeln!(out, "  {} {}", get(at + 2)?, get(at + 4)?);
            let extras = d.be16(at + 6)?;
            at += 8;
            for _ in 0..extras {
                at = at.checked_add(6)?.checked_add(d.be32(at + 2)? as usize)?;
            }
        }
    }
    Some(out)
}

fn leb(d: &[u8], at: &mut usize) -> Option<u64> {
    let mut v = 0;
    for shift in (0..63).step_by(7) {
        let b = d.u8(*at)?;
        *at += 1;
        v |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

fn wasm(d: &[u8]) -> Option<String> {
    if !d.starts_with(b"\0asm") {
        return None;
    }
    if d.le32(4)? != 1 {
        return Some(format!("WebAssembly component, {}", long(d.len() as u64)));
    }
    let mut out = String::from("WebAssembly program\n");
    let mut at = 8;
    let text = |at: &mut usize| -> Option<String> {
        let size = leb(d, at)? as usize;
        let s = String::from_utf8_lossy(d.part(*at, size)?).into_owned();
        *at += size;
        Some(s)
    };
    const KINDS: [&str; 5] = ["function", "table", "memory", "global", "tag"];
    while let Some(&kind) = d.get(at) {
        at += 1;
        let size = leb(d, &mut at)? as usize;
        let next = at.checked_add(size)?;
        let mut p = at;
        match kind {
            2 | 7 => {
                let count = leb(d, &mut p)?;
                let _ = writeln!(
                    out,
                    "\n{} {count}",
                    if kind == 2 { "Needs" } else { "Offers" }
                );
                for _ in 0..count.min(3000) {
                    let mut name = text(&mut p)?;
                    if kind == 2 {
                        name = format!("{name}.{}", text(&mut p)?);
                    }
                    let what = d.u8(p)?;
                    p += 1;
                    let _ = writeln!(
                        out,
                        "  {:<10}{name}",
                        KINDS.get(usize::from(what)).unwrap_or(&"?")
                    );
                    if kind == 7 {
                        leb(d, &mut p)?;
                        continue;
                    }
                    match what {
                        0 => {
                            leb(d, &mut p)?;
                        }
                        3 => p += 2,
                        _ => {
                            p += usize::from(what == 1);
                            let limit = leb(d, &mut p)?;
                            leb(d, &mut p)?;
                            if limit & 1 != 0 {
                                leb(d, &mut p)?;
                            }
                        }
                    }
                }
            }
            10 => {
                let count = leb(d, &mut p)?;
                let _ = writeln!(out, "\nCode: {count} functions, {}", long(size as u64));
            }
            0 => {
                let _ = writeln!(out, "\nNote: {}, {}", text(&mut p)?, long(size as u64));
            }
            _ => {}
        }
        at = next;
    }
    Some(out)
}

fn shortcut(d: &[u8]) -> Option<String> {
    if d.le32(0)? != 0x4c {
        return None;
    }
    let flags = d.le32(20)?;
    let mut at = 76;
    if flags & 1 != 0 {
        at += 2 + usize::from(d.le16(at)?);
    }
    let mut out = String::from("Windows shortcut\n\n");
    if flags & 2 != 0 {
        let base = d.le32(at + 16)? as usize;
        if d.le32(at + 8)? & 1 != 0 && base != 0 {
            let _ = writeln!(
                out,
                "Opens: {}",
                d.words(at + base, 260.min(d.len() - at - base))?
            );
        } else {
            let net = at + d.le32(at + 20)? as usize;
            let name = net + d.le32(net + 8)? as usize;
            let _ = writeln!(
                out,
                "Opens: {}",
                d.words(name, 260.min(d.len().checked_sub(name)?))?
            );
        }
        at += d.le32(at)? as usize;
    }
    for (bit, title) in [
        (4, "Description"),
        (8, "Relative path"),
        (16, "Starts in"),
        (32, "Given"),
        (64, "Icon"),
    ] {
        if flags & bit == 0 {
            continue;
        }
        let n = usize::from(d.le16(at)?);
        at += 2;
        let text = if flags & 0x80 != 0 {
            let units: Vec<u16> = d
                .part(at, n * 2)?
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            at += n * 2;
            String::from_utf16_lossy(&units)
        } else {
            at += n;
            d.words(at - n, n)?
        };
        let _ = writeln!(out, "{title}: {text}");
    }
    Some(out)
}

// ---- Trees of values ----

fn quote(d: &[u8]) -> String {
    match std::str::from_utf8(d) {
        Ok(s) if !s.contains(|c: char| c.is_control() && !matches!(c, '\n' | '\t' | '\r')) => {
            s.to_string()
        }
        _ => format!("({} of data)", long(d.len() as u64)),
    }
}

fn torrent(d: &[u8]) -> Option<String> {
    enum Item<'a> {
        Number(i64),
        Text(&'a [u8]),
        List(Vec<Item<'a>>),
        Map(BTreeMap<String, Item<'a>>),
    }
    impl Item<'_> {
        fn get(&self, key: &str) -> Option<&Item<'_>> {
            match self {
                Item::Map(m) => m.get(key),
                _ => None,
            }
        }
        fn text(&self) -> String {
            match self {
                Item::Number(n) => n.to_string(),
                Item::Text(t) => quote(t),
                Item::List(l) => l.iter().map(Item::text).collect::<Vec<_>>().join("/"),
                Item::Map(_) => String::new(),
            }
        }
        fn number(&self) -> u64 {
            match self {
                Item::Number(n) => (*n).max(0) as u64,
                _ => 0,
            }
        }
    }
    fn item<'a>(d: &'a [u8], at: &mut usize, depth: u32) -> Option<Item<'a>> {
        let until = |at: usize, end: u8| {
            let n = memchr::memchr(end, d.get(at..d.len().min(at + 32))?)?;
            std::str::from_utf8(&d[at..at + n])
                .ok()?
                .parse::<i64>()
                .ok()
                .map(|v| (v, at + n + 1))
        };
        if depth > 40 {
            return None;
        }
        match d.u8(*at)? {
            b'i' => {
                let (v, next) = until(*at + 1, b'e')?;
                *at = next;
                Some(Item::Number(v))
            }
            b'l' => {
                *at += 1;
                let mut out = Vec::new();
                while d.u8(*at)? != b'e' {
                    out.push(item(d, at, depth + 1)?);
                }
                *at += 1;
                Some(Item::List(out))
            }
            b'd' => {
                *at += 1;
                let mut out = BTreeMap::new();
                while d.u8(*at)? != b'e' {
                    let key = item(d, at, depth + 1)?.text();
                    out.insert(key, item(d, at, depth + 1)?);
                }
                *at += 1;
                Some(Item::Map(out))
            }
            _ => {
                let (size, next) = until(*at, b':')?;
                let text = d.part(next, usize::try_from(size).ok()?)?;
                *at = next + text.len();
                Some(Item::Text(text))
            }
        }
    }
    let root = item(d, &mut 0, 0)?;
    let info = root.get("info")?;
    let mut out = format!(
        "Torrent: {}\n\n",
        info.get("name").map(Item::text).unwrap_or_default()
    );
    for (key, title) in [
        ("announce", "Tracker"),
        ("comment", "Comment"),
        ("created by", "Made with"),
    ] {
        if let Some(v) = root.get(key) {
            let _ = writeln!(out, "{title}: {}", v.text());
        }
    }
    let mut rows = Vec::new();
    match info.get("files") {
        Some(Item::List(files)) => {
            for f in files {
                rows.push((
                    f.get("path").map(Item::text).unwrap_or_default(),
                    f.get("length").map(Item::number),
                ));
            }
        }
        _ => rows.push((
            info.get("name").map(Item::text).unwrap_or_default(),
            info.get("length").map(Item::number),
        )),
    }
    out.push('\n');
    let total = rows.iter().filter_map(|r| r.1).fold(0, u64::saturating_add);
    out.push_str(&crate::text::listing(
        format!("{} files, {}", rows.len(), long(total)),
        rows,
    ));
    Some(out)
}

fn plist(d: &[u8]) -> Option<String> {
    if !d.starts_with(b"bplist00") {
        return None;
    }
    let tail = d.len().checked_sub(32)?;
    let (each, link) = (usize::from(d.u8(tail + 6)?), usize::from(d.u8(tail + 7)?));
    let (root, table) = (d.be64(tail + 16)? as usize, d.be64(tail + 24)? as usize);
    struct Reader<'a> {
        d: &'a [u8],
        each: usize,
        link: usize,
        table: usize,
        written: usize,
    }
    impl Reader<'_> {
        fn number(&self, at: usize, size: usize) -> Option<u64> {
            Some(
                self.d
                    .part(at, size)?
                    .iter()
                    .fold(0, |v, &b| v << 8 | u64::from(b)),
            )
        }
        fn write(&mut self, i: usize, depth: usize, out: &mut String) -> Option<()> {
            self.written += 1;
            if depth > 40 || self.written > 200_000 || out.len() > max_text() {
                return None;
            }
            let at = self.number(
                self.table.checked_add(i.checked_mul(self.each)?)?,
                self.each,
            )? as usize;
            let kind = self.d.u8(at)?;
            let mut n = usize::from(kind & 15);
            let mut body = at + 1;
            if n == 15 && kind >> 4 >= 4 {
                let size = 1usize << (self.d.u8(body)? & 3);
                n = self.number(body + 1, size)? as usize;
                body += 1 + size;
            }
            let indent = "    ".repeat(depth);
            match kind >> 4 {
                0 => out.push_str(match kind {
                    8 => "false",
                    9 => "true",
                    _ => "null",
                }),
                1 => {
                    let _ = write!(out, "{}", self.number(body, 1 << (n & 3))? as i64);
                }
                2 | 3 => {
                    let v = if n == 2 {
                        f32::from_bits(self.d.be32(body)?).into()
                    } else {
                        f64::from_bits(self.d.be64(body)?)
                    };
                    if kind >> 4 == 3 {
                        // Dates count from the start of 2001.
                        out.push_str(&date(v as i64 + 978_307_200));
                    } else {
                        let _ = write!(out, "{v}");
                    }
                }
                4 => {
                    let _ = write!(out, "({} of data)", long(n as u64));
                }
                5 => {
                    let _ = write!(out, "\"{}\"", quote(self.d.part(body, n)?));
                }
                6 => {
                    let units: Vec<u16> = self
                        .d
                        .part(body, n.checked_mul(2)?)?
                        .chunks_exact(2)
                        .map(|c| u16::from_be_bytes([c[0], c[1]]))
                        .collect();
                    let _ = write!(out, "\"{}\"", String::from_utf16_lossy(&units));
                }
                10 | 12 => {
                    out.push_str("[\n");
                    for k in 0..n {
                        let _ = write!(out, "{indent}    ");
                        let i = self.number(body + k * self.link, self.link)? as usize;
                        self.write(i, depth + 1, out)?;
                        out.push('\n');
                    }
                    let _ = write!(out, "{indent}]");
                }
                13 => {
                    out.push_str("{\n");
                    for k in 0..n {
                        let _ = write!(out, "{indent}    ");
                        let key = self.number(body + k * self.link, self.link)? as usize;
                        let value = self.number(body + (n + k) * self.link, self.link)? as usize;
                        self.write(key, depth + 1, out)?;
                        out.push_str(" = ");
                        self.write(value, depth + 1, out)?;
                        out.push('\n');
                    }
                    let _ = write!(out, "{indent}}}");
                }
                _ => {
                    let _ = write!(out, "({})", self.number(body, n.min(7) + 1)?);
                }
            }
            Some(())
        }
    }
    let mut out = String::new();
    let mut reader = Reader {
        d,
        each,
        link,
        table,
        written: 0,
    };
    let whole = reader.write(root, 0, &mut out);
    if whole.is_none() {
        out.push_str("\n… cut off here.");
    }
    Some(out)
}

/// A moment, counted in seconds from 1970, as a date and time.
pub(crate) fn date(seconds: i64) -> String {
    let days = seconds.div_euclid(86400);
    let time = seconds.rem_euclid(86400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day = z.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36524 - day / 146_096) / 365;
    let rest = day - (365 * year + year / 4 - year / 100);
    let m = (5 * rest + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    format!(
        "{year}-{month:02}-{:02} {:02}:{:02}:{:02}",
        rest - (153 * m + 2) / 5 + 1,
        time / 3600,
        time / 60 % 60,
        time % 60
    )
}

/// Python's own format: the plain values in it, in order. Nothing is run.
fn pickle(d: &[u8]) -> Option<String> {
    let mut out = String::from("Python pickle. The values in it, in the order stored:\n\n");
    let mut at = 0;
    let mut found = 0;
    while let Some(&op) = d.get(at) {
        at += 1;
        let mut say = |s: String| {
            found += 1;
            out.push_str(&s);
            out.push('\n');
        };
        match op {
            0x80 | b'q' | b'h' | b'\x82' => at += 1,
            0x95 => at += 8,
            b'r' | b'j' | b'\x84' => at += 4,
            b'\x83' => at += 2,
            b'K' => {
                say(d.u8(at)?.to_string());
                at += 1;
            }
            b'M' => {
                say(d.le16(at)?.to_string());
                at += 2;
            }
            b'J' => {
                say((d.le32(at)? as i32).to_string());
                at += 4;
            }
            b'G' => {
                say(f64::from_bits(d.be64(at)?).to_string());
                at += 8;
            }
            0x8a => {
                let n = usize::from(d.u8(at)?);
                let v = d.part(at + 1, n)?;
                if n <= 8 {
                    let mut wide = [if v.last().is_some_and(|b| b & 0x80 != 0) {
                        255
                    } else {
                        0
                    }; 8];
                    wide[..n].copy_from_slice(v);
                    say(i64::from_le_bytes(wide).to_string());
                }
                at += 1 + n;
            }
            0x8c | b'U' | b'C' => {
                let n = usize::from(d.u8(at)?);
                say(quote(d.part(at + 1, n)?));
                at += 1 + n;
            }
            b'X' | b'T' | b'B' => {
                let n = d.le32(at)? as usize;
                say(quote(d.part(at + 4, n)?));
                at += 4 + n;
            }
            b'c' | b'I' | b'L' | b'F' | b'S' | b'V' | b'p' | b'g' | b'P' | b'i' => {
                for _ in 0..if matches!(op, b'c' | b'i') { 2 } else { 1 } {
                    let n = memchr::memchr(b'\n', d.get(at..)?)?;
                    if !matches!(op, b'p' | b'g') {
                        say(quote(&d[at..at + n]));
                    }
                    at += n + 1;
                }
            }
            0x88 => say("True".into()),
            0x89 => say("False".into()),
            b'N' => say("None".into()),
            b'.' => break,
            b'('
            | b')'
            | b']'
            | b'}'
            | b'l'
            | b'd'
            | b't'
            | b'a'
            | b'e'
            | b's'
            | b'u'
            | b'0'
            | b'1'
            | b'2'
            | b'R'
            | b'b'
            | b'o'
            | b'Q'
            | 0x81
            | 0x85..=0x87
            | 0x8f..=0x94 => {}
            0x8d | 0x8e | 0x96 => {
                let n = usize::try_from(d.le64(at)?).ok()?;
                say(quote(d.part(at + 8, n)?));
                at += 8 + n;
            }
            _ => return None,
        }
        if out.len() > max_text() {
            break;
        }
    }
    (found > 0).then_some(out)
}

// ---- Tables and numbers ----

fn dbf(d: &[u8]) -> Option<String> {
    if !matches!(d.u8(0)? & 7, 2..=5) {
        return None;
    }
    let (count, start, step) = (
        d.le32(4)? as usize,
        usize::from(d.le16(8)?),
        usize::from(d.le16(10)?),
    );
    let mut fields = Vec::new();
    let mut at = 32;
    let mut place = 1;
    while at + 32 <= start && d.u8(at)? != 13 {
        let size = usize::from(d.u8(at + 16)?);
        fields.push((d.words(at, 11)?, place, size));
        place += size;
        at += 32;
    }
    if fields.is_empty() || step == 0 {
        return None;
    }
    let mut out = format!("Table of {count} rows\n\n");
    out.push_str(
        &fields
            .iter()
            .map(|f| f.0.as_str())
            .collect::<Vec<_>>()
            .join("\t"),
    );
    out.push('\n');
    for i in 0..count {
        let Some(row) = d.part(start + i * step, step) else {
            break;
        };
        if row[0] == b'*' {
            continue;
        }
        let cells: Vec<String> = fields
            .iter()
            .map(|f| row.words(f.1, f.2).unwrap_or_default())
            .collect();
        out.push_str(&cells.join("\t"));
        out.push('\n');
        if out.len() > max_text() / 2 {
            out.push_str("… cut off here.");
            break;
        }
    }
    Some(out)
}

fn npy(d: &[u8]) -> Option<String> {
    if !d.starts_with(b"\x93NUMPY") {
        return None;
    }
    let (size, start) = if d.u8(6)? == 1 {
        (d.le16(8)?.into(), 10)
    } else {
        (d.le32(8)? as usize, 12)
    };
    let head = String::from_utf8_lossy(d.part(start, size)?).into_owned();
    let after = |key: &str| {
        head.split(key)
            .nth(1)
            .map(|v| v.trim_start_matches([':', ' ', '\'']))
    };
    let kind: String = after("'descr'")?
        .chars()
        .take_while(|&c| c != '\'' && c != ',')
        .collect();
    let shape: Vec<usize> = after("'shape'")?
        .trim_start_matches('(')
        .split(')')
        .next()?
        .split(',')
        .filter_map(|v| v.trim().parse().ok())
        .collect();
    let mut out = format!(
        "NumPy array\nType: {kind}\nShape: {}\n\n",
        shape
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" × ")
    );
    let body = d.get(start + size..)?;
    let big = kind.starts_with('>');
    let step: usize = kind.get(2..)?.parse().ok()?;
    if step == 0 {
        return Some(out);
    }
    let wide = shape.last().copied().unwrap_or(1).max(1);
    for (i, c) in body.chunks_exact(step).take(5000).enumerate() {
        let mut raw = [0u8; 8];
        if step <= 8 {
            raw[..step].copy_from_slice(c);
            if big {
                raw[..step].reverse();
            }
        }
        let v = u64::from_le_bytes(raw);
        let part = 64 - 8 * step.min(8) as u32;
        let _ = match (kind.as_bytes().get(1)?, step) {
            (b'f', 8) => write!(out, "{}", f64::from_bits(v)),
            (b'f', 4) => write!(out, "{}", f32::from_bits(v as u32)),
            (b'i', 1..=8) => write!(out, "{}", ((v << part) as i64) >> part),
            (b'u', 1..=8) => write!(out, "{v}"),
            (b'b', _) => write!(out, "{}", v != 0),
            (b'S', _) => write!(out, "{}", quote(c)),
            _ => return Some(out),
        };
        out.push(if (i + 1) % wide == 0 { '\n' } else { '\t' });
    }
    if body.len() / step > 5000 {
        out.push_str("\n… the first 5000 values shown.");
    }
    Some(out)
}

fn mat(d: &[u8]) -> Option<String> {
    if d.starts_with(b"MATLAB 7.3") {
        return hdf5(d.get(512..)?);
    }
    if !d.starts_with(b"MATLAB") {
        return None;
    }
    let big = d.part(126, 2)? == b"MI";
    let mut out = format!("{}\n\n", d.words(0, 116)?);
    let mut at = 128;
    // A small value shares its header with its size.
    fn field(d: &[u8], at: usize, big: bool) -> Option<(usize, usize, usize)> {
        let head = d.n32(at, big)?;
        if head >> 16 != 0 {
            return Some((at + 4, (head >> 16) as usize, at + 8));
        }
        let size = d.n32(at + 4, big)? as usize;
        Some((
            at + 8,
            size,
            at.checked_add(8)?.checked_add(size)?.next_multiple_of(8),
        ))
    }
    while let (Some(kind), Some(size)) = (d.n32(at, big), d.n32(at + 4, big)) {
        let body = d.get(at + 8..d.len().min((at + 8).checked_add(size as usize)?))?;
        let mut unpacked = Vec::new();
        let m: &[u8] = match kind {
            15 => {
                let _ = flate2::read::ZlibDecoder::new(body)
                    .take(4096)
                    .read_to_end(&mut unpacked);
                unpacked.get(8..)?
            }
            _ => body,
        };
        const CLASSES: [&str; 16] = [
            "",
            "cells",
            "structure",
            "object",
            "text",
            "sparse matrix",
            "double",
            "single",
            "int8",
            "uint8",
            "int16",
            "uint16",
            "int32",
            "uint32",
            "int64",
            "uint64",
        ];
        let row = || -> Option<String> {
            let (flags, _, next) = field(m, 0, big)?;
            let class = CLASSES.get((m.n32(flags, big)? & 255) as usize)?;
            let (dims, size, next) = field(m, next, big)?;
            let shape: Option<Vec<String>> = (0..size.min(80) / 4)
                .map(|i| Some(m.n32(dims + i * 4, big)?.to_string()))
                .collect();
            let (name, size, _) = field(m, next, big)?;
            Some(format!(
                "{:<28}{:<14}{}\n",
                m.words(name, size)?,
                shape?.join(" × "),
                class
            ))
        };
        out.push_str(&row().unwrap_or_default());
        at = at.checked_add(8)?.checked_add(size as usize)?;
        if out.len() > max_text() {
            break;
        }
    }
    Some(out)
}

/// Thrift's compact form, which Parquet describes itself in.
enum Thrift {
    Number(i64),
    Bytes(Vec<u8>),
    List(Vec<Thrift>),
    Struct(BTreeMap<i64, Thrift>),
}

impl Thrift {
    fn read(d: &[u8], at: &mut usize, kind: u8, depth: u32) -> Option<Thrift> {
        if depth > 30 {
            return None;
        }
        let zigzag = |at: &mut usize| leb(d, at).map(|v| (v >> 1) as i64 ^ -((v & 1) as i64));
        Some(match kind {
            1 | 2 => Thrift::Number((kind == 1).into()),
            3 => {
                *at += 1;
                Thrift::Number(d.u8(*at - 1)?.into())
            }
            4..=6 => Thrift::Number(zigzag(at)?),
            7 => {
                *at += 8;
                Thrift::Number(d.f64(*at - 8)? as i64)
            }
            8 => {
                let size = usize::try_from(leb(d, at)?).ok()?;
                let v = d.part(*at, size)?.to_vec();
                *at += size;
                Thrift::Bytes(v)
            }
            9 | 10 => {
                let head = d.u8(*at)?;
                *at += 1;
                let n = if head >> 4 == 15 {
                    leb(d, at)?
                } else {
                    (head >> 4).into()
                };
                let mut out = Vec::new();
                for _ in 0..n {
                    // Truths in a list take a byte each.
                    let kind = if matches!(head & 15, 1 | 2) {
                        3
                    } else {
                        head & 15
                    };
                    out.push(Thrift::read(d, at, kind, depth + 1)?);
                }
                Thrift::List(out)
            }
            12 => {
                let mut out = BTreeMap::new();
                let mut id = 0;
                loop {
                    let head = d.u8(*at)?;
                    *at += 1;
                    if head == 0 {
                        break;
                    }
                    id = if head >> 4 == 0 {
                        zigzag(at)?
                    } else {
                        id + i64::from(head >> 4)
                    };
                    out.insert(id, Thrift::read(d, at, head & 15, depth + 1)?);
                }
                Thrift::Struct(out)
            }
            _ => return None,
        })
    }
    fn get(&self, id: i64) -> Option<&Thrift> {
        match self {
            Thrift::Struct(m) => m.get(&id),
            _ => None,
        }
    }
    fn number(&self, id: i64) -> Option<i64> {
        match self.get(id)? {
            Thrift::Number(n) => Some(*n),
            _ => None,
        }
    }
    fn text(&self, id: i64) -> String {
        match self.get(id) {
            Some(Thrift::Bytes(b)) => quote(b),
            _ => String::new(),
        }
    }
}

fn parquet(d: &[u8]) -> Option<String> {
    if !d.starts_with(b"PAR1") || !d.ends_with(b"PAR1") {
        return None;
    }
    let size = d.le32(d.len() - 8)? as usize;
    let start = d.len().checked_sub(8)?.checked_sub(size)?;
    let root = Thrift::read(d, &mut { start }, 12, 0)?;
    let mut out = format!(
        "Parquet table of {} rows\n{}\n\nColumns\n",
        root.number(3)?,
        root.text(6)
    );
    const KINDS: [&str; 8] = [
        "true/false",
        "int32",
        "int64",
        "int96",
        "float",
        "double",
        "text or data",
        "fixed-size data",
    ];
    if let Some(Thrift::List(columns)) = root.get(2) {
        for c in columns.iter().skip(1) {
            let kind = c
                .number(1)
                .and_then(|k| KINDS.get(k as usize))
                .unwrap_or(&"group");
            let _ = writeln!(out, "  {:<40}{kind}", c.text(4));
        }
    }
    Some(out)
}

fn avro(d: &[u8]) -> Option<String> {
    if !d.starts_with(b"Obj\x01") {
        return None;
    }
    let mut at = 4;
    let zigzag = |at: &mut usize| leb(d, at).map(|v| (v >> 1) as i64 ^ -((v & 1) as i64));
    let mut out = String::from("Avro data\n\n");
    loop {
        let mut n = zigzag(&mut at)?;
        if n == 0 {
            break;
        }
        if n < 0 {
            zigzag(&mut at)?;
            n = n.checked_neg()?;
        }
        for _ in 0..n {
            let mut text = || {
                let size = usize::try_from(zigzag(&mut at)?).ok()?;
                let t = quote(d.part(at, size)?);
                at += size;
                Some(t)
            };
            let (key, value) = (text()?, text()?);
            let value = serde_json::from_str::<serde_json::Value>(&value)
                .ok()
                .and_then(|v| serde_json::to_string_pretty(&v).ok())
                .unwrap_or(value);
            let _ = writeln!(out, "{key}: {value}");
        }
    }
    at += 16;
    let mut rows = 0u64;
    while let Some(n) = zigzag(&mut at) {
        let Some(size) = zigzag(&mut at).and_then(|v| usize::try_from(v).ok()) else {
            break;
        };
        rows = rows.saturating_add(n.unsigned_abs());
        at = at.checked_add(size)?.checked_add(16)?;
    }
    let _ = writeln!(out, "\n{rows} rows");
    Some(out)
}

/// The names, shapes and types in a tree of scientific data.
fn hdf5(d: &[u8]) -> Option<String> {
    if !d.starts_with(b"\x89HDF\r\n\x1a\n") {
        return None;
    }
    struct Tree<'a> {
        d: &'a [u8],
        out: String,
        seen: std::collections::HashSet<usize>,
    }
    impl Tree<'_> {
        /// The messages that describe one object: kind, place and size.
        fn messages(&self, at: usize) -> Option<Vec<(u16, usize, usize)>> {
            let d = self.d;
            let mut out = Vec::new();
            if d.part(at, 4)? == b"OHDR" {
                let flags = d.u8(at + 5)?;
                let mut p = at
                    + 6
                    + if flags & 0x20 != 0 { 16 } else { 0 }
                    + if flags & 0x10 != 0 { 4 } else { 0 };
                let width = 1usize << (flags & 3);
                let mut size = 0;
                for i in 0..width {
                    size |= usize::from(d.u8(p + i)?) << (8 * i.min(7));
                }
                p += width;
                let extra = if flags & 4 != 0 { 2 } else { 0 };
                let mut blocks = vec![(p, size)];
                while let Some((mut p, size)) = blocks.pop() {
                    let end = p.checked_add(size)?;
                    while p + 4 + extra <= end && out.len() < 10_000 {
                        let (kind, size) = (d.u8(p)?.into(), usize::from(d.le16(p + 1)?));
                        let body = p + 4 + extra;
                        if kind == 16 {
                            let at = d.le64(body)? as usize;
                            blocks.push((
                                at.checked_add(4)?,
                                (d.le64(body + 8)? as usize).checked_sub(8)?,
                            ));
                        }
                        out.push((kind, body, size));
                        p = body + size;
                    }
                }
                return Some(out);
            }
            let count = usize::from(d.le16(at + 2)?);
            let mut blocks = vec![(at + 16, d.le32(at + 8)? as usize)];
            while let Some((mut p, size)) = blocks.pop() {
                let end = p.checked_add(size)?;
                while p + 8 <= end && out.len() < count {
                    let (kind, size) = (d.le16(p)?, usize::from(d.le16(p + 2)?));
                    if kind == 16 {
                        blocks.push((d.le64(p + 8)? as usize, d.le64(p + 16)? as usize));
                    }
                    out.push((kind, p + 8, size));
                    p += 8 + size;
                }
            }
            Some(out)
        }

        fn object(&mut self, at: usize, name: &str, depth: usize) -> Option<()> {
            if depth > 30 || self.out.len() > max_text() || !self.seen.insert(at) {
                return None;
            }
            let d = self.d;
            let messages = self.messages(at)?;
            let (mut shape, mut kind) = (None, None);
            for &(id, p, _) in &messages {
                match id {
                    1 => {
                        let n = usize::from(d.u8(p + 1)?);
                        let start = p + if d.u8(p)? == 1 { 8 } else { 4 };
                        let dims: Option<Vec<String>> = (0..n)
                            .map(|i| Some(d.le64(start + i * 8)?.to_string()))
                            .collect();
                        shape = Some(dims?.join(" × "));
                    }
                    3 => {
                        let bits = d.le32(p + 4)? as usize * 8;
                        kind = Some(match d.u8(p)? & 15 {
                            0 if d.u8(p + 1)? & 8 != 0 => format!("int{bits}"),
                            0 => format!("uint{bits}"),
                            1 => format!("float{bits}"),
                            3 => "text".into(),
                            6 => "records".into(),
                            8 => "choices".into(),
                            9 => "text or lists".into(),
                            _ => "data".into(),
                        });
                    }
                    _ => {}
                }
            }
            let indent = "    ".repeat(depth);
            let _ = match (shape, kind) {
                (Some(s), Some(k)) => writeln!(self.out, "{indent}{name:<30} {k:<14} {s}"),
                _ => writeln!(self.out, "{indent}{name}/"),
            };
            for (id, p, _) in messages {
                match id {
                    // An old group: a tree of names, and the heap they are in.
                    17 => {
                        let (tree, heap) = (d.le64(p)? as usize, d.le64(p + 8)? as usize);
                        let names = d.le64(heap.checked_add(24)?)? as usize;
                        self.group(tree, names, depth, 0);
                    }
                    // A link kept in the group itself.
                    6 => {
                        let flags = d.u8(p + 1)?;
                        let mut q = p + 2;
                        let hard = flags & 8 == 0 || d.u8(q)? == 0;
                        q += usize::from(flags & 8 != 0)
                            + if flags & 4 != 0 { 8 } else { 0 }
                            + usize::from(flags & 16 != 0);
                        let width = 1usize << (flags & 3);
                        let size = usize::from(d.u8(q)?);
                        let name = d.words(q + width, size)?;
                        if hard {
                            let at = d.le64(q + width + size)? as usize;
                            self.object(at, &name, depth + 1);
                        }
                    }
                    _ => {}
                }
            }
            Some(())
        }

        fn group(&mut self, at: usize, names: usize, depth: usize, level: u32) -> Option<()> {
            let d = self.d;
            if level > 20 {
                return None;
            }
            if d.part(at, 4)? == b"TREE" {
                for i in 0..usize::from(d.le16(at + 6)?) {
                    self.group(d.le64(at + 32 + i * 16)? as usize, names, depth, level + 1);
                }
                return Some(());
            }
            if d.part(at, 4)? != b"SNOD" {
                return None;
            }
            for i in 0..usize::from(d.le16(at + 6)?) {
                let entry = at + 8 + i * 40;
                let name = names.checked_add(d.le64(entry)? as usize)?;
                let name = d.words(name, 256.min(d.len().checked_sub(name)?))?;
                self.object(d.le64(entry + 8)? as usize, &name, depth + 1);
            }
            Some(())
        }
    }
    let root = match d.u8(8)? {
        0 => d.le64(24 + 32 + 8)?,
        1 => d.le64(28 + 32 + 8)?,
        _ => d.le64(12 + 24)?,
    };
    let mut tree = Tree {
        d,
        out: "HDF5 data\n\n".into(),
        seen: Default::default(),
    };
    tree.object(root as usize, "", 0);
    Some(tree.out)
}

/// Access keeps its list of tables in a table of its own; the names in it.
fn access(d: &[u8]) -> Option<String> {
    let kind = d.words(4, 15)?;
    if !kind.starts_with("Standard") {
        return None;
    }
    let new = d.u8(20)? != 0;
    let page = if new { 4096 } else { 2048 };
    let mut names = std::collections::BTreeSet::new();
    for p in d.chunks_exact(page) {
        // Rows of the second page's table, which is that list.
        if p[0] != 1 || p.le32(4)? != 2 {
            continue;
        }
        let count = usize::from(p.le16(if new { 12 } else { 8 })?);
        let mut end = page;
        for i in 0..count {
            let place = p.le16(if new { 14 } else { 10 } + i * 2)?;
            let from = usize::from(place & 0x1fff);
            let row = p.get(from..end).unwrap_or_default();
            end = from.max(1).min(page);
            if place & 0xc000 != 0 || row.len() < 20 {
                continue;
            }
            if let Some(name) =
                access_name(row, new).filter(|n| !n.starts_with("MSys") && !n.starts_with('~'))
            {
                names.insert(name);
            }
        }
    }
    let mut out = format!("Microsoft Access database ({kind})\n\nTables\n");
    if names.is_empty() {
        out.push_str("  none that can be read; the database may be encrypted\n");
    }
    for n in names {
        let _ = writeln!(out, "  {n}");
    }
    Some(out)
}

/// The name in a row about a table; `None` for a row about anything else.
fn access_name(row: &[u8], new: bool) -> Option<String> {
    // The number of columns, then those of fixed size: id, parent and type.
    let (columns, kind) = if new {
        (usize::from(row.le16(0)?), row.le16(10)?)
    } else {
        (usize::from(row.u8(0)?), row.le16(9)?)
    };
    if kind != 1 {
        return None;
    }
    // From the end: which are empty, how many vary in size, and where each
    // of those starts, the name being the first.
    let tail = row.len().checked_sub(columns.div_ceil(8))?;
    let text = if new {
        let from = usize::from(row.le16(tail.checked_sub(4)?)?);
        let to = usize::from(row.le16(tail.checked_sub(6)?)?);
        row.get(from..to)?
    } else {
        let jumps = (row.len() - 1) / 256;
        let from = usize::from(row.u8(tail.checked_sub(2 + jumps)?)?);
        let to = usize::from(row.u8(tail.checked_sub(3 + jumps)?)?);
        row.get(from..to)?
    };
    Some(match (new, text.strip_prefix(b"\xff\xfe")) {
        (false, _) => text.iter().map(|&b| crate::documents::western(b)).collect(),
        // Squeezed: a byte a letter.
        (_, Some(t)) => t.iter().map(|&b| b as char).collect(),
        _ => {
            let units: Vec<u16> = text
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&units)
        }
    })
}

fn events(d: &[u8]) -> Option<String> {
    if !d.starts_with(b"ElfFile\0") {
        return None;
    }
    let mut out = String::from("Windows event log\n\nNumber     Written\n");
    let mut at = 4096;
    let mut count = 0u64;
    while d.part(at, 8).is_some_and(|c| c == b"ElfChnk\0") {
        let mut p = at + 512;
        while p + 24 < at + 65536 && d.le32(p) == Some(0x2a2a) {
            count += 1;
            if out.len() < max_text() / 2 {
                // Windows counts tenths of microseconds from 1601.
                let time = (d.le64(p + 16)? / 10_000_000) as i64 - 11_644_473_600;
                let _ = writeln!(out, "{:<11}{}", d.le64(p + 8)?, date(time));
            }
            p += (d.le32(p + 4)? as usize).max(24);
        }
        at += 65536;
    }
    let _ = writeln!(out, "\n{count} events. What each says cannot be shown.");
    Some(out)
}

// ---- Network captures ----

fn capture(d: &[u8]) -> Option<String> {
    let mut out = String::from("Network capture\n\nTime                  Size  From → to\n");
    let mut count = 0u64;
    let mut packet = |time: f64, link: u32, size: u32, data: &[u8]| {
        count += 1;
        if out.len() < max_text() / 2 {
            let _ = writeln!(
                out,
                "{} {size:>6}  {}",
                date(time as i64),
                frame(data, link).unwrap_or_else(|| "other traffic".into())
            );
        }
    };
    if d.le32(0)? == 0x0a0d_0d0a {
        let big = d.le32(8)? != 0x1a2b_3c4d;
        let mut at = 0;
        let mut link = 1;
        while let (Some(kind), Some(size)) = (d.n32(at, big), d.n32(at + 4, big)) {
            let body = at + 8;
            match kind {
                1 => link = d.n16(body, big)?.into(),
                6 => {
                    let time = f64::from(d.n32(body + 4, big)?) * 4_294_967_296.0
                        + f64::from(d.n32(body + 8, big)?);
                    let kept = d.n32(body + 12, big)? as usize;
                    packet(
                        time / 1e6,
                        link,
                        d.n32(body + 16, big)?,
                        d.part(body + 20, kept)?,
                    );
                }
                3 => packet(0.0, link, d.n32(body, big)?, d.get(body + 4..)?),
                _ => {}
            }
            at = at.checked_add((size as usize).max(12))?;
        }
    } else {
        let big = match d.le32(0)? {
            0xa1b2_c3d4 | 0xa1b2_3c4d => false,
            0xd4c3_b2a1 | 0x4d3c_b2a1 => true,
            _ => return None,
        };
        let link = d.n32(20, big)?;
        let mut at = 24;
        while let Some(kept) = d.n32(at + 8, big) {
            let Some(data) = d.part(at + 16, kept as usize) else {
                break;
            };
            packet(d.n32(at, big)?.into(), link, d.n32(at + 12, big)?, data);
            at += 16 + data.len();
        }
    }
    let _ = writeln!(out, "\n{count} packets");
    Some(out)
}

fn frame(d: &[u8], link: u32) -> Option<String> {
    let at = match link {
        1 => {
            let kind = d.be16(12)?;
            if kind == 0x0806 {
                return Some("ARP".into());
            }
            if kind == 0x8100 {
                18
            } else {
                14
            }
        }
        113 => 16,
        0 => 4,
        _ => 0,
    };
    let (from, to, kind, next) = match d.u8(at)? >> 4 {
        4 => {
            let ip = |at| {
                d.part(at, 4)
                    .map(|b| std::net::Ipv4Addr::new(b[0], b[1], b[2], b[3]).to_string())
            };
            (
                ip(at + 12)?,
                ip(at + 16)?,
                d.u8(at + 9)?,
                at + usize::from(d.u8(at)? & 15) * 4,
            )
        }
        6 => {
            let ip = |at| {
                Some(
                    std::net::Ipv6Addr::from(<[u8; 16]>::try_from(d.part(at, 16)?).ok()?)
                        .to_string(),
                )
            };
            (ip(at + 8)?, ip(at + 24)?, d.u8(at + 6)?, at + 40)
        }
        _ => return None,
    };
    Some(match (kind, d.be16(next), d.be16(next + 2)) {
        (6 | 17, Some(a), Some(b)) => format!(
            "{from}:{a} → {to}:{b}  {}",
            if kind == 6 { "TCP" } else { "UDP" }
        ),
        (1 | 58, ..) => format!("{from} → {to}  ICMP"),
        _ => format!("{from} → {to}  protocol {kind}"),
    })
}

// ---- Music written as notes ----

fn midi(d: &[u8]) -> Option<String> {
    if !d.starts_with(b"MThd") {
        return None;
    }
    let tracks = d.be16(10)?;
    let beat = f64::from(d.be16(12)?.max(1));
    let mut out = format!("MIDI music in {tracks} tracks\n");
    let mut at = 14;
    let mut length = 0u64;
    let mut speed = None;
    for n in 1..=tracks {
        let Some(size) = d.be32(at + 4) else { break };
        let end = d.len().min(at.checked_add(8)?.checked_add(size as usize)?);
        let mut p = at + 8;
        let (mut status, mut notes, mut time) = (0, 0u32, 0u64);
        let mut lines = String::new();
        let number = |p: &mut usize| {
            let mut v = 0u64;
            for _ in 0..4 {
                let b = d.u8(*p)?;
                *p += 1;
                v = v << 7 | u64::from(b & 0x7f);
                if b & 0x80 == 0 {
                    break;
                }
            }
            Some(v)
        };
        while p < end {
            let Some(wait) = number(&mut p) else { break };
            time += wait;
            let Some(b) = d.u8(p) else { break };
            if b & 0x80 != 0 {
                status = b;
                p += 1;
            }
            match status {
                0xff => {
                    let kind = d.u8(p)?;
                    p += 1;
                    let size = number(&mut p)? as usize;
                    let Some(text) = d.part(p, size) else { break };
                    match kind {
                        1..=7 => {
                            let title = [
                                "Text",
                                "Copyright",
                                "Name",
                                "Instrument",
                                "Words",
                                "Mark",
                                "Cue",
                            ][usize::from(kind) - 1];
                            let _ = writeln!(lines, "  {title}: {}", text.words(0, size)?);
                        }
                        0x51 if size == 3 && speed.is_none() => {
                            speed = Some(f64::from(u32::from_be_bytes([
                                0, text[0], text[1], text[2],
                            ])));
                        }
                        _ => {}
                    }
                    p += size;
                }
                0xf0 | 0xf7 => p += number(&mut p)? as usize,
                _ => {
                    if status >> 4 == 9 && d.u8(p + 1).is_some_and(|v| v > 0) {
                        notes += 1;
                    }
                    p += if matches!(status >> 4, 12 | 13) { 1 } else { 2 };
                }
            }
        }
        length = length.max(time);
        let _ = write!(out, "\nTrack {n}: {notes} notes\n{lines}");
        at = end;
    }
    let speed = speed.unwrap_or(500_000.0);
    let seconds = length as f64 / beat * speed / 1e6;
    let _ = writeln!(
        out,
        "\nAbout {}:{:02} long, starting at {:.0} beats a minute",
        seconds as u64 / 60,
        seconds as u64 % 60,
        6e7 / speed.max(1.0)
    );
    Some(out)
}

fn tracker(d: &[u8]) -> Option<String> {
    let (kind, title, names): (&str, String, Vec<String>) = if d.starts_with(b"Extended Module: ") {
        ("FastTracker", d.words(17, 20)?, Vec::new())
    } else if d.starts_with(b"IMPM") {
        let (orders, count) = (usize::from(d.le16(32)?), usize::from(d.le16(34)?));
        let samples = usize::from(d.le16(36)?);
        let table = 192 + orders + count * 4;
        let names = (0..samples)
            .filter_map(|i| d.words(d.le32(table + i * 4)? as usize + 20, 26))
            .collect();
        ("Impulse Tracker", d.words(4, 26)?, names)
    } else if d.part(44, 4)? == b"SCRM" {
        let (orders, count) = (usize::from(d.le16(32)?), usize::from(d.le16(34)?));
        let names = (0..count)
            .filter_map(|i| d.words(usize::from(d.le16(96 + orders + i * 2)?) * 16 + 48, 28))
            .collect();
        ("Scream Tracker", d.words(0, 28)?, names)
    } else {
        let mark = d.part(1080, 4)?;
        if !mark.iter().all(u8::is_ascii_graphic) {
            return None;
        }
        (
            "ProTracker",
            d.words(0, 20)?,
            (0..31).filter_map(|i| d.words(20 + i * 30, 22)).collect(),
        )
    };
    let mut out = format!("{kind} music: {title}\n\nSamples, where composers leave their notes\n");
    for (i, n) in names.iter().enumerate() {
        let _ = writeln!(out, "  {:>3}  {n}", i + 1);
    }
    Some(out)
}

// ---- Disks ----

fn disk(path: &Path, format: &str) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let mut read = |at: u64, n: usize| -> Option<Vec<u8>> {
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut out = Vec::new();
        (&mut file).take(n as u64).read_to_end(&mut out).ok()?;
        Some(out)
    };
    let head = read(0, 4096)?;
    let h = head.as_slice();
    match format {
        "qcow2" => (h.be32(0)? == 0x5146_49fb).then(|| {
            format!(
                "QEMU disk image, version {}\nRoom for {}\nHolding {}\n",
                h.be32(4).unwrap_or(0),
                long(h.be64(24).unwrap_or(0)),
                long(size)
            )
        }),
        "vdi" => (h.le32(64)? == 0xbeda_107f).then(|| {
            format!(
                "{}\nRoom for {}\nHolding {}\n",
                h.words(0, 64).unwrap_or_default(),
                long(h.le64(0x170).unwrap_or(0)),
                long(size)
            )
        }),
        "vmdk" => {
            if h.starts_with(b"KDMV") {
                return Some(format!(
                    "VMware disk image\nRoom for {}\nHolding {}\n",
                    long(h.le64(12)?.saturating_mul(512)),
                    long(size)
                ));
            }
            None
        }
        "vhdx" => h.starts_with(b"vhdxfile").then(|| {
            let maker: Vec<u16> = h[8..512]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&u| u != 0)
                .collect();
            format!(
                "Hyper-V disk image\nMade by {}\nHolding {}\n",
                String::from_utf16_lossy(&maker),
                long(size)
            )
        }),
        "vhd" => {
            let tail = read(size.checked_sub(512)?, 512)?;
            if !tail.starts_with(b"conectix") {
                return None;
            }
            let kind = match tail.be32(60)? {
                2 => "fixed",
                3 => "growing",
                _ => "holding only changes to another",
            };
            let mut out = format!(
                "Virtual PC disk image, {kind}\nRoom for {}\nHolding {}\n",
                long(tail.be64(48)?),
                long(size)
            );
            if tail.be32(60)? == 2 {
                out.push_str(&partitions(&mut read).unwrap_or_default());
            }
            Some(out)
        }
        "dmg" => {
            let tail = read(size.checked_sub(512)?, 512)?;
            if !tail.starts_with(b"koly") {
                return partitions(&mut read);
            }
            let (at, n) = (tail.be64(216)?, tail.be64(224)?);
            let xml = String::from_utf8_lossy(&read(at, usize::try_from(n).ok()?.min(16 << 20))?)
                .into_owned();
            let mut out = format!(
                "macOS disk image\nRoom for {}\nHolding {}\n\nParts\n",
                long(tail.be64(492)?.saturating_mul(512)),
                long(size)
            );
            for part in xml.split("<key>Name</key>").skip(1) {
                let name = part.split("<string>").nth(1)?.split("</string>").next()?;
                let _ = writeln!(out, "  {name}");
            }
            Some(out)
        }
        _ => partitions(&mut read),
    }
}

fn partitions(read: &mut impl FnMut(u64, usize) -> Option<Vec<u8>>) -> Option<String> {
    let head = read(0, 1024)?;
    let h = head.as_slice();
    let mut out = String::from("\nDisk image\n");
    if h.part(512, 8)? == b"EFI PART" {
        let count = h.le32(512 + 80)?.min(256) as usize;
        let table = read(h.le64(512 + 72)?.checked_mul(512)?, count * 128)?;
        out.push_str("\nPartitions\n");
        for i in 0..count {
            let Some((from, to)) = table.le64(i * 128 + 32).zip(table.le64(i * 128 + 40)) else {
                break;
            };
            if to == 0 {
                continue;
            }
            let name: Vec<u16> = table[i * 128 + 56..i * 128 + 128]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&u| u != 0)
                .collect();
            let size = to
                .saturating_sub(from)
                .saturating_add(1)
                .saturating_mul(512);
            let _ = writeln!(
                out,
                "  {:<36}{:>10}  {}",
                String::from_utf16_lossy(&name),
                long(size),
                file_system(read, from.saturating_mul(512))
            );
        }
        return Some(out);
    }
    if let kind @ ("FAT" | "exFAT" | "NTFS" | "ext" | "ISO 9660" | "HFS+" | "APFS" | "XFS"
    | "Btrfs") = file_system(read, 0)
    {
        let _ = writeln!(out, "Formatted as {kind}");
        return Some(out);
    }
    if h.part(510, 2)? != b"\x55\xaa" {
        return None;
    }
    out.push_str("\nPartitions\n");
    for i in 0..4 {
        let at = 446 + i * 16;
        let (from, count) = (u64::from(h.le32(at + 8)?), u64::from(h.le32(at + 12)?));
        if count != 0 {
            let _ = writeln!(
                out,
                "  {}  {:>10}  {}",
                i + 1,
                long(count * 512),
                file_system(read, from * 512)
            );
        }
    }
    Some(out)
}

fn file_system(read: &mut impl FnMut(u64, usize) -> Option<Vec<u8>>, at: u64) -> &'static str {
    let head = read(at, 2048).unwrap_or_default();
    let h = head.as_slice();
    let is = |at: usize, magic: &[u8]| h.part(at, magic.len()) == Some(magic);
    if is(3, b"NTFS") {
        "NTFS"
    } else if is(3, b"EXFAT") {
        "exFAT"
    } else if is(54, b"FAT") || is(82, b"FAT") {
        "FAT"
    } else if is(1080, b"\x53\xef") {
        "ext"
    } else if is(1024, b"H+") || is(1024, b"HX") {
        "HFS+"
    } else if is(32, b"NXSB") {
        "APFS"
    } else if is(0, b"XFSB") {
        "XFS"
    } else if read(at.saturating_add(0x8001), 5).is_some_and(|m| m == b"CD001") {
        "ISO 9660"
    } else if read(at.saturating_add(0x10040), 8).is_some_and(|m| m == b"_BHRfS_M") {
        "Btrfs"
    } else {
        "unknown"
    }
}

// ---- Arrow, Feather and ORC ----

/// A table in Google's FlatBuffers, whose fields are found through a list.
#[derive(Clone, Copy)]
struct Flat<'a> {
    d: &'a [u8],
    at: usize,
}

impl<'a> Flat<'a> {
    fn root(d: &'a [u8]) -> Option<Flat<'a>> {
        Some(Flat {
            d,
            at: d.le32(0)? as usize,
        })
    }
    fn field(&self, n: usize) -> Option<usize> {
        let list = (self.at as i64 - i64::from(self.d.le32(self.at)? as i32)) as usize;
        if 4 + n * 2 >= usize::from(self.d.le16(list)?) {
            return None;
        }
        let by = usize::from(self.d.le16(list + 4 + n * 2)?);
        (by > 0).then_some(self.at + by)
    }
    fn follow(&self, at: usize) -> Option<usize> {
        at.checked_add(self.d.le32(at)? as usize)
    }
    fn table(&self, n: usize) -> Option<Flat<'a>> {
        let at = self.follow(self.field(n)?)?;
        Some(Flat { d: self.d, at })
    }
    fn text(&self, n: usize) -> Option<String> {
        let at = self.follow(self.field(n)?)?;
        let size = self.d.le32(at)? as usize;
        Some(String::from_utf8_lossy(self.d.part(at + 4, size)?).into_owned())
    }
    fn byte(&self, n: usize) -> u8 {
        self.field(n).and_then(|at| self.d.u8(at)).unwrap_or(0)
    }
    /// Where the items of a list start, and how many there are.
    fn list(&self, n: usize) -> Option<(usize, usize)> {
        let at = self.follow(self.field(n)?)?;
        Some((at + 4, (self.d.le32(at)? as usize).min(self.d.len() / 4)))
    }
    fn tables(&self, n: usize) -> impl Iterator<Item = Flat<'a>> + '_ {
        let (at, count) = self.list(n).unwrap_or((0, 0));
        (0..count).filter_map(move |i| {
            let at = self.follow(at + i * 4)?;
            Some(Flat { d: self.d, at })
        })
    }
}

fn arrow(d: &[u8]) -> Option<String> {
    if d.starts_with(b"FEA1") {
        let size = d.le32(d.len().checked_sub(8)?)? as usize;
        let root = Flat::root(d.part(d.len().checked_sub(8 + size)?, size)?)?;
        let rows = root.field(1).and_then(|at| root.d.le64(at)).unwrap_or(0);
        let mut out = format!("Feather table of {rows} rows\n\nColumns\n");
        const KINDS: [&str; 17] = [
            "true/false",
            "int8",
            "int16",
            "int32",
            "int64",
            "uint8",
            "uint16",
            "uint32",
            "uint64",
            "float",
            "double",
            "text",
            "data",
            "category",
            "time stamp",
            "date",
            "time",
        ];
        for c in root.tables(2) {
            let kind = c.table(1).map_or(0, |v| v.byte(0));
            let kind = KINDS.get(usize::from(kind)).unwrap_or(&"");
            let _ = writeln!(out, "  {:<40}{kind}", c.text(0).unwrap_or_default());
        }
        return Some(out);
    }
    if !d.starts_with(b"ARROW1") || !d.ends_with(b"ARROW1") {
        return None;
    }
    let size = d.le32(d.len().checked_sub(10)?)? as usize;
    let foot = Flat::root(d.part(d.len().checked_sub(10 + size)?, size)?)?;
    let mut rows = 0u64;
    if let Some((at, count)) = foot.list(3) {
        for i in 0..count {
            // Each piece of the table says how long it is.
            let one = || {
                let from = usize::try_from(foot.d.le64(at + i * 24)?).ok()?;
                let skip = if d.le32(from)? == u32::MAX { 8 } else { 4 };
                let piece = Flat::root(d.get(from + skip..)?)?.table(2)?;
                piece.d.le64(piece.field(0)?)
            };
            rows = rows.saturating_add(one().unwrap_or(0));
        }
    }
    let mut out = format!("Arrow table of {rows} rows\n\nColumns\n");
    for f in foot.table(1)?.tables(1) {
        arrow_field(f, 1, &mut out);
    }
    Some(out)
}

fn arrow_field(f: Flat, depth: usize, out: &mut String) {
    if depth > 20 || out.len() > max_text() {
        return;
    }
    let detail = |n: usize| {
        let t = f.table(3)?;
        t.d.le32(t.field(n)?)
    };
    let kind = match f.byte(2) {
        1 => "null".into(),
        2 => {
            let signed = f.table(3).is_some_and(|t| t.byte(1) != 0);
            format!(
                "{}int{}",
                if signed { "" } else { "u" },
                detail(0).unwrap_or(0)
            )
        }
        3 => ["half float", "float", "double"]
            [usize::from(f.table(3).map_or(0, |t| t.byte(0))).min(2)]
        .into(),
        n => {
            const KINDS: [&str; 19] = [
                "data",
                "text",
                "true/false",
                "decimal",
                "date",
                "time",
                "time stamp",
                "interval",
                "list",
                "group",
                "union",
                "fixed-size data",
                "fixed-size list",
                "map",
                "duration",
                "large data",
                "large text",
                "large list",
                "",
            ];
            KINDS[(usize::from(n).wrapping_sub(4)).min(18)].to_string()
        }
    };
    let name = format!("{}{}", "  ".repeat(depth), f.text(0).unwrap_or_default());
    let _ = writeln!(out, "{name:<42}{kind}");
    for c in f.tables(5) {
        arrow_field(c, depth + 1, out);
    }
}

/// Google's Protocol Buffers: numbered fields, each a number or a run of bytes.
fn protocol(d: &[u8]) -> Vec<(u64, u64, &[u8])> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(key) = variable(d, &mut at) {
        let one = match key & 7 {
            0 => variable(d, &mut at).map(|v| (v, &[][..])),
            1 => {
                at += 8;
                d.le64(at - 8).map(|v| (v, &[][..]))
            }
            2 => variable(d, &mut at).and_then(|n| {
                let from = at;
                at = at.checked_add(usize::try_from(n).ok()?)?;
                Some((n, d.get(from..at)?))
            }),
            5 => {
                at += 4;
                d.le32(at - 4).map(|v| (v.into(), &[][..]))
            }
            _ => None,
        };
        let Some((v, body)) = one else { break };
        out.push((key >> 3, v, body));
    }
    out
}

fn variable(d: &[u8], at: &mut usize) -> Option<u64> {
    let mut v = 0;
    for i in 0..10 {
        let b = d.u8(*at)?;
        *at += 1;
        v |= u64::from(b & 127) << (7 * i).min(63);
        if b < 128 {
            return Some(v);
        }
    }
    None
}

fn snappy(d: &[u8]) -> Option<Vec<u8>> {
    let mut at = 0;
    let size = usize::try_from(variable(d, &mut at)?).ok()?;
    let mut out: Vec<u8> = Vec::new();
    while out.len() < size && size < 1 << 28 {
        let Some(tag) = d.u8(at) else { break };
        at += 1;
        let high = usize::from(tag >> 2);
        let (back, count) = match tag & 3 {
            0 => {
                let mut n = high;
                if n >= 60 {
                    let more = n - 59;
                    n = d
                        .part(at, more)?
                        .iter()
                        .rev()
                        .fold(0, |v, &b| v << 8 | usize::from(b));
                    at += more;
                }
                out.extend_from_slice(d.part(at, n + 1)?);
                at += n + 1;
                continue;
            }
            1 => {
                at += 1;
                (
                    (high >> 3) << 8 | usize::from(d.u8(at - 1)?),
                    (high & 7) + 4,
                )
            }
            2 => {
                at += 2;
                (d.le16(at - 2)?.into(), high + 1)
            }
            _ => {
                at += 4;
                (d.le32(at - 4)? as usize, high + 1)
            }
        };
        let from = out.len().checked_sub(back).filter(|_| back > 0)?;
        for i in 0..count {
            out.push(out[from + i]);
        }
    }
    Some(out)
}

fn orc(d: &[u8]) -> Option<String> {
    if !d.starts_with(b"ORC") {
        return None;
    }
    let size = usize::from(*d.last()?);
    let end = d.len().checked_sub(1 + size)?;
    let post = protocol(d.part(end, size)?);
    let number = |list: &[(u64, u64, &[u8])], n: u64| list.iter().find(|f| f.0 == n).map(|f| f.1);
    let length = usize::try_from(number(&post, 1)?).ok()?;
    let packing = number(&post, 2).unwrap_or(0);
    let packed = d.part(end.checked_sub(length)?, length)?;
    let mut foot = Vec::new();
    if packing == 0 {
        foot.extend_from_slice(packed);
    } else {
        let mut at = 0;
        while let Some(b) = packed.part(at, 3) {
            let head = usize::from(b[0]) | usize::from(b[1]) << 8 | usize::from(b[2]) << 16;
            let body = packed.part(at + 3, head >> 1)?;
            at += 3 + body.len();
            if head & 1 == 1 {
                foot.extend_from_slice(body);
                continue;
            }
            let limit = 1 << 26;
            match packing {
                1 => {
                    flate2::read::DeflateDecoder::new(body)
                        .take(limit)
                        .read_to_end(&mut foot)
                        .ok()?;
                }
                2 => foot.extend(snappy(body)?),
                4 => crate::packages::lz4_block(body, &mut foot, limit as usize)?,
                5 => {
                    ruzstd::decoding::StreamingDecoder::new(body)
                        .ok()?
                        .take(limit)
                        .read_to_end(&mut foot)
                        .ok()?;
                }
                _ => return Some("ORC table, packed in a way Periscope cannot read".into()),
            }
        }
    }
    let foot = protocol(&foot);
    let mut out = format!(
        "ORC table of {} rows\n\nColumns\n",
        number(&foot, 6).unwrap_or(0)
    );
    const KINDS: [&str; 19] = [
        "true/false",
        "int8",
        "int16",
        "int32",
        "int64",
        "float",
        "double",
        "text",
        "data",
        "time stamp",
        "list",
        "map",
        "group",
        "union",
        "decimal",
        "date",
        "text",
        "text",
        "time stamp",
    ];
    let types: Vec<_> = foot
        .iter()
        .filter(|f| f.0 == 4)
        .map(|f| protocol(f.2))
        .collect();
    // The first holds the others, which it names; so do groups within it.
    let mut todo = vec![(0usize, String::new(), 0usize)];
    let mut met = 0;
    while let Some((i, name, depth)) = todo.pop() {
        met += 1;
        let Some(t) = types.get(i).filter(|_| met <= types.len()) else {
            continue;
        };
        let kind = number(t, 1).unwrap_or(0) as usize;
        // The whole is nearly always a group; if not, it is the only column.
        if i > 0 || kind != 12 {
            let name = format!("{}{name}", "  ".repeat(depth.max(1)));
            let _ = writeln!(out, "{name:<42}{}", KINDS.get(kind).unwrap_or(&""));
        }
        let mut names = t.iter().filter(|f| f.0 == 3);
        let mut inside = Vec::new();
        for f in t.iter().filter(|f| f.0 == 2) {
            // Several in one run, or one at a time.
            let mut at = 0;
            let mut numbers = Vec::new();
            while let Some(v) = variable(f.2, &mut at) {
                numbers.push(v);
            }
            if f.2.is_empty() {
                numbers.push(f.1);
            }
            for n in numbers {
                let name = names
                    .next()
                    .map(|f| String::from_utf8_lossy(f.2).into_owned());
                inside.push((
                    n as usize,
                    name.unwrap_or_else(|| "(items)".into()),
                    depth + 1,
                ));
            }
        }
        todo.extend(inside.into_iter().rev());
    }
    Some(out)
}

// ---- Python ----

fn arrays(d: &[u8]) -> Option<String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(d)).ok()?;
    let mut out = format!("NumPy arrays, {} of them\n", zip.len());
    for i in 0..zip.len().min(2000) {
        let mut file = zip.by_index(i).ok()?;
        let name = file.name().ok()?.trim_end_matches(".npy").to_string();
        let mut data = Vec::new();
        file.by_ref().take(64 * 1024).read_to_end(&mut data).ok()?;
        let report = npy(&data).unwrap_or_default();
        let mut lines = report.lines().skip(1);
        let kind = lines.next().unwrap_or("");
        let shape = lines.next().unwrap_or("");
        let _ = writeln!(out, "\n{name}\n  {kind}\n  {shape}");
        for line in lines.skip(1).take(8) {
            let line: String = line.chars().take(200).collect();
            let _ = writeln!(out, "  {line}");
        }
    }
    Some(out)
}

fn python(d: &[u8]) -> Option<String> {
    if d.part(2, 2)? != b"\r\n" {
        return None;
    }
    let version = match d.le16(0)? {
        62_211 => "2.7",
        3390..=3399 => "3.7",
        3400..=3419 => "3.8",
        3420..=3429 => "3.9",
        3430..=3449 => "3.10",
        3450..=3499 => "3.11",
        3500..=3549 => "3.12",
        3550..=3599 => "3.13",
        3600..=3649 => "3.14",
        3000..=3389 => "3, before 3.7",
        _ => return None,
    };
    let mut out = format!("Compiled Python, for version {version}\n");
    if d.le16(0)? >= 3390 && d.le32(4)? == 0 {
        let _ = writeln!(
            out,
            "Source from {}, {} bytes",
            date(d.le32(8)?.into()),
            d.le32(12)?
        );
    }
    // Names and words are kept with their size in front of them.
    let mut seen = std::collections::HashSet::new();
    let mut words = Vec::new();
    let mut at = 8;
    while at < d.len() && words.len() < 5000 {
        let (head, size) = match d[at] & 0x7f {
            b'z' | b'Z' => (2, d.u8(at + 1).map(usize::from)),
            b's' | b'u' | b'a' | b'A' | b't' => (5, d.le32(at + 1).map(|v| v as usize)),
            _ => (0, None),
        };
        let text = size
            .filter(|&n| n > 0)
            .and_then(|n| std::str::from_utf8(d.part(at + head, n)?).ok())
            .filter(|t| {
                !t.chars()
                    .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
            });
        let Some(text) = text else {
            at += 1;
            continue;
        };
        at += head + text.len();
        if seen.insert(text) {
            words.push(text);
        }
    }
    if let Some(from) = words.iter().find(|w| w.ends_with(".py")) {
        let _ = writeln!(out, "Made from {from}");
    }
    out.push_str("\nNames and words in it\n");
    for w in words {
        let _ = writeln!(out, "  {}", w.trim_end().replace('\n', "\n  "));
    }
    Some(out)
}
