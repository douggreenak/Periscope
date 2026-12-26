use std::fmt;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use image::codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder};
use image::metadata::Orientation;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use rayon::prelude::*;

use crate::pixels::{orient, premultiply, rgb_to_rgba};
use crate::preview::{is_raw, raw};

/// Largest single picture, and largest total for all frames of an animation.
const MAX_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_ANIMATION_BYTES: usize = 512 * 1024 * 1024;
const MAX_FRAME_BYTES: u64 = 256 * 1024 * 1024;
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

/// What went wrong in a library's words, which mean nothing to who is looking at
/// the file. With `PERISCOPE_TIMING` set they are written out.
pub(crate) fn failed(e: impl fmt::Display) -> Error {
    if std::env::var_os("PERISCOPE_TIMING").is_some() {
        eprintln!("decoding failed: {e}");
    }
    told("the file is damaged, or is not the kind that its name says")
}

/// What went wrong in our own words.
pub(crate) fn told(why: impl fmt::Display) -> Error {
    Error::Failed(why.to_string())
}

/// Why a file is not shown, as a sentence for the user. `why` is what decoding
/// it said, if anything.
pub fn explain(path: &Path, why: Option<&str>) -> String {
    use std::io::ErrorKind;
    let trouble = match File::open(path).and_then(|f| f.metadata()) {
        Ok(meta) if meta.len() == 0 => Some("the file is empty"),
        Ok(_) => None,
        Err(e) => Some(match e.kind() {
            ErrorKind::NotFound => "the file is not there any more",
            ErrorKind::PermissionDenied => "you are not allowed to open this file",
            _ => "the file could not be read",
        }),
    };
    let why = trouble
        .or(why.filter(|w| !w.is_empty()))
        .unwrap_or("nothing here can read this kind of file");
    let mut letters = why.trim_end_matches('.').chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    format!("{}{}.", first.unwrap_or_default(), letters.as_str())
}

#[derive(Clone)]
pub struct Frame {
    /// `width * height * 4` bytes, premultiplied alpha, sRGB.
    pub pixels: Vec<u8>,
    /// How long to show this frame; 0 for still pictures.
    pub delay_ms: u32,
}

#[derive(Clone)]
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
    decode_for(path, Want::ALL)
}

/// How much of a file is going to be looked at, so that no more is made.
#[derive(Clone, Copy)]
pub(crate) struct Want {
    /// The most frames of an animation.
    pub frames: usize,
    /// The long side to draw drawings and pages at; pictures made of pixels
    /// come at their own size.
    pub long: u32,
}

impl Want {
    const ALL: Want = Want {
        frames: usize::MAX,
        long: crate::scene::LONG,
    };
}

/// As `decode`, stopping at what is wanted.
pub(crate) fn decode_for(path: &Path, want: Want) -> Result<Image, Error> {
    let picture = decode_any(path, want).or_else(|e| match e {
        // The name may be wrong about what the file is. In a RAW file this would
        // find only its thumbnail.
        Error::Unsupported if !is_raw(path) => common(path, want),
        e => Err(e),
    })?;
    // Some damaged files parse cleanly into nothing at all.
    if picture.width == 0 || picture.height == 0 {
        return Err(told("the picture is empty"));
    }
    Ok(picture)
}

fn decode_any(path: &Path, want: Want) -> Result<Image, Error> {
    if let Some(drawn) = crate::scene::draw(path, want.long) {
        return drawn;
    }
    let ext = crate::format::of(path);
    if ext == "svg" || ext == "svgz" {
        return svg(path, want.long);
    }
    if is_raw(path) {
        return raw(path);
    }
    match ext.as_str() {
        "jxl" => return jxl(path),
        "psd" | "psb" => return psd(path),
        "sai" | "sai2" => {
            let picture = std::panic::catch_unwind(|| match ext.as_str() {
                "sai" => crate::sai::preview(path),
                _ => crate::sai::read_later(path),
            });
            let picture = picture.unwrap_or(None).ok_or(Error::Unsupported)?;
            return Ok(finish(picture, None));
        }
        f if crate::rasters::EXTENSIONS.contains(&f) => {
            let data = read_capped(path, 1024 * 1024 * 1024)?;
            let picture = std::panic::catch_unwind(|| crate::rasters::read(&data, f))
                .unwrap_or(None)
                .ok_or(Error::Unsupported)?;
            return Ok(finish(picture, None));
        }
        "ff" => return farbfeld(path),
        "bpg" => return crate::bpg::read(path),
        _ => {}
    }
    common(path, want)
}

