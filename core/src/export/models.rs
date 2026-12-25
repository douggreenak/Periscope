//! 3D models and flat drawings.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;

use super::{said, unsaved, zipped, Output};
use crate::mesh::{Mesh, Point, Triangle};

/// Seen from above: better kept as lines.
pub(super) fn is_drawing(format: &str) -> bool {
    matches!(
        format,
        "dxf"
            | "kml"
            | "gpx"
            | "geojson"
            | "shp"
            | "plt"
            | "hpgl"
            | "dgn7"
            | "drl"
            | "gbr"
            | "ger"
            | "gtl"
            | "gbl"
            | "gto"
            | "gbo"
            | "gts"
            | "gbs"
            | "gko"
    )
}

pub(super) fn convert(path: &Path, id: &str, out: &mut Output) -> Result<(), String> {
    let mesh = Mesh::open(path).map_err(said)?;
    let flat = mesh.flat;
    let (mut triangles, lines) = mesh.into_parts();
    let data = match id {
        "svg" => svg(&triangles, &lines),
        "dxf" => dxf(&triangles, &lines),
        _ => {
            if triangles.is_empty() {
                return Err("it is made of lines or points, with no surface to save".to_string());
            }
            // Printing formats have Z up. A flat model still has.
            let z_up = matches!(id, "stl" | "3mf" | "amf");
            if z_up != flat {
                for p in triangles.iter_mut().flatten() {
                    *p = if z_up {
                        [p[0], -p[2], p[1]]
                    } else {
                        [p[0], p[2], -p[1]]
                    };
                }
            }
            if id == "stl" {
                stl(&triangles)
            } else {
                let solid = Solid::new(&triangles);
                match id {
                    "obj" => solid.obj(),
                    "3mf" => solid.three_mf()?,
                    "glb" => solid.glb()?,
                    "ply" => solid.ply(),
                    "off" => solid.off(),
                    "amf" => solid.amf(),
                    "wrl" => solid.wrl(),
                    "x3d" => solid.x3d(),
                    _ => return Err("this file cannot be saved in that format".to_string()),
                }
            }
        }
    };
    let mut file = out.create("")?;
    file.write_all(&data)
        .and_then(|()| file.flush())
        .map_err(unsaved)
}

fn stl(triangles: &[Triangle]) -> Vec<u8> {
    let mut data = vec![0; 80];
    data[..9].copy_from_slice(b"Periscope");
    data.extend((triangles.len() as u32).to_le_bytes());
    for t in triangles {
        let side = |i: usize| [0, 1, 2].map(|k| t[i][k] - t[0][k]);
        let (a, b) = (side(1), side(2));
        let n = [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ];
        let long = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let n = n.map(|v| if long > 0.0 { v / long } else { 0.0 });
        for v in n.iter().chain(t.iter().flatten()) {
            data.extend(v.to_le_bytes());
        }
        data.extend([0; 2]);
    }
    data
}

/// Corners listed once each, and triangles by the numbers of theirs.
struct Solid {
    corners: Vec<Point>,
    faces: Vec<[u32; 3]>,
}

impl Solid {
    fn new(triangles: &[Triangle]) -> Solid {
        let mut known: HashMap<[u32; 3], u32> = HashMap::new();
        let mut corners = Vec::new();
        let faces = triangles
            .iter()
            .map(|t| {
                t.map(|p| {
                    // Adding zero makes the two zeros the same.
                    *known
                        .entry(p.map(|v| (v + 0.0).to_bits()))
                        .or_insert_with(|| {
                            corners.push(p);
                            corners.len() as u32 - 1
                        })
                })
            })
            .collect();
        Solid { corners, faces }
    }

    fn obj(&self) -> Vec<u8> {
        let mut out = String::from("# Saved by Periscope\n");
        for [x, y, z] in &self.corners {
            let _ = writeln!(out, "v {x} {y} {z}");
        }
        for f in &self.faces {
            let [a, b, c] = f.map(|i| i + 1);
            let _ = writeln!(out, "f {a} {b} {c}");
        }
        out.into_bytes()
    }

