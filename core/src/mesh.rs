//! 3D models: reads STL, OBJ and 3MF, and draws them without a graphics card,
//! so that every system shows the same thing and thumbnails come free.

use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use quick_xml::events::{BytesStart, Event};
use rayon::prelude::*;

use crate::decode::{failed, read_capped, Error, Frame, Image};
use crate::format;
use crate::models::{self, Drawing};

/// About 360 MB of memory, and far more than any screen can show.
pub(crate) const MAX_TRIANGLES: usize = 10_000_000;
pub(crate) const MAX_FILE: u64 = 768 * 1024 * 1024;

pub(crate) type Point = [f32; 3];
pub(crate) type Triangle = [Point; 3];

pub(crate) struct Mesh {
    /// Y up, facing the viewer along +Z.
    triangles: Vec<Triangle>,
    lines: Vec<[Point; 2]>,
    centre: Point,
    radius: f32,
    /// A drawing on one plane, to be seen from straight above.
    pub(crate) flat: bool,
}

pub(crate) fn is_model(format: &str) -> bool {
    matches!(format, "stl" | "obj" | "3mf") || models::EXTENSIONS.contains(&format)
}

impl Mesh {
    pub(crate) fn open(path: &Path) -> Result<Mesh, Error> {
        let format = format::of(path);
        // Printing formats have Z up; OBJ follows the screen's Y.
        let solid = |triangles, z_up| Drawing {
            triangles,
            z_up,
            ..Default::default()
        };
        let Drawing {
            mut triangles,
            mut lines,
            z_up,
        } = match format.as_str() {
            "stl" => solid(stl(&read_capped(path, MAX_FILE)?)?, true),
            "obj" => solid(obj(&read_capped(path, MAX_FILE)?)?, false),
            "3mf" => solid(three_mf(path)?, true),
            _ => models::open(path, &format)?,
        };
        triangles.retain(|t| t.iter().flatten().all(|v| v.is_finite()));
        if triangles.is_empty() && lines.is_empty() {
            return Err(failed("there is nothing in it to draw"));
        }
        let mut heights = triangles
            .iter()
            .flatten()
            .chain(lines.iter().flatten())
            .map(|p| p[2]);
        let first = heights.next().unwrap_or(0.0);
        // Drawings are made to be seen from above, even with a little depth.
        let flat = matches!(format.as_str(), "dxf" | "kml" | "gpx" | "geojson")
            || z_up && heights.all(|z| z == first);
        if z_up && !flat {
            for p in triangles
                .iter_mut()
                .flatten()
                .chain(lines.iter_mut().flatten())
            {
                *p = [p[0], p[2], -p[1]];
            }
        }
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in triangles.iter().flatten().chain(lines.iter().flatten()) {
            for i in 0..3 {
                low[i] = low[i].min(p[i]);
                high[i] = high[i].max(p[i]);
            }
        }
        if flat {
            crop(&lines, &mut low, &mut high);
        }
        let centre = [0, 1, 2].map(|i| (low[i] + high[i]) / 2.0);
        let radius = [0, 1, 2]
            .map(|i| (high[i] - low[i]) / 2.0)
            .iter()
            .map(|h| h * h)
            .sum::<f32>()
            .sqrt();
        if !(radius > 0.0 && radius.is_finite()) {
            return Err(failed("the model has no size"));
        }
        Ok(Mesh {
            triangles,
            lines,
            centre,
            radius,
            flat,
        })
    }

    /// Triangles and lines, Y up unless it is flat.
    pub(crate) fn into_parts(self) -> (Vec<Triangle>, Vec<[Point; 2]>) {
        (self.triangles, self.lines)
    }

