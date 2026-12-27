//! Changing cells of an OpenDocument sheet. Rows and cells there stand for
//! many at once, so the one changed is first split out of its run.

use std::collections::BTreeMap;

use super::xml::{escape, parse, splice, tag, El};
use super::{Package, Value};

const CONTENT: &str = "content.xml";

pub struct Book {
    xml: Vec<u8>,
    root: El,
    edits: BTreeMap<(String, usize, usize), String>,
}

/// Each element with the first place it stands for, and how many.
type Runs<'a> = Vec<(&'a El, usize, usize)>;

fn repeats(e: &El, attribute: &str) -> usize {
    e.attr(attribute)
        .and_then(|n| n.parse().ok())
        .unwrap_or(1)
        .clamp(1, 1 << 24)
}

fn rows<'a>(e: &'a El, at: &mut usize, out: &mut Runs<'a>) {
    for child in e.elements() {
        match child.name.as_str() {
            "table:table-row" => {
                let n = repeats(child, "table:number-rows-repeated");
                out.push((child, *at, n));
                *at += n;
            }
            "table:table-header-rows" | "table:table-row-group" | "table:table-rows" => {
                rows(child, at, out);
            }
            _ => {}
        }
    }
}

fn cells(row: &El) -> Runs<'_> {
    let mut at = 0;
    row.elements()
        .filter(|e| {
            matches!(
                e.name.as_str(),
                "table:table-cell" | "table:covered-table-cell"
            )
        })
        .map(|e| {
            let n = repeats(e, "table:number-columns-repeated");
            at += n;
            (e, at - n, n)
        })
        .collect()
}

fn tables(root: &El) -> Vec<&El> {
    root.child("body")
        .and_then(|b| b.child("spreadsheet"))
        .into_iter()
        .flat_map(El::elements)
        .filter(|e| e.name == "table:table")
        .collect()
}

fn holding(runs: &Runs<'_>, at: usize) -> Option<usize> {
    runs.iter().position(|r| (r.1..r.1 + r.2).contains(&at))
}

/// `e` again with `inner`, standing for `n` rows or cells.
fn again(e: &El, attribute: &str, n: usize, inner: &[u8]) -> String {
    let mut out = tag(e, |a| a == attribute);
    if n > 1 {
        out.push_str(&format!(" {attribute}=\"{n}\""));
    }
    if inner.is_empty() {
        out.push_str("/>");
    } else {
        out.push('>');
        out.push_str(&String::from_utf8_lossy(inner));
        out.push_str(&format!("</{}>", e.name));
    }
    out
}

fn date(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            _ => c.is_ascii_digit(),
        })
        && (1..=12).contains(&text[5..7].parse::<u8>().unwrap_or(0))
        && (1..=31).contains(&text[8..].parse::<u8>().unwrap_or(0))
}

/// A cell holding `text`, keeping the style, checks, comment and pictures of
/// the one it replaces.
fn cell(xml: &[u8], old: Option<&El>, text: &str) -> Result<(String, Value), String> {
    if text.starts_with('=') && text.len() > 1 {
        return Err(
            "Formulas can be typed only in Excel workbooks. Start with ' to keep this \
                    as text."
                .to_string(),
        );
    }
    let kind = old.and_then(|e| e.attr("office:value-type")).unwrap_or("");
    let text = text.strip_prefix('\'').unwrap_or(text);
    let money = old.and_then(|e| e.attr("office:currency"));
    let plain = |t: &str| super::xlsx::number(t, None);
    let mut shown = Value {
        text: text.to_string(),
        number: true,
    };
    let value = if text.is_empty() {
        shown.number = false;
        String::new()
    } else if kind == "percentage" && text.strip_suffix('%').and_then(plain).is_some() {
        let v = text.strip_suffix('%').and_then(plain).unwrap_or(0.0) / 100.0;
        format!(" office:value-type=\"percentage\" office:value=\"{v}\"")
    } else if kind == "date" && date(text) {
        format!(" office:value-type=\"date\" office:date-value=\"{text}\"")
    } else if let Some(v) = plain(text) {
        match (kind, money) {
            ("currency", Some(c)) => format!(
                " office:value-type=\"currency\" office:currency=\"{}\" office:value=\"{v}\"",
                escape(c)
            ),
            _ => format!(" office:value-type=\"float\" office:value=\"{v}\""),
        }
    } else if text.eq_ignore_ascii_case("true") || text.eq_ignore_ascii_case("false") {
        shown.number = false;
        shown.text = text.to_uppercase();
        format!(
            " office:value-type=\"boolean\" office:boolean-value=\"{}\"",
            text.to_lowercase()
        )
    } else {
        shown.number = false;
        " office:value-type=\"string\"".to_string()
    };
    let mut open = old.map_or_else(
        || "<table:table-cell".to_string(),
        |e| {
            tag(e, |n| {
                n.starts_with("office:")
                    || n.starts_with("calcext:")
                    || n == "table:formula"
                    || n == "table:number-columns-repeated"
            })
        },
    );
    open.push_str(&value);
    let mut inner = String::new();
    for kid in old.into_iter().flat_map(El::elements) {
        if kid.name != "text:p" {
            inner.push_str(&String::from_utf8_lossy(&xml[kid.start..kid.end]));
        }
    }
    if !shown.text.is_empty() {
        for line in shown.text.split('\n') {
            inner.push_str(&format!(
                "<text:p>{}</text:p>",
                super::words::open_words(line)
            ));
        }
    }
    Ok((format!("{open}>{inner}</table:table-cell>"), shown))
}

