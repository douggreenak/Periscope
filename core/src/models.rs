//! More 3D and drawing formats: PLY, OFF, AMF, glTF, DXF, G-code, STEP and
//! IGES. The last four are drawn as lines.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;

use quick_xml::events::Event;
use serde_json::Value;

use crate::decode::{failed, read_capped, Error};
use crate::mesh::{too_many, Point, Triangle, MAX_FILE, MAX_TRIANGLES};

pub(crate) const EXTENSIONS: &[&str] = &[
    "ply", "off", "amf", "gltf", "glb", "dxf", "gcode", "gco", "nc", "ngc", "bgcode", "step",
    "stp", "p21", "iges", "igs", "fbx", "dae", "3ds", "lwo", "wrl", "vrml", "x3d", "usda", "usdc",
    "usd", "usdz", "abc", "e57", "laz", "vox", "las", "pcd", "xyz", "gbr", "ger", "gtl", "gbl",
    "gto", "gbo", "gts", "gbs", "gko", "drl", "plt", "hpgl", "shp", "geojson", "kml", "gpx",
    "dgn7",
];

pub(crate) const MAX_LINES: usize = 6_000_000;
/// Curves are drawn as this many straight pieces to a full turn.
const TURN: f64 = 64.0;

#[derive(Default)]
pub(crate) struct Drawing {
    pub triangles: Vec<Triangle>,
    pub lines: Vec<[Point; 2]>,
    /// Whether Z is up, as in most engineering files, rather than Y.
    pub z_up: bool,
}

impl Drawing {
    pub(crate) fn line(&mut self, a: [f64; 3], b: [f64; 3]) -> Result<(), Error> {
        if self.lines.len() >= MAX_LINES {
            return Err(too_many());
        }
        self.lines.push([single(a), single(b)]);
        Ok(())
    }

    pub(crate) fn path(&mut self, points: &[[f64; 3]]) -> Result<(), Error> {
        for pair in points.windows(2) {
            self.line(pair[0], pair[1])?;
        }
        Ok(())
    }

    pub(crate) fn dots(&mut self, points: &[Point]) {
        let skip = points.len().div_ceil(MAX_LINES).max(1);
        self.lines = points.iter().step_by(skip).map(|&p| [p, p]).collect();
    }

    pub(crate) fn face(&mut self, points: &[Point]) -> Result<(), Error> {
        for pair in points.windows(2).skip(1) {
            if self.triangles.len() >= MAX_TRIANGLES {
                return Err(too_many());
            }
            self.triangles.push([points[0], pair[0], pair[1]]);
        }
        Ok(())
    }
}

pub(crate) fn single(p: [f64; 3]) -> Point {
    p.map(|v| v as f32)
}

pub(crate) fn open(path: &Path, format: &str) -> Result<Drawing, Error> {
    let data = read_capped(path, MAX_FILE)?;
    let mut drawing = match format {
        "ply" => ply(&data)?,
        "off" => off(&data)?,
        "amf" => amf(&data)?,
        "gltf" | "glb" => gltf(&data, path)?,
        "dxf" => dxf(&data)?,
        "step" | "stp" | "p21" => step(&data)?,
        "iges" | "igs" => iges(&data)?,
        "bgcode" => {
            gcode(&crate::packed::plain_gcode(&data).ok_or_else(|| failed("the file is damaged"))?)?
        }
        "gcode" | "gco" | "nc" | "ngc" => gcode(&data)?,
        _ => crate::shapes::open(&data, format)?,
    };
    let fine = |p: &Point| p.iter().all(|v| v.is_finite());
    drawing.lines.retain(|l| l.iter().all(fine));
    Ok(drawing)
}

pub(crate) fn tokens(data: &[u8]) -> impl Iterator<Item = &str> {
    data.split(|b| b.is_ascii_whitespace())
        .filter(|w| !w.is_empty())
        .filter_map(|w| std::str::from_utf8(w).ok())
}

// ---- PLY ----

struct Property {
    name: String,
    kind: String,
    /// The type of the count, for a list.
    count: Option<String>,
}

fn ply(data: &[u8]) -> Result<Drawing, Error> {
    let end = memchr::memmem::find(data, b"end_header").ok_or_else(|| failed("not a PLY file"))?;
    let body = end + data[end..].iter().position(|&b| b == b'\n').unwrap_or(0) + 1;
    let header = String::from_utf8_lossy(&data[..end]);
    let mut format = "";
    let mut elements: Vec<(String, usize, Vec<Property>)> = Vec::new();
    for line in header.lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        match w.as_slice() {
            ["format", f, ..] => format = f,
            ["element", name, count] => {
                elements.push((name.to_string(), count.parse().map_err(failed)?, Vec::new()))
            }
            ["property", "list", count, kind, name] => {
                if let Some(e) = elements.last_mut() {
                    e.2.push(Property {
                        name: name.to_string(),
                        kind: kind.to_string(),
                        count: Some(count.to_string()),
                    });
                }
            }
            ["property", kind, name] => {
                if let Some(e) = elements.last_mut() {
                    e.2.push(Property {
                        name: name.to_string(),
                        kind: kind.to_string(),
                        count: None,
                    });
                }
            }
            _ => {}
        }
    }
    let body = data.get(body..).unwrap_or_default();
    let mut words = tokens(body);
    let mut rest = body;
    let ascii = format == "ascii";
    let big = format == "binary_big_endian";
    let mut next = |kind: &str| -> Option<f64> {
        if ascii {
            return words.next()?.parse().ok();
        }
        let size = match kind {
            "char" | "uchar" | "int8" | "uint8" => 1,
            "short" | "ushort" | "int16" | "uint16" => 2,
            "double" | "float64" => 8,
            _ => 4,
        };
        let (now, later) = rest.split_at_checked(size)?;
        rest = later;
        let mut b = [0u8; 8];
        b[..size].copy_from_slice(now);
        if big {
            b[..size].reverse();
        }
        Some(match kind {
            "char" | "int8" => b[0] as i8 as f64,
            "uchar" | "uint8" => b[0] as f64,
            "short" | "int16" => i16::from_le_bytes([b[0], b[1]]) as f64,
            "ushort" | "uint16" => u16::from_le_bytes([b[0], b[1]]) as f64,
            "int" | "int32" => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
            "uint" | "uint32" => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
            "double" | "float64" => f64::from_le_bytes(b),
            _ => f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
        })
    };

    let mut out = Drawing::default();
    let mut points: Vec<Point> = Vec::new();
    'all: for (name, count, properties) in &elements {
        if properties.is_empty() {
            continue;
        }
        for _ in 0..*count {
            let mut p = [f32::NAN; 3];
            for property in properties {
                if let Some(counted) = &property.count {
                    let Some(n) = next(counted) else { break 'all };
                    let mut corners = Vec::new();
                    for _ in 0..n.max(0.0) as usize {
                        let Some(v) = next(&property.kind) else {
                            break 'all;
                        };
                        if corners.len() < 4096 {
                            corners.extend(points.get(v as usize).copied());
                        }
                    }
                    if name == "face" && property.name.starts_with("vert") {
                        out.face(&corners)?;
                    }
                } else {
                    let Some(v) = next(&property.kind) else {
                        break 'all;
                    };
                    match property.name.as_str() {
                        "x" => p[0] = v as f32,
                        "y" => p[1] = v as f32,
                        "z" => p[2] = v as f32,
                        _ => {}
                    }
                }
            }
            if name == "vertex" {
                if points.len() >= MAX_TRIANGLES {
                    return Err(too_many());
                }
                points.push(p);
            }
        }
    }
    // A scan without surfaces: its points.
    if out.triangles.is_empty() {
        out.dots(&points);
    }
    Ok(out)
}

