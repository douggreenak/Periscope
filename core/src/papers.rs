//! The words of still more documents, and what can be told of the ones whose
//! contents are secret to their makers.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use quick_xml::events::Event;

use crate::bytes::Bytes;
use crate::text::{entry, max_text};

pub(crate) const EXTENSIONS: &[&str] = &[
    "fb2", "xps", "oxps", "idml", "vsdx", "vsdm", "mobi", "azw", "azw3", "prc", "wpd", "wp", "wp5",
    "wp6", "wps", "pub", "vsd", "mpp", "msi", "one", "chm",
];

pub(crate) fn read(path: &Path, format: &str) -> Option<String> {
    let start = || {
        let mut data = Vec::new();
        File::open(path)
            .ok()?
            .take(128 << 20)
            .read_to_end(&mut data)
            .ok()?;
        Some(data)
    };
    let out = match format {
        "fb2" => {
            let data = start()?;
            // The pictures at the end are of no use here.
            let end = memchr::memmem::find(&data, b"<binary").unwrap_or(data.len());
            let text = String::from_utf8_lossy(&data[..end]).into_owned();
            let body = text.split_once("<body").map_or(text.as_str(), |b| b.1);
            crate::documents::html(&format!("<body{body}"))
        }
        "xps" | "oxps" => zipped(path, ".fpage", Some(b"UnicodeString"))?,
        "idml" => zipped(path, "Stories/", None)?,
        "vsdx" | "vsdm" => zipped(path, "visio/pages/page", None)?,
        "mobi" | "azw" | "azw3" | "prc" => kindle(&start()?)?,
        "wpd" | "wp" | "wp5" | "wp6" => perfect(&start()?)?,
        "wps" | "pub" | "vsd" | "mpp" => compound(path)?,
        "msi" => installer(path)?,
        "one" => notes(&start()?)?,
        "chm" => help(&start()?)?,
        _ => return None,
    };
    let mut out = out;
    if out.len() > max_text() {
        let mut end = max_text();
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
        out.push_str("\n… cut off here.");
    }
    (!out.trim().is_empty()).then_some(out)
}

/// The words in some parts of a zip: between tags, or in one attribute.
fn zipped(path: &Path, part: &str, attribute: Option<&[u8]>) -> Option<String> {
    let mut archive = zip::ZipArchive::new(BufReader::new(File::open(path).ok()?)).ok()?;
    let mut names: Vec<String> = archive
        .file_names()
        .filter_map(Result::ok)
        .filter(|n| {
            (n.starts_with(part) || n.ends_with(part))
                && !n.contains("_rels")
                && !n.ends_with("pages.xml")
        })
        .map(|n| n.into_owned())
        .collect();
    names.sort_by(|a, b| crate::folder::natural_cmp(a, b));
    let mut out = String::new();
    for (i, name) in names.iter().enumerate() {
        if names.len() > 1 {
            let _ = writeln!(out, "── {} ──", i + 1);
        }
        let xml = crate::text::utf8(entry(&mut archive, name, 32 << 20).ok()?);
        let mut reader = quick_xml::Reader::from_reader(xml.as_slice());
        let mut line = f64::NAN;
        loop {
            match (reader.read_event(), attribute) {
                (Ok(Event::Start(e) | Event::Empty(e)), Some(wanted)) => {
                    let get = |k: &[u8]| {
                        let a = e.attributes().flatten().find(|a| a.key.as_ref() == k)?;
                        a.unescape_value().ok().map(|v| v.into_owned())
                    };
                    if let Some(text) = get(wanted) {
                        // Pieces at one height belong to one line.
                        let y = get(b"OriginY").and_then(|v| v.parse().ok()).unwrap_or(line);
                        if !line.is_nan() {
                            out.push(if (y - line).abs() < 1.0 { ' ' } else { '\n' });
                        }
                        line = y;
                        out.push_str(text.trim_start_matches("{}"));
                    }
                }
                (Ok(Event::Text(t)), None) => {
                    out.push_str(String::from_utf8_lossy(&t).trim_matches(['\n', '\r', '\t']))
                }
                (Ok(Event::GeneralRef(r)), None) => out.extend(crate::text::reference(&r)),
                (Ok(Event::Empty(e)), None) if e.local_name().as_ref() == b"Br" => out.push('\n'),
                (Ok(Event::End(e)), None)
                    if matches!(e.local_name().as_ref(), b"Text" | b"ParagraphStyleRange") =>
                {
                    out.push('\n')
                }
                (Ok(Event::Eof) | Err(_), _) => break,
                _ => {}
            }
        }
        out.push('\n');
        if out.len() > max_text() {
            break;
        }
    }
    Some(out)
}

