//! Pictures, and the pages of documents and comics as pictures.

use std::borrow::Cow;
use std::io::{Cursor, Write};
use std::path::Path;

use image::codecs::{avif, gif, ico, jpeg, png as png_codec, webp};
use image::{DynamicImage, ExtendedColorType, ImageEncoder, ImageFormat, RgbImage, RgbaImage};
use rayon::prelude::*;

use super::{said, unsaved, Output, Progress, System, CANCELLED};
use crate::{Error, Image, Scene};

/// Pages are drawn at about 250 dots to the inch for A4 and Letter.
const PAGE: u32 = 2900;
const JPEG_QUALITY: u8 = 92;
const DOTS: f64 = 150.0;

pub(super) fn convert(
    path: &Path,
    id: &'static str,
    out: &mut Output,
    system: Option<System>,
    progress: Progress,
) -> Result<(), String> {
    let format = crate::format::of(path);
    if Scene::is_for(path) && !crate::mesh::is_model(&format) {
        return pages(path, id, out, progress);
    }
    let picture = match crate::decode(path) {
        Err(Error::Unsupported) => system.and_then(|read| read(path)).ok_or(
            "this system has no decoder for the file, so it can be neither shown nor exported",
        )?,
        other => other.map_err(said)?,
    };
    if !progress(0.4) {
        return Err(CANCELLED.to_string());
    }
    if id == "pdf" {
        return out.write("", &pdf([Ok(sheet(&picture)?)].into_iter())?);
    }
    let exif = details(path);
    let data = aside(move || encode(&picture, id, exif), 0.4, 1.0, progress)?;
    out.write("", &data)
}

/// Does the work on a thread of its own, as encoders do not say how far they
/// are nor stop when asked. One that is given up on ends unheard.
fn aside(
    work: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static,
    from: f64,
    to: f64,
    progress: Progress,
) -> Result<Vec<u8>, String> {
    use std::sync::mpsc::{channel, RecvTimeoutError};

    let (send, receive) = channel();
    std::thread::spawn(move || send.send(work()));
    let mut done = from;
    loop {
        match receive.recv_timeout(std::time::Duration::from_millis(100)) {
            Ok(result) => return result,
            Err(RecvTimeoutError::Disconnected) => return Err("the converter crashed".to_string()),
            Err(RecvTimeoutError::Timeout) => {
                // Ever closer to the end, without reaching it.
                done += (to - done) * 0.01;
                if !progress(done) {
                    return Err(CANCELLED.to_string());
                }
            }
        }
    }
}

fn pages(
    path: &Path,
    id: &'static str,
    out: &mut Output,
    progress: Progress,
) -> Result<(), String> {
    let scene = Scene::open(path).map_err(said)?;
    let count = scene.pages();
    let mut step = |done: usize| {
        progress(done as f64 / count as f64)
            .then_some(())
            .ok_or(CANCELLED.to_string())
    };
    if id == "pdf" {
        let sheets = (0..count).map(|i| {
            step(i)?;
            sheet(&scene.page(i, PAGE).map_err(said)?)
        });
        let data = pdf(sheets)?;
        return out.write("", &data);
    }
    let digits = count.to_string().len();
    if id == "cbz" {
        use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};
        let mut zip = ZipWriter::new(out.create("")?);
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for i in 0..count {
            step(i)?;
            let (_, _, data) = sheet(&scene.page(i, PAGE).map_err(said)?)?;
            zip.start_file(format!("{:0digits$}.jpg", i + 1), stored)
                .map_err(unsaved)?;
            zip.write_all(&data).map_err(unsaved)?;
        }
        return zip.finish().map_err(unsaved)?.flush().map_err(unsaved);
    }
    for i in 0..count {
        let page = scene.page(i, PAGE).map_err(said)?;
        out.write(
            &format!("Page {:0digits$}", i + 1),
            &encode(&page, id, None)?,
        )?;
    }
    Ok(())
}