// ---- OFF ----

fn off(data: &[u8]) -> Result<Drawing, Error> {
    let text = String::from_utf8_lossy(data);
    let mut words = text
        .lines()
        .map(|l| l.split('#').next().unwrap_or(""))
        .flat_map(str::split_whitespace)
        .peekable();
    if words.peek().is_some_and(|w| w.ends_with("OFF")) {
        words.next();
    }
    let mut next = || words.next()?.parse::<f32>().ok();
    let bad = || failed("the file is cut short");
    let (count, faces) = (next().ok_or_else(bad)?, next().ok_or_else(bad)?);
    next();
    let mut points = Vec::new();
    for _ in 0..count as usize {
        match (next(), next(), next()) {
            (Some(x), Some(y), Some(z)) => points.push([x, y, z]),
            _ => return Err(bad()),
        }
    }
    let mut out = Drawing::default();
    // Colours may follow each face, so the lines matter here.
    let rows = text
        .lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter(|l| !l.is_empty())
        .skip(
            if text.trim_start().starts_with(|c: char| c.is_ascii_digit()) {
                1
            } else {
                2
            } + points.len(),
        );
    for row in rows.take(faces as usize) {
        let n: Vec<usize> = row
            .split_whitespace()
            .map_while(|w| w.parse().ok())
            .collect();
        if let Some((&count, corners)) = n.split_first() {
            let corners: Vec<Point> = corners
                .iter()
                .take(count)
                .filter_map(|&i| points.get(i).copied())
                .collect();
            out.face(&corners)?;
        }
    }
    Ok(out)
}

// ---- AMF ----

fn amf(data: &[u8]) -> Result<Drawing, Error> {
    let mut unpacked = Vec::new();
    if data.starts_with(b"PK") {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(data)).map_err(failed)?;
        let inner = archive.by_index(0).map_err(failed)?;
        inner
            .take(MAX_FILE)
            .read_to_end(&mut unpacked)
            .map_err(failed)?;
    }
    let xml: &[u8] = if unpacked.is_empty() { data } else { &unpacked };
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut out = Drawing {
        z_up: true,
        ..Default::default()
    };
    let mut buffer = Vec::new();
    let mut points: Vec<Point> = Vec::new();
    let mut text = String::new();
    let mut p = [f32::NAN; 3];
    let mut corners = [usize::MAX; 3];
    loop {
        match reader.read_event_into(&mut buffer).map_err(failed)? {
            Event::Start(e) => {
                // Each object numbers its own corners from zero.
                if e.local_name().as_ref() == b"mesh" {
                    points.clear();
                }
                text.clear();
            }
            Event::Text(t) => text.push_str(&String::from_utf8_lossy(&t)),
            Event::End(e) => {
                let value = text.trim();
                match e.local_name().as_ref() {
                    b"x" => p[0] = value.parse().unwrap_or(f32::NAN),
                    b"y" => p[1] = value.parse().unwrap_or(f32::NAN),
                    b"z" => p[2] = value.parse().unwrap_or(f32::NAN),
                    b"v1" => corners[0] = value.parse().unwrap_or(usize::MAX),
                    b"v2" => corners[1] = value.parse().unwrap_or(usize::MAX),
                    b"v3" => corners[2] = value.parse().unwrap_or(usize::MAX),
                    b"vertex" => points.push(p),
                    b"triangle" => {
                        let face: Vec<Point> = corners
                            .iter()
                            .filter_map(|&i| points.get(i).copied())
                            .collect();
                        out.face(&face)?;
                    }
                    _ => {}
                }
                text.clear();
            }
            Event::Eof => break,
            _ => {}
        }
        if points.len() > MAX_TRIANGLES {
            return Err(too_many());
        }
        buffer.clear();
    }
    Ok(out)
}

// ---- glTF ----

/// Column-major, as glTF writes them.
pub(crate) type Matrix = [f64; 16];
pub(crate) const UNMOVED: Matrix = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// `a` applied after `b`.
pub(crate) fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    let mut out = [0.0; 16];
    for column in 0..4 {
        for row in 0..4 {
            out[column * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[column * 4 + k]).sum();
        }
    }
    out
}

pub(crate) fn transform(m: &Matrix, p: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r])
}

pub(crate) fn base64(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut held) = (0u32, 0);
    for &c in text {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => continue,
        };
        bits = bits << 6 | u32::from(v);
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
        }
    }
    out
}

struct Gltf {
    json: Value,
    buffers: Vec<Vec<u8>>,
}

impl Gltf {
    fn number(&self, at: &Value, key: &str) -> usize {
        at[key].as_u64().unwrap_or(0) as usize
    }

    /// Reads an accessor's numbers, as they are.
    fn read(&self, index: usize) -> Option<Vec<f64>> {
        let accessor = &self.json["accessors"][index];
        let view = &self.json["bufferViews"][accessor["bufferView"].as_u64()? as usize];
        let buffer = self.buffers.get(self.number(view, "buffer"))?;
        let start = self
            .number(view, "byteOffset")
            .checked_add(self.number(accessor, "byteOffset"))?;
        let parts = match accessor["type"].as_str()? {
            "SCALAR" => 1,
            "VEC3" => 3,
            _ => return None,
        };
        let kind = accessor["componentType"].as_u64()?;
        let size = match kind {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            _ => 4,
        };
        let stride = match self.number(view, "byteStride") {
            0 => size * parts,
            n => n,
        };
        let count = self.number(accessor, "count");
        if count > MAX_TRIANGLES * 3 || count.checked_mul(stride)? > buffer.len() + stride {
            return None;
        }
        let mut out = Vec::with_capacity(count * parts);
        for i in 0..count {
            for part in 0..parts {
                let at = start.checked_add(i * stride + part * size)?;
                let b = buffer.get(at..at + size)?;
                out.push(match kind {
                    5121 => b[0] as f64,
                    5123 => u16::from_le_bytes([b[0], b[1]]) as f64,
                    5125 => u32::from_le_bytes(b.try_into().ok()?) as f64,
                    5126 => f32::from_le_bytes(b.try_into().ok()?) as f64,
                    _ => return None,
                });
            }
        }
        Some(out)
    }

