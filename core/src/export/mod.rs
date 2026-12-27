//! Saves a file in another format of its own kind.
//!
//! Everything is written under a hidden name first and gets its real one when
//! it is whole. Nothing that exists is ever replaced.

mod archives;
mod fonts;
pub(crate) mod media;
mod models;
mod pictures;
pub(crate) mod tables;
mod words;

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::folder::{extension, kind_of, MediaKind};
use crate::{Error, Image, Scene};

/// A format a file can be saved in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// The extension, which also names the format to [`export`].
    pub id: &'static str,
    pub name: &'static str,
    /// Bytes to download first; zero when everything needed is here.
    pub download: u64,
}

/// Told how far along the work is, from 0 to 1. Returning false gives up.
pub type Progress<'a> = &'a mut dyn FnMut(f64) -> bool;

/// The system's own decoder, for pictures the core cannot read.
pub(crate) type System<'a> = &'a dyn Fn(&Path) -> Option<Image>;

pub(crate) const CANCELLED: &str = "cancelled";

type List = &'static [(&'static str, &'static str)];

const PICTURES: List = &[
    ("jpg", "JPEG"),
    ("png", "PNG"),
    ("webp", "WebP, lossless"),
    ("avif", "AVIF"),
    ("jxl", "JPEG XL, lossless"),
    ("tiff", "TIFF"),
    ("gif", "GIF"),
    ("bmp", "Windows Bitmap"),
    ("pdf", "PDF"),
    ("psd", "Photoshop"),
    ("ico", "Windows Icon"),
    ("icns", "Mac Icon"),
    ("tga", "Targa"),
    ("qoi", "QOI"),
    ("ppm", "Portable Pixmap"),
    ("exr", "OpenEXR"),
    ("hdr", "Radiance HDR"),
    ("ff", "Farbfeld"),
];

const MODELS: List = &[
    ("stl", "STL"),
    ("obj", "Wavefront OBJ"),
    ("3mf", "3MF"),
    ("glb", "glTF Binary"),
    ("ply", "PLY"),
    ("off", "OFF"),
    ("amf", "AMF"),
    ("wrl", "VRML"),
    ("x3d", "X3D"),
];

const DRAWINGS: List = &[("svg", "SVG"), ("dxf", "AutoCAD DXF")];

const DOCUMENTS: List = &[
    ("txt", "Plain Text"),
    ("html", "Web Page, words only"),
    ("docx", "Word, words only"),
    ("odt", "OpenDocument, words only"),
    ("rtf", "Rich Text, words only"),
    ("epub", "EPUB, words only"),
];

const PLAIN: List = &[
    ("txt", "Plain Text"),
    ("html", "Web Page"),
    ("docx", "Word"),
    ("odt", "OpenDocument"),
    ("rtf", "Rich Text"),
    ("epub", "EPUB"),
];

const TABLES: List = &[
    ("xlsx", "Excel, values only"),
    ("ods", "OpenDocument, values only"),
    ("csv", "CSV"),
    ("tsv", "TSV"),
    ("json", "JSON"),
    ("html", "Web Page"),
    ("md", "Markdown"),
];

const ARCHIVES: List = &[
    ("zip", "ZIP"),
    ("7z", "7-Zip"),
    ("tar", "TAR"),
    ("tar.gz", "TAR, Gzip"),
    ("tar.bz2", "TAR, Bzip2"),
    ("tar.xz", "TAR, XZ"),
];

const FONTS: List = &[
    ("ttf", "TrueType"),
    ("otf", "OpenType"),
    ("woff", "Web Font"),
];

/// Extensions that mean the same as one offered.
fn same(ext: &str) -> &str {
    match ext {
        "jpeg" | "jpe" | "jfif" => "jpg",
        "tif" => "tiff",
        "dib" => "bmp",
        "pnm" | "pbm" | "pgm" => "ppm",
        "htm" | "xhtml" => "html",
        "tgz" => "tar.gz",
        "vrml" => "wrl",
        "aif" | "aifc" => "aiff",
        "oga" => "ogg",
        "mpeg" => "mpg",
        "m2ts" | "mts" => "ts",
        "snd" => "au",
        "eot" => "",
        ext => ext,
    }
}

/// The formats that suit the file at `path`, the likeliest first. Reads a
/// little of the file, so not for the thread that draws.
pub fn targets(path: &Path) -> Vec<Target> {
    std::panic::catch_unwind(|| find(path)).unwrap_or_default()
}

