//! Text files and tables of separated values: only what was changed is
//! written differently, in the file's own encoding and line endings.

use std::ops::Range;

#[derive(Clone, Copy, PartialEq)]
pub enum Encoding {
    Utf8 { mark: bool },
    Utf16 { big: bool },
    Western,
}

/// What Windows-1252 has where Unicode has control characters.
const WESTERN: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

pub fn decode(data: &[u8]) -> Result<(String, Encoding), String> {
    let binary = || "This is not a text file.".to_string();
    let utf16 = |big: bool| {
        if !data.len().is_multiple_of(2) {
            return Err(binary());
        }
        let units = data[2..].chunks_exact(2).map(|c| {
            let c = [c[0], c[1]];
            if big {
                u16::from_be_bytes(c)
            } else {
                u16::from_le_bytes(c)
            }
        });
        let text: Result<String, _> = char::decode_utf16(units).collect();
        Ok((text.map_err(|_| binary())?, Encoding::Utf16 { big }))
    };
    if data.starts_with(&[0xff, 0xfe]) {
        return utf16(false);
    }
    if data.starts_with(&[0xfe, 0xff]) {
        return utf16(true);
    }
    if data
        .iter()
        .any(|&b| b < 32 && !matches!(b, 9 | 10 | 12 | 13 | 27))
    {
        return Err(binary());
    }
    let mark = data.starts_with(&[0xef, 0xbb, 0xbf]);
    let body = &data[if mark { 3 } else { 0 }..];
    match std::str::from_utf8(body) {
        Ok(text) => Ok((text.to_string(), Encoding::Utf8 { mark })),
        Err(_) if !mark => {
            let text = data
                .iter()
                .map(|&b| match b {
                    0x80..=0x9f => WESTERN[usize::from(b - 0x80)],
                    b => char::from(b),
                })
                .collect();
            Ok((text, Encoding::Western))
        }
        Err(_) => Err(binary()),
    }
}

pub fn encode(text: &str, encoding: Encoding) -> Result<Vec<u8>, String> {
    Ok(match encoding {
        Encoding::Utf8 { mark } => {
            let mut out = if mark {
                vec![0xef, 0xbb, 0xbf]
            } else {
                Vec::new()
            };
            out.extend_from_slice(text.as_bytes());
            out
        }
        Encoding::Utf16 { big } => {
            let bytes = |u: u16| {
                if big {
                    u.to_be_bytes()
                } else {
                    u.to_le_bytes()
                }
            };
            std::iter::once(0xfeff)
                .chain(text.encode_utf16())
                .flat_map(bytes)
                .collect()
        }
        Encoding::Western => text
            .chars()
            .map(|c| match WESTERN.iter().position(|&w| w == c) {
                Some(i) => Ok(0x80 + i as u8),
                None => u8::try_from(u32::from(c))
                    .ok()
                    .filter(|b| !(0x80..=0x9f).contains(b))
                    .ok_or_else(|| {
                        format!("This file is in an old Western encoding, which has no “{c}”.")
                    }),
            })
            .collect::<Result<_, _>>()?,
    })
}