    fn node(
        &self,
        index: usize,
        parent: &Matrix,
        depth: u32,
        placed: &mut usize,
        out: &mut Drawing,
    ) -> Result<(), Error> {
        *placed += 1;
        if depth > 64 || *placed > 100_000 {
            return Err(too_many());
        }
        let node = &self.json["nodes"][index];
        let list = |key: &str| -> Vec<f64> {
            node[key]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_f64).collect())
                .unwrap_or_default()
        };
        let own: Matrix = list("matrix").try_into().unwrap_or_else(|_| {
            let t: [f64; 3] = list("translation").try_into().unwrap_or([0.0; 3]);
            let s: [f64; 3] = list("scale").try_into().unwrap_or([1.0; 3]);
            let [x, y, z, w]: [f64; 4] =
                list("rotation").try_into().unwrap_or([0.0, 0.0, 0.0, 1.0]);
            let mut m = UNMOVED;
            m[0] = (1.0 - 2.0 * (y * y + z * z)) * s[0];
            m[1] = 2.0 * (x * y + z * w) * s[0];
            m[2] = 2.0 * (x * z - y * w) * s[0];
            m[4] = 2.0 * (x * y - z * w) * s[1];
            m[5] = (1.0 - 2.0 * (x * x + z * z)) * s[1];
            m[6] = 2.0 * (y * z + x * w) * s[1];
            m[8] = 2.0 * (x * z + y * w) * s[2];
            m[9] = 2.0 * (y * z - x * w) * s[2];
            m[10] = (1.0 - 2.0 * (x * x + y * y)) * s[2];
            m[12..15].copy_from_slice(&t);
            m
        });
        let matrix = multiply(parent, &own);
        if let Some(mesh) = node["mesh"].as_u64() {
            for primitive in self.json["meshes"][mesh as usize]["primitives"]
                .as_array()
                .into_iter()
                .flatten()
            {
                self.primitive(primitive, &matrix, out)?;
            }
        }
        for child in node["children"].as_array().into_iter().flatten() {
            if let Some(child) = child.as_u64() {
                self.node(child as usize, &matrix, depth + 1, placed, out)?;
            }
        }
        Ok(())
    }

    fn primitive(&self, p: &Value, matrix: &Matrix, out: &mut Drawing) -> Result<(), Error> {
        if !p["extensions"]["KHR_draco_mesh_compression"].is_null() {
            return Err(failed(
                "this model is compressed in a way Periscope cannot read",
            ));
        }
        let Some(points) = p["attributes"]["POSITION"]
            .as_u64()
            .and_then(|i| self.read(i as usize))
        else {
            return Ok(());
        };
        let points: Vec<Point> = points
            .chunks_exact(3)
            .map(|p| single(transform(matrix, [p[0], p[1], p[2]])))
            .collect();
        let order: Vec<usize> = match p["indices"].as_u64() {
            Some(i) => match self.read(i as usize) {
                Some(v) => v.into_iter().map(|v| v as usize).collect(),
                None => return Ok(()),
            },
            None => (0..points.len()).collect(),
        };
        let at = |i: usize| points.get(i).copied();
        let mut face = |a: usize, b: usize, c: usize| match (at(a), at(b), at(c)) {
            (Some(a), Some(b), Some(c)) => out.face(&[a, b, c]),
            _ => Ok(()),
        };
        match p["mode"].as_u64().unwrap_or(4) {
            4 => {
                for t in order.chunks_exact(3) {
                    face(t[0], t[1], t[2])?;
                }
            }
            5 => {
                for t in order.windows(3) {
                    face(t[0], t[1], t[2])?;
                }
            }
            6 => {
                for t in order.windows(2).skip(1) {
                    face(order[0], t[0], t[1])?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn gltf(data: &[u8], path: &Path) -> Result<Drawing, Error> {
    let mut inside = None;
    let json = if data.starts_with(b"glTF") {
        let mut at = 12;
        let mut json: &[u8] = &[];
        while let Some(head) = data.get(at..at + 8) {
            let size = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
            let chunk = &data[at + 8..data.len().min((at + 8).saturating_add(size))];
            match &head[4..] {
                b"JSON" => json = chunk,
                b"BIN\0" => inside = Some(chunk.to_vec()),
                _ => {}
            }
            at = (at + 8).saturating_add(size);
        }
        json
    } else {
        data
    };
    let json: Value = serde_json::from_slice(json).map_err(failed)?;
    let mut buffers = Vec::new();
    for buffer in json["buffers"].as_array().into_iter().flatten().take(1024) {
        buffers.push(match buffer["uri"].as_str() {
            None => inside.take().unwrap_or_default(),
            Some(uri) if uri.starts_with("data:") => {
                base64(uri.split_once(',').map_or("", |u| u.1).as_bytes())
            }
            // Only files beside the model: a model should not be able to
            // reach elsewhere on the disk.
            Some(uri) => {
                let name = uri.replace("%20", " ");
                let plain = Path::new(&name)
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_)));
                match path.parent().filter(|_| plain) {
                    Some(folder) => read_capped(&folder.join(name), MAX_FILE)
                        .map_err(|_| failed("a file that belongs with this model is missing"))?,
                    None => Vec::new(),
                }
            }
        });
    }
    let gltf = Gltf { json, buffers };
    let mut out = Drawing::default();
    let scene = gltf.number(&gltf.json, "scene");
    let roots: Vec<usize> = gltf.json["scenes"][scene]["nodes"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| Some(v.as_u64()? as usize))
                .collect()
        })
        .unwrap_or_default();
    let mut placed = 0;
    for root in roots {
        gltf.node(root, &UNMOVED, 0, &mut placed, &mut out)?;
    }
    Ok(out)
}

// ---- Curves ----

fn add(a: [f64; 3], b: [f64; 3], times: f64) -> [f64; 3] {
    [0, 1, 2].map(|i| a[i] + b[i] * times)
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let length = dot(a, a).sqrt();
    (length > 1e-12 && length.is_finite()).then(|| a.map(|v| v / length))
}

/// Points along `centre + x cos t + y sin t`.
fn arc(centre: [f64; 3], x: [f64; 3], y: [f64; 3], from: f64, to: f64) -> Vec<[f64; 3]> {
    let sweep = to - from;
    if !sweep.is_finite() {
        return Vec::new();
    }
    let steps = ((sweep.abs() / std::f64::consts::TAU * TURN).ceil()).clamp(2.0, 512.0) as usize;
    (0..=steps)
        .map(|i| {
            let t = from + sweep * i as f64 / steps as f64;
            add(add(centre, x, t.cos()), y, t.sin())
        })
        .collect()
}

/// Points along a B-spline, by de Boor's method. `points` carry their weights.
fn spline(degree: usize, points: &[[f64; 4]], knots: &[f64]) -> Vec<[f64; 3]> {
    let n = points.len();
    if degree == 0 || degree > 16 || n <= degree || knots.len() < n + degree + 1 {
        return points.iter().map(|p| [p[0], p[1], p[2]]).collect();
    }
    let (low, high) = (knots[degree], knots[n]);
    let steps = ((n - degree) * 8).clamp(8, 2000);
    let mut out = Vec::with_capacity(steps + 1);
    let mut span = degree;
    for i in 0..=steps {
        let t = low + (high - low) * i as f64 / steps as f64;
        while span + 1 < n && t >= knots[span + 1] {
            span += 1;
        }
        let mut d: Vec<[f64; 4]> = (0..=degree)
            .map(|j| {
                let [x, y, z, w] = points[span - degree + j];
                [x * w, y * w, z * w, w]
            })
            .collect();
        for r in 1..=degree {
            for j in (r..=degree).rev() {
                let left = knots[span - degree + j];
                let width = knots[span + 1 + j - r] - left;
                let a = if width > 0.0 { (t - left) / width } else { 0.0 };
                for c in 0..4 {
                    d[j][c] = d[j - 1][c] * (1.0 - a) + d[j][c] * a;
                }
            }
        }
        let [x, y, z, w] = d[degree];
        if w != 0.0 {
            out.push([x / w, y / w, z / w]);
        }
    }
    out
}

// ---- DXF ----

type Pair<'a> = (i32, &'a str);

struct Entity<'a> {
    kind: &'a str,
    pairs: Vec<Pair<'a>>,
}

