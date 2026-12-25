//! Still more models, and drawings that are really paths: maps, plotter files
//! and the layers of circuit boards.

use std::collections::HashMap;
use std::io::Read;

use quick_xml::events::{BytesStart, Event};
use serde_json::Value;

use crate::bytes::Bytes;
use crate::decode::{failed, told, Error};
use crate::mesh::{too_many, Point, MAX_FILE, MAX_TRIANGLES};
use crate::models::{
    cross, multiply, single, tokens, transform, Drawing, Matrix, MAX_LINES, UNMOVED,
};

pub(crate) fn open(data: &[u8], format: &str) -> Result<Drawing, Error> {
    match format {
        "fbx" => fbx(data),
        "dae" => collada(data),
        "3ds" => studio(data),
        "lwo" => lightwave(data),
        "wrl" | "vrml" => vrml(data),
        "x3d" => x3d(data),
        "usda" | "usdc" | "usd" | "usdz" => crate::packed::any_usd(data),
        "abc" => crate::packed::alembic(data).unwrap_or_else(|| Err(damaged())),
        "e57" => crate::packed::e57(data).unwrap_or_else(|| Err(damaged())),
        "vox" => voxels(data),
        "las" | "laz" => las(data).unwrap_or_else(|| Err(damaged())),
        "pcd" => pcd(data).unwrap_or_else(|| Err(damaged())),
        "xyz" => xyz(data),
        "drl" => drill(data),
        "dgn7" => dgn(data),
        "plt" | "hpgl" => plotter(data),
        "shp" => map_shapes(data),
        "geojson" => geojson(data),
        "kml" | "gpx" => track(data),
        _ => gerber(data),
    }
}

pub(crate) fn damaged() -> Error {
    told("the file is damaged, or of a kind Periscope cannot read")
}

fn from_xyz(p: &[f64]) -> Point {
    [p[0] as f32, p[1] as f32, p[2] as f32]
}

pub(crate) fn turn(axis: [f64; 3], angle: f64) -> Matrix {
    let Some([x, y, z]) = crate::models::unit(axis) else {
        return UNMOVED;
    };
    let (s, c) = angle.sin_cos();
    let t = 1.0 - c;
    [
        t * x * x + c,
        t * x * y + s * z,
        t * x * z - s * y,
        0.0,
        t * x * y - s * z,
        t * y * y + c,
        t * y * z + s * x,
        0.0,
        t * x * z + s * y,
        t * y * z - s * x,
        t * z * z + c,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ]
}

pub(crate) fn moved(p: [f64; 3]) -> Matrix {
    let mut m = UNMOVED;
    m[12..15].copy_from_slice(&p);
    m
}

pub(crate) fn scaled(s: [f64; 3]) -> Matrix {
    let mut m = UNMOVED;
    (m[0], m[5], m[10]) = (s[0], s[1], s[2]);
    m
}

// ---- FBX ----

#[derive(Debug, Clone)]
enum Field {
    Number(f64),
    Text(String),
    List(Vec<f64>),
}

impl Field {
    fn number(&self) -> Option<f64> {
        match self {
            Field::Number(v) => Some(*v),
            _ => None,
        }
    }
    fn text(&self) -> &str {
        match self {
            Field::Text(v) => v,
            _ => "",
        }
    }
}

#[derive(Default, Debug)]
struct Node {
    name: String,
    fields: Vec<Field>,
    inside: Vec<Node>,
}

impl Node {
    fn get(&self, name: &str) -> Option<&Node> {
        self.inside.iter().find(|n| n.name == name)
    }

    /// Numbers of a list, whichever way the file's version writes them.
    fn list(&self) -> Vec<f64> {
        if let Some(Field::List(v)) = self.fields.first() {
            return v.clone();
        }
        if let Some(a) = self.get("a") {
            return a.list();
        }
        self.fields.iter().filter_map(Field::number).collect()
    }

    /// A setting by name, as three numbers.
    fn setting(&self, name: &str) -> Option<[f64; 3]> {
        let all = self.get("Properties70").or(self.get("Properties60"))?;
        let p = all
            .inside
            .iter()
            .find(|p| p.fields.first().is_some_and(|f| f.text() == name))?;
        let n: Vec<f64> = p.fields.iter().skip(1).filter_map(Field::number).collect();
        Some([
            *n.first()?,
            n.get(1).copied().unwrap_or(0.0),
            n.get(2).copied().unwrap_or(0.0),
        ])
    }
}

fn fbx_binary(
    d: &[u8],
    at: &mut usize,
    end: usize,
    wide: bool,
    depth: u32,
    total: &mut usize,
) -> Option<Vec<Node>> {
    let mut out = Vec::new();
    let step = if wide { 8 } else { 4 };
    let long = |at: usize| {
        if wide {
            d.le64(at).map(|v| v as usize)
        } else {
            d.le32(at).map(|v| v as usize)
        }
    };
    while *at < end && depth < 64 {
        let next = long(*at)?;
        if next == 0 || next <= *at || next > d.len() {
            *at += step * 3 + 1;
            break;
        }
        let count = long(*at + step)?;
        let name_size = usize::from(d.u8(*at + step * 3)?);
        let mut p = *at + step * 3 + 1;
        let mut node = Node {
            name: d.words(p, name_size)?,
            ..Default::default()
        };
        p += name_size;
        for _ in 0..count {
            let kind = d.u8(p)?;
            p += 1;
            let number = |size: usize, v: f64| (size, Field::Number(v));
            let (size, field) = match kind {
                b'Y' => number(2, (d.le16(p)? as i16).into()),
                b'C' | b'B' => number(1, d.u8(p)?.into()),
                b'I' => number(4, (d.le32(p)? as i32).into()),
                b'F' => number(4, d.f32(p)?.into()),
                b'D' => number(8, d.f64(p)?),
                b'L' => number(8, d.le64(p)? as i64 as f64),
                b'S' | b'R' => {
                    let size = d.le32(p)? as usize;
                    let raw = d.part(p + 4, size)?;
                    // Names carry their class after a zero.
                    let end = raw
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(raw.len())
                        .min(200);
                    (
                        4 + size,
                        Field::Text(String::from_utf8_lossy(&raw[..end]).into_owned()),
                    )
                }
                b'f' | b'd' | b'l' | b'i' | b'b' => {
                    let (n, packed, size) =
                        (d.le32(p)? as usize, d.le32(p + 4)?, d.le32(p + 8)? as usize);
                    let raw = d.part(p + 12, size)?;
                    let each = match kind {
                        b'f' | b'i' => 4,
                        b'd' | b'l' => 8,
                        _ => 1,
                    };
                    let want = n.checked_mul(each)?;
                    *total = total.checked_add(want)?;
                    if *total as u64 > MAX_FILE * 2 {
                        return None;
                    }
                    let mut unpacked = Vec::new();
                    let raw: &[u8] = if packed == 1 {
                        let _ = flate2::read::ZlibDecoder::new(raw)
                            .take(want as u64)
                            .read_to_end(&mut unpacked);
                        &unpacked
                    } else {
                        raw
                    };
                    let list = raw
                        .chunks_exact(each)
                        .filter_map(|c| {
                            Some(match kind {
                                b'f' => c.f32(0)?.into(),
                                b'd' => c.f64(0)?,
                                b'i' => (c.le32(0)? as i32).into(),
                                b'l' => c.le64(0)? as i64 as f64,
                                _ => c[0].into(),
                            })
                        })
                        .collect();
                    (12 + size, Field::List(list))
                }
                _ => return None,
            };
            node.fields.push(field);
            p += size;
        }
        if p < next {
            node.inside = fbx_binary(d, &mut p, next, wide, depth + 1, total)?;
        }
        *at = next;
        out.push(node);
    }
    Some(out)
}

fn fbx_text(d: &[u8]) -> Vec<Node> {
    let mut stack = vec![Node::default()];
    let mut at = 0;
    let mut open: Option<Node> = None;
    while let Some(&c) = d.get(at) {
        match c {
            b';' => at += memchr::memchr(b'\n', &d[at..]).unwrap_or(d.len() - at),
            b'{' => {
                stack.push(open.take().unwrap_or_default());
                at += 1;
                if stack.len() > 64 {
                    break;
                }
            }
            b'}' => {
                let child = open.take();
                if let Some(mut done) = (stack.len() > 1).then(|| stack.pop()).flatten() {
                    done.inside.extend(child);
                    if let Some(top) = stack.last_mut() {
                        top.inside.push(done);
                    }
                }
                at += 1;
            }
            b'"' => {
                let end = memchr::memchr(b'"', &d[at + 1..]).map_or(d.len(), |n| at + 1 + n);
                let text = String::from_utf8_lossy(&d[at + 1..end]).into_owned();
                if let Some(o) = &mut open {
                    // "Model::Name" here is "Name" in the binary form.
                    let text = text.rsplit("::").next().unwrap_or("").to_string();
                    o.fields.push(Field::Text(text));
                }
                at = (end + 1).min(d.len());
            }
            _ if c.is_ascii_whitespace() || c == b',' => at += 1,
            _ => {
                let stop = |b: &u8| {
                    b.is_ascii_whitespace() || matches!(b, b',' | b':' | b'{' | b'}' | b'"')
                };
                let end = d[at..]
                    .iter()
                    .position(stop)
                    .map_or(d.len(), |n| at + n)
                    .max(at + 1);
                let word = String::from_utf8_lossy(&d[at..end]).into_owned();
                if d.get(end) == Some(&b':') {
                    if let Some(done) = open.replace(Node {
                        name: word,
                        ..Default::default()
                    }) {
                        if let Some(top) = stack.last_mut() {
                            top.inside.push(done);
                        }
                    }
                    at = end + 1;
                } else {
                    if let Some(o) = &mut open {
                        match word.trim_start_matches('*').parse() {
                            // A star gives the length of the list that follows.
                            Ok(_) if word.starts_with('*') => {}
                            Ok(v) => o.fields.push(Field::Number(v)),
                            Err(_) => o.fields.push(Field::Text(word)),
                        }
                    }
                    at = end;
                }
            }
        }
    }
    while stack.len() > 1 {
        if let (Some(done), Some(top)) = (stack.pop(), stack.last_mut()) {
            top.inside.push(done);
        }
    }
    stack
        .pop()
        .map(|mut n| {
            n.inside.extend(open);
            n.inside
        })
        .unwrap_or_default()
}

