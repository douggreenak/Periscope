//! Lists what is inside archives and disk images, without unpacking them.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use crate::text::{listing, max_text, tar, MAX_ENTRIES};

type Row = (String, Option<u64>);

fn bad(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

/// The listing of `path`, or `None` if its format is not an archive.
pub(crate) fn list(path: &Path, format: &str) -> Option<io::Result<String>> {
    Some(match format {
        "7z" | "cb7" => seven(path),
        "rar" | "cbr" => rar(path, &mut Vec::new()),
        "iso" => iso(path),
        "cab" => cab(path),
        "deb" | "ar" => ar(path),
        "cpio" => File::open(path).and_then(|f| cpio(BufReader::new(f), "CPIO archive")),
        "rpm" => rpm(path),
        "tar" | "cbt" => File::open(path).and_then(|f| tar(BufReader::new(f))),
        "tgz" | "gz" | "bz2" | "xz" | "zst" => compressed(path),
        _ => return None,
    })
}

/// Undoes whichever compression the first bytes show.
pub(crate) fn unpack<'a>(mut reader: impl Read + 'a) -> io::Result<Box<dyn Read + 'a>> {
    let mut head = [0; 6];
    let mut got = 0;
    while got < head.len() {
        match reader.read(&mut head[got..])? {
            0 => break,
            n => got += n,
        }
    }
    let whole = io::Cursor::new(head[..got].to_vec()).chain(reader);
    Ok(match head {
        [0x1f, 0x8b, ..] => Box::new(flate2::read::MultiGzDecoder::new(whole)),
        [b'B', b'Z', b'h', ..] => Box::new(bzip2::read::MultiBzDecoder::new(whole)),
        // The limit is in kilobytes, and covers every ordinary setting.
        [0xfd, b'7', b'z', b'X', b'Z', 0] => {
            Box::new(lzma_rust2::XzReader::new_mem_limit(whole, true, 256 * 1024))
        }
        [0x28, 0xb5, 0x2f, 0xfd, ..] => {
            Box::new(ruzstd::decoding::StreamingDecoder::new(whole).map_err(io::Error::other)?)
        }
        _ => Box::new(whole),
    })
}

/// One compressed file: its list if that is a tar, otherwise its contents.
fn compressed(path: &Path) -> io::Result<String> {
    let mut start = Vec::new();
    unpack(BufReader::new(File::open(path)?))?
        .take(max_text() as u64)
        .read_to_end(&mut start)?;
    if start.get(257..262) == Some(b"ustar") {
        return tar(unpack(BufReader::new(File::open(path)?))?);
    }
    let cut = start.len() == max_text();
    Ok(crate::text::show(&start, cut))
}

fn seven(path: &Path) -> io::Result<String> {
    let archive = match sevenz_rust2::Archive::open(path) {
        Err(
            sevenz_rust2::Error::PasswordRequired
            | sevenz_rust2::Error::UnsupportedCompressionMethod(_),
        ) => return Ok("7z archive\n\nThe names inside are encrypted.".to_string()),
        other => other.map_err(io::Error::other)?,
    };
    let rows: Vec<Row> = archive
        .files
        .iter()
        .map(|f| (f.name().to_string(), (!f.is_directory()).then(|| f.size())))
        .collect();
    Ok(listing(format!("7z archive, {} entries", rows.len()), rows))
}

fn cab(path: &Path) -> io::Result<String> {
    let cabinet = cab::Cabinet::new(BufReader::new(File::open(path)?))?;
    let rows: Vec<Row> = cabinet
        .folder_entries()
        .flat_map(|f| f.file_entries())
        .map(|f| {
            (
                f.name().replace('\\', "/"),
                Some(f.uncompressed_size().into()),
            )
        })
        .collect();
    Ok(listing(format!("Cabinet, {} files", rows.len()), rows))
}

// ---- RAR ----