    /// `yaw` and `pitch` are in radians; `zoom` 1 fits the whole model. The
    /// background is transparent.
    pub(crate) fn render(&self, yaw: f32, pitch: f32, zoom: f32, width: u32, height: u32) -> Image {
        let (width, height) = (
            width.clamp(16, 4096) as usize,
            height.clamp(16, 4096) as usize,
        );
        // Drawn at twice the size and averaged down, to smooth the edges.
        let (w, h) = (width * 2, height * 2);
        let zoom = if zoom.is_finite() {
            zoom.clamp(0.05, 50.0)
        } else {
            1.0
        };
        let scale = 0.47 * w.min(h) as f32 / self.radius * zoom;
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let project = |p: &Point| {
            let [x, y, z] = [0, 1, 2].map(|i| p[i] - self.centre[i]);
            // Turn about the vertical, then tip towards the viewer.
            let (x, z) = (x * cy + z * sy, z * cy - x * sy);
            let (y, z) = (y * cp - z * sp, z * cp + y * sp);
            [
                w as f32 / 2.0 + x * scale,
                h as f32 / 2.0 - y * scale,
                z * scale,
            ]
        };

        // Each band of rows is drawn by one thread, from the triangles that
        // reach into it.
        const BAND: usize = 64;
        let projected: Vec<Triangle> = self
            .triangles
            .par_iter()
            .map(|t| [project(&t[0]), project(&t[1]), project(&t[2])])
            .collect();
        let mut bands: Vec<Vec<u32>> = vec![Vec::new(); h.div_ceil(BAND)];
        for (i, t) in projected.iter().enumerate() {
            let top = t[0][1].min(t[1][1]).min(t[2][1]);
            let bottom = t[0][1].max(t[1][1]).max(t[2][1]);
            let left = t[0][0].min(t[1][0]).min(t[2][0]);
            let right = t[0][0].max(t[1][0]).max(t[2][0]);
            if bottom < 0.0 || top >= h as f32 || right < 0.0 || left >= w as f32 {
                continue;
            }
            let first = top.max(0.0) as usize / BAND;
            let last = (bottom as usize).min(h - 1) / BAND;
            for band in &mut bands[first..=last] {
                band.push(i as u32);
            }
        }
        // In pixels of the large picture, so that lines stay visible when a
        // big picture is shown small.
        let thick = if self.lines.len() > 50_000 && !self.flat {
            // Dense paths would run together.
            2
        } else {
            (w.min(h) as f32 / 650.0).clamp(2.0, 6.0) as usize
        };
        // A few thousand loose points need to be large to show at all.
        let dots = self.triangles.is_empty() && self.lines.iter().take(50).all(|[a, b]| a == b);
        let thick = if dots && self.lines.len() < 20_000 {
            8
        } else {
            thick
        };
        let strokes: Vec<[Point; 2]> = self
            .lines
            .par_iter()
            .map(|l| [project(&l[0]), project(&l[1])])
            .collect();
        let mut strokes_in: Vec<Vec<u32>> = vec![Vec::new(); h.div_ceil(BAND)];
        for (i, [a, b]) in strokes.iter().enumerate() {
            let (top, bottom) = (a[1].min(b[1]) - 4.0, a[1].max(b[1]) + 4.0);
            if bottom < 0.0 || top >= h as f32 || a[0].max(b[0]) < -4.0 || a[0].min(b[0]) > w as f32
            {
                continue;
            }
            let last = (bottom as usize).min(h - 1) / BAND;
            for band in &mut strokes_in[top.max(0.0) as usize / BAND..=last] {
                band.push(i as u32);
            }
        }
        let mut large = vec![0u8; w * h * 4];
        large
            .par_chunks_mut(w * BAND * 4)
            .zip(bands.par_iter().zip(strokes_in.par_iter()))
            .enumerate()
            .for_each(|(band, (pixels, (list, lines)))| {
                let mut depth = vec![f32::MIN; pixels.len() / 4];
                for &i in list {
                    fill(&projected[i as usize], band * BAND, w, pixels, &mut depth);
                }
                for &i in lines {
                    stroke(
                        &strokes[i as usize],
                        thick,
                        band * BAND,
                        w,
                        pixels,
                        &mut depth,
                    );
                }
            });

        let mut pixels = vec![0u8; width * height * 4];
        pixels
            .par_chunks_mut(width * 4)
            .enumerate()
            .for_each(|(y, row)| {
                for (x, out) in row.chunks_exact_mut(4).enumerate() {
                    for c in 0..4 {
                        let at = |dx: usize, dy: usize| {
                            u32::from(large[((y * 2 + dy) * w + x * 2 + dx) * 4 + c])
                        };
                        out[c] = ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8;
                    }
                }
            });
        Image {
            width: width as u32,
            height: height as u32,
            frames: vec![Frame {
                pixels,
                delay_ms: 0,
            }],
        }
    }
}

