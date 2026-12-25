//! The words of older and less common documents, and the tables of databases.

use std::collections::HashMap;
use std::fmt::Write;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use calamine::Reader as _;
use quick_xml::events::Event;

use crate::models::base64;
use crate::text::{entry, max_text};

const MAX_FILE: u64 = 64 * 1024 * 1024;

fn bad(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

/// The text of `path`, or `None` if its format is not one of these.
pub(crate) fn read(path: &Path, format: &str) -> Option<io::Result<String>> {
    Some(match format {
        "doc" => word(path),
        "xls" | "xlsb" => sheets(path),
        "ppt" => slides(path),
        "msg" => outlook(path),
        "rtf" => start(path).map(|d| rtf(&d)),
        "epub" => epub(path),
        "eml" => start(path).map(|d| email(&d)),
        "sqlite" | "db" => sqlite(path),
        _ => return None,
    })
}

fn start(path: &Path) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    File::open(path)?.take(MAX_FILE).read_to_end(&mut data)?;
    Ok(data)
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        data.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        data.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn utf16(data: &[u8]) -> String {
    let units = data
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]));
    char::decode_utf16(units)
        .map(|c| c.unwrap_or('\u{fffd}'))
        .collect()
}

/// Windows' Western alphabet: Latin-1 with punctuation in the gap.
pub(crate) fn western(b: u8) -> char {
    const GAP: [char; 32] = [
        '€', ' ', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', ' ', 'Ž', ' ', ' ', '‘',
        '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', ' ', 'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9f => GAP[usize::from(b - 0x80)],
        _ => b as char,
    }
}

fn stream(file: &mut cfb::CompoundFile<File>, name: &str) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    file.open_stream(name)?
        .take(MAX_FILE)
        .read_to_end(&mut data)?;
    Ok(data)
}

// ---- Word 97 to 2003 ----

fn word(path: &Path) -> io::Result<String> {
    // Many files named .doc are really RTF or web pages.
    let Ok(mut file) = cfb::open(path) else {
        let data = start(path)?;
        return if data.starts_with(b"{\\rtf") {
            Ok(rtf(&data))
        } else {
            Err(bad("not a Word file"))
        };
    };
    let main = stream(&mut file, "/WordDocument")?;
    let short = || bad("the document is damaged");
    let flags = u16_at(&main, 10).ok_or_else(short)?;
    if flags & 0x100 != 0 {
        return Ok("This document is protected by a password.".to_string());
    }
    let table = if flags & 0x200 != 0 {
        "/1Table"
    } else {
        "/0Table"
    };
    let table = stream(&mut file, table)?;
    let length = u32_at(&main, 0x4c).ok_or_else(short)? as usize;
    let at = u32_at(&main, 0x1a2).ok_or_else(short)? as usize;
    let size = u32_at(&main, 0x1a6).ok_or_else(short)? as usize;
    let mut pieces = table.get(at..at.saturating_add(size)).ok_or_else(short)?;
    // Formatting comes before the list of pieces.
    while let [1, a, b, rest @ ..] = pieces {
        pieces = rest
            .get(usize::from(u16::from_le_bytes([*a, *b]))..)
            .ok_or_else(short)?;
    }
    let list = match pieces {
        [2, _, _, _, _, rest @ ..] => rest,
        _ => return Err(short()),
    };
    let count = list.len().saturating_sub(4) / 12;
    let mut text = String::new();
    for i in 0..count {
        let from = u32_at(list, i * 4).ok_or_else(short)? as usize;
        let to = (u32_at(list, i * 4 + 4).ok_or_else(short)? as usize).min(length);
        let place = u32_at(list, (count + 1) * 4 + i * 8 + 2).ok_or_else(short)?;
        let letters = to.saturating_sub(from);
        let place_at = (place & 0x3fff_ffff) as usize;
        // One byte to a letter, or two.
        if place & 0x4000_0000 != 0 {
            let at = place_at / 2;
            if let Some(d) = main.get(at..at.saturating_add(letters)) {
                text.extend(d.iter().map(|&b| western(b)));
            }
        } else if let Some(d) = main.get(place_at..place_at.saturating_add(letters * 2)) {
            text.push_str(&utf16(d));
        }
        if text.len() > max_text() {
            break;
        }
    }
    // Fields hold an instruction, a separator, then what is shown.
    let mut out = String::with_capacity(text.len());
    let mut instructions = 0;
    for c in text.chars() {
        match c {
            '\u{13}' => instructions += 1,
            '\u{14}' | '\u{15}' => instructions = i32::max(instructions - 1, 0),
            _ if instructions > 0 => {}
            '\r' | '\u{b}' | '\u{c}' => out.push('\n'),
            '\u{7}' => out.push('\t'),
            c if c < ' ' && c != '\t' && c != '\n' => {}
            c => out.push(c),
        }
    }
    Ok(out)
}

