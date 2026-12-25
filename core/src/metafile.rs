//! Windows metafiles: drawings kept as the calls that made them, redrawn here
//! as SVG.

use std::fmt::Write;
use std::io::Cursor;

use crate::bytes::Bytes;

const LIMIT: usize = 64 * 1024 * 1024;

#[derive(Clone)]
enum Tool {
    Pen {
        colour: String,
        width: f64,
        dashed: bool,
    },
    Brush(String),
    Font {
        size: f64,
        angle: f64,
        bold: bool,
        italic: bool,
        name: String,
    },
    Other,
}

#[derive(Clone)]
struct State {
    pen: Tool,
    brush: Tool,
    font: Tool,
    text: String,
    back: Option<String>,
    align: u32,
    at: [f64; 2],
    odd: bool,
    origin: [f64; 2],
    extent: [f64; 2],
    view: [f64; 2],
    view_size: [f64; 2],
    /// Metafiles may turn and scale what follows.
    world: [f64; 6],
}

struct Paper {
    svg: String,
    tools: Vec<Option<Tool>>,
    now: State,
    saved: Vec<State>,
    /// An outline being gathered.
    path: Option<String>,
}

fn rgb(v: u32) -> String {
    format!("#{:02x}{:02x}{:02x}", v & 255, v >> 8 & 255, v >> 16 & 255)
}

pub(crate) fn escape(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '"' => "&quot;".into(),
            c => c.to_string(),
        })
        .collect()
}

impl Paper {
    fn new() -> Paper {
        let pen = Tool::Pen {
            colour: "#000000".into(),
            width: 0.0,
            dashed: false,
        };
        Paper {
            svg: String::new(),
            tools: Vec::new(),
            now: State {
                pen,
                brush: Tool::Brush("#ffffff".into()),
                font: Tool::Font {
                    size: 12.0,
                    angle: 0.0,
                    bold: false,
                    italic: false,
                    name: "sans-serif".into(),
                },
                text: "#000000".into(),
                back: None,
                align: 0,
                at: [0.0; 2],
                odd: true,
                origin: [0.0; 2],
                extent: [1.0; 2],
                view: [0.0; 2],
                view_size: [1.0; 2],
                world: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            },
            saved: Vec::new(),
            path: None,
        }
    }

    fn scale(&self) -> [f64; 2] {
        [0, 1].map(|i| {
            let s = self.now.view_size[i] / self.now.extent[i];
            if s.is_finite() && s != 0.0 {
                s
            } else {
                1.0
            }
        })
    }

    fn place(&self, p: [f64; 2]) -> [f64; 2] {
        let w = self.now.world;
        let p = [
            p[0] * w[0] + p[1] * w[2] + w[4],
            p[0] * w[1] + p[1] * w[3] + w[5],
        ];
        let s = self.scale();
        [0, 1].map(|i| (p[i] - self.now.origin[i]) * s[i] + self.now.view[i])
    }

    /// How much longer a length gets.
    fn grown(&self, v: f64) -> f64 {
        let (s, w) = (self.scale(), self.now.world);
        v * (s[0] * s[1] * (w[0] * w[3] - w[1] * w[2])).abs().sqrt()
    }