impl Book {
    pub fn open(package: &Package) -> Result<Book, String> {
        let xml = package
            .read(CONTENT)
            .ok_or("This sheet is too large to edit.")?;
        let root = parse(&xml)?;
        Ok(Book {
            xml,
            root,
            edits: BTreeMap::new(),
        })
    }

    pub fn dirty(&self) -> bool {
        !self.edits.is_empty()
    }

    fn table(&self, sheet: &str) -> Result<&El, String> {
        tables(&self.root)
            .into_iter()
            .find(|t| t.attr("table:name") == Some(sheet))
            .ok_or_else(|| "There are no cells on this sheet.".to_string())
    }

    fn old(&self, sheet: &str, row: usize, column: usize) -> Result<Option<&El>, String> {
        if row >= super::xlsx::MAX_ROW || column >= super::xlsx::MAX_COLUMN {
            return Err("That is past the end of the sheet.".to_string());
        }
        let table = self.table(sheet)?;
        if table.attr("table:protected") == Some("true") {
            return Err("This sheet is protected.".to_string());
        }
        let mut all = Vec::new();
        rows(table, &mut 0, &mut all);
        let Some(r) = holding(&all, row) else {
            return Ok(None);
        };
        let held = cells(all[r].0);
        let Some(c) = holding(&held, column) else {
            return Ok(None);
        };
        let e = held[c].0;
        if e.name == "table:covered-table-cell" {
            return Err("This cell is part of a merged cell.".to_string());
        }
        if e.attr("table:number-matrix-columns-spanned").is_some() {
            return Err("This is part of an array formula.".to_string());
        }
        Ok(Some(e))
    }

    pub fn input(&self, sheet: &str, row: usize, column: usize) -> Result<String, String> {
        let old = self.old(sheet, row, column)?;
        if let Some(edit) = self.edits.get(&(sheet.to_string(), row, column)) {
            return Ok(edit.clone());
        }
        let Some(e) = old else {
            return Ok(String::new());
        };
        if let Some(f) = e.attr("table:formula") {
            return Ok(f.strip_prefix("of:").unwrap_or(f).to_string());
        }
        let number = || e.attr("office:value").and_then(|v| v.parse::<f64>().ok());
        Ok(match e.attr("office:value-type") {
            Some("percentage") => number()
                .map(|v| format!("{}%", crate::grid::plain_number(v * 100.0)))
                .unwrap_or_default(),
            Some("float" | "currency") => {
                number().map(crate::grid::plain_number).unwrap_or_default()
            }
            Some("date") => e
                .attr("office:date-value")
                .unwrap_or_default()
                .trim_end_matches("T00:00:00")
                .to_string(),
            Some("boolean") => e
                .attr("office:boolean-value")
                .unwrap_or_default()
                .to_uppercase(),
            _ => {
                let lines: Vec<String> = e
                    .elements()
                    .filter(|p| p.name == "text:p")
                    .map(|p| {
                        let mut all = super::words::paragraph_text(p);
                        all.truncate(32_767);
                        all
                    })
                    .collect();
                lines.join("\n")
            }
        })
    }

    pub fn set(
        &mut self,
        sheet: &str,
        row: usize,
        column: usize,
        text: &str,
    ) -> Result<Value, String> {
        let before = self.input(sheet, row, column)?;
        if text.chars().count() > 32_767 {
            return Err("A cell holds at most 32,767 characters.".to_string());
        }
        if text == before && text.starts_with('=') {
            return Ok(Value {
                text: before,
                number: false,
            });
        }
        let (_, shown) = cell(&self.xml, self.old(sheet, row, column)?, text)?;
        if text != before {
            self.edits
                .insert((sheet.to_string(), row, column), text.to_string());
        }
        Ok(shown)
    }

