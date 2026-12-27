//! The paragraphs of Word and OpenDocument text. Only words are ever replaced:
//! runs, styles, pictures, notes and bookmarks stay where they are.

use std::ops::Range;

use super::xml::{escape, splice, El, Node};

pub struct Paragraph {
    pub text: String,
    /// 0 for body text, else the heading level.
    pub heading: u8,
    /// Why it cannot be changed.
    pub locked: Option<String>,
    pieces: Vec<Piece>,
    /// The whole element, for a paragraph that has no words yet.
    at: Range<usize>,
    inner_end: usize,
    empty_tag: String,
}

struct Piece {
    /// The bytes to replace: of the words for a run of text, of the whole
    /// element for a tab or a break.
    at: Range<usize>,
    /// The bytes of the element holding the words, for Word.
    holder: Range<usize>,
    text: String,
    kind: Kind,
}

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Words,
    Element,
}

#[derive(Clone, Copy)]
pub enum Flavour {
    Word,
    Open,
}

/// Fields that run across paragraphs, such as a table of contents.
#[derive(Default)]
struct State {
    fields: usize,
}

pub fn paragraphs(root: &El, flavour: Flavour) -> Vec<Paragraph> {
    let mut out = Vec::new();
    walk(root, flavour, &mut State::default(), None, &mut out);
    out
}

fn walk(
    e: &El,
    flavour: Flavour,
    state: &mut State,
    locked: Option<&str>,
    out: &mut Vec<Paragraph>,
) {
    for child in e.elements() {
        match (flavour, child.name.as_str()) {
            (Flavour::Word, "w:p") => {
                let mut p = blank(child, locked);
                p.heading = word_heading(child);
                let held = state.fields > 0;
                word_runs(child, state, &mut p);
                if held || state.fields > 0 {
                    p.lock("It is part of a field that Word fills in.");
                }
                out.push(p.done());
            }
            (Flavour::Open, "text:p" | "text:h") => {
                let mut p = blank(child, locked);
                if child.name == "text:h" {
                    let level = child.attr("text:outline-level");
                    p.heading = level.and_then(|l| l.parse().ok()).unwrap_or(1).clamp(1, 6);
                }
                open_runs(child, &mut p);
                out.push(p.done());
            }
            // Deleted words kept for the record, and copies for old programs.
            (_, "text:tracked-changes" | "mc:Fallback") => {}
            (_, "w:sdt") => {
                let bound = child
                    .child("sdtPr")
                    .is_some_and(|p| p.child("dataBinding").is_some());
                let why = bound.then_some("It is filled in from data stored in the document.");
                walk(child, flavour, state, why.or(locked), out);
            }
            (_, "text:section") if child.attr("text:protected") == Some("true") => {
                walk(
                    child,
                    flavour,
                    state,
                    Some("This section is protected."),
                    out,
                );
            }
            _ => walk(child, flavour, state, locked, out),
        }
    }
}

fn blank(e: &El, locked: Option<&str>) -> Paragraph {
    let mut empty_tag = super::xml::tag(e, |_| false);
    empty_tag.push('>');
    Paragraph {
        text: String::new(),
        heading: 0,
        locked: locked.map(str::to_string),
        pieces: Vec::new(),
        at: e.start..e.end,
        inner_end: e.close,
        empty_tag,
    }
}

impl Paragraph {
    fn lock(&mut self, why: &str) {
        self.locked.get_or_insert_with(|| why.to_string());
    }

    fn done(mut self) -> Paragraph {
        self.text = self.pieces.iter().map(|p| p.text.as_str()).collect();
        self
    }
}

fn word_heading(p: &El) -> u8 {
    let style = p
        .child("pPr")
        .and_then(|p| p.child("pStyle"))
        .and_then(|s| s.attr("w:val"))
        .unwrap_or_default();
    match style {
        "Title" => 1,
        "Subtitle" => 3,
        s => s
            .strip_prefix("Heading")
            .and_then(|l| l.parse::<u8>().ok())
            .map_or(0, |l| l.clamp(1, 6)),
    }
}