/// Kindle and Mobipocket books: records of packed web pages.
fn kindle(d: &[u8]) -> Option<String> {
    let kind = d.part(60, 8)?;
    if kind != b"BOOKMOBI" && kind != b"TEXtREAd" {
        return None;
    }
    let count = usize::from(d.be16(76)?);
    let record = |i: usize| -> Option<&[u8]> {
        let at = d.be32(78 + i * 8)? as usize;
        let end = if i + 1 < count {
            d.be32(86 + i * 8)? as usize
        } else {
            d.len()
        };
        d.get(at..end)
    };
    let head = record(0)?;
    let packing = head.be16(0)?;
    let parts = usize::from(head.be16(8)?);
    if head.be16(12)? != 0 {
        return Some("This book is locked to its owner's Kindle.".into());
    }
    let mobi = head.part(16, 4) == Some(b"MOBI");
    let unicode = mobi && head.be32(28)? == 65001;
    let extras = if mobi && head.be32(20)? >= 228 {
        head.be16(242).unwrap_or(0)
    } else {
        0
    };
    let codes = if packing == 17480 {
        let first = head.be32(112)? as usize;
        let n = head.be32(116)? as usize;
        Some(Huffman::new(
            record(first)?,
            (1..n).filter_map(|i| record(first + i)).collect(),
        )?)
    } else {
        None
    };
    let mut raw = Vec::new();
    for i in 1..=parts {
        let Some(mut r) = record(i) else { break };
        // Things for the reader at the end of each record, sized backwards.
        for bit in (1..16).rev() {
            if extras >> bit & 1 != 0 {
                let mut n = 0usize;
                for (k, &b) in r.iter().rev().take(4).enumerate() {
                    n |= usize::from(b & 0x7f) << (7 * k);
                    if b & 0x80 != 0 {
                        break;
                    }
                }
                r = &r[..r.len().saturating_sub(n)];
            }
        }
        if extras & 1 != 0 {
            let n = usize::from(r.last()? & 3) + 1;
            r = &r[..r.len().saturating_sub(n)];
        }
        match packing {
            1 => raw.extend_from_slice(r),
            2 => palm(r, &mut raw),
            _ => {
                let mut left = 1 << 20;
                codes.as_ref()?.unpack(r, &mut raw, 0, &mut left)?;
            }
        }
        if raw.len() > 8 * max_text() {
            break;
        }
    }
    let text: String = if unicode {
        String::from_utf8_lossy(&raw).into_owned()
    } else {
        raw.iter().map(|&b| crate::documents::western(b)).collect()
    };
    let title = d.words(0, 32)?.replace('_', " ");
    Some(format!("{title}\n\n{}", crate::documents::html(&text)))
}

