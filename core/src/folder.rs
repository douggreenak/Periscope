use std::cmp::Ordering;
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as Memory};

static HIDDEN: AtomicBool = AtomicBool::new(false);

/// Whether listings from now on include hidden files.
pub fn show_hidden(show: bool) {
    HIDDEN.store(show, Memory::Relaxed);
}

fn is_hidden(entry: &std::fs::DirEntry) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // On Windows this comes with the listing and costs nothing.
        if entry
            .metadata()
            .is_ok_and(|m| m.file_attributes() & 0x2 != 0)
        {
            return true;
        }
    }
    entry.file_name().as_encoded_bytes().starts_with(b".")
}

/// How a file is shown. The values are those of the C interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    /// Drawn by the core or the system: photos, models, PDFs, fonts.
    Image = 1,
    Video = 2,
    Audio = 3,
    /// Anything else: text, a listing of contents, or the bytes.
    Text = 4,
    Folder = 5,
}

const PHOTO_EXTENSIONS: &[&str] = &[
    // decoded by the core
    "jpg", "jpeg", "jpe", "jfif", "png", "apng", "gif", "bmp", "dib", "ico", "webp", "tif", "tiff",
    "tga", "dds", "qoi", "bpg", "exr", "hdr", "pbm", "pgm", "ppm", "pnm", "pam", "ff", "svg",
    "svgz", // handed to the operating system's decoders
    "heic", "heif", "hif", "avif", "jxl", "jp2", "psd", "psb", "sai", "sai2", // camera RAW
    "3fr", "arw", "cr2", "cr3", "crw", "dcr", "dng", "erf", "iiq", "kdc", "mef", "mos", "mrw",
    "nef", "nrw", "orf", "pef", "raf", "raw", "rw2", "rwl", "sr2", "srf", "srw", "x3f", "gpr",
    "fff", "ari",
];

/// Drawn by the core, but not photographs.
const DRAWN_EXTENSIONS: &[&str] = &[
    "stl", "obj", "3mf", "pdf", "ttf", "otf", "ttc", "woff", "woff2", "eot", "pfb", "pfa", "bdf",
    "fon", "fnt", "swf", "pict", "pct", "wpg", "wmf", "emf", "wmz", "emz", "cbz", "cbr", "cbt",
    "cb7", "djvu", "djv",
];

/// Read as text or listed. Named here so that they are not opened to find out.
const TEXT_EXTENSIONS: &[&str] = &[
    "txt", "md", "log", "csv", "tsv", "json", "xml", "yaml", "yml", "toml", "ini", "cfg", "conf",
    "html", "htm", "css", "js", "jsx", "tsx", "py", "rs", "c", "h", "cc", "cpp", "hpp", "cs",
    "java", "kt", "go", "rb", "php", "pl", "sh", "bat", "ps1", "sql", "swift", "tex", "srt",
    "docx", "xlsx", "pptx", "odt", "ods", "odp", "doc", "xls", "xlsb", "xlsm", "docm", "dotx",
    "dotm", "pptm", "ppsx", "ppsm", "potx", "potm", "xltx", "xltm", "odg", "ppt", "msg", "rtf",
    "epub", "eml", "mbox", "sqlite", "db", "zip", "jar", "apk", "tar", "tgz", "gz", "bz2", "xz",
    "zst", "7z", "rar", "iso", "cab", "deb", "ar", "cpio", "rpm", "exe", "dll", "so", "o", "bin",
    "xmp", "thm", "aae", "dop", "pp3",
];