fn find(path: &Path) -> Vec<Target> {
    let format = crate::format::of(path);
    let named = extension(path);
    let mut lists: Vec<List> = Vec::new();
    match kind_of(path) {
        MediaKind::Folder => lists.push(ARCHIVES),
        MediaKind::Video => lists.push(media::VIDEO),
        MediaKind::Audio => lists.push(media::AUDIO),
        _ if media::SUBTITLES.iter().any(|(id, _)| *id == named) => lists.push(media::SUBTITLES),
        MediaKind::Image => {
            if crate::mesh::is_model(&format) {
                lists.push(if models::is_drawing(&format) {
                    DRAWINGS
                } else {
                    MODELS
                });
            } else if fonts::is_font(&format) {
                lists.push(fonts::offered(path, &format));
            }
            if media::moves(path, &format) {
                lists.push(media::MOVING);
            }
            if Scene::is_for(path) && !crate::mesh::is_model(&format) && format != "cbz" {
                lists.push(&[("cbz", "Comic Book")]);
            }
            lists.push(PICTURES);
        }
        MediaKind::Text => {
            if tables::reads(&format) {
                lists.push(TABLES);
            } else if archives::reads(&format) {
                lists.push(ARCHIVES);
            } else if words::is_document(&format) {
                lists.push(DOCUMENTS);
            } else if crate::text::is_plain(path) {
                lists.push(PLAIN);
            } else {
                // Nothing else holds the same thing, but anything can be packed.
                lists.push(ARCHIVES);
            }
        }
    }
    let unlike =
        |id: &str| id != same(&format) && id != same(&named) && !path_ends(path, &format!(".{id}"));
    let mut out: Vec<Target> = Vec::new();
    for (id, name) in lists.into_iter().flatten() {
        if unlike(id) && out.iter().all(|t| t.id != *id) {
            out.push(Target {
                id,
                name,
                download: 0,
            });
        }
    }
    for target in &mut out {
        if media::needs_tool(path, target.id) {
            target.download = media::to_download();
        }
    }
    // Without a build of FFmpeg for this machine there is nothing to offer.
    out.retain(|t| t.download != u64::MAX);
    out
}

fn path_ends(path: &Path, end: &str) -> bool {
    path.to_string_lossy().to_ascii_lowercase().ends_with(end)
}

/// A copy of a video or sound that this system can play, when it cannot play
/// the file itself. Quick if only the wrapping is strange. Blocks.
pub fn playable(path: &Path, progress: Progress) -> Result<PathBuf, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        media::playable(path, progress)
    }))
    .unwrap_or_else(|_| Err("the converter crashed".to_string()))
    .map_err(|why| sentence(&why))
}

/// Bytes [`playable`] has to download the first time: zero if none, `None` if
/// there is nothing for this computer.
pub fn playable_download() -> Option<u64> {
    Some(media::to_download()).filter(|size| *size != u64::MAX)
}

/// Saves `path` as the format `id`, one of [`targets`], in `folder`. Returns
/// the new file, or a new folder when there are several. Blocks.
pub fn export(
    path: &Path,
    id: &str,
    folder: &Path,
    system: Option<System>,
    progress: Progress,
) -> Result<PathBuf, String> {
    let target = targets(path)
        .into_iter()
        .find(|t| t.id == id)
        .ok_or("This file cannot be saved in that format.")?;
    if !folder.is_dir() {
        return Err("The folder is not there.".to_string());
    }
    let mut out = Output {
        folder: folder.to_path_buf(),
        stem: stem(path),
        ext: target.id,
        parts: Vec::new(),
    };
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        convert(path, target.id, &mut out, system, progress)
    }))
    .unwrap_or_else(|_| Err("the converter crashed".to_string()));
    done.and_then(|()| out.finish())
        .map_err(|why| sentence(&why))
}

/// Starts a reason with a capital, as the apps show it by itself. "cancelled"
/// stays, as they look for it.
fn sentence(why: &str) -> String {
    let mut letters = why.chars();
    match letters.next() {
        Some(first) if why != "cancelled" => first.to_uppercase().chain(letters).collect(),
        _ => why.to_string(),
    }
}

fn convert(
    path: &Path,
    id: &'static str,
    out: &mut Output,
    system: Option<System>,
    progress: Progress,
) -> Result<(), String> {
    let format = crate::format::of(path);
    if media::needs_tool(path, id) {
        return media::convert(path, id, out, progress);
    }
    let has = |list: List| list.iter().any(|(t, _)| *t == id);
    match kind_of(path) {
        MediaKind::Image if crate::mesh::is_model(&format) && (has(MODELS) || has(DRAWINGS)) => {
            models::convert(path, id, out)
        }
        MediaKind::Image if has(FONTS) => fonts::convert(path, &format, id, out),
        MediaKind::Image => pictures::convert(path, id, out, system, progress),
        MediaKind::Text if tables::reads(&format) => tables::convert(path, &format, id, out),
        MediaKind::Text if !has(ARCHIVES) => words::convert(path, &format, id, out),
        _ => archives::convert(path, &format, id, out, progress),
    }
}