// ---- Excel 97 to 2003, and binary workbooks ----

fn sheets(path: &Path) -> io::Result<String> {
    let mut book = calamine::open_workbook_auto(path).map_err(io::Error::other)?;
    let names = book.sheet_names();
    let mut out = String::new();
    for name in &names {
        let Ok(range) = book.worksheet_range(name) else {
            continue;
        };
        if names.len() > 1 {
            let _ = writeln!(out, "── {name} ──");
        }
        for row in range.rows() {
            for (i, cell) in row.iter().enumerate() {
                if i > 0 {
                    out.push('\t');
                }
                let _ = write!(out, "{cell}");
            }
            out.push('\n');
            if out.len() > max_text() {
                out.push_str("… cut off here.");
                return Ok(out);
            }
        }
        out.push('\n');
    }
    Ok(out)
}

// ---- PowerPoint 97 to 2003 ----

fn slides(path: &Path) -> io::Result<String> {
    let mut file = cfb::open(path)?;
    let data = stream(&mut file, "/PowerPoint Document")?;
    let mut out = String::new();
    let mut at = 0;
    // Containers are stepped into, everything else is stepped over.
    while let (Some(version), Some(kind), Some(size)) = (
        u16_at(&data, at),
        u16_at(&data, at + 2),
        u32_at(&data, at + 4),
    ) {
        let body = at + 8;
        at = body;
        // The templates for slides and handouts only say "Click to edit".
        let template = matches!(kind, 1016 | 4041) || (version, kind) == (0x1f, 4080);
        if version & 0xf != 0xf || template {
            at = body.saturating_add(size as usize);
            let text = data.get(body..at).unwrap_or_default();
            let text = match kind {
                4000 => utf16(text),
                4008 => text.iter().map(|&b| western(b)).collect(),
                _ => continue,
            };
            out.push_str(&text.replace(['\r', '\u{b}'], "\n"));
            out.push_str("\n\n");
            if out.len() > max_text() {
                break;
            }
        }
    }
    if out.is_empty() {
        return Err(bad("no words found"));
    }
    Ok(out)
}

// ---- Outlook messages ----

fn outlook(path: &Path) -> io::Result<String> {
    let mut file = cfb::open(path)?;
    let mut read = |tag: &str| -> Option<String> {
        if let Ok(d) = stream(&mut file, &format!("/__substg1.0_{tag}001F")) {
            return Some(utf16(&d));
        }
        let d = stream(&mut file, &format!("/__substg1.0_{tag}001E")).ok()?;
        Some(d.iter().map(|&b| western(b)).collect())
    };
    let mut out = String::new();
    for (label, tag) in [
        ("From", "0C1A"),
        ("To", "0E04"),
        ("Cc", "0E03"),
        ("Subject", "0037"),
    ] {
        if let Some(v) = read(tag).filter(|v| !v.is_empty()) {
            let _ = writeln!(out, "{label}: {v}");
        }
    }
    out.push('\n');
    out.push_str(&read("1000").unwrap_or_default());
    if out.trim().is_empty() {
        return Err(bad("no message found"));
    }
    Ok(out)
}

// ---- RTF ----