pub(crate) fn is_known(ext: &str) -> bool {
    [
        PHOTO_EXTENSIONS,
        DRAWN_EXTENSIONS,
        VIDEO_EXTENSIONS,
        AUDIO_EXTENSIONS,
        TEXT_EXTENSIONS,
        crate::models::EXTENSIONS,
        crate::rasters::EXTENSIONS,
        crate::previews::EXTENSIONS,
        crate::reports::EXTENSIONS,
        crate::papers::EXTENSIONS,
        crate::packages::EXTENSIONS,
        &["ts"],
    ]
    .iter()
    .any(|list| list.contains(&ext))
}

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "flv", "mpg", "mpeg", "m2ts", "mts", "3gp",
    "3g2", "ogv", "vob", "asf", "f4v", "m2v", "mxf", "ogm", "divx", "rm", "rmvb", "h264", "264",
    "h265", "265", "hevc", "y4m",
];

const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "m4a", "aac", "flac", "wav", "ogg", "oga", "opus", "wma", "aif", "aiff", "aifc", "caf",
    "mka", "amr", "ac3", "au", "snd", "wv", "tta", "ape", "dts", "dsf", "dff",
];

pub(crate) fn extension(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// How a file is shown, by its format. Unknown ones are read as text.
fn kind_of_name(path: &Path) -> MediaKind {
    let format = crate::format::of(path);
    let ext = format.as_str();
    if crate::previews::EXTENSIONS.contains(&ext) {
        return match crate::previews::find(path, ext) {
            Some(_) => MediaKind::Image,
            None => MediaKind::Text,
        };
    }
    // One with no pages that can be read, as when it is locked, is listed.
    if ext == "cbr" && crate::archives::rar_places(path).is_empty() && !crate::scene::packed(path) {
        return MediaKind::Text;
    }
    if crate::models::EXTENSIONS.contains(&ext) || crate::rasters::EXTENSIONS.contains(&ext) {
        return MediaKind::Image;
    }
    if PHOTO_EXTENSIONS.contains(&ext) || DRAWN_EXTENSIONS.contains(&ext) {
        MediaKind::Image
    } else if VIDEO_EXTENSIONS.contains(&ext) || (ext == "ts" && is_transport_stream(path)) {
        MediaKind::Video
    } else if AUDIO_EXTENSIONS.contains(&ext) {
        MediaKind::Audio
    } else {
        MediaKind::Text
    }
}

/// `.ts` is both a video format and TypeScript source.
fn is_transport_stream(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0; 189];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok_and(|()| head[0] == 0x47 && head[188] == 0x47)
}

/// How `path` is to be shown.
pub fn kind_of(path: &Path) -> MediaKind {
    if path.is_dir() {
        MediaKind::Folder
    } else {
        kind_of_name(path)
    }
}

/// Whether "photos and videos only" keeps it.
fn is_media(path: &Path) -> bool {
    PHOTO_EXTENSIONS.contains(&crate::format::of(path).as_str())
        || kind_of_name(path) == MediaKind::Video
}

/// Settings files that cameras and editors leave beside a photo.
fn is_sidecar(path: &Path) -> bool {
    matches!(
        extension(path).as_str(),
        "xmp" | "thm" | "aae" | "dop" | "pp3"
    )
}

/// The name without its extensions: `a.jpg.xmp` and `a.cr2` both give `a`.
fn stem(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.split('.').next().unwrap_or_default().to_lowercase()
}

/// Orders names the way people do: `img2` before `img10`, ignoring case.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                // Compare the numbers: leading zeros aside, the longer run of
                // digits is larger, else the first digit that differs decides.
                while x.next_if_eq(&'0').is_some() {}
                while y.next_if_eq(&'0').is_some() {}
                let mut first_difference = Ordering::Equal;
                loop {
                    let (m, n) = (
                        x.next_if(char::is_ascii_digit),
                        y.next_if(char::is_ascii_digit),
                    );
                    match (m, n) {
                        (Some(m), Some(n)) => first_difference = first_difference.then(m.cmp(&n)),
                        (Some(_), None) => return Ordering::Greater,
                        (None, Some(_)) => return Ordering::Less,
                        (None, None) => break,
                    }
                }
                if first_difference != Ordering::Equal {
                    return first_difference;
                }
            }
            (Some(c), Some(d)) => match c.to_lowercase().cmp(d.to_lowercase()) {
                Ordering::Equal => {
                    x.next();
                    y.next();
                }
                other => return other,
            },
        }
    }
}

