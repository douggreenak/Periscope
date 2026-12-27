//! C interface used by the macOS and Windows front ends.
//! `core/include/periscope.h` documents it.

use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::{Arc, Mutex};

use crate::Frame;
use crate::{Editor, Sheet, Table};

use crate::{kind_of, Error, Folder, Image, Loader, Package, PixelOrder, Scene, Sort, Update};

pub struct PsFolder {
    paths: Vec<CString>,
    index: usize,
}

pub struct PsImage(Arc<Image>);

/// # Safety
/// `path` must be null or a NUL-terminated string.
unsafe fn to_str<'a>(text: *const c_char) -> Option<&'a str> {
    if text.is_null() {
        return None;
    }
    CStr::from_ptr(text).to_str().ok()
}

unsafe fn to_path<'a>(path: *const c_char) -> Option<&'a Path> {
    if path.is_null() {
        return None;
    }
    CStr::from_ptr(path).to_str().ok().map(Path::new)
}

#[no_mangle]
pub unsafe extern "C" fn ps_folder_open(path: *const c_char) -> *mut PsFolder {
    ps_folder_open_sorted(path, 0, 0, 0)
}

/// Whether folders opened from now on list hidden files.
#[no_mangle]
pub extern "C" fn ps_show_hidden(show: i32) {
    crate::show_hidden(show != 0);
}

/// Groups of file types, a line each: a name, then extensions, with tabs between.
#[no_mangle]
pub extern "C" fn ps_type_groups() -> *mut c_char {
    let line = |(name, types): &crate::Group| format!("{name}\t{}", types.join("\t"));
    let lines: Vec<String> = crate::GROUPS.iter().map(line).collect();
    CString::new(lines.join("\n")).map_or(ptr::null_mut(), CString::into_raw)
}

/// `sort`: 0 = name, 1 = date changed, 2 = size. `media_only` keeps just
/// photos and videos.
#[no_mangle]
pub unsafe extern "C" fn ps_folder_open_sorted(
    path: *const c_char,
    sort: i32,
    descending: i32,
    media_only: i32,
) -> *mut PsFolder {
    let sort = match sort {
        1 => Sort::Date,
        2 => Sort::Size,
        _ => Sort::Name,
    };
    let open = |p| Folder::open_sorted(p, sort, descending != 0, media_only != 0).ok();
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

/// 1 = picture, 2 = video, 3 = audio, 4 = text, 5 = folder; 0 = bad path.
#[no_mangle]
pub unsafe extern "C" fn ps_kind(path: *const c_char) -> i32 {
    to_path(path).map_or(0, |p| kind_of(p) as i32)
}

/// What to show for a text file or anything with no better view. Blocks. Free
/// with `ps_string_free`.
#[no_mangle]
pub unsafe extern "C" fn ps_text(path: *const c_char) -> *mut c_char {
    let Some(path) = to_path(path) else {
        return ptr::null_mut();
    };
    c_text(crate::text(path))
}

/// A spreadsheet held open; null if the file is not one that can be read.
/// Blocks. Free with `ps_table_free`.
#[no_mangle]
pub unsafe extern "C" fn ps_table_open(path: *const c_char) -> *mut Table {
    to_path(path)
        .and_then(crate::table)
        .map_or(ptr::null_mut(), |t| Box::into_raw(Box::new(t)))
}

#[no_mangle]
pub unsafe extern "C" fn ps_table_free(table: *mut Table) {
    if !table.is_null() {
        drop(Box::from_raw(table));
    }
}

unsafe fn sheet<'a>(table: *const Table, i: usize) -> Option<&'a Sheet> {
    table.as_ref()?.sheets.get(i)
}

#[no_mangle]
pub unsafe extern "C" fn ps_table_sheets(table: *const Table) -> usize {
    table.as_ref().map_or(0, |t| t.sheets.len())
}

/// Empty for a file that has no named sheets. Free with `ps_string_free`.
#[no_mangle]
pub unsafe extern "C" fn ps_table_name(table: *const Table, i: usize) -> *mut c_char {
    c_text(sheet(table, i).map_or_else(String::new, |s| s.name.replace('\0', "")))
}

#[no_mangle]
pub unsafe extern "C" fn ps_table_rows(table: *const Table, i: usize) -> usize {
    sheet(table, i).map_or(0, |s| s.rows.len())
}

#[no_mangle]
pub unsafe extern "C" fn ps_table_columns(table: *const Table, i: usize) -> usize {
    sheet(table, i).map_or(0, |s| s.widths.len())
}

/// 1 if rows or columns were left out.
#[no_mangle]
pub unsafe extern "C" fn ps_table_cut(table: *const Table, i: usize) -> i32 {
    sheet(table, i).is_some_and(|s| s.cut) as i32
}

/// The width of a column, in characters.
#[no_mangle]
pub unsafe extern "C" fn ps_table_width(table: *const Table, i: usize, column: usize) -> u32 {
    sheet(table, i)
        .and_then(|s| s.widths.get(column))
        .map_or(0, |&w| w.into())
}

/// The cells of a row with tabs between, each number or date led by the byte 1.
/// Free with `ps_string_free`.
#[no_mangle]
pub unsafe extern "C" fn ps_table_row(table: *const Table, i: usize, row: usize) -> *mut c_char {
    let mut out = String::new();
    let cells = sheet(table, i).and_then(|s| s.rows.get(row));
    for (column, value) in cells.into_iter().flatten().enumerate() {
        if column > 0 {
            out.push('\t');
        }
        if value.number {
            out.push('\u{1}');
        }
        out.push_str(&value.text);
    }
    c_text(out)
}

/// A document as RTF, in white letters if `dark`; null if the file is not one
/// that can be set out. Blocks. Free with `ps_string_free`.
#[no_mangle]
pub unsafe extern "C" fn ps_document_rtf(path: *const c_char, dark: i32) -> *mut c_char {
    to_path(path)
        .and_then(crate::document)
        .map_or(ptr::null_mut(), |d| c_text(d.rtf(dark != 0)))
}

/// Whether the file is a model, a drawing or a PDF, for `ps_scene_open`.
#[no_mangle]
pub unsafe extern "C" fn ps_scene_is_for(path: *const c_char) -> i32 {
    to_path(path).is_some_and(Scene::is_for) as i32
}

/// Opens a model or a PDF to draw on demand; null if it is neither or is
/// damaged. Blocks. Use from one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn ps_scene_open(path: *const c_char) -> *mut Scene {
    to_path(path)
        .and_then(|p| Scene::open(p).ok())
        .map_or(ptr::null_mut(), |s| Box::into_raw(Box::new(s)))
}

