//! Keeps thumbnails that were slow to make, so they are made only once.
//!
//! `PERISCOPE_CACHE` chooses another folder; set it empty to keep nothing.

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::{Duration, SystemTime};

use image::{ImageFormat, RgbaImage};

use crate::decode::{Frame, Image};

/// Making a thumbnail has to take this long to be worth a file.
pub(crate) const WORTH_KEEPING: Duration = Duration::from_millis(40);
/// The oldest thumbnails are removed once the folder grows past this.
const LIMIT_BYTES: u64 = 256 * 1024 * 1024;

/// What is kept shows what is in the user's files: for their eyes only.
pub(crate) fn create_private(folder: &Path) -> std::io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}

/// A name for what is made from a file. Changing the file changes the name.
pub(crate) fn name(path: &Path, modified: Option<SystemTime>, length: u64) -> String {
    let mut hasher = DefaultHasher::new();
    (path, modified, length).hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

pub(crate) struct Store {
    folder: PathBuf,
}

impl Store {
    pub(crate) fn at(folder: PathBuf) -> Store {
        Store { folder }
    }

    pub(crate) fn folder(self) -> PathBuf {
        self.folder
    }

    /// The user's cache folder, if there is one.
    pub(crate) fn user() -> Option<Store> {
        let set = |name| std::env::var_os(name).filter(|v| !v.is_empty());
        if let Some(chosen) = std::env::var_os("PERISCOPE_CACHE") {
            return (!chosen.is_empty()).then(|| Store::at(chosen.into()));
        }
        let home = || set("HOME").map(PathBuf::from);
        let folder = if cfg!(windows) {
            PathBuf::from(set("LOCALAPPDATA")?).join("Periscope\\thumbnails")
        } else if cfg!(target_os = "macos") {
            home()?.join("Library/Caches/Periscope")
        } else {
            set("XDG_CACHE_HOME")
                .map(PathBuf::from)
                .or_else(|| Some(home()?.join(".cache")))?
                .join("periscope")
        };
        Some(Store::at(folder))
    }

    /// Changing the file changes the name, so an entry cannot go stale.
    fn file(&self, path: &Path, modified: Option<SystemTime>, length: u64, max: u32) -> PathBuf {
        let mut hasher = DefaultHasher::new();
        (path, modified, length, max).hash(&mut hasher);
        self.folder.join(format!("{:016x}.qoi", hasher.finish()))
    }

    pub(crate) fn read(
        &self,
        path: &Path,
        modified: Option<SystemTime>,
        length: u64,
        max: u32,
    ) -> Option<Image> {
        let data = fs::read(self.file(path, modified, length, max)).ok()?;
        let picture = image::load_from_memory_with_format(&data, ImageFormat::Qoi).ok()?;
        let picture = picture.into_rgba8();
        let (width, height) = picture.dimensions();
        Some(Image {
            width,
            height,
            frames: vec![Frame {
                pixels: picture.into_raw(),
                delay_ms: 0,
            }],
        })
    }

    /// Failing to save only costs time later, so errors are ignored.
    pub(crate) fn write(
        &self,
        path: &Path,
        modified: Option<SystemTime>,
        length: u64,
        max: u32,
        picture: &Image,
    ) {
        let Some(frame) = picture.frames.first() else {
            return;
        };
        let Some(rgba) = RgbaImage::from_raw(picture.width, picture.height, frame.pixels.clone())
        else {
            return;
        };
        let mut data = Cursor::new(Vec::new());
        if rgba.write_to(&mut data, ImageFormat::Qoi).is_err() || self.create().is_none() {
            return;
        }
        static PRUNE: Once = Once::new();
        PRUNE.call_once(|| self.prune(LIMIT_BYTES));
        let target = self.file(path, modified, length, max);
        // Written aside and renamed, so a reader never sees half a file.
        let part = target.with_extension(format!("part{}", std::process::id()));
        if fs::write(&part, data.into_inner()).is_ok() && fs::rename(&part, &target).is_err() {
            let _ = fs::remove_file(&part);
        }
    }

    fn create(&self) -> Option<()> {
        create_private(&self.folder).ok()
    }

    fn prune(&self, limit: u64) {
        let Ok(entries) = fs::read_dir(&self.folder) else {
            return;
        };
        // Only files this cache wrote are ever removed.
        let mut files: Vec<_> = entries
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "qoi"))
            .filter_map(|e| {
                let meta = e.metadata().ok()?;
                Some((meta.modified().ok()?, meta.len(), e.path()))
            })
            .collect();
        files.sort();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        for (_, length, path) in files {
            if total <= limit {
                break;
            }
            if fs::remove_file(path).is_ok() {
                total -= length;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_returns_and_prunes_thumbnails() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().join("cache"));
        let picture = Image {
            width: 2,
            height: 1,
            frames: vec![Frame {
                pixels: vec![10, 20, 30, 255, 40, 50, 60, 128],
                delay_ms: 0,
            }],
        };
        let source = Path::new("/photos/a.3fr");
        assert!(store.read(source, None, 5, 96).is_none());
        store.write(source, None, 5, 96, &picture);
        let kept = store.read(source, None, 5, 96).unwrap();
        assert_eq!(kept.frames[0].pixels, picture.frames[0].pixels);
        // A file that has changed is a different entry.
        assert!(store.read(source, None, 6, 96).is_none());

        fs::write(store.folder.join("mine.txt"), "not a thumbnail").unwrap();
        store.prune(0);
        assert!(store.read(source, None, 5, 96).is_none());
        assert!(store.folder.join("mine.txt").exists());
    }
}