    fn off(&self) -> Vec<u8> {
        let mut out = format!("OFF\n{} {} 0\n", self.corners.len(), self.faces.len());
        for [x, y, z] in &self.corners {
            let _ = writeln!(out, "{x} {y} {z}");
        }
        for [a, b, c] in &self.faces {
            let _ = writeln!(out, "3 {a} {b} {c}");
        }
        out.into_bytes()
    }

    fn ply(&self) -> Vec<u8> {
        let mut out = format!(
            "ply\nformat binary_little_endian 1.0\ncomment Saved by Periscope\n\
             element vertex {}\nproperty float x\nproperty float y\nproperty float z\n\
             element face {}\nproperty list uchar int vertex_indices\nend_header\n",
            self.corners.len(),
            self.faces.len()
        )
        .into_bytes();
        out.extend(self.corners.iter().flatten().flat_map(|v| v.to_le_bytes()));
        for f in &self.faces {
            out.push(3);
            out.extend(f.iter().flat_map(|i| i.to_le_bytes()));
        }
        out
    }

    fn three_mf(&self) -> Result<Vec<u8>, String> {
        let mut model = String::from(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><resources><object id="1" type="model"><mesh><vertices>"#,
        );
        for [x, y, z] in &self.corners {
            let _ = write!(model, r#"<vertex x="{x}" y="{y}" z="{z}"/>"#);
        }
        model.push_str("</vertices><triangles>");
        for [a, b, c] in &self.faces {
            // The format forbids a triangle that has shrunk to a line.
            if a != b && b != c && a != c {
                let _ = write!(model, r#"<triangle v1="{a}" v2="{b}" v3="{c}"/>"#);
            }
        }
        model.push_str(
            r#"</triangles></mesh></object></resources><build><item objectid="1"/></build></model>"#,
        );
        zipped(&[
            (
                "[Content_Types].xml",
                br#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/></Types>"#,
            ),
            (
                "_rels/.rels",
                br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/></Relationships>"#,
            ),
            ("3D/3dmodel.model", model.as_bytes()),
        ])
    }

    fn glb(&self) -> Result<Vec<u8>, String> {
        let mut bin: Vec<u8> = Vec::new();
        bin.extend(self.corners.iter().flatten().flat_map(|v| v.to_le_bytes()));
        let split = bin.len();
        bin.extend(self.faces.iter().flatten().flat_map(|i| i.to_le_bytes()));
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in &self.corners {
            for i in 0..3 {
                low[i] = low[i].min(p[i]);
                high[i] = high[i].max(p[i]);
            }
        }
        let mut json = serde_json::json!({
            "asset": {"version": "2.0", "generator": "Periscope"},
            "scene": 0,
            "scenes": [{"nodes": [0]}],
            "nodes": [{"mesh": 0}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
            "buffers": [{"byteLength": bin.len()}],
            "bufferViews": [
                {"buffer": 0, "byteLength": split, "target": 34962},
                {"buffer": 0, "byteOffset": split, "byteLength": bin.len() - split, "target": 34963}
            ],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": self.corners.len(),
                 "type": "VEC3", "min": low, "max": high},
                {"bufferView": 1, "componentType": 5125, "count": self.faces.len() * 3,
                 "type": "SCALAR"}
            ]
        })
        .to_string()
        .into_bytes();
        json.resize(json.len().next_multiple_of(4), b' ');
        let size = u32::try_from(28 + json.len() + bin.len())
            .map_err(|_| "the model is too large for this format")?;
        let mut out = b"glTF\x02\0\0\0".to_vec();
        out.extend(size.to_le_bytes());
        out.extend((json.len() as u32).to_le_bytes());
        out.extend(b"JSON");
        out.extend(json);
        out.extend((bin.len() as u32).to_le_bytes());
        out.extend(b"BIN\0");
        out.extend(bin);
        Ok(out)
    }

    fn amf(&self) -> Vec<u8> {
        let mut out = String::from(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<amf unit="millimeter"><object id="0"><mesh><vertices>"#,
        );
        for [x, y, z] in &self.corners {
            let _ = write!(
                out,
                "<vertex><coordinates><x>{x}</x><y>{y}</y><z>{z}</z></coordinates></vertex>"
            );
        }
        out.push_str("</vertices><volume>");
        for [a, b, c] in &self.faces {
            let _ = write!(
                out,
                "<triangle><v1>{a}</v1><v2>{b}</v2><v3>{c}</v3></triangle>"
            );
        }
        out.push_str("</volume></mesh></object></amf>\n");
        out.into_bytes()
    }

    /// The numbers as VRML and X3D both list them.
    fn lists(&self) -> (String, String) {
        let (mut corners, mut faces) = (String::new(), String::new());
        for [x, y, z] in &self.corners {
            let _ = write!(corners, "{x} {y} {z}, ");
        }
        for [a, b, c] in &self.faces {
            let _ = write!(faces, "{a} {b} {c} -1 ");
        }
        (corners, faces)
    }

    fn wrl(&self) -> Vec<u8> {
        let (corners, faces) = self.lists();
        format!(
            "#VRML V2.0 utf8\nShape {{\n appearance Appearance {{ material Material {{ }} }}\n \
             geometry IndexedFaceSet {{\n  solid FALSE\n  coord Coordinate {{ point [ {corners}] }}\n  \
             coordIndex [ {faces}]\n }}\n}}\n"
        )
        .into_bytes()
    }

    fn x3d(&self) -> Vec<u8> {
        let (corners, faces) = self.lists();
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<X3D profile="Interchange" version="3.3"><Scene><Shape><Appearance><Material/></Appearance><IndexedFaceSet solid="false" coordIndex="{}"><Coordinate point="{}"/></IndexedFaceSet></Shape></Scene></X3D>
"#,
            faces.trim_end(),
            corners.trim_end_matches([',', ' '])
        )
        .into_bytes()
    }
}

