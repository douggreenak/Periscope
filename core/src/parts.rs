//! What can be told of files from engineering programs whose shapes are kept in
//! ways that only those programs read, and of code for small machines.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fmt::Write;
use std::io::Read;

use crate::bytes::Bytes;
use crate::text::max_text;

const MAX_WORDS: usize = 5000;

// ---- JT ----

pub(crate) fn jt(d: &[u8]) -> Option<String> {
    if !d.starts_with(b"Version ") {
        return None;
    }
    let version = String::from_utf8_lossy(d.part(8, 72)?);
    let version = version.split_whitespace().next()?.to_string();
    let major: u32 = version.split('.').next()?.parse().ok()?;
    if d.u8(80)? != 0 {
        return Some(format!("JT model, version {version}"));
    }
    let list = if major >= 10 {
        usize::try_from(d.le64(85)?).ok()?
    } else {
        d.le32(85)? as usize
    };
    let step = if major >= 10 { 32 } else { 28 };
    let mut kinds: BTreeMap<u8, usize> = BTreeMap::new();
    let mut named: Vec<String> = Vec::new();
    for i in 0..(d.le32(list)? as usize).min(1_000_000) {
        let Some(entry) = d.part(list + 4 + i * step, step) else {
            break;
        };
        let (at, kind) = if major >= 10 {
            (usize::try_from(entry.le64(16)?).ok()?, entry.u8(31)?)
        } else {
            (entry.le32(16)? as usize, entry.u8(27)?)
        };
        *kinds.entry(kind).or_default() += 1;
        if kind == 1 && named.is_empty() {
            let size = d.le32(at + 20)? as usize;
            let body = d.get(at + 24..at.saturating_add(size).min(d.len()))?;
            named = properties(&open(body).unwrap_or_default());
        }
    }
    let mut out = format!("JT model, version {version}\n\nIn it\n");
    for (kind, count) in kinds {
        let name = match kind {
            1 => "structure",
            2 => "notes and dimensions",
            3 => "facts",
            6 => "shape",
            7..=16 => "shape at one level of detail",
            17 => "exact shape",
            18 => "wireframe",
            _ => "other",
        };
        let _ = writeln!(out, "  {count:>6}  {name}");
    }
    if !named.is_empty() {
        out.push_str("\nParts and facts\n");
    }
    for name in named {
        let _ = writeln!(out, "  {name}");
    }
    Some(out)
}

fn open(d: &[u8]) -> Option<Vec<u8>> {
    // Whether it is packed, the size, and then how.
    let (flag, size, how) = (d.le32(0)?, d.le32(4)? as usize, d.u8(8)?);
    let body = d.get(9..8usize.checked_add(size)?.min(d.len()))?;
    let mut out = Vec::new();
    match (flag, how) {
        (2, 2) => {
            // Whatever can be read before any damage is of use.
            let _ = flate2::read::ZlibDecoder::new(body)
                .take(64 * 1024 * 1024)
                .read_to_end(&mut out);
        }
        (3, 3) => {
            let _ = lzma_rust2::XzReader::new_mem_limit(body, true, 256 * 1024)
                .take(64 * 1024 * 1024)
                .read_to_end(&mut out);
        }
        _ => out.extend_from_slice(d),
    }
    Some(out)
}

/// Names and values, each a count and then two bytes a letter.
fn properties(d: &[u8]) -> Vec<String> {
    let mut all = Vec::new();
    let mut at = 0;
    while at + 6 <= d.len() && all.len() < MAX_WORDS {
        let count = d.le32(at).unwrap_or(0) as usize;
        let text = (1..2000)
            .contains(&count)
            .then(|| d.part(at + 4, count * 2))
            .flatten()
            .and_then(|b| {
                let units: Vec<u16> = b
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16(&units).ok()
            })
            .filter(|t| !t.chars().any(char::is_control) && t.chars().all(|c| (c as u32) < 0x3000));
        match text {
            Some(t) => {
                at += 4 + count * 2;
                all.push(t);
            }
            None => at += 1,
        }
    }
    let mut seen = HashSet::new();
    all.into_iter()
        .map(|t| t.trim_end_matches("::").to_string())
        // Letters by themselves belong to the lettering of notes.
        .filter(|p| p.chars().count() > 2 && seen.insert(p.clone()))
        .collect()
}

// ---- Parasolid, ACIS, Creo ----

