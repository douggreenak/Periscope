//! Archives into other archives, and files and folders into new ones.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{unsaved, Output, Progress, CANCELLED};

pub(super) fn reads(format: &str) -> bool {
    matches!(
        format,
        "zip" | "jar" | "tar" | "tgz" | "gz" | "bz2" | "xz" | "zst" | "7z" | "rar"
    )
}

enum What<'a> {
    Folder,
    File(u64, &'a mut dyn Read),
    Link(String),
}

struct Entry<'a> {
    name: String,
    /// Unix permissions and seconds since 1970, where known.
    mode: Option<u32>,
    time: Option<u64>,
    what: What<'a>,
}

type Taker<'a> = &'a mut dyn FnMut(Entry) -> io::Result<()>;

pub(super) fn convert(
    path: &Path,
    format: &str,
    id: &str,
    out: &mut Output,
    progress: Progress,
) -> Result<(), String> {
    let place = out.place("");
    let file =
        File::create_new(&place).map_err(|e| format!("could not write to the folder: {e}"))?;
    let known = reads(format) && !path.is_dir();
    let tarred = known && is_tar(path, format);
    let total = if path.is_dir() {
        size(path)
    } else {
        std::fs::metadata(path).map_err(unsaved)?.len()
    };
    let mut watch = Watch {
        done: 0,
        // Unpacked, an archive is larger; it only has to keep moving.
        total: if known && !tarred { total * 2 } else { total }.max(1),
        stopped: false,
        progress,
    };
    let result = if tarred && id.starts_with("tar") {
        // Unpacked and packed again whole, so that nothing in it changes.
        File::open(path).and_then(|from| {
            let from = watch.over(BufReader::new(from));
            let mut from = crate::archives::unpack(from)?;
            packer(file, id)?.copy(&mut from)
        })
    } else {
        Sink::new(file, id).and_then(|mut sink| {
            let mut take = |entry: Entry| sink.take(entry, &mut watch);
            if path.is_dir() {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                folder(path, &name, &place, &mut take)?;
            } else if known {
                each(path, format, tarred, &mut take)?;
            } else {
                one(path, &mut take)?;
            }
            sink.finish()
        })
    };
    // Some of the libraries wrap the error, so its kind cannot be relied on.
    if watch.stopped {
        return Err(CANCELLED.to_string());
    }
    result.map_err(|e| format!("could not convert it: {e}"))
}

/// Counts what passes, and stops when the user does.
struct Watch<'a> {
    done: u64,
    total: u64,
    stopped: bool,
    progress: Progress<'a>,
}

struct Watched<'w, 'p, R>(&'w mut Watch<'p>, R);

impl<'p> Watch<'p> {
    fn over<R: Read>(&mut self, from: R) -> Watched<'_, 'p, R> {
        Watched(self, from)
    }
}

impl<R: Read> Read for Watched<'_, '_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let n = self.1.read(buffer)?;
        self.0.done += n as u64;
        let done = self.0.done as f64 / self.0.total as f64;
        if !(self.0.progress)(done.min(0.99)) {
            self.0.stopped = true;
            return Err(io::Error::other(CANCELLED));
        }
        Ok(n)
    }
}

fn size(folder: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return 0;
    };
    entries
        .flatten()
        .filter_map(|e| Some((e.path(), e.metadata().ok()?)))
        .map(|(path, meta)| {
            if meta.is_dir() {
                size(&path)
            } else {
                meta.len()
            }
        })
        .sum()
}

fn seconds(time: io::Result<SystemTime>) -> Option<u64> {
    let since = time.ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(since.as_secs())
}

#[cfg(unix)]
fn mode(meta: &std::fs::Metadata) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    Some(meta.permissions().mode() & 0o777)
}

#[cfg(not(unix))]
fn mode(_: &std::fs::Metadata) -> Option<u32> {
    None
}

fn folder(path: &Path, name: &str, except: &Path, take: Taker) -> io::Result<()> {
    let meta = std::fs::metadata(path)?;
    take(Entry {
        name: name.to_string(),
        mode: mode(&meta),
        time: seconds(meta.modified()),
        what: What::Folder,
    })?;
    let mut inside: Vec<PathBuf> = std::fs::read_dir(path)?
        .map(|e| e.map(|e| e.path()))
        .collect::<io::Result<_>>()?;
    inside.sort();
    for path in inside {
        if path == except {
            continue;
        }
        let last = path.file_name().unwrap_or_default().to_string_lossy();
        let name = format!("{name}/{last}");
        let meta = std::fs::symlink_metadata(&path)?;
        if meta.is_dir() {
            folder(&path, &name, except, take)?;
        } else if meta.is_symlink() {
            let to = std::fs::read_link(&path)?.to_string_lossy().into_owned();
            take(Entry {
                name,
                mode: None,
                time: seconds(meta.modified()),
                what: What::Link(to),
            })?;
        } else if meta.is_file() {
            take(Entry {
                name,
                mode: mode(&meta),
                time: seconds(meta.modified()),
                what: What::File(meta.len(), &mut BufReader::new(File::open(&path)?)),
            })?;
        }
    }
    Ok(())
}