/// A number in RAR 5's form: seven bits to a byte, lowest first.
fn vint(data: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let (&b, rest) = data.split_first()?;
        *data = rest;
        value |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// A file kept unpacked: its name, where it starts and its size.
type Place = (String, u64, u64);

/// The files in a RAR archive that were stored without packing, as pictures
/// often are.
pub(crate) fn rar_places(path: &Path) -> Vec<Place> {
    let mut places = Vec::new();
    let _ = rar(path, &mut places);
    places
}

fn rar(path: &Path, places: &mut Vec<Place>) -> io::Result<String> {
    let mut file = BufReader::new(File::open(path)?);
    let mut magic = [0; 8];
    file.read_exact(&mut magic)?;
    let mut rows = Vec::new();
    let mut hidden = false;
    if magic[6] == 1 {
        while let Some(more) = rar5(&mut file, &mut rows, &mut hidden, places) {
            if !more || rows.len() > MAX_ENTRIES {
                break;
            }
        }
    } else {
        file.seek(SeekFrom::Start(7))?;
        while let Some(more) = rar4(&mut file, &mut rows, &mut hidden, places) {
            if !more || rows.len() > MAX_ENTRIES {
                break;
            }
        }
    }
    if hidden && rows.is_empty() {
        return Ok("RAR archive\n\nThe names inside are encrypted.".to_string());
    }
    Ok(listing(
        format!("RAR archive, {} entries", rows.len()),
        rows,
    ))
}

/// Reads one block; `Some(false)` at the end.
fn rar5(
    file: &mut (impl Read + Seek),
    rows: &mut Vec<Row>,
    hidden: &mut bool,
    places: &mut Vec<Place>,
) -> Option<bool> {
    // A checksum, then the size of what follows, itself of variable length.
    let mut start = [0; 4];
    file.read_exact(&mut start).ok()?;
    let mut size = 0u64;
    for shift in [0, 7, 14] {
        let mut b = [0];
        file.read_exact(&mut b).ok()?;
        size |= u64::from(b[0] & 0x7f) << shift;
        if b[0] & 0x80 == 0 {
            break;
        }
    }
    let mut header = vec![0; size as usize];
    file.read_exact(&mut header).ok()?;
    let mut h = &header[..];
    let kind = vint(&mut h)?;
    let flags = vint(&mut h)?;
    if flags & 1 != 0 {
        vint(&mut h)?;
    }
    let data = if flags & 2 != 0 { vint(&mut h)? } else { 0 };
    match kind {
        2 => {
            let about = vint(&mut h)?;
            let size = vint(&mut h)?;
            vint(&mut h)?;
            // The time and the checksum are there only if marked.
            let skip = if about & 2 != 0 { 4 } else { 0 } + if about & 4 != 0 { 4 } else { 0 };
            h = h.get(skip..)?;
            let packing = vint(&mut h)?;
            vint(&mut h)?;
            let length = vint(&mut h)? as usize;
            let name = String::from_utf8_lossy(h.get(..length)?).into_owned();
            if packing >> 7 & 7 == 0 && data == size {
                places.push((name.clone(), file.stream_position().ok()?, size));
            }
            rows.push((name, (about & 1 == 0).then_some(size)));
        }
        4 => {
            *hidden = true;
            return Some(false);
        }
        5 => return Some(false),
        _ => {}
    }
    file.seek(SeekFrom::Current(i64::try_from(data).ok()?))
        .ok()?;
    Some(true)
}

fn rar4(
    file: &mut (impl Read + Seek),
    rows: &mut Vec<Row>,
    hidden: &mut bool,
    places: &mut Vec<Place>,
) -> Option<bool> {
    let mut start = [0; 7];
    file.read_exact(&mut start).ok()?;
    let kind = start[2];
    let flags = u16::from_le_bytes([start[3], start[4]]);
    let size = usize::from(u16::from_le_bytes([start[5], start[6]]));
    let mut header = vec![0; size.checked_sub(7)?];
    file.read_exact(&mut header).ok()?;
    let long = |at: usize| {
        let b = header.get(at..at + 4)?;
        Some(u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])))
    };
    let mut data = if flags & 0x8000 != 0 { long(0)? } else { 0 };
    match kind {
        0x73 if flags & 0x80 != 0 => {
            *hidden = true;
            return Some(false);
        }
        0x74 => {
            let mut size = long(4)?;
            let length = usize::from(u16::from_le_bytes([*header.get(19)?, *header.get(20)?]));
            let mut at = 25;
            if flags & 0x100 != 0 {
                data |= long(at)? << 32;
                size |= long(at + 4)? << 32;
                at += 8;
            }
            let name = header.get(at..at + length)?;
            // An encoded Unicode name may follow the plain one.
            let name = name.split(|&b| b == 0).next().unwrap_or(name);
            let name = String::from_utf8_lossy(name).replace('\\', "/");
            // The method is a letter from '0', which is none; bit 2 is a password.
            if header.get(18) == Some(&0x30) && data == size && flags & 4 == 0 {
                places.push((name.clone(), file.stream_position().ok()?, size));
            }
            rows.push((name, (flags & 0xe0 != 0xe0).then_some(size)));
        }
        0x7b => return Some(false),
        _ => {}
    }
    file.seek(SeekFrom::Current(i64::try_from(data).ok()?))
        .ok()?;
    Some(true)
}