pub(crate) fn parasolid(d: &[u8]) -> Option<String> {
    let end = memchr::memmem::find(&d[..d.len().min(65536)], b"**END_OF_HEADER")?;
    let head = String::from_utf8_lossy(&d[..end]);
    let mut out = "Parasolid model\n\n".to_string();
    for part in head.split(';') {
        if let Some((name, value)) = part.trim().split_once('=') {
            let name = name.rsplit('\n').next().unwrap_or(name);
            let name = match name {
                "APPL" => "Made by",
                "DATE" => "Date",
                "FILE" => "File",
                "SCH" => "Schema",
                "USER" => "User",
                "OS" => "System",
                _ => continue,
            };
            if !value.is_empty() && value != "unknown" {
                let _ = writeln!(out, "  {name:<12}{value}");
            }
        }
    }
    Some(out)
}

pub(crate) fn acis(d: &[u8]) -> Option<String> {
    let size = match d.part(0, 15)? {
        b"ACIS BinaryFile" => 4,
        b"ACIS BinaryFil8" | b"ASM BinaryFile8" => 8,
        b"ASM BinaryFile4" => 4,
        _ => return None,
    };
    let version = d.le32(15)?;
    let mut out = format!("ACIS model, version {}.{}\n", version / 100, version % 100);
    // The program, the library and the date, each with its size before it.
    let mut at = 15 + size * 4;
    while d.u8(at)? == 7 {
        let n = usize::from(d.u8(at + 1)?);
        let _ = writeln!(out, "  {}", String::from_utf8_lossy(d.part(at + 2, n)?));
        at += 2 + n;
    }
    // Then things by name: a body, its faces, its edges and so on.
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    while let Some(tag) = d.u8(at) {
        at += 1;
        let text = |head: usize, n: usize| d.part(at + head, n);
        match tag {
            2 => at += 1,
            3 => at += 2,
            4 | 12 | 21 => at += size,
            5 => at += 4,
            6 => at += 8,
            7 | 13 | 14 => {
                let n = usize::from(d.u8(at)?);
                if tag == 13 {
                    let name = String::from_utf8_lossy(text(1, n)?).into_owned();
                    *counts.entry(name).or_default() += 1;
                }
                at += 1 + n;
            }
            8 => at += 2 + usize::from(d.le16(at)?),
            9 | 18 => at += 4 + d.le32(at)? as usize,
            10 | 11 | 15 | 16 | 17 => {}
            19 | 20 => at += 24,
            22 => at += 16,
            _ => break,
        }
    }
    for (one, many) in [
        ("body", "bodies"),
        ("face", "faces"),
        ("edge", "edges"),
        ("vertex", "corners"),
    ] {
        if let Some(n) = counts.get(one) {
            let _ = writeln!(out, "  {n} {many}");
        }
    }
    Some(out)
}

