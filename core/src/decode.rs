use std::fmt;
use std::fs::File;
use std::io::{BufReader, Cursor, Read};
use std::path::Path;

use image::codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder};
use image::metadata::Orientation;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};

use crate::folder::extension;

/// Largest single picture, and largest total for all frames of an animation.
const MAX_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_ANIMATION_BYTES: usize = 512 * 1024 * 1024;
/// RAW files larger than this are not scanned for a preview.
const MAX_RAW_BYTES: u64 = 256 * 1024 * 1024;

const RAW_EXTENSIONS: &[&str] = &[
    "3fr", "arw", "cr2", "cr3", "crw", "dcr", "dng", "erf", "iiq", "kdc", "mef", "mos", "mrw",
    "nef", "nrw", "orf", "pef", "raf", "raw", "rw2", "rwl", "sr2", "srf", "srw", "x3f",
];

#[derive(Debug)]
pub enum Error {
    /// The core has no decoder; the platform's own decoder should try.
    Unsupported,
    Failed(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Unsupported => f.write_str("unsupported format"),
            Error::Failed(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Error {}

fn failed(e: impl fmt::Display) -> Error {
    Error::Failed(e.to_string())
}

pub struct Frame {
    /// `width * height * 4` bytes, premultiplied alpha, sRGB.
    pub pixels: Vec<u8>,
    /// How long to show this frame; 0 for still pictures.
    pub delay_ms: u32,
}

pub struct Image {
    pub width: u32,
    pub height: u32,
    pub frames: Vec<Frame>,
}

impl Image {
    pub fn bytes(&self) -> usize {
        self.frames.iter().map(|f| f.pixels.len()).sum()
    }
}

/// Decodes a picture, upright and ready to draw, in RGBA order.
pub fn decode(path: &Path) -> Result<Image, Error> {
    let ext = extension(path);
    if ext == "svg" || ext == "svgz" {
        return svg(path);
    }
    if RAW_EXTENSIONS.contains(&ext.as_str()) {
        return raw_preview(path);
    }

    let reader = ImageReader::open(path)
        .and_then(|r| r.with_guessed_format())
        .map_err(failed)?;
    let Some(format) = reader.format() else {
        return Err(Error::Unsupported);
    };
    if !format.reading_enabled() {
        return Err(Error::Unsupported);
    }

    if format == ImageFormat::Jpeg {
        if let Some(picture) = jpeg(path) {
            return Ok(picture);
        }
    }
    if let Some(animation) = animation(path, format)? {
        return Ok(animation);
    }

    still(reader, None)
}

fn unsupported_or_failed(e: image::ImageError) -> Error {
    match e {
        image::ImageError::Unsupported(_) => Error::Unsupported,
        e => failed(e),
    }
}

/// The common case, decoded straight to RGBA: converting afterwards costs as
/// much as half the decode. `None` leaves odd files to the general path.
fn jpeg(path: &Path) -> Option<Image> {
    use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

    let data = std::fs::read(path).ok()?;
    let options = DecoderOptions::default()
        .set_max_width(65_535)
        .set_max_height(65_535)
        .jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(&data), options);
    decoder.decode_headers().ok()?;
    let (width, height) = decoder.dimensions()?;
    if width as u64 * height as u64 * 4 > MAX_BYTES {
        return None;
    }
    let pixels = decoder.decode().ok()?;
    let orientation = decoder
        .exif()
        .and_then(|e| Orientation::from_exif_chunk(e))
        .unwrap_or(Orientation::NoTransforms);
    let icc = decoder.icc_profile();

    let buffer = image::RgbaImage::from_raw(width as u32, height as u32, pixels)?;
    let mut picture = DynamicImage::ImageRgba8(buffer);
    picture.apply_orientation(orientation);
    let DynamicImage::ImageRgba8(mut rgba) = picture else {
        return None;
    };
    if let Some(icc) = icc {
        convert_to_srgb(&mut rgba, &icc);
    }
    let (width, height) = rgba.dimensions();
    Some(Image {
        width,
        height,
        frames: vec![Frame {
            pixels: rgba.into_raw(),
            delay_ms: 0,
        }],
    })
}

fn still<R: std::io::BufRead + std::io::Seek>(
    mut reader: ImageReader<R>,
    fallback_orientation: Option<Orientation>,
) -> Result<Image, Error> {
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_BYTES);
    reader.limits(limits);

    let mut decoder = reader.into_decoder().map_err(unsupported_or_failed)?;
    let mut orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    if orientation == Orientation::NoTransforms {
        orientation = fallback_orientation.unwrap_or(orientation);
    }
    let icc = decoder.icc_profile().ok().flatten();

    let mut picture = DynamicImage::from_decoder(decoder).map_err(unsupported_or_failed)?;
    picture.apply_orientation(orientation);
    Ok(finish(picture, icc.as_deref()))
}

fn finish(picture: DynamicImage, icc: Option<&[u8]>) -> Image {
    // Float formats (EXR, Radiance) hold linear light and need the sRGB curve.
    let linear = matches!(
        picture,
        DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_)
    );
    let picture = if linear {
        encode_srgb(picture)
    } else {
        picture
    };
    let has_alpha = picture.color().has_alpha();
    let mut rgba = picture.into_rgba8();
    let (width, height) = rgba.dimensions();
    if let Some(icc) = icc {
        convert_to_srgb(&mut rgba, icc);
    }
    let mut pixels = rgba.into_raw();
    if has_alpha {
        premultiply(&mut pixels);
    }
    Image {
        width,
        height,
        frames: vec![Frame {
            pixels,
            delay_ms: 0,
        }],
    }
}