/// Leaves out of the opening view the odd stray shape far from a drawing,
/// which would shrink the rest to a dot.
fn crop(lines: &[[Point; 2]], low: &mut Point, high: &mut Point) {
    if lines.len() < 20 {
        return;
    }
    let middle = [0, 1].map(|axis| {
        let mut at: Vec<f32> = lines.iter().map(|l| l[0][axis]).collect();
        at.sort_unstable_by(f32::total_cmp);
        (at[at.len() / 10], at[at.len() - 1 - at.len() / 10])
    });
    // Grows from the crowded middle to whatever lies within reach of it.
    let mut view = middle;
    let size = |v: &[(f32, f32); 2]| (v[0].1 - v[0].0).max(v[1].1 - v[1].0);
    for _ in 0..64 {
        let reach = size(&view) * 3.0;
        let mut wider = view;
        for p in lines.iter().flatten() {
            if (0..2).all(|i| p[i] >= view[i].0 - reach && p[i] <= view[i].1 + reach) {
                for i in 0..2 {
                    wider[i] = (wider[i].0.min(p[i]), wider[i].1.max(p[i]));
                }
            }
        }
        if wider == view {
            break;
        }
        view = wider;
    }
    let main = size(&view);
    if main > 0.0 && (high[0] - low[0]).max(high[1] - low[1]) > main * 4.0 {
        for i in 0..2 {
            (low[i], high[i]) = view[i];
        }
    }
}

/// Draws the part of a line that falls in the band starting at row `top`. A
/// line without length is a dot.
fn stroke(
    [a, b]: &[Point; 2],
    thick: usize,
    top: usize,
    width: usize,
    pixels: &mut [u8],
    depth: &mut [f32],
) {
    let rows = pixels.len() / 4 / width;
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    // The stretch of the line, from 0 to 1, inside the band and the picture.
    let (mut from, mut to) = (0.0f32, 1.0f32);
    for (start, change, low, high) in [
        (a[0], d[0], -4.0, width as f32 + 4.0),
        (a[1], d[1], top as f32 - 4.0, (top + rows) as f32 + 4.0),
    ] {
        if change.abs() < 1e-6 {
            if start < low || start > high {
                return;
            }
            continue;
        }
        let (p, q) = ((low - start) / change, (high - start) / change);
        from = from.max(p.min(q));
        to = to.min(p.max(q));
    }
    if from > to {
        return;
    }
    let length = d[0].hypot(d[1]);
    // Lines across the view are lighter, which tells the sides of a solid
    // apart.
    let across = if length > 0.0 {
        (d[0] / length).abs()
    } else {
        1.0
    };
    let colour = [130.0, 165.0, 205.0].map(|c: f32| (c * (0.65 + 0.55 * across)) as u8);
    let steps = (d[0].abs().max(d[1].abs()) * (to - from)).ceil().max(1.0) as usize;
    for i in 0..=steps {
        let t = from + (to - from) * i as f32 / steps as f32;
        let (x, y) = (a[0] + d[0] * t, a[1] + d[1] * t);
        // Slightly towards the viewer, to win over the face it edges.
        let z = a[2] + d[2] * t + 1.0;
        for spot in 0..thick * thick {
            let half = (thick - 1) as f32 / 2.0;
            let px = (x + (spot % thick) as f32 - half).floor();
            let py = (y + (spot / thick) as f32 - half).floor();
            if px < 0.0 || px >= width as f32 || py < top as f32 || py >= (top + rows) as f32 {
                continue;
            }
            let at = (py as usize - top) * width + px as usize;
            if z > depth[at] {
                depth[at] = z;
                pixels[at * 4..at * 4 + 4].copy_from_slice(&[colour[0], colour[1], colour[2], 255]);
            }
        }
    }
}

