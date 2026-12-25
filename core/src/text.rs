//! What is shown for files that are not pictures or media: text as it is, the
//! contents of archives, office documents and folders, and the bytes of the rest.

use std::fmt::Write;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek};
use std::path::Path;

use quick_xml::events::Event;

use crate::folder::natural_cmp;

/// Text views slow to a crawl beyond this.
const SHOWN: usize = 1024 * 1024;
/// For exporting, which wants all of it.
const WHOLE: usize = 256 * 1024 * 1024;

thread_local! {
    static LIMIT: std::cell::Cell<usize> = const { std::cell::Cell::new(SHOWN) };
}

/// The most text to read, on this thread, for what it is wanted for now.
pub(crate) fn max_text() -> usize {
    LIMIT.get()
}

/// All the words of a document, or why not.
pub(crate) fn whole(path: &Path) -> Result<String, String> {
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            LIMIT.set(SHOWN);
        }
    }
    let restore = Restore;
    LIMIT.set(WHOLE);
    let text = read(path).map_err(|e| format!("could not read the file: {e}"))?;
    drop(restore);
    let end = text.trim_end();
    if end.ends_with("… cut off here.") || end.ends_with(" shown.") && end.contains("\n\n… the ")
    {
        return Err("the file is too large to convert".to_string());
    }
    Ok(text)
}

/// `data` as text, if that is what it is.
pub(crate) fn plain(data: &[u8]) -> Option<String> {
    decode(data, false)
}

/// Whether a file is text through and through, going by its start.
pub(crate) fn is_plain(path: &Path) -> bool {
    let mut data = Vec::new();
    let start = File::open(path).and_then(|f| f.take(64 * 1024).read_to_end(&mut data));
    start.is_ok() && decode(&data, data.len() == 64 * 1024).is_some()
}
const MAX_HEX: usize = 32 * 1024;
pub(crate) const MAX_ENTRIES: usize = 5000;
/// Most of an office document's XML is markup, so more of it is read.
const MAX_XML: u64 = 32 * 1024 * 1024;

/// The text to show for `path`. Never fails: says what went wrong instead.
pub fn text(path: &Path) -> String {
    std::panic::catch_unwind(|| read(path))
        .unwrap_or_else(|_| Err(io::Error::other("the reader crashed")))
        .unwrap_or_else(|e| format!("This file could not be read: {e}"))
}

/// The longest line shown. Text boxes take seconds over much longer ones, or
/// draw nothing at all.
const MAX_LINE: usize = 4000;

/// Breaks up overlong lines, and indents JSON written without any lines.
fn laid_out(text: String, format: &str) -> String {
    if text.lines().all(|l| l.len() <= MAX_LINE) {
        return text;
    }
    let json = matches!(
        format,
        "json" | "geojson" | "gltf" | "ipynb" | "webmanifest" | "map"
    );
    let text = if json { indented(&text) } else { text };
    let mut out = String::with_capacity(text.len() + text.len() / 100);
    for line in text.split_inclusive('\n') {
        let mut left = line;
        while left.len() > MAX_LINE {
            let mut at = MAX_LINE;
            while !left.is_char_boundary(at) {
                at -= 1;
            }
            // At a space or comma, if there is one near.
            let near = left[..at].rfind([' ', ',', ';', '>']).map(|i| i + 1);
            let at = near.filter(|&i| i > MAX_LINE / 2).unwrap_or(at);
            out.push_str(&left[..at]);
            out.push('\n');
            left = &left[at..];
        }
        out.push_str(left);
    }
    out
}