/// The core's pixels have their transparency multiplied in; files do not.
fn plain(image: &Image, frame: usize) -> Result<RgbaImage, String> {
    let mut pixels = image.frames[frame].pixels.clone();
    pixels.par_chunks_exact_mut(4).for_each(|p| {
        let a = u32::from(p[3]);
        if a != 0 && a != 255 {
            for c in &mut p[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    });
    RgbaImage::from_raw(image.width, image.height, pixels)
        .ok_or_else(|| "the picture is damaged".to_string())
}

/// On white, for formats without transparency.
fn on_white(image: &Image) -> Result<RgbImage, String> {
    let pixels = image.frames[0]
        .pixels
        .par_chunks_exact(4)
        .flat_map_iter(|p| {
            let rest = 255 - p[3];
            [0, 1, 2].map(|i| p[i].saturating_add(rest))
        })
        .collect();
    RgbImage::from_raw(image.width, image.height, pixels)
        .ok_or_else(|| "the picture is damaged".to_string())
}

fn opaque(image: &Image) -> bool {
    image.frames[0]
        .pixels
        .par_chunks_exact(4)
        .all(|p| p[3] == 255)
}

fn encode(image: &Image, id: &str, exif: Option<Vec<u8>>) -> Result<Vec<u8>, String> {
    let mut data = Cursor::new(Vec::new());
    let (w, h) = (image.width, image.height);
    match id {
        "jpg" => {
            let mut to = jpeg::JpegEncoder::new_with_quality(&mut data, JPEG_QUALITY);
            if let Some(exif) = exif {
                let _ = to.set_exif_metadata(exif);
            }
            let rgb = on_white(image)?;
            to.write_image(&rgb, w, h, ExtendedColorType::Rgb8)
                .map_err(unsaved)?;
        }
        "gif" => {
            let mut to = gif::GifEncoder::new_with_speed(&mut data, 10);
            if image.frames.len() > 1 {
                to.set_repeat(gif::Repeat::Infinite).map_err(unsaved)?;
            }
            for i in 0..image.frames.len() {
                let mut frame = plain(image, i)?;
                // Seen through or not: there is nothing between in a GIF.
                for p in frame.pixels_mut() {
                    p.0[3] = if p.0[3] < 128 { 0 } else { 255 };
                }
                let delay = image::Delay::from_numer_denom_ms(image.frames[i].delay_ms, 1);
                to.encode_frame(image::Frame::from_parts(frame, 0, 0, delay))
                    .map_err(unsaved)?;
            }
        }
        "png" if image.frames.len() > 1 => return moving_png(image),
        "png" | "webp" | "avif" => {
            let pixels = plain(image, 0)?;
            let (pixels, color) = if opaque(image) {
                let rgb = DynamicImage::ImageRgba8(pixels).into_rgb8();
                (rgb.into_raw(), ExtendedColorType::Rgb8)
            } else {
                (pixels.into_raw(), ExtendedColorType::Rgba8)
            };
            let write = |mut to: Box<dyn Encode + '_>| {
                if let Some(exif) = exif {
                    to.exif(exif);
                }
                to.write(&pixels, w, h, color).map_err(unsaved)
            };
            match id {
                "png" => write(Box::new(png_codec::PngEncoder::new(&mut data)))?,
                "webp" => write(Box::new(webp::WebPEncoder::new_lossless(&mut data)))?,
                _ => write(Box::new(avif::AvifEncoder::new_with_speed_quality(
                    &mut data, 10, 80,
                )))?,
            }
        }
        "ico" => {
            let frames = icons(image, &[16, 32, 48, 64, 128, 256])?
                .iter()
                .map(|i| ico::IcoFrame::as_png(i, i.width(), i.height(), ExtendedColorType::Rgba8))
                .collect::<Result<Vec<_>, _>>()
                .map_err(unsaved)?;
            ico::IcoEncoder::new(&mut data)
                .encode_images(&frames)
                .map_err(unsaved)?;
        }
        "icns" => return mac_icon(image),
        "jxl" => return jpeg_xl(image),
        "psd" => return photoshop(image),
        "exr" | "hdr" => {
            let linear: Vec<f32> = (0..256)
                .map(|v| {
                    let v = v as f32 / 255.0;
                    if v <= 0.04045 {
                        v / 12.92
                    } else {
                        ((v + 0.055) / 1.055).powf(2.4)
                    }
                })
                .collect();
            let light = |v: u8| linear[usize::from(v)];
            let picture = if id == "exr" {
                let from = plain(image, 0)?;
                let to = image::ImageBuffer::from_fn(w, h, |x, y| {
                    let [r, g, b, a] = from.get_pixel(x, y).0;
                    image::Rgba([light(r), light(g), light(b), f32::from(a) / 255.0])
                });
                DynamicImage::ImageRgba32F(to)
            } else {
                let from = on_white(image)?;
                let to = image::ImageBuffer::from_fn(w, h, |x, y| {
                    image::Rgb(from.get_pixel(x, y).0.map(light))
                });
                DynamicImage::ImageRgb32F(to)
            };
            let format = if id == "exr" {
                ImageFormat::OpenExr
            } else {
                ImageFormat::Hdr
            };
            picture.write_to(&mut data, format).map_err(unsaved)?;
        }
        "ppm" => DynamicImage::ImageRgb8(on_white(image)?)
            .write_to(&mut data, ImageFormat::Pnm)
            .map_err(unsaved)?,
        "ff" => DynamicImage::ImageRgba8(plain(image, 0)?)
            .into_rgba16()
            .write_to(&mut data, ImageFormat::Farbfeld)
            .map_err(unsaved)?,
        _ => {
            let format = match id {
                "tiff" => ImageFormat::Tiff,
                "bmp" => ImageFormat::Bmp,
                "tga" => ImageFormat::Tga,
                "qoi" => ImageFormat::Qoi,
                _ => return Err("this file cannot be saved in that format".to_string()),
            };
            let picture = DynamicImage::ImageRgba8(plain(image, 0)?);
            let picture = if opaque(image) {
                DynamicImage::ImageRgb8(picture.into_rgb8())
            } else {
                picture
            };
            picture.write_to(&mut data, format).map_err(unsaved)?;
        }
    }
    Ok(data.into_inner())
}

/// Lets encoders of different types share a path.
trait Encode {
    fn exif(&mut self, exif: Vec<u8>);
    fn write(
        self: Box<Self>,
        pixels: &[u8],
        w: u32,
        h: u32,
        color: ExtendedColorType,
    ) -> image::ImageResult<()>;
}

impl<T: ImageEncoder> Encode for T {
    fn exif(&mut self, exif: Vec<u8>) {
        let _ = self.set_exif_metadata(exif);
    }

    fn write(
        self: Box<Self>,
        pixels: &[u8],
        w: u32,
        h: u32,
        color: ExtendedColorType,
    ) -> image::ImageResult<()> {
        (*self).write_image(pixels, w, h, color)
    }
}

fn moving_png(image: &Image) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    let mut to = png::Encoder::new(&mut data, image.width, image.height);
    to.set_color(png::ColorType::Rgba);
    to.set_depth(png::BitDepth::Eight);
    to.set_animated(image.frames.len() as u32, 0)
        .map_err(unsaved)?;
    let mut to = to.write_header().map_err(unsaved)?;
    for (i, frame) in image.frames.iter().enumerate() {
        let delay = frame.delay_ms.min(u16::MAX.into()) as u16;
        to.set_frame_delay(delay, 1000).map_err(unsaved)?;
        to.write_image_data(&plain(image, i)?).map_err(unsaved)?;
    }
    to.finish().map_err(unsaved)?;
    Ok(data)
}