fn one(path: &Path, take: Taker) -> io::Result<()> {
    let meta = std::fs::metadata(path)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    take(Entry {
        name: name.into_owned(),
        mode: mode(&meta),
        time: seconds(meta.modified()),
        what: What::File(meta.len(), &mut File::open(path)?),
    })
}

fn is_tar(path: &Path, format: &str) -> bool {
    let look = || {
        let mut start = Vec::new();
        crate::archives::unpack(BufReader::new(File::open(path)?))?
            .take(512)
            .read_to_end(&mut start)?;
        io::Result::Ok(start.get(257..262) == Some(b"ustar"))
    };
    match format {
        "tar" => true,
        "tgz" | "gz" | "bz2" | "xz" | "zst" => look().unwrap_or(false),
        _ => false,
    }
}

/// Hands over everything in an archive.
fn each(path: &Path, format: &str, tarred: bool, take: Taker) -> io::Result<()> {
    let open = || File::open(path).map(BufReader::new);
    match format {
        _ if tarred => {
            let mut archive = tar::Archive::new(crate::archives::unpack(open()?)?);
            for entry in archive.entries()? {
                let mut entry = entry?;
                let name = entry.path()?.to_string_lossy().into_owned();
                let (mode, time) = (entry.header().mode().ok(), entry.header().mtime().ok());
                let kind = entry.header().entry_type();
                let link = entry.link_name()?.map(|l| l.to_string_lossy().into_owned());
                let size = entry.size();
                let what = match (kind, link) {
                    (k, _) if k.is_dir() => What::Folder,
                    (k, Some(link)) if k.is_symlink() => What::Link(link),
                    (k, Some(link)) if k.is_hard_link() => {
                        // Counted from the top of the archive, not from here.
                        let up = "../".repeat(name.trim_end_matches('/').matches('/').count());
                        What::Link(format!("{up}{link}"))
                    }
                    (k, _) if k.is_file() || k.is_contiguous() || k.is_gnu_sparse() => {
                        What::File(size, &mut entry)
                    }
                    _ => continue,
                };
                take(Entry {
                    name,
                    mode,
                    time,
                    what,
                })?;
            }
        }
        "zip" | "jar" => {
            let mut archive = zip::ZipArchive::new(open()?).map_err(io::Error::other)?;
            for i in 0..archive.len() {
                let mut file = archive.by_index(i).map_err(io::Error::other)?;
                let name = file.name().map_err(io::Error::other)?.replace('\\', "/");
                let mode = file.unix_mode().map(|m| m & 0o777);
                let time = file.last_modified().and_then(|t| {
                    let days = day_number(t.year().into(), t.month().into(), t.day().into());
                    let (h, m, s) = (t.hour(), t.minute(), t.second());
                    let secs = u64::from(h) * 3600 + u64::from(m) * 60 + u64::from(s);
                    u64::try_from(days * 86_400).ok().map(|d| d + secs)
                });
                let size = file.size();
                let mut link = String::new();
                let what = if file.is_dir() {
                    What::Folder
                } else if file.is_symlink() {
                    (&mut file).take(4096).read_to_string(&mut link)?;
                    What::Link(link)
                } else {
                    What::File(size, &mut file)
                };
                take(Entry {
                    name,
                    mode,
                    time,
                    what,
                })?;
            }
        }
        "7z" => {
            let password = sevenz_rust2::Password::empty();
            let mut archive =
                sevenz_rust2::ArchiveReader::open(path, password).map_err(io::Error::other)?;
            let mut failed = None;
            archive
                .for_each_entries(|entry, reader| {
                    let time = entry
                        .has_last_modified_date
                        .then(|| seconds(Ok(entry.last_modified_date().into())))
                        .flatten();
                    let what = if entry.is_directory() {
                        What::Folder
                    } else {
                        What::File(entry.size(), reader)
                    };
                    let taken = take(Entry {
                        name: entry.name().replace('\\', "/"),
                        mode: None,
                        time,
                        what,
                    });
                    if let Err(e) = taken {
                        failed = Some(e);
                    }
                    Ok(failed.is_none())
                })
                .map_err(io::Error::other)?;
            if let Some(e) = failed {
                return Err(e);
            }
        }
        "rar" => {
            let mut archive = crate::scene::rar(path)
                .ok_or_else(|| io::Error::other("the archive is damaged, or locked"))?;
            for i in 0..archive.entries().len() {
                let e = &archive.entries()[i];
                if e.encrypted {
                    return Err(io::Error::other("the archive is locked with a password"));
                }
                let (name, is_file, is_dir) = (e.name.replace('\\', "/"), e.is_file(), e.is_dir());
                let data = if is_file {
                    archive.extract_to_vec(i).map_err(io::Error::other)?
                } else {
                    Vec::new()
                };
                let what = if is_dir {
                    What::Folder
                } else if is_file {
                    What::File(data.len() as u64, &mut &data[..])
                } else {
                    continue;
                };
                take(Entry {
                    name,
                    mode: None,
                    time: None,
                    what,
                })?;
            }
        }
        _ => {
            // One file, packed by itself. Its size is not known until it is
            // unpacked, and a tar must be told first.
            let mut data = Vec::new();
            crate::archives::unpack(open()?)?.read_to_end(&mut data)?;
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            take(Entry {
                name: name.into_owned(),
                mode: None,
                time: seconds(std::fs::metadata(path)?.modified()),
                what: What::File(data.len() as u64, &mut &data[..]),
            })?;
        }
    }
    Ok(())
}