/// What a folder's files are ordered by.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Name,
    /// Last changed, which for camera files is when they were taken.
    Date,
    Size,
}

/// The files of one folder, and the one to show first.
#[derive(Debug, Default)]
pub struct Folder {
    pub files: Vec<PathBuf>,
    pub index: usize,
}

impl Folder {
    /// `path` may be a folder or a file inside one. A file that is named
    /// directly is always listed.
    pub fn open(path: &Path) -> io::Result<Folder> {
        Folder::open_sorted(path, Sort::Name, false, false)
    }

    /// As `open`, in the chosen order, folders first. Files that tie are
    /// ordered by name. `media_only` keeps just photos and videos.
    pub fn open_sorted(
        path: &Path,
        sort: Sort,
        descending: bool,
        media_only: bool,
    ) -> io::Result<Folder> {
        let path = std::path::absolute(path)?;
        let is_dir = std::fs::metadata(&path)?.is_dir();
        let dir = if is_dir {
            path.clone()
        } else {
            path.parent().map(Path::to_path_buf).unwrap_or_default()
        };

        let mut folders = Vec::new();
        let mut files: Vec<PathBuf> = Vec::new();
        match std::fs::read_dir(&dir) {
            Ok(entries) => {
                let hidden = HIDDEN.load(Memory::Relaxed);
                for entry in entries.filter_map(Result::ok) {
                    if !hidden && is_hidden(&entry) {
                        continue;
                    }
                    let found = entry.path();
                    // The listing already says what most entries are; only
                    // links need another look.
                    let (is_folder, is_file) = match entry.file_type() {
                        Ok(t) if t.is_symlink() => (found.is_dir(), found.is_file()),
                        Ok(t) => (t.is_dir(), t.is_file()),
                        Err(_) => (false, false),
                    };
                    if is_folder && !media_only {
                        folders.push(found);
                    } else if is_file && (!media_only || is_media(&found)) {
                        files.push(found);
                    }
                }
            }
            // A file can be readable inside a folder that cannot be listed.
            Err(_) if !is_dir => {}
            Err(e) => return Err(e),
        }
        if files.iter().any(|f| is_sidecar(f)) {
            let photos: HashSet<String> = files
                .iter()
                .filter(|f| PHOTO_EXTENSIONS.contains(&extension(f).as_str()))
                .map(|f| stem(f))
                .collect();
            files.retain(|f| !is_sidecar(f) || !photos.contains(&stem(f)) || *f == path);
        }
        if !is_dir && !files.contains(&path) {
            files.push(path.clone());
        }
        for list in [&mut folders, &mut files] {
            list.sort_by_cached_key(|p| {
                let name = SortKey(p.file_name().unwrap_or_default().to_string_lossy().into());
                // Only the other orders need to ask about each file.
                let rank = match sort {
                    Sort::Name => 0,
                    Sort::Date => std::fs::metadata(p)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_nanos()),
                    Sort::Size => std::fs::metadata(p).map_or(0, |m| m.len() as u128),
                };
                (rank, name)
            });
            if descending {
                list.reverse();
            }
        }
        // A folder starts at its first file, past any folders inside it.
        let start = if files.is_empty() { 0 } else { folders.len() };
        folders.append(&mut files);
        let index = folders.iter().position(|p| *p == path).unwrap_or(start);
        Ok(Folder {
            files: folders,
            index,
        })
    }
}

#[derive(PartialEq, Eq)]
struct SortKey(String);

impl Ord for SortKey {
    fn cmp(&self, other: &Self) -> Ordering {
        natural_cmp(&self.0, &other.0)
    }
}

impl PartialOrd for SortKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