/// Squares of these sizes, or just the smallest if the picture is smaller.
fn icons(image: &Image, sizes: &[u32]) -> Result<Vec<RgbaImage>, String> {
    let from = Image {
        width: image.width,
        height: image.height,
        frames: vec![image.frames[0].clone()],
    };
    let long = image.width.max(image.height);
    sizes
        .iter()
        .filter(|s| **s <= long || **s == sizes[0])
        .map(|&size| {
            // Shrinking the multiplied pixels keeps edges from turning dark.
            let small = RgbaImage::from_raw(from.width, from.height, from.frames[0].pixels.clone())
                .ok_or("the picture is damaged")?;
            let side = |v: u32| {
                (v as f64 * f64::from(size) / f64::from(long))
                    .round()
                    .max(1.0)
            };
            let (w, h) = (side(from.width) as u32, side(from.height) as u32);
            let small =
                image::imageops::resize(&small, w, h, image::imageops::FilterType::Triangle);
            let mut square = RgbaImage::new(size, size);
            image::imageops::replace(
                &mut square,
                &small,
                i64::from((size - w) / 2),
                i64::from((size - h) / 2),
            );
            let square = Image {
                width: size,
                height: size,
                frames: vec![crate::Frame {
                    pixels: square.into_raw(),
                    delay_ms: 0,
                }],
            };
            plain(&square, 0)
        })
        .collect()
}