fn rtf(data: &[u8]) -> String {
    let mut out = String::new();
    // For each open group: whether it is shown, and how many plain letters
    // follow each Unicode one for older readers.
    let mut groups = vec![(true, 1usize)];
    let mut skip = 0;
    let mut half = 0;
    let mut at = 0;
    while at < data.len() && out.len() < max_text() {
        let c = data[at];
        at += 1;
        let (shown, follow) = *groups.last().unwrap_or(&(true, 1));
        match c {
            b'{' => {
                if groups.len() < 10_000 {
                    groups.push((shown, follow));
                }
            }
            b'}' => {
                if groups.len() > 1 {
                    groups.pop();
                }
            }
            b'\r' | b'\n' => {}
            b'\\' => {
                let Some(&c) = data.get(at) else { break };
                if !c.is_ascii_alphabetic() {
                    at += 1;
                    match c {
                        b'\'' => {
                            let hex = data.get(at..at + 2).unwrap_or_default();
                            at += 2;
                            let code = std::str::from_utf8(hex)
                                .ok()
                                .and_then(|h| u8::from_str_radix(h, 16).ok());
                            if skip > 0 {
                                skip -= 1;
                            } else if let (true, Some(code)) = (shown, code) {
                                out.push(western(code));
                            }
                        }
                        // A kind of group this reader need not know.
                        b'*' => groups.last_mut().unwrap().0 = false,
                        b'~' if shown => out.push(' '),
                        b'\\' | b'{' | b'}' if shown => out.push(c as char),
                        b'\r' | b'\n' if shown => out.push('\n'),
                        _ => {}
                    }
                    continue;
                }
                let from = at;
                while data.get(at).is_some_and(u8::is_ascii_alphabetic) {
                    at += 1;
                }
                let word = &data[from..at];
                let from = at;
                while data
                    .get(at)
                    .is_some_and(|&b| b.is_ascii_digit() || b == b'-' && at == from)
                {
                    at += 1;
                }
                let number: Option<i64> = std::str::from_utf8(&data[from..at])
                    .ok()
                    .and_then(|n| n.parse().ok());
                if data.get(at) == Some(&b' ') {
                    at += 1;
                }
                match word {
                    b"fonttbl" | b"colortbl" | b"stylesheet" | b"info" | b"pict" | b"object" => {
                        groups.last_mut().unwrap().0 = false
                    }
                    b"uc" => {
                        groups.last_mut().unwrap().1 = number.unwrap_or(1).clamp(0, 8) as usize
                    }
                    b"bin" => at = at.saturating_add(number.unwrap_or(0).max(0) as usize),
                    b"u" => {
                        let code = number.unwrap_or(0).rem_euclid(65536) as u32;
                        if shown {
                            // What does not fit in 16 bits comes in two halves.
                            if (0xdc00..0xe000).contains(&code) && half != 0 {
                                let whole = 0x10000 + ((half - 0xd800) << 10) + (code - 0xdc00);
                                out.push(char::from_u32(whole).unwrap_or('\u{fffd}'));
                            } else if !(0xd800..0xdc00).contains(&code) {
                                out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                            }
                            half = if (0xd800..0xdc00).contains(&code) {
                                code
                            } else {
                                0
                            };
                        }
                        skip = follow;
                    }
                    _ if !shown => {}
                    b"par" | b"line" | b"row" | b"sect" | b"page" => out.push('\n'),
                    b"tab" | b"cell" => out.push('\t'),
                    b"emdash" => out.push('—'),
                    b"endash" => out.push('–'),
                    b"bullet" => out.push('•'),
                    b"lquote" => out.push('‘'),
                    b"rquote" => out.push('’'),
                    b"ldblquote" => out.push('“'),
                    b"rdblquote" => out.push('”'),
                    _ => {}
                }
            }
            _ if skip > 0 => skip -= 1,
            c if shown => out.push(western(c)),
            _ => {}
        }
    }
    out
}

// ---- Web pages, for books and mail ----