fn palm(d: &[u8], out: &mut Vec<u8>) {
    let start = out.len();
    let mut at = 0;
    while let Some(&b) = d.get(at) {
        at += 1;
        match b {
            1..=8 => {
                let end = d.len().min(at + usize::from(b));
                out.extend_from_slice(&d[at..end]);
                at = end;
            }
            0 | 9..=0x7f => out.push(b),
            0xc0.. => out.extend([b' ', b ^ 0x80]),
            _ => {
                let v = usize::from(b) << 8 | usize::from(d.u8(at).unwrap_or(0));
                at += 1;
                let (back, n) = (v >> 3 & 0x7ff, (v & 7) + 3);
                if back == 0 || out.len() - start < back {
                    continue;
                }
                for _ in 0..n {
                    out.push(out[out.len() - back]);
                }
            }
        }
    }
}

/// The tighter packing of newer Kindle books: codes for whole phrases, which
/// may themselves be packed.
struct Huffman<'a> {
    quick: Vec<u32>,
    low: Vec<u32>,
    high: Vec<u32>,
    phrases: Vec<&'a [u8]>,
    bits: u32,
}

impl<'a> Huffman<'a> {
    fn new(head: &'a [u8], phrases: Vec<&'a [u8]>) -> Option<Huffman<'a>> {
        if !head.starts_with(b"HUFF") {
            return None;
        }
        let (quick, limits) = (head.be32(8)? as usize, head.be32(12)? as usize);
        let list = |at: usize, n: usize, step: usize| {
            (0..n)
                .map(|i| head.be32(at + i * step))
                .collect::<Option<Vec<u32>>>()
        };
        Some(Huffman {
            quick: list(quick, 256, 4)?,
            low: list(limits, 32, 8)?,
            high: list(limits + 4, 32, 8)?,
            bits: phrases.first()?.be32(12)?,
            phrases,
        })
    }

    fn unpack(&self, d: &[u8], out: &mut Vec<u8>, depth: u32, left: &mut u32) -> Option<()> {
        if depth > 32 {
            return None;
        }
        let mut bit = 0;
        while bit < d.len() * 8 {
            *left = left.checked_sub(1)?;
            let mut window = 0u64;
            for i in 0..5 {
                window = window << 8 | u64::from(d.u8(bit / 8 + i).unwrap_or(0));
            }
            let x = (window >> (8 - bit % 8)) as u32;
            let q = self.quick[(x >> 24) as usize];
            let mut size = q & 31;
            if size == 0 {
                return None;
            }
            let mut top = (((u64::from(q >> 8) + 1) << (32 - size)) - 1) as u32;
            if q & 0x80 == 0 {
                while x < self.low.get(size as usize - 1)?.checked_shl(32 - size)? {
                    size += 1;
                }
                top = (((u64::from(*self.high.get(size as usize - 1)?) + 1) << (32 - size)) - 1)
                    as u32;
            }
            bit += size as usize;
            if bit > d.len() * 8 {
                break;
            }
            let code = (top.checked_sub(x)? >> (32 - size)) as usize;
            let list = self.phrases.get(code >> self.bits)?;
            let i = code & ((1usize << self.bits) - 1);
            let at = 16 + usize::from(list.be16(16 + i * 2)?);
            let head = list.be16(at)?;
            let phrase = list.part(at + 2, usize::from(head & 0x7fff))?;
            if head & 0x8000 != 0 {
                out.extend_from_slice(phrase);
            } else {
                self.unpack(phrase, out, depth + 1, left)?;
            }
        }
        Some(())
    }
}