fn word_runs(e: &El, state: &mut State, p: &mut Paragraph) {
    for child in e.elements() {
        let whole = child.start..child.end;
        let element = |text: &str| Piece {
            at: whole.clone(),
            holder: whole.clone(),
            text: text.to_string(),
            kind: Kind::Element,
        };
        match child.name.as_str() {
            "w:pPr" | "w:rPr" => {}
            "w:t" => {
                let mut text = String::new();
                child.words(&mut text);
                p.pieces.push(Piece {
                    at: child.inner..child.close,
                    holder: child.start..child.end,
                    text,
                    kind: Kind::Words,
                });
            }
            "w:tab" => p.pieces.push(element("\t")),
            // Page and column breaks are not words, and stay put.
            "w:br" if child.attr("w:type").is_none_or(|t| t == "textWrapping") => {
                p.pieces.push(element("\n"));
            }
            "w:cr" => p.pieces.push(element("\n")),
            "w:fldChar" => match child.attr("w:fldCharType") {
                Some("begin") => {
                    state.fields += 1;
                    p.lock("It has a field that Word fills in.");
                }
                Some("end") => {
                    state.fields = state.fields.saturating_sub(1);
                    p.lock("It has a field that Word fills in.");
                }
                _ => {}
            },
            "w:instrText" | "w:fldSimple" => p.lock("It has a field that Word fills in."),
            "w:ins" | "w:del" | "w:moveFrom" | "w:moveTo" => {
                p.lock("It has tracked changes. Accept or reject them in Word first.");
                word_runs(child, state, p);
            }
            // Pictures, shapes and text boxes are left entirely alone.
            "w:drawing" | "w:pict" | "w:object" | "mc:AlternateContent" => {}
            _ => word_runs(child, state, p),
        }
    }
}

fn open_runs(e: &El, p: &mut Paragraph) {
    for kid in &e.kids {
        match kid {
            Node::Text { at, text } => p.pieces.push(Piece {
                at: at.clone(),
                holder: at.clone(),
                text: text.clone(),
                kind: Kind::Words,
            }),
            Node::El(child) => {
                let whole = child.start..child.end;
                let text = match child.name.as_str() {
                    "text:s" => {
                        let n = child.attr("text:c").and_then(|c| c.parse().ok());
                        " ".repeat(n.unwrap_or(1usize).min(1000))
                    }
                    "text:tab" => "\t".to_string(),
                    "text:line-break" => "\n".to_string(),
                    "text:span" | "text:a" | "text:meta" | "text:ruby" | "text:ruby-base" => {
                        open_runs(child, p);
                        continue;
                    }
                    n if n.starts_with("text:change") => {
                        p.lock("It has tracked changes. Accept or reject them first.");
                        continue;
                    }
                    // Notes, frames and fields keep what they have.
                    _ => continue,
                };
                p.pieces.push(Piece {
                    at: whole.clone(),
                    holder: whole,
                    text,
                    kind: Kind::Element,
                });
            }
        }
    }
}

/// What one OpenDocument paragraph says.
pub fn paragraph_text(e: &El) -> String {
    let mut p = blank(e, None);
    open_runs(e, &mut p);
    p.done().text
}

/// Words as they are written inside a `w:t`, closing and reopening it around
/// tabs and breaks.
fn word_inside(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\t' => out.push_str("</w:t><w:tab/><w:t xml:space=\"preserve\">"),
            '\n' => out.push_str("</w:t><w:br/><w:t xml:space=\"preserve\">"),
            c => out.push_str(&escape(c.encode_utf8(&mut [0; 4]))),
        }
    }
    out
}