impl Entity<'_> {
    fn number(&self, code: i32) -> Option<f64> {
        let (_, v) = self.pairs.iter().find(|p| p.0 == code)?;
        v.parse().ok()
    }

    fn or(&self, code: i32, default: f64) -> f64 {
        self.number(code).unwrap_or(default)
    }

    fn all(&self, code: i32) -> Vec<f64> {
        self.pairs
            .iter()
            .filter(|p| p.0 == code)
            .filter_map(|p| p.1.parse().ok())
            .collect()
    }

    fn text(&self, code: i32) -> &str {
        self.pairs.iter().find(|p| p.0 == code).map_or("", |p| p.1)
    }

    /// The point whose X is under `code`.
    fn point(&self, code: i32) -> [f64; 3] {
        [
            self.or(code, 0.0),
            self.or(code + 10, 0.0),
            self.or(code + 20, 0.0),
        ]
    }

    /// Every point whose X is under `code`.
    fn points(&self, code: i32) -> Vec<[f64; 3]> {
        let mut out: Vec<[f64; 3]> = Vec::new();
        for (c, v) in &self.pairs {
            let v = v.parse().unwrap_or(0.0);
            if *c == code {
                out.push([v, 0.0, 0.0]);
            } else if let Some(last) = out.last_mut() {
                if *c == code + 10 {
                    last[1] = v;
                } else if *c == code + 20 {
                    last[2] = v;
                }
            }
        }
        out
    }
}

struct Dxf<'a> {
    blocks: HashMap<&'a str, ([f64; 3], Vec<Entity<'a>>)>,
    placed: usize,
    out: Drawing,
}

/// Points between two polyline corners, curved by `bulge`.
fn bulge(a: [f64; 3], b: [f64; 3], bulge: f64) -> Vec<[f64; 3]> {
    if bulge.abs() < 1e-9 {
        return vec![a, b];
    }
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let k = (1.0 - bulge * bulge) / (4.0 * bulge);
    let centre = [
        (a[0] + b[0]) / 2.0 - dy * k,
        (a[1] + b[1]) / 2.0 + dx * k,
        a[2],
    ];
    let start = (a[1] - centre[1]).atan2(a[0] - centre[0]);
    let radius = (a[0] - centre[0]).hypot(a[1] - centre[1]);
    arc(
        centre,
        [radius, 0.0, 0.0],
        [0.0, radius, 0.0],
        start,
        start + 4.0 * bulge.atan(),
    )
}

impl<'a> Dxf<'a> {
    fn draw(&mut self, entities: &[Entity<'a>], m: &Matrix, depth: u32) -> Result<(), Error> {
        let mut at = 0;
        while let Some(e) = entities.get(at) {
            at += 1;
            let mut paths: Vec<Vec<[f64; 3]>> = Vec::new();
            // Flat shapes may be drawn on the underside of their plane.
            let mirrored = e.or(230, 1.0) < 0.0;
            match e.kind {
                "LINE" => {
                    let path = vec![e.point(10), e.point(11)];
                    self.path(m, &path)?;
                    continue;
                }
                "CIRCLE" | "ARC" => {
                    let r = e.or(40, 0.0);
                    let (from, mut to) = if e.kind == "ARC" {
                        (e.or(50, 0.0).to_radians(), e.or(51, 360.0).to_radians())
                    } else {
                        (0.0, std::f64::consts::TAU)
                    };
                    if to <= from {
                        to += std::f64::consts::TAU;
                    }
                    paths.push(arc(e.point(10), [r, 0.0, 0.0], [0.0, r, 0.0], from, to));
                }
                "ELLIPSE" => {
                    let x = e.point(11);
                    let normal = [e.or(210, 0.0), e.or(220, 0.0), e.or(230, 1.0)];
                    let y = cross(normal, x).map(|v| v * e.or(40, 1.0));
                    let (from, mut to) = (e.or(41, 0.0), e.or(42, std::f64::consts::TAU));
                    if to <= from {
                        to += std::f64::consts::TAU;
                    }
                    self.path(m, &arc(e.point(10), x, y, from, to))?;
                    continue;
                }
                "SPLINE" => {
                    let controls: Vec<[f64; 4]> = e
                        .points(10)
                        .into_iter()
                        .zip(e.all(41).into_iter().chain(std::iter::repeat(1.0)))
                        .map(|(p, w)| [p[0], p[1], p[2], w])
                        .collect();
                    let path = if controls.is_empty() {
                        e.points(11)
                    } else {
                        spline(e.or(71, 3.0) as usize, &controls, &e.all(40))
                    };
                    self.path(m, &path)?;
                    continue;
                }
                "LWPOLYLINE" => {
                    let mut corners: Vec<([f64; 3], f64)> = Vec::new();
                    let height = e.or(38, 0.0);
                    for (code, v) in &e.pairs {
                        let v = v.parse().unwrap_or(0.0);
                        match code {
                            10 => corners.push(([v, 0.0, height], 0.0)),
                            20 => {
                                if let Some(c) = corners.last_mut() {
                                    c.0[1] = v;
                                }
                            }
                            42 => {
                                if let Some(c) = corners.last_mut() {
                                    c.1 = v;
                                }
                            }
                            _ => {}
                        }
                    }
                    paths = joined(&corners, e.or(70, 0.0) as i64 & 1 != 0);
                }
                "POLYLINE" => {
                    let flags = e.or(70, 0.0) as i64;
                    let mut corners = Vec::new();
                    let mut faces = Vec::new();
                    while let Some(v) = entities.get(at).filter(|v| v.kind == "VERTEX") {
                        at += 1;
                        let own = v.or(70, 0.0) as i64;
                        if own & 128 != 0 && own & 64 == 0 {
                            faces.push([71, 72, 73, 74].map(|c| v.or(c, 0.0).abs() as usize));
                        } else {
                            corners.push((v.point(10), v.or(42, 0.0)));
                        }
                    }
                    if flags & 64 != 0 {
                        for f in faces {
                            let face: Vec<Point> = f
                                .iter()
                                .filter_map(|&i| corners.get(i.checked_sub(1)?))
                                .map(|c| single(transform(m, c.0)))
                                .collect();
                            self.out.face(&face)?;
                        }
                        continue;
                    }
                    if flags & 16 != 0 {
                        // A grid of corners, `71` by `72`.
                        let across = (e.or(72, 0.0) as usize).max(1);
                        let grid: Vec<_> = corners.iter().map(|c| c.0).collect();
                        for row in grid.chunks(across) {
                            self.path(m, row)?;
                        }
                        for i in 0..across {
                            let column: Vec<_> =
                                grid.iter().skip(i).step_by(across).copied().collect();
                            self.path(m, &column)?;
                        }
                        continue;
                    }
                    paths = joined(&corners, flags & 1 != 0);
                }
                "3DFACE" => {
                    let face = [10, 11, 12, 13].map(|c| single(transform(m, e.point(c))));
                    self.out.face(&face)?;
                    continue;
                }
                "SOLID" | "TRACE" => {
                    // The last two corners come crossed.
                    let face = [10, 11, 13, 12].map(|c| single(transform(m, e.point(c))));
                    self.out.face(&face)?;
                    continue;
                }
                "POINT" => {
                    let p = e.point(10);
                    paths.push(vec![p, p]);
                }
                "INSERT" => {
                    self.insert(e, m, depth)?;
                    continue;
                }
                _ => continue,
            }
            for mut path in paths {
                if mirrored {
                    path.iter_mut().for_each(|p| *p = [-p[0], p[1], -p[2]]);
                }
                self.path(m, &path)?;
            }
        }
        Ok(())
    }

    fn path(&mut self, m: &Matrix, path: &[[f64; 3]]) -> Result<(), Error> {
        let path: Vec<_> = path.iter().map(|&p| transform(m, p)).collect();
        self.out.path(&path)
    }

    fn insert(&mut self, e: &Entity<'a>, m: &Matrix, depth: u32) -> Result<(), Error> {
        self.placed += 1;
        if depth > 16 || self.placed > 200_000 {
            return Err(too_many());
        }
        let name = e.pairs.iter().find(|p| p.0 == 2).map_or("", |p| p.1);
        // Taken out while it is drawn, so that it cannot hold itself.
        let Some((base, entities)) = self.blocks.remove(name) else {
            return Ok(());
        };
        let (sin, cos) = e.or(50, 0.0).to_radians().sin_cos();
        let (sx, sy, sz) = (e.or(41, 1.0), e.or(42, 1.0), e.or(43, 1.0));
        let to = e.point(10);
        let (columns, rows) = (
            e.or(70, 1.0).clamp(1.0, 1000.0),
            e.or(71, 1.0).clamp(1.0, 1000.0),
        );
        let mut result = Ok(());
        'grid: for row in 0..rows as usize {
            for column in 0..columns as usize {
                let (dx, dy) = (e.or(44, 0.0) * column as f64, e.or(45, 0.0) * row as f64);
                let at = [
                    to[0] + dx * cos - dy * sin,
                    to[1] + dx * sin + dy * cos,
                    to[2],
                ];
                let place: Matrix = [
                    cos * sx,
                    sin * sx,
                    0.0,
                    0.0,
                    -sin * sy,
                    cos * sy,
                    0.0,
                    0.0,
                    0.0,
                    0.0,
                    sz,
                    0.0,
                    at[0],
                    at[1],
                    at[2],
                    1.0,
                ];
                let mut shift = UNMOVED;
                shift[12..15].copy_from_slice(&base.map(|v| -v));
                let whole = multiply(m, &multiply(&place, &shift));
                result = self.draw(&entities, &whole, depth + 1);
                if result.is_err() {
                    break 'grid;
                }
            }
        }
        self.blocks.insert(name, (base, entities));
        result
    }
}