/// The formats told apart by how the file starts.
fn common(path: &Path, want: Want) -> Result<Image, Error> {
    let reader = ImageReader::open(path)
        .and_then(|r| r.with_guessed_format())
        .map_err(failed)?;
    let Some(format) = reader.format() else {
        return bare_bitmap(path);
    };
    if !format.reading_enabled() {
        return Err(Error::Unsupported);
    }

    if format == ImageFormat::Jpeg {
        if let Some(picture) = jpeg(path) {
            return Ok(picture);
        }
    }
    if let Some(animation) = animation(path, format, want.frames)? {
        return Ok(animation);
    }

    let icc = if format == ImageFormat::Tiff {
        tiff_profile(path)
    } else {
        None
    };
    match still(reader, None, icc) {
        Err(Error::Unsupported) if format == ImageFormat::Tiff => {
            let data = read_capped(path, MAX_BYTES)?;
            let picture = std::panic::catch_unwind(|| crate::tiffs::read(data, MAX_BYTES));
            let picture = picture.unwrap_or(None).ok_or(Error::Unsupported)?;
            Ok(finish(picture, tiff_profile(path).as_deref()))
        }
        result => result,
    }
}

/// A Windows bitmap without the header of a file, as on the clipboard.
fn bare_bitmap(path: &Path) -> Result<Image, Error> {
    let data = read_capped(path, MAX_BYTES)?;
    // The size of the header, then one plane.
    if !matches!(data.get(..4), Some([40 | 108 | 124, 0, 0, 0])) || data.get(12) != Some(&1) {
        return Err(Error::Unsupported);
    }
    let data = std::io::Cursor::new(data);
    let decoder = image::codecs::bmp::BmpDecoder::new_without_file_header(data)
        .map_err(unsupported_or_failed)?;
    if oversized(&decoder) {
        return Err(told("too large"));
    }
    let picture = DynamicImage::from_decoder(decoder).map_err(unsupported_or_failed)?;
    Ok(finish(picture, None))
}

/// Farbfeld: a size, then 16 bits for each colour.
fn farbfeld(path: &Path) -> Result<Image, Error> {
    let data = read_capped(path, MAX_BYTES * 2)?;
    let number = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
    let (Some(b"farbfeld"), Some(width), Some(height)) = (data.get(..8), number(8), number(12))
    else {
        return Err(Error::Unsupported);
    };
    let samples = &data[16..];
    let wanted = u64::from(width) * u64::from(height) * 8;
    if (samples.len() as u64) < wanted {
        return Err(told("the file is cut short"));
    }
    let samples = &samples[..wanted as usize];
    let mut pixels = vec![0; samples.len() / 2];
    let parts = pixels.par_chunks_mut(1 << 16);
    parts
        .zip(samples.par_chunks(1 << 17))
        .for_each(|(to, from)| {
            for (to, from) in to.iter_mut().zip(from.chunks_exact(2)) {
                let v = u32::from(from[0]) << 8 | u32::from(from[1]);
                *to = ((v * 255 + 32_895) >> 16) as u8;
            }
        });
    let rgba = image::RgbaImage::from_raw(width, height, pixels).ok_or(Error::Unsupported)?;
    Ok(finish(DynamicImage::ImageRgba8(rgba), None))
}

/// The TIFF decoder misses profiles stored as "undefined" bytes, which is how
/// Lightroom, Photoshop and most others store them.
fn tiff_profile(path: &Path) -> Option<Vec<u8>> {
    const ICC_PROFILE: exif::Tag = exif::Tag(exif::Context::Tiff, 34675);
    let mut file = BufReader::new(File::open(path).ok()?);
    let tags = exif::Reader::new().read_from_container(&mut file).ok()?;
    match &tags.get_field(ICC_PROFILE, exif::In::PRIMARY)?.value {
        exif::Value::Undefined(data, _) => Some(data.clone()),
        _ => None,
    }
}