/// Paints the part of a triangle that falls in the band starting at row `top`.
fn fill(t: &Triangle, top: usize, width: usize, pixels: &mut [u8], depth: &mut [f32]) {
    let [a, b, c] = t;
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    if area.abs() < 1e-9 {
        return;
    }
    // Flat shading from the surface's direction. Many files wind their
    // triangles carelessly, so both sides are lit alike.
    let u = [b[0] - a[0], a[1] - b[1], b[2] - a[2]];
    let v = [c[0] - a[0], a[1] - c[1], c[2] - a[2]];
    let mut n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if length == 0.0 {
        return;
    }
    let towards = if n[2] < 0.0 { -length } else { length };
    n = n.map(|v| v / towards);
    let light = (n[0] * -0.37 + n[1] * 0.56 + n[2] * 0.74).max(0.0);
    let shade = 0.28 + 0.72 * light;
    let colour = [130.0, 165.0, 205.0].map(|c: f32| (c * shade) as u8);

    let rows = pixels.len() / 4 / width;
    let low_y = a[1].min(b[1]).min(c[1]).max(top as f32) as usize;
    let high_y = (a[1].max(b[1]).max(c[1]).ceil().max(0.0) as usize).min(top + rows);
    let low_x = a[0].min(b[0]).min(c[0]).max(0.0) as usize;
    let high_x = (a[0].max(b[0]).max(c[0]).ceil().max(0.0) as usize).min(width);
    for y in low_y..high_y {
        let py = y as f32 + 0.5;
        for x in low_x..high_x {
            let px = x as f32 + 0.5;
            let w0 = ((b[0] - px) * (c[1] - py) - (b[1] - py) * (c[0] - px)) / area;
            let w1 = ((c[0] - px) * (a[1] - py) - (c[1] - py) * (a[0] - px)) / area;
            let w2 = 1.0 - w0 - w1;
            // A whisker of slack closes the seams between neighbours.
            if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                continue;
            }
            let z = w0 * a[2] + w1 * b[2] + w2 * c[2];
            let at = (y - top) * width + x;
            if z > depth[at] {
                depth[at] = z;
                pixels[at * 4..at * 4 + 4].copy_from_slice(&[colour[0], colour[1], colour[2], 255]);
            }
        }
    }
}

pub(crate) fn too_many() -> Error {
    failed("the model is too detailed to show")
}

fn stl(data: &[u8]) -> Result<Vec<Triangle>, Error> {
    let count = data
        .get(80..84)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    // Some binary files also begin with "solid", so the size decides.
    let exact = count.is_some_and(|n| n.checked_mul(50) == data.len().checked_sub(84));
    if !exact && data.trim_ascii_start().starts_with(b"solid") {
        let mut points = Vec::new();
        for line in data.split(|&b| b == b'\n') {
            if let Some(rest) = line.trim_ascii_start().strip_prefix(b"vertex") {
                points.extend(point(&mut words(rest)));
                if points.len() > MAX_TRIANGLES * 3 {
                    return Err(too_many());
                }
            }
        }
        return Ok(points.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect());
    }
    let records = data.get(84..).ok_or_else(|| failed("not an STL file"))?;
    let count = count.unwrap_or(0).min(records.len() / 50);
    if count > MAX_TRIANGLES {
        return Err(too_many());
    }
    Ok(records
        .chunks_exact(50)
        .take(count)
        .map(|r| {
            let float = |at: usize| f32::from_le_bytes([r[at], r[at + 1], r[at + 2], r[at + 3]]);
            [12, 24, 36].map(|at| [float(at), float(at + 4), float(at + 8)])
        })
        .collect())
}

