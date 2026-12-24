//! Files drawn on demand: 3D models, which can be turned, and PDFs, which have
//! pages. Also the pictures made for fonts and Fusion files.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use crate::decode::{failed, finish, read_capped, Error, Frame, Image};
use crate::folder::extension;
use crate::mesh::{is_model, Mesh};

/// The view a model opens with.
const YAW: f32 = 0.6;
const PITCH: f32 = 0.5;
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
    pub fn open(path: &Path) -> Result<Scene, Error> {
        std::panic::catch_unwind(|| {
            if is_model(path) {
                Ok(Scene::Model(Box::new(ModelScene(Mesh::open(path)?))))
            } else if extension(path) == "pdf" {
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
            Scene::Model(model) => Ok(model.0.render(yaw, pitch, zoom, width, height)),
            Scene::Pages(_) => Err(Error::Unsupported),
        }
    }

    /// Draws a page, or for a model the opening view, `long` pixels on the
    /// longer side.
    pub fn page(&self, index: usize, long: u32) -> Result<Image, Error> {
        let long = long.clamp(64, 4096);
        match self {
            Scene::Model(model) => Ok(model.0.render(YAW, PITCH, 1.0, long, long * 3 / 4)),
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
    Some(match extension(path).as_str() {
        "stl" | "obj" | "3mf" | "pdf" => Scene::open(path).and_then(|s| s.page(0, LONG)),
        "f3d" | "f3z" => fusion(path),
        "ttf" | "otf" | "ttc" => font(path),
        _ => return None,
    })
}

/// Fusion files are zips that carry pictures of the design.
fn fusion(path: &Path) -> Result<Image, Error> {
    let file = File::open(path).map_err(failed)?;
    let mut archive = zip::ZipArchive::new(BufReader::new(file)).map_err(failed)?;
    let mut best: Option<(u64, String)> = None;
    for i in 0..archive.len() {
        let entry = archive.by_index_raw(i).map_err(failed)?;
        let Ok(original) = entry.name().map(|n| n.into_owned()) else {
            continue;
        };
        let name = original.to_ascii_lowercase();
        let picture = name.ends_with(".png") || name.ends_with(".jpg");
        if picture && name.contains("preview") && best.as_ref().is_none_or(|b| entry.size() > b.0) {
            best = Some((entry.size(), original));
        }
    }
    let (_, name) = best.ok_or_else(|| failed("this design holds no preview"))?;
    let data = crate::text::entry(&mut archive, &name, 64 * 1024 * 1024).map_err(failed)?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(512 * 1024 * 1024);
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .map_err(failed)?;
    reader.limits(limits);
    Ok(finish(reader.decode().map_err(failed)?, None))
}

/// A sample of a font.
fn font(path: &Path) -> Result<Image, Error> {
    use resvg::{tiny_skia, usvg};

    let mut fonts = usvg::fontdb::Database::new();
    fonts.load_font_data(read_capped(path, 64 * 1024 * 1024)?);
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
