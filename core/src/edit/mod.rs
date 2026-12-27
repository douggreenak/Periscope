//! Changing the words of documents and the cells of spreadsheets.
//!
//! The rule is that a file is never written out again from what was understood
//! of it. The bytes of the words or cells that changed are replaced, and
//! everything else (macros, charts, styles, parts Periscope knows nothing of)
//! is carried over as it was. What cannot be done that way is refused.

mod formula;
mod ods;
mod plain;
mod words;
mod xlsx;
mod xml;

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

pub use words::Paragraph;

const MAX_FILE: u64 = 64 * 1024 * 1024;
const MAX_PART: u64 = 32 * 1024 * 1024;
/// Plain text past this is slow to edit in a text box.
const MAX_TEXT: u64 = 2 * 1024 * 1024;
const MAX_DELIMITED: u64 = 8 * 1024 * 1024;
const BACKUPS: usize = 40;
const BACKUP_BYTES: u64 = 300 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EditKind {
    Text = 0,
    Sheet = 1,
    Paragraphs = 2,
}

/// How a cell reads after being set.
#[derive(Default)]
pub struct Value {
    pub text: String,
    pub number: bool,
}

/// The parts of a zipped office file, and what is to become of them.
struct Package {
    bytes: Vec<u8>,
    changed: HashMap<String, Option<Vec<u8>>>,
}

impl Package {
    fn archive(&self) -> Result<ZipArchive<Cursor<&[u8]>>, String> {
        ZipArchive::new(Cursor::new(&self.bytes[..]))
            .map_err(|_| "This file is damaged, or locked with a password.".to_string())
    }

    fn has(&self, name: &str) -> bool {
        self.archive()
            .is_ok_and(|a| a.file_names().flatten().any(|n| n == name))
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        if let Some(changed) = self.changed.get(name) {
            return changed.clone();
        }
        let mut archive = self.archive().ok()?;
        let entry = archive.by_name(name).ok()?;
        if entry.size() > MAX_PART {
            return None;
        }
        let mut data = Vec::new();
        entry.take(MAX_PART).read_to_end(&mut data).ok()?;
        Some(data)
    }

    fn put(&mut self, name: &str, data: Vec<u8>) {
        self.changed.insert(name.to_string(), Some(data));
    }

    fn remove(&mut self, name: &str) {
        self.changed.insert(name.to_string(), None);
    }

    /// The archive again. Parts not changed are copied still compressed.
    fn written(&self) -> Result<Vec<u8>, String> {
        let failed = |e: zip::result::ZipError| format!("The file could not be written: {e}");
        let mut archive = self.archive()?;
        let mut out = ZipWriter::new(Cursor::new(Vec::with_capacity(self.bytes.len())));
        out.set_raw_comment(archive.comment().into())
            .map_err(failed)?;
        for i in 0..archive.len() {
            let entry = archive.by_index_raw(i).map_err(failed)?;
            let name = entry.name().map_err(failed)?.to_string();
            match self.changed.get(&name) {
                None => out.raw_copy_file(entry).map_err(failed)?,
                Some(None) => {}
                Some(Some(data)) => {
                    let mut options =
                        SimpleFileOptions::default().compression_method(entry.compression());
                    if let Some(time) = entry.last_modified() {
                        options = options.last_modified_time(time);
                    }
                    drop(entry);
                    out.start_file(name, options).map_err(failed)?;
                    out.write_all(data)
                        .map_err(|e| format!("The file could not be written: {e}"))?;
                }
            }
        }
        Ok(out.finish().map_err(failed)?.into_inner())
    }

    /// That `new` holds what this does, with the changes and nothing else.
    fn check(&self, new: &[u8]) -> Result<(), String> {
        let wrong = || "The new file did not check out, so nothing was changed.".to_string();
        let mut old = self.archive()?;
        let mut new = ZipArchive::new(Cursor::new(new)).map_err(|_| wrong())?;
        let gone = self.changed.values().filter(|v| v.is_none()).count();
        if new.len() + gone != old.len() {
            return Err(wrong());
        }
        for i in 0..old.len() {
            let entry = old.by_index_raw(i).map_err(|_| wrong())?;
            let name = entry.name().map_err(|_| wrong())?.to_string();
            match self.changed.get(&name) {
                None => {
                    let other = new.by_name(&name).map_err(|_| wrong())?;
                    if other.crc32() != entry.crc32() || other.size() != entry.size() {
                        return Err(wrong());
                    }
                }
                Some(None) => {}
                Some(Some(data)) => {
                    let mut read = Vec::new();
                    new.by_name(&name)
                        .map_err(|_| wrong())?
                        .read_to_end(&mut read)
                        .map_err(|_| wrong())?;
                    if read != *data {
                        return Err(wrong());
                    }
                }
            }
        }
        Ok(())
    }
}