fn svg(triangles: &[Triangle], lines: &[[Point; 2]]) -> Vec<u8> {
    let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in triangles.iter().flatten().chain(lines.iter().flatten()) {
        for i in 0..2 {
            low[i] = low[i].min(p[i]);
            high[i] = high[i].max(p[i]);
        }
    }
    let (w, h) = (high[0] - low[0], high[1] - low[1]);
    // From the corner, so that large map coordinates keep their precision.
    let at = |p: &Point| (p[0] - low[0], high[1] - p[1]);
    let line = (w.max(h) / 1000.0).max(f32::MIN_POSITIVE);
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{} {} {} {}\">\n",
        -line,
        -line,
        w + 2.0 * line,
        h + 2.0 * line
    );
    if !triangles.is_empty() {
        out.push_str("<path fill=\"#333\" d=\"");
        for t in triangles {
            let [(ax, ay), (bx, by), (cx, cy)] = [at(&t[0]), at(&t[1]), at(&t[2])];
            let _ = write!(out, "M{ax} {ay}L{bx} {by}L{cx} {cy}Z");
        }
        out.push_str("\"/>\n");
    }
    if !lines.is_empty() {
        let _ = write!(
            out,
            "<path fill=\"none\" stroke=\"#000\" stroke-width=\"{line}\" \
             stroke-linecap=\"round\" stroke-linejoin=\"round\" d=\""
        );
        let mut last = None;
        for [a, b] in lines {
            // Joined to the line before where they meet.
            if last != Some(*a) {
                let (x, y) = at(a);
                let _ = write!(out, "M{x} {y}");
            }
            let (x, y) = at(b);
            let _ = write!(out, "L{x} {y}");
            last = Some(*b);
        }
        out.push_str("\"/>\n");
    }
    out.push_str("</svg>\n");
    out.into_bytes()
}

fn dxf(triangles: &[Triangle], lines: &[[Point; 2]]) -> Vec<u8> {
    let mut out = String::from("0\nSECTION\n2\nENTITIES\n");
    let mut entity = |name: &str, points: &[Point]| {
        let _ = write!(out, "0\n{name}\n8\n0\n");
        for (i, [x, y, z]) in points.iter().enumerate() {
            let _ = write!(out, "1{i}\n{x}\n2{i}\n{y}\n3{i}\n{z}\n");
        }
    };
    for l in lines {
        entity("LINE", l);
    }
    for [a, b, c] in triangles {
        // Four corners, the last one twice for a triangle.
        entity("3DFACE", &[*a, *b, *c, *c]);
    }
    out.push_str("0\nENDSEC\n0\nEOF\n");
    out.into_bytes()
}