fn joined(corners: &[([f64; 3], f64)], closed: bool) -> Vec<Vec<[f64; 3]>> {
    let mut out: Vec<_> = corners
        .windows(2)
        .map(|w| bulge(w[0].0, w[1].0, w[0].1))
        .collect();
    if let (true, Some(first), Some(last)) = (closed, corners.first(), corners.last()) {
        out.push(bulge(last.0, first.0, last.1));
    }
    out
}

fn dxf(data: &[u8]) -> Result<Drawing, Error> {
    if data.starts_with(b"AutoCAD Binary DXF") {
        return Err(failed("binary DXF drawings cannot be read"));
    }
    let text = String::from_utf8_lossy(data);
    let mut lines = text.lines().map(str::trim);
    let mut section = "";
    let mut blocks = HashMap::new();
    let mut block: Option<(&str, [f64; 3], Vec<Entity>)> = None;
    let mut entities: Vec<Entity> = Vec::new();
    let mut held: Option<Entity> = None;
    let mut done = false;
    while !done {
        let pair = lines.next().zip(lines.next());
        let (code, value) = match pair {
            Some((c, v)) => (c.parse().unwrap_or(-1), v),
            None => {
                done = true;
                (0, "EOF")
            }
        };
        if code != 0 {
            if let Some(e) = &mut held {
                e.pairs.push((code, value));
            }
            continue;
        }
        if let Some(e) = held.take() {
            match e.kind {
                "SECTION" => {
                    section = e.pairs.iter().find(|p| p.0 == 2).map_or("", |p| p.1);
                }
                "BLOCK" => {
                    let name = e.pairs.iter().find(|p| p.0 == 2).map_or("", |p| p.1);
                    block = Some((name, e.point(10), Vec::new()));
                }
                "ENDBLK" => {
                    if let Some((name, base, entities)) = block.take() {
                        blocks.insert(name, (base, entities));
                    }
                }
                // Drawn on the paper layout, not in the model.
                _ if e.text(67) == "1" => {}
                _ => match (&mut block, section) {
                    (Some(b), _) => b.2.push(e),
                    (None, "ENTITIES") => entities.push(e),
                    _ => {}
                },
            }
        }
        held = Some(Entity {
            kind: value,
            pairs: Vec::new(),
        });
    }
    let mut dxf = Dxf {
        blocks,
        placed: 0,
        out: Drawing::default(),
    };
    dxf.draw(&entities, &UNMOVED, 0)?;
    Ok(dxf.out)
}

// ---- G-code ----

/// The path of a printer's nozzle or a mill's cutter, without the moves
/// between cuts.
fn gcode(data: &[u8]) -> Result<Drawing, Error> {
    let mut out = Drawing {
        z_up: true,
        ..Default::default()
    };
    let mut travels = Vec::new();
    let mut at = [0.0f64; 3];
    let mut extruded = 0.0;
    let (mut relative, mut relative_e) = (false, false);
    let mut scale = 1.0;
    let mut mode = 0;
    let mut extrudes = false;
    for line in data.split(|&b| b == b'\n') {
        let line = line.split(|&b| b == b';').next().unwrap_or_default();
        let line = String::from_utf8_lossy(line).to_ascii_uppercase();
        let mut values: [Option<f64>; 26] = [None; 26];
        let mut codes = Vec::new();
        let mut rest = line.trim();
        while let Some(letter) = rest.chars().next() {
            if letter == '(' {
                rest = rest.split_once(')').map_or("", |r| r.1).trim_start();
                continue;
            }
            rest = rest[letter.len_utf8()..].trim_start();
            if !letter.is_ascii_uppercase() {
                continue;
            }
            let end = rest
                .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
                .unwrap_or(rest.len());
            let value: Option<f64> = rest[..end].parse().ok();
            rest = rest[end..].trim_start();
            match (letter, value) {
                ('G' | 'M', Some(v)) => codes.push((letter, (v * 10.0) as i64)),
                (_, v) => values[(letter as u8 - b'A') as usize] = v,
            }
        }
        // Settings of the machine have numbers for X, Y and Z too, and move nothing.
        if codes.iter().any(|c| c.0 == 'M') && !codes.iter().any(|c| c.0 == 'G') {
            values = [None; 26];
        }
        let get = |c: u8| values[(c - b'A') as usize];
        let mut set = false;
        for code in codes {
            match code {
                ('G', 0) => mode = 0,
                ('G', 10) => mode = 1,
                ('G', 20) => mode = 2,
                ('G', 30) => mode = 3,
                ('G', 200) => scale = 25.4,
                ('G', 210) => scale = 1.0,
                ('G', 900) => (relative, relative_e) = (false, false),
                ('G', 910) => (relative, relative_e) = (true, true),
                ('M', 820) => relative_e = false,
                ('M', 830) => relative_e = true,
                ('G', 920) => {
                    set = true;
                    if let Some(e) = get(b'E') {
                        extruded = e;
                    }
                    for (i, c) in b"XYZ".iter().copied().enumerate() {
                        if let Some(v) = get(c) {
                            at[i] = v * scale;
                        }
                    }
                }
                // Homing, dwelling and the like use the same letters.
                ('G', 40 | 100 | 280 | 290 | 530) => set = true,
                _ => {}
            }
        }
        if set || (get(b'X'), get(b'Y'), get(b'Z')) == (None, None, None) && mode < 2 {
            continue;
        }
        let mut to = at;
        for (i, c) in b"XYZ".iter().copied().enumerate() {
            if let Some(v) = get(c) {
                to[i] = if relative {
                    at[i] + v * scale
                } else {
                    v * scale
                };
            }
        }
        let feeding = match get(b'E') {
            Some(e) => {
                let more = if relative_e { e > 0.0 } else { e > extruded };
                if !relative_e {
                    extruded = e;
                }
                extrudes |= more;
                more
            }
            None => false,
        };
        let path = match (mode, get(b'I'), get(b'J')) {
            (2 | 3, None, None) if to == at => continue,
            (2 | 3, i, j) if i.is_some() || j.is_some() => {
                let centre = [
                    at[0] + i.unwrap_or(0.0) * scale,
                    at[1] + j.unwrap_or(0.0) * scale,
                ];
                let radius = (at[0] - centre[0]).hypot(at[1] - centre[1]);
                let from = (at[1] - centre[1]).atan2(at[0] - centre[0]);
                let mut end = (to[1] - centre[1]).atan2(to[0] - centre[0]);
                let turn = std::f64::consts::TAU;
                if mode == 2 && end >= from - 1e-9 {
                    end -= turn;
                } else if mode == 3 && end <= from + 1e-9 {
                    end += turn;
                }
                let mut path = arc(
                    [centre[0], centre[1], at[2]],
                    [radius, 0.0, 0.0],
                    [0.0, radius, 0.0],
                    from,
                    end,
                );
                let last = path.len().max(2) - 1;
                for (i, p) in path.iter_mut().enumerate() {
                    p[2] += (to[2] - at[2]) * i as f64 / last as f64;
                }
                path
            }
            _ => vec![at, to],
        };
        if feeding {
            out.path(&path)?;
        } else if mode > 0 && !extrudes {
            // Mills never feed plastic: every cutting move counts.
            for pair in path.windows(2) {
                if travels.len() < MAX_LINES {
                    travels.push([single(pair[0]), single(pair[1])]);
                }
            }
        }
        at = to;
    }
    if !extrudes {
        out.lines = travels;
    }
    Ok(out)
}