enum Model {
    Text {
        text: String,
        encoding: plain::Encoding,
        edited: Option<String>,
    },
    Delimited {
        text: String,
        encoding: plain::Encoding,
        tabs: bool,
        table: plain::Delimited,
        edits: BTreeMap<(usize, usize), String>,
    },
    Excel(Package, Box<xlsx::Book>),
    Calc(Package, Box<ods::Book>),
    Words {
        package: Package,
        part: &'static str,
        xml: Vec<u8>,
        flavour: words::Flavour,
        paragraphs: Vec<Paragraph>,
        edits: BTreeMap<usize, String>,
    },
}

/// A file opened for changing. Nothing reaches the disk until `save`.
pub struct Editor {
    path: PathBuf,
    /// The file as it was read, to notice if something else changes it.
    original: Vec<u8>,
    model: Model,
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

const EXCEL: [&str; 4] = ["xlsx", "xlsm", "xltx", "xltm"];
const WORD: [&str; 4] = ["docx", "docm", "dotx", "dotm"];

/// Whether to offer editing of `path`, without reading much of it.
pub fn editable(path: &Path) -> bool {
    let ext = extension(path);
    let ext = ext.as_str();
    let Ok(info) = std::fs::metadata(path) else {
        return false;
    };
    if !info.is_file() || info.len() > MAX_FILE || info.permissions().readonly() {
        return false;
    }
    // Not pictures or models, even those written in text.
    if crate::kind_of(path) != crate::MediaKind::Text {
        return false;
    }
    if EXCEL.contains(&ext) || WORD.contains(&ext) || matches!(ext, "ods" | "ots" | "odt" | "ott") {
        return true;
    }
    let most = if matches!(ext, "csv" | "tsv") {
        MAX_DELIMITED
    } else {
        MAX_TEXT
    };
    info.len() <= most && crate::text::is_plain(path)
}

/// The paragraphs of a Word or OpenDocument part, with why none may change.
fn words_model(package: Package, flavour: words::Flavour) -> Result<Model, String> {
    let part = match flavour {
        words::Flavour::Word => "word/document.xml",
        words::Flavour::Open => "content.xml",
    };
    let xml = package
        .read(part)
        .ok_or("This document is too large to edit.")?;
    let root = xml::parse(&xml)?;
    if let words::Flavour::Word = flavour {
        let settings = package.read("word/settings.xml");
        if let Some(root) = settings.and_then(|x| xml::parse(&x).ok()) {
            let enforced = root
                .child("documentProtection")
                .is_some_and(|p| matches!(p.attr("w:enforcement"), Some("1" | "true" | "on")));
            if enforced {
                return Err("This document is protected against changes.".to_string());
            }
        }
        if root.name != "w:document" {
            return Err("This document is not laid out in a way Periscope can change.".into());
        }
    }
    let paragraphs = words::paragraphs(&root, flavour);
    Ok(Model::Words {
        package,
        part,
        xml,
        flavour,
        paragraphs,
        edits: BTreeMap::new(),
    })
}

fn model(path: &Path, bytes: Vec<u8>) -> Result<Model, String> {
    let ext = extension(path);
    let ext = ext.as_str();
    let zipped =
        EXCEL.contains(&ext) || WORD.contains(&ext) || matches!(ext, "ods" | "ots" | "odt" | "ott");
    if zipped {
        let package = Package {
            bytes,
            changed: HashMap::new(),
        };
        package.archive()?;
        let signed =
            package.archive()?.file_names().flatten().any(|n| {
                n.starts_with("_xmlsignatures/") || n == "META-INF/documentsignatures.xml"
            });
        if signed {
            return Err("This file is signed, and any change would break the signature.".into());
        }
        let encrypted = package
            .read("META-INF/manifest.xml")
            .is_some_and(|m| String::from_utf8_lossy(&m).contains("encryption-data"));
        if encrypted {
            return Err("This file is locked with a password.".to_string());
        }
        return Ok(if EXCEL.contains(&ext) {
            let book = xlsx::Book::open(&package)?;
            Model::Excel(package, Box::new(book))
        } else if WORD.contains(&ext) {
            words_model(package, words::Flavour::Word)?
        } else if matches!(ext, "odt" | "ott") && package.has("content.xml") {
            words_model(package, words::Flavour::Open)?
        } else {
            let book = ods::Book::open(&package)?;
            Model::Calc(package, Box::new(book))
        });
    }
    if matches!(ext, "xls" | "xlsb" | "doc" | "ppt") {
        return Err("Periscope cannot change this older binary format.".to_string());
    }
    let delimited = matches!(ext, "csv" | "tsv");
    let most = if delimited { MAX_DELIMITED } else { MAX_TEXT };
    if bytes.len() as u64 > most {
        return Err("This file is too large to edit here.".to_string());
    }
    let (text, encoding) = plain::decode(&bytes)?;
    Ok(if delimited {
        let tabs = ext == "tsv";
        Model::Delimited {
            table: plain::fields(&text, tabs),
            text,
            encoding,
            tabs,
            edits: BTreeMap::new(),
        }
    } else {
        Model::Text {
            text,
            encoding,
            edited: None,
        }
    })
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    let failed = |e: std::io::Error| format!("The file could not be read: {e}");
    let file = File::open(path).map_err(failed)?;
    if file.metadata().map_err(failed)?.len() > MAX_FILE {
        return Err("This file is too large to edit here.".to_string());
    }
    let mut data = Vec::new();
    file.take(MAX_FILE).read_to_end(&mut data).map_err(failed)?;
    Ok(data)
}

/// Where copies from before each save are kept.
pub fn backup_folder() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let base = if cfg!(target_os = "windows") {
        var("LOCALAPPDATA")?
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Application Support")
    } else {
        var("XDG_DATA_HOME")
            .filter(|p| p.is_absolute())
            .or_else(|| Some(var("HOME")?.join(".local/share")))?
    };
    Some(base.join("Periscope").join("Backups"))
}

