//! Text, and the words of documents.

use std::fmt::Write;
use std::path::Path;

use super::{escape, whole, zipped, Output};

pub(super) fn is_document(format: &str) -> bool {
    matches!(
        format,
        "docx"
            | "docm"
            | "dotx"
            | "dotm"
            | "doc"
            | "odt"
            | "rtf"
            | "epub"
            | "html"
            | "htm"
            | "xhtml"
            | "pptx"
            | "pptm"
            | "ppsx"
            | "ppsm"
            | "potx"
            | "potm"
            | "ppt"
            | "odp"
            | "msg"
            | "eml"
            | "one"
            | "chm"
            | "xps"
            | "oxps"
            | "idml"
            | "vsdx"
            | "vsdm"
            | "mobi"
            | "azw"
            | "azw3"
            | "prc"
            | "fb2"
            | "wpd"
            | "wp"
            | "wp5"
            | "wp6"
            | "wps"
            | "pub"
    )
}

pub(super) fn convert(path: &Path, format: &str, id: &str, out: &mut Output) -> Result<(), String> {
    let title = path.file_stem().unwrap_or_default().to_string_lossy();
    let title = escape(&title);
    let plain = !is_document(format);
    let text = if matches!(format, "html" | "htm" | "xhtml") {
        // Shown as its source, but it is the words that are wanted.
        let data = whole(path, 64 << 20)?;
        let source = crate::text::plain(&data).ok_or("the file is not text")?;
        crate::documents::html(&source)
    } else {
        crate::text::whole(path)?
    };
    let text = text.replace("\r\n", "\n");
    if id == "html" {
        let body = if matches!(format, "md" | "markdown") {
            marked(&text)
        } else if plain {
            // Code and logs count on their spaces.
            format!("<pre>{}</pre>", escape(&text))
        } else {
            let lines = text.lines().filter(|l| !l.trim().is_empty());
            lines.fold(String::new(), |mut out, l| {
                let _ = writeln!(out, "<p>{}</p>", escape(l));
                out
            })
        };
        return out.write("", page(&title, &body, false).as_bytes());
    }
    match id {
        "txt" => out.write("", text.as_bytes()),
        "rtf" => out.write("", rtf(&text).as_bytes()),
        "docx" => out.write("", &docx(&text)?),
        "odt" => {
            let mut body = String::new();
            for line in text.lines() {
                let _ = write!(body, "<text:p>{}</text:p>", spaced(line));
            }
            out.write("", &open_document("text", &body)?)
        }
        "epub" => {
            let body = match format {
                "md" | "markdown" => marked(&text),
                _ => text.lines().fold(String::new(), |mut out, l| {
                    let l = if l.trim().is_empty() { "\u{a0}" } else { l };
                    let _ = writeln!(out, "<p>{}</p>", escape(l));
                    out
                }),
            };
            out.write("", &epub(&title, &body)?)
        }
        _ => Err("this file cannot be saved in that format".to_string()),
    }
}

/// Markdown as HTML. Any HTML in it is shown rather than used, so that what
/// comes out is always well formed and runs nothing.
fn marked(text: &str) -> String {
    use pulldown_cmark::{html, Event, Options, Parser};

    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_FOOTNOTES;
    let events = Parser::new_ext(text, options).map(|e| match e {
        Event::Html(t) | Event::InlineHtml(t) => Event::Text(t),
        e => e,
    });
    let mut out = String::new();
    html::push_html(&mut out, events);
    out
}

fn page(title: &str, body: &str, xml: bool) -> String {
    let (start, end) = if xml {
        (
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n\
             <html xmlns=\"http://www.w3.org/1999/xhtml\">",
            "/",
        )
    } else {
        ("<!DOCTYPE html>\n<html>", "")
    };
    format!("{start}<head><meta charset=\"utf-8\"{end}><title>{title}</title></head><body>\n{body}\n</body></html>\n")
}