fn fbx(d: &[u8]) -> Result<Drawing, Error> {
    let nodes = if d.starts_with(b"Kaydara FBX Binary") {
        let wide = d.le32(23).unwrap_or(0) >= 7500;
        fbx_binary(d, &mut 27, d.len(), wide, 0, &mut 0).ok_or_else(damaged)?
    } else {
        fbx_text(d)
    };
    let root = Node {
        inside: nodes,
        ..Default::default()
    };
    let empty = Node::default();
    let objects = root.get("Objects").unwrap_or(&empty);
    // Objects are known by number, or in the oldest files by name.
    let key = |f: Option<&Field>| match f {
        Some(Field::Number(v)) => format!("{v}"),
        Some(Field::Text(t)) => t.clone(),
        _ => String::new(),
    };
    let mut parent: HashMap<String, Vec<String>> = HashMap::new();
    for link in root
        .get("Connections")
        .map(|c| c.inside.as_slice())
        .unwrap_or_default()
    {
        if link.fields.first().is_some_and(|f| f.text() == "OO") {
            parent
                .entry(key(link.fields.get(1)))
                .or_default()
                .push(key(link.fields.get(2)));
        }
    }
    let mut placed: HashMap<String, (Matrix, Matrix)> = HashMap::new();
    for model in objects.inside.iter().filter(|n| n.name == "Model") {
        let part = |n: &str, or: f64| model.setting(n).unwrap_or([or; 3]);
        let spin = |n: &str| {
            let r = part(n, 0.0).map(f64::to_radians);
            let xy = multiply(&turn([0.0, 1.0, 0.0], r[1]), &turn([1.0, 0.0, 0.0], r[0]));
            multiply(&turn([0.0, 0.0, 1.0], r[2]), &xy)
        };
        let minus = |p: [f64; 3]| p.map(|v| -v);
        let mut own = moved(part("Lcl Translation", 0.0));
        let post = {
            // The inverse of a turn is the same turn mirrored.
            let m = spin("PostRotation");
            let mut t = UNMOVED;
            for i in 0..3 {
                for j in 0..3 {
                    t[i * 4 + j] = m[j * 4 + i];
                }
            }
            t
        };
        for step in [
            moved(part("RotationOffset", 0.0)),
            moved(part("RotationPivot", 0.0)),
            spin("PreRotation"),
            spin("Lcl Rotation"),
            post,
            moved(minus(part("RotationPivot", 0.0))),
            moved(part("ScalingOffset", 0.0)),
            moved(part("ScalingPivot", 0.0)),
            scaled(part("Lcl Scaling", 1.0)),
            moved(minus(part("ScalingPivot", 0.0))),
        ] {
            own = multiply(&own, &step);
        }
        let shape = multiply(
            &multiply(
                &moved(part("GeometricTranslation", 0.0)),
                &spin("GeometricRotation"),
            ),
            &scaled(part("GeometricScaling", 1.0)),
        );
        placed.insert(key(model.fields.first()), (own, shape));
    }
    let up = root
        .get("GlobalSettings")
        .and_then(|g| g.setting("UpAxis"))
        .map_or(1.0, |v| v[0]);
    let mut out = Drawing {
        z_up: up == 2.0,
        ..Default::default()
    };
    for shape in objects
        .inside
        .iter()
        .filter(|n| matches!(n.name.as_str(), "Geometry" | "Model"))
    {
        let (Some(points), Some(order)) = (shape.get("Vertices"), shape.get("PolygonVertexIndex"))
        else {
            continue;
        };
        let (points, order) = (points.list(), order.list());
        let own = key(shape.fields.first());
        let holders = if shape.name == "Model" {
            vec![own]
        } else {
            parent.get(&own).cloned().unwrap_or_default()
        };
        for holder in holders {
            let Some((mut matrix, inner)) = placed.get(&holder).copied() else {
                continue;
            };
            let mut at = holder;
            for _ in 0..64 {
                let Some(up) = parent
                    .get(&at)
                    .and_then(|p| p.iter().find(|p| placed.contains_key(*p)))
                else {
                    break;
                };
                matrix = multiply(&placed[up].0, &matrix);
                at = up.clone();
            }
            let matrix = multiply(&matrix, &inner);
            let points: Vec<Point> = points
                .chunks_exact(3)
                .map(|p| single(transform(&matrix, [p[0], p[1], p[2]])))
                .collect();
            let mut face = Vec::new();
            for &i in &order {
                // The last corner of each face is stored inverted.
                let last = i < 0.0;
                let i = if last { -i - 1.0 } else { i };
                face.extend(points.get(i as usize).copied());
                if last {
                    out.face(&face)?;
                    face.clear();
                }
            }
        }
    }
    Ok(out)
}

// ---- XML ----

/// A small tree of a whole XML file.
#[derive(Default)]
pub(crate) struct Tag {
    pub name: String,
    attributes: Vec<(String, String)>,
    pub text: String,
    pub inside: Vec<Tag>,
}

impl Tag {
    fn new(e: &BytesStart) -> Tag {
        Tag {
            name: String::from_utf8_lossy(e.local_name().as_ref()).into_owned(),
            attributes: e
                .attributes()
                .flatten()
                .map(|a| {
                    (
                        String::from_utf8_lossy(a.key.local_name().as_ref()).into_owned(),
                        String::from_utf8_lossy(&a.value).into_owned(),
                    )
                })
                .collect(),
            ..Default::default()
        }
    }
    pub fn get(&self, name: &str) -> &str {
        self.attributes
            .iter()
            .find(|a| a.0 == name)
            .map_or("", |a| &a.1)
    }
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Tag> {
        self.inside.iter().filter(move |t| t.name == name)
    }
    pub fn one(&self, name: &str) -> Option<&Tag> {
        self.inside.iter().find(|t| t.name == name)
    }
    pub fn walk<'a>(&'a self, visit: &mut impl FnMut(&'a Tag)) {
        visit(self);
        for t in &self.inside {
            t.walk(visit);
        }
    }
}

fn numbers(text: &str) -> Vec<f64> {
    text.split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .map(|w| w.parse().unwrap_or(0.0))
        .collect()
}

fn three(text: &str, or: f64) -> [f64; 3] {
    numbers(text).try_into().unwrap_or([or; 3])
}

