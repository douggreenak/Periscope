//! C interface used by the macOS and Windows front ends.
//! `core/include/periscope.h` documents it.

use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::Arc;

use crate::{kind_of, Error, Folder, Image, Loader, MediaKind, Package, PixelOrder, Sort, Update};

pub struct PsFolder {
    paths: Vec<CString>,
    index: usize,
}

pub struct PsImage(Arc<Image>);

/// # Safety
/// `path` must be null or a NUL-terminated string.
unsafe fn to_path<'a>(path: *const c_char) -> Option<&'a Path> {
    if path.is_null() {
        return None;
    }
    CStr::from_ptr(path).to_str().ok().map(Path::new)
}

#[no_mangle]
pub unsafe extern "C" fn ps_folder_open(path: *const c_char) -> *mut PsFolder {
    ps_folder_open_sorted(path, 0, 0)
}

/// `sort`: 0 = name, 1 = date changed, 2 = size.
#[no_mangle]
pub unsafe extern "C" fn ps_folder_open_sorted(
    path: *const c_char,
    sort: i32,
    descending: i32,
) -> *mut PsFolder {
    let sort = match sort {
        1 => Sort::Date,
        2 => Sort::Size,
        _ => Sort::Name,
    };
    let open = |p| Folder::open_sorted(p, sort, descending != 0).ok();
    let Some(folder) = to_path(path).and_then(open) else {
        return ptr::null_mut();
    };
    let mut paths = Vec::with_capacity(folder.files.len());
    let mut index = 0;
    for (i, file) in folder.files.iter().enumerate() {
        // Names that are not valid Unicode cannot cross this interface.
        if let Some(Ok(c)) = file.to_str().map(CString::new) {
            if i == folder.index {
                index = paths.len();
            }
            paths.push(c);
        }
    }
    Box::into_raw(Box::new(PsFolder { paths, index }))
}

#[no_mangle]
pub unsafe extern "C" fn ps_folder_count(folder: *const PsFolder) -> usize {
    folder.as_ref().map_or(0, |f| f.paths.len())
}

#[no_mangle]
pub unsafe extern "C" fn ps_folder_index(folder: *const PsFolder) -> usize {
    folder.as_ref().map_or(0, |f| f.index)
}

#[no_mangle]
pub unsafe extern "C" fn ps_folder_path(folder: *const PsFolder, i: usize) -> *const c_char {
    folder
        .as_ref()
        .and_then(|f| f.paths.get(i))
        .map_or(ptr::null(), |p| p.as_ptr())
}

#[no_mangle]
pub unsafe extern "C" fn ps_folder_free(folder: *mut PsFolder) {
    if !folder.is_null() {
        drop(Box::from_raw(folder));
    }
}

