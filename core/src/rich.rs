//! Documents as headings, paragraphs, lists and tables, for the apps to set in
//! type: Markdown, web pages, Word, OpenDocument and EPUB.
//!
//! Nothing a document points to is fetched, and nothing in it is run.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use quick_xml::events::{BytesStart, Event};

use crate::text::{entry, reference};

/// The most words shown, in bytes; text views slow to a crawl beyond it.
const SHOWN: usize = 1024 * 1024;
const MAX_FILE: u64 = 64 * 1024 * 1024;
const MAX_XML: u64 = 32 * 1024 * 1024;
const MAX_BLOCKS: usize = 20_000;
const MAX_TABLE_CELLS: usize = 20_000;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    pub link: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Span {
    pub text: String,
    pub style: Style,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Block {
    /// Level 1 to 6.
    Heading(u8, Vec<Span>),
    Paragraph(Vec<Span>),
    /// A line of a list: how deep, and its bullet or number. The marker is
    /// empty for a further paragraph of the same item.
    Item(u8, String, Vec<Span>),
    Quote(Vec<Span>),
    /// Preformatted text, line ends and all.
    Code(String),
    Rule,
    /// Rows of cells.
    Table(Vec<Vec<Vec<Span>>>),
}

#[derive(Debug, Default)]
pub struct Document {
    pub blocks: Vec<Block>,
}

/// `path` set out as a document, or `None` if it is not one that can be.
pub fn document(path: &Path) -> Option<Document> {
    let format = crate::format::of(path);
    let read = match format.as_str() {
        "md" | "markdown" | "mdown" | "mkd" => markdown_file,
        "html" | "htm" | "xhtml" => html_file,
        "docx" | "docm" | "dotx" | "dotm" => word,
        "odt" | "ott" => open_text,
        "epub" => book,
        _ => return None,
    };
    std::panic::catch_unwind(|| read(path))
        .ok()
        .flatten()
        .filter(|d| !d.blocks.is_empty())
}

// ---- Putting blocks together ----

enum Kind {
    Paragraph,
    Heading(u8),
    Item(u8, String),
    Quote,
}

struct Table {
    rows: Vec<Vec<Vec<Span>>>,
    cells: usize,
}

struct Builder {
    blocks: Vec<Block>,
    spans: Vec<Span>,
    kind: Kind,
    /// Inside how many tables; inner ones are run into the outer's cells.
    depth: usize,
    table: Table,
    bytes: usize,
    full: bool,
}

impl Builder {
    fn new() -> Builder {
        Builder {
            blocks: Vec::new(),
            spans: Vec::new(),
            kind: Kind::Paragraph,
            depth: 0,
            table: Table {
                rows: Vec::new(),
                cells: 0,
            },
            bytes: 0,
            full: false,
        }
    }

    fn text(&mut self, text: &str, style: Style) {
        if self.full || text.is_empty() {
            return;
        }
        let mut end = text.len().min(SHOWN - self.bytes);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        self.full = end < text.len();
        let text = &text[..end];
        self.bytes += text.len();
        match self.spans.last_mut() {
            Some(last) if last.style == style => last.text.push_str(text),
            _ => self.spans.push(Span {
                text: text.to_string(),
                style,
            }),
        }
    }

    /// Whether the words so far end in white space, or there are none.
    fn spaced(&self) -> bool {
        self.spans
            .last()
            .is_none_or(|s| s.text.ends_with([' ', '\n', '\t']))
    }

    fn push(&mut self, block: Block) {
        if self.blocks.len() < MAX_BLOCKS {
            self.blocks.push(block);
        } else {
            self.full = true;
        }
    }

    /// Ends the block being gathered.
    fn end(&mut self) {
        let mut spans = std::mem::take(&mut self.spans);
        if let Some(last) = spans.last_mut() {
            last.text.truncate(last.text.trim_end().len());
        }
        spans.retain(|s| !s.text.is_empty());
        if spans.is_empty() {
            return;
        }
        if self.depth > 0 {
            if let Some(cell) = self.table.rows.last_mut().and_then(|r| r.last_mut()) {
                if !cell.is_empty() {
                    cell.push(Span {
                        text: "\n".to_string(),
                        style: Style::default(),
                    });
                }
                cell.append(&mut spans);
                return;
            }
        }
        let block = match &mut self.kind {
            Kind::Paragraph => Block::Paragraph(spans),
            Kind::Heading(level) => Block::Heading(*level, spans),
            // Only the first paragraph of an item gets its marker.
            Kind::Item(depth, marker) => Block::Item(*depth, std::mem::take(marker), spans),
            Kind::Quote => Block::Quote(spans),
        };
        self.push(block);
    }

    /// Ends the block and starts one of `kind`.
    fn start(&mut self, kind: Kind) {
        self.end();
        self.kind = kind;
    }

    fn code(&mut self, text: &str) {
        self.end();
        let mut end = text.len().min(SHOWN - self.bytes);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        self.full |= end < text.len();
        self.bytes += end;
        let text = text[..end].trim_end_matches('\n');
        if text.is_empty() {
            return;
        }
        if self.depth > 0 {
            let style = Style {
                code: true,
                ..Style::default()
            };
            self.text(text, style);
        } else {
            self.push(Block::Code(text.to_string()));
        }
    }

    fn open_table(&mut self) {
        self.end();
        self.depth += 1;
    }

    fn row(&mut self) {
        self.end();
        if self.depth == 1 && !self.full {
            self.table.rows.push(Vec::new());
        }
    }

    fn cell(&mut self) {
        self.end();
        if self.depth != 1 || self.full {
            return;
        }
        if self.table.cells >= MAX_TABLE_CELLS {
            self.full = true;
            return;
        }
        if self.table.rows.is_empty() {
            self.table.rows.push(Vec::new());
        }
        if let Some(row) = self.table.rows.last_mut() {
            self.table.cells += 1;
            row.push(Vec::new());
        }
    }

    fn close_table(&mut self) {
        self.end();
        if self.depth == 0 {
            return;
        }
        self.depth -= 1;
        if self.depth == 0 {
            let mut rows = std::mem::take(&mut self.table.rows);
            rows.retain(|r| !r.is_empty());
            if !rows.is_empty() {
                self.push(Block::Table(rows));
            }
        }
    }

    fn finish(mut self) -> Document {
        self.end();
        while self.depth > 0 {
            self.close_table();
        }
        if self.full {
            self.blocks.push(Block::Paragraph(vec![Span {
                text: "… the rest is not shown.".to_string(),
                style: Style {
                    italic: true,
                    ..Style::default()
                },
            }]));
        }
        Document {
            blocks: self.blocks,
        }
    }
}

// ---- Markdown ----

/// The text of a file, and whether there was more of it.
fn words_of(path: &Path) -> Option<(String, bool)> {
    let file = File::open(path).ok()?;
    let info = file.metadata().ok()?;
    if !info.is_file() {
        return None;
    }
    let mut data = Vec::new();
    // Markup takes room too: more is read than will be shown.
    file.take(4 * SHOWN as u64).read_to_end(&mut data).ok()?;
    let cut = info.len() > data.len() as u64;
    if cut {
        let end = data.iter().rposition(|&b| b == b'\n' || b == b'>')?;
        data.truncate(end + 1);
    }
    Some((crate::text::plain(&data)?, cut))
}

fn markdown_file(path: &Path) -> Option<Document> {
    let (text, cut) = words_of(path)?;
    let mut b = Builder::new();
    markdown(&text, &mut b);
    b.full |= cut;
    Some(b.finish())
}

fn markdown(text: &str, b: &mut Builder) {
    use pulldown_cmark::{Event as E, HeadingLevel, Options, Parser, Tag, TagEnd};

    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    let mut style = Style::default();
    // The next number of each list open, or none for bullets.
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut quotes = 0;
    let mut code: Option<String> = None;
    let mut front = false;
    // Web page markup among the Markdown, gathered to be read as such.
    let mut markup = String::new();
    let depth = |lists: &[Option<u64>]| lists.len().saturating_sub(1).min(6) as u8;
    for event in Parser::new_ext(text, options) {
        if b.full {
            break;
        }
        match event {
            E::Start(Tag::Paragraph) => {
                if !lists.is_empty() {
                    // Another paragraph of the same item.
                    if !b.spans.is_empty() {
                        b.start(Kind::Item(depth(&lists), String::new()));
                    }
                } else if quotes > 0 {
                    b.start(Kind::Quote);
                } else {
                    b.start(Kind::Paragraph);
                }
            }
            E::Start(Tag::Heading { level, .. }) => {
                let level = match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                };
                b.start(Kind::Heading(level));
            }
            E::Start(Tag::BlockQuote(_)) => {
                quotes += 1;
                b.start(Kind::Quote);
            }
            E::End(TagEnd::BlockQuote(_)) => {
                quotes -= 1;
                b.start(Kind::Paragraph);
            }
            E::Start(Tag::List(first)) => {
                b.end();
                lists.push(first);
            }
            E::End(TagEnd::List(_)) => {
                b.end();
                lists.pop();
                b.start(Kind::Paragraph);
            }
            E::Start(Tag::Item) => {
                let marker = match lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}.", *n - 1)
                    }
                    _ => "•".to_string(),
                };
                b.start(Kind::Item(depth(&lists), marker));
            }
            E::TaskListMarker(done) => {
                if let Kind::Item(_, marker) = &mut b.kind {
                    *marker = if done { "☑" } else { "☐" }.to_string();
                }
            }
            E::Start(Tag::CodeBlock(_)) => code = Some(String::new()),
            E::End(TagEnd::CodeBlock) => {
                if let Some(code) = code.take() {
                    b.code(&code);
                }
            }
            E::Start(Tag::MetadataBlock(_)) => front = true,
            E::End(TagEnd::MetadataBlock(_)) => front = false,
            E::Start(Tag::Table(_)) => b.open_table(),
            E::End(TagEnd::Table) => b.close_table(),
            E::Start(Tag::TableHead) => {
                b.row();
                style.bold = true;
            }
            E::End(TagEnd::TableHead) => {
                b.end();
                style.bold = false;
            }
            E::Start(Tag::TableRow) => b.row(),
            E::Start(Tag::TableCell) => b.cell(),
            E::Start(Tag::Strong) => style.bold = true,
            E::End(TagEnd::Strong) => style.bold = false,
            E::Start(Tag::Emphasis) => style.italic = true,
            E::End(TagEnd::Emphasis) => style.italic = false,
            E::Start(Tag::Strikethrough) => style.strike = true,
            E::End(TagEnd::Strikethrough) => style.strike = false,
            E::Start(Tag::Link { .. }) => style.link = true,
            E::End(TagEnd::Link) => style.link = false,
            E::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item | TagEnd::TableCell) => {
                b.end()
            }
            E::Text(t) => match &mut code {
                _ if front => {}
                Some(code) => code.push_str(&t),
                None => b.text(&t, style),
            },
            E::Code(t) => b.text(
                &t,
                Style {
                    code: true,
                    ..style
                },
            ),
            E::SoftBreak => b.text(" ", style),
            E::HardBreak => b.text("\n", style),
            E::Rule => {
                b.end();
                b.push(Block::Rule);
            }
            E::FootnoteReference(name) => b.text(&format!("[{name}]"), style),
            E::Html(t) => markup.push_str(&t),
            E::End(TagEnd::HtmlBlock) => {
                b.end();
                html(&std::mem::take(&mut markup), b);
                b.start(Kind::Paragraph);
            }
            // Tags within a line mostly set type; only the break matters.
            E::InlineHtml(t) if t.to_ascii_lowercase().starts_with("<br") => {
                b.text("\n", style);
            }
            _ => {}
        }
    }
}