#[no_mangle]
pub unsafe extern "C" fn ps_scene_free(scene: *mut Scene) {
    if !scene.is_null() {
        drop(Box::from_raw(scene));
    }
}

/// Pages in a PDF; 0 for a model.
#[no_mangle]
pub unsafe extern "C" fn ps_scene_pages(scene: *const Scene) -> usize {
    scene.as_ref().map_or(0, Scene::pages)
}

/// Turns picture pixels to the order asked for.
fn scene_image(result: Result<Image, Error>, bgra: i32) -> *mut PsImage {
    let Ok(mut image) = result else {
        return ptr::null_mut();
    };
    if bgra != 0 {
        for frame in &mut image.frames {
            for pixel in frame.pixels.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
        }
    }
    unsafe { give(Arc::new(image)) }
}

/// A PDF page, `long` pixels on its long side.
#[no_mangle]
pub unsafe extern "C" fn ps_scene_page(
    scene: *const Scene,
    index: usize,
    long: u32,
    bgra: i32,
) -> *mut PsImage {
    match scene.as_ref() {
        Some(scene) => scene_image(scene.page(index, long), bgra),
        None => ptr::null_mut(),
    }
}

/// A model turned by `yaw` and `pitch` (radians) on a transparent background;
/// `zoom` 1 fits it.
#[no_mangle]
pub unsafe extern "C" fn ps_scene_view(
    scene: *const Scene,
    yaw: f32,
    pitch: f32,
    zoom: f32,
    width: u32,
    height: u32,
    bgra: i32,
) -> *mut PsImage {
    match scene.as_ref() {
        Some(scene) => scene_image(scene.view(yaw, pitch, zoom, width, height), bgra),
        None => ptr::null_mut(),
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

/// The last file that could not be read, and what was said of it.
static FAILED: Mutex<Option<(PathBuf, String)>> = Mutex::new(None);

/// Why `path` is not shown, as a sentence for the user. Free with
/// ps_string_free.
#[no_mangle]
pub unsafe extern "C" fn ps_explain(path: *const c_char) -> *mut c_char {
    let Some(path) = to_path(path) else {
        return ptr::null_mut();
    };
    let last = FAILED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let why = last.filter(|(of, _)| of == path).map(|(_, why)| why);
    c_text(crate::explain(path, why.as_deref()))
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
            Err(Error::Failed(why)) => {
                *FAILED.lock().unwrap_or_else(|e| e.into_inner()) = Some((path.into(), why));
                (2, ptr::null_mut())
            }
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

unsafe fn give(image: Arc<Image>) -> *mut PsImage {
    Box::into_raw(Box::new(PsImage(image)))
}

/// A picture ready to show right now, or null. `complete` is set to 1 when
/// there is nothing more to load.
#[no_mangle]
pub unsafe extern "C" fn ps_loader_quick_ready(
    loader: *const Loader,
    path: *const c_char,
    complete: *mut i32,
) -> *mut PsImage {
    let ready = match (loader.as_ref(), to_path(path)) {
        (Some(loader), Some(path)) => loader.quick_ready(path),
        _ => None,
    };
    let Some((image, all)) = ready else {
        return ptr::null_mut();
    };
    if let Some(complete) = complete.as_mut() {
        *complete = all as i32;
    }
    give(image)
}

/// A screen-sized picture, made if need be. Blocks. Status as for load.
#[no_mangle]
pub unsafe extern "C" fn ps_loader_quick(
    loader: *const Loader,
    path: *const c_char,
    status: *mut i32,
    complete: *mut i32,
) -> *mut PsImage {
    let result = match (loader.as_ref(), to_path(path)) {
        (Some(loader), Some(path)) => loader.quick(path),
        _ => Err(Error::Failed("bad arguments".into())),
    };
    let (code, image) = match result {
        Ok((image, all)) => {
            if let Some(complete) = complete.as_mut() {
                *complete = all as i32;
            }
            (0, give(image))
        }
        Err(Error::Unsupported) => (1, ptr::null_mut()),
        Err(Error::Failed(_)) => (2, ptr::null_mut()),
    };
    if let Some(status) = status.as_mut() {
        *status = code;
    }
    image
}

/// A picture made by the system's decoder, from `width * height * 4` bytes of
/// premultiplied pixels in the loader's order.
#[no_mangle]
pub unsafe extern "C" fn ps_image_new(width: u32, height: u32, pixels: *const u8) -> *mut PsImage {
    let size = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .filter(|&n| n > 0 && n <= 1 << 29);
    let Some(size) = size.filter(|_| !pixels.is_null()) else {
        return ptr::null_mut();
    };
    give(Arc::new(Image {
        width,
        height,
        frames: vec![Frame {
            pixels: std::slice::from_raw_parts(pixels, size).to_vec(),
            delay_ms: 0,
        }],
    }))
}

/// Returns a picture from `ps_image_new`, or null.
pub type PsFallback = Option<unsafe extern "C" fn(*const c_char, u32) -> *mut PsImage>;

/// Sets the decoder used for quick pictures the core cannot make.
#[no_mangle]
pub unsafe extern "C" fn ps_loader_set_fallback(loader: *const Loader, fallback: PsFallback) {
    let (Some(loader), Some(fallback)) = (loader.as_ref(), fallback) else {
        return;
    };
    loader.set_fallback(Box::new(move |path, max| {
        let path = CString::new(path.to_str()?).ok()?;
        let image = fallback(path.as_ptr(), max);
        (!image.is_null()).then(|| {
            let image = Box::from_raw(image).0;
            Arc::try_unwrap(image).unwrap_or_else(|shared| (*shared).clone())
        })
    }));
}

/// Lets go of every picture kept, for an app that stays open out of sight.
#[no_mangle]
pub unsafe extern "C" fn ps_loader_rest(loader: *const Loader) {
    if let Some(loader) = loader.as_ref() {
        loader.rest();
    }
}

/// Replaces the list of quick pictures to make, most urgent first.
#[no_mangle]
pub unsafe extern "C" fn ps_loader_read_ahead(
    loader: *const Loader,
    paths: *const *const c_char,
    count: usize,
) {
    if let Some(loader) = loader.as_ref() {
        loader.read_ahead(path_list(paths, count));
    }
}

unsafe fn path_list(paths: *const *const c_char, count: usize) -> Vec<PathBuf> {
    if paths.is_null() {
        return Vec::new();
    }
    std::slice::from_raw_parts(paths, count)
        .iter()
        .filter_map(|&p| to_path(p).map(Path::to_path_buf))
        .collect()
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

/// The formats a file can be saved in, as lines of "id<TAB>name<TAB>bytes to
/// download first". Reads a little of the file.
#[no_mangle]
pub unsafe extern "C" fn ps_export_targets(path: *const c_char) -> *mut c_char {
    let targets = to_path(path).map(crate::targets).unwrap_or_default();
    let lines: Vec<String> = targets
        .iter()
        .map(|t| format!("{}\t{}\t{}", t.id, t.name, t.download))
        .collect();
    c_text(lines.join("\n"))
}

/// Saves `path` in `folder` as the format `id`. status: 0 = ok, with the new
/// file's path, 2 = failed, with why. Blocks; `progress` is called on the same
/// thread, out of 1000.
#[no_mangle]
pub unsafe extern "C" fn ps_export(
    loader: *const Loader,
    path: *const c_char,
    id: *const c_char,
    folder: *const c_char,
    progress: PsProgress,
    context: *mut c_void,
    status: *mut i32,
) -> *mut c_char {
    let result = match (loader.as_ref(), to_path(path), text_of(id), to_path(folder)) {
        (Some(loader), Some(path), Some(id), Some(folder)) => {
            loader.export(path, id, folder, &mut |done| {
                progress.is_none_or(|report| report(context, (done * 1000.0) as u64, 1000) != 0)
            })
        }
        _ => Err("nothing to export".to_string()),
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

/// A copy of a video or sound that this system can play. Status, progress and
/// blocking as for `ps_export`.
#[no_mangle]
pub unsafe extern "C" fn ps_playable(
    path: *const c_char,
    progress: PsProgress,
    context: *mut c_void,
    status: *mut i32,
) -> *mut c_char {
    let result = match to_path(path) {
        Some(path) => crate::playable(path, &mut |done| {
            progress.is_none_or(|report| report(context, (done * 1000.0) as u64, 1000) != 0)
        }),
        None => Err("nothing to play".to_string()),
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

/// Bytes `ps_playable` downloads the first time: 0 if none, -1 if it cannot.
#[no_mangle]
pub extern "C" fn ps_playable_download() -> i64 {
    crate::playable_download().map_or(-1, |size| size as i64)
}

/// How many exports are under way.
#[no_mangle]
pub unsafe extern "C" fn ps_exporting(loader: *const Loader) -> usize {
    loader.as_ref().map_or(0, Loader::exporting)
}

/// Stops them all, for the app to close.
#[no_mangle]
pub unsafe extern "C" fn ps_export_stop(loader: *const Loader) {
    if let Some(loader) = loader.as_ref() {
        loader.stop_exports();
    }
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
    if let Some(loader) = loader.as_ref() {
        loader.prefetch(path_list(paths, count));
    }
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

// Editing. Where `ok` comes back false, the string says why.

/// Whether to offer to edit `path`.
#[no_mangle]
pub unsafe extern "C" fn ps_editable(path: *const c_char) -> bool {
    to_path(path).is_some_and(crate::editable)
}

/// Opens `path` for editing, or returns null and puts the reason in `error`.
/// Free the editor with `ps_edit_free` and the reason with `ps_string_free`.
#[no_mangle]
pub unsafe extern "C" fn ps_edit_open(path: *const c_char, error: *mut *mut c_char) -> *mut Editor {
    let opened = match to_path(path) {
        Some(path) => Editor::open(path),
        None => Err("There is no file.".to_string()),
    };
    match opened {
        Ok(editor) => Box::into_raw(Box::new(editor)),
        Err(why) => {
            if !error.is_null() {
                *error = c_text(why.replace('\0', ""));
            }
            ptr::null_mut()
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn ps_edit_free(editor: *mut Editor) {
    if !editor.is_null() {
        drop(Box::from_raw(editor));
    }
}

/// 0 for text, 1 for a spreadsheet, 2 for a document of paragraphs.
#[no_mangle]
pub unsafe extern "C" fn ps_edit_kind(editor: *const Editor) -> u32 {
    editor.as_ref().map_or(0, |e| e.kind() as u32)
}

#[no_mangle]
pub unsafe extern "C" fn ps_edit_dirty(editor: *const Editor) -> bool {
    editor.as_ref().is_some_and(Editor::dirty)
}

#[no_mangle]
pub unsafe extern "C" fn ps_edit_note(editor: *const Editor) -> *mut c_char {
    c_text(editor.as_ref().map_or("", |e| e.note()).to_string())
}

#[no_mangle]
pub unsafe extern "C" fn ps_edit_text(editor: *const Editor) -> *mut c_char {
    c_text(editor.as_ref().map_or_else(String::new, Editor::text))
}

#[no_mangle]
pub unsafe extern "C" fn ps_edit_set_text(editor: *mut Editor, text: *const c_char) -> *mut c_char {
    match (editor.as_mut(), to_str(text)) {
        (Some(editor), Some(text)) => editor.set_text(text).err().map_or(ptr::null_mut(), c_text),
        _ => c_text("There is no file.".to_string()),
    }
}

unsafe fn answer(result: Result<String, String>, ok: *mut bool) -> *mut c_char {
    if !ok.is_null() {
        *ok = result.is_ok();
    }
    c_text(result.unwrap_or_else(|why| why).replace('\0', ""))
}

/// What to put in the box for a cell, or why it cannot be changed.
#[no_mangle]
pub unsafe extern "C" fn ps_edit_cell(
    editor: *mut Editor,
    sheet: *const c_char,
    row: usize,
    column: usize,
    ok: *mut bool,
) -> *mut c_char {
    let result = match (editor.as_mut(), to_str(sheet)) {
        (Some(editor), Some(sheet)) => editor.cell(sheet, row, column),
        _ => Err("There is no file.".to_string()),
    };
    answer(result, ok)
}

/// Sets a cell and returns how it now reads; a number is prefixed with \x01.
#[no_mangle]
pub unsafe extern "C" fn ps_edit_set_cell(
    editor: *mut Editor,
    sheet: *const c_char,
    row: usize,
    column: usize,
    text: *const c_char,
    ok: *mut bool,
) -> *mut c_char {
    let result = match (editor.as_mut(), to_str(sheet), to_str(text)) {
        (Some(editor), Some(sheet), Some(text)) => {
            editor.set_cell(sheet, row, column, text).map(|v| {
                let mark = if v.number { "\u{1}" } else { "" };
                format!("{mark}{}", v.text)
            })
        }
        _ => Err("There is no file.".to_string()),
    };
    answer(result, ok)
}

#[no_mangle]
pub unsafe extern "C" fn ps_edit_paragraphs(editor: *const Editor) -> usize {
    editor.as_ref().map_or(0, |e| e.paragraphs().len())
}

#[no_mangle]
pub unsafe extern "C" fn ps_edit_paragraph(editor: *const Editor, i: usize) -> *mut c_char {
    c_text(
        editor
            .as_ref()
            .map_or_else(String::new, |e| e.paragraph(i))
            .replace('\0', ""),
    )
}

/// 0 for body text, else the heading level.
#[no_mangle]
pub unsafe extern "C" fn ps_edit_heading(editor: *const Editor, i: usize) -> u8 {
    let paragraph = editor.as_ref().and_then(|e| e.paragraphs().get(i));
    paragraph.map_or(0, |p| p.heading)
}

/// Why a paragraph cannot be changed, or null if it can.
#[no_mangle]
pub unsafe extern "C" fn ps_edit_locked(editor: *const Editor, i: usize) -> *mut c_char {
    let paragraph = editor.as_ref().and_then(|e| e.paragraphs().get(i));
    paragraph
        .and_then(|p| p.locked.clone())
        .map_or(ptr::null_mut(), c_text)
}

/// Returns null, or why the paragraph was not changed.
#[no_mangle]
pub unsafe extern "C" fn ps_edit_set_paragraph(
    editor: *mut Editor,
    i: usize,
    text: *const c_char,
) -> *mut c_char {
    match (editor.as_mut(), to_str(text)) {
        (Some(editor), Some(text)) => editor
            .set_paragraph(i, text)
            .err()
            .map_or(ptr::null_mut(), c_text),
        _ => c_text("There is no file.".to_string()),
    }
}

/// Returns null, or why nothing was saved.
#[no_mangle]
pub unsafe extern "C" fn ps_edit_save(editor: *mut Editor) -> *mut c_char {
    match editor.as_mut() {
        Some(editor) => editor.save().err().map_or(ptr::null_mut(), c_text),
        None => c_text("There is no file.".to_string()),
    }
}