pub(crate) fn html(source: &str) -> String {
    let mut out = String::new();
    let mut rest = source;
    while let Some(open) = rest.find('<') {
        plain(&rest[..open], &mut out);
        rest = &rest[open + 1..];
        let Some(end) = rest.find('>') else {
            return out;
        };
        let tag: String = rest[..end]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '/')
            .collect::<String>()
            .to_ascii_lowercase();
        rest = &rest[end + 1..];
        match tag.as_str() {
            "script" | "style" | "head" => {
                let close = format!("</{tag}");
                let lower = rest.as_bytes();
                let found = lower
                    .windows(close.len())
                    .position(|w| w.eq_ignore_ascii_case(close.as_bytes()));
                rest = found.map_or("", |at| &rest[at..]);
            }
            "br" | "br/" | "/p" | "/div" | "/li" | "/tr" | "/h1" | "/h2" | "/h3" | "/h4"
            | "/h5" | "/h6" | "/blockquote" => {
                out.truncate(out.trim_end_matches([' ', '\t']).len());
                if !out.ends_with("\n\n") {
                    out.push('\n');
                }
                if (tag.starts_with("/h") || tag == "/p") && !out.ends_with("\n\n") {
                    out.push('\n');
                }
            }
            "li" => out.push_str("• "),
            "/td" | "/th" => out.push('\t'),
            _ => {}
        }
        if out.len() > max_text() {
            return out;
        }
    }
    plain(rest, &mut out);
    out
}

/// Text between tags: runs of space count as one, and entities are undone.
fn plain(text: &str, out: &mut String) {
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '&' {
            let end = rest.bytes().take(12).position(|b| b == b';');
            let known = end.and_then(|e| {
                let name = &rest[1..e];
                Some(match name {
                    "amp" => '&',
                    "lt" => '<',
                    "gt" => '>',
                    "quot" => '"',
                    "apos" => '\'',
                    "nbsp" => ' ',
                    "mdash" => '—',
                    "ndash" => '–',
                    "hellip" => '…',
                    "lsquo" => '‘',
                    "rsquo" => '’',
                    "ldquo" => '“',
                    "rdquo" => '”',
                    "copy" => '©',
                    _ => {
                        let n = name.strip_prefix('#')?;
                        let code = match n.strip_prefix(['x', 'X']) {
                            Some(h) => u32::from_str_radix(h, 16).ok()?,
                            None => n.parse().ok()?,
                        };
                        char::from_u32(code)?
                    }
                })
            });
            if let (Some(c), Some(e)) = (known, end) {
                out.push(c);
                rest = &rest[e + 1..];
                continue;
            }
        }
        rest = &rest[c.len_utf8()..];
        if c.is_whitespace() {
            if !out.is_empty() && !out.ends_with([' ', '\n', '\t']) {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
    }
}

// ---- Books ----

fn epub(path: &Path) -> io::Result<String> {
    let mut archive = zip::ZipArchive::new(BufReader::new(File::open(path)?))?;
    let package = archive
        .file_names()
        .filter_map(Result::ok)
        .find(|n| n.ends_with(".opf"))
        .ok_or_else(|| bad("not a book this can read"))?
        .into_owned();
    let folder = package
        .rfind('/')
        .map_or("", |i| &package[..=i])
        .to_string();
    let xml = entry(&mut archive, &package, MAX_FILE)?;
    // The chapters by number, then the order to read them in.
    let mut reader = quick_xml::Reader::from_reader(&xml[..]);
    let mut buffer = Vec::new();
    let mut files = HashMap::new();
    let mut order = Vec::new();
    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Start(e) | Event::Empty(e)) => {
                let get = |name: &[u8]| {
                    e.attributes()
                        .flatten()
                        .find(|a| a.key.as_ref() == name)
                        .map(|a| String::from_utf8_lossy(&a.value).into_owned())
                };
                match e.local_name().as_ref() {
                    b"item" => {
                        if let (Some(id), Some(href)) = (get(b"id"), get(b"href")) {
                            files.insert(id, href.replace("%20", " "));
                        }
                    }
                    b"itemref" => order.extend(get(b"idref")),
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buffer.clear();
    }
    let mut out = String::new();
    for file in order.iter().filter_map(|id| files.get(id)) {
        let Ok(page) = entry(&mut archive, &format!("{folder}{file}"), MAX_FILE) else {
            continue;
        };
        out.push_str(html(&String::from_utf8_lossy(&page)).trim());
        out.push_str("\n\n");
        if out.len() > max_text() {
            out.push_str("… cut off here.");
            break;
        }
    }
    if out.trim().is_empty() {
        return Err(bad("no words found"));
    }
    Ok(out)
}

// ---- Mail ----

fn quoted(text: &[u8], header: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(&b) = text.get(at) {
        at += 1;
        if b == b'_' && header {
            out.push(b' ');
        } else if b != b'=' {
            out.push(b);
        } else if text[at..].starts_with(b"\r\n") {
            at += 2;
        } else if text[at..].starts_with(b"\n") {
            at += 1;
        } else {
            let hex = text
                .get(at..at + 2)
                .and_then(|h| std::str::from_utf8(h).ok());
            match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                Some(v) => {
                    out.push(v);
                    at += 2;
                }
                None => out.push(b'='),
            }
        }
    }
    out
}

