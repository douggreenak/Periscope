//! Files drawn on demand: 3D models, which can be turned, and PDFs, which have
//! pages. Also the pictures made for fonts and design files.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::decode::{failed, read_capped, Error, Frame, Image};
use crate::format;
use crate::mesh::{is_model, Mesh};
use crate::previews;

/// The view a model opens with.
const YAW: f32 = 0.6;
const PITCH: f32 = 0.5;
const MAX_FONT: u64 = 64 * 1024 * 1024;
const MAX_PDF: u64 = 512 * 1024 * 1024;
/// The long side of a drawn page or model.
const LONG: u32 = 2048;

/// A model or document held open, to draw again as the view changes.
pub enum Scene {
    Model(Box<ModelScene>),
    Pages(Box<hayro::hayro_syntax::Pdf>),
    /// A comic: the archive, the pictures in it in order, and what has been
    /// unpacked so far.
    Comic(PathBuf, Vec<ComicPage>, Box<Mutex<Unpacked>>),
    Scan(Box<crate::djvu::Book>),
}

/// Where a page is: a name in a zip, or a place and size in the file itself.
pub enum ComicPage {
    Named(String),
    Placed(u64, u64),
    /// By number, in a RAR archive that packs them.
    Packed(usize),
    /// By name, in a 7z archive, which can only be read from the start.
    Seven(String),
}

#[derive(Default)]
pub struct Unpacked {
    rar: Option<rar_reader::Archive<std::io::BufReader<std::fs::File>>>,
    seven: HashMap<String, Vec<u8>>,
}

pub struct ModelScene(Mesh);

impl Scene {
    /// Whether `path` is a model or a document, for [`Scene::open`].
    pub fn is_for(path: &Path) -> bool {
        let format = format::of(path);
        matches!(
            format.as_str(),
            "pdf" | "cbz" | "cbr" | "cbt" | "cb7" | "djvu" | "djv"
        ) || is_model(&format)
    }

    pub fn open(path: &Path) -> Result<Scene, Error> {
        std::panic::catch_unwind(|| {
            let format = format::of(path);
            if is_model(&format) {
                Ok(Scene::Model(Box::new(ModelScene(Mesh::open(path)?))))
            } else if format == "pdf" {
                let data = read_capped(path, MAX_PDF)?;
                let pdf = hayro::hayro_syntax::Pdf::new(data)
                    .map_err(|_| failed("this PDF is damaged or password-protected"))?;
                Ok(Scene::Pages(Box::new(pdf)))
            } else if matches!(format.as_str(), "cbz" | "cbr" | "cbt" | "cb7") {
                let pages = comic(path, &format)?;
                Ok(Scene::Comic(path.to_path_buf(), pages, Box::default()))
            } else if matches!(format.as_str(), "djvu" | "djv") {
                let book = crate::djvu::Book::open(read_capped(path, MAX_PDF)?);
                let book = book.ok_or_else(|| failed("this DjVu file is damaged, or in pieces"))?;
                Ok(Scene::Scan(Box::new(book)))
            } else {
                Err(Error::Unsupported)
            }
        })
        .unwrap_or_else(|_| Err(failed("the reader crashed")))
    }

    /// Zero for a model.
    pub fn pages(&self) -> usize {
        match self {
            Scene::Model(_) => 0,
            Scene::Pages(pdf) => pdf.pages().len(),
            Scene::Comic(_, names, _) => names.len(),
            Scene::Scan(book) => book.pages(),
        }
    }

    /// Draws a model as turned, on a transparent background. `zoom` 1 fits.
    pub fn view(
        &self,
        yaw: f32,
        pitch: f32,
        zoom: f32,
        width: u32,
        height: u32,
    ) -> Result<Image, Error> {
        match self {
            Scene::Model(model) => {
                // The apps start from the usual view; drawings start flat on.
                let (yaw, pitch) = if model.0.flat {
                    (yaw - YAW, pitch - PITCH)
                } else {
                    (yaw, pitch)
                };
                Ok(model.0.render(yaw, pitch, zoom, width, height))
            }
            _ => Err(Error::Unsupported),
        }
    }