/// Whether decoding would need more memory than any real picture: damaged
/// headers ask for hundreds of gigabytes, which ends the whole app.
fn oversized(decoder: &impl ImageDecoder) -> bool {
    let (width, height) = decoder.dimensions();
    decoder.total_bytes() > MAX_BYTES || width as u64 * height as u64 * 4 > MAX_BYTES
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
    if let Some(picture) = cmyk_jpeg(&data) {
        return Some(picture);
    }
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

    let mut rgba = image::RgbaImage::from_raw(width as u32, height as u32, pixels)?;
    if let Some(icc) = icc {
        convert_to_srgb(&mut rgba, &icc);
    }
    Some(upright(rgba, orientation))
}

/// Turns a finished picture the right way up and wraps it.
fn upright(rgba: image::RgbaImage, orientation: Orientation) -> Image {
    let (width, height) = rgba.dimensions();
    let (pixels, width, height) = orient(rgba.into_raw(), width, height, orientation);
    Image {
        width,
        height,
        frames: vec![Frame {
            pixels,
            delay_ms: 0,
        }],
    }
}

/// Print-ready JPEGs hold inks plus a profile saying what those inks look like.
/// `None` for any other JPEG.
fn cmyk_jpeg(data: &[u8]) -> Option<Image> {
    use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

    let options = DecoderOptions::default()
        .set_max_width(65_535)
        .set_max_height(65_535)
        .jpeg_set_out_colorspace(ColorSpace::CMYK);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(data), options);
    decoder.decode_headers().ok()?;
    if decoder.input_colorspace()? != ColorSpace::CMYK {
        return None;
    }
    let (width, height) = decoder.dimensions()?;
    if width as u64 * height as u64 * 4 > MAX_BYTES {
        return None;
    }
    let icc = decoder.icc_profile()?;
    let mut ink = decoder.decode().ok()?;
    // Adobe, which writes nearly all of these, stores them inverted.
    if memchr::memmem::find(&data[..data.len().min(1 << 16)], b"Adobe").is_some() {
        ink.iter_mut().for_each(|v| *v = 255 - *v);
    }
    let mut rgba = image::RgbaImage::new(width as u32, height as u32);
    if !cmyk_to_srgb(&ink, &mut rgba, &icc) {
        return None;
    }
    let orientation = decoder
        .exif()
        .and_then(|e| Orientation::from_exif_chunk(e))
        .unwrap_or(Orientation::NoTransforms);
    Some(upright(rgba, orientation))
}

/// A JPEG decoded at a half, quarter or eighth of its size, the smallest that
/// still has `max` pixels on its long side: much quicker for thumbnails.
/// `None` leaves unusual files to the full decoder.
pub(crate) fn jpeg_reduced(
    data: &[u8],
    max: u32,
    fallback_orientation: Option<Orientation>,
) -> Option<Image> {
    use jpeg_decoder::PixelFormat;

    let mut decoder = jpeg_decoder::Decoder::new(data);
    decoder.read_info().ok()?;
    let info = decoder.info()?;
    // Progressive files need working memory for the full size.
    if u64::from(info.width) * u64::from(info.height) * 4 > MAX_BYTES {
        return None;
    }
    let long = u32::from(info.width.max(info.height));
    if long < max.saturating_mul(2) {
        return None;
    }
    let target = |side: u16| (u32::from(side) * max).div_ceil(long) as u16;
    let (width, height) = decoder
        .scale(target(info.width), target(info.height))
        .ok()?;
    let decoded = decoder.decode().ok()?;
    let (width, height) = (u32::from(width), u32::from(height));
    let pixels = match info.pixel_format {
        PixelFormat::RGB24 => rgb_to_rgba(&decoded, width),
        PixelFormat::L8 => decoded.iter().flat_map(|&v| [v, v, v, 255]).collect(),
        _ => return None,
    };
    let mut rgba = image::RgbaImage::from_raw(width, height, pixels)?;
    if let Some(icc) = decoder.icc_profile() {
        convert_to_srgb(&mut rgba, &icc);
    }
    let orientation = decoder
        .exif_data()
        .and_then(Orientation::from_exif_chunk)
        .or(fallback_orientation)
        .unwrap_or(Orientation::NoTransforms);
    Some(upright(rgba, orientation))
}