/// OpenDocument folds spaces together, so all but lone ones between words are
/// written as elements.
pub fn open_words(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '\t' => out.push_str("<text:tab/>"),
            '\n' => out.push_str("<text:line-break/>"),
            ' ' => {
                let lone = i > 0
                    && i + 1 < chars.len()
                    && !chars[i - 1].is_whitespace()
                    && !chars[i + 1].is_whitespace();
                out.push_str(if lone { " " } else { "<text:s/>" });
            }
            c => out.push_str(&escape(c.encode_utf8(&mut [0; 4]))),
        }
    }
    out
}

/// The changes to the XML that make `p` read as `new`.
fn changes(p: &Paragraph, new: &str, flavour: Flavour, out: &mut Vec<(Range<usize>, String)>) {
    let old: Vec<char> = p.text.chars().collect();
    let new: Vec<char> = new.chars().collect();
    if old == new {
        return;
    }
    let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let end = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let old_end = old.len() - end;
    let inserted: String = new[start..new.len() - end].iter().collect();

    if p.pieces.is_empty() {
        let run = match flavour {
            Flavour::Word => format!(
                "<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>",
                word_inside(&inserted)
            ),
            Flavour::Open => open_words(&inserted),
        };
        if p.inner_end == p.at.end {
            // `<w:p/>`
            let name = p.empty_tag[1..].split([' ', '>']).next().unwrap_or("w:p");
            out.push((p.at.clone(), format!("{}{run}</{name}>", p.empty_tag)));
        } else {
            out.push((p.inner_end..p.inner_end, run));
        }
        return;
    }

    // The new words go where the change begins: in the piece holding the first
    // character replaced, or else the one the insertion follows.
    let mut home = None;
    let mut at = 0;
    for (i, piece) in p.pieces.iter().enumerate() {
        let length = piece.text.chars().count();
        if start < old_end && at <= start && start < at + length {
            home = Some(i);
            break;
        }
        if start == old_end && at <= start && start <= at + length {
            home = Some(i);
            // At a joint, words are preferred to a tab or break.
            if piece.kind == Kind::Words {
                break;
            }
        }
        at += length;
    }
    let home = home.unwrap_or(p.pieces.len() - 1);

    let mut at = 0;
    for (i, piece) in p.pieces.iter().enumerate() {
        let text: Vec<char> = piece.text.chars().collect();
        let range = at..at + text.len();
        at = range.end;
        let cut = start.max(range.start)..old_end.min(range.end);
        if cut.is_empty() && i != home {
            continue;
        }
        let keep_to = start.clamp(range.start, range.end) - range.start;
        let keep_from = old_end.clamp(range.start, range.end) - range.start;
        let mut now: String = text[..keep_to].iter().collect();
        if i == home {
            now.push_str(&inserted);
        }
        now.extend(&text[keep_from..]);
        let with = match (flavour, piece.kind) {
            (Flavour::Word, Kind::Words) => {
                // The element is rewritten so that its spaces are kept.
                out.push((
                    piece.holder.clone(),
                    format!("<w:t xml:space=\"preserve\">{}</w:t>", word_inside(&now)),
                ));
                continue;
            }
            (Flavour::Word, Kind::Element) if now.is_empty() => String::new(),
            (Flavour::Word, Kind::Element) => {
                format!("<w:t xml:space=\"preserve\">{}</w:t>", word_inside(&now))
            }
            (Flavour::Open, _) => open_words(&now),
        };
        out.push((piece.at.clone(), with));
    }
}

/// `xml` with each paragraph of `edits` reading as given.
pub fn apply<'a>(
    xml: &[u8],
    all: &[Paragraph],
    flavour: Flavour,
    edits: impl Iterator<Item = (usize, &'a str)>,
) -> Vec<u8> {
    let mut out = Vec::new();
    for (i, new) in edits {
        if let Some(p) = all.get(i) {
            changes(p, new, flavour, &mut out);
        }
    }
    splice(xml, out)
}