fn mac_icon(image: &Image) -> Result<Vec<u8>, String> {
    let mut parts = Vec::new();
    for icon in icons(image, &[128, 256, 512, 1024])? {
        let kind = match icon.width() {
            128 => b"ic07",
            256 => b"ic08",
            512 => b"ic09",
            _ => b"ic10",
        };
        let mut png = Cursor::new(Vec::new());
        icon.write_to(&mut png, ImageFormat::Png).map_err(unsaved)?;
        let png = png.into_inner();
        parts.extend(kind);
        parts.extend((png.len() as u32 + 8).to_be_bytes());
        parts.extend(png);
    }
    let mut data = b"icns".to_vec();
    data.extend((parts.len() as u32 + 8).to_be_bytes());
    data.extend(parts);
    Ok(data)
}

fn jpeg_xl(image: &Image) -> Result<Vec<u8>, String> {
    use zune_core::{bit_depth::BitDepth, colorspace::ColorSpace, options::EncoderOptions};

    let pixels = plain(image, 0)?;
    let (pixels, color) = if opaque(image) {
        let rgb = DynamicImage::ImageRgba8(pixels).into_rgb8();
        (rgb.into_raw(), ColorSpace::RGB)
    } else {
        (pixels.into_raw(), ColorSpace::RGBA)
    };
    let (w, h) = (image.width as usize, image.height as usize);
    let options = EncoderOptions::new(w, h, color, BitDepth::Eight);
    let mut data = Vec::new();
    zune_jpegxl::JxlSimpleEncoder::new(&pixels, options)
        .encode(&mut data)
        .map_err(|e| unsaved(format!("{e:?}")))?;
    Ok(data)
}

/// One flat picture, without layers.
fn photoshop(image: &Image) -> Result<Vec<u8>, String> {
    if image.width.max(image.height) > 30_000 {
        return Err("the picture is too large for a Photoshop file".to_string());
    }
    let pixels = plain(image, 0)?;
    let channels: u16 = if opaque(image) { 3 } else { 4 };
    let mut data = b"8BPS\0\x01\0\0\0\0\0\0".to_vec();
    data.extend(channels.to_be_bytes());
    data.extend(image.height.to_be_bytes());
    data.extend(image.width.to_be_bytes());
    // Eight bits a channel, in RGB; then no palette, resources or layers; then
    // the pixels, not compressed.
    data.extend([0, 8, 0, 3]);
    data.extend([0; 12]);
    data.extend([0; 2]);
    for c in 0..usize::from(channels) {
        data.extend(pixels.as_raw().iter().skip(c).step_by(4));
    }
    Ok(data)
}

type Sheet = (u32, u32, Vec<u8>);

/// A page, as a JPEG with its size.
fn sheet(image: &Image) -> Result<Sheet, String> {
    Ok((image.width, image.height, encode(image, "jpg", None)?))
}