pub(crate) fn still<R: std::io::BufRead + std::io::Seek>(
    mut reader: ImageReader<R>,
    fallback_orientation: Option<Orientation>,
    fallback_icc: Option<Vec<u8>>,
) -> Result<Image, Error> {
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_BYTES);
    reader.limits(limits);

    let mut decoder = reader.into_decoder().map_err(unsupported_or_failed)?;
    let mut orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    if orientation == Orientation::NoTransforms {
        orientation = fallback_orientation.unwrap_or(orientation);
    }
    let icc = decoder.icc_profile().ok().flatten().or(fallback_icc);

    // The limits above do not cover the buffer for the finished picture.
    if oversized(&decoder) {
        return Err(told("too large"));
    }
    let picture = DynamicImage::from_decoder(decoder).map_err(unsupported_or_failed)?;
    let mut picture = finish(picture, icc.as_deref());
    if let Some(frame) = picture.frames.pop() {
        let (pixels, width, height) =
            orient(frame.pixels, picture.width, picture.height, orientation);
        (picture.width, picture.height) = (width, height);
        picture.frames.push(Frame { pixels, ..frame });
    }
    Ok(picture)
}

pub(crate) fn finish(picture: DynamicImage, icc: Option<&[u8]>) -> Image {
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
    let mut rgba = match picture {
        // By far the commonest layout without alpha.
        DynamicImage::ImageRgb8(rgb) => {
            let (width, height) = rgb.dimensions();
            let pixels = rgb_to_rgba(rgb.as_raw(), width);
            image::RgbaImage::from_raw(width, height, pixels).unwrap_or_default()
        }
        other => other.into_rgba8(),
    };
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

/// Linear light to sRGB, by looking up the leading bits of each number: its
/// power of two and 1024 steps between that and the next. Working out the curve
/// for each colour of each pixel took most of the time of opening such a file.
fn encode_srgb(picture: DynamicImage) -> DynamicImage {
    const SHIFT: u32 = 13;
    /// Below this the result is black.
    const LEAST: u32 = 0x3880_0000;
    const ONE: u32 = 0x3f80_0000;
    static TABLE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        (LEAST >> SHIFT..ONE >> SHIFT)
            .map(|i| {
                let v = f32::from_bits((i << SHIFT) + (1 << (SHIFT - 1)));
                let v = if v <= 0.003_130_8 {
                    v * 12.92
                } else {
                    1.055 * v.powf(1.0 / 2.4) - 0.055
                };
                (v * 255.0 + 0.5) as u8
            })
            .collect()
    });
    let encode = |v: f32| {
        // Not a number counts as nothing.
        if v >= 1.0 {
            255
        } else if v >= f32::from_bits(LEAST) {
            table[((v.to_bits() - LEAST) >> SHIFT) as usize]
        } else {
            0
        }
    };
    let alpha = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let (width, height) = (picture.width(), picture.height());
    let (samples, channels) = match picture {
        DynamicImage::ImageRgb32F(p) => (p.into_raw(), 3),
        other => (other.into_rgba32f().into_raw(), 4),
    };
    let mut pixels = vec![255; width as usize * height as usize * 4];
    pixels
        .par_chunks_mut(4 << 14)
        .zip(samples.par_chunks(channels << 14))
        .for_each(|(to, from)| {
            for (to, from) in to.chunks_exact_mut(4).zip(from.chunks_exact(channels)) {
                for (to, &from) in to.iter_mut().zip(&from[..3]) {
                    *to = encode(from);
                }
                if channels == 4 {
                    to[3] = alpha(from[3]);
                }
            }
        });
    let rgba = image::RgbaImage::from_raw(width, height, pixels).unwrap_or_default();
    DynamicImage::ImageRgba8(rgba)
}

/// Best effort: a profile that cannot be applied leaves the pixels as they are.
fn convert_to_srgb(rgba: &mut image::RgbaImage, icc: &[u8]) {
    use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};

    let Ok(source) = ColorProfile::new_from_slice(icc) else {
        return;
    };
    // Grey pictures arrive as three equal channels; the profile wants one.
    let layout = match source.color_space {
        DataColorSpace::Rgb => Layout::Rgba,
        DataColorSpace::Gray => Layout::GrayAlpha,
        _ => return,
    };
    let Ok(transform) = source.create_transform_8bit(
        layout,
        &ColorProfile::new_srgb(),
        Layout::Rgba,
        TransformOptions::default(),
    ) else {
        return;
    };
    let row = (rgba.width() as usize * 4).max(1);
    rgba.par_chunks_mut(row * 16)
        .for_each_init(Vec::new, |input, lines| {
            for line in lines.chunks_exact_mut(row) {
                input.clear();
                if layout == Layout::Rgba {
                    input.extend_from_slice(line);
                } else {
                    input.extend(line.chunks_exact(4).flat_map(|p| [p[0], p[3]]));
                }
                // A row the profile cannot convert is left as it was.
                let _ = transform.transform(input, line);
            }
        });
}