fn encode_srgb(picture: DynamicImage) -> DynamicImage {
    let mut float = picture.into_rgba32f();
    for p in float.pixels_mut() {
        for c in &mut p.0[..3] {
            let v = c.clamp(0.0, 1.0);
            *c = if v <= 0.003_130_8 {
                v * 12.92
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            };
        }
    }
    DynamicImage::ImageRgba32F(float)
}

/// Best effort: a profile that cannot be applied leaves the pixels as they are.
fn convert_to_srgb(rgba: &mut image::RgbaImage, icc: &[u8]) {
    use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};

    let Ok(source) = ColorProfile::new_from_slice(icc) else {
        return;
    };
    if source.color_space != DataColorSpace::Rgb {
        return;
    }
    let Ok(transform) = source.create_transform_8bit(
        Layout::Rgba,
        &ColorProfile::new_srgb(),
        Layout::Rgba,
        TransformOptions::default(),
    ) else {
        return;
    };
    let row = rgba.width() as usize * 4;
    let mut out = vec![0u8; row];
    for line in rgba.chunks_exact_mut(row.max(1)) {
        if transform.transform(line, &mut out).is_err() {
            return;
        }
        line.copy_from_slice(&out);
    }
}

fn premultiply(pixels: &mut [u8]) {
    for p in pixels.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a != 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * a + 127) / 255) as u8;
            }
        }
    }
}

fn animation(path: &Path, format: ImageFormat) -> Result<Option<Image>, Error> {
    let open = || File::open(path).map(BufReader::new).map_err(failed);
    let frames = match format {
        ImageFormat::Gif => GifDecoder::new(open()?).map_err(failed)?.into_frames(),
        ImageFormat::Png => {
            let png = PngDecoder::new(open()?).map_err(failed)?;
            if !png.is_apng().map_err(failed)? {
                return Ok(None);
            }
            png.apng().map_err(failed)?.into_frames()
        }
        ImageFormat::WebP => {
            let webp = WebPDecoder::new(open()?).map_err(failed)?;
            if !webp.has_animation() {
                return Ok(None);
            }
            webp.into_frames()
        }
        _ => return Ok(None),
    };

    let mut out = Image {
        width: 0,
        height: 0,
        frames: Vec::new(),
    };
    let mut total = 0;
    for frame in frames {
        let frame = match frame {
            Ok(frame) => frame,
            // Keep what was readable from a truncated file.
            Err(_) if !out.frames.is_empty() => break,
            Err(e) => return Err(failed(e)),
        };
        let (numerator, denominator) = frame.delay().numer_denom_ms();
        let ms = numerator / denominator.max(1);
        let buffer = frame.into_buffer();
        (out.width, out.height) = buffer.dimensions();
        let mut pixels = buffer.into_raw();
        total += pixels.len();
        if total > MAX_ANIMATION_BYTES && !out.frames.is_empty() {
            break;
        }
        premultiply(&mut pixels);
        // Browsers treat very short delays as 100 ms; match them.
        out.frames.push(Frame {
            pixels,
            delay_ms: if ms < 20 { 100 } else { ms },
        });
    }
    if out.frames.is_empty() {
        return Err(failed("the file has no frames"));
    }
    if out.frames.len() == 1 {
        out.frames[0].delay_ms = 0;
    }
    Ok(Some(out))
}