fn letters(data: &[u8]) -> String {
    match std::str::from_utf8(data) {
        Ok(t) => t.to_string(),
        Err(_) => data.iter().map(|&b| western(b)).collect(),
    }
}

/// Undoes `=?utf-8?B?...?=` in a header.
fn header(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(at) = rest.find("=?") {
        let mut parts = rest[at + 2..].splitn(4, '?');
        let (_, kind, text, after) = (parts.next(), parts.next(), parts.next(), parts.next());
        let (Some(kind), Some(text), Some(after)) =
            (kind, text, after.and_then(|a| a.strip_prefix('=')))
        else {
            break;
        };
        // Space between two encoded words does not count.
        if !rest[..at].trim().is_empty() || out.is_empty() {
            out.push_str(&rest[..at]);
        }
        let data = if kind.eq_ignore_ascii_case("b") {
            base64(text.as_bytes())
        } else {
            quoted(text.as_bytes(), true)
        };
        out.push_str(&letters(&data));
        rest = after;
    }
    out.push_str(rest);
    out
}

struct Part<'a> {
    headers: Vec<(String, String)>,
    body: &'a [u8],
}

impl<'a> Part<'a> {
    fn new(data: &'a [u8]) -> Part<'a> {
        let end = memchr::memmem::find(data, b"\r\n\r\n")
            .map(|i| (i, i + 4))
            .into_iter()
            .chain(memchr::memmem::find(data, b"\n\n").map(|i| (i, i + 2)))
            .min()
            .unwrap_or((data.len(), data.len()));
        let mut headers: Vec<(String, String)> = Vec::new();
        for line in letters(&data[..end.0]).lines() {
            if line.starts_with([' ', '\t']) {
                if let Some(last) = headers.last_mut() {
                    last.1.push(' ');
                    last.1.push_str(line.trim());
                }
            } else if let Some((name, value)) = line.split_once(':') {
                headers.push((name.to_ascii_lowercase(), value.trim().to_string()));
            }
        }
        Part {
            headers,
            body: &data[end.1..],
        }
    }

    fn get(&self, name: &str) -> &str {
        self.headers
            .iter()
            .find(|h| h.0 == name)
            .map_or("", |h| &h.1)
    }

    /// `boundary` in `multipart/mixed; boundary="x"`.
    fn setting(&self, field: &str, name: &str) -> Option<String> {
        let value = self.get(field);
        let at = value.to_ascii_lowercase().find(&format!("{name}="))?;
        let rest = value.get(at + name.len() + 1..)?;
        Some(match rest.strip_prefix('"') {
            Some(r) => r.split('"').next()?.to_string(),
            None => rest.split([';', ' ']).next()?.to_string(),
        })
    }

    fn write(&self, depth: u32, out: &mut String, attached: &mut Vec<String>) {
        let kind = self.get("content-type").to_ascii_lowercase();
        let name = self
            .setting("content-disposition", "filename")
            .or_else(|| self.setting("content-type", "name"));
        if let Some(name) = name {
            attached.push(header(&name));
            return;
        }
        if kind.starts_with("multipart/") && depth < 16 {
            let Some(boundary) = self.setting("content-type", "boundary") else {
                return;
            };
            let mark = format!("--{boundary}");
            let marks: Vec<usize> = memchr::memmem::find_iter(self.body, mark.as_bytes())
                .take(1000)
                .collect();
            let mut parts: Vec<Part> = marks
                .windows(2)
                .map(|w| {
                    let inner = &self.body[w[0] + mark.len()..w[1]];
                    let start = inner.iter().position(|&b| b == b'\n').map_or(0, |i| i + 1);
                    Part::new(&inner[start..])
                })
                .collect();
            // The same words twice, as plain text and as a web page.
            if kind.starts_with("multipart/alternative") {
                let plain = parts
                    .iter()
                    .position(|p| p.get("content-type").starts_with("text/plain"));
                if let Some(i) = plain {
                    parts = vec![parts.swap_remove(i)];
                }
            }
            for part in parts {
                part.write(depth + 1, out, attached);
            }
            return;
        }
        if !(kind.is_empty() || kind.starts_with("text/")) || out.len() > max_text() {
            return;
        }
        let encoding = self.get("content-transfer-encoding").to_ascii_lowercase();
        let body = match encoding.as_str() {
            "base64" => base64(self.body),
            "quoted-printable" => quoted(self.body, false),
            _ => self.body.to_vec(),
        };
        let text = letters(&body);
        if kind.starts_with("text/html") {
            out.push_str(html(&text).trim());
        } else {
            out.push_str(text.trim());
        }
        out.push_str("\n\n");
    }
}

fn email(data: &[u8]) -> String {
    let message = Part::new(data);
    let mut out = String::new();
    for name in ["From", "To", "Cc", "Date", "Subject"] {
        let value = message.get(&name.to_ascii_lowercase());
        if !value.is_empty() {
            let _ = writeln!(out, "{name}: {}", header(value));
        }
    }
    out.push('\n');
    let mut attached = Vec::new();
    message.write(0, &mut out, &mut attached);
    if !attached.is_empty() {
        let _ = writeln!(out, "Attached: {}", attached.join(", "));
    }
    out
}

// ---- SQLite ----

const MAX_ROWS: usize = 50;

struct Database {
    file: File,
    page: usize,
    /// Bytes of each page kept free for extensions.
    spare: usize,
}

fn varint(data: &[u8], at: &mut usize) -> Option<i64> {
    let mut value = 0u64;
    for i in 0..9 {
        let b = *data.get(*at)?;
        *at += 1;
        if i == 8 {
            return Some((value << 8 | u64::from(b)) as i64);
        }
        value = value << 7 | u64::from(b & 0x7f);
        if b & 0x80 == 0 {
            break;
        }
    }
    Some(value as i64)
}

impl Database {
    fn load(&mut self, number: u32) -> Option<Vec<u8>> {
        let at = u64::from(number.checked_sub(1)?) * self.page as u64;
        self.file.seek(SeekFrom::Start(at)).ok()?;
        let mut data = vec![0; self.page];
        self.file.read_exact(&mut data).ok()?;
        Some(data)
    }