/// Converts four-channel ink values (0 is no ink) to sRGB through the file's
/// own profile. `false` if the profile is not a usable CMYK one.
fn cmyk_to_srgb(ink: &[u8], rgba: &mut [u8], icc: &[u8]) -> bool {
    use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};

    let Ok(source) = ColorProfile::new_from_slice(icc) else {
        return false;
    };
    if source.color_space != DataColorSpace::Cmyk {
        return false;
    }
    let Ok(transform) = source.create_transform_8bit(
        Layout::Rgba,
        &ColorProfile::new_srgb(),
        Layout::Rgba,
        TransformOptions::default(),
    ) else {
        return false;
    };
    if transform.transform(ink, rgba).is_err() {
        return false;
    }
    rgba.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    true
}

fn animation(path: &Path, format: ImageFormat, most: usize) -> Result<Option<Image>, Error> {
    let open = || File::open(path).map(BufReader::new).map_err(failed);
    // Every frame is composed on a canvas of the full size, which a damaged
    // header can claim to be billions of pixels. Refuse before allocating.
    let fits = |(width, height): (u32, u32)| {
        if width as u64 * height as u64 * 4 > MAX_FRAME_BYTES {
            Err(told("the animation is too large"))
        } else {
            Ok(())
        }
    };
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_ANIMATION_BYTES as u64);
    let frames = match format {
        ImageFormat::Gif => {
            let mut gif = GifDecoder::new(open()?).map_err(failed)?;
            fits(gif.dimensions())?;
            gif.set_limits(limits).map_err(failed)?;
            gif.into_frames()
        }
        ImageFormat::Png => {
            let png = PngDecoder::with_limits(open()?, limits).map_err(failed)?;
            fits(png.dimensions())?;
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
            fits(webp.dimensions())?;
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
    for frame in frames.take(most) {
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
        return Err(told("the file has no frames"));
    }
    if out.frames.len() == 1 {
        out.frames[0].delay_ms = 0;
    }
    Ok(Some(out))
}

fn svg(path: &Path, long: u32) -> Result<Image, Error> {
    svg_from(&std::fs::read(path).map_err(failed)?, path, long)
}

/// Draws `data`, whose links are to files beside `path`, at `wanted` on its
/// long side, or larger up to the drawing's own size for a full view.
pub(crate) fn svg_from(data: &[u8], path: &Path, wanted: u32) -> Result<Image, Error> {
    use resvg::{tiny_skia, usvg};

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
    let tree = usvg::Tree::from_data(data, &options, &resolvers).map_err(failed)?;
    let size = tree.size();
    let long = size.width().max(size.height());
    // Small icons are drawn large enough to stay sharp on screen.
    let scale = if wanted < crate::scene::LONG {
        wanted as f32 / long
    } else {
        long.clamp(2048.0, 8192.0) / long
    };
    let width = (size.width() * scale).round().max(1.0) as u32;
    let height = (size.height() * scale).round().max(1.0) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or_else(|| told("too large"))?;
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

pub(crate) fn read_capped(path: &Path, limit: u64) -> Result<Vec<u8>, Error> {
    let mut data = Vec::new();
    File::open(path)
        .map_err(failed)?
        .take(limit)
        .read_to_end(&mut data)
        .map_err(failed)?;
    Ok(data)
}

fn jxl(path: &Path) -> Result<Image, Error> {
    let file = BufReader::new(File::open(path).map_err(failed)?);
    let mut decoder = jxl_oxide::integration::JxlDecoder::new(file).map_err(failed)?;
    if oversized(&decoder) {
        return Err(told("too large"));
    }
    let icc = decoder.icc_profile().ok().flatten();
    let picture = DynamicImage::from_decoder(decoder).map_err(failed)?;
    Ok(finish(picture, icc.as_deref()))
}

fn psd(path: &Path) -> Result<Image, Error> {
    let data = read_capped(path, MAX_BYTES)?;
    // Unusual colour modes are left to the system's decoders.
    let (picture, icc) = crate::psd::read(&data).ok_or(Error::Unsupported)?;
    Ok(finish(picture, icc.as_deref()))
}