fn back_up(folder: &Path, path: &Path, data: &[u8]) -> std::io::Result<PathBuf> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let copy = folder.join(format!("{now} {name}"));
    let mut file = File::create(&copy)?;
    file.write_all(data)?;
    file.sync_all()?;
    // The oldest go first; the one just made always stays.
    let mut all: Vec<(String, PathBuf, u64)> = std::fs::read_dir(folder)?
        .flatten()
        .filter_map(|e| {
            let size = e.metadata().ok()?.len();
            Some((e.file_name().to_string_lossy().into_owned(), e.path(), size))
        })
        .collect();
    all.sort_by(|a, b| b.0.cmp(&a.0));
    let mut bytes = 0;
    for (i, (_, old, size)) in all.iter().enumerate() {
        bytes += size;
        if i > 0 && (i >= BACKUPS || bytes > BACKUP_BYTES) {
            let _ = std::fs::remove_file(old);
        }
    }
    Ok(copy)
}

/// Puts `data` in place of `path` in one step, so that there is never half a
/// file. The copy it starts from carries the permissions and the tags.
fn replace(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let folder = path.parent().ok_or(std::io::ErrorKind::NotFound)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let temporary = folder.join(format!(".{name}.{}-{now}.part", std::process::id()));
    let result = (|| {
        std::fs::copy(path, &temporary)?;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&temporary)?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

impl Editor {
    /// Opens `path` for changing, or says why it cannot be.
    pub fn open(path: &Path) -> Result<Editor, String> {
        std::panic::catch_unwind(|| Self::read(path))
            .unwrap_or_else(|_| Err("This file could not be read.".to_string()))
    }

    fn read(path: &Path) -> Result<Editor, String> {
        // A link is followed, so that the file it points to is what changes.
        let path = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
        let info = std::fs::metadata(&path).map_err(|e| e.to_string())?;
        if !info.is_file() {
            return Err("Only files can be edited.".to_string());
        }
        if info.permissions().readonly() {
            return Err("This file is read-only.".to_string());
        }
        let original = read(&path)?;
        let model = model(&path, original.clone())?;
        Ok(Editor {
            path,
            original,
            model,
        })
    }

    pub fn kind(&self) -> EditKind {
        match self.model {
            Model::Text { .. } => EditKind::Text,
            Model::Delimited { .. } | Model::Excel(..) | Model::Calc(..) => EditKind::Sheet,
            Model::Words { .. } => EditKind::Paragraphs,
        }
    }

    /// Whether there is anything to save.
    pub fn dirty(&self) -> bool {
        match &self.model {
            Model::Text { edited, .. } => edited.is_some(),
            Model::Delimited { edits, .. } => !edits.is_empty(),
            Model::Excel(_, book) => book.dirty(),
            Model::Calc(_, book) => book.dirty(),
            Model::Words { edits, .. } => !edits.is_empty(),
        }
    }

    /// Worth telling the person before they start.
    pub fn note(&self) -> &'static str {
        match &self.model {
            Model::Excel(..) | Model::Calc(..) => {
                "Formulas are worked out again when the file is next opened in a spreadsheet app."
            }
            Model::Words { .. } => {
                "Words can be changed. Pictures, layout and headers stay as they are."
            }
            _ => "",
        }
    }

    /// What goes in the text box: a text file's words with `\n` line endings,
    /// or a document's paragraphs a line each, with breaks inside one written
    /// as U+2028.
    pub fn text(&self) -> String {
        match &self.model {
            Model::Text { text, edited, .. } => plain::normal(edited.as_ref().unwrap_or(text)),
            Model::Words { paragraphs, .. } => {
                let lines: Vec<String> = (0..paragraphs.len())
                    .map(|i| self.paragraph(i).replace('\n', "\u{2028}"))
                    .collect();
                lines.join("\n")
            }
            _ => String::new(),
        }
    }

    /// Takes the text box back. A document must still have a line to each
    /// paragraph; nothing is changed if any line cannot be.
    pub fn set_text(&mut self, new: &str) -> Result<(), String> {
        if let Model::Text { text, edited, .. } = &mut self.model {
            let merged = plain::merge(text, new);
            *edited = (merged != *text).then_some(merged);
            return Ok(());
        }
        let Model::Words {
            paragraphs, edits, ..
        } = &self.model
        else {
            return Err("This file is not edited as text.".to_string());
        };
        let new = plain::normal(new);
        // A document with no paragraphs has an empty box.
        if paragraphs.is_empty() && new.is_empty() {
            return Ok(());
        }
        let lines: Vec<String> = new
            .split('\n')
            .map(|l| l.replace('\u{2028}', "\n"))
            .collect();
        if lines.len() != paragraphs.len() {
            return Err("Paragraphs cannot be added, removed or joined here.".to_string());
        }
        let before = edits.clone();
        for (i, line) in lines.iter().enumerate() {
            if let Err(why) = self.set_paragraph(i, line) {
                if let Model::Words { edits, .. } = &mut self.model {
                    *edits = before;
                }
                return Err(format!("Paragraph {}: {why}", i + 1));
            }
        }
        Ok(())
    }

    /// What to show in the box for a cell, or why it cannot be changed. Sheets
    /// go by name; a CSV file's has none.
    pub fn cell(&mut self, sheet: &str, row: usize, column: usize) -> Result<String, String> {
        match &mut self.model {
            Model::Delimited { table, edits, .. } => {
                if row >= 1_000_000 || column >= 16_384 {
                    return Err("That is past the end of the sheet.".to_string());
                }
                Ok(edits.get(&(row, column)).cloned().unwrap_or_else(|| {
                    table
                        .rows
                        .get(row)
                        .and_then(|r| r.get(column))
                        .map(|f| f.value.clone())
                        .unwrap_or_default()
                }))
            }
            Model::Excel(package, book) => book.input(package, sheet, row, column),
            Model::Calc(_, book) => book.input(sheet, row, column),
            _ => Err("This file has no cells.".to_string()),
        }
    }

    pub fn set_cell(
        &mut self,
        sheet: &str,
        row: usize,
        column: usize,
        text: &str,
    ) -> Result<Value, String> {
        let text = plain::normal(text);
        allowed(&text)?;
        match &mut self.model {
            Model::Delimited { .. } => {
                let before = self.cell(sheet, row, column)?;
                if let Model::Delimited {
                    encoding, edits, ..
                } = &mut self.model
                {
                    plain::encode(&text, *encoding)?;
                    if text != before {
                        edits.insert((row, column), text.clone());
                    }
                }
                Ok(Value {
                    number: super::edit::xlsx::number(&text, None).is_some(),
                    text,
                })
            }
            Model::Excel(package, book) => book.set(package, sheet, row, column, &text),
            Model::Calc(_, book) => book.set(sheet, row, column, &text),
            _ => Err("This file has no cells.".to_string()),
        }
    }

    pub fn paragraphs(&self) -> &[Paragraph] {
        match &self.model {
            Model::Words { paragraphs, .. } => paragraphs,
            _ => &[],
        }
    }

    /// The words of paragraph `i` as they now stand.
    pub fn paragraph(&self, i: usize) -> String {
        match &self.model {
            Model::Words {
                paragraphs, edits, ..
            } => edits
                .get(&i)
                .cloned()
                .or_else(|| paragraphs.get(i).map(|p| p.text.clone()))
                .unwrap_or_default(),
            _ => String::new(),
        }
    }

    pub fn set_paragraph(&mut self, i: usize, new: &str) -> Result<(), String> {
        let new = plain::normal(new);
        allowed(&new)?;
        let Model::Words {
            paragraphs, edits, ..
        } = &mut self.model
        else {
            return Err("This file has no paragraphs.".to_string());
        };
        let p = paragraphs.get(i).ok_or("There is no such paragraph.")?;
        if p.text == new {
            edits.remove(&i);
        } else if let Some(why) = &p.locked {
            return Err(why.clone());
        } else {
            edits.insert(i, new);
        }
        Ok(())
    }

    /// The whole file as it is to be written, checked.
    fn written(&mut self) -> Result<Vec<u8>, String> {
        match &mut self.model {
            Model::Text {
                text,
                encoding,
                edited,
            } => plain::encode(edited.as_ref().unwrap_or(text), *encoding),
            Model::Delimited {
                text,
                encoding,
                tabs,
                table,
                edits,
            } => {
                let new = table.apply(text, edits.iter().map(|(k, v)| (*k, v.as_str())));
                // Read back, every changed cell must say what was asked.
                let back = plain::fields(&new, *tabs);
                let lost = edits.iter().any(|((r, c), v)| {
                    let found = back.rows.get(*r).and_then(|r| r.get(*c));
                    found.map_or("", |f| f.value.as_str()) != v
                });
                if lost {
                    return Err("The new file did not check out, so nothing was changed.".into());
                }
                plain::encode(&new, *encoding)
            }
            Model::Excel(package, book) => {
                package.changed.clear();
                book.save(package)?;
                let new = package.written()?;
                package.check(&new)?;
                Ok(new)
            }
            Model::Calc(package, book) => {
                package.changed.clear();
                book.save(package)?;
                let new = package.written()?;
                package.check(&new)?;
                Ok(new)
            }
            Model::Words {
                package,
                part,
                xml,
                flavour,
                paragraphs,
                edits,
            } => {
                let new = words::apply(
                    xml,
                    paragraphs,
                    *flavour,
                    edits.iter().map(|(i, v)| (*i, v.as_str())),
                );
                // Read back, the paragraphs must say what was asked.
                let back = words::paragraphs(&xml::parse(&new)?, *flavour);
                let same = back.len() == paragraphs.len()
                    && back
                        .iter()
                        .enumerate()
                        .all(|(i, p)| p.text == *edits.get(&i).unwrap_or(&paragraphs[i].text));
                if !same {
                    return Err("The new file did not check out, so nothing was changed.".into());
                }
                package.changed.clear();
                package.put(part, new);
                let new = package.written()?;
                package.check(&new)?;
                Ok(new)
            }
        }
    }

    /// Writes the changes, keeping a copy of the file as it was in `backups`.
    pub fn save_keeping(&mut self, backups: &Path) -> Result<(), String> {
        if !self.dirty() {
            return Ok(());
        }
        let now = read(&self.path)?;
        if now != self.original {
            return Err(
                "The file was changed by something else since you started editing. Nothing was \
                 saved; cancel and edit it again."
                    .to_string(),
            );
        }
        let new = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.written()))
            .unwrap_or_else(|_| Err("Something went wrong, so nothing was changed.".to_string()))?;
        back_up(backups, &self.path, &self.original)
            .map_err(|e| format!("A backup could not be made, so nothing was changed: {e}"))?;
        replace(&self.path, &new).map_err(|e| format!("The file could not be saved: {e}"))?;
        // Ready for more changes.
        self.model = model(&self.path, new.clone())?;
        self.original = new;
        Ok(())
    }

    pub fn save(&mut self) -> Result<(), String> {
        let folder = backup_folder().ok_or("There is nowhere to keep a backup.")?;
        self.save_keeping(&folder)
    }
}

/// Characters that XML, and so these files, cannot hold.
fn allowed(text: &str) -> Result<(), String> {
    let bad = |c: char| (c < ' ' && c != '\n' && c != '\t') || matches!(c, '\u{fffe}' | '\u{ffff}');
    if text.contains(bad) {
        return Err("That has characters this file cannot hold.".to_string());
    }
    Ok(())
}