// ---- Disc images ----

const SECTOR: u64 = 2048;

fn iso(path: &Path) -> io::Result<String> {
    let mut file = BufReader::new(File::open(path)?);
    let mut sector = [0; SECTOR as usize];
    // The first volume that will do, or better the one with long names.
    let mut root = None;
    let mut wide = false;
    let mut label = String::new();
    for i in 16..48 {
        file.seek(SeekFrom::Start(i * SECTOR))?;
        file.read_exact(&mut sector)?;
        if &sector[1..6] != b"CD001" {
            break;
        }
        let joliet = sector[0] == 2 && sector[88..90] == *b"%/";
        if sector[0] == 1 || joliet {
            let long = |at: usize| u32::from_le_bytes(sector[at..at + 4].try_into().unwrap());
            root = Some((long(158), long(166)));
            wide = joliet;
        }
        if sector[0] == 1 {
            label = String::from_utf8_lossy(&sector[40..72]).trim().to_string();
        }
        if sector[0] == 255 {
            break;
        }
    }
    let root = root.ok_or_else(|| bad("not a disc image this can list"))?;
    let mut rows = Vec::new();
    let mut waiting = vec![(String::new(), root)];
    let mut seen = std::collections::HashSet::new();
    while let Some((folder, (at, size))) = waiting.pop() {
        if !seen.insert(at) || rows.len() > MAX_ENTRIES {
            continue;
        }
        let mut data = Vec::new();
        file.seek(SeekFrom::Start(u64::from(at) * SECTOR))?;
        (&mut file)
            .take(u64::from(size).min(16 * 1024 * 1024))
            .read_to_end(&mut data)?;
        // Records do not cross from one sector to the next.
        for block in data.chunks(SECTOR as usize) {
            let mut rest = block;
            while let Some(&length) = rest.first().filter(|&&n| n >= 34) {
                let Some(record) = rest.get(..usize::from(length)) else {
                    break;
                };
                rest = &rest[usize::from(length)..];
                let long = |at: usize| u32::from_le_bytes(record[at..at + 4].try_into().unwrap());
                let Some(name) = record.get(33..33 + usize::from(record[32])) else {
                    break;
                };
                // The folder itself, and the one above.
                if matches!(name, [0] | [1]) {
                    continue;
                }
                let name = if wide {
                    let units: Vec<u16> = name
                        .chunks_exact(2)
                        .map(|c| u16::from_be_bytes([c[0], c[1]]))
                        .collect();
                    String::from_utf16_lossy(&units)
                } else {
                    String::from_utf8_lossy(name).into_owned()
                };
                let name = name.split(';').next().unwrap_or_default();
                let full = format!("{folder}{name}");
                if record[25] & 2 != 0 {
                    rows.push((format!("{full}/"), None));
                    waiting.push((format!("{full}/"), (long(2), long(10))));
                } else {
                    rows.push((full, Some(u64::from(long(10)))));
                }
            }
        }
    }
    rows.sort_by(|a, b| crate::folder::natural_cmp(&a.0, &b.0));
    let title = format!("Disc image “{label}”, {} entries", rows.len());
    Ok(listing(title, rows))
}