// ---- Web pages ----

fn html_file(path: &Path) -> Option<Document> {
    let (text, cut) = words_of(path)?;
    let mut b = Builder::new();
    html(&text, &mut b);
    b.full |= cut;
    Some(b.finish())
}

/// The character a name in `&…;` stands for.
fn named(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        return char::from_u32(code);
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "laquo" => '«',
        "raquo" => '»',
        "bull" => '•',
        "middot" => '·',
        "times" => '×',
        "divide" => '÷',
        "deg" => '°',
        "plusmn" => '±',
        "euro" => '€',
        "pound" => '£',
        "yen" => '¥',
        "cent" => '¢',
        "sect" => '§',
        "larr" => '←',
        "rarr" => '→',
        "uarr" => '↑',
        "darr" => '↓',
        _ => return None,
    })
}

fn decoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let found = rest
            .bytes()
            .take(12)
            .position(|b| b == b';')
            .and_then(|end| Some((named(&rest[1..end])?, end)));
        match found {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Where the tag starting at the front of `text` ends: past its `>`, which
/// may also appear inside quotes.
fn tag_end(text: &str) -> usize {
    let mut quote = None;
    for (i, b) in text.bytes().enumerate().skip(1) {
        match (quote, b) {
            (None, b'>') => return i + 1,
            // Only a quote that opens a value.
            (None, b'"' | b'\'') if text.as_bytes()[i - 1] == b'=' => quote = Some(b),
            (Some(q), _) if q == b => quote = None,
            _ => {}
        }
    }
    text.len()
}

/// The value of an attribute of a tag.
fn setting(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        let standing = lower[..at].ends_with(|c: char| c.is_ascii_whitespace());
        let Some(rest) = tag[from..].trim_start().strip_prefix('=') else {
            continue;
        };
        if !standing {
            continue;
        }
        let rest = rest.trim_start();
        let value = match rest.chars().next() {
            Some(q @ ('"' | '\'')) => rest[1..].split(q).next(),
            _ => rest.split(|c: char| c.is_whitespace() || c == '>').next(),
        };
        return value.map(decoded);
    }
    None
}