// ---- STEP ----

#[derive(Clone, Debug)]
enum Arg<'a> {
    Ref(u32),
    Number(f64),
    List(Vec<Arg<'a>>),
    /// A nested record, or one part of a complex one.
    Record(&'a str, Vec<Arg<'a>>),
    Other(&'a str),
}

impl<'a> Arg<'a> {
    fn list(&self) -> &[Arg<'a>] {
        match self {
            Arg::List(l) => l,
            _ => &[],
        }
    }
    fn number(&self) -> Option<f64> {
        match self {
            Arg::Number(n) => Some(*n),
            _ => None,
        }
    }
    fn reference(&self) -> Option<u32> {
        match self {
            Arg::Ref(n) => Some(*n),
            _ => None,
        }
    }
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Parser<'a> {
    fn space(&mut self) {
        let bytes = self.text.as_bytes();
        loop {
            while bytes.get(self.at).is_some_and(u8::is_ascii_whitespace) {
                self.at += 1;
            }
            if self.text[self.at..].starts_with("/*") {
                let end = self.text[self.at..].find("*/");
                self.at += end.map_or(self.text.len() - self.at, |e| e + 2);
            } else {
                return;
            }
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.space();
        let found = self.text.as_bytes().get(self.at) == Some(&c);
        self.at += usize::from(found);
        found
    }

    fn word(&mut self, fits: impl Fn(u8) -> bool) -> &'a str {
        let bytes = self.text.as_bytes();
        let start = self.at;
        while bytes.get(self.at).is_some_and(|&b| fits(b)) {
            self.at += 1;
        }
        &self.text[start..self.at]
    }

    /// The arguments after an opening bracket.
    fn list(&mut self, depth: u32) -> Option<Vec<Arg<'a>>> {
        let mut out = Vec::new();
        if depth > 32 {
            return None;
        }
        loop {
            if self.eat(b')') {
                return Some(out);
            }
            if self.eat(b',') {
                continue;
            }
            let before = self.at;
            out.push(self.value(depth)?);
            if self.at == before {
                return None;
            }
        }
    }

    fn value(&mut self, depth: u32) -> Option<Arg<'a>> {
        self.space();
        let c = *self.text.as_bytes().get(self.at)?;
        Some(match c {
            b'#' => {
                self.at += 1;
                Arg::Ref(self.word(|b| b.is_ascii_digit()).parse().ok()?)
            }
            b'(' => {
                self.at += 1;
                Arg::List(self.list(depth + 1)?)
            }
            b'\'' => {
                let start = self.at + 1;
                loop {
                    self.at += 1;
                    self.at += self.text[self.at..].find('\'')?;
                    // Two quotes stand for one.
                    if self.text.as_bytes().get(self.at + 1) == Some(&b'\'') {
                        self.at += 1;
                    } else {
                        break;
                    }
                }
                self.at += 1;
                Arg::Other(&self.text[start..self.at - 1])
            }
            b'0'..=b'9' | b'-' | b'+' => {
                let word = self
                    .word(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+' | b'E' | b'e'));
                Arg::Number(word.parse().unwrap_or(f64::NAN))
            }
            b'A'..=b'Z' | b'a'..=b'z' | b'_' => {
                let name = self.word(|b| b.is_ascii_alphanumeric() || b == b'_');
                if self.eat(b'(') {
                    Arg::Record(name, self.list(depth + 1)?)
                } else {
                    Arg::Other(name)
                }
            }
            b'.' => {
                self.at += 1;
                let name = self.word(|b| b != b'.' && b != b',' && b != b')');
                self.eat(b'.');
                Arg::Other(name)
            }
            _ => {
                let start = self.at;
                self.at += 1;
                while !self.text.is_char_boundary(self.at) {
                    self.at += 1;
                }
                Arg::Other(&self.text[start..self.at])
            }
        })
    }
}

struct Step<'a> {
    /// A plain entity is one record; a complex one is several.
    entities: HashMap<u32, Vec<(&'a str, Vec<Arg<'a>>)>>,
}

impl<'a> Step<'a> {
    fn part(&self, id: u32, name: &str) -> Option<&[Arg<'a>]> {
        self.entities
            .get(&id)?
            .iter()
            .find(|p| p.0 == name)
            .map(|p| p.1.as_slice())
    }

    fn point(&self, id: u32) -> Option<[f64; 3]> {
        let args = self
            .part(id, "CARTESIAN_POINT")
            .or_else(|| self.part(id, "DIRECTION"))?;
        let v: Vec<f64> = args.get(1)?.list().iter().filter_map(Arg::number).collect();
        Some([
            *v.first()?,
            v.get(1).copied().unwrap_or(0.0),
            v.get(2).copied().unwrap_or(0.0),
        ])
    }

    fn vertex(&self, arg: &Arg) -> Option<[f64; 3]> {
        self.point(
            self.part(arg.reference()?, "VERTEX_POINT")?
                .get(1)?
                .reference()?,
        )
    }

    /// Where something sits: its origin and three axes.
    fn axes(&self, arg: &Arg) -> Option<([f64; 3], [[f64; 3]; 3])> {
        let a = self.part(arg.reference()?, "AXIS2_PLACEMENT_3D")?;
        let origin = self.point(a.get(1)?.reference()?)?;
        let read = |i: usize| self.point(a.get(i)?.reference()?);
        let z = read(2).and_then(unit).unwrap_or([0.0, 0.0, 1.0]);
        let hint = read(3).unwrap_or([1.0, 0.0, 0.0]);
        let x = unit(add(hint, z, -dot(hint, z)))
            .or_else(|| unit(cross([0.0, 1.0, 0.0], z)))
            .or_else(|| unit(cross([1.0, 0.0, 0.0], z)))?;
        Some((origin, [x, cross(z, x), z]))
    }