/// A PDF with a picture to a page.
fn pdf(sheets: impl Iterator<Item = Result<Sheet, String>>) -> Result<Vec<u8>, String> {
    let mut data = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    // Where each object starts; the first two are written last.
    let mut places = vec![0, 0];
    let mut pages = Vec::new();
    for sheet in sheets {
        let (w, h, jpeg) = sheet?;
        let points = |v: u32| f64::from(v) * 72.0 / DOTS;
        let (pw, ph) = (points(w), points(h));
        let first = places.len() + 1;
        let draw = format!("q {pw:.2} 0 0 {ph:.2} 0 0 cm /P Do Q");
        let objects: [(String, Cow<[u8]>); 3] = [
            (
                format!(
                    "<</Type/Page/Parent 2 0 R/MediaBox[0 0 {pw:.2} {ph:.2}]\
                     /Resources<</XObject<</P {} 0 R>>>>/Contents {} 0 R>>",
                    first + 2,
                    first + 1
                ),
                Cow::default(),
            ),
            (
                format!("<</Length {}>>", draw.len()),
                Cow::Owned(draw.into_bytes()),
            ),
            (
                format!(
                    "<</Type/XObject/Subtype/Image/Width {w}/Height {h}/ColorSpace/DeviceRGB\
                     /BitsPerComponent 8/Filter/DCTDecode/Length {}>>",
                    jpeg.len()
                ),
                Cow::Owned(jpeg),
            ),
        ];
        pages.push(format!("{first} 0 R"));
        for (head, stream) in objects {
            places.push(data.len());
            data.extend(format!("{} 0 obj\n{head}\n", places.len()).bytes());
            if !stream.is_empty() {
                data.extend(b"stream\n");
                data.extend(stream.iter());
                data.extend(b"\nendstream\n");
            }
            data.extend(b"endobj\n");
        }
    }
    places[0] = data.len();
    data.extend(b"1 0 obj\n<</Type/Catalog/Pages 2 0 R>>\nendobj\n");
    places[1] = data.len();
    data.extend(
        format!(
            "2 0 obj\n<</Type/Pages/Kids[{}]/Count {}>>\nendobj\n",
            pages.join(" "),
            pages.len()
        )
        .bytes(),
    );
    let start = data.len();
    data.extend(format!("xref\n0 {}\n0000000000 65535 f \n", places.len() + 1).bytes());
    for place in &places {
        data.extend(format!("{place:010} 00000 n \n").bytes());
    }
    data.extend(
        format!(
            "trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{start}\n%%EOF\n",
            places.len() + 1
        )
        .bytes(),
    );
    Ok(data)
}

/// When, where and with what the picture was taken, for the new file. Left out
/// is what was only true of the old one: its size, turning and colours.
fn details(path: &Path) -> Option<Vec<u8>> {
    use exif::{experimental::Writer, Context, In, Tag};

    /// The most that fits in a JPEG.
    const ROOM: usize = 60_000;

    let data = crate::decode::read_capped(path, 256 << 20).ok()?;
    let blocks = crate::info::exif_blocks(&data);
    let mut seen = Vec::new();
    let mut to = Writer::new();
    for field in blocks.iter().flat_map(|b| b.fields()) {
        let keep = match field.tag.context() {
            Context::Tiff => [
                Tag::ImageDescription,
                Tag::Make,
                Tag::Model,
                Tag::Software,
                Tag::DateTime,
                Tag::Artist,
                Tag::Copyright,
            ]
            .contains(&field.tag),
            Context::Exif => ![
                Tag::MakerNote,
                Tag::PixelXDimension,
                Tag::PixelYDimension,
                Tag::ColorSpace,
                Tag::ComponentsConfiguration,
                Tag::CompressedBitsPerPixel,
            ]
            .contains(&field.tag),
            Context::Gps => true,
            _ => false,
        };
        if keep && field.ifd_num == In::PRIMARY && !seen.contains(&field.tag) {
            seen.push(field.tag);
            to.push_field(field);
        }
    }
    let mut out = Cursor::new(Vec::new());
    if seen.is_empty() || to.write(&mut out, true).is_err() || out.get_ref().len() > ROOM {
        return None;
    }
    Some(out.into_inner())
}