    pub fn save(&self, package: &mut Package) -> Result<(), String> {
        let mut changes = Vec::new();
        for table in tables(&self.root) {
            let name = table.attr("table:name").unwrap_or_default();
            let mut by_row: BTreeMap<usize, BTreeMap<usize, &str>> = BTreeMap::new();
            for ((sheet, row, column), text) in &self.edits {
                if sheet == name {
                    by_row.entry(*row).or_default().insert(*column, text);
                }
            }
            if by_row.is_empty() {
                continue;
            }
            let mut all = Vec::new();
            rows(table, &mut 0, &mut all);
            let end_row = all.last().map_or(0, |r| r.1 + r.2);
            // Rows that are there, a run at a time.
            for &(e, first, n) in &all {
                let wanted: Vec<usize> = by_row.range(first..first + n).map(|r| *r.0).collect();
                if wanted.is_empty() {
                    continue;
                }
                let inner = &self.xml[e.inner..e.close];
                let attribute = "table:number-rows-repeated";
                let mut out = String::new();
                let mut done = first;
                for row in wanted {
                    if row > done {
                        out.push_str(&again(e, attribute, row - done, inner));
                    }
                    out.push_str(&again(e, attribute, 1, &self.row(Some(e), &by_row[&row])?));
                    done = row + 1;
                }
                if first + n > done {
                    out.push_str(&again(e, attribute, first + n - done, inner));
                }
                changes.push((e.start..e.end, out));
            }
            // Rows past the last.
            let mut out = String::new();
            let mut done = end_row;
            for (&row, edits) in by_row.range(end_row..) {
                if row > done {
                    out.push_str(&format!(
                        "<table:table-row table:number-rows-repeated=\"{}\">\
                         <table:table-cell/></table:table-row>",
                        row - done
                    ));
                }
                out.push_str("<table:table-row>");
                out.push_str(&String::from_utf8_lossy(&self.row(None, edits)?));
                out.push_str("</table:table-row>");
                done = row + 1;
            }
            if !out.is_empty() {
                let at = table
                    .elements()
                    .filter(|e| {
                        e.name.starts_with("table:table-row")
                            || e.name == "table:table-header-rows"
                            || e.name.starts_with("table:table-column")
                    })
                    .last()
                    .ok_or("This sheet has no place for cells.")?
                    .end;
                changes.push((at..at, out));
            }
        }
        let new = splice(&self.xml, changes);
        parse(&new)?;
        package.put(CONTENT, new);
        unsigned_by_other(package)
    }

    /// The inside of a row with `edits` in it.
    fn row(&self, old: Option<&El>, edits: &BTreeMap<usize, &str>) -> Result<Vec<u8>, String> {
        let held = old.map(cells).unwrap_or_default();
        let end = held.last().map_or(0, |c| c.1 + c.2);
        let attribute = "table:number-columns-repeated";
        let base = old.map_or(0, |e| e.inner);
        let mut changes = Vec::new();
        for &(e, first, n) in &held {
            let wanted: Vec<usize> = edits.range(first..first + n).map(|c| *c.0).collect();
            if wanted.is_empty() {
                continue;
            }
            let inner = &self.xml[e.inner..e.close];
            let mut out = String::new();
            let mut done = first;
            for column in wanted {
                if column > done {
                    out.push_str(&again(e, attribute, column - done, inner));
                }
                out.push_str(&cell(&self.xml, Some(e), edits[&column])?.0);
                done = column + 1;
            }
            if first + n > done {
                out.push_str(&again(e, attribute, first + n - done, inner));
            }
            changes.push((e.start - base..e.end - base, out));
        }
        let kept = old.map_or(&[][..], |e| &self.xml[e.inner..e.close]);
        let mut out = splice(kept, changes);
        let mut done = end;
        for (&column, text) in edits.range(end..) {
            if column > done {
                out.extend_from_slice(
                    format!("<table:table-cell {attribute}=\"{}\"/>", column - done).as_bytes(),
                );
            }
            out.extend_from_slice(cell(&self.xml, None, text)?.0.as_bytes());
            done = column + 1;
        }
        Ok(out)
    }
}

/// LibreOffice trusts the worked-out values in files it wrote itself. Saying
/// who changed this one has it work the formulas out again.
fn unsigned_by_other(package: &mut Package) -> Result<(), String> {
    let Some(xml) = package.read("meta.xml") else {
        return Ok(());
    };
    let root = parse(&xml)?;
    let mut found = Vec::new();
    root.find("generator", &mut found);
    let changes = found
        .iter()
        .map(|e| (e.inner..e.close, "Periscope".to_string()))
        .collect();
    let new = splice(&xml, changes);
    package.put("meta.xml", new);
    Ok(())
}