/// Creo, and Pro/ENGINEER before it.
pub(crate) fn creo(d: &[u8]) -> Option<String> {
    if !d.starts_with(b"#UGC:") {
        return None;
    }
    let first = String::from_utf8_lossy(&d[..d.len().min(200)]);
    let mut first = first.split_whitespace().skip(1);
    let kind = match first.next()? {
        "PART" => "part",
        "ASSEMBLY" | "ASSEM" => "assembly",
        "DRAWING" => "drawing",
        _ => "file",
    };
    let mut out = format!("Creo {kind}\n\n");
    // Lines of names with a number each, and of values that go by the number.
    let mut names: BTreeMap<&str, &str> = BTreeMap::new();
    let mut lines = d.split(|&b| b == b'\n');
    let mut time: BTreeMap<&str, i64> = BTreeMap::new();
    let mut parts = Vec::new();
    let mut size = None;
    let mut seen = HashSet::new();
    let mut maker = "";
    while let Some(line) = lines.next() {
        let Ok(line) = std::str::from_utf8(line) else {
            continue;
        };
        if let Some(name) = line.strip_prefix('@') {
            let mut w = name.split(' ');
            if let (Some(name), Some(number)) = (w.next(), w.next()) {
                names.insert(number, name);
            }
            continue;
        }
        let mut w = line.splitn(3, ' ');
        let (Some(_), Some(number), Some(value)) = (w.next(), w.next(), w.next()) else {
            continue;
        };
        match names.get(number).copied() {
            Some("name") if maker.is_empty() => maker = value,
            Some("bounding_box") if size.is_none() => {
                // Two corners, as the bytes of their numbers.
                let mut corner = || -> Option<Vec<f64>> {
                    let l = std::str::from_utf8(lines.next()?).ok()?;
                    let l = l.strip_prefix('$')?;
                    l.split(',')
                        .map(|v| {
                            // What is left off the end is zeros.
                            u64::from_str_radix(&format!("{v:0<16}"), 16).ok()
                        })
                        .map(|v| v.map(f64::from_bits))
                        .collect()
                };
                if let (Some(a), Some(b)) = (corner(), corner()) {
                    size = Some(
                        a.iter()
                            .zip(&b)
                            .map(|(a, b)| format!("{:.2}", (b - a).abs()))
                            .collect::<Vec<_>>()
                            .join(" × "),
                    );
                }
            }
            Some(n @ ("tm_year" | "tm_mon" | "tm_mday" | "tm_hour" | "tm_min")) => {
                if let Ok(v) = value.parse() {
                    time.entry(n).or_insert(v);
                }
            }
            Some("model_name" | "mdl_name" | "component_name")
                if !matches!(value, "NULL" | "")
                    && parts.len() < MAX_WORDS
                    && seen.insert(value) =>
            {
                parts.push(value);
            }
            _ => {}
        }
    }
    if !maker.is_empty() && maker != "NULL" {
        let _ = writeln!(out, "  {:<12}{maker}", "Saved by");
    }
    if let Some(y) = time.get("tm_year").filter(|y| (100..=9999).contains(*y)) {
        let get = |n| time.get(n).copied().unwrap_or(0);
        // Years are counted from 1900 in some, and months from zero.
        let y = if *y < 1900 { y + 1900 } else { *y };
        let _ = writeln!(
            out,
            "  {:<12}{y}-{:02}-{:02} {:02}:{:02}",
            "Date",
            get("tm_mon") + 1,
            get("tm_mday"),
            get("tm_hour"),
            get("tm_min")
        );
    }
    if let Some(size) = size {
        let _ = writeln!(out, "  {:<12}{size}", "Size");
    }
    if !parts.is_empty() {
        out.push_str("\nNames in it\n");
        parts.iter().for_each(|p| {
            let _ = writeln!(out, "  {p}");
        });
    }
    Some(out)
}

// ---- Maya ----

pub(crate) fn maya(d: &[u8]) -> Option<String> {
    let wide = match d.part(0, 4)? {
        b"FOR4" => false,
        b"FOR8" => true,
        _ => return None,
    };
    let head = if wide { 16 } else { 8 };
    if d.part(head, 4)? != b"Maya" {
        return None;
    }
    let mut facts = Vec::new();
    let mut nodes = Vec::new();
    // Groups to look through: where each starts and ends, and its kind.
    let mut todo = VecDeque::from([(head + 4, d.len(), *b"Maya")]);
    while let Some((mut at, end, kind)) = todo.pop_front() {
        while at + head <= end && nodes.len() < 100_000 {
            let Some(tag) = d.part(at, 4) else { break };
            let size = if wide {
                d.be64(at + 8)
            } else {
                d.be32(at + 4).map(u64::from)
            };
            let Some(size) = size.and_then(|s| usize::try_from(s).ok()) else {
                break;
            };
            let from = at + head;
            let Some(to) = from.checked_add(size).filter(|&t| t <= end) else {
                break;
            };
            let body = &d[from..to];
            match tag {
                b"FOR4" | b"FOR8" => {
                    if let Some(kind) = body.first_chunk::<4>() {
                        todo.push_back((from + 4, to, *kind));
                    }
                }
                b"CREA" => {
                    // A mark, the name, and what it hangs from.
                    let name = body.get(1..)?.split(|&b| b == 0).next()?;
                    nodes.push((kind, String::from_utf8_lossy(name).into_owned()));
                }
                b"VERS" | b"UVER" | b"MADE" | b"CHNG" | b"FINF" | b"FREF" | b"PLUG" => {
                    let text = String::from_utf8_lossy(body).replace('\0', " ");
                    facts.push(text.trim().to_string());
                }
                _ => {}
            }
            at = to.next_multiple_of(if wide { 8 } else { 4 });
        }
    }
    let mut out = "Maya scene\n\n".to_string();
    for f in facts {
        let _ = writeln!(out, "  {f}");
    }
    let _ = writeln!(out, "\nThings in it: {}", nodes.len());
    for (kind, name) in nodes {
        let kind = match &kind {
            b"XFRM" => "transform",
            b"DMSH" => "mesh",
            b"DCAM" => "camera",
            b"JOIN" => "joint",
            b"RLAM" | b"RPHO" | b"RBLN" => "material",
            b"RTFT" => "picture",
            b"SHAD" => "shading",
            _ => "",
        };
        let _ = writeln!(out, "  {name:<40}{kind}");
    }
    Some(out)
}