/// 0 = not media, 1 = image, 2 = video.
#[no_mangle]
pub unsafe extern "C" fn ps_kind(path: *const c_char) -> i32 {
    match to_path(path).and_then(kind_of) {
        Some(MediaKind::Image) => 1,
        Some(MediaKind::Video) => 2,
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn ps_loader_new(bgra: i32) -> *mut Loader {
    let order = if bgra != 0 {
        PixelOrder::Bgra
    } else {
        PixelOrder::Rgba
    };
    Box::into_raw(Box::new(Loader::new(order)))
}

#[no_mangle]
pub unsafe extern "C" fn ps_loader_free(loader: *mut Loader) {
    if !loader.is_null() {
        drop(Box::from_raw(loader));
    }
}

/// Status: 0 = ok, 1 = unsupported (try the platform's decoder), 2 = failed.
#[no_mangle]
pub unsafe extern "C" fn ps_loader_load(
    loader: *const Loader,
    path: *const c_char,
    status: *mut i32,
) -> *mut PsImage {
    let (code, image) = match (loader.as_ref(), to_path(path)) {
        (Some(loader), Some(path)) => match loader.load(path) {
            Ok(image) => (0, Box::into_raw(Box::new(PsImage(image)))),
            Err(Error::Unsupported) => (1, ptr::null_mut()),
            Err(Error::Failed(_)) => (2, ptr::null_mut()),
        },
        _ => (2, ptr::null_mut()),
    };
    if let Some(status) = status.as_mut() {
        *status = code;
    }
    image
}

/// A cached small picture, `max` pixels on its long side. Status as for load.
#[no_mangle]
pub unsafe extern "C" fn ps_loader_thumbnail(
    loader: *const Loader,
    path: *const c_char,
    max: u32,
    status: *mut i32,
) -> *mut PsImage {
    let (code, image) = match (loader.as_ref(), to_path(path)) {
        (Some(loader), Some(path)) => match loader.thumbnail(path, max) {
            Ok(image) => (0, Box::into_raw(Box::new(PsImage(image)))),
            Err(Error::Unsupported) => (1, ptr::null_mut()),
            Err(Error::Failed(_)) => (2, ptr::null_mut()),
        },
        _ => (2, ptr::null_mut()),
    };
    if let Some(status) = status.as_mut() {
        *status = code;
    }
    image
}

/// 1 if `ps_loader_load` would return at once.
#[no_mangle]
pub unsafe extern "C" fn ps_loader_is_cached(loader: *const Loader, path: *const c_char) -> i32 {
    match (loader.as_ref(), to_path(path)) {
        (Some(loader), Some(path)) => loader.is_cached(path) as i32,
        _ => 0,
    }
}

/// The preview stored in the file, or null.
#[no_mangle]
pub unsafe extern "C" fn ps_loader_preview(
    loader: *const Loader,
    path: *const c_char,
) -> *mut PsImage {
    match (loader.as_ref(), to_path(path)) {
        (Some(loader), Some(path)) => loader.preview(path).map_or(ptr::null_mut(), |image| {
            Box::into_raw(Box::new(PsImage(Arc::new(image))))
        }),
        _ => ptr::null_mut(),
    }
}

/// File details as lines of "label<TAB>value". Free with `ps_string_free`.
#[no_mangle]
pub unsafe extern "C" fn ps_info(path: *const c_char) -> *mut c_char {
    let Some(path) = to_path(path) else {
        return ptr::null_mut();
    };
    let rows = std::panic::catch_unwind(|| crate::info(path)).unwrap_or_default();
    let text: String = rows
        .iter()
        .map(|(label, value)| format!("{label}\t{}\n", value.replace('\0', "")))
        .collect();
    CString::new(text).map_or(ptr::null_mut(), CString::into_raw)
}

/// Looks for a release newer than `current`. status: 0 = none, 1 = one is
/// returned as "version<TAB>url<TAB>size<TAB>sha256", 2 = failed, with why.
/// `package`: 0 = deb, 1 = Linux tar, 2 = dmg, 3 = Windows setup, 4 = zip.
/// Blocks. Free the text with `ps_string_free`.
#[no_mangle]
pub unsafe extern "C" fn ps_update_check(
    current: *const c_char,
    package: i32,
    status: *mut i32,
) -> *mut c_char {
    let package = match package {
        0 => Package::Deb,
        1 => Package::LinuxTar,
        2 => Package::MacDmg,
        3 => Package::WindowsSetup,
        _ => Package::WindowsZip,
    };
    let current = text_of(current).unwrap_or_default();
    let (code, text) = match crate::check_for_update(current, package) {
        Ok(None) => (0, String::new()),
        Ok(Some(u)) => (
            1,
            format!("{}\t{}\t{}\t{}", u.version, u.url, u.size, u.sha256),
        ),
        Err(e) => (2, e),
    };
    if let Some(status) = status.as_mut() {
        *status = code;
    }
    c_text(text)
}

/// Gets bytes done and in all; return 0 to give up.
pub type PsProgress = Option<unsafe extern "C" fn(*mut c_void, u64, u64) -> i32>;

/// Downloads what `ps_update_check` found into `folder`. status: 0 = ok, with
/// the file's path, 2 = failed, with why. Blocks; `progress` is called on the
/// same thread.
#[no_mangle]
pub unsafe extern "C" fn ps_update_download(
    update: *const c_char,
    folder: *const c_char,
    progress: PsProgress,
    context: *mut c_void,
    status: *mut i32,
) -> *mut c_char {
    let fields: Vec<&str> = text_of(update).unwrap_or_default().split('\t').collect();
    let result = match (fields.as_slice(), to_path(folder)) {
        ([version, url, size, sha256], Some(folder)) => {
            let update = Update {
                version: version.to_string(),
                url: url.to_string(),
                size: size.parse().unwrap_or(0),
                sha256: sha256.to_string(),
            };
            crate::download_update(&update, folder, &mut |done, total| {
                progress.is_none_or(|report| report(context, done, total) != 0)
            })
        }
        _ => Err("nothing to download".to_string()),
    };
    let (code, text) = match result {
        Ok(path) => (0, path.to_string_lossy().into_owned()),
        Err(e) => (2, e),
    };
    if let Some(status) = status.as_mut() {
        *status = code;
    }
    c_text(text)
}

unsafe fn text_of<'a>(text: *const c_char) -> Option<&'a str> {
    if text.is_null() {
        return None;
    }
    CStr::from_ptr(text).to_str().ok()
}

fn c_text(text: String) -> *mut c_char {
    CString::new(text.replace('\0', "")).map_or(ptr::null_mut(), CString::into_raw)
}

#[no_mangle]
pub unsafe extern "C" fn ps_string_free(text: *mut c_char) {
    if !text.is_null() {
        drop(CString::from_raw(text));
    }
}

#[no_mangle]
pub unsafe extern "C" fn ps_loader_prefetch(
    loader: *const Loader,
    paths: *const *const c_char,
    count: usize,
) {
    let Some(loader) = loader.as_ref() else {
        return;
    };
    if paths.is_null() {
        return;
    }
    let paths: Vec<PathBuf> = std::slice::from_raw_parts(paths, count)
        .iter()
        .filter_map(|&p| to_path(p).map(Path::to_path_buf))
        .collect();
    loader.prefetch(paths);
}

#[no_mangle]
pub unsafe extern "C" fn ps_image_width(image: *const PsImage) -> u32 {
    image.as_ref().map_or(0, |i| i.0.width)
}

#[no_mangle]
pub unsafe extern "C" fn ps_image_height(image: *const PsImage) -> u32 {
    image.as_ref().map_or(0, |i| i.0.height)
}

#[no_mangle]
pub unsafe extern "C" fn ps_image_frame_count(image: *const PsImage) -> usize {
    image.as_ref().map_or(0, |i| i.0.frames.len())
}

#[no_mangle]
pub unsafe extern "C" fn ps_image_pixels(image: *const PsImage, frame: usize) -> *const u8 {
    image
        .as_ref()
        .and_then(|i| i.0.frames.get(frame))
        .map_or(ptr::null(), |f| f.pixels.as_ptr())
}

#[no_mangle]
pub unsafe extern "C" fn ps_image_delay_ms(image: *const PsImage, frame: usize) -> u32 {
    image
        .as_ref()
        .and_then(|i| i.0.frames.get(frame))
        .map_or(0, |f| f.delay_ms)
}

#[no_mangle]
pub unsafe extern "C" fn ps_image_free(image: *mut PsImage) {
    if !image.is_null() {
        drop(Box::from_raw(image));
    }
}