fn svg(path: &Path) -> Result<Image, Error> {
    use resvg::{tiny_skia, usvg};

    let data = std::fs::read(path).map_err(failed)?;
    let options = usvg::Options {
        resources_dir: path.parent().map(Path::to_path_buf),
        ..Default::default()
    };
    // System fonts are slow to list; this loads them only if the drawing has text.
    static FONTS: std::sync::LazyLock<usvg::FontdbResolver> =
        std::sync::LazyLock::new(|| usvg::FontdbResolver::new(system_fonts));
    let resolvers = usvg::Resolvers {
        font: &*FONTS,
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(&data, &options, &resolvers).map_err(failed)?;
    let size = tree.size();
    let long = size.width().max(size.height());
    // Small icons are drawn large enough to stay sharp on screen.
    let scale = long.clamp(2048.0, 8192.0) / long;
    let width = (size.width() * scale).round().max(1.0) as u32;
    let height = (size.height() * scale).round().max(1.0) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or_else(|| failed("too large"))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Ok(Image {
        width,
        height,
        frames: vec![Frame {
            pixels: pixmap.take(),
            delay_ms: 0,
        }],
    })
}

/// The installed fonts. SVG's generic families default to Windows fonts, so
/// point each at one that exists here, or text silently disappears.
fn system_fonts() -> resvg::usvg::fontdb::Database {
    use resvg::usvg::fontdb::Database;

    let mut fonts = Database::new();
    fonts.load_system_fonts();
    let present = |fonts: &Database, names: &[&str]| {
        names
            .iter()
            .find(|name| {
                fonts
                    .faces()
                    .any(|f| f.families.iter().any(|(family, _)| family == *name))
            })
            .map(|name| name.to_string())
    };
    if let Some(name) = present(
        &fonts,
        &[
            "Times New Roman",
            "Liberation Serif",
            "DejaVu Serif",
            "Noto Serif",
            "Times",
        ],
    ) {
        fonts.set_serif_family(name);
    }
    if let Some(name) = present(
        &fonts,
        &[
            "Arial",
            "Liberation Sans",
            "DejaVu Sans",
            "Noto Sans",
            "Helvetica",
        ],
    ) {
        fonts.set_sans_serif_family(name);
    }
    if let Some(name) = present(
        &fonts,
        &[
            "Courier New",
            "Liberation Mono",
            "DejaVu Sans Mono",
            "Noto Sans Mono",
            "Menlo",
        ],
    ) {
        fonts.set_monospace_family(name);
    }
    fonts
}

/// Cameras store a ready-made JPEG inside RAW files. Show the largest one.
fn raw_preview(path: &Path) -> Result<Image, Error> {
    let file = File::open(path).map_err(failed)?;
    let mut data = Vec::new();
    file.take(MAX_RAW_BYTES)
        .read_to_end(&mut data)
        .map_err(failed)?;

    let Some(start) = largest_jpeg(&data) else {
        return Err(Error::Unsupported);
    };
    let orientation = exif::Reader::new()
        .read_from_container(&mut Cursor::new(&data))
        .ok()
        .and_then(|e| {
            e.get_field(exif::Tag::Orientation, exif::In::PRIMARY)?
                .value
                .get_uint(0)
        })
        .and_then(|v| Orientation::from_exif(v as u8));
    let reader = ImageReader::with_format(Cursor::new(&data[start..]), ImageFormat::Jpeg);
    still(reader, orientation)
}

/// Offset of the biggest viewable JPEG embedded in `data`.
fn largest_jpeg(data: &[u8]) -> Option<usize> {
    let mut best: Option<(u64, usize)> = None;
    for start in 0..data.len().saturating_sub(3) {
        if data[start..start + 3] != [0xff, 0xd8, 0xff] {
            continue;
        }
        if let Some(area) = jpeg_area(&data[start..]) {
            if best.is_none_or(|(a, _)| area > a) {
                best = Some((area, start));
            }
        }
    }
    // Anything smaller is only a thumbnail; let the platform try instead.
    best.filter(|(area, _)| *area >= 640 * 480).map(|(_, s)| s)
}

/// Pixel count from a JPEG header. Lossless JPEG, used for sensor data, is skipped.
fn jpeg_area(data: &[u8]) -> Option<u64> {
    let mut at = 2;
    while at + 9 <= data.len() {
        if data[at] != 0xff {
            return None;
        }
        let marker = data[at + 1];
        if marker == 0xff {
            at += 1;
            continue;
        }
        let length = u16::from_be_bytes([data[at + 2], data[at + 3]]) as usize;
        match marker {
            0xc0..=0xc2 => {
                let height = u16::from_be_bytes([data[at + 5], data[at + 6]]) as u64;
                let width = u16::from_be_bytes([data[at + 7], data[at + 8]]) as u64;
                return Some(width * height);
            }
            0xc3 | 0xd9 | 0xda => return None,
            _ => at += 2 + length,
        }
    }
    None
}