    fn placement(&self, arg: &Arg) -> Option<Matrix> {
        let (o, [x, y, z]) = self.axes(arg)?;
        Some([
            x[0], x[1], x[2], 0.0, y[0], y[1], y[2], 0.0, z[0], z[1], z[2], 0.0, o[0], o[1], o[2],
            1.0,
        ])
    }

    /// The points along the curve `id` from `a` to `b`.
    fn curve(&self, id: u32, a: [f64; 3], b: [f64; 3], forward: bool, depth: u32) -> Vec<[f64; 3]> {
        let straight = vec![a, b];
        for wrapper in [
            "SURFACE_CURVE",
            "SEAM_CURVE",
            "INTERSECTION_CURVE",
            "TRIMMED_CURVE",
        ] {
            if let Some(args) = self.part(id, wrapper).filter(|_| depth < 8) {
                return match args.get(1).and_then(Arg::reference) {
                    Some(inner) => self.curve(inner, a, b, forward, depth + 1),
                    None => straight,
                };
            }
        }
        let round = self
            .part(id, "CIRCLE")
            .and_then(|c| Some((c, c.get(2)?.number()?, c.get(2)?.number()?)))
            .or_else(|| {
                self.part(id, "ELLIPSE")
                    .and_then(|c| Some((c, c.get(2)?.number()?, c.get(3)?.number()?)))
            });
        if let Some((args, rx, ry)) = round {
            let Some((centre, [x, y, _])) = args.get(1).and_then(|p| self.axes(p)) else {
                return straight;
            };
            let angle = |p: [f64; 3]| {
                let d = add(p, centre, -1.0);
                (dot(d, y) / ry).atan2(dot(d, x) / rx)
            };
            let (from, mut to) = (angle(a), angle(b));
            let turn = std::f64::consts::TAU;
            if forward && to <= from + 1e-7 {
                to += turn;
            } else if !forward && to >= from - 1e-7 {
                to -= turn;
            }
            return arc(centre, x.map(|v| v * rx), y.map(|v| v * ry), from, to);
        }
        self.bspline(id).unwrap_or(straight)
    }

    fn bspline(&self, id: u32) -> Option<Vec<[f64; 3]>> {
        // Either one record, or split over the parts of a complex one.
        let (degree, points, counts, knots) = match self.part(id, "B_SPLINE_CURVE_WITH_KNOTS")? {
            a if a.len() >= 8 => (&a[1], &a[2], &a[6], &a[7]),
            a => {
                let b = self.part(id, "B_SPLINE_CURVE")?;
                (b.first()?, b.get(1)?, a.first()?, a.get(1)?)
            }
        };
        let weights: Vec<f64> = self
            .part(id, "RATIONAL_B_SPLINE_CURVE")
            .and_then(|r| r.first())
            .map(|w| w.list().iter().filter_map(Arg::number).collect())
            .unwrap_or_default();
        let points: Vec<[f64; 4]> = points
            .list()
            .iter()
            .filter_map(|p| self.point(p.reference()?))
            .enumerate()
            .map(|(i, p)| [p[0], p[1], p[2], weights.get(i).copied().unwrap_or(1.0)])
            .collect();
        let mut all = Vec::new();
        for (count, knot) in counts.list().iter().zip(knots.list()) {
            let (n, k) = (count.number()?, knot.number()?);
            all.extend(std::iter::repeat_n(k, n.clamp(0.0, 64.0) as usize));
        }
        Some(spline(degree.number()? as usize, &points, &all))
    }

    /// Every edge reachable from the items of a shape. Those edges are added
    /// to `drawn`.
    fn edges(
        &self,
        from: &[Arg],
        out: &mut Drawing,
        drawn: &mut HashSet<u32>,
    ) -> Result<(), Error> {
        let mut seen = HashSet::new();
        let mut waiting: Vec<u32> = Vec::new();
        refs(from, &mut waiting);
        while let Some(id) = waiting.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Some(parts) = self.entities.get(&id) else {
                continue;
            };
            if let Some(e) = self.part(id, "EDGE_CURVE") {
                drawn.insert(id);
                let ends = e
                    .get(1)
                    .and_then(|a| self.vertex(a))
                    .zip(e.get(2).and_then(|b| self.vertex(b)));
                if let (Some((a, b)), Some(curve)) = (ends, e.get(3).and_then(Arg::reference)) {
                    let forward = !matches!(e.get(4), Some(Arg::Other("F")));
                    out.path(&self.curve(curve, a, b, forward, 0))?;
                }
                continue;
            }
            if let Some(points) = self.part(id, "POLYLINE").and_then(|p| p.get(1)) {
                let path: Vec<_> = points
                    .list()
                    .iter()
                    .filter_map(|p| self.point(p.reference()?))
                    .collect();
                out.path(&path)?;
                continue;
            }
            for (_, args) in parts {
                refs(args, &mut waiting);
            }
        }
        Ok(())
    }
}

fn refs(args: &[Arg], out: &mut Vec<u32>) {
    for a in args {
        match a {
            Arg::Ref(id) => out.push(*id),
            Arg::List(l) | Arg::Record(_, l) => refs(l, out),
            _ => {}
        }
    }
}

/// Undoes a placement, whose axes are square to one another.
fn inverse(m: &Matrix) -> Matrix {
    let mut out = UNMOVED;
    for r in 0..3 {
        for c in 0..3 {
            out[c * 4 + r] = m[r * 4 + c];
        }
    }
    let o = [m[12], m[13], m[14]];
    for r in 0..3 {
        out[12 + r] = -(0..3).map(|k| out[k * 4 + r] * o[k]).sum::<f64>();
    }
    out
}