fn words(line: &[u8]) -> impl Iterator<Item = &str> {
    line.split(|b| b.is_ascii_whitespace())
        .filter(|w| !w.is_empty())
        .filter_map(|w| std::str::from_utf8(w).ok())
}

fn point<'a>(words: &mut impl Iterator<Item = &'a str>) -> Option<Point> {
    let mut next = || words.next()?.parse().ok();
    Some([next()?, next()?, next()?])
}

fn obj(data: &[u8]) -> Result<Vec<Triangle>, Error> {
    let mut points: Vec<Point> = Vec::new();
    let mut triangles = Vec::new();
    for line in data.split(|&b| b == b'\n') {
        let mut words = words(line);
        match words.next() {
            // A vertex that cannot be read still takes its number.
            Some("v") => points.push(point(&mut words).unwrap_or([f32::NAN; 3])),
            Some("f") => {
                // "7", "7/1" or "7//3"; negative numbers count from the end.
                let face: Vec<Point> = words
                    .filter_map(|w| {
                        let n: i64 = w.split('/').next()?.parse().ok()?;
                        let at = if n < 0 {
                            points.len() as i64 + n
                        } else {
                            n - 1
                        };
                        points.get(usize::try_from(at).ok()?).copied()
                    })
                    .collect();
                for pair in face.windows(2).skip(1) {
                    triangles.push([face[0], pair[0], pair[1]]);
                }
                if triangles.len() > MAX_TRIANGLES {
                    return Err(too_many());
                }
            }
            _ => {}
        }
    }
    Ok(triangles)
}

/// A 3MF transform: three axes and a move, applied to a row vector.
type Matrix = [f32; 12];
const UNMOVED: Matrix = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];

fn apply(m: &Matrix, p: Point) -> Point {
    [0, 1, 2].map(|i| p[0] * m[i] + p[1] * m[3 + i] + p[2] * m[6 + i] + m[9 + i])
}

/// `first` then `second`.
fn combine(first: &Matrix, second: &Matrix) -> Matrix {
    let mut out = [0.0; 12];
    for row in 0..4 {
        for column in 0..3 {
            let mut sum: f32 = (0..3)
                .map(|k| first[row * 3 + k] * second[k * 3 + column])
                .sum();
            if row == 3 {
                sum += second[9 + column];
            }
            out[row * 3 + column] = sum;
        }
    }
    out
}

/// Another object, placed: its file (if not this one), its number and where.
type Part = (Option<String>, u32, Matrix);

#[derive(Default)]
struct Object {
    points: Vec<Point>,
    faces: Vec<[u32; 3]>,
    parts: Vec<Part>,
}

#[derive(Default)]
struct Document {
    objects: HashMap<u32, Object>,
    build: Vec<Part>,
}

fn attribute(e: &BytesStart, name: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == name)
        .map(|a| String::from_utf8_lossy(&a.value).into_owned())
}

fn part(e: &BytesStart) -> Option<Part> {
    let id = attribute(e, b"objectid")?.parse().ok()?;
    let matrix = attribute(e, b"transform")
        .and_then(|t| {
            let values: Vec<f32> = t
                .split_whitespace()
                .filter_map(|v| v.parse().ok())
                .collect();
            values.try_into().ok()
        })
        .unwrap_or(UNMOVED);
    let path = attribute(e, b"path").map(|p| p.trim_start_matches('/').to_string());
    Some((path, id, matrix))
}