/// JSON with each value on a line of its own. Changes only the space between
/// values, and so copes with a file that is damaged or cut short.
fn indented(json: &str) -> String {
    let mut out = String::with_capacity(json.len() * 2);
    let mut depth = 0usize;
    let (mut quoted, mut escaped) = (false, false);
    let mut chars = json.chars().peekable();
    let line = |out: &mut String, depth: usize| {
        out.push('\n');
        // Deeper than this is hardly for reading, and would grow the text without end.
        out.extend(std::iter::repeat_n("  ", depth.min(20)));
    };
    while let Some(c) = chars.next() {
        if quoted {
            out.push(c);
            quoted = escaped || c != '"';
            escaped = c == '\\' && !escaped;
            continue;
        }
        match c {
            ' ' | '\t' | '\r' | '\n' => {}
            '"' => {
                quoted = true;
                out.push(c);
            }
            '{' | '[' => {
                out.push(c);
                while chars.next_if(|c| c.is_ascii_whitespace()).is_some() {}
                // Nothing in it: closed on the same line.
                if let Some(end) = chars.next_if(|&n| n == '}' || n == ']') {
                    out.push(end);
                } else {
                    depth += 1;
                    line(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                line(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                line(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c => out.push(c),
        }
    }
    out
}

fn read(path: &Path) -> io::Result<String> {
    if path.is_dir() {
        return folder(path);
    }
    let format = crate::format::of(path);
    let listed = match format.as_str() {
        "docx" | "odt" | "odp" | "ods" | "odg" | "pptx" | "xlsx" | "xlsm" => {
            Some(office(path, &format))
        }
        "docm" | "dotx" | "dotm" => Some(office(path, "docx")),
        "pptm" | "ppsx" | "ppsm" | "potx" | "potm" => Some(office(path, "pptx")),
        "xltx" | "xltm" => Some(office(path, "xlsx")),
        f if crate::papers::EXTENSIONS.contains(&f) => crate::papers::read(path, f).map(Ok),
        f if crate::packages::EXTENSIONS.contains(&f) => crate::packages::list(path, f).map(Ok),
        f if crate::reports::EXTENSIONS.contains(&f) => crate::reports::read(path, f).map(Ok),
        _ => crate::archives::list(path, &format).or_else(|| crate::documents::read(path, &format)),
    };
    // Whatever cannot be read as what it claims to be is shown as it is.
    if let Some(Ok(listed)) = listed {
        return Ok(listed);
    }

    let file = File::open(path)?;
    let size = file.metadata()?.len();
    // Devices and pipes would never end, or never begin.
    if !file.metadata()?.is_file() {
        return Ok("Not an ordinary file.".to_string());
    }
    let shown = max_text() == SHOWN;
    let mut data = Vec::new();
    (&file).take(max_text() as u64).read_to_end(&mut data)?;
    if shown && data.starts_with(b"PK\x03\x04") {
        if let Ok(listing) = zip_listing(path) {
            return Ok(listing);
        }
    }
    let cut = size > data.len() as u64;
    Ok(match decode(&data, cut) {
        Some(mut text) => {
            if shown {
                text = laid_out(text, &format);
            }
            if cut {
                let _ = write!(
                    text,
                    "\n\n… the first {} of {} shown.",
                    bytes(max_text() as u64),
                    bytes(size)
                );
            }
            text
        }
        None if shown => hex(&data, size),
        // Bytes are something to look at, but not the words of a document.
        None => return Err(io::Error::other("no words were found in it")),
    })
}

/// XML as UTF-8, which some programs write otherwise.
pub(crate) fn utf8(data: Vec<u8>) -> Vec<u8> {
    match data.as_slice() {
        [0xff, 0xfe, ..] | [0xfe, 0xff, ..] => {
            decode(&data, false).map_or(data, String::into_bytes)
        }
        _ => data,
    }
}

/// Contents from inside something else, of which the full size is not known.
pub(crate) fn show(data: &[u8], cut: bool) -> String {
    let mut out = decode(data, cut).unwrap_or_else(|| hex(data, data.len() as u64));
    if cut {
        out.push_str("\n\n… only the start is shown.");
    }
    out
}

/// `data` as text, if that is what it is.
fn decode(data: &[u8], cut: bool) -> Option<String> {
    let utf16 = |data: &[u8], little: bool| -> Option<String> {
        let units = data.chunks_exact(2).map(|c| {
            if little {
                u16::from_le_bytes([c[0], c[1]])
            } else {
                u16::from_be_bytes([c[0], c[1]])
            }
        });
        let text: String = char::decode_utf16(units)
            .map(|c| c.unwrap_or('\u{fffd}'))
            .collect();
        // Other files may begin with the same two bytes.
        let odd = text
            .chars()
            .filter(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
            .count();
        (odd * 50 <= text.len()).then_some(text)
    };
    match data {
        [0xff, 0xfe, rest @ ..] => return utf16(rest, true),
        [0xfe, 0xff, rest @ ..] => return utf16(rest, false),
        _ => {}
    }
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    // Control characters other than tabs, line ends, form feeds and escapes.
    if data
        .iter()
        .any(|&b| b < 32 && !matches!(b, b'\t' | b'\n' | b'\r' | 12 | 27))
    {
        return None;
    }
    match std::str::from_utf8(data) {
        Ok(text) => Some(text.to_string()),
        // Cut in the middle of a character.
        Err(e) if cut && e.error_len().is_none() => {
            Some(String::from_utf8_lossy(&data[..e.valid_up_to()]).into_owned())
        }
        // An older single-byte encoding: read as Latin-1.
        Err(_) => Some(data.iter().map(|&b| b as char).collect()),
    }
}

pub(crate) fn bytes(n: u64) -> String {
    match n {
        0..1000 => format!("{n} bytes"),
        1000..1_000_000 => format!("{:.1} kB", n as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", n as f64 / 1e6),
        _ => format!("{:.2} GB", n as f64 / 1e9),
    }
}

fn hex(data: &[u8], size: u64) -> String {
    let shown = &data[..data.len().min(MAX_HEX)];
    let mut out = format!("Binary file, {}\n\n", bytes(size));
    for (row, line) in shown.chunks(16).enumerate() {
        let _ = write!(out, "{:08x}  ", row * 16);
        for i in 0..16 {
            match line.get(i) {
                Some(b) => {
                    let _ = write!(out, "{b:02x} ");
                }
                None => out.push_str("   "),
            }
            if i == 7 {
                out.push(' ');
            }
        }
        out.push(' ');
        out.extend(line.iter().map(|&b| {
            if (32..127).contains(&b) {
                b as char
            } else {
                '.'
            }
        }));
        out.push('\n');
    }
    if size > shown.len() as u64 {
        let _ = writeln!(out, "… the first {} shown.", bytes(shown.len() as u64));
    }
    out
}

/// Names and sizes, one to a line.
pub(crate) fn listing(title: String, mut rows: Vec<(String, Option<u64>)>) -> String {
    let total = rows.len();
    rows.truncate(MAX_ENTRIES);
    let mut out = format!("{title}\n\n");
    for (name, size) in rows {
        let size = size.map(bytes).unwrap_or_default();
        let _ = writeln!(out, "{size:>10}  {name}");
    }
    if total > MAX_ENTRIES {
        let _ = writeln!(out, "… and {} more.", total - MAX_ENTRIES);
    }
    out
}

fn folder(path: &Path) -> io::Result<String> {
    let mut rows: Vec<(String, Option<u64>)> = std::fs::read_dir(path)?
        .filter_map(Result::ok)
        .filter(|e| !e.file_name().as_encoded_bytes().starts_with(b"."))
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            match e.metadata() {
                Ok(m) if m.is_dir() => (format!("{name}/"), None),
                m => (name, m.ok().map(|m| m.len())),
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        a.1.is_some()
            .cmp(&b.1.is_some())
            .then_with(|| natural_cmp(&a.0, &b.0))
    });
    Ok(listing(format!("Folder, {} items", rows.len()), rows))
}

fn zip_listing(path: &Path) -> io::Result<String> {
    let mut archive = zip::ZipArchive::new(BufReader::new(File::open(path)?))?;
    let count = archive.len();
    let mut rows = Vec::new();
    for i in 0..count.min(MAX_ENTRIES) {
        // Raw: nothing is decompressed, and encrypted entries are listed too.
        let entry = archive.by_index_raw(i)?;
        let size = (!entry.is_dir()).then(|| entry.size());
        let name = entry.name().map_or_else(|_| "?".into(), |n| n.into_owned());
        rows.push((name, size));
    }
    let title = format!("Zip archive, {count} entries");
    Ok(listing(title, rows))
}

pub(crate) fn tar(reader: impl Read) -> io::Result<String> {
    let mut archive = tar::Archive::new(reader);
    let mut rows = Vec::new();
    // Reading stops here so that a huge compressed archive cannot stall.
    let started = std::time::Instant::now();
    let mut cut = false;
    for entry in archive.entries()? {
        let entry = entry?;
        let size = entry.header().entry_type().is_file().then(|| entry.size());
        rows.push((entry.path()?.to_string_lossy().into_owned(), size));
        if rows.len() >= MAX_ENTRIES || started.elapsed().as_secs() >= 3 {
            cut = true;
            break;
        }
    }
    let more = if cut { " or more" } else { "" };
    Ok(listing(
        format!("Tar archive, {}{more} entries", rows.len()),
        rows,
    ))
}

/// The words of a Word, Excel, PowerPoint or OpenDocument file.
fn office(path: &Path, ext: &str) -> io::Result<String> {
    let mut archive = zip::ZipArchive::new(BufReader::new(File::open(path)?))?;
    let mut parts: Vec<String> = archive
        .file_names()
        .filter_map(Result::ok)
        .filter(|n| {
            let in_folder =
                |f: &str| n.starts_with(f) && n.ends_with(".xml") && !n.contains("/_rels/");
            match ext {
                "docx" => *n == "word/document.xml",
                "pptx" => in_folder("ppt/slides/"),
                "xlsx" | "xlsm" => *n == "xl/sharedStrings.xml" || in_folder("xl/worksheets/"),
                _ => *n == "content.xml",
            }
        })
        .map(|n| n.into_owned())
        .collect();
    parts.sort_by(|a, b| natural_cmp(a, b));
    if parts.is_empty() {
        return Err(io::Error::other("no text"));
    }
    let mut out = String::new();
    // Excel keeps each distinct string once, and cells refer to it by number.
    let mut shared = Vec::new();
    // Headings only where there is more than one slide or sheet.
    let several = parts
        .iter()
        .filter(|n| *n != "xl/sharedStrings.xml")
        .count()
        > 1;
    for name in &parts {
        let xml = entry(&mut archive, name, MAX_XML)?;
        if name == "xl/sharedStrings.xml" {
            shared = strings(&xml);
            continue;
        }
        if several {
            let _ = writeln!(out, "── {} ──", name.rsplit('/').next().unwrap_or(name));
        }
        words(&xml, &shared, &mut out);
        out.push('\n');
        if out.len() > max_text() {
            break;
        }
    }
    if out.len() > max_text() {
        let mut end = max_text();
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
        out.push_str("\n… cut off here.");
    }
    Ok(out)
}

/// One entry of a zip, or its start.
pub(crate) fn entry<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
    limit: u64,
) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    archive.by_name(name)?.take(limit).read_to_end(&mut data)?;
    Ok(data)
}

pub(crate) fn reference(e: &quick_xml::events::BytesRef) -> Option<char> {
    if let Ok(Some(c)) = e.resolve_char_ref() {
        return Some(c);
    }
    match &**e {
        b"amp" => Some('&'),
        b"lt" => Some('<'),
        b"gt" => Some('>'),
        b"quot" => Some('"'),
        b"apos" => Some('\''),
        _ => None,
    }
}

/// The entries of an Excel string table.
fn strings(xml: &[u8]) -> Vec<String> {
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut buffer = Vec::new();
    let (mut all, mut one) = (Vec::new(), String::new());
    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Text(t)) => one.push_str(&String::from_utf8_lossy(&t)),
            Ok(Event::GeneralRef(r)) => one.extend(reference(&r)),
            Ok(Event::End(e)) if e.local_name().as_ref() == b"si" => {
                all.push(std::mem::take(&mut one))
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buffer.clear();
    }
    all
}

/// The readable text of a document part, with its paragraphs and table cells.
fn words(xml: &[u8], shared: &[String], out: &mut String) {
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut buffer = Vec::new();
    // Excel: whether the current cell holds a number into the string table.
    let mut indexed = false;
    let mut value = String::new();
    while out.len() <= max_text() {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Start(e)) if e.local_name().as_ref() == b"c" => {
                indexed = e
                    .attributes()
                    .flatten()
                    .any(|a| a.key.as_ref() == b"t" && a.value.as_ref() == b"s");
                value.clear();
            }
            Ok(Event::Text(t)) => value.push_str(&String::from_utf8_lossy(&t)),
            Ok(Event::GeneralRef(r)) => value.extend(reference(&r)),
            Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                b"tab" => value.push('\t'),
                b"br" | b"line-break" => value.push('\n'),
                b"s" => value.push(' '),
                _ => {}
            },
            Ok(Event::End(e)) => {
                match e.local_name().as_ref() {
                    b"v" if indexed => {
                        let at: Option<usize> = value.trim().parse().ok();
                        value = at.and_then(|i| shared.get(i)).cloned().unwrap_or_default();
                    }
                    // Formulas are not what the sheet shows.
                    // Nor are the places of drawings what a page says.
                    b"f" | b"posOffset" | b"pctPosHOffset" | b"pctPosVOffset" | b"align"
                    | b"pctWidth" | b"pctHeight" | b"instrText" => value.clear(),
                    b"c" | b"table-cell" => value.push('\t'),
                    b"p" | b"h" | b"row" | b"table-row" => value.push('\n'),
                    _ => {}
                }
                // Excel's values wait for the end of their cell; the rest
                // goes straight out.
                if !indexed || matches!(e.local_name().as_ref(), b"c") {
                    out.push_str(&value);
                    value.clear();
                    indexed = false;
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buffer.clear();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn overlong_lines_are_broken_up() {
        let words = "word, ".repeat(3000);
        let shown = super::laid_out(words.clone(), "txt");
        assert!(shown.lines().all(|l| l.len() <= super::MAX_LINE));
        assert_eq!(shown.replace('\n', ""), words);
        // Letters of more than one byte are never cut in two.
        let shown = super::laid_out("é".repeat(5000), "txt");
        assert_eq!(shown.replace('\n', "").chars().count(), 5000);
    }

    #[test]
    fn json_in_one_line_is_indented() {
        let json = r#"{"a":[1,{}],"b, {c":"x\\\"}"}"#;
        assert_eq!(
            super::indented(json),
            "{\n  \"a\": [\n    1,\n    {}\n  ],\n  \"b, {c\": \"x\\\\\\\"}\"\n}"
        );
        // Cut short, or closed more often than opened.
        assert_eq!(super::indented("]]{\"a"), "\n]\n]{\n  \"a");
    }
}