/// Days since 1970.
fn day_number(y: i64, m: i64, d: i64) -> i64 {
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let (era, of_era) = (y.div_euclid(400), y.rem_euclid(400));
    let day = of_era * 365 + of_era / 4 - of_era / 100 + (153 * m + 2) / 5 + d - 1;
    era * 146_097 + day - 719_468
}

/// Year, month and day of a day since 1970.
fn day(number: i64) -> (i64, u8, u8) {
    let z = number + 719_468;
    let (era, of_era) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let days = of_era - (365 * year + year / 4 - year / 100);
    let m = (5 * days + 2) / 153;
    let d = (days - (153 * m + 2) / 5 + 1) as u8;
    let (m, next) = if m < 10 { (m + 3, 0) } else { (m - 9, 1) };
    (year + era * 400 + next, m as u8, d)
}

/// A tar's compression, which has to be ended by name.
enum Packer {
    Plain(BufWriter<File>),
    Gzip(flate2::write::GzEncoder<BufWriter<File>>),
    Bzip2(bzip2::write::BzEncoder<BufWriter<File>>),
    Xz(Box<lzma_rust2::XzWriter<BufWriter<File>>>),
}

fn packer(file: File, id: &str) -> io::Result<Packer> {
    let file = BufWriter::new(file);
    Ok(match id {
        "tar" => Packer::Plain(file),
        "tar.gz" => Packer::Gzip(flate2::write::GzEncoder::new(file, Default::default())),
        "tar.bz2" => Packer::Bzip2(bzip2::write::BzEncoder::new(file, Default::default())),
        "tar.xz" => {
            let options = lzma_rust2::XzOptions::with_preset(6);
            Packer::Xz(Box::new(lzma_rust2::XzWriter::new(file, options)?))
        }
        _ => return Err(io::Error::other("no such format")),
    })
}

impl Packer {
    fn copy(mut self, from: &mut dyn Read) -> io::Result<()> {
        io::copy(from, &mut self)?;
        self.finish()
    }

    fn finish(self) -> io::Result<()> {
        match self {
            Packer::Plain(w) => w,
            Packer::Gzip(w) => w.finish()?,
            Packer::Bzip2(w) => w.finish()?,
            Packer::Xz(w) => w.finish()?,
        }
        .flush()
    }
}

impl Write for Packer {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match self {
            Packer::Plain(w) => w.write(data),
            Packer::Gzip(w) => w.write(data),
            Packer::Bzip2(w) => w.write(data),
            Packer::Xz(w) => w.write(data),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Packer::Plain(w) => w.flush(),
            Packer::Gzip(w) => w.flush(),
            Packer::Bzip2(w) => w.flush(),
            Packer::Xz(w) => w.flush(),
        }
    }
}

/// The archive being made.
enum Sink {
    Zip(Box<zip::ZipWriter<BufWriter<File>>>),
    Tar(Box<tar::Builder<Packer>>),
    Seven(Box<sevenz_rust2::ArchiveWriter<File>>),
}