fn html(text: &str, b: &mut Builder) {
    let mut style = Style::default();
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut quotes = 0usize;
    let mut pre: Option<String> = None;
    let (mut bold, mut italic, mut code, mut strike, mut link) = (0u32, 0u32, 0u32, 0u32, 0u32);
    let mut rest = text;
    while !rest.is_empty() && !b.full {
        let at = rest.find('<').unwrap_or(rest.len());
        let (words, tail) = rest.split_at(at);
        let words = decoded(words);
        if let Some(pre) = &mut pre {
            pre.push_str(&words);
        } else {
            // Runs of white space are one space, and none at a block's start.
            let mut out = String::with_capacity(words.len());
            let mut space = b.spaced();
            for c in words.chars() {
                if c.is_ascii_whitespace() {
                    if !space {
                        out.push(' ');
                    }
                    space = true;
                } else {
                    out.push(c);
                    space = false;
                }
            }
            b.text(&out, style);
        }
        rest = tail;
        if rest.is_empty() {
            break;
        }
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.find("-->").map_or("", |i| &comment[i + 3..]);
            continue;
        }
        let closing = rest.starts_with("</");
        let after = &rest[if closing { 2 } else { 1 }..];
        // A lone "<" is only a character.
        if !after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '!' || c == '?') {
            match &mut pre {
                Some(pre) => pre.push('<'),
                None => b.text("<", style),
            }
            rest = &rest[1..];
            continue;
        }
        let end = tag_end(rest);
        let tag = &rest[..end];
        rest = &rest[end..];
        let name: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        // What these hold is not for reading.
        if !closing
            && matches!(
                name.as_str(),
                "script" | "style" | "title" | "template" | "svg" | "noscript" | "select"
            )
            && !tag.ends_with("/>")
        {
            let close = format!("</{name}");
            let found = rest
                .as_bytes()
                .windows(close.len())
                .position(|w| w.eq_ignore_ascii_case(close.as_bytes()));
            rest = match found {
                Some(i) => &rest[i + tag_end(&rest[i..])..],
                None => "",
            };
            continue;
        }
        let count = |n: &mut u32| {
            *n = if closing { n.saturating_sub(1) } else { *n + 1 };
            *n > 0
        };
        // Back to whatever surrounds the block just ended.
        let around = |quotes: usize| {
            if quotes > 0 {
                Kind::Quote
            } else {
                Kind::Paragraph
            }
        };
        match name.as_str() {
            "b" | "strong" => style.bold = count(&mut bold),
            "i" | "em" | "cite" => style.italic = count(&mut italic),
            "code" | "kbd" | "samp" | "tt" => style.code = count(&mut code),
            "s" | "del" | "strike" => style.strike = count(&mut strike),
            "a" => {
                if closing || setting(tag, "href").is_some() {
                    style.link = count(&mut link);
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = name.as_bytes()[1] - b'0';
                b.start(if closing {
                    around(quotes)
                } else {
                    Kind::Heading(level)
                });
            }
            "br" => match &mut pre {
                Some(pre) => pre.push('\n'),
                None => b.text("\n", style),
            },
            "hr" => {
                b.end();
                b.push(Block::Rule);
            }
            "img" => {
                if let Some(alt) = setting(tag, "alt").filter(|a| !a.trim().is_empty()) {
                    let italic = Style {
                        italic: true,
                        ..style
                    };
                    b.text(&format!("[{}]", alt.trim()), italic);
                }
            }
            "ul" | "ol" => {
                b.end();
                if closing {
                    lists.pop();
                    b.start(around(quotes));
                } else {
                    lists.push((name == "ol").then(|| {
                        setting(tag, "start")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(1)
                    }));
                }
            }
            "li" => {
                if closing {
                    b.end();
                } else {
                    let marker = match lists.last_mut() {
                        Some(Some(n)) => {
                            *n = n.saturating_add(1);
                            format!("{}.", *n - 1)
                        }
                        _ => "•".to_string(),
                    };
                    let depth = lists.len().saturating_sub(1).min(6) as u8;
                    b.start(Kind::Item(depth, marker));
                }
            }
            "blockquote" => {
                quotes = if closing {
                    quotes.saturating_sub(1)
                } else {
                    quotes + 1
                };
                b.start(around(quotes));
            }
            "pre" => {
                if closing {
                    if let Some(pre) = pre.take() {
                        // The line end after the tag is not part of it.
                        b.code(pre.strip_prefix('\n').unwrap_or(&pre));
                    }
                } else {
                    b.end();
                    pre = Some(String::new());
                }
            }
            "table" => {
                if closing {
                    b.close_table();
                    b.start(around(quotes));
                } else {
                    b.open_table();
                }
            }
            "tr" if !closing => b.row(),
            "td" | "th" => {
                if closing {
                    b.end();
                } else {
                    b.cell();
                }
                if name == "th" {
                    style.bold = count(&mut bold);
                }
            }
            "p" | "div" | "section" | "article" | "header" | "footer" | "nav" | "aside"
            | "main" | "figure" | "figcaption" | "dl" | "dt" | "dd" | "form" | "fieldset"
            | "address" | "details" | "summary" | "caption" | "body" => {
                // A paragraph inside an item or cell stays part of it.
                if matches!(b.kind, Kind::Item(..)) && !lists.is_empty() {
                    if !closing && !b.spaced() {
                        b.text("\n", style);
                    }
                } else {
                    b.start(around(quotes));
                }
            }
            _ => {}
        }
    }
    if let Some(pre) = pre {
        b.code(&pre);
    }
}