    /// The first rows of the table whose tree starts at `root`.
    fn rows(&mut self, root: u32, limit: usize) -> Vec<Vec<String>> {
        let mut out = Vec::new();
        let mut waiting = vec![root];
        let mut read = 0;
        while let Some(number) = waiting.pop() {
            read += 1;
            if out.len() >= limit || read > 1000 {
                break;
            }
            let Some(page) = self.load(number) else {
                continue;
            };
            // The file's own header comes first on the first page.
            let head = if number == 1 { 100 } else { 0 };
            let two = |at: usize| {
                page.get(at..at + 2)
                    .map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])))
            };
            let four = |at: usize| {
                page.get(at..at + 4)
                    .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
            };
            let count = two(head + 3).unwrap_or(0);
            match page[head] {
                5 => {
                    let mut children: Vec<u32> = (0..count)
                        .filter_map(|i| four(two(head + 12 + i * 2)?))
                        .collect();
                    children.extend(four(head + 8));
                    // Popped from the end, so the first goes last.
                    children.reverse();
                    waiting.extend(children);
                }
                13 => {
                    for i in 0..count {
                        if out.len() >= limit {
                            break;
                        }
                        let row = two(head + 8 + i * 2).and_then(|at| self.row(&page, at));
                        out.extend(row);
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn row(&mut self, page: &[u8], mut at: usize) -> Option<Vec<String>> {
        let size = usize::try_from(varint(page, &mut at)?).ok()?;
        let id = varint(page, &mut at)?;
        // Long rows keep only their start here, and continue on other pages.
        let usable = self.page - self.spare;
        let most = usable - 35;
        let mut data;
        if size <= most {
            data = page.get(at..at + size)?.to_vec();
        } else {
            let least = (usable - 12) * 32 / 255 - 23;
            let fit = least + (size - least) % (usable - 4);
            let here = if fit <= most { fit } else { least };
            data = page.get(at..at + here)?.to_vec();
            let mut next = page.get(at + here..at + here + 4)?.to_vec();
            while data.len() < size && data.len() < 256 * 1024 {
                let number = u32::from_be_bytes(next[..4].try_into().ok()?);
                let Some(more) = self.load(number) else { break };
                next = more[..4].to_vec();
                let wanted = (size - data.len()).min(usable - 4);
                data.extend_from_slice(&more[4..4 + wanted]);
            }
        }
        let mut kinds = 0;
        let end = usize::try_from(varint(&data, &mut kinds)?).ok()?;
        let mut value = end;
        let mut out = Vec::new();
        while kinds < end && out.len() < 2000 {
            let kind = varint(&data, &mut kinds)?;
            let size = match kind {
                0 | 8 | 9 => 0,
                1..=4 => kind as usize,
                5 => 6,
                6 | 7 => 8,
                12.. => ((kind - 12) / 2) as usize,
                _ => return None,
            };
            let bytes = data.get(value..value.checked_add(size)?);
            value += size;
            let Some(bytes) = bytes else {
                out.push("…".to_string());
                break;
            };
            out.push(match kind {
                // A whole-number key is kept as the row's own number.
                0 if out.is_empty() => format!("({id})"),
                0 => String::new(),
                8 => "0".to_string(),
                9 => "1".to_string(),
                7 => f64::from_be_bytes(bytes.try_into().ok()?).to_string(),
                1..=6 => {
                    let negative = bytes[0] & 0x80 != 0;
                    let first = if negative { -1i64 } else { 0 };
                    bytes
                        .iter()
                        .fold(first, |n, &b| n << 8 | i64::from(b))
                        .to_string()
                }
                k if k % 2 == 0 => format!("[{size} bytes]"),
                _ => String::from_utf8_lossy(bytes).into_owned(),
            });
        }
        Some(out)
    }
}

fn sqlite(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut head = [0; 100];
    file.read_exact(&mut head)?;
    if !head.starts_with(b"SQLite format 3\0") {
        return Err(bad("not an SQLite database"));
    }
    let page = match u16::from_be_bytes([head[16], head[17]]) {
        1 => 65536,
        n => usize::from(n),
    };
    let spare = usize::from(head[20]);
    if page < 512 || page - spare < 480 {
        return Err(bad("the database is damaged"));
    }
    let wide = head[59] > 1;
    let mut database = Database { file, page, spare };
    let schema = database.rows(1, 2000);
    let tables: Vec<_> = schema
        .iter()
        .filter(|r| r.len() >= 5 && r[0] == "table" && !r[1].starts_with("sqlite_"))
        .collect();
    let mut out = format!("SQLite database, {} tables\n\n", tables.len());
    if wide {
        out.push_str("Its text is in UTF-16, which cannot be shown.\n");
    }
    for table in tables {
        let _ = writeln!(out, "── {} ──\n{}\n", table[1], table[4]);
        let Ok(root) = table[3].parse() else { continue };
        let rows = database.rows(root, MAX_ROWS + 1);
        for row in rows.iter().take(MAX_ROWS) {
            let cells: Vec<String> = row
                .iter()
                .map(|c| {
                    let short: String = c.chars().take(200).collect();
                    short.replace(['\n', '\r', '\t'], " ")
                })
                .collect();
            let _ = writeln!(out, "{}", cells.join("\t"));
        }
        if rows.len() > MAX_ROWS {
            let _ = writeln!(out, "… the first {MAX_ROWS} rows shown.");
        }
        out.push('\n');
        if out.len() > max_text() {
            break;
        }
    }
    Ok(out)
}