fn step(data: &[u8]) -> Result<Drawing, Error> {
    let text = String::from_utf8_lossy(data);
    let start = text.find("DATA").unwrap_or(0);
    let mut parser = Parser {
        text: &text,
        at: start,
    };
    let mut entities = HashMap::new();
    // Each entity is `#12=NAME(...);` or `#12=(NAME(...)NAME(...));`.
    while let Some(next) = text[parser.at..].find('#') {
        parser.at += next + 1;
        let Ok(id) = parser.word(|b| b.is_ascii_digit()).parse::<u32>() else {
            continue;
        };
        if !parser.eat(b'=') {
            continue;
        }
        let parts = match parser.value(0) {
            Some(Arg::Record(name, args)) => vec![(name, args)],
            Some(Arg::List(parts)) => parts
                .into_iter()
                .filter_map(|p| match p {
                    Arg::Record(name, args) => Some((name, args)),
                    _ => None,
                })
                .collect(),
            _ => continue,
        };
        entities.insert(id, parts);
        if entities.len() > 20_000_000 {
            return Err(too_many());
        }
    }
    let step = Step { entities };

    // Shapes, the links that say two are the same, and the links that place
    // one inside another.
    let mut shapes: HashMap<u32, &[Arg]> = HashMap::new();
    let mut inside: HashMap<u32, Vec<(u32, Matrix)>> = HashMap::new();
    let mut held = HashSet::new();
    for (&id, parts) in &step.entities {
        for (name, args) in parts {
            if name.ends_with("SHAPE_REPRESENTATION") && args.len() >= 2 {
                shapes.insert(id, args[1].list());
            }
        }
        let relation = parts.iter().find(|p| {
            matches!(
                p.0,
                "REPRESENTATION_RELATIONSHIP" | "SHAPE_REPRESENTATION_RELATIONSHIP"
            ) && p.1.len() >= 4
        });
        let Some((_, args)) = relation else { continue };
        let (Some(first), Some(second)) = (args[2].reference(), args[3].reference()) else {
            continue;
        };
        let moved = step
            .part(id, "REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION")
            .and_then(|a| step.part(a.first()?.reference()?, "ITEM_DEFINED_TRANSFORMATION"))
            .and_then(|t| {
                let (from, to) = (step.placement(t.get(2)?)?, step.placement(t.get(3)?)?);
                Some(multiply(&to, &inverse(&from)))
            });
        match moved {
            Some(matrix) => {
                inside.entry(second).or_default().push((first, matrix));
                held.insert(first);
            }
            None => {
                inside.entry(first).or_default().push((second, UNMOVED));
                held.insert(second);
            }
        }
    }

    let mut out = Drawing {
        z_up: true,
        ..Default::default()
    };
    let mut drawn: HashMap<u32, Drawing> = HashMap::new();
    let mut edges = HashSet::new();
    let mut roots: Vec<u32> = shapes
        .keys()
        .filter(|id| !held.contains(id))
        .copied()
        .collect();
    // Popped from the end, so assemblies come before loose shapes.
    roots.sort_unstable_by_key(|r| (inside.contains_key(r), *r));
    let mut waiting: Vec<(u32, Matrix, u32)> = roots.iter().map(|&r| (r, UNMOVED, 0)).collect();
    let mut placed = 0;
    while let Some((id, matrix, depth)) = waiting.pop() {
        placed += 1;
        if depth > 32 || placed > 200_000 {
            return Err(too_many());
        }
        if let Some(items) = shapes.get(&id) {
            if let std::collections::hash_map::Entry::Vacant(slot) = drawn.entry(id) {
                let mut own = Drawing::default();
                let mut found = HashSet::new();
                step.edges(items, &mut own, &mut found)?;
                // Files repeat the parts of an assembly, loose, for notes
                // about them.
                if depth == 0 && !inside.contains_key(&id) && !found.is_disjoint(&edges) {
                    continue;
                }
                edges.extend(found);
                slot.insert(own);
            }
            for l in &drawn[&id].lines {
                let [a, b] = l.map(|p| transform(&matrix, p.map(f64::from)));
                out.line(a, b)?;
            }
        }
        for (child, own) in inside.get(&id).into_iter().flatten() {
            waiting.push((*child, multiply(&matrix, own), depth + 1));
        }
    }
    if out.lines.is_empty() {
        // Shapes tied together in some way not known here.
        let all: Vec<Arg> = step.entities.keys().map(|&id| Arg::Ref(id)).collect();
        step.edges(&all, &mut out, &mut edges)?;
    }
    if out.lines.is_empty() {
        return Err(failed("there are no edges to draw"));
    }
    Ok(out)
}

// ---- IGES ----

fn iges(data: &[u8]) -> Result<Drawing, Error> {
    let rows: Vec<&[u8]> = data
        .split(|&b| b == b'\n')
        .map(|l| l.strip_suffix(b"\r").unwrap_or(l))
        .filter(|l| l.len() >= 73)
        .collect();
    let field = |row: &[u8], i: usize| -> i64 {
        String::from_utf8_lossy(&row[i * 8..i * 8 + 8])
            .trim()
            .parse()
            .unwrap_or(0)
    };
    // The global section names its separators; nearly all files keep these.
    let parameters: Vec<&[u8]> = rows.iter().filter(|r| r[72] == b'P').copied().collect();
    let directory: Vec<&[u8]> = rows.iter().filter(|r| r[72] == b'D').copied().collect();
    let values = |first: usize, count: usize| -> Vec<f64> {
        let mut text = String::new();
        for row in parameters.iter().skip(first.wrapping_sub(1)).take(count) {
            text.push_str(&String::from_utf8_lossy(&row[..64]));
        }
        text.split(';')
            .next()
            .unwrap_or("")
            .split(',')
            .map(|v| v.trim().replace(['D', 'd'], "E").parse().unwrap_or(0.0))
            .collect()
    };
    struct Entry {
        kind: i64,
        first: usize,
        count: usize,
        matrix: usize,
        /// Hidden, or only a helper of something else.
        skip: bool,
    }
    let entries: Vec<Entry> = directory
        .chunks_exact(2)
        .map(|pair| Entry {
            kind: field(pair[0], 0),
            first: field(pair[0], 1).max(0) as usize,
            count: field(pair[1], 3).clamp(0, 1_000_000) as usize,
            matrix: field(pair[0], 6).max(0) as usize,
            // Eight digits, two for each question.
            skip: {
                let status = field(pair[0], 8) as u64;
                status / 1_000_000 % 100 == 1 || !matches!(status / 100 % 100, 0 | 1 | 3)
            },
        })
        .collect();
    // Entries are referred to by the number of their first directory line.
    let matrix = |mut at: usize| -> Matrix {
        let mut out = UNMOVED;
        for _ in 0..16 {
            let Some(e) = at
                .checked_sub(1)
                .and_then(|n| entries.get(n / 2))
                .filter(|e| e.kind == 124)
            else {
                break;
            };
            let v = values(e.first, e.count);
            if v.len() < 13 {
                break;
            }
            let own: Matrix = [
                v[1], v[5], v[9], 0.0, v[2], v[6], v[10], 0.0, v[3], v[7], v[11], 0.0, v[4], v[8],
                v[12], 1.0,
            ];
            out = multiply(&own, &out);
            at = e.matrix;
        }
        out
    };
    let mut out = Drawing {
        z_up: true,
        ..Default::default()
    };
    for e in &entries {
        if e.skip || !matches!(e.kind, 100 | 106 | 110 | 126) {
            continue;
        }
        let v = values(e.first, e.count);
        let path: Vec<[f64; 3]> = match e.kind {
            110 if v.len() >= 7 => vec![[v[1], v[2], v[3]], [v[4], v[5], v[6]]],
            100 if v.len() >= 8 => {
                let centre = [v[2], v[3], v[1]];
                let radius = (v[4] - v[2]).hypot(v[5] - v[3]);
                let from = (v[5] - v[3]).atan2(v[4] - v[2]);
                let mut to = (v[7] - v[3]).atan2(v[6] - v[2]);
                if to <= from + 1e-9 {
                    to += std::f64::consts::TAU;
                }
                arc(centre, [radius, 0.0, 0.0], [0.0, radius, 0.0], from, to)
            }
            106 if v.len() >= 4 => match v[1] as i64 {
                1 => v[4..].chunks_exact(2).map(|p| [p[0], p[1], v[3]]).collect(),
                2 => v[3..].chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect(),
                _ => continue,
            },
            126 if v.len() >= 7 => {
                let (k, degree) = (v[1].max(0.0) as usize, v[2].max(0.0) as usize);
                let knots = 7;
                let weights = knots + k + degree + 2;
                let points = weights + k + 1;
                if k > 1_000_000 || degree > 16 || v.len() < points + (k + 1) * 3 {
                    continue;
                }
                let controls: Vec<[f64; 4]> = (0..=k)
                    .map(|i| {
                        let p = points + i * 3;
                        [v[p], v[p + 1], v[p + 2], v[weights + i]]
                    })
                    .collect();
                spline(degree, &controls, &v[knots..weights])
            }
            _ => continue,
        };
        let m = matrix(e.matrix);
        let path: Vec<_> = path.into_iter().map(|p| transform(&m, p)).collect();
        out.path(&path)?;
    }
    if out.lines.is_empty() {
        return Err(failed("there are no lines to draw"));
    }
    Ok(out)
}