fn perfect(d: &[u8]) -> Option<String> {
    if !d.starts_with(b"\xffWPC") {
        return None;
    }
    let mut at = d.le32(4)? as usize;
    // Only documents, in the two forms WordPerfect has used since 1989.
    if d.u8(9)? != 10 || !matches!(d.u8(10)?, 0 | 2) {
        return None;
    }
    if d.le16(12)? != 0 {
        return Some("This document is locked with a password.".into());
    }
    let six = d.u8(10)? == 2;
    let mut out = String::new();
    const FIXED: [usize; 16] = [4, 5, 3, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 8, 8, 1];
    const OLD: [usize; 16] = [4, 9, 11, 3, 3, 5, 6, 7, 3, 3, 3, 3, 3, 3, 3, 3];
    while let Some(&b) = d.get(at) {
        match b {
            b'\n' | b'\r' | 0x0c if !six => out.push('\n'),
            0x20..=0x7e => out.push(b as char),
            0x80 | 0x81 if six => out.push(' '),
            0xa0 | 0xa9 if !six => out.push(if b == 0xa0 { ' ' } else { '-' }),
            0x84 if six => out.push('-'),
            0x87 | 0xb7..=0xc6 | 0xcc if six => out.push('\n'),
            0xcf if six => out.push(' '),
            0xd0..=0xef => {
                let size = usize::from(d.le16(at + 2)?);
                if b == 0xd0 && six {
                    out.push(if matches!(d.u8(at + 1)?, 1..=3) {
                        ' '
                    } else {
                        '\n'
                    });
                }
                // The newer form counts its own head; the older does not.
                at += if six { size.max(4) } else { size + 4 };
                continue;
            }
            0xf0..=0xff => {
                at += if six { FIXED } else { OLD }[usize::from(b & 15)];
                continue;
            }
            _ => {}
        }
        at += 1;
        if out.len() > max_text() {
            break;
        }
    }
    Some(out)
}

/// The plain words among other bytes: long runs of letters, wide or narrow.
fn found(d: &[u8], out: &mut String) {
    let fits = |c: char| {
        c.is_alphanumeric() && (c as u32) < 0x250
            || matches!(c, ' '..='~' | '\r' | '\n' | '\t' | '‘'..='…' | '–' | '—')
    };
    let mut take = |run: &mut String| {
        let letters = run.chars().filter(|c| c.is_alphabetic()).count();
        if run.len() >= 12
            && letters * 3 > run.len() * 2
            && run.contains(' ')
            && out.len() < max_text()
        {
            out.push_str(run.replace('\r', "\n").trim());
            out.push('\n');
        }
        run.clear();
    };
    let mut run = String::new();
    let mut at = 0;
    // Wide text first; whatever is not that may still be narrow.
    while at < d.len() {
        let wide = |at: usize| {
            d.le16(at)
                .filter(|&u| u != 0)
                .and_then(|u| char::from_u32(u.into()))
                .filter(|&c| fits(c))
        };
        if wide(at).is_some() && wide(at + 2).is_some() && wide(at + 4).is_some() {
            take(&mut run);
            while let Some(c) = wide(at) {
                run.push(c);
                at += 2;
            }
            take(&mut run);
            continue;
        }
        let c = d[at] as char;
        if c.is_ascii() && fits(c) {
            run.push(c);
        } else {
            take(&mut run);
        }
        at += 1;
    }
    take(&mut run);
}

/// Title, author and so on, as every Microsoft file of this age keeps them.
pub(crate) fn summary(d: &[u8]) -> BTreeMap<u32, String> {
    let mut out = BTreeMap::new();
    let mut read = || -> Option<()> {
        let start = d.le32(44)? as usize;
        for i in 0..d.le32(start + 4)?.min(100) as usize {
            let id = d.le32(start + 8 + i * 8)?;
            let at = start.checked_add(d.le32(start + 12 + i * 8)? as usize)?;
            let size = d.le32(at + 4)? as usize;
            let text = match d.le32(at)? {
                30 => d.words(at + 8, size.min(d.len().checked_sub(at + 8)?))?,
                31 => {
                    let units: Vec<u16> = d
                        .part(at + 8, size.checked_mul(2)?)?
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .collect();
                    String::from_utf16_lossy(&units)
                        .trim_end_matches('\0')
                        .to_string()
                }
                _ => continue,
            };
            out.insert(id, text);
        }
        Some(())
    };
    read();
    out
}

