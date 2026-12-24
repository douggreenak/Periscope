use std::cmp::Ordering;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Video,
}

const IMAGE_EXTENSIONS: &[&str] = &[
    // decoded by the core
    "jpg", "jpeg", "jpe", "jfif", "png", "apng", "gif", "bmp", "dib", "ico", "webp", "tif", "tiff",
    "tga", "qoi", "exr", "hdr", "pbm", "pgm", "ppm", "pnm", "pam", "ff", "svg", "svgz",
    // handed to the operating system's decoders
    "heic", "heif", "hif", "avif", "jxl", "jp2", "psd", "psb", // camera RAW
    "3fr", "arw", "cr2", "cr3", "crw", "dcr", "dng", "erf", "iiq", "kdc", "mef", "mos", "mrw",
    "nef", "nrw", "orf", "pef", "raf", "raw", "rw2", "rwl", "sr2", "srf", "srw", "x3f",
];

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "flv", "mpg", "mpeg", "m2ts", "mts", "ts",
    "3gp", "3g2", "ogv", "vob",
];

pub(crate) fn extension(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// What a file is, judged by its name. `None` for files the viewer skips.
pub fn kind_of(path: &Path) -> Option<MediaKind> {
    let ext = extension(path);
    if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        Some(MediaKind::Image)
    } else if VIDEO_EXTENSIONS.contains(&ext.as_str()) {
        Some(MediaKind::Video)
    } else {
        None
    }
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

/// The media files of one folder, and the one to show first.
#[derive(Debug, Default)]
pub struct Folder {
    pub files: Vec<PathBuf>,
    pub index: usize,
}

impl Folder {
    /// `path` may be a folder or a file inside one. A file that is named
    /// directly is always listed, even if its extension is unknown.
    pub fn open(path: &Path) -> io::Result<Folder> {
        Folder::open_sorted(path, Sort::Name, false)
    }

    /// As `open`, in the chosen order. Files that tie are ordered by name.
    pub fn open_sorted(path: &Path, sort: Sort, descending: bool) -> io::Result<Folder> {
        let path = std::path::absolute(path)?;
        let is_dir = std::fs::metadata(&path)?.is_dir();
        let dir = if is_dir {
            path.clone()
        } else {
            path.parent().map(Path::to_path_buf).unwrap_or_default()
        };

        let mut files: Vec<PathBuf> = match std::fs::read_dir(&dir) {
            Ok(entries) => entries
                .filter_map(Result::ok)
                .filter(|e| {
                    let name = e.file_name();
                    let hidden = name.as_encoded_bytes().starts_with(b".");
                    if hidden || kind_of(Path::new(&name)).is_none() {
                        return false;
                    }
                    // The listing already says what most entries are; only
                    // links need another look.
                    match e.file_type() {
                        Ok(t) if t.is_symlink() => e.path().is_file(),
                        Ok(t) => t.is_file(),
                        Err(_) => false,
                    }
                })
                .map(|e| e.path())
                .collect(),
            // A file can be readable inside a folder that cannot be listed.
            Err(_) if !is_dir => Vec::new(),
            Err(e) => return Err(e),
        };
        if !is_dir && !files.contains(&path) {
            files.push(path.clone());
        }
        files.sort_by_cached_key(|p| {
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
            files.reverse();
        }
        let index = files.iter().position(|p| *p == path).unwrap_or(0);
        Ok(Folder { files, index })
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