    fn stroke(&self) -> String {
        match &self.now.pen {
            Tool::Pen {
                colour,
                width,
                dashed,
            } => {
                let width = self.grown(*width);
                let dash = if *dashed {
                    format!(r#" stroke-dasharray="{0} {0}""#, width.max(1.0) * 3.0)
                } else {
                    String::new()
                };
                if width <= 0.0 {
                    // The thinnest line there is, at any size.
                    return format!(r#" stroke="{colour}" stroke-width="THIN"{dash}"#);
                }
                format!(
                    r#" stroke="{colour}" stroke-width="{width:.3}" stroke-linejoin="round" stroke-linecap="round"{dash}"#
                )
            }
            _ => String::new(),
        }
    }

    fn fill(&self) -> String {
        match &self.now.brush {
            Tool::Brush(c) => format!(
                r#" fill="{c}" fill-rule="{}""#,
                if self.now.odd { "evenodd" } else { "nonzero" }
            ),
            _ => r#" fill="none""#.into(),
        }
    }

    fn draw(&mut self, d: &str, fill: bool) {
        if d.is_empty() || self.svg.len() > LIMIT {
            return;
        }
        if let Some(path) = &mut self.path {
            path.push_str(d);
            return;
        }
        let fill = if fill {
            self.fill()
        } else {
            r#" fill="none""#.into()
        };
        let _ = writeln!(self.svg, r#"<path d="{d}"{fill}{}/>"#, self.stroke());
    }

    fn line(&self, points: &[[f64; 2]], close: bool) -> String {
        let mut d = String::new();
        for (i, p) in points.iter().enumerate() {
            let p = self.place(*p);
            let _ = write!(
                d,
                "{}{:.3} {:.3}",
                if i == 0 { 'M' } else { 'L' },
                p[0],
                p[1]
            );
        }
        if close && !d.is_empty() {
            d.push('Z');
        }
        d
    }

    fn curve(&self, points: &[[f64; 2]]) -> String {
        let mut d = String::new();
        for (i, p) in points.iter().enumerate() {
            let p = self.place(*p);
            let _ = write!(
                d,
                "{}{:.3} {:.3} ",
                match i {
                    0 => "M",
                    i if i % 3 == 1 => "C",
                    _ => "",
                },
                p[0],
                p[1]
            );
        }
        d
    }

    fn rectangle(&mut self, [a, b, c, d]: [f64; 4]) {
        let d = self.line(&[[a, b], [c, b], [c, d], [a, d]], true);
        self.draw(&d, true);
    }

    fn ellipse(&mut self, [a, b, c, d]: [f64; 4], from: f64, sweep: f64, kind: u8) {
        let (m, r) = (
            [(a + c) / 2.0, (b + d) / 2.0],
            [(c - a) / 2.0, (d - b) / 2.0],
        );
        let mut points: Vec<[f64; 2]> = (0..=72)
            .map(|i| {
                let (s, k) = (from + sweep * f64::from(i) / 72.0).sin_cos();
                [m[0] + r[0] * k, m[1] + r[1] * s]
            })
            .collect();
        if kind == 2 {
            points.push(m);
        }
        let d = self.line(&points, kind != 0);
        self.draw(&d, kind != 0);
    }

    /// Part of an ellipse, between lines from its middle to two points.
    fn arc(&mut self, b: [f64; 4], from: [f64; 2], to: [f64; 2], kind: u8) {
        let (m, r) = (
            [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0],
            [(b[2] - b[0]) / 2.0, (b[3] - b[1]) / 2.0],
        );
        let angle = |p: [f64; 2]| ((p[1] - m[1]) / r[1]).atan2((p[0] - m[0]) / r[0]);
        let start = angle(from);
        // Arcs run against the clock on a page whose Y grows downwards.
        let mut sweep = angle(to) - start;
        while sweep >= 0.0 {
            sweep -= std::f64::consts::TAU;
        }
        if sweep.is_finite() {
            self.ellipse(b, start, sweep, kind);
        }
    }

    fn write(&mut self, at: [f64; 2], text: &str, wide: Option<f64>) {
        let Tool::Font {
            size,
            angle,
            bold,
            italic,
            name,
        } = self.now.font.clone()
        else {
            return;
        };
        if text.trim().is_empty() || self.svg.len() > LIMIT {
            return;
        }
        let p = self.place(if self.now.align & 1 != 0 {
            self.now.at
        } else {
            at
        });
        let size = self.grown(size.abs());
        let down = match self.now.align & 24 {
            24 => 0.0,
            8 => -size * 0.2,
            _ => size * 0.8,
        };
        let anchor = match self.now.align & 6 {
            6 => "middle",
            2 => "end",
            _ => "start",
        };
        let length = wide
            .map(|w| self.grown(w))
            .filter(|&w| w > 0.0)
            .map_or(String::new(), |w| format!(r#" textLength="{w:.2}""#));
        let _ = writeln!(
            self.svg,
            r#"<text transform="translate({:.3} {:.3}) rotate({:.2})" y="{down:.3}" font-size="{size:.3}" font-family="{}, sans-serif" fill="{}" text-anchor="{anchor}"{length}{}{}>{}</text>"#,
            p[0],
            p[1],
            -angle,
            escape(&name),
            self.now.text,
            if bold { r#" font-weight="bold""# } else { "" },
            if italic {
                r#" font-style="italic""#
            } else {
                ""
            },
            escape(text)
        );
    }

    fn picture(&mut self, dib: &[u8], [x, y, w, h]: [f64; 4]) {
        let png = || -> Option<Vec<u8>> {
            let picture = crate::rasters::library(&crate::previews::bitmap(dib)?)?;
            let mut out = Vec::new();
            picture
                .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
                .ok()?;
            Some(out)
        };
        let Some(png) = png().filter(|_| self.svg.len() < LIMIT) else {
            return;
        };
        let (a, b) = (self.place([x, y]), self.place([x + w, y + h]));
        let _ = writeln!(
            self.svg,
            r#"<image x="{}" y="{}" width="{}" height="{}" preserveAspectRatio="none" href="data:image/png;base64,{}"/>"#,
            a[0].min(b[0]),
            a[1].min(b[1]),
            (b[0] - a[0]).abs(),
            (b[1] - a[1]).abs(),
            base64(&png)
        );
    }

    fn keep(&mut self, tool: Tool, at: Option<usize>) {
        // The older kind takes the first free place; the newer says which.
        let at = at.unwrap_or_else(|| {
            self.tools
                .iter()
                .position(Option::is_none)
                .unwrap_or(self.tools.len())
        });
        if at < 65536 {
            if at >= self.tools.len() {
                self.tools.resize(at + 1, None);
            }
            self.tools[at] = Some(tool);
        }
    }

    fn select(&mut self, at: usize) {
        let tool = match at {
            0x8000_0000 => Tool::Brush("#ffffff".into()),
            0x8000_0001 => Tool::Brush("#c0c0c0".into()),
            0x8000_0002 => Tool::Brush("#808080".into()),
            0x8000_0003 => Tool::Brush("#404040".into()),
            0x8000_0004 => Tool::Brush("#000000".into()),
            0x8000_0005 => {
                self.now.brush = Tool::Other;
                return;
            }
            0x8000_0006 => Tool::Pen {
                colour: "#ffffff".into(),
                width: 0.0,
                dashed: false,
            },
            0x8000_0007 => Tool::Pen {
                colour: "#000000".into(),
                width: 0.0,
                dashed: false,
            },
            0x8000_0008 => {
                self.now.pen = Tool::Other;
                return;
            }
            _ => match self.tools.get(at) {
                Some(Some(t)) => t.clone(),
                _ => return,
            },
        };
        match tool {
            Tool::Pen { .. } => self.now.pen = tool,
            Tool::Brush(_) => self.now.brush = tool,
            Tool::Font { .. } => self.now.font = tool,
            Tool::Other => {}
        }
    }

    fn restore(&mut self, n: i32) {
        let keep = if n < 0 {
            self.saved.len().saturating_sub(n.unsigned_abs() as usize)
        } else {
            (n as usize).saturating_sub(1)
        };
        if let Some(s) = self.saved.get(keep) {
            self.now = s.clone();
            self.saved.truncate(keep);
        }
    }

    fn finish(self, [x, y, w, h]: [f64; 4]) -> Option<String> {
        if self.svg.is_empty() || !(w > 0.0 && h > 0.0 && (w / h).is_finite()) {
            return None;
        }
        let thin = format!("{:.4}", w.max(h) / 1000.0);
        Some(format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="{x} {y} {w} {h}"><rect x="{x}" y="{y}" width="{w}" height="{h}" fill="#fff"/>{}</svg>"##,
            self.svg.replace("THIN", &thin)
        ))
    }
}

pub(crate) fn base64(d: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(d.len() * 4 / 3 + 4);
    for c in d.chunks(3) {
        let v = u32::from(c[0]) << 16
            | u32::from(*c.get(1).unwrap_or(&0)) << 8
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i > c.len() {
                '='
            } else {
                LETTERS[(v >> (18 - 6 * i) & 63) as usize] as char
            });
        }
    }
    out
}

/// The drawing as SVG, if `d` is a metafile of either kind.
pub(crate) fn svg(d: &[u8]) -> Option<String> {
    if d.le32(0)? == 1 && d.part(40, 4)? == b" EMF" {
        return emf(d);
    }
    wmf(d)
}

fn wmf(d: &[u8]) -> Option<String> {
    let mut p = Paper::new();
    let mut at = 0;
    let mut bounds = None;
    let s = |at: usize| d.le16(at).map(|v| f64::from(v as i16));
    if d.le32(0)? == 0x9ac6_cdd7 {
        let (a, b, c, e) = (s(6)?, s(8)?, s(10)?, s(12)?);
        bounds = Some([a.min(c), b.min(e), (c - a).abs(), (e - b).abs()]);
        at = 22;
    }
    if !matches!(d.le16(at)?, 1 | 2) || d.le16(at + 2)? != 9 {
        return None;
    }
    at += 18;
    // Without a size of its own the drawing is as large as its window.
    let (mut origin, mut extent) = ([0.0; 2], None);
    while let Some(size) = d.le32(at).map(|v| v as usize * 2).filter(|&v| v >= 6) {
        let kind = d.le16(at + 4)?;
        let Some(r) = d.part(at, size) else { break };
        let v = |i: usize| r.le16(6 + i * 2).map_or(0.0, |v| f64::from(v as i16));
        let points = |from: usize, n: usize| -> Vec<[f64; 2]> {
            (0..n.min(size / 4))
                .map(|i| [v(from + i * 2), v(from + i * 2 + 1)])
                .collect()
        };
        let n = r.le16(6).unwrap_or(0);
        match kind {
            0x20b => {
                origin = [v(1), v(0)];
                if bounds.is_none() {
                    p.now.origin = [0.0; 2];
                }
            }
            0x20c => {
                extent.get_or_insert([v(1), v(0)]);
            }
            0x1e => p.saved.push(p.now.clone()),
            0x127 => p.restore(n as i16 as i32),
            0x106 => p.now.odd = n != 2,
            0x12e => p.now.align = n.into(),
            0x209 => p.now.text = rgb(r.le32(6)?),
            0x201 => p.now.back = Some(rgb(r.le32(6)?)),
            0x2fa => {
                let style = n & 15;
                let tool = if style == 5 {
                    Tool::Other
                } else {
                    Tool::Pen {
                        colour: rgb(r.le32(12)?),
                        width: v(1).abs(),
                        dashed: matches!(style, 1..=4),
                    }
                };
                p.keep(tool, None);
            }
            0x2fc => {
                let tool = if n == 1 {
                    Tool::Other
                } else {
                    Tool::Brush(rgb(r.le32(8)?))
                };
                p.keep(tool, None);
            }
            0x2fb => {
                let name = r.words(24, size.saturating_sub(24).min(32))?;
                let tool = Tool::Font {
                    size: v(0),
                    angle: v(2) / 10.0,
                    bold: v(4) >= 600.0,
                    italic: r.u8(16)? != 0,
                    name,
                };
                p.keep(tool, None);
            }
            0xf7 | 0x1f9 | 0x142 | 0x6ff => p.keep(Tool::Other, None),
            0x12d => {
                // A pen or brush that draws nothing still takes its place.
                match p.tools.get(usize::from(n)) {
                    Some(Some(Tool::Other)) => none(&mut p, d, n),
                    _ => p.select(n.into()),
                }
            }
            0x1f0 => {
                if let Some(t) = p.tools.get_mut(usize::from(n)) {
                    *t = None;
                }
            }
            0x214 => p.now.at = [v(1), v(0)],
            0x213 => {
                let to = [v(1), v(0)];
                let line = p.line(&[p.now.at, to], false);
                p.draw(&line, false);
                p.now.at = to;
            }
            0x324 | 0x325 => {
                let line = p.line(&points(1, n.into()), kind == 0x324);
                p.draw(&line, kind == 0x324);
            }
            0x538 => {
                let mut from = 1 + usize::from(n);
                let mut all = String::new();
                for i in 0..usize::from(n).min(size) {
                    let n = v(1 + i).max(0.0) as usize;
                    all.push_str(&p.line(&points(from, n), true));
                    from += n * 2;
                }
                p.draw(&all, true);
            }
            0x41b | 0x61c => {
                let b = if kind == 0x61c { 2 } else { 0 };
                p.rectangle([v(b + 3), v(b + 2), v(b + 1), v(b)]);
            }
            0x418 => p.ellipse([v(3), v(2), v(1), v(0)], 0.0, std::f64::consts::TAU, 1),
            0x817 | 0x81a | 0x830 => {
                let kind = match kind {
                    0x817 => 0,
                    0x81a => 2,
                    _ => 1,
                };
                p.arc([v(7), v(6), v(5), v(4)], [v(3), v(2)], [v(1), v(0)], kind);
            }
            0x521 => {
                let n = usize::from(n);
                let text: String = r
                    .part(8, n)?
                    .iter()
                    .map(|&b| crate::documents::western(b))
                    .collect();
                let i = 1 + n.div_ceil(2);
                p.write([v(i + 1), v(i)], &text, None);
            }
            0xa32 => {
                let n = usize::from(r.le16(10)?);
                let start = 14 + if r.le16(12)? & 6 != 0 { 8 } else { 0 };
                let text: String = r
                    .part(start, n)?
                    .iter()
                    .map(|&b| crate::documents::western(b))
                    .collect();
                p.write([v(1), v(0)], &text, None);
            }
            0xf43 => p.picture(r.get(28..)?, [v(10), v(9), v(8), v(7)]),
            0xb41 => p.picture(r.get(26..)?, [v(9), v(8), v(7), v(6)]),
            0x940 => p.picture(r.get(22..)?, [v(7), v(6), v(5), v(4)]),
            0 => break,
            _ => {}
        }
        at += size;
    }
    let window = extent.map(|e| {
        [
            origin[0].min(origin[0] + e[0]),
            origin[1].min(origin[1] + e[1]),
            e[0].abs(),
            e[1].abs(),
        ]
    });
    p.finish(window.or(bounds)?)
}

/// Selects a tool that leaves nothing behind. Which sort it was is in the
/// record that made it, found again by counting.
fn none(p: &mut Paper, _: &[u8], _: u16) {
    p.now.brush = Tool::Other;
}

fn emf(d: &[u8]) -> Option<String> {
    let mut p = Paper::new();
    let long = |r: &[u8], at: usize| r.le32(at).map_or(0.0, |v| f64::from(v as i32));
    let bounds = [8, 12, 16, 20].map(|at| long(d, at));
    let mut pens_out: std::collections::HashSet<usize> = Default::default();
    let mut at = 0;
    while let (Some(kind), Some(size)) = (d.le32(at), d.le32(at + 4).map(|v| v as usize)) {
        let Some(r) = d.part(at, size).filter(|_| size >= 8) else {
            break;
        };
        let v = |i: usize| long(r, 8 + i * 4);
        let f = |i: usize| r.f32(8 + i * 4).map_or(0.0, f64::from);
        let id = r.le32(8).unwrap_or(0) as usize;
        let small = matches!(kind, 85..=91);
        let points = |from: usize, n: usize| -> Vec<[f64; 2]> {
            let step = if small { 4 } else { 8 };
            (0..n.min(size / step))
                .map(|i| {
                    let at = from + i * step;
                    if small {
                        let s = |at| r.le16(at).map_or(0.0, |v| f64::from(v as i16));
                        [s(at), s(at + 2)]
                    } else {
                        [long(r, at), long(r, at + 4)]
                    }
                })
                .collect()
        };
        match kind {
            9 => p.now.extent = [v(0), v(1)],
            10 => p.now.origin = [v(0), v(1)],
            11 => p.now.view_size = [v(0), v(1)],
            12 => p.now.view = [v(0), v(1)],
            // Curves, lines and shapes; the versions that go on from the pen.
            2 | 85 | 3 | 86 | 4 | 87 | 5 | 88 | 6 | 89 => {
                let on = matches!(kind, 5 | 88 | 6 | 89);
                let mut list = points(28, r.le32(24)? as usize);
                if on {
                    list.insert(0, p.now.at);
                    p.now.at = *list.last()?;
                }
                let curved = matches!(kind, 2 | 85 | 5 | 88);
                let mut d = if curved {
                    p.curve(&list)
                } else {
                    p.line(&list, matches!(kind, 3 | 86))
                };
                if on && p.path.as_ref().is_some_and(|p| !p.is_empty()) {
                    // Joined to the outline so far.
                    d = d.replacen('M', "L", 1);
                }
                p.draw(&d, matches!(kind, 3 | 86));
            }
            7 | 8 | 90 | 91 => {
                let n = r.le32(24)? as usize;
                let mut from = 32 + n.min(size) * 4;
                let mut all = String::new();
                for i in 0..n.min(size / 4) {
                    let n = r.le32(32 + i * 4)? as usize;
                    all.push_str(&p.line(&points(from, n), matches!(kind, 8 | 91)));
                    from = from.checked_add(n.checked_mul(if small { 4 } else { 8 })?)?;
                }
                p.draw(&all, matches!(kind, 8 | 91));
            }
            19 => p.now.odd = id != 2,
            22 => p.now.align = id as u32,
            24 => p.now.text = rgb(id as u32),
            25 => p.now.back = Some(rgb(id as u32)),
            27 => {
                p.now.at = [v(0), v(1)];
                if p.path.is_some() {
                    let d = p.line(&[p.now.at], false);
                    p.draw(&d, false);
                }
            }
            54 => {
                let to = [v(0), v(1)];
                let mut d = p.line(&[p.now.at, to], false);
                if p.path.is_some() {
                    d = d
                        .split_once('L')
                        .map(|l| format!("L{}", l.1))
                        .unwrap_or_default();
                }
                p.draw(&d, false);
                p.now.at = to;
            }
            33 => p.saved.push(p.now.clone()),
            34 => p.restore(v(0) as i32),
            35 | 36 => {
                let m = [f(0), f(1), f(2), f(3), f(4), f(5)];
                p.now.world = match (kind, if kind == 36 { r.le32(32)? } else { 4 }) {
                    (_, 1) => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                    (_, 4) => m,
                    (_, side) => {
                        let (a, b) = if side == 2 {
                            (m, p.now.world)
                        } else {
                            (p.now.world, m)
                        };
                        [
                            a[0] * b[0] + a[1] * b[2],
                            a[0] * b[1] + a[1] * b[3],
                            a[2] * b[0] + a[3] * b[2],
                            a[2] * b[1] + a[3] * b[3],
                            a[4] * b[0] + a[5] * b[2] + b[4],
                            a[4] * b[1] + a[5] * b[3] + b[5],
                        ]
                    }
                };
            }
            37 => {
                if pens_out.contains(&id) {
                    p.now.pen = Tool::Other;
                } else if matches!(p.tools.get(id), Some(Some(Tool::Other))) {
                    p.now.brush = Tool::Other;
                } else {
                    p.select(id);
                }
            }
            38 | 95 => {
                let (style, width, colour) = if kind == 38 {
                    (v(1), v(2), 24)
                } else {
                    (v(5), v(6), 40)
                };
                let style = style as i64 & 15;
                pens_out.remove(&id);
                if style == 5 {
                    pens_out.insert(id);
                }
                p.keep(
                    Tool::Pen {
                        colour: rgb(r.le32(colour)?),
                        width,
                        dashed: matches!(style, 1..=4),
                    },
                    Some(id),
                );
            }
            39 => {
                pens_out.remove(&id);
                let tool = if v(1) as i64 == 1 {
                    Tool::Other
                } else {
                    Tool::Brush(rgb(r.le32(16)?))
                };
                p.keep(tool, Some(id));
            }
            82 => {
                pens_out.remove(&id);
                let name: Vec<u16> = r
                    .part(40, 64)?
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .take_while(|&u| u != 0)
                    .collect();
                let tool = Tool::Font {
                    size: v(1),
                    angle: v(3) / 10.0,
                    bold: v(5) >= 600.0,
                    italic: r.u8(32)? != 0,
                    name: String::from_utf16_lossy(&name),
                };
                p.keep(tool, Some(id));
            }
            40 => {
                pens_out.remove(&id);
                if let Some(t) = p.tools.get_mut(id) {
                    *t = None;
                }
            }
            42 => p.ellipse([v(0), v(1), v(2), v(3)], 0.0, std::f64::consts::TAU, 1),
            43 | 44 => p.rectangle([v(0), v(1), v(2), v(3)]),
            45..=47 => {
                let kind = match kind {
                    45 => 0,
                    46 => 1,
                    _ => 2,
                };
                p.arc([v(0), v(1), v(2), v(3)], [v(4), v(5)], [v(6), v(7)], kind);
            }
            59 => p.path = Some(String::new()),
            61 => {
                if let Some(path) = &mut p.path {
                    path.push('Z');
                }
            }
            // Outlines are drawn once finished, by the next record.
            62..=64 => {
                if let Some(d) = p.path.take().filter(|d| d.starts_with('M')) {
                    let pen = p.now.pen.clone();
                    if kind == 62 {
                        p.now.pen = Tool::Other;
                    }
                    p.draw(&d, kind != 64);
                    p.now.pen = pen;
                }
            }
            67 | 68 => p.path = None,
            84 | 83 => {
                let (n, offset) = (r.le32(44)? as usize, r.le32(48)? as usize);
                let text = if kind == 84 {
                    let units: Vec<u16> = r
                        .part(offset, n.checked_mul(2)?)?
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .collect();
                    String::from_utf16_lossy(&units)
                } else {
                    r.part(offset, n)?
                        .iter()
                        .map(|&b| crate::documents::western(b))
                        .collect()
                };
                // Glyph numbers rather than letters cannot be read.
                if r.le32(52)? & 0x10 == 0 {
                    let steps = r.le32(72)? as usize;
                    let wide: f64 = (0..n).map(|i| long(r, steps.saturating_add(i * 4))).sum();
                    p.write(
                        [long(r, 36), long(r, 40)],
                        &text,
                        (n > 1 && steps > 0).then_some(wide),
                    );
                }
            }
            81 | 76 | 77 => {
                let (head, body) = if kind == 81 { (48, 56) } else { (84, 92) };
                let (Some(h), Some(b)) = (r.le32(head), r.le32(body)) else {
                    break;
                };
                let (hs, bs) = (r.le32(head + 4)? as usize, r.le32(body + 4)? as usize);
                if hs > 0 && bs > 0 {
                    let mut dib = r.part(h as usize, hs)?.to_vec();
                    dib.extend_from_slice(r.part(b as usize, bs)?);
                    let to = if kind == 81 {
                        [v(4), v(5), v(16), v(17)]
                    } else {
                        [v(4), v(5), v(6), v(7)]
                    };
                    p.picture(&dib, to);
                }
            }
            14 => break,
            _ => {}
        }
        at += size;
    }
    // The header gives the edges in pixels, both included.
    p.finish([
        bounds[0],
        bounds[1],
        bounds[2] - bounds[0] + 1.0,
        bounds[3] - bounds[1] + 1.0,
    ])
}