/// The name without its extension, for the new file.
fn stem(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if path.is_dir() {
        return name.into_owned();
    }
    let short = path.file_stem().unwrap_or_default().to_string_lossy();
    let short = short
        .strip_suffix(".tar")
        .map_or(short.clone().into_owned(), str::to_string);
    if short.is_empty() {
        "Untitled".to_string()
    } else {
        short
    }
}

/// What is being written, under hidden names until all of it is there.
pub(crate) struct Output {
    folder: PathBuf,
    stem: String,
    ext: &'static str,
    /// Each with its own name, which is empty for the only one.
    parts: Vec<(PathBuf, String)>,
}

impl Output {
    /// A place to write one file. `name` tells it from the others; it is not
    /// used when there turns out to be only one.
    fn place(&mut self, name: &str) -> PathBuf {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let hidden = self.folder.join(format!(
            ".periscope-{}-{}.{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed),
            self.ext
        ));
        self.parts.push((hidden.clone(), name.to_string()));
        hidden
    }

    fn create(&mut self, name: &str) -> Result<io::BufWriter<File>, String> {
        let path = self.place(name);
        File::create_new(path)
            .map(io::BufWriter::new)
            .map_err(|e| format!("could not write to the folder: {e}"))
    }

    fn write(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        let mut file = self.create(name)?;
        io::Write::write_all(&mut file, data)
            .and_then(|()| io::Write::flush(&mut file))
            .map_err(unsaved)
    }

    /// Gives everything its real name.
    fn finish(mut self) -> Result<PathBuf, String> {
        match self.parts.len() {
            0 => Err("there was nothing to save".to_string()),
            1 => {
                let (hidden, _) = &self.parts[0];
                let made = settle(hidden, &self.folder, &self.stem, self.ext)?;
                self.parts.clear();
                Ok(made)
            }
            _ => {
                let folder = free(&self.folder, &self.stem, "", |p| fs::create_dir(p))?;
                for (hidden, name) in &self.parts {
                    settle(hidden, &folder, &tidy(name), self.ext)?;
                }
                self.parts.clear();
                Ok(folder)
            }
        }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        for (hidden, _) in &self.parts {
            let _ = fs::remove_file(hidden);
        }
    }
}

/// A name that every system accepts.
fn tidy(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .take(120)
        .collect();
    let name = name.trim_matches(['.', ' ']);
    if name.is_empty() { "Untitled" } else { name }.to_string()
}

fn settle(hidden: &Path, folder: &Path, stem: &str, ext: &str) -> Result<PathBuf, String> {
    // Claiming the name first is what keeps another file from being replaced.
    let place = free(folder, stem, ext, |p| File::create_new(p).map(drop))?;
    fs::rename(hidden, &place).map_err(|e| {
        let _ = fs::remove_file(&place);
        unsaved(e)
    })?;
    Ok(place)
}

/// The first of "name", "name (2)", "name (3)" that `make` can make.
fn free(
    folder: &Path,
    stem: &str,
    ext: &str,
    make: impl Fn(&Path) -> io::Result<()>,
) -> Result<PathBuf, String> {
    let dot = if ext.is_empty() { "" } else { "." };
    for n in 1..10_000 {
        let name = match n {
            1 => format!("{stem}{dot}{ext}"),
            n => format!("{stem} ({n}){dot}{ext}"),
        };
        let place = folder.join(name);
        match make(&place) {
            Ok(()) => return Ok(place),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(unsaved(e)),
        }
    }
    Err("there are too many files of that name".to_string())
}

fn unsaved(e: impl std::fmt::Display) -> String {
    format!("could not save the file: {e}")
}

/// All of a file, or an error if it is over `limit`; never just a part of it.
fn whole(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    File::open(path)
        .and_then(|f| f.take(limit + 1).read_to_end(&mut data))
        .map_err(|e| format!("could not read the file: {e}"))?;
    if data.len() as u64 > limit {
        return Err("the file is too large to convert".to_string());
    }
    Ok(data)
}

/// For text inside XML and HTML. Control characters are not allowed there.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}

/// A zip of parts made here, as office files and 3MF are.
fn zipped(parts: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    use std::io::Write;
    use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

    let mut zip = ZipWriter::new(io::Cursor::new(Vec::new()));
    for (name, data) in parts {
        // Readers look for this one unpacked, at the very start.
        let method = if *name == "mimetype" {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        let options = SimpleFileOptions::default()
            .compression_method(method)
            .large_file(data.len() as u64 >= u64::from(u32::MAX));
        zip.start_file(*name, options).map_err(unsaved)?;
        zip.write_all(data).map_err(unsaved)?;
    }
    Ok(zip.finish().map_err(unsaved)?.into_inner())
}

fn said(e: Error) -> String {
    e.to_string()
}
