//! Just enough of an XML tree to know which bytes to replace. Nothing is ever
//! written out from the tree: what is not spliced stays exactly as it was.

use std::ops::Range;

use quick_xml::events::Event;

pub struct El {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    /// The `<` of the start tag, the end of it, the `<` of the end tag, and
    /// the end of that. The last three are equal for `<a/>`.
    pub start: usize,
    pub inner: usize,
    pub close: usize,
    pub end: usize,
    pub kids: Vec<Node>,
}

pub enum Node {
    El(El),
    Text { at: Range<usize>, text: String },
}

impl El {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn local(&self) -> &str {
        self.name.rsplit(':').next().unwrap_or_default()
    }

    /// `x:` of `x:sheet`, or nothing.
    pub fn prefix(&self) -> &str {
        &self.name[..self.name.len() - self.local().len()]
    }

    pub fn is_empty(&self) -> bool {
        self.inner == self.end
    }

    pub fn elements(&self) -> impl Iterator<Item = &El> {
        self.kids.iter().filter_map(|k| match k {
            Node::El(e) => Some(e),
            Node::Text { .. } => None,
        })
    }

    pub fn child(&self, local: &str) -> Option<&El> {
        self.elements().find(|e| e.local() == local)
    }

    /// All the words under this element.
    pub fn words(&self, out: &mut String) {
        for kid in &self.kids {
            match kid {
                Node::El(e) => e.words(out),
                Node::Text { text, .. } => out.push_str(text),
            }
        }
    }

    /// Every element under this one with this local name.
    pub fn find<'a>(&'a self, local: &str, out: &mut Vec<&'a El>) {
        for e in self.elements() {
            if e.local() == local {
                out.push(e);
            }
            e.find(local, out);
        }
    }
}

const DEEPEST: usize = 200;

/// The root element, or why this cannot be edited.
pub fn parse(xml: &[u8]) -> Result<El, String> {
    let bad = || "Its contents are not laid out in a way Periscope can change safely.".to_string();
    let text = std::str::from_utf8(xml).map_err(|_| bad())?;
    let mut reader = quick_xml::Reader::from_str(text);
    // The reader passes over a byte order mark without counting it.
    let skipped = if text.starts_with('\u{feff}') { 3 } else { 0 };
    let mut open: Vec<El> = vec![El {
        name: String::new(),
        attrs: Vec::new(),
        start: 0,
        inner: 0,
        close: xml.len(),
        end: xml.len(),
        kids: Vec::new(),
    }];
    let mut at = skipped;
    loop {
        let event = reader.read_event().map_err(|_| bad())?;
        let end = reader.buffer_position() as usize + skipped;
        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let mut attrs = Vec::new();
                for a in e.attributes() {
                    let a = a.map_err(|_| bad())?;
                    let value = std::str::from_utf8(&a.value).map_err(|_| bad())?;
                    let value = quick_xml::escape::unescape(value).map_err(|_| bad())?;
                    attrs.push((
                        String::from_utf8_lossy(a.key.as_ref()).into_owned(),
                        value.into_owned(),
                    ));
                }
                let el = El {
                    name: String::from_utf8_lossy(e.name().as_ref()).into_owned(),
                    attrs,
                    start: at,
                    inner: end,
                    close: end,
                    end,
                    kids: Vec::new(),
                };
                if matches!(event, Event::Start(_)) {
                    if open.len() > DEEPEST {
                        return Err(bad());
                    }
                    open.push(el);
                } else {
                    open.last_mut().ok_or_else(bad)?.kids.push(Node::El(el));
                }
            }
            Event::End(_) => {
                let mut el = open.pop().ok_or_else(bad)?;
                el.close = at;
                el.end = end;
                open.last_mut().ok_or_else(bad)?.kids.push(Node::El(el));
            }
            Event::Text(ref t) => push(&mut open, at..end, &String::from_utf8_lossy(t)),
            Event::CData(ref t) => push(&mut open, at..end, &String::from_utf8_lossy(t)),
            Event::GeneralRef(ref r) => {
                let c = crate::text::reference(r).ok_or_else(bad)?;
                push(&mut open, at..end, c.encode_utf8(&mut [0; 4]));
            }
            Event::Eof => break,
            _ => {}
        }
        at = end;
    }
    if open.len() != 1 {
        return Err(bad());
    }
    let document = open.pop().ok_or_else(bad)?;
    document
        .kids
        .into_iter()
        .find_map(|k| match k {
            Node::El(e) => Some(e),
            Node::Text { .. } => None,
        })
        .ok_or_else(bad)
}

/// Words and the references among them are one run of text.
fn push(open: &mut [El], at: Range<usize>, more: &str) {
    let Some(parent) = open.last_mut() else {
        return;
    };
    match parent.kids.last_mut() {
        Some(Node::Text { at: had, text }) if had.end == at.start => {
            had.end = at.end;
            text.push_str(more);
        }
        _ => parent.kids.push(Node::Text {
            at,
            text: more.to_string(),
        }),
    }
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\r' => out.push_str("&#13;"),
            c => out.push(c),
        }
    }
    out
}

/// The start tag of `e` again, without the attributes `drop` picks out, and
/// without its `>`.
pub fn tag(e: &El, drop: impl Fn(&str) -> bool) -> String {
    let mut out = format!("<{}", e.name);
    for (name, value) in e.attrs.iter().filter(|(n, _)| !drop(n)) {
        out.push_str(&format!(" {name}=\"{}\"", escape(value)));
    }
    out
}

/// `from` with each range replaced. Ranges must not overlap.
pub fn splice(from: &[u8], mut changes: Vec<(Range<usize>, String)>) -> Vec<u8> {
    changes.sort_by_key(|(r, _)| (r.start, r.end));
    let mut out = Vec::with_capacity(from.len());
    let mut at = 0;
    for (range, with) in changes {
        out.extend_from_slice(&from[at..range.start]);
        out.extend_from_slice(with.as_bytes());
        at = range.end;
    }
    out.extend_from_slice(&from[at..]);
    out
}