// ---- Word and OpenDocument ----

type Zip = zip::ZipArchive<BufReader<File>>;

fn open_zip(path: &Path) -> Option<Zip> {
    zip::ZipArchive::new(BufReader::new(File::open(path).ok()?)).ok()
}

fn value(e: &BytesStart, name: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == name)
        .map(|a| decoded(&String::from_utf8_lossy(&a.value)))
}

/// A switch is on unless it says it is not.
fn on(e: &BytesStart) -> bool {
    !matches!(
        value(e, b"val").as_deref(),
        Some("0" | "false" | "off" | "none")
    )
}

fn word(path: &Path) -> Option<Document> {
    let mut archive = open_zip(path)?;
    let xml = entry(&mut archive, "word/document.xml", MAX_XML).ok()?;
    let mut reader = quick_xml::Reader::from_reader(&xml[..]);
    let mut buffer = Vec::new();
    let mut b = Builder::new();
    let mut style = Style::default();
    // In paragraph settings, in run settings, in the words of a run.
    let (mut settings, mut run, mut words) = (false, false, false);
    let mut heading = None;
    let mut item = None;
    while !b.full {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"p" => {
                    b.end();
                    (heading, item) = (None, None);
                }
                b"pPr" => settings = true,
                b"r" => style = Style::default(),
                // The paragraph mark has settings of its own, which are not
                // the words'.
                b"rPr" => run = !settings,
                b"t" => words = true,
                b"tbl" => b.open_table(),
                b"tr" => b.row(),
                b"tc" => b.cell(),
                b"hyperlink" => b.text("", style),
                _ => {}
            },
            Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                b"pStyle" => {
                    let name = value(&e, b"val").unwrap_or_default();
                    heading = match name.as_str() {
                        "Title" => Some(1),
                        "Subtitle" => Some(3),
                        n => n
                            .strip_prefix("Heading")
                            .and_then(|l| l.parse::<u8>().ok())
                            .map(|l| l.clamp(1, 6)),
                    };
                    if name.starts_with("ListBullet") || name.starts_with("ListNumber") {
                        item.get_or_insert(0);
                    }
                }
                b"ilvl" if settings => {
                    let depth = value(&e, b"val").and_then(|v| v.parse::<u8>().ok());
                    item = Some(depth.unwrap_or(0).min(6));
                }
                b"numId" if settings => {
                    item.get_or_insert(0);
                }
                b"b" if run => style.bold = on(&e),
                b"i" if run => style.italic = on(&e),
                b"strike" if run => style.strike = on(&e),
                b"tab" if !settings => b.text("\t", style),
                b"br" | b"cr" => b.text("\n", style),
                _ => {}
            },
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"pPr" => {
                    settings = false;
                    b.kind = match (heading, item) {
                        (Some(level), _) => Kind::Heading(level),
                        (None, Some(depth)) => Kind::Item(depth, "•".to_string()),
                        _ => Kind::Paragraph,
                    };
                }
                b"rPr" => run = false,
                b"t" => words = false,
                b"p" => {
                    b.end();
                    b.kind = Kind::Paragraph;
                }
                b"tbl" => b.close_table(),
                _ => {}
            },
            Ok(Event::Text(t)) if words => b.text(&String::from_utf8_lossy(&t), style),
            Ok(Event::GeneralRef(r)) if words => {
                if let Some(c) = reference(&r) {
                    b.text(c.encode_utf8(&mut [0; 4]), style);
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buffer.clear();
    }
    Some(b.finish())
}