    /// Draws a page, or for a model the opening view, `long` pixels on the
    /// longer side.
    pub fn page(&self, index: usize, long: u32) -> Result<Image, Error> {
        let long = long.clamp(64, 4096);
        match self {
            Scene::Model(_) => self.view(YAW, PITCH, 1.0, long, long * 3 / 4),
            Scene::Pages(pdf) => {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| page(pdf, index, long)))
                    .unwrap_or_else(|_| Err(failed("the page could not be drawn")))
            }
            Scene::Scan(book) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                scanned(book, index, long)
            }))
            .unwrap_or_else(|_| Err(failed("the page could not be drawn"))),
            Scene::Comic(path, names, unpacked) => {
                let data = match names.get(index).ok_or_else(|| failed("no such page"))? {
                    ComicPage::Named(name) => {
                        let mut archive = open_zip(path)?;
                        crate::text::entry(&mut archive, name, MAX_PDF).map_err(failed)?
                    }
                    ComicPage::Placed(at, size) => {
                        use std::io::{Read, Seek, SeekFrom};
                        let mut file = std::fs::File::open(path).map_err(failed)?;
                        file.seek(SeekFrom::Start(*at)).map_err(failed)?;
                        let mut data = Vec::new();
                        file.take((*size).min(MAX_PDF))
                            .read_to_end(&mut data)
                            .map_err(failed)?;
                        data
                    }
                    page => unpack(path, page, index, unpacked)?,
                };
                std::panic::catch_unwind(|| crate::rasters::library(&data))
                    .unwrap_or(None)
                    .map(|p| crate::decode::finish(p, None))
                    .ok_or_else(|| failed("the page could not be drawn"))
                    .and_then(|p| crate::preview::shrink_first(&p, long))
            }
        }
    }
}

type Zip = zip::ZipArchive<std::io::BufReader<std::fs::File>>;

fn open_zip(path: &Path) -> Result<Zip, Error> {
    let file = std::fs::File::open(path).map_err(failed)?;
    zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(failed)
}

fn comic(path: &Path, format: &str) -> Result<Vec<ComicPage>, Error> {
    let mut pages: Vec<(String, ComicPage)> = match format {
        "cbz" => open_zip(path)?
            .file_names()
            .filter_map(Result::ok)
            .map(|n| (n.to_string(), ComicPage::Named(n.into_owned())))
            .collect(),
        "cbr" => {
            // Most comics are not packed further, which reads fastest.
            let plain: Vec<_> = crate::archives::rar_places(path)
                .into_iter()
                .map(|(n, at, size)| (n, ComicPage::Placed(at, size)))
                .collect();
            let all = rar(path).map_or(Vec::new(), |rar| {
                let files = rar.entries().iter().enumerate();
                files
                    .filter(|(_, e)| e.is_file() && !e.encrypted)
                    .map(|(i, e)| (e.name.replace('\\', "/"), ComicPage::Packed(i)))
                    .collect()
            });
            if all.len() > plain.len() {
                all
            } else {
                plain
            }
        }
        "cb7" => sevenz_rust2::Archive::open(path)
            .map_err(failed)?
            .files
            .iter()
            .filter(|f| !f.is_directory())
            .map(|f| (f.name().to_string(), ComicPage::Seven(f.name().to_string())))
            .collect(),
        _ => {
            let mut archive = tar::Archive::new(std::fs::File::open(path).map_err(failed)?);
            let entries = archive.entries().map_err(failed)?;
            entries
                .filter_map(Result::ok)
                .filter_map(|e| {
                    let name = e.path().ok()?.to_string_lossy().into_owned();
                    Some((name, ComicPage::Placed(e.raw_file_position(), e.size())))
                })
                .collect()
        }
    };
    pages.retain(|(n, _)| is_page(n));
    if pages.is_empty() {
        return Err(failed("there are no pictures in it that can be read"));
    }
    pages.sort_by(|a, b| crate::folder::natural_cmp(&a.0, &b.0));
    Ok(pages.into_iter().map(|p| p.1).collect())
}

fn is_page(name: &str) -> bool {
    let end = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let last = name.rsplit('/').next().unwrap_or(name);
    !name.starts_with("__MACOSX")
        && !last.starts_with('.')
        && matches!(
            end.as_str(),
            "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp"
        )
}

pub(crate) fn rar(path: &Path) -> Option<rar_reader::Archive<std::io::BufReader<std::fs::File>>> {
    let mut limits = rar_reader::Limits::default();
    limits.max_entry_size = MAX_PDF;
    rar_reader::Archive::open_path(path, limits).ok()
}

/// Whether a RAR archive has pages that only need unpacking.
pub(crate) fn packed(path: &Path) -> bool {
    rar(path).is_some_and(|rar| {
        rar.entries()
            .iter()
            .any(|e| e.is_file() && !e.encrypted && is_page(&e.name))
    })
}