/// The picture some of them keep in the same place: a bitmap or a metafile.
pub(crate) fn summary_picture(d: &[u8]) -> Option<(u32, &[u8])> {
    let start = d.le32(44)? as usize;
    for i in 0..d.le32(start + 4)?.min(100) as usize {
        let at = start.checked_add(d.le32(start + 12 + i * 8)? as usize)?;
        if d.le32(start + 8 + i * 8)? == 17 && d.le32(at)? == 71 {
            let size = (d.le32(at + 4)? as usize).checked_sub(8)?;
            return Some((d.le32(at + 12)?, d.part(at + 16, size)?));
        }
    }
    None
}

fn compound(path: &Path) -> Option<String> {
    let mut file = cfb::open(path).ok()?;
    let mut out = String::new();
    let mut read = |name: &Path| {
        let mut data = Vec::new();
        file.open_stream(name)
            .ok()?
            .take(32 << 20)
            .read_to_end(&mut data)
            .ok()?;
        Some(data)
    };
    if let Some(d) = read(Path::new("\u{5}SummaryInformation")) {
        for (id, text) in summary(&d) {
            let title = match id {
                2 => "Title",
                3 => "Subject",
                4 => "Author",
                5 => "Keywords",
                6 => "Comments",
                8 => "Last saved by",
                18 => "Made with",
                _ => continue,
            };
            if !text.is_empty() {
                let _ = writeln!(out, "{title}: {text}");
            }
        }
    }
    let names: Vec<_> = cfb::open(path)
        .ok()?
        .walk()
        .filter(|e| e.is_stream() && !e.name().starts_with('\u{5}'))
        .map(|e| e.path().to_path_buf())
        .take(2000)
        .collect();
    let mut text = String::new();
    for name in names {
        if let Some(d) = read(&name) {
            found(&d, &mut text);
        }
    }
    if !text.is_empty() {
        let _ = write!(out, "\nWords found in it, not always in order:\n\n{text}");
    }
    Some(out)
}

/// OneNote keeps its text as it is, among much else.
fn notes(d: &[u8]) -> Option<String> {
    if !d.starts_with(&[0xe4, 0x52, 0x5c, 0x7b, 0x8c, 0xd8, 0xa7, 0x4d]) {
        return None;
    }
    let mut text = String::new();
    found(d, &mut text);
    let mut seen = std::collections::HashSet::new();
    // Earlier versions of each page are kept too.
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| !l.starts_with('<') && seen.insert(l.to_string()))
        .collect();
    Some(format!(
        "Words found in it, not always in order:\n\n{}",
        lines.join("\n")
    ))
}