fn rtf(text: &str) -> String {
    let mut out = String::from("{\\rtf1\\ansi\\deff0{\\fonttbl{\\f0 Calibri;}}\\f0\\fs22\\uc1\n");
    for c in text.chars() {
        match c {
            '\\' | '{' | '}' => out.extend(['\\', c]),
            '\n' => out.push_str("\\par\n"),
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
    out.push('}');
    out
}

fn docx(text: &str) -> Result<Vec<u8>, String> {
    const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
    let mut body = format!(
        "{HEAD}<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>"
    );
    for line in text.lines() {
        body.push_str("<w:p><w:r>");
        for (i, part) in line.split('\t').enumerate() {
            if i > 0 {
                body.push_str("<w:tab/>");
            }
            let _ = write!(body, "<w:t xml:space=\"preserve\">{}</w:t>", escape(part));
        }
        body.push_str("</w:r></w:p>");
    }
    body.push_str("<w:sectPr/></w:body></w:document>");
    zipped(&[
        (
            "[Content_Types].xml",
            format!(
                "{HEAD}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
                 <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
                 <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
                 <Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>"
            )
            .as_bytes(),
        ),
        (
            "_rels/.rels",
            format!(
                "{HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
                 <Relationship Id=\"r1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>"
            )
            .as_bytes(),
        ),
        ("word/document.xml", body.as_bytes()),
    ])
}

/// OpenDocument runs spaces together unless told how many there are.
fn spaced(line: &str) -> String {
    let mut out = String::new();
    let mut blanks = 0;
    let flush = |out: &mut String, blanks: &mut usize| {
        if *blanks == 1 && !out.is_empty() {
            out.push(' ');
        } else if *blanks > 0 {
            let _ = write!(out, "<text:s text:c=\"{blanks}\"/>");
        }
        *blanks = 0;
    };
    for c in line.chars() {
        if c == ' ' {
            blanks += 1;
            continue;
        }
        flush(&mut out, &mut blanks);
        match c {
            '\t' => out.push_str("<text:tab/>"),
            c => out.push_str(&escape(c.encode_utf8(&mut [0; 4]))),
        }
    }
    flush(&mut out, &mut blanks);
    out
}

/// An OpenDocument file of the given kind around `body`.
pub(super) fn open_document(kind: &str, body: &str) -> Result<Vec<u8>, String> {
    const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
    const NS: &str = "urn:oasis:names:tc:opendocument:xmlns";
    let mime = format!("application/vnd.oasis.opendocument.{kind}");
    zipped(&[
        ("mimetype", mime.as_bytes()),
        (
            "META-INF/manifest.xml",
            format!(
                "{HEAD}<manifest:manifest xmlns:manifest=\"{NS}:manifest:1.0\" manifest:version=\"1.2\">\
                 <manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"{mime}\"/>\
                 <manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/>\
                 </manifest:manifest>"
            )
            .as_bytes(),
        ),
        (
            "content.xml",
            format!(
                "{HEAD}<office:document-content xmlns:office=\"{NS}:office:1.0\" \
                 xmlns:text=\"{NS}:text:1.0\" xmlns:table=\"{NS}:table:1.0\" office:version=\"1.2\">\
                 <office:body><office:{kind}>{body}</office:{kind}></office:body></office:document-content>"
            )
            .as_bytes(),
        ),
    ])
}

fn epub(title: &str, body: &str) -> Result<Vec<u8>, String> {
    use sha2::{Digest, Sha256};

    // Readers tell books apart by this.
    let hash = Sha256::digest(body.as_bytes());
    let name: String = hash.iter().take(16).map(|b| format!("{b:02x}")).collect();
    let nav = "<nav xmlns:epub=\"http://www.idpf.org/2007/ops\" epub:type=\"toc\"><ol><li>\
               <a href=\"text.xhtml\">Start</a></li></ol></nav>";
    zipped(&[
        ("mimetype", b"application/epub+zip"),
        (
            "META-INF/container.xml",
            br#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
        ),
        (
            "book.opf",
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">periscope-{name}</dc:identifier><dc:title>{title}</dc:title><dc:language>und</dc:language><meta property="dcterms:modified">2000-01-01T00:00:00Z</meta></metadata><manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="text" href="text.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="text"/></spine></package>"#
            )
            .as_bytes(),
        ),
        ("nav.xhtml", page(title, nav, true).as_bytes()),
        ("text.xhtml", page(title, body, true).as_bytes()),
    ])
}