fn unpack(
    path: &Path,
    page: &ComicPage,
    index: usize,
    unpacked: &Mutex<Unpacked>,
) -> Result<Vec<u8>, Error> {
    use std::io::Read;

    /// More than this is not kept, and the last pages are missing.
    const MAX_KEPT: usize = 2 * 1024 * 1024 * 1024;

    let mut held = unpacked.lock().unwrap_or_else(|e| e.into_inner());
    let name = match page {
        ComicPage::Packed(number) => {
            if held.rar.is_none() {
                held.rar = rar(path);
            }
            let rar = held.rar.as_mut().ok_or_else(|| failed("no archive"))?;
            return rar.extract_to_vec(*number).map_err(failed);
        }
        ComicPage::Seven(name) => name,
        _ => return Err(failed("no such page")),
    };
    if !held.seven.contains_key(name) {
        let mut archive = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::empty())
            .map_err(failed)?;
        let mut kept = 0;
        archive
            .for_each_entries(|entry, reader| {
                if !is_page(entry.name()) {
                    // What comes after it cannot be reached without reading it.
                    std::io::copy(reader, &mut std::io::sink())?;
                    return Ok(true);
                }
                let mut data = Vec::new();
                reader.take(MAX_PDF).read_to_end(&mut data)?;
                kept += data.len();
                let wanted = entry.name() == name;
                held.seven.insert(entry.name().to_string(), data);
                // The cover, for a small picture of it, needs no more than this.
                Ok(kept < MAX_KEPT && !(wanted && index == 0))
            })
            .map_err(failed)?;
    }
    let data = held.seven.get(name).cloned();
    data.ok_or_else(|| failed("the page could not be unpacked"))
}

fn scanned(book: &crate::djvu::Book, index: usize, long: u32) -> Result<Image, Error> {
    let (w, h, pixels) = book
        .page(index)
        .ok_or_else(|| failed("the page is damaged"))?;
    let (w, h) = (w as u32, h as u32);
    let mut page = image::RgbImage::from_raw(w, h, pixels).ok_or_else(|| failed("no pixels"))?;
    if w.max(h) > long {
        let size = |v: u32| (u64::from(v) * u64::from(long) / u64::from(w.max(h))).max(1) as u32;
        page = image::imageops::thumbnail(&page, size(w), size(h));
    }
    Ok(crate::decode::finish(
        image::DynamicImage::ImageRgb8(page),
        None,
    ))
}

fn page(pdf: &hayro::hayro_syntax::Pdf, index: usize, long: u32) -> Result<Image, Error> {
    use hayro::vello_cpu::color::palette::css::WHITE;

    let page = pdf
        .pages()
        .get(index)
        .ok_or_else(|| failed("no such page"))?;
    let (w, h) = page.render_dimensions();
    if !(w >= 1.0 && h >= 1.0 && w.is_finite() && h.is_finite()) {
        return Err(failed("the page has no size"));
    }
    let scale = long as f32 / w.max(h);
    let settings = hayro::PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: WHITE,
    };
    let pixmap = hayro::render(
        page,
        &hayro::RenderCache::new(),
        &Default::default(),
        &Default::default(),
        &settings,
    );
    let (width, height) = (u32::from(pixmap.width()), u32::from(pixmap.height()));
    Ok(Image {
        width,
        height,
        frames: vec![Frame {
            pixels: pixmap.data_as_u8_slice().to_vec(),
            delay_ms: 0,
        }],
    })
}

/// The picture for a file the core draws itself, or `None` if it is not one.
pub(crate) fn draw(path: &Path) -> Option<Result<Image, Error>> {
    let format = format::of(path);
    Some(match format.as_str() {
        "ttf" | "otf" | "ttc" | "woff" | "woff2" | "eot" => font(path),
        "pfb" | "pfa" => read_capped(path, MAX_FONT).and_then(|d| {
            let svg = crate::fonts::type1(&d).ok_or_else(|| failed("not a font this can read"))?;
            crate::decode::svg_from(svg.as_bytes(), path)
        }),
        "bdf" | "fon" | "fnt" => read_capped(path, MAX_FONT).and_then(|d| {
            let sample = if format::of(path) == "bdf" {
                crate::fonts::bdf(&d)
            } else {
                crate::fonts::fnt(&d)
            };
            let sample = sample.ok_or_else(|| failed("not a font this can read"))?;
            Ok(crate::decode::finish(sample, None))
        }),
        "swf" | "pict" | "pct" | "wpg" => read_capped(path, MAX_FONT).and_then(|d| {
            let svg = match format::of(path).as_str() {
                "swf" => crate::flash::svg(&d),
                "wpg" => crate::pict::wpg(&d),
                _ => crate::pict::pict(&d),
            };
            let svg = svg.ok_or_else(|| failed("there is nothing in it that can be drawn"))?;
            crate::decode::svg_from(svg.as_bytes(), path)
        }),
        "wmf" | "emf" | "wmz" | "emz" => {
            read_capped(path, MAX_FONT).and_then(|d| metafile(&d, path))
        }
        f if matches!(f, "pdf" | "cbz" | "cbr" | "cbt" | "cb7" | "djvu" | "djv") || is_model(f) => {
            Scene::open(path).and_then(|s| s.page(0, LONG))
        }
        f if previews::EXTENSIONS.contains(&f) => previews::draw(path, f),
        _ => return None,
    })
}