// ---- Unix packages ----

/// An `ar` archive; for a Debian package, also the files it installs.
fn ar(path: &Path) -> io::Result<String> {
    let mut file = BufReader::new(File::open(path)?);
    let mut magic = [0; 8];
    file.read_exact(&mut magic)?;
    if &magic != b"!<arch>\n" {
        return Err(bad("not an ar archive"));
    }
    let mut rows: Vec<Row> = Vec::new();
    let mut installs = String::new();
    let mut head = [0; 60];
    while rows.len() <= MAX_ENTRIES && file.read_exact(&mut head).is_ok() {
        let name = String::from_utf8_lossy(&head[..16])
            .trim()
            .trim_end_matches('/')
            .to_string();
        let size: u64 = String::from_utf8_lossy(&head[48..58])
            .trim()
            .parse()
            .map_err(|_| bad("the archive is damaged"))?;
        let at = file.stream_position()?;
        if name.starts_with("data.tar") {
            installs = unpack((&mut file).take(size))
                .and_then(tar)
                .unwrap_or_default();
        }
        rows.push((name, Some(size)));
        // Members start on even offsets.
        let next = at
            .checked_add(size)
            .and_then(|n| n.checked_add(size % 2))
            .ok_or_else(|| bad("the archive is damaged"))?;
        file.seek(SeekFrom::Start(next))?;
    }
    let mut out = listing(format!("Archive, {} members", rows.len()), rows);
    if !installs.is_empty() {
        out.push_str("\nInstalls:\n");
        out.push_str(&installs);
    }
    Ok(out)
}

fn cpio(mut reader: impl Read, title: &str) -> io::Result<String> {
    let mut rows: Vec<Row> = Vec::new();
    let started = std::time::Instant::now();
    let mut head = [0; 110];
    while rows.len() <= MAX_ENTRIES && started.elapsed().as_secs() < 3 {
        if reader.read_exact(&mut head).is_err() {
            break;
        }
        if !head.starts_with(b"07070") {
            return Err(bad("not a CPIO archive this can list"));
        }
        let field = |i: usize| {
            std::str::from_utf8(&head[6 + i * 8..14 + i * 8])
                .ok()
                .and_then(|t| u64::from_str_radix(t, 16).ok())
                .ok_or_else(|| bad("the archive is damaged"))
        };
        let (mode, size, length) = (field(1)?, field(6)?, field(11)?);
        let mut name = Vec::new();
        (&mut reader).take(length).read_to_end(&mut name)?;
        while name.last() == Some(&0) {
            name.pop();
        }
        if name == b"TRAILER!!!" {
            break;
        }
        // Both the name and the contents are padded to four bytes.
        let skip = (4 - (110 + length) % 4) % 4 + size + (4 - size % 4) % 4;
        io::copy(&mut (&mut reader).take(skip), &mut io::sink())?;
        let folder = mode & 0o170000 == 0o040000;
        rows.push((
            String::from_utf8_lossy(&name).into_owned(),
            (!folder).then_some(size),
        ));
    }
    Ok(listing(format!("{title}, {} entries", rows.len()), rows))
}

fn rpm(path: &Path) -> io::Result<String> {
    let mut file = BufReader::new(File::open(path)?);
    // After a fixed lead come two headers, the first padded to eight bytes.
    let mut at = 96u64;
    for padded in [true, false] {
        file.seek(SeekFrom::Start(at))?;
        let mut head = [0; 16];
        file.read_exact(&mut head)?;
        if head[..3] != [0x8e, 0xad, 0xe8] {
            return Err(bad("the package is damaged"));
        }
        let long = |i: usize| u64::from(u32::from_be_bytes(head[i..i + 4].try_into().unwrap()));
        at += 16 + long(8) * 16 + long(12);
        if padded {
            at = at.next_multiple_of(8);
        }
    }
    file.seek(SeekFrom::Start(at))?;
    cpio(unpack(file)?, "RPM package")
}