// ---- Code for small machines ----

/// Intel's and Motorola's way of writing bytes as text, shown as the bytes.
pub(crate) fn firmware(d: &[u8]) -> Option<String> {
    const MAX: usize = 1024 * 1024;

    let text = std::str::from_utf8(d).ok()?;
    let mut memory: BTreeMap<u64, u8> = BTreeMap::new();
    let (mut base, mut start, mut lines, mut bad) = (0u64, None, 0usize, 0usize);
    let mut total = 0usize;
    let mut put = |at: u64, b: &[u8]| {
        total += b.len();
        for (i, &b) in b.iter().enumerate() {
            if memory.len() < MAX {
                memory.insert(at.saturating_add(i as u64), b);
            }
        }
    };
    let bytes = |s: &str| -> Option<Vec<u8>> {
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok())
            .collect()
    };
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        lines += 1;
        let one = |line: &str, skip: usize| bytes(line.get(skip..)?);
        if line.starts_with(':') {
            let Some(b) = one(line, 1).filter(|b| b.len() >= 5) else {
                bad += 1;
                continue;
            };
            let sum = b.iter().fold(0u8, |s, &b| s.wrapping_add(b));
            bad += usize::from(sum != 0);
            let body = b.get(4..4 + usize::from(b[0])).unwrap_or(&[]);
            let value = body.iter().fold(0u64, |v, &b| v << 8 | u64::from(b));
            match b[3] {
                0 => put(base + (u64::from(b[1]) << 8 | u64::from(b[2])), body),
                2 if body.len() == 2 => base = value << 4,
                4 if body.len() == 2 => base = value << 16,
                3 | 5 if body.len() == 4 => start = Some(value),
                _ => {}
            }
        } else if line.starts_with('S') {
            let size = match line.as_bytes().get(1)? {
                b'1' | b'9' => 2,
                b'2' | b'8' => 3,
                b'3' | b'7' => 4,
                b'0' | b'5' | b'6' => continue,
                _ => return None,
            };
            let Some(b) = one(line, 2).filter(|b| b.len() >= size + 2) else {
                bad += 1;
                continue;
            };
            let sum = b.iter().fold(0u8, |s, &b| s.wrapping_add(b));
            bad += usize::from(sum != 255);
            let at = b[1..=size].iter().fold(0u64, |v, &b| v << 8 | u64::from(b));
            if matches!(line.as_bytes()[1], b'7'..=b'9') {
                start = Some(at);
            } else {
                put(at, &b[1 + size..b.len() - 1]);
            }
        } else {
            // Some other text of the same name.
            return None;
        }
    }
    if memory.is_empty() {
        return None;
    }
    let mut out = format!("Code for a small machine, {total} bytes in {lines} lines\n");
    if let Some(start) = start {
        let _ = writeln!(out, "Starts at {start:08x}");
    }
    if bad > 0 {
        let _ = writeln!(out, "{bad} lines are damaged");
    }
    let mut last = None;
    let rows: std::collections::BTreeSet<u64> = memory.keys().map(|a| a / 16 * 16).collect();
    for row in rows {
        if out.len() > max_text() {
            out.push_str("… and more\n");
            break;
        }
        if last != Some(row.wrapping_sub(16)) {
            out.push('\n');
        }
        last = Some(row);
        let _ = write!(out, "{row:08x}  ");
        let line: Vec<Option<u8>> = (0..16).map(|i| memory.get(&(row + i)).copied()).collect();
        for b in &line {
            match b {
                Some(b) => {
                    let _ = write!(out, "{b:02x} ");
                }
                None => out.push_str("   "),
            }
        }
        out.push(' ');
        out.extend(line.iter().map(|b| match b {
            Some(b @ 32..=126) => *b as char,
            Some(_) => '.',
            None => ' ',
        }));
        out.push('\n');
    }
    Some(out)
}
