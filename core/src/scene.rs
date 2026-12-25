//! Files drawn on demand: 3D models, which can be turned, and PDFs, which have
//! pages. Also the pictures made for fonts and design files.

use std::path::Path;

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
}

pub struct ModelScene(Mesh);

impl Scene {
    /// Whether `path` is a model or a document, for [`Scene::open`].
    pub fn is_for(path: &Path) -> bool {
        let format = format::of(path);
        format == "pdf" || is_model(&format)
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
            Scene::Pages(_) => Err(Error::Unsupported),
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
        }
    }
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
        ..Default::default()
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
        "ttf" | "otf" | "ttc" | "woff" => font(path),
        f if f == "pdf" || is_model(f) => Scene::open(path).and_then(|s| s.page(0, LONG)),
        f if previews::EXTENSIONS.contains(&f) => previews::draw(path, f),
        _ => return None,
    })
}

/// The ordinary font inside a web font, whose tables are compressed one by one.
fn unwrap_woff(data: &[u8]) -> Option<Vec<u8>> {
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