pub(crate) fn xml(d: &[u8]) -> Result<Tag, Error> {
    let mut reader = quick_xml::Reader::from_reader(d);
    reader.config_mut().check_end_names = false;
    let mut stack = vec![Tag::default()];
    let mut count = 0;
    loop {
        match reader.read_event().map_err(failed)? {
            Event::Start(e) => {
                count += 1;
                if stack.len() > 200 || count > 2_000_000 {
                    return Err(too_many());
                }
                stack.push(Tag::new(&e));
            }
            Event::Empty(e) => {
                count += 1;
                if count > 2_000_000 {
                    return Err(too_many());
                }
                stack
                    .last_mut()
                    .ok_or_else(damaged)?
                    .inside
                    .push(Tag::new(&e));
            }
            Event::End(_) if stack.len() > 1 => {
                let done = stack.pop().ok_or_else(damaged)?;
                stack.last_mut().ok_or_else(damaged)?.inside.push(done);
            }
            Event::Text(t) => {
                stack
                    .last_mut()
                    .ok_or_else(damaged)?
                    .text
                    .push_str(&String::from_utf8_lossy(&t));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    while stack.len() > 1 {
        let done = stack.pop().ok_or_else(damaged)?;
        stack.last_mut().ok_or_else(damaged)?.inside.push(done);
    }
    stack.pop().ok_or_else(damaged)
}

struct Collada<'a> {
    ids: HashMap<&'a str, &'a Tag>,
    placed: usize,
    out: Drawing,
}

impl<'a> Collada<'a> {
    fn of(&self, link: &str) -> Option<&'a Tag> {
        self.ids.get(link.strip_prefix('#')?).copied()
    }

    fn node(&mut self, node: &'a Tag, parent: &Matrix, depth: u32) -> Result<(), Error> {
        self.placed += 1;
        if depth > 64 || self.placed > 100_000 {
            return Err(too_many());
        }
        let mut m = *parent;
        for t in &node.inside {
            let n = numbers(&t.text);
            let step = match (t.name.as_str(), n.as_slice()) {
                ("translate", &[x, y, z]) => moved([x, y, z]),
                ("scale", &[x, y, z]) => scaled([x, y, z]),
                ("rotate", &[x, y, z, a]) => turn([x, y, z], a.to_radians()),
                ("matrix", n) if n.len() == 16 => std::array::from_fn(|i| n[i % 4 * 4 + i / 4]),
                _ => continue,
            };
            m = multiply(&m, &step);
        }
        for t in &node.inside {
            match t.name.as_str() {
                "node" => self.node(t, &m, depth + 1)?,
                "instance_node" => {
                    if let Some(n) = self.of(t.get("url")) {
                        self.node(n, &m, depth + 1)?;
                    }
                }
                "instance_geometry" => {
                    if let Some(g) = self.of(t.get("url")) {
                        self.shape(g, &m)?;
                    }
                }
                // A posed figure: its shape, in the pose it was made in.
                "instance_controller" => {
                    let skin = self.of(t.get("url")).and_then(|c| c.one("skin"));
                    if let Some(g) = skin.and_then(|s| self.of(s.get("source"))) {
                        self.shape(g, &m)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn shape(&mut self, shape: &'a Tag, m: &Matrix) -> Result<(), Error> {
        for mesh in shape.all("mesh") {
            for part in &mesh.inside {
                if !matches!(
                    part.name.as_str(),
                    "triangles" | "polylist" | "polygons" | "trifans" | "tristrips"
                ) {
                    continue;
                }
                let step = part
                    .all("input")
                    .filter_map(|i| i.get("offset").parse::<usize>().ok())
                    .max()
                    .unwrap_or(0)
                    + 1;
                let Some(input) = part.all("input").find(|i| i.get("semantic") == "VERTEX") else {
                    continue;
                };
                let offset: usize = input.get("offset").parse().unwrap_or(0);
                let source = self
                    .of(input.get("source"))
                    .and_then(|v| v.all("input").find(|i| i.get("semantic") == "POSITION"))
                    .and_then(|i| self.of(i.get("source")))
                    .and_then(|s| s.one("float_array"));
                let Some(source) = source else { continue };
                let points: Vec<Point> = numbers(&source.text)
                    .chunks_exact(3)
                    .map(|p| single(transform(m, [p[0], p[1], p[2]])))
                    .collect();
                let counts = part.one("vcount").map(|v| numbers(&v.text));
                for p in part.all("p") {
                    let corners: Vec<Point> = numbers(&p.text)
                        .chunks(step)
                        .filter_map(|c| points.get(*c.get(offset)? as usize).copied())
                        .collect();
                    match (part.name.as_str(), &counts) {
                        ("triangles", _) => {
                            for t in corners.chunks_exact(3) {
                                self.out.face(t)?;
                            }
                        }
                        ("polylist", Some(counts)) => {
                            let mut rest = corners.as_slice();
                            for &n in counts {
                                let (face, after) = rest.split_at((n as usize).min(rest.len()));
                                self.out.face(face)?;
                                rest = after;
                            }
                        }
                        ("tristrips", _) => {
                            for t in corners.windows(3) {
                                self.out.face(t)?;
                            }
                        }
                        _ => self.out.face(&corners)?,
                    }
                }
            }
        }
        Ok(())
    }
}

fn collada(d: &[u8]) -> Result<Drawing, Error> {
    let root = xml(d)?;
    let (mut ids, mut scenes, mut z_up) = (HashMap::new(), Vec::new(), false);
    root.walk(&mut |t| {
        if !t.get("id").is_empty() {
            ids.insert(t.get("id"), t);
        }
        match t.name.as_str() {
            "visual_scene" => scenes.push(t),
            "up_axis" => z_up = t.text.trim() == "Z_UP",
            _ => {}
        }
    });
    let mut reader = Collada {
        ids,
        placed: 0,
        out: Drawing {
            z_up,
            ..Default::default()
        },
    };
    if let Some(scene) = scenes.first() {
        for node in scene.all("node") {
            reader.node(node, &UNMOVED, 0)?;
        }
    }
    Ok(reader.out)
}

/// Shapes are lists of corner numbers, each face ended by -1.
fn indexed(points: &[Point], order: &[f64], out: &mut Drawing) -> Result<(), Error> {
    for face in order.split(|&i| i < 0.0) {
        let face: Vec<Point> = face
            .iter()
            .filter_map(|&i| points.get(i as usize).copied())
            .collect();
        out.face(&face)?;
    }
    Ok(())
}

fn placing(t: [f64; 3], r: &[f64], s: [f64; 3]) -> Matrix {
    let spin = match r {
        &[x, y, z, a] => turn([x, y, z], a),
        _ => UNMOVED,
    };
    multiply(&multiply(&moved(t), &spin), &scaled(s))
}

/// A box, cylinder, cone or ball, as VRML and USD have them.
fn solid(kind: &str, size: [f64; 3], m: &Matrix, out: &mut Drawing) -> Result<(), Error> {
    const ROUND: usize = 32;
    let at = |p: [f64; 3]| single(transform(m, p));
    let [x, y, z] = size.map(|v| v / 2.0);
    if kind == "Box" {
        for (a, b, c) in [(0, 1, 2), (1, 2, 0), (2, 0, 1)] {
            for side in [-1.0, 1.0] {
                let corner = |u: f64, v: f64| {
                    let mut p = [0.0; 3];
                    (p[a], p[b], p[c]) = (side, u, v);
                    at([p[0] * x, p[1] * y, p[2] * z])
                };
                out.face(&[
                    corner(-1.0, -1.0),
                    corner(1.0, -1.0),
                    corner(1.0, 1.0),
                    corner(-1.0, 1.0),
                ])?;
            }
        }
        return Ok(());
    }
    // Rings from the bottom up: height, and how wide.
    let rings: Vec<(f64, f64)> = match kind {
        "Cylinder" => vec![(-1.0, 0.0), (-1.0, 1.0), (1.0, 1.0), (1.0, 0.0)],
        "Cone" => vec![(-1.0, 0.0), (-1.0, 1.0), (1.0, 0.0)],
        _ => (0..=ROUND / 2)
            .map(|i| {
                let a = i as f64 / (ROUND / 2) as f64 * std::f64::consts::PI;
                (-a.cos(), a.sin())
            })
            .collect(),
    };
    for pair in rings.windows(2) {
        for i in 0..ROUND {
            let corner = |(h, w): (f64, f64), i: usize| {
                let (s, c) = (i as f64 / ROUND as f64 * std::f64::consts::TAU).sin_cos();
                at([c * w * x, h * y, s * w * z])
            };
            out.face(&[
                corner(pair[0], i),
                corner(pair[0], i + 1),
                corner(pair[1], i + 1),
                corner(pair[1], i),
            ])?;
        }
    }
    Ok(())
}

/// A flat outline carried along a path.
fn extruded(
    outline: &[f64],
    spine: &[f64],
    sizes: &[f64],
    m: &Matrix,
    out: &mut Drawing,
) -> Result<(), Error> {
    let square = [1.0, 1.0, 1.0, -1.0, -1.0, -1.0, -1.0, 1.0, 1.0, 1.0];
    let outline = if outline.is_empty() { &square } else { outline };
    let spine: Vec<[f64; 3]> = if spine.is_empty() {
        &[0.0, 0.0, 0.0, 0.0, 1.0, 0.0]
    } else {
        spine
    }
    .chunks_exact(3)
    .map(|p| [p[0], p[1], p[2]])
    .collect();
    let mut rings: Vec<Vec<Point>> = Vec::new();
    let mut side = [1.0, 0.0, 0.0];
    for (i, p) in spine.iter().enumerate() {
        let (a, b) = (
            spine[i.saturating_sub(1)],
            spine[(i + 1).min(spine.len() - 1)],
        );
        let up =
            crate::models::unit([b[0] - a[0], b[1] - a[1], b[2] - a[2]]).unwrap_or([0.0, 1.0, 0.0]);
        // Turned as little as possible from one ring to the next.
        let front = crate::models::unit(cross(side, up))
            .or_else(|| crate::models::unit(cross([0.0, 0.0, -1.0], up)))
            .unwrap_or([0.0, 0.0, 1.0]);
        side = cross(up, front);
        let n = if sizes.len() >= (i + 1) * 2 { i * 2 } else { 0 };
        let (sx, sz) = (
            sizes.get(n).copied().unwrap_or(1.0),
            sizes.get(n + 1).copied().unwrap_or(1.0),
        );
        rings.push(
            outline
                .chunks_exact(2)
                .map(|c| {
                    let at = [0, 1, 2].map(|k| p[k] + side[k] * c[0] * sx + front[k] * c[1] * sz);
                    single(transform(m, at))
                })
                .collect(),
        );
    }
    for pair in rings.windows(2) {
        for i in 1..pair[0].len() {
            out.face(&[pair[0][i - 1], pair[0][i], pair[1][i], pair[1][i - 1]])?;
        }
    }
    if let (Some(a), Some(b)) = (rings.first(), rings.last()) {
        out.face(a)?;
        out.face(b)?;
    }
    Ok(())
}

fn x3d(d: &[u8]) -> Result<Drawing, Error> {
    let root = xml(d)?;
    let mut named = HashMap::new();
    root.walk(&mut |t| {
        if !t.get("DEF").is_empty() {
            named.insert(t.get("DEF"), t);
        }
    });
    fn walk<'a>(
        t: &'a Tag,
        m: &Matrix,
        named: &HashMap<&str, &'a Tag>,
        depth: u32,
        seen: &mut usize,
        out: &mut Drawing,
    ) -> Result<(), Error> {
        *seen += 1;
        if depth > 64 || *seen > 500_000 {
            return Err(too_many());
        }
        let link = |t: &'a Tag| named.get(t.get("USE")).copied().unwrap_or(t);
        let t = link(t);
        let mut m = *m;
        let read = |name: &str, or: f64| three(t.get(name), or);
        match t.name.as_str() {
            "Transform" => {
                let r = numbers(t.get("rotation"));
                m = multiply(
                    &m,
                    &placing(read("translation", 0.0), &r, read("scale", 1.0)),
                );
            }
            "IndexedFaceSet" | "IndexedTriangleSet" | "TriangleSet" | "IndexedLineSet" => {
                let points: Vec<Point> = t
                    .all("Coordinate")
                    .map(link)
                    .flat_map(|c| numbers(c.get("point")))
                    .collect::<Vec<_>>()
                    .chunks_exact(3)
                    .map(|p| single(transform(&m, [p[0], p[1], p[2]])))
                    .collect();
                match t.name.as_str() {
                    "IndexedFaceSet" => indexed(&points, &numbers(t.get("coordIndex")), out)?,
                    "IndexedLineSet" => {
                        for path in numbers(t.get("coordIndex")).split(|&i| i < 0.0) {
                            for w in path.windows(2) {
                                if let (Some(&a), Some(&b)) =
                                    (points.get(w[0] as usize), points.get(w[1] as usize))
                                {
                                    out.lines.push([a, b]);
                                }
                            }
                        }
                    }
                    "TriangleSet" => {
                        for f in points.chunks_exact(3) {
                            out.face(f)?;
                        }
                    }
                    _ => {
                        for f in numbers(t.get("index")).chunks_exact(3) {
                            let f: Vec<Point> = f
                                .iter()
                                .filter_map(|&i| points.get(i as usize).copied())
                                .collect();
                            out.face(&f)?;
                        }
                    }
                }
            }
            "Extrusion" => {
                let n = |k: &str| numbers(t.get(k));
                extruded(&n("crossSection"), &n("spine"), &n("scale"), &m, out)?;
            }
            "Box" => solid("Box", read("size", 2.0), &m, out)?,
            "Sphere" => solid(
                "Sphere",
                [2.0 * t.get("radius").parse().unwrap_or(1.0); 3],
                &m,
                out,
            )?,
            "Cylinder" | "Cone" => {
                let r = t.get(if t.name == "Cone" {
                    "bottomRadius"
                } else {
                    "radius"
                });
                let r = 2.0 * r.parse().unwrap_or(1.0);
                solid(
                    &t.name,
                    [r, t.get("height").parse().unwrap_or(2.0), r],
                    &m,
                    out,
                )?;
            }
            _ => {}
        }
        for t in &t.inside {
            walk(t, &m, named, depth + 1, seen, out)?;
        }
        Ok(())
    }
    let mut out = Drawing::default();
    walk(&root, &UNMOVED, &named, 0, &mut 0, &mut out)?;
    Ok(out)
}

// ---- VRML ----

/// A node of a VRML file: fields of numbers, words or more nodes.
#[derive(Default)]
struct Thing {
    kind: String,
    named: String,
    fields: HashMap<String, Vec<f64>>,
    inside: Vec<std::rc::Rc<Thing>>,
}

struct Vrml<'a> {
    words: std::iter::Peekable<Box<dyn Iterator<Item = &'a str> + 'a>>,
    defined: HashMap<String, std::rc::Rc<Thing>>,
}

impl Vrml<'_> {
    /// Reads fields up to the closing brace.
    fn fields(&mut self, thing: &mut Thing, depth: u32) -> Option<()> {
        let mut field = String::new();
        while let Some(word) = self.words.next() {
            match word {
                "}" | "]" => return Some(()),
                "[" => {}
                "DEF" => {
                    let name = self.words.next()?.to_string();
                    let kind = self.words.next()?.to_string();
                    let inner = std::rc::Rc::new(self.thing(kind, name.clone(), depth)?);
                    self.defined.insert(name, inner.clone());
                    thing.inside.push(inner);
                }
                "USE" => {
                    let known = self.defined.get(self.words.next()?);
                    thing.inside.extend(known.cloned());
                }
                _ if self.words.peek() == Some(&"{") => {
                    let inner = self.thing(word.to_string(), String::new(), depth)?;
                    thing.inside.push(std::rc::Rc::new(inner));
                }
                _ => {
                    if let Ok(v) = word.parse::<f64>() {
                        thing.fields.entry(field.clone()).or_default().push(v);
                    } else if self.words.peek() == Some(&"[") {
                        self.words.next();
                        field = word.to_string();
                        // Numbers until the bracket closes, or nodes.
                        while let Some(&next) = self.words.peek() {
                            if next == "]" {
                                self.words.next();
                                break;
                            }
                            if let Ok(v) = next.parse::<f64>() {
                                self.words.next();
                                thing.fields.entry(field.clone()).or_default().push(v);
                            } else if matches!(next, "TRUE" | "FALSE") || next.starts_with('"') {
                                self.words.next();
                            } else {
                                let mut held = Thing::default();
                                if depth > 60 {
                                    return None;
                                }
                                self.fields(&mut held, depth + 1)?;
                                thing.inside.extend(held.inside);
                                break;
                            }
                        }
                    } else {
                        field = word.to_string();
                    }
                }
            }
        }
        Some(())
    }

    fn thing(&mut self, kind: String, named: String, depth: u32) -> Option<Thing> {
        if depth > 60 || self.words.next()? != "{" {
            return None;
        }
        let mut out = Thing {
            kind,
            named,
            ..Default::default()
        };
        self.fields(&mut out, depth + 1)?;
        Some(out)
    }
}

fn vrml(d: &[u8]) -> Result<Drawing, Error> {
    let text = String::from_utf8_lossy(d);
    let words = text
        .lines()
        .map(|l| l.split('#').next().unwrap_or(""))
        .flat_map(|l| l.split(|c: char| c.is_whitespace() || c == ','))
        .flat_map(|w| {
            // Brackets often stand against their neighbours.
            let mut parts = Vec::new();
            let mut from = 0;
            for (i, c) in w.char_indices() {
                if matches!(c, '{' | '}' | '[' | ']') {
                    parts.push(&w[from..i]);
                    parts.push(&w[i..i + 1]);
                    from = i + 1;
                }
            }
            parts.push(&w[from..]);
            parts
        })
        .filter(|w| !w.is_empty());
    let mut reader = Vrml {
        words: (Box::new(words) as Box<dyn Iterator<Item = &str>>).peekable(),
        defined: HashMap::new(),
    };
    let mut root = Thing::default();
    let _ = reader.fields(&mut root, 0);

    fn walk(
        t: &Thing,
        m: &Matrix,
        depth: u32,
        seen: &mut usize,
        out: &mut Drawing,
    ) -> Result<(), Error> {
        *seen += 1;
        if depth > 64 || *seen > 500_000 {
            return Err(too_many());
        }
        let list = |n: &str| t.fields.get(n).map(Vec::as_slice).unwrap_or_default();
        let triple = |n: &str, or: f64| list(n).try_into().unwrap_or([or; 3]);
        let one = |n: &str, or: f64| list(n).first().copied().unwrap_or(or);
        let mut m = *m;
        match t.kind.as_str() {
            "Transform" => {
                let here = placing(
                    triple("translation", 0.0),
                    list("rotation"),
                    triple("scale", 1.0),
                );
                let c = triple("center", 0.0);
                m = multiply(
                    &multiply(&multiply(&m, &moved(c)), &here),
                    &moved(c.map(|v| -v)),
                );
            }
            "IndexedFaceSet" => {
                let points: Vec<Point> = t
                    .inside
                    .iter()
                    .filter(|c| c.kind == "Coordinate")
                    .filter_map(|c| c.fields.get("point"))
                    .flat_map(|p| p.chunks_exact(3))
                    .map(|p| single(transform(&m, [p[0], p[1], p[2]])))
                    .collect();
                indexed(&points, list("coordIndex"), out)?;
            }
            "Extrusion" => extruded(list("crossSection"), list("spine"), list("scale"), &m, out)?,
            "Box" => solid("Box", triple("size", 2.0), &m, out)?,
            "Sphere" => solid("Sphere", [2.0 * one("radius", 1.0); 3], &m, out)?,
            "Cylinder" | "Cone" => {
                let r = 2.0 * one("radius", one("bottomRadius", 1.0));
                solid(&t.kind, [r, one("height", 2.0), r], &m, out)?;
            }
            _ => {}
        }
        for t in &t.inside {
            walk(t, &m, depth + 1, seen, out)?;
        }
        Ok(())
    }
    let mut out = Drawing::default();
    walk(&root, &UNMOVED, 0, &mut 0, &mut out)?;
    let _ = &root.named;
    Ok(out)
}

// ---- 3DS and LightWave ----

fn studio(d: &[u8]) -> Result<Drawing, Error> {
    fn chunks(
        d: &[u8],
        mut at: usize,
        end: usize,
        points: &mut Vec<Point>,
        out: &mut Drawing,
        depth: u32,
    ) -> Result<(), Error> {
        while let (Some(kind), Some(size)) = (d.le16(at), d.le32(at + 2)) {
            let next = at.saturating_add(size as usize).min(end);
            if at >= end || size < 6 || depth > 16 {
                break;
            }
            let body = at + 6;
            match kind {
                0x4d4d | 0x3d3d | 0x4100 => chunks(d, body, next, points, out, depth + 1)?,
                // An object: its name, then its parts.
                0x4000 => {
                    let name = d
                        .get(body..next)
                        .and_then(|n| n.iter().position(|&c| c == 0));
                    if let Some(name) = name {
                        points.clear();
                        chunks(d, body + name + 1, next, points, out, depth + 1)?;
                    }
                }
                0x4110 => {
                    let count = usize::from(d.le16(body).unwrap_or(0));
                    points.extend((0..count).map_while(|i| {
                        let at = body + 2 + i * 12;
                        Some([d.f32(at)?, d.f32(at + 4)?, d.f32(at + 8)?])
                    }));
                }
                0x4120 => {
                    for i in 0..usize::from(d.le16(body).unwrap_or(0)) {
                        let corner = |n: usize| {
                            points
                                .get(usize::from(d.le16(body + 2 + i * 8 + n * 2)?))
                                .copied()
                        };
                        if let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) {
                            out.face(&[a, b, c])?;
                        }
                    }
                }
                _ => {}
            }
            at = next;
        }
        Ok(())
    }
    let mut out = Drawing {
        z_up: true,
        ..Default::default()
    };
    chunks(d, 0, d.len(), &mut Vec::new(), &mut out, 0)?;
    Ok(out)
}

fn lightwave(d: &[u8]) -> Result<Drawing, Error> {
    let old = d.get(8..12) == Some(b"LWOB");
    let mut out = Drawing::default();
    let mut points: Vec<Point> = Vec::new();
    let mut at = 12;
    while let Some(size) = d.be32(at + 4).map(|v| v as usize) {
        let body = d
            .get(at + 8..d.len().min((at + 8).saturating_add(size)))
            .ok_or_else(damaged)?;
        match &d[at..at + 4] {
            b"PNTS" => {
                points = body
                    .chunks_exact(12)
                    .filter_map(|p| {
                        let v = |i: usize| p.be32(i).map(f32::from_bits);
                        // Its Z points away from the viewer.
                        Some([v(0)?, v(4)?, -v(8)?])
                    })
                    .collect();
            }
            b"POLS" => {
                let mut p = if old { 0 } else { 4 };
                while let Some(n) = body.be16(p) {
                    p += 2;
                    let mut face = Vec::new();
                    for _ in 0..n & 0x3ff {
                        let Some(mut i) = body.be16(p).map(usize::from) else {
                            break;
                        };
                        p += 2;
                        // Numbers past 65,279 take four bytes.
                        if !old && i >= 0xff00 {
                            i = (i & 0xff) << 16 | usize::from(body.be16(p).unwrap_or(0));
                            p += 2;
                        }
                        face.extend(points.get(i).copied());
                    }
                    if old {
                        // A surface number, and details if it is negative.
                        p += 2;
                    }
                    out.face(&face)?;
                }
            }
            _ => {}
        }
        at = at
            .saturating_add(8)
            .saturating_add(size)
            .next_multiple_of(2);
    }
    Ok(out)
}

// ---- USD, as text ----

pub(crate) fn usd(d: &[u8]) -> Result<Drawing, Error> {
    let text = String::from_utf8_lossy(d);
    let mut out = Drawing {
        z_up: text.contains("upAxis = \"Z\""),
        ..Default::default()
    };
    struct Level {
        kind: String,
        own: Matrix,
        parent: Matrix,
        ops: HashMap<String, Matrix>,
        points: Vec<[f64; 3]>,
        counts: Vec<f64>,
        order: Vec<f64>,
        size: f64,
        height: f64,
    }
    let new = |kind: &str, parent: Matrix| Level {
        kind: kind.to_string(),
        own: UNMOVED,
        parent,
        ops: HashMap::new(),
        points: Vec::new(),
        counts: Vec::new(),
        order: Vec::new(),
        size: 2.0,
        height: 2.0,
    };
    let mut stack = vec![new("", UNMOVED)];
    let mut kind = String::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let line = line.trim();
        let mut value = line
            .split_once('=')
            .map(|v| v.1.trim().to_string())
            .unwrap_or_default();
        // Lists may run on over many lines.
        if value.starts_with('[') && !value.contains(']') {
            for more in lines.by_ref() {
                value.push(' ');
                value.push_str(more);
                if more.contains(']') {
                    break;
                }
            }
        }
        let list = || numbers(&value.replace(['[', ']', '(', ')'], " "));
        let mut words = line.split_whitespace();
        match words.next() {
            Some("def") => {
                kind = words
                    .next()
                    .filter(|w| !w.starts_with('"'))
                    .unwrap_or("")
                    .to_string()
            }
            Some("{") => {
                let parent = stack
                    .last()
                    .map_or(UNMOVED, |l| multiply(&l.parent, &l.own));
                if stack.len() > 100 {
                    return Err(too_many());
                }
                stack.push(new(&std::mem::take(&mut kind), parent));
            }
            Some("}") if stack.len() > 1 => {
                let Some(l) = stack.pop() else { break };
                let m = multiply(&l.parent, &l.own);
                match l.kind.as_str() {
                    "Mesh" => {
                        let points: Vec<Point> =
                            l.points.iter().map(|&p| single(transform(&m, p))).collect();
                        let mut rest = l.order.as_slice();
                        for &n in &l.counts {
                            let (face, after) = rest.split_at((n as usize).min(rest.len()));
                            rest = after;
                            let face: Vec<Point> = face
                                .iter()
                                .filter_map(|&i| points.get(i as usize).copied())
                                .collect();
                            out.face(&face)?;
                        }
                    }
                    "Cube" => solid("Box", [l.size; 3], &m, &mut out)?,
                    "Sphere" => solid("Sphere", [l.size; 3], &m, &mut out)?,
                    // These stand along Z here, and along Y in `solid`.
                    "Cylinder" | "Cone" => {
                        let m = multiply(&m, &turn([1.0, 0.0, 0.0], std::f64::consts::FRAC_PI_2));
                        solid(&l.kind, [l.size, l.height, l.size], &m, &mut out)?;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        let name = line
            .split('=')
            .next()
            .unwrap_or("")
            .split_whitespace()
            .last()
            .unwrap_or("");
        let Some(l) = stack.last_mut() else { break };
        match name {
            "points" => l.points = list().chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect(),
            "faceVertexCounts" => l.counts = list(),
            "faceVertexIndices" => l.order = list(),
            "size" => l.size = list().first().copied().unwrap_or(2.0),
            "radius" => l.size = 2.0 * list().first().copied().unwrap_or(1.0),
            "height" => l.height = list().first().copied().unwrap_or(2.0),
            "xformOpOrder" => {
                for op in value.split('"').skip(1).step_by(2) {
                    if let Some(m) = l.ops.get(op) {
                        l.own = multiply(&l.own, m);
                    }
                }
            }
            _ if name.starts_with("xformOp:") => {
                let n = list();
                let axis = |a: &str| {
                    [0, 1, 2].map(|i| f64::from(u8::from(a.as_bytes().get(i) == Some(&b'1'))))
                };
                let m = match (name.split(':').nth(1).unwrap_or(""), n.as_slice()) {
                    ("translate", &[x, y, z]) => moved([x, y, z]),
                    ("scale", &[x, y, z]) => scaled([x, y, z]),
                    ("rotateX", &[a]) => turn(axis("100"), a.to_radians()),
                    ("rotateY", &[a]) => turn(axis("010"), a.to_radians()),
                    ("rotateZ", &[a]) => turn(axis("001"), a.to_radians()),
                    ("rotateXYZ", &[x, y, z]) => multiply(
                        &turn(axis("001"), z.to_radians()),
                        &multiply(
                            &turn(axis("010"), y.to_radians()),
                            &turn(axis("100"), x.to_radians()),
                        ),
                    ),
                    ("orient", &[w, x, y, z]) => turn([x, y, z], 2.0 * w.clamp(-1.0, 1.0).acos()),
                    ("transform", n) if n.len() == 16 => std::array::from_fn(|i| n[i]),
                    _ => continue,
                };
                l.ops.insert(name.to_string(), m);
            }
            _ => {}
        }
    }
    Ok(out)
}

// ---- Blocks and points ----

fn voxels(d: &[u8]) -> Result<Drawing, Error> {
    let mut out = Drawing {
        z_up: true,
        ..Default::default()
    };
    let mut across = 0.0;
    let mut at = 20;
    let mut wide = 0.0;
    while let Some(size) = d.le32(at + 4).map(|v| v as usize) {
        match &d[at..at + 4] {
            // Models are set out in a row.
            b"SIZE" => {
                across += wide;
                wide = d.le32(at + 12).unwrap_or(0) as f32 + 2.0;
            }
            b"XYZI" => {
                let count = d.le32(at + 12).unwrap_or(0) as usize;
                let body = d.get(at + 16..).unwrap_or_default();
                let blocks: Vec<[i16; 3]> = body
                    .chunks_exact(4)
                    .take(count)
                    .map(|v| [v[0].into(), v[1].into(), v[2].into()])
                    .collect();
                let filled: std::collections::HashSet<_> = blocks.iter().copied().collect();
                for b in &blocks {
                    for axis in 0..3 {
                        for side in [0, 1] {
                            let mut beside = *b;
                            beside[axis] += side * 2 - 1;
                            if filled.contains(&beside) {
                                continue;
                            }
                            let corner = |u: i16, v: i16| {
                                let mut p = *b;
                                p[axis] += side;
                                p[(axis + 1) % 3] += u;
                                p[(axis + 2) % 3] += v;
                                [f32::from(p[0]) + across, p[1].into(), p[2].into()]
                            };
                            out.face(&[corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)])?;
                        }
                    }
                }
            }
            _ => {}
        }
        at = at.saturating_add(12).saturating_add(size);
    }
    Ok(out)
}

/// Far from zero, single precision loses detail: counts from the first point.
pub(crate) fn cloud(points: impl Iterator<Item = [f64; 3]>) -> Result<Drawing, Error> {
    let mut origin = None;
    let mut near = Vec::new();
    for p in points {
        if !p.iter().all(|v| v.is_finite()) {
            continue;
        }
        let o = *origin.get_or_insert(p);
        near.push(from_xyz(&[p[0] - o[0], p[1] - o[1], p[2] - o[2]]));
        if near.len() >= 4 * MAX_TRIANGLES {
            break;
        }
    }
    let mut out = Drawing {
        z_up: true,
        ..Default::default()
    };
    out.dots(&near);
    Ok(out)
}

fn las(d: &[u8]) -> Option<Result<Drawing, Error>> {
    if !d.starts_with(b"LASF") {
        return None;
    }
    if d.u8(104)? & 0x80 != 0 {
        return crate::packed::laz(d);
    }
    let start = d.le32(96)? as usize;
    let step = usize::from(d.le16(105)?).max(12);
    let part = |at: usize| Some([d.f64(at)?, d.f64(at + 8)?, d.f64(at + 16)?]);
    let (scale, offset) = (part(131)?, part(155)?);
    let points = d.get(start..)?;
    let skip = (points.len() / step).div_ceil(MAX_LINES).max(1);
    Some(cloud(points.chunks_exact(step).step_by(skip).filter_map(
        |p| {
            let v = |i: usize| Some(f64::from(p.le32(i * 4)? as i32) * scale[i] + offset[i]);
            Some([v(0)?, v(1)?, v(2)?])
        },
    )))
}

fn pcd(d: &[u8]) -> Option<Result<Drawing, Error>> {
    let at = memchr::memmem::find(d, b"\nDATA ")? + 1;
    let head = std::str::from_utf8(&d[..at]).ok()?;
    let end = at + memchr::memchr(b'\n', &d[at..])?;
    let body = &d[end + 1..];
    let get = |k: &str| -> Vec<&str> {
        head.lines()
            .find_map(|l| l.strip_prefix(k))
            .map(|l| l.split_whitespace().collect())
            .unwrap_or_default()
    };
    let (names, sizes, counts) = (get("FIELDS "), get("SIZE "), get("COUNT "));
    let places: Vec<usize> = ["x", "y", "z"]
        .iter()
        .filter_map(|n| names.iter().position(|f| f == n))
        .collect();
    let &[x, y, z] = places.as_slice() else {
        return None;
    };
    match d[at + 5..end].trim_ascii() {
        b"ascii" => Some(cloud(body.split(|&c| c == b'\n').filter_map(|l| {
            let v: Vec<f64> = tokens(l).map(|w| w.parse().unwrap_or(f64::NAN)).collect();
            Some([*v.get(x)?, *v.get(y)?, *v.get(z)?])
        }))),
        b"binary" => {
            let mut places = Vec::new();
            let mut step = 0usize;
            for (i, s) in sizes.iter().enumerate() {
                places.push((step, *s == "8"));
                let n: usize = counts.get(i).and_then(|c| c.parse().ok()).unwrap_or(1);
                step = step.checked_add(s.parse::<usize>().ok()?.checked_mul(n)?)?;
            }
            if step == 0 {
                return None;
            }
            Some(cloud(body.chunks_exact(step).filter_map(|p| {
                let v = |i: usize| {
                    let (at, double) = *places.get(i)?;
                    if double {
                        p.f64(at)
                    } else {
                        p.f32(at).map(f64::from)
                    }
                };
                Some([v(x)?, v(y)?, v(z)?])
            })))
        }
        _ => Some(Err(told("compressed point clouds cannot be drawn"))),
    }
}

/// Lines of three numbers, or chemistry's lines of an element and its place.
fn xyz(d: &[u8]) -> Result<Drawing, Error> {
    let mut atoms = Vec::new();
    let mut points = Vec::new();
    for line in d.split(|&c| c == b'\n') {
        let mut words = line
            .split(|c| c.is_ascii_whitespace() || matches!(c, b',' | b';'))
            .filter(|w| !w.is_empty())
            .filter_map(|w| std::str::from_utf8(w).ok())
            .peekable();
        let atom = words.next_if(|w| w.starts_with(|c: char| c.is_ascii_alphabetic()));
        let v: Vec<f64> = words.map_while(|w| w.parse().ok()).take(3).collect();
        if let Ok(p) = <[f64; 3]>::try_from(v) {
            if atom.is_some() {
                atoms.push(p)
            } else {
                points.push(p)
            }
        }
    }
    if atoms.is_empty() {
        return cloud(points.into_iter());
    }
    let mut out = Drawing::default();
    for p in atoms.iter().take(20_000) {
        solid("Sphere", [0.8; 3], &moved(*p), &mut out)?;
    }
    // Close neighbours are bonded.
    if atoms.len() < 3000 {
        for (i, a) in atoms.iter().enumerate() {
            for b in &atoms[i + 1..] {
                if (0..3).map(|n| (a[n] - b[n]).powi(2)).sum::<f64>() < 1.8 * 1.8 {
                    out.line(*a, *b)?;
                }
            }
        }
    }
    Ok(out)
}

// ---- Circuit boards ----

/// A line as wide as it is drawn: a flat shape with rounded ends.
fn track_of(a: [f64; 2], b: [f64; 2], width: f64, out: &mut Drawing) -> Result<(), Error> {
    let way = (b[1] - a[1]).atan2(b[0] - a[0]);
    let mut edge = Vec::with_capacity(18);
    for (end, from) in [
        (b, way - std::f64::consts::FRAC_PI_2),
        (a, way + std::f64::consts::FRAC_PI_2),
    ] {
        for i in 0..=8 {
            let (s, c) = (from + f64::from(i) * std::f64::consts::PI / 8.0).sin_cos();
            edge.push([
                (end[0] + c * width / 2.0) as f32,
                (end[1] + s * width / 2.0) as f32,
                0.0,
            ]);
        }
    }
    out.face(&edge)
}

/// A filled outline of any shape, cut into triangles by clipping its ears.
fn area(mut p: Vec<[f64; 2]>, out: &mut Drawing) -> Result<(), Error> {
    p.dedup();
    if p.len() > 1 && p.first() == p.last() {
        p.pop();
    }
    // Clipping is slow for long outlines, which are drawn as lines instead.
    if p.len() > 3000 {
        for w in p.windows(2) {
            out.line([w[0][0], w[0][1], 0.0], [w[1][0], w[1][1], 0.0])?;
        }
        return Ok(());
    }
    let cross = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let around: f64 = (0..p.len())
        .map(|i| {
            let q = p[(i + 1) % p.len()];
            p[i][0] * q[1] - q[0] * p[i][1]
        })
        .sum();
    if around < 0.0 {
        p.reverse();
    }
    let flat = |p: [f64; 2]| [p[0] as f32, p[1] as f32, 0.0];
    while p.len() > 3 {
        let n = p.len();
        let ear = (0..n).find(|&i| {
            let (a, b, c) = (p[(i + n - 1) % n], p[i], p[(i + 1) % n]);
            cross(a, b, c) > 0.0
                && !p.iter().any(|&q| {
                    q != a
                        && q != b
                        && q != c
                        && cross(a, b, q) >= 0.0
                        && cross(b, c, q) >= 0.0
                        && cross(c, a, q) >= 0.0
                })
        });
        let i = ear.unwrap_or(0);
        let (a, b, c) = (p[(i + n - 1) % n], p[i], p[(i + 1) % n]);
        if ear.is_some() {
            out.face(&[flat(a), flat(b), flat(c)])?;
        }
        p.remove(i);
    }
    let last: Vec<Point> = p.into_iter().map(flat).collect();
    out.face(&last)
}

fn gerber(d: &[u8]) -> Result<Drawing, Error> {
    let text = String::from_utf8_lossy(d);
    if !text.contains("%FS") && !text.contains("%ADD") {
        return Err(told("not a circuit board layer"));
    }
    let mut out = Drawing {
        z_up: true,
        ..Default::default()
    };
    // Apertures: what they are and their sizes.
    let mut shapes: HashMap<u32, (String, Vec<f64>)> = HashMap::new();
    let mut macros: HashMap<String, f64> = HashMap::new();
    let (mut decimals, mut digits, mut trailing) = (4, 6, false);
    let (mut now, mut tool, mut op, mut mode) = ([0.0f64; 2], 0, 2, 1);
    let mut region: Option<Vec<[f64; 2]>> = None;
    for command in text.split(['*', '%']).map(|c| c.replace(['\r', '\n'], "")) {
        let c = command.trim();
        if let Some(f) = c.strip_prefix("FS") {
            trailing = f.starts_with('T');
            if let Some(i) = f.find('X') {
                let n = |at: usize| {
                    f.as_bytes()
                        .get(i + at)
                        .map_or(0, |b| i32::from(b.wrapping_sub(b'0')).min(9))
                };
                decimals = n(2);
                digits = n(1) + n(2);
            }
            continue;
        }
        if let Some(name) = c.strip_prefix("AM") {
            macros.insert(name.to_string(), 0.0);
            continue;
        }
        if let Some(a) = c.strip_prefix("ADD") {
            let split = a.find(|c: char| !c.is_ascii_digit()).unwrap_or(a.len());
            let (kind, sizes) = a[split..].split_once(',').unwrap_or((&a[split..], ""));
            let sizes = sizes.split('X').filter_map(|v| v.parse().ok()).collect();
            shapes.insert(a[..split].parse().unwrap_or(0), (kind.to_string(), sizes));
            continue;
        }
        // Parts of a macro come as bare numbers; only its rough size is kept.
        if c.starts_with(|c: char| c.is_ascii_digit()) && c.contains(',') {
            if let Some(size) = c.split(',').nth(2).and_then(|v| v.parse::<f64>().ok()) {
                if let Some(m) = macros.values_mut().find(|v| **v == 0.0) {
                    *m = size.abs();
                }
            }
            continue;
        }
        let (mut to, mut off) = (now, [0.0; 2]);
        let mut act = None;
        let bytes = c.as_bytes();
        let mut at = 0;
        while at < bytes.len() {
            let letter = bytes[at];
            let start = at + 1;
            at = start;
            while bytes
                .get(at)
                .is_some_and(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.'))
            {
                at += 1;
            }
            let word = std::str::from_utf8(&bytes[start..at]).unwrap_or("");
            let place = || {
                let mut v: f64 = word.parse().unwrap_or(0.0);
                if trailing {
                    let n = word.trim_start_matches(['+', '-']).len() as i32;
                    v *= 10f64.powi(digits - n);
                }
                v / 10f64.powi(decimals)
            };
            match letter {
                b'X' => to[0] = place(),
                b'Y' => to[1] = place(),
                b'I' => off[0] = place(),
                b'J' => off[1] = place(),
                b'D' => match word.parse().unwrap_or(0) {
                    n @ 1..=3 => act = Some(n),
                    n if n >= 10 => tool = n,
                    _ => {}
                },
                b'G' => match word.parse().unwrap_or(0) {
                    n @ 1..=3 => mode = n,
                    4 => break,
                    36 => region = Some(Vec::new()),
                    37 => area(region.take().unwrap_or_default(), &mut out)?,
                    _ => {}
                },
                _ => break,
            }
        }
        let moves = c.contains(['X', 'Y'])
            && !c.starts_with(|c: char| !matches!(c, 'G' | 'X' | 'Y' | 'D' | 'N'));
        if act.is_none() && !moves {
            continue;
        }
        op = act.unwrap_or(op);
        let (kind, sizes) = shapes
            .get(&tool)
            .cloned()
            .unwrap_or(("C".into(), vec![0.0]));
        let size = sizes
            .first()
            .copied()
            .unwrap_or_else(|| macros.get(&kind).copied().unwrap_or(0.0));
        match op {
            1 => {
                let mut path = vec![now];
                if mode > 1 {
                    let centre = [now[0] + off[0], now[1] + off[1]];
                    let r = off[0].hypot(off[1]);
                    let from = (now[1] - centre[1]).atan2(now[0] - centre[0]);
                    let mut sweep = (to[1] - centre[1]).atan2(to[0] - centre[0]) - from;
                    let full = std::f64::consts::TAU;
                    if mode == 2 && sweep >= 0.0 {
                        sweep -= full;
                    } else if mode == 3 && sweep <= 0.0 {
                        sweep += full;
                    }
                    let n = (sweep.abs() * 12.0).ceil().clamp(1.0, 80.0) as i32;
                    for i in 1..n {
                        let (s, c) = (from + sweep * f64::from(i) / f64::from(n)).sin_cos();
                        path.push([centre[0] + r * c, centre[1] + r * s]);
                    }
                }
                path.push(to);
                match &mut region {
                    Some(r) => r.extend(path),
                    None => {
                        for w in path.windows(2) {
                            track_of(w[0], w[1], size, &mut out)?;
                        }
                    }
                }
            }
            2 => {
                if let Some(r) = &mut region {
                    area(std::mem::take(r), &mut out)?;
                }
            }
            _ => {
                let h = sizes.get(1).copied().unwrap_or(size);
                match kind.as_str() {
                    "R" => {
                        let (x, y) = (size / 2.0, h / 2.0);
                        let c = [[-x, -y], [x, -y], [x, y], [-x, y]];
                        out.face(&c.map(|c| [(to[0] + c[0]) as f32, (to[1] + c[1]) as f32, 0.0]))?;
                    }
                    "O" => {
                        let (thin, d) = (size.min(h), (size - h).abs() / 2.0);
                        let d = if size > h { [d, 0.0] } else { [0.0, d] };
                        track_of(
                            [to[0] - d[0], to[1] - d[1]],
                            [to[0] + d[0], to[1] + d[1]],
                            thin,
                            &mut out,
                        )?;
                    }
                    _ => track_of(to, to, size, &mut out)?,
                }
            }
        }
        now = to;
    }
    Ok(out)
}

fn drill(d: &[u8]) -> Result<Drawing, Error> {
    let text = String::from_utf8_lossy(d);
    let mut out = Drawing {
        z_up: true,
        ..Default::default()
    };
    let mut sizes: HashMap<u32, f64> = HashMap::new();
    let metric = text.contains("METRIC") || text.contains("M71");
    let mut size = 0.0;
    let mut at = [0.0f64; 2];
    for line in text.lines().map(str::trim) {
        let value = |letter: char| -> Option<f64> {
            let rest = line.split_once(letter)?.1;
            let word: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+'))
                .collect();
            let v: f64 = word.parse().ok()?;
            Some(if word.contains('.') || matches!(letter, 'T' | 'C') {
                v
            } else {
                v / if metric { 1e3 } else { 1e4 }
            })
        };
        if line.starts_with('T') {
            let tool = value('T').unwrap_or(0.0) as u32;
            if let Some(c) = value('C') {
                sizes.insert(tool, c);
            }
            size = sizes.get(&tool).copied().unwrap_or(0.0);
        } else if line.starts_with(['X', 'Y']) {
            at = [value('X').unwrap_or(at[0]), value('Y').unwrap_or(at[1])];
            track_of(at, at, size, &mut out)?;
        }
    }
    Ok(out)
}

fn plotter(d: &[u8]) -> Result<Drawing, Error> {
    let text = String::from_utf8_lossy(d);
    let mut out = Drawing {
        z_up: true,
        ..Default::default()
    };
    let (mut now, mut down, mut relative) = ([0.0f64; 2], false, false);
    for command in text
        .split([';', '\n', '\x1b'])
        .map(str::trim)
        .filter(|c| c.is_char_boundary(2) && c.len() >= 2)
    {
        let (name, rest) = command.split_at(2);
        let n = numbers(rest);
        let mut go =
            |points: &[f64], down: bool, relative: bool, now: &mut [f64; 2]| -> Result<(), Error> {
                for p in points.chunks_exact(2) {
                    let to = if relative {
                        [now[0] + p[0], now[1] + p[1]]
                    } else {
                        [p[0], p[1]]
                    };
                    if down {
                        out.line([now[0], now[1], 0.0], [to[0], to[1], 0.0])?;
                    }
                    *now = to;
                }
                Ok(())
            };
        match name {
            "PU" | "PD" => {
                down = name == "PD";
                go(&n, down, relative, &mut now)?;
            }
            "PA" | "PR" => {
                relative = name == "PR";
                go(&n, down, relative, &mut now)?;
            }
            "CI" => {
                let r = n.first().copied().unwrap_or(0.0);
                let c = now;
                for i in 0..=48 {
                    let (s, k) = (f64::from(i) / 48.0 * std::f64::consts::TAU).sin_cos();
                    go(&[c[0] + r * k, c[1] + r * s], i > 0, false, &mut now)?;
                }
                now = c;
            }
            "AA" | "AR" if n.len() >= 3 => {
                let c = if name == "AR" {
                    [now[0] + n[0], now[1] + n[1]]
                } else {
                    [n[0], n[1]]
                };
                let (x, y) = (now[0] - c[0], now[1] - c[1]);
                for i in 1..=32 {
                    let (s, k) = (n[2].to_radians() * f64::from(i) / 32.0).sin_cos();
                    go(
                        &[c[0] + x * k - y * s, c[1] + x * s + y * k],
                        down,
                        false,
                        &mut now,
                    )?;
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

// ---- Maps ----

/// Whether places are in degrees, to be drawn with north up and true to shape.
fn flatten(lines: Vec<Vec<[f64; 2]>>) -> Result<Drawing, Error> {
    let all = || {
        lines
            .iter()
            .flatten()
            .filter(|p| p[0].is_finite() && p[1].is_finite())
    };
    let degrees = all().all(|p| p[0].abs() <= 360.0 && p[1].abs() <= 90.0);
    let mut low = [f64::MAX; 2];
    let mut high = [f64::MIN; 2];
    for p in all() {
        for i in 0..2 {
            low[i] = low[i].min(p[i]);
            high[i] = high[i].max(p[i]);
        }
    }
    let middle = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
    // A degree of longitude is shorter away from the equator.
    let squeeze = if degrees {
        middle[1].to_radians().cos().max(0.2)
    } else {
        1.0
    };
    let place = |p: &[f64; 2]| [(p[0] - middle[0]) * squeeze, p[1] - middle[1], 0.0];
    let mut out = Drawing {
        z_up: true,
        ..Default::default()
    };
    let mark = (high[0] - low[0]).max(high[1] - low[1]).max(1e-3) / 200.0;
    for line in &lines {
        if let [p] = line.as_slice() {
            // A lone place gets a small cross.
            let [x, y, _] = place(p);
            out.line([x - mark, y, 0.0], [x + mark, y, 0.0])?;
            out.line([x, y - mark, 0.0], [x, y + mark, 0.0])?;
        }
        for w in line.windows(2) {
            out.line(place(&w[0]), place(&w[1]))?;
        }
    }
    Ok(out)
}

fn map_shapes(d: &[u8]) -> Result<Drawing, Error> {
    if d.be32(0) != Some(9994) {
        return Err(damaged());
    }
    let mut lines = Vec::new();
    let mut at = 100;
    while let Some(size) = d.be32(at + 4) {
        let body = at + 8;
        let point = |at: usize| Some([d.f64(at)?, d.f64(at + 8)?]);
        match d.le32(body).unwrap_or(0) % 10 {
            1 => lines.extend(point(body + 4).map(|p| vec![p])),
            3 | 5 => {
                let parts = d.le32(body + 36).unwrap_or(0) as usize;
                let count = d.le32(body + 40).unwrap_or(0) as usize;
                let first = body + 44 + parts.min(d.len()) * 4;
                for i in 0..parts.min(d.len() / 4) {
                    let from = d.le32(body + 44 + i * 4).unwrap_or(0) as usize;
                    let to = if i + 1 < parts {
                        d.le32(body + 48 + i * 4).unwrap_or(0) as usize
                    } else {
                        count
                    };
                    lines.push(
                        (from..to)
                            .map_while(|n| point(first.checked_add(n.checked_mul(16)?)?))
                            .collect(),
                    );
                }
            }
            8 => {
                let count = d.le32(body + 36).unwrap_or(0) as usize;
                lines.extend(
                    (0..count)
                        .map_while(|n| point(body + 40 + n * 16))
                        .map(|p| vec![p]),
                );
            }
            _ => {}
        }
        if lines.len() > MAX_LINES {
            return Err(too_many());
        }
        at = at.saturating_add(8).saturating_add(size as usize * 2);
    }
    flatten(lines)
}

fn geojson(d: &[u8]) -> Result<Drawing, Error> {
    fn gather(v: &Value, single: &mut Vec<[f64; 2]>, lines: &mut Vec<Vec<[f64; 2]>>, depth: u32) {
        let Some(list) = v.as_array().filter(|_| depth < 16) else {
            return;
        };
        if let (Some(x), Some(y)) = (
            list.first().and_then(Value::as_f64),
            list.get(1).and_then(Value::as_f64),
        ) {
            single.push([x, y]);
            return;
        }
        let mut own = Vec::new();
        for v in list {
            gather(v, &mut own, lines, depth + 1);
        }
        if !own.is_empty() {
            lines.push(own);
        }
    }
    fn walk(v: &Value, lines: &mut Vec<Vec<[f64; 2]>>, depth: u32) {
        if depth > 32 {
            return;
        }
        if let Some(c) = v.get("coordinates") {
            let mut alone = Vec::new();
            gather(c, &mut alone, lines, 0);
            if let Some(p) = alone.pop() {
                lines.push(vec![p]);
            }
        }
        for key in ["geometry", "features", "geometries"] {
            match v.get(key) {
                Some(Value::Array(a)) => a.iter().for_each(|v| walk(v, lines, depth + 1)),
                Some(v) => walk(v, lines, depth + 1),
                None => {}
            }
        }
    }
    let mut lines = Vec::new();
    walk(&serde_json::from_slice(d).map_err(failed)?, &mut lines, 0);
    flatten(lines)
}

fn track(d: &[u8]) -> Result<Drawing, Error> {
    let root = xml(d)?;
    let mut lines: Vec<Vec<[f64; 2]>> = Vec::new();
    let place = |t: &Tag| Some([t.get("lon").parse().ok()?, t.get("lat").parse().ok()?]);
    root.walk(&mut |t| match t.name.as_str() {
        "trkseg" => lines.push(t.all("trkpt").filter_map(place).collect()),
        "rte" => lines.push(t.all("rtept").filter_map(place).collect()),
        "wpt" => lines.extend(place(t).map(|p| vec![p])),
        "coordinates" => lines.push(
            t.text
                .split_whitespace()
                .filter_map(|c| {
                    let mut v = c.split(',').map(|v| v.parse::<f64>().ok());
                    Some([v.next()??, v.next()??])
                })
                .collect(),
        ),
        // Tracks with times write one place to a line.
        "Track" => lines.push(
            t.all("coord")
                .filter_map(|c| {
                    let n = numbers(&c.text);
                    Some([*n.first()?, *n.get(1)?])
                })
                .collect(),
        ),
        _ => {}
    });
    flatten(lines)
}

// ---- MicroStation ----

/// Whether this is a drawing from MicroStation 7 or before, which is a plain
/// list of shapes; later ones are closed.
pub(crate) fn is_old_dgn(d: &[u8]) -> bool {
    matches!(d.get(..4), Some([8, 9, 0xfe, 2] | [0xc8, 9, 0xfe, 2]))
}

pub(crate) fn dgn(d: &[u8]) -> Result<Drawing, Error> {
    let mut out = Drawing {
        z_up: true,
        ..Default::default()
    };
    let deep = d[0] & 0x40 != 0;
    // Whole numbers have their halves the wrong way round.
    let whole = |at: usize| {
        Some(f64::from(
            (u32::from(d.le16(at)?) << 16 | u32::from(d.le16(at + 2)?)) as i32,
        ))
    };
    // Fractions are as the VAX wrote them.
    let fraction = |at: usize| -> Option<f64> {
        let a = d.le16(at)?;
        let exponent = i32::from(a >> 7 & 255);
        if exponent == 0 {
            return Some(0.0);
        }
        let mut m = u64::from(a & 127) | 128;
        for i in 1..4 {
            m = m << 16 | u64::from(d.le16(at + i * 2)?);
        }
        let v = m as f64 / 2f64.powi(56) * 2f64.powi(exponent - 128);
        Some(if a & 0x8000 != 0 { -v } else { v })
    };
    let step = if deep { 12 } else { 8 };
    let point = |at: usize| Some([whole(at)?, whole(at + 4)?, 0.0]);
    let mut at = 0;
    while let (Some(&level), Some(&kind), Some(words)) = (d.get(at), d.get(at + 1), d.le16(at + 2))
    {
        if level == 0xff && kind == 0xff {
            break;
        }
        let next = at + 4 + usize::from(words) * 2;
        let (deleted, kind) = (kind & 0x80 != 0, kind & 0x7f);
        // Level 0 holds settings, and shapes marked on their first byte are
        // parts of stored symbols, which are drawn where they are used.
        let mut draw = || -> Option<Result<(), Error>> {
            Some(match kind {
                3 => out.line(point(at + 36)?, point(at + 36 + step)?),
                4 | 6 | 11 | 21 => {
                    let n = usize::from(d.le16(at + 36)?);
                    let points: Option<Vec<_>> = (0..n.min(1000))
                        .map(|i| point(at + 38 + i * step))
                        .collect();
                    let mut points = points?;
                    if kind == 11 && points.len() > 4 {
                        // Two at each end only set the direction.
                        points = points[2..points.len() - 2].to_vec();
                    }
                    out.path(&points)
                }
                15 | 16 => {
                    // An arc says where it starts and how far it goes.
                    let mut p = at + 36;
                    let (mut from, mut sweep) = (0.0, std::f64::consts::TAU);
                    if kind == 16 {
                        let angle = |v: f64| (v / 360_000.0).to_radians();
                        from = angle(whole(p)?);
                        let raw = u32::from(d.le16(p + 4)?) << 16 | u32::from(d.le16(p + 6)?);
                        let size = angle(f64::from(raw & 0x7fff_ffff));
                        sweep = match (size == 0.0, raw >> 31) {
                            (true, _) => std::f64::consts::TAU,
                            (_, 1) => -size,
                            _ => size,
                        };
                        p += 8;
                    }
                    let (a, b) = (fraction(p)?, fraction(p + 8)?);
                    p += 16;
                    let (turned, centre) = if deep {
                        (0.0, [fraction(p + 16)?, fraction(p + 24)?])
                    } else {
                        (
                            (whole(p)? / 360_000.0).to_radians(),
                            [fraction(p + 4)?, fraction(p + 12)?],
                        )
                    };
                    let (ts, tc) = turned.sin_cos();
                    let points: Vec<_> = (0..=64)
                        .map(|i| {
                            let (s, c) = (from + sweep * f64::from(i) / 64.0).sin_cos();
                            let (x, y) = (a * c, b * s);
                            [
                                centre[0] + x * tc - y * ts,
                                centre[1] + x * ts + y * tc,
                                0.0,
                            ]
                        })
                        .collect();
                    out.path(&points)
                }
                _ => Ok(()),
            })
        };
        if !deleted && level & 63 != 0 {
            if let Some(done) = draw() {
                done?;
            }
        }
        at = next;
    }
    Ok(out)
}