/// Line endings as `\n`, which is what text boxes are given.
pub fn normal(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// `original` changed to read as `edited`: the stretch that differs is
/// replaced and the rest, line endings and all, is left alone.
pub fn merge(original: &str, edited: &str) -> String {
    let edited = normal(edited);
    let before = normal(original);
    if before == edited {
        return original.to_string();
    }
    let ending = if original.contains("\r\n") {
        "\r\n"
    } else if original.contains('\r') && !original.contains('\n') {
        "\r"
    } else {
        "\n"
    };
    let same_start: usize = before
        .chars()
        .zip(edited.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let same_end: usize = before[same_start..]
        .chars()
        .rev()
        .zip(edited[same_start..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    // Where a place in the normalised text is in the original.
    let place = |at: usize| {
        let (mut i, mut n) = (0, 0);
        let bytes = original.as_bytes();
        while n < at {
            i += if bytes[i..].starts_with(b"\r\n") {
                2
            } else {
                1
            };
            n += 1;
        }
        i
    };
    let mut out = original[..place(same_start)].to_string();
    out.push_str(&edited[same_start..edited.len() - same_end].replace('\n', ending));
    out.push_str(&original[place(before.len() - same_end)..]);
    out
}

pub struct Field {
    /// The bytes of the field as written, quotes and all.
    pub at: Range<usize>,
    pub value: String,
    pub quoted: bool,
}

pub struct Delimited {
    pub separator: char,
    pub rows: Vec<Vec<Field>>,
    /// Where each row's line ending starts.
    pub ends: Vec<usize>,
}

/// Read the way the grid reads it (`split_with`), keeping where each field is.
pub fn fields(text: &str, tabs: bool) -> Delimited {
    let first = text.lines().next().unwrap_or_default();
    let separator = if tabs {
        '\t'
    } else {
        let count = |c: char| first.matches(c).count();
        [',', ';', '\t', '|']
            .into_iter()
            .rev()
            .max_by_key(|c| count(*c))
            .unwrap_or(',')
    };
    let (mut rows, mut ends) = (Vec::new(), Vec::new());
    let mut row = Vec::new();
    let mut value = String::new();
    let (mut quoted, mut was_quoted, mut start) = (false, false, 0);
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let field = |row: &mut Vec<Field>, value: &mut String, was: &mut bool, end| {
            row.push(Field {
                at: start..end,
                value: std::mem::take(value),
                quoted: std::mem::take(was),
            });
        };
        match c {
            '"' if quoted && chars.peek().is_some_and(|p| p.1 == '"') => {
                chars.next();
                value.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if value.is_empty() && !was_quoted => (quoted, was_quoted) = (true, true),
            c if quoted => value.push(c),
            c if c == separator => {
                field(&mut row, &mut value, &mut was_quoted, i);
                start = i + c.len_utf8();
            }
            '\r' if chars.peek().is_some_and(|p| p.1 == '\n') => {}
            '\n' | '\r' => {
                let before = if c == '\n' && text[..i].ends_with('\r') {
                    i - 1
                } else {
                    i
                };
                field(&mut row, &mut value, &mut was_quoted, before);
                start = i + 1;
                rows.push(std::mem::take(&mut row));
                ends.push(before);
            }
            c => value.push(c),
        }
    }
    if !row.is_empty() || !value.is_empty() || was_quoted {
        row.push(Field {
            at: start..text.len(),
            value,
            quoted: was_quoted,
        });
        rows.push(row);
        ends.push(text.len());
    }
    Delimited {
        separator,
        rows,
        ends,
    }
}

impl Delimited {
    fn written(&self, value: &str, quoted: bool) -> String {
        if quoted
            || value.contains([self.separator, '"', '\n', '\r'])
            || value != value.trim_matches(' ')
        {
            format!("\"{}\"", value.replace('"', "\"\""))
        } else {
            value.to_string()
        }
    }

    /// `text` with the cells of `edits`, keyed by row and column, replaced.
    pub fn apply<'a>(
        &self,
        text: &str,
        edits: impl Iterator<Item = ((usize, usize), &'a str)>,
    ) -> String {
        let ending = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let separator = self.separator.to_string();
        let mut changes: Vec<(Range<usize>, String)> = Vec::new();
        // Cells past the end of a row, and rows past the end of the file.
        let mut after: std::collections::BTreeMap<usize, Vec<(usize, &str)>> = Default::default();
        for ((row, column), value) in edits {
            match self.rows.get(row).and_then(|r| r.get(column)) {
                Some(f) => changes.push((f.at.clone(), self.written(value, f.quoted))),
                None => after.entry(row).or_default().push((column, value)),
            }
        }
        let mut new_rows = String::new();
        let mut last = self.rows.len();
        for (row, mut cells) in after {
            cells.sort_unstable();
            let mut held = self.rows.get(row).map_or(1, Vec::len);
            let mut more = String::new();
            let mut first = self.rows.get(row).is_none();
            for (column, value) in cells {
                if first {
                    // A new row has its first field before any separator.
                    more.push_str(&separator.repeat(column));
                    held = column + 1;
                    first = false;
                } else {
                    more.push_str(&separator.repeat(column + 1 - held));
                    held = column + 1;
                }
                more.push_str(&self.written(value, false));
            }
            match self.ends.get(row) {
                Some(&end) => changes.push((end..end, more)),
                None => {
                    new_rows.push_str(&ending.repeat(row - last));
                    new_rows.push_str(&more);
                    new_rows.push_str(ending);
                    last = row + 1;
                }
            }
        }
        if !new_rows.is_empty() {
            if !text.is_empty() && !text.ends_with(['\n', '\r']) {
                new_rows.insert_str(0, ending);
            }
            changes.push((text.len()..text.len(), new_rows));
        }
        String::from_utf8(super::xml::splice(text.as_bytes(), changes))
            .unwrap_or_else(|_| text.to_string())
    }
}