impl Sink {
    fn new(file: File, id: &str) -> io::Result<Sink> {
        Ok(match id {
            "zip" => Sink::Zip(Box::new(zip::ZipWriter::new(BufWriter::new(file)))),
            "7z" => {
                let writer = sevenz_rust2::ArchiveWriter::new(file).map_err(io::Error::other)?;
                Sink::Seven(Box::new(writer))
            }
            _ => Sink::Tar(Box::new(tar::Builder::new(packer(file, id)?))),
        })
    }

    fn take(&mut self, entry: Entry, watch: &mut Watch) -> io::Result<()> {
        let is_folder = matches!(entry.what, What::Folder);
        // No name may reach outside the folder it is unpacked in.
        let name = entry
            .name
            .split('/')
            .filter(|p| !matches!(*p, "" | "." | ".."))
            .collect::<Vec<_>>()
            .join("/");
        if name.is_empty() {
            return Ok(());
        }
        let mode = entry.mode.unwrap_or(if is_folder { 0o755 } else { 0o644 });
        match self {
            Sink::Zip(zip) => {
                let size = match &entry.what {
                    What::File(size, _) => *size,
                    _ => 0,
                };
                let mut options = zip::write::SimpleFileOptions::default()
                    .unix_permissions(mode)
                    .large_file(size >= u64::from(u32::MAX) - 65_536);
                if let Some(time) = entry.time {
                    let (y, m, d) = day((time / 86_400) as i64);
                    let clock = |per: u64, of: u64| (time / per % of) as u8;
                    // Zips start in 1980.
                    let time = u16::try_from(y).ok().and_then(|y| {
                        let (h, min, s) = (clock(3600, 24), clock(60, 60), clock(1, 60));
                        zip::DateTime::from_date_and_time(y, m, d, h, min, s).ok()
                    });
                    options = options.last_modified_time(time.unwrap_or_default());
                }
                match entry.what {
                    What::Folder => zip.add_directory(name, options).map_err(io::Error::other)?,
                    What::Link(to) => zip
                        .add_symlink(name, to, options)
                        .map_err(io::Error::other)?,
                    What::File(_, from) => {
                        zip.start_file(name, options).map_err(io::Error::other)?;
                        io::copy(&mut watch.over(from), zip)?;
                    }
                }
            }
            Sink::Tar(tar) => {
                let mut header = tar::Header::new_gnu();
                header.set_mode(mode);
                header.set_mtime(entry.time.unwrap_or(0));
                header.set_size(0);
                match entry.what {
                    What::Folder => {
                        header.set_entry_type(tar::EntryType::Directory);
                        tar.append_data(&mut header, format!("{name}/"), io::empty())?;
                    }
                    What::Link(to) => {
                        header.set_entry_type(tar::EntryType::Symlink);
                        tar.append_link(&mut header, name, to)?;
                    }
                    What::File(size, from) => {
                        header.set_size(size);
                        let mut from = watch.over(from.take(size));
                        let before = from.0.done;
                        tar.append_data(&mut header, &name, &mut from)?;
                        // A file that shrank would garble all that follows.
                        if from.0.done - before != size {
                            return Err(io::Error::other(format!("{name} changed meanwhile")));
                        }
                    }
                }
            }
            Sink::Seven(seven) => {
                let mut made = if is_folder {
                    sevenz_rust2::ArchiveEntry::new_directory(&name)
                } else {
                    sevenz_rust2::ArchiveEntry::new_file(&name)
                };
                if let Some(time) = entry.time {
                    let time = UNIX_EPOCH + std::time::Duration::from_secs(time);
                    if let Ok(time) = time.try_into() {
                        made.last_modified_date = time;
                        made.has_last_modified_date = true;
                    }
                }
                let pushed = match entry.what {
                    What::Folder => seven.push_archive_entry(made, None::<io::Empty>),
                    What::Link(_) => {
                        return Err(io::Error::other(format!(
                        "{name} is a link, which 7-Zip files cannot hold here; choose ZIP or TAR"
                    )))
                    }
                    What::File(_, from) => seven.push_archive_entry(made, Some(watch.over(from))),
                };
                pushed.map_err(io::Error::other)?;
            }
        }
        Ok(())
    }

    fn finish(self) -> io::Result<()> {
        match self {
            Sink::Zip(zip) => zip.finish().map_err(io::Error::other)?.flush(),
            Sink::Tar(tar) => tar.into_inner()?.finish(),
            Sink::Seven(seven) => seven.finish()?.flush(),
        }
    }
}