/// Metafiles, which come gzipped too.
pub(crate) fn metafile(data: &[u8], path: &Path) -> Result<Image, Error> {
    use std::io::Read;

    let mut unpacked = Vec::new();
    if data.starts_with(&[0x1f, 0x8b]) {
        let _ = flate2::read::GzDecoder::new(data)
            .take(MAX_FONT)
            .read_to_end(&mut unpacked);
    }
    let data = if unpacked.is_empty() { data } else { &unpacked };
    let svg = crate::metafile::svg(data).ok_or_else(|| failed("not a metafile this can read"))?;
    crate::decode::svg_from(svg.as_bytes(), path)
}

/// The ordinary font inside a web font, whose tables are compressed one by one.
pub(crate) fn unwrap_woff(data: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read;

    let long = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
    let count = u16::from_be_bytes(data.get(12..14)?.try_into().ok()?);
    let mut font = data.get(4..8)?.to_vec();
    font.extend(count.to_be_bytes());
    // Three search hints that readers work out for themselves.
    font.extend([0; 6]);
    let mut body = Vec::new();
    let start = 12 + usize::from(count) * 16;
    for i in 0..usize::from(count) {
        let entry = 44 + i * 20;
        let (at, packed, size) = (long(entry + 4)?, long(entry + 8)?, long(entry + 12)?);
        let table = data.get(at as usize..(at as usize).checked_add(packed as usize)?)?;
        font.extend_from_slice(data.get(entry..entry + 4)?);
        font.extend(long(entry + 16)?.to_be_bytes());
        font.extend(((start + body.len()) as u32).to_be_bytes());
        font.extend(size.to_be_bytes());
        if packed < size {
            flate2::read::ZlibDecoder::new(table)
                .take(MAX_FONT)
                .read_to_end(&mut body)
                .ok()?;
        } else {
            body.extend_from_slice(table);
        }
        if body.len() as u64 > MAX_FONT {
            return None;
        }
        body.resize(body.len().next_multiple_of(4), 0);
    }
    font.extend(body);
    Some(font)
}

/// A sample of a font.
fn font(path: &Path) -> Result<Image, Error> {
    use resvg::{tiny_skia, usvg};

    let mut fonts = usvg::fontdb::Database::new();
    let mut data = read_capped(path, MAX_FONT)?;
    if data.starts_with(b"wOFF") {
        data = unwrap_woff(&data).ok_or_else(|| failed("the font is damaged"))?;
    } else if let Some(font) = crate::fonts::unwrap(&data) {
        data = font;
    }
    fonts.load_font_data(data);
    let family = fonts
        .faces()
        .next()
        .and_then(|f| f.families.first())
        .map(|(name, _)| name.clone())
        .ok_or_else(|| failed("not a font this can read"))?;
    let escape = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('"', "&quot;")
    };
    let family = escape(&family);
    let mut svg = String::from(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="1600" height="1100"><rect width="1600" height="1100" fill="#fff"/>"##,
    );
    let lines = [
        (130, 90, family.as_str()),
        (280, 72, "ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
        (390, 72, "abcdefghijklmnopqrstuvwxyz"),
        (500, 72, "0123456789 !?&amp;@#$%()[]{}.,:;"),
        (660, 96, "The quick brown fox jumps"),
        (790, 64, "over the lazy dog. Sphinx of black quartz,"),
        (
            890,
            48,
            "judge my vow. Pack my box with five dozen liquor jugs.",
        ),
        (970, 32, "How vexingly quick daft zebras jump! 1234567890"),
    ];
    for (y, size, line) in lines {
        svg.push_str(&format!(
            r##"<text x="60" y="{y}" font-family="{family}" font-size="{size}" fill="#111">{line}</text>"##
        ));
    }
    svg.push_str("</svg>");
    // Only the font on show is offered, so no other can stand in for it.
    let fonts = usvg::FontdbResolver::new(move || fonts);
    let resolvers = usvg::Resolvers {
        font: &fonts,
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(&svg, &Default::default(), &resolvers).map_err(failed)?;
    let mut pixmap = tiny_skia::Pixmap::new(1600, 1100).ok_or_else(|| failed("too large"))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    Ok(Image {
        width: 1600,
        height: 1100,
        frames: vec![Frame {
            pixels: pixmap.take(),
            delay_ms: 0,
        }],
    })
}