fn document(xml: impl std::io::BufRead) -> Result<Document, Error> {
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut buffer = Vec::new();
    let mut document = Document::default();
    let mut id = None;
    let mut object = Object::default();
    let mut total = 0;
    loop {
        match reader.read_event_into(&mut buffer).map_err(failed)? {
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                b"object" => {
                    id = attribute(&e, b"id").and_then(|v| v.parse().ok());
                    object = Object::default();
                }
                b"vertex" => {
                    let at = |n: &[u8]| attribute(&e, n)?.parse::<f32>().ok();
                    object.points.push(match (at(b"x"), at(b"y"), at(b"z")) {
                        (Some(x), Some(y), Some(z)) => [x, y, z],
                        _ => [f32::NAN; 3],
                    });
                    total += 1;
                }
                b"triangle" => {
                    let at = |n: &[u8]| attribute(&e, n)?.parse::<u32>().ok();
                    if let (Some(a), Some(b), Some(c)) = (at(b"v1"), at(b"v2"), at(b"v3")) {
                        object.faces.push([a, b, c]);
                    }
                    total += 1;
                }
                b"component" => object.parts.extend(part(&e)),
                b"item" => document.build.extend(part(&e)),
                _ => {}
            },
            Event::End(e) if e.local_name().as_ref() == b"object" => {
                if let Some(id) = id.take() {
                    document.objects.insert(id, std::mem::take(&mut object));
                }
            }
            Event::Eof => break,
            _ => {}
        }
        if total > MAX_TRIANGLES * 2 {
            return Err(too_many());
        }
        buffer.clear();
    }
    Ok(document)
}

struct Assembly {
    archive: zip::ZipArchive<BufReader<File>>,
    documents: HashMap<String, Document>,
    triangles: Vec<Triangle>,
    /// Objects placed so far: a small file could otherwise refer to itself
    /// over and over.
    placed: usize,
}

impl Assembly {
    fn load(&mut self, name: &str) -> Result<(), Error> {
        if !self.documents.contains_key(name) {
            if self.documents.len() >= 256 {
                return Err(too_many());
            }
            let entry = self.archive.by_name(name).map_err(failed)?;
            let limited = std::io::Read::take(entry, MAX_FILE);
            let parsed = document(BufReader::new(limited))?;
            self.documents.insert(name.to_string(), parsed);
        }
        Ok(())
    }

    fn place(&mut self, name: &str, id: u32, matrix: Matrix, depth: u32) -> Result<(), Error> {
        self.placed += 1;
        if depth > 16 || self.placed > 100_000 {
            return Err(too_many());
        }
        self.load(name)?;
        let Some(object) = self.documents[name].objects.get(&id) else {
            return Ok(());
        };
        if self.triangles.len() + object.faces.len() > MAX_TRIANGLES {
            return Err(too_many());
        }
        for face in &object.faces {
            let corner = |i: u32| object.points.get(i as usize).map(|&p| apply(&matrix, p));
            if let (Some(a), Some(b), Some(c)) = (corner(face[0]), corner(face[1]), corner(face[2]))
            {
                self.triangles.push([a, b, c]);
            }
        }
        for (path, id, own) in object.parts.clone() {
            let path = path.unwrap_or_else(|| name.to_string());
            self.place(&path, id, combine(&own, &matrix), depth + 1)?;
        }
        Ok(())
    }
}

fn three_mf(path: &Path) -> Result<Vec<Triangle>, Error> {
    let file = File::open(path).map_err(failed)?;
    let archive = zip::ZipArchive::new(BufReader::new(file)).map_err(failed)?;
    let root = archive
        .file_names()
        .filter_map(Result::ok)
        .filter(|n| n.to_ascii_lowercase().ends_with(".model"))
        // The main model sits above the folder of its parts.
        .min_by_key(|n| (n.matches('/').count(), n.len()))
        .ok_or_else(|| failed("no model inside"))?
        .to_string();
    let mut assembly = Assembly {
        archive,
        documents: HashMap::new(),
        triangles: Vec::new(),
        placed: 0,
    };
    assembly.load(&root)?;
    let mut build = assembly.documents[&root].build.clone();
    if build.is_empty() {
        build = assembly.documents[&root]
            .objects
            .keys()
            .map(|&id| (None, id, UNMOVED))
            .collect();
    }
    for (path, id, matrix) in build {
        let path = path.unwrap_or_else(|| root.clone());
        assembly.place(&path, id, matrix, 0)?;
    }
    Ok(assembly.triangles)
}