fn open_text(path: &Path) -> Option<Document> {
    let mut archive = open_zip(path)?;
    let xml = entry(&mut archive, "content.xml", MAX_XML).ok()?;
    let mut reader = quick_xml::Reader::from_reader(&xml[..]);
    let mut buffer = Vec::new();
    let mut b = Builder::new();
    // What each named character style does.
    let mut styles: HashMap<String, Style> = HashMap::new();
    let mut naming = None;
    let mut spans = vec![Style::default()];
    let mut inside = 0usize;
    let mut lists = 0usize;
    let mut marker = false;
    while !b.full {
        let event = reader.read_event_into(&mut buffer);
        let start = matches!(event, Ok(Event::Start(_)));
        match event {
            Ok(Event::Start(e) | Event::Empty(e)) => match e.name().as_ref() {
                b"style:style" => naming = value(&e, b"name"),
                b"style:text-properties" => {
                    if let Some(name) = &naming {
                        let is = |key: &[u8], want: &str| value(&e, key).as_deref() == Some(want);
                        let style = Style {
                            bold: is(b"font-weight", "bold"),
                            italic: is(b"font-style", "italic"),
                            strike: is(b"text-line-through-style", "solid"),
                            ..Style::default()
                        };
                        styles.insert(name.clone(), style);
                    }
                }
                b"text:h" | b"text:p" => {
                    let level = value(&e, b"outline-level")
                        .and_then(|l| l.parse::<u8>().ok())
                        .unwrap_or(1);
                    let kind = if e.name().as_ref() == b"text:h" {
                        Kind::Heading(level.clamp(1, 6))
                    } else if lists > 0 {
                        let depth = (lists - 1).min(6) as u8;
                        let dot = if std::mem::take(&mut marker) {
                            "•"
                        } else {
                            ""
                        };
                        Kind::Item(depth, dot.to_string())
                    } else {
                        Kind::Paragraph
                    };
                    b.start(kind);
                    if start {
                        inside += 1;
                    }
                }
                b"text:span" if start => {
                    let named = value(&e, b"style-name").and_then(|n| styles.get(&n).copied());
                    let around = spans.last().copied().unwrap_or_default();
                    spans.push(named.unwrap_or(around));
                }
                b"text:a" if start => {
                    let mut style = spans.last().copied().unwrap_or_default();
                    style.link = true;
                    spans.push(style);
                }
                b"text:list" if start => lists += 1,
                b"text:list-item" => marker = true,
                b"table:table" if start => b.open_table(),
                b"table:table-row" => b.row(),
                b"table:table-cell" => b.cell(),
                b"text:tab" => b.text("\t", Style::default()),
                b"text:line-break" => b.text("\n", Style::default()),
                b"text:s" => {
                    let n = value(&e, b"c").and_then(|c| c.parse::<usize>().ok());
                    b.text(&" ".repeat(n.unwrap_or(1).min(200)), Style::default());
                }
                _ => {}
            },
            Ok(Event::End(e)) => match e.name().as_ref() {
                b"style:style" => naming = None,
                b"text:h" | b"text:p" => {
                    b.end();
                    inside = inside.saturating_sub(1);
                }
                b"text:span" | b"text:a" => {
                    if spans.len() > 1 {
                        spans.pop();
                    }
                }
                b"text:list" => lists = lists.saturating_sub(1),
                b"table:table" => b.close_table(),
                _ => {}
            },
            Ok(Event::Text(t)) if inside > 0 => {
                let style = spans.last().copied().unwrap_or_default();
                b.text(&String::from_utf8_lossy(&t), style);
            }
            Ok(Event::GeneralRef(r)) if inside > 0 => {
                let style = spans.last().copied().unwrap_or_default();
                if let Some(c) = reference(&r) {
                    b.text(c.encode_utf8(&mut [0; 4]), style);
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buffer.clear();
    }
    Some(b.finish())
}

// ---- EPUB ----

fn book(path: &Path) -> Option<Document> {
    let mut archive = open_zip(path)?;
    let package = archive
        .file_names()
        .filter_map(Result::ok)
        .find(|n| n.ends_with(".opf"))?
        .into_owned();
    let folder = package
        .rfind('/')
        .map_or("", |i| &package[..=i])
        .to_string();
    let xml = entry(&mut archive, &package, MAX_XML).ok()?;
    // The chapters by name, then the order to read them in.
    let mut reader = quick_xml::Reader::from_reader(&xml[..]);
    let mut buffer = Vec::new();
    let mut files = HashMap::new();
    let mut order = Vec::new();
    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Start(e) | Event::Empty(e)) => match e.local_name().as_ref() {
                b"item" => {
                    if let (Some(id), Some(href)) = (value(&e, b"id"), value(&e, b"href")) {
                        files.insert(id, href.replace("%20", " "));
                    }
                }
                b"itemref" => order.extend(value(&e, b"idref")),
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buffer.clear();
    }
    let mut b = Builder::new();
    let mut read = 0;
    for file in order.iter().filter_map(|id| files.get(id)) {
        if b.full || read > MAX_FILE {
            break;
        }
        let Ok(page) = entry(&mut archive, &format!("{folder}{file}"), MAX_XML - 1) else {
            continue;
        };
        read += page.len() as u64;
        let before = b.blocks.len();
        if before > 0 {
            b.push(Block::Rule);
        }
        html(&String::from_utf8_lossy(&page), &mut b);
        b.end();
        b.kind = Kind::Paragraph;
        // A page with no words, such as a cover, earns no rule.
        if before > 0 && b.blocks.len() == before + 1 {
            b.blocks.pop();
        }
    }
    Some(b.finish())
}

// ---- RTF, for the text views of macOS and Windows ----

fn escape(text: &str, out: &mut String) {
    use std::fmt::Write;
    for c in text.chars() {
        match c {
            '\\' | '{' | '}' => out.extend(['\\', c]),
            '\n' => out.push_str("\\line "),
            '\t' => out.push_str("\\tab "),
            ' '..='~' => out.push(c),
            c if c.is_control() => {}
            c => {
                // Signed, in halves for what does not fit in one.
                for half in c.encode_utf16(&mut [0; 2]) {
                    let _ = write!(out, "\\u{}?", *half as i16);
                }
            }
        }
    }
}

fn spans(all: &[Span], size: u32, out: &mut String) {
    use std::fmt::Write;
    for span in all {
        let s = span.style;
        out.push('{');
        if s.bold {
            out.push_str("\\b");
        }
        if s.italic {
            out.push_str("\\i");
        }
        if s.strike {
            out.push_str("\\strike");
        }
        if s.code {
            let _ = write!(out, "\\f1\\fs{}", size * 9 / 10);
        }
        if s.link {
            out.push_str("\\cf2\\ul");
        }
        // A space ends the last control word; after none it would be printed.
        if s != Style::default() {
            out.push(' ');
        }
        escape(&span.text, out);
        out.push('}');
    }
}

impl Document {
    /// The document as RTF, in black or, for a `dark` window, in white.
    pub fn rtf(&self, dark: bool) -> String {
        use std::fmt::Write;
        // Half points.
        const BODY: u32 = 22;
        let mut out = String::from(
            "{\\rtf1\\ansi\\deff0\\uc1{\\fonttbl{\\f0\\fswiss\\fcharset0 Segoe UI;}{\\f1\\fmodern\\fprq1\\fcharset0 Consolas;}}",
        );
        out.push_str(if dark {
            "{\\colortbl;\\red236\\green236\\blue236;\\red120\\green180\\blue255;\\red170\\green170\\blue170;}"
        } else {
            "{\\colortbl;\\red26\\green26\\blue26;\\red0\\green90\\blue190;\\red100\\green100\\blue100;}"
        });
        out.push('\n');
        let paragraph = |out: &mut String, setup: &str, size: u32| {
            let _ = write!(out, "\\pard\\plain\\cf1\\f0\\fs{size}{setup} ");
        };
        for block in &self.blocks {
            match block {
                Block::Heading(level, all) => {
                    let size = [40, 32, 28, 24, 22, 22][usize::from(*level - 1).min(5)];
                    paragraph(&mut out, "\\sb240\\sa120\\keepn\\b", size);
                    spans(all, size, &mut out);
                    out.push_str("\\par\n");
                }
                Block::Paragraph(all) => {
                    paragraph(&mut out, "\\sa160", BODY);
                    spans(all, BODY, &mut out);
                    out.push_str("\\par\n");
                }
                Block::Item(depth, marker, all) => {
                    let indent = 360 * (u32::from(*depth) + 1);
                    let setup = format!("\\li{indent}\\fi-300\\tx{indent}\\sa60");
                    paragraph(&mut out, &setup, BODY);
                    escape(marker, &mut out);
                    out.push_str("\\tab ");
                    spans(all, BODY, &mut out);
                    out.push_str("\\par\n");
                }
                Block::Quote(all) => {
                    paragraph(&mut out, "\\li480\\sa160\\cf3\\i", BODY);
                    spans(all, BODY, &mut out);
                    out.push_str("\\par\n");
                }
                Block::Code(text) => {
                    paragraph(&mut out, "\\li240\\sa160\\f1", 19);
                    escape(text, &mut out);
                    out.push_str("\\par\n");
                }
                Block::Rule => {
                    paragraph(&mut out, "\\qc\\sb120\\sa200\\cf3", BODY);
                    escape("───────────────", &mut out);
                    out.push_str("\\par\n");
                }
                Block::Table(rows) => {
                    let columns = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
                    // In twentieths of a point, sharing the width of a page.
                    let width = (9000 / columns).max(900);
                    for row in rows {
                        out.push_str("\\trowd\\trgaph100");
                        for column in 1..=columns {
                            let _ = write!(
                                out,
                                "\\clbrdrt\\brdrs\\brdrw10\\brdrcf3\\clbrdrl\\brdrs\\brdrw10\\brdrcf3\
                                 \\clbrdrb\\brdrs\\brdrw10\\brdrcf3\\clbrdrr\\brdrs\\brdrw10\\brdrcf3\
                                 \\cellx{}",
                                width * column
                            );
                        }
                        out.push('\n');
                        for column in 0..columns {
                            paragraph(&mut out, "\\intbl", 20);
                            if let Some(cell) = row.get(column) {
                                spans(cell, 20, &mut out);
                            }
                            out.push_str("\\cell\n");
                        }
                        out.push_str("\\row\n");
                    }
                    paragraph(&mut out, "\\sa80", BODY);
                    out.push_str("\\par\n");
                }
            }
        }
        out.push('}');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(spans: &[Span]) -> String {
        spans.iter().map(|s| s.text.as_str()).collect()
    }

    fn read_markdown(text: &str) -> Vec<Block> {
        let mut b = Builder::new();
        markdown(text, &mut b);
        b.finish().blocks
    }

    fn read_html(text: &str) -> Vec<Block> {
        let mut b = Builder::new();
        html(text, &mut b);
        b.finish().blocks
    }

    /// One line to a block, to compare.
    fn outline(blocks: &[Block]) -> Vec<String> {
        blocks
            .iter()
            .map(|b| match b {
                Block::Heading(l, s) => format!("h{l} {}", words(s)),
                Block::Paragraph(s) => format!("p {}", words(s)),
                Block::Item(d, m, s) => format!("li{d} {m} {}", words(s)),
                Block::Quote(s) => format!("quote {}", words(s)),
                Block::Code(t) => format!("code {t}"),
                Block::Rule => "rule".to_string(),
                Block::Table(rows) => {
                    let rows: Vec<String> = rows
                        .iter()
                        .map(|r| r.iter().map(|c| words(c)).collect::<Vec<_>>().join("|"))
                        .collect();
                    format!("table {}", rows.join(" / "))
                }
            })
            .collect()
    }

    #[test]
    fn markdown_blocks() {
        let text = "# Title\n\nSome *words*\nhere.\n\n- one\n- two\n  1. inner\n\n> said\n\n\
                    ```\nx < 1\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---\n\nend\n";
        assert_eq!(
            outline(&read_markdown(text)),
            [
                "h1 Title",
                "p Some words here.",
                "li0 • one",
                "li0 • two",
                "li1 1. inner",
                "quote said",
                "code x < 1",
                "table a|b / 1|2",
                "rule",
                "p end"
            ]
        );
    }

    #[test]
    fn web_page_blocks() {
        let text = "<!DOCTYPE html><html><head><title>no</title><style>p{}</style></head><body>\
                    <h2>Hi &amp; bye</h2><p>a\n   <b>bold</b>  word, 1 < 2</p>\
                    <ol start=3><li><p>x</p></li><li>y</li></ol>\
                    <script>if (a<b) {}</script><pre>\n  kept\n  so</pre>\
                    <table><tr><th>k</th><td>v</td></tr></table></body></html>";
        let blocks = read_html(text);
        assert_eq!(
            outline(&blocks),
            [
                "h2 Hi & bye",
                "p a bold word, 1 < 2",
                "li0 3. x",
                "li0 4. y",
                "code   kept\n  so",
                "table k|v"
            ]
        );
        let Block::Paragraph(spans) = &blocks[1] else {
            panic!("not a paragraph");
        };
        assert!(spans[1].style.bold && !spans[2].style.bold);
    }

    #[test]
    fn damaged_markup_is_no_trouble() {
        for text in [
            "<a href='",
            "<<<<",
            "<!--",
            "</p></ul></table></td>",
            "&#99999999; &",
            "<p é=\"é",
            "<li é href = é>é",
        ] {
            read_html(text);
            read_markdown(text);
        }
    }

    #[test]
    fn rtf_is_balanced_and_ascii() {
        let doc = Document {
            blocks: read_markdown("# é {x}\n\n| a |\n|---|\n| \\\\ |\n"),
        };
        let rtf = doc.rtf(true);
        assert!(rtf.is_ascii() && rtf.starts_with("{\\rtf1") && rtf.ends_with('}'));
        assert!(rtf.contains("\\u233?") && rtf.contains("\\{x\\}"));
        // No control word, so no space to end one.
        assert!(rtf.contains("{\\u233? \\{x\\}}"));
    }
}