/// What a Windows installer would install.
fn installer(path: &Path) -> Option<String> {
    let mut file = cfb::open(path).ok()?;
    // Names are packed two letters to one, from a private range.
    let letter = |v: u32| {
        b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz._"[v as usize & 63] as char
    };
    let plain = |name: &str| -> String {
        let mut out = String::new();
        for c in name.chars() {
            match c as u32 {
                v @ 0x3800..=0x47ff => out.extend([letter(v - 0x3800), letter((v - 0x3800) >> 6)]),
                v @ 0x4800..=0x483f => out.push(letter(v - 0x4800)),
                0x4840 => out.push('!'),
                _ => out.push(c),
            }
        }
        out
    };
    let names: Vec<(String, std::path::PathBuf)> = file
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| (plain(e.name()), e.path().to_path_buf()))
        .collect();
    let mut table = |name: &str| -> Option<Vec<u8>> {
        let at = names.iter().find(|n| n.0 == name)?;
        let mut data = Vec::new();
        file.open_stream(&at.1)
            .ok()?
            .take(64 << 20)
            .read_to_end(&mut data)
            .ok()?;
        Some(data)
    };
    let (pool, text) = (table("!_StringPool")?, table("!_StringData")?);
    let (pool, text) = (pool.as_slice(), text.as_slice());
    let step = if pool.le16(2)? & 0x8000 != 0 { 3 } else { 2 };
    let mut words = vec![String::new()];
    let (mut at, mut from) = (4, 0);
    while let (Some(mut size), Some(uses)) = (pool.le16(at).map(usize::from), pool.le16(at + 2)) {
        at += 4;
        if size == 0 && uses != 0 {
            // Too long for one entry: the next holds its size.
            size = pool.le32(at)? as usize;
            at += 4;
        }
        words.push(String::from_utf8_lossy(text.part(from, size)?).into_owned());
        from += size;
    }
    let word = |t: &[u8], at: usize| -> String {
        let i = t.le16(at).map_or(0, usize::from)
            | if step == 3 {
                usize::from(t.u8(at + 2).unwrap_or(0)) << 16
            } else {
                0
            };
        words.get(i).cloned().unwrap_or_default()
    };
    let mut out = String::from("Windows installer\n\n");
    if let Some(t) = table("!Property") {
        let rows = t.len() / (2 * step);
        for i in 0..rows {
            let key = word(&t, i * step);
            if matches!(
                key.as_str(),
                "ProductName"
                    | "ProductVersion"
                    | "Manufacturer"
                    | "ARPURLINFOABOUT"
                    | "ARPCOMMENTS"
            ) {
                let _ = writeln!(out, "{key}: {}", word(&t, (rows + i) * step));
            }
        }
    }
    if let Some(t) = table("!File") {
        // Three words, a size, two more words and two short numbers a row,
        // kept column by column.
        let rows = t.len() / (5 * step + 4 + 4);
        let wide = t.len().checked_sub(rows * (5 * step + 4 + 2)) == Some(rows * 4);
        let rows = if wide {
            t.len() / (5 * step + 10)
        } else {
            rows
        };
        let mut list = Vec::new();
        for i in 0..rows {
            let name = word(&t, (2 * rows + i) * step);
            let name = name.split('|').next_back().unwrap_or("").to_string();
            let size = t
                .as_slice()
                .le32(3 * rows * step + i * 4)
                .map(|v| u64::from(v & 0x7fff_ffff));
            list.push((name, size));
        }
        out.push('\n');
        out.push_str(&crate::text::listing(format!("{rows} files"), list));
    }
    Some(out)
}

/// The names of the pages in a Windows help file.
fn help(d: &[u8]) -> Option<String> {
    if !d.starts_with(b"ITSF") {
        return None;
    }
    let at = d.le64(0x48)? as usize;
    if d.part(at, 4)? != b"ITSP" {
        return None;
    }
    let (head, block) = (d.le32(at + 8)? as usize, d.le32(at + 16)? as usize);
    let count = d.le32(at + 40)? as usize;
    let number = |p: &mut usize| {
        let mut v = 0u64;
        for _ in 0..9 {
            let b = d.u8(*p)?;
            *p += 1;
            v = v << 7 | u64::from(b & 0x7f);
            if b & 0x80 == 0 {
                break;
            }
        }
        Some(v)
    };
    let mut rows = Vec::new();
    for i in 0..count.min(d.len() / block.max(1)) {
        let page = at + head + i * block;
        if d.part(page, 4)? != b"PMGL" {
            continue;
        }
        let end = (page + block).checked_sub(d.le32(page + 4)? as usize)?;
        let mut p = page + 20;
        while p < end {
            let size = number(&mut p)? as usize;
            let name = String::from_utf8_lossy(d.part(p, size)?).into_owned();
            p += size;
            number(&mut p)?;
            number(&mut p)?;
            let full = number(&mut p)?;
            // Names with a sign in front are the format's own.
            if name.starts_with('/')
                && !name.starts_with("/#")
                && !name.starts_with("/$")
                && name.len() > 1
            {
                rows.push((name, Some(full)));
            }
        }
    }
    Some(crate::text::listing(
        format!("Windows help, {} pages and pictures", rows.len()),
        rows,
    ))
}
