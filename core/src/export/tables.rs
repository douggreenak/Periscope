//! Tables: workbooks, CSV and TSV.

use std::fmt::Write;
use std::path::Path;

use calamine::{Data, Reader};

use super::{escape, whole, zipped, Output};

const MAX: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Cell {
    Empty,
    Number(f64),
    Bool(bool),
    Text(String),
    /// Days since the end of 1899, as workbooks count, and written out.
    Date(f64, String),
}

struct Sheet {
    name: String,
    rows: Vec<Vec<Cell>>,
}

pub(crate) fn reads(format: &str) -> bool {
    matches!(
        format,
        "csv" | "tsv" | "xlsx" | "xlsm" | "xltx" | "xltm" | "xls" | "xlsb" | "ods"
    )
}

pub(super) fn convert(path: &Path, format: &str, id: &str, out: &mut Output) -> Result<(), String> {
    let sheets = match format {
        "csv" | "tsv" => {
            let data = whole(path, MAX)?;
            let text = crate::text::plain(&data).ok_or("the file is not text")?;
            vec![Sheet {
                name: "Sheet1".to_string(),
                rows: split(&text, format == "tsv"),
            }]
        }
        _ => book(path)?,
    };
    match id {
        "csv" | "tsv" => {
            for sheet in &sheets {
                out.write(&sheet.name, joined(sheet, id == "tsv").as_bytes())?;
            }
            Ok(())
        }
        "json" => out.write("", json(&sheets).as_bytes()),
        "html" => out.write("", html(&sheets).as_bytes()),
        "md" => out.write("", markdown(&sheets).as_bytes()),
        "xlsx" => out.write("", &xlsx(&sheets)?),
        "ods" => out.write("", &ods(&sheets)?),
        _ => Err("this file cannot be saved in that format".to_string()),
    }
}

fn book(path: &Path) -> Result<Vec<Sheet>, String> {
    let why = |e: calamine::Error| format!("could not read the workbook: {e}");
    let mut book = calamine::open_workbook_auto(path).map_err(why)?;
    let mut sheets = Vec::new();
    for name in book.sheet_names() {
        // Charts have a tab but no cells.
        let Ok(range) = book.worksheet_range(&name) else {
            continue;
        };
        // Cells keep their places, even if the first rows are empty.
        let (top, left) = range.start().unwrap_or((0, 0));
        let mut rows = vec![Vec::new(); top as usize];
        for row in range.rows() {
            let blank = std::iter::repeat_n(Cell::Empty, left as usize);
            rows.push(blank.chain(row.iter().map(cell)).collect());
        }
        sheets.push(Sheet { name, rows });
    }
    if sheets.is_empty() {
        return Err("there are no tables in the file".to_string());
    }
    Ok(sheets)
}

pub(crate) fn cell(data: &Data) -> Cell {
    match data {
        Data::Empty => Cell::Empty,
        Data::Int(v) => Cell::Number(*v as f64),
        Data::Float(v) => Cell::Number(*v),
        Data::Bool(v) => Cell::Bool(*v),
        Data::String(v) => Cell::Text(v.clone()),
        Data::DateTime(v) if v.is_datetime() => {
            let (y, m, d, h, min, s, ms) = v.to_ymd_hms_milli();
            let time = f64::from(h) * 3600.0 + f64::from(min) * 60.0 + f64::from(s);
            let time = (time + f64::from(ms) / 1000.0) / 86_400.0;
            let days = days(i64::from(y), i64::from(m), i64::from(d)) + time;
            let mut text = format!("{y:04}-{m:02}-{d:02}");
            if (h, min, s) != (0, 0, 0) {
                let _ = write!(text, " {h:02}:{min:02}:{s:02}");
            }
            Cell::Date(days, text)
        }
        Data::DateTime(v) => {
            let seconds = (v.as_f64() * 86_400.0).round() as i64;
            Cell::Text(format!(
                "{}:{:02}:{:02}",
                seconds / 3600,
                seconds / 60 % 60,
                seconds % 60
            ))
        }
        Data::DateTimeIso(v) => {
            let number = |r: std::ops::Range<usize>| v.get(r).and_then(|t| t.parse::<i64>().ok());
            match (number(0..4), number(5..7), number(8..10)) {
                (Some(y), Some(m), Some(d)) if v.len() == 10 => {
                    Cell::Date(days(y, m, d), v.clone())
                }
                _ => Cell::Text(v.replace('T', " ")),
            }
        }
        Data::DurationIso(v) => Cell::Text(v.clone()),
        Data::Error(e) => Cell::Text(e.to_string()),
    }
}

/// Days from 30 December 1899, where workbooks start.
fn days(y: i64, m: i64, d: i64) -> f64 {
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let era = y.div_euclid(400);
    let of_era = y.rem_euclid(400);
    let day = of_era * 365 + of_era / 4 - of_era / 100 + (153 * m + 2) / 5 + d - 1;
    (era * 146_097 + day - 693_899) as f64
}

/// Reads CSV with whichever separator the first line uses most.
fn split(text: &str, tabs: bool) -> Vec<Vec<Cell>> {
    split_with(text, tabs, |text, quoted| {
        // Quotes say that it is text, whatever it looks like.
        if quoted {
            Cell::Text(text)
        } else {
            guess(text)
        }
    })
}

/// The fields of delimited text, each made into whatever `make` says, given
/// its words and whether it was quoted.
pub(crate) fn split_with<T>(
    text: &str,
    tabs: bool,
    make: impl Fn(String, bool) -> T,
) -> Vec<Vec<T>> {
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
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut was_quoted = false;
    let mut chars = text.chars().peekable();
    let end = |field: &mut String, was_quoted: &mut bool| {
        make(std::mem::take(field), std::mem::take(was_quoted))
    };
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if field.is_empty() && !was_quoted => (quoted, was_quoted) = (true, true),
            c if quoted => field.push(c),
            c if c == separator => row.push(end(&mut field, &mut was_quoted)),
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                row.push(end(&mut field, &mut was_quoted));
                rows.push(std::mem::take(&mut row));
            }
            c => field.push(c),
        }
    }
    if !row.is_empty() || !field.is_empty() || was_quoted {
        row.push(end(&mut field, &mut was_quoted));
        rows.push(row);
    }
    rows
}

/// A number only if nothing is lost by calling it one: not "007", nor a card
/// number of more digits than a number holds.
pub(crate) fn guess(text: String) -> Cell {
    if text.is_empty() {
        return Cell::Empty;
    }
    let digits = text.bytes().filter(u8::is_ascii_digit).count();
    let whole = text.trim_start_matches('-');
    let padded = whole.len() > 1 && whole.starts_with('0') && !whole.starts_with("0.");
    let shaped = whole.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && whole.starts_with(|c: char| c.is_ascii_digit())
        && whole.ends_with(|c: char| c.is_ascii_digit());
    match text.parse::<f64>() {
        Ok(v) if shaped && !padded && digits <= 15 => Cell::Number(v),
        _ => Cell::Text(text),
    }
}

impl Cell {
    pub(crate) fn text(&self) -> String {
        match self {
            Cell::Empty => String::new(),
            Cell::Number(v) => v.to_string(),
            Cell::Bool(v) => if *v { "TRUE" } else { "FALSE" }.to_string(),
            Cell::Text(v) | Cell::Date(_, v) => v.clone(),
        }
    }
}

fn joined(sheet: &Sheet, tabs: bool) -> String {
    let separator = if tabs { '\t' } else { ',' };
    let mut out = String::new();
    for row in &sheet.rows {
        for (i, cell) in row.iter().enumerate() {
            if i > 0 {
                out.push(separator);
            }
            let text = cell.text();
            if text.contains([separator, '"', '\n', '\r']) {
                let _ = write!(out, "\"{}\"", text.replace('"', "\"\""));
            } else {
                out.push_str(&text);
            }
        }
        out.push_str("\r\n");
    }
    out
}

/// Rows as objects named by the first row, or as lists if its names will not
/// do. Written by hand to keep the columns in their order.
fn json(sheets: &[Sheet]) -> String {
    let text = |t: &str| serde_json::Value::from(t).to_string();
    let value = |c: &Cell| match c {
        Cell::Number(v) if v.is_finite() => v.to_string(),
        Cell::Empty | Cell::Number(_) => "null".to_string(),
        Cell::Bool(v) => v.to_string(),
        Cell::Text(v) | Cell::Date(_, v) => text(v),
    };
    let table = |sheet: &Sheet| {
        let names: Vec<String> = sheet
            .rows
            .first()
            .map(|r| r.iter().map(Cell::text).collect())
            .unwrap_or_default();
        let unique: std::collections::HashSet<_> = names.iter().collect();
        let named = !names.is_empty()
            && unique.len() == names.len()
            && names.iter().all(|n| !n.is_empty())
            && sheet.rows.iter().all(|r| r.len() <= names.len());
        let rows: Vec<String> = if named {
            let row = |r: &Vec<Cell>| {
                let pairs = names.iter().zip(r);
                let pairs = pairs.map(|(n, c)| format!("{}: {}", text(n), value(c)));
                format!("  {{{}}}", pairs.collect::<Vec<_>>().join(", "))
            };
            sheet.rows[1..].iter().map(row).collect()
        } else {
            let row = |r: &Vec<Cell>| {
                format!("  [{}]", r.iter().map(value).collect::<Vec<_>>().join(", "))
            };
            sheet.rows.iter().map(row).collect()
        };
        format!("[\n{}\n]", rows.join(",\n"))
    };
    match sheets {
        [one] => table(one) + "\n",
        many => {
            let all = many
                .iter()
                .map(|s| format!("{}: {}", text(&s.name), table(s)));
            format!("{{\n{}\n}}\n", all.collect::<Vec<_>>().join(",\n"))
        }
    }
}

fn html(sheets: &[Sheet]) -> String {
    let mut out = String::from(
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>Table</title><style>\
         body{font-family:sans-serif}table{border-collapse:collapse}\
         td{border:1px solid #bbb;padding:4px 8px}.n{text-align:right}</style></head><body>\n",
    );
    for sheet in sheets {
        if sheets.len() > 1 {
            let _ = writeln!(out, "<h2>{}</h2>", escape(&sheet.name));
        }
        out.push_str("<table>\n");
        for row in &sheet.rows {
            out.push_str("<tr>");
            for cell in row {
                let class = if matches!(cell, Cell::Number(_)) {
                    " class=\"n\""
                } else {
                    ""
                };
                let text = escape(&cell.text()).replace('\n', "<br>");
                let _ = write!(out, "<td{class}>{text}</td>");
            }
            out.push_str("</tr>\n");
        }
        out.push_str("</table>\n");
    }
    out.push_str("</body></html>\n");
    out
}

fn markdown(sheets: &[Sheet]) -> String {
    let mut out = String::new();
    for sheet in sheets {
        if sheets.len() > 1 {
            let _ = writeln!(out, "## {}\n", sheet.name);
        }
        let wide = sheet.rows.iter().map(Vec::len).max().unwrap_or(0);
        for (i, row) in sheet.rows.iter().enumerate() {
            for n in 0..wide {
                let text = row.get(n).map(Cell::text).unwrap_or_default();
                let text = text.replace('|', "\\|").replace(['\r', '\n'], " ");
                let _ = write!(out, "| {text} ");
            }
            out.push_str("|\n");
            if i == 0 {
                let _ = writeln!(out, "{}|", "| --- ".repeat(wide));
            }
        }
        out.push('\n');
    }
    out
}

/// "A", "B" … "Z", "AA": how workbooks number columns.
fn column(mut n: usize) -> String {
    let mut out = Vec::new();
    loop {
        out.push(b'A' + (n % 26) as u8);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    out.iter().rev().map(|b| *b as char).collect()
}

/// Names that Excel accepts: short, unlike each other, without its own signs.
fn names(sheets: &[Sheet]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for sheet in sheets {
        let clean: String = sheet
            .name
            .chars()
            .map(|c| if "[]:*?/\\".contains(c) { '_' } else { c })
            .take(31)
            .collect();
        let taken = out.iter().any(|o| o.to_lowercase() == clean.to_lowercase());
        out.push(if taken || clean.is_empty() {
            format!("Sheet {}", out.len() + 1)
        } else {
            clean
        });
    }
    out
}

fn xlsx(sheets: &[Sheet]) -> Result<Vec<u8>, String> {
    const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
    const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    const LINK: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006";
    const KIND: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml";

    if let Some(big) = sheets
        .iter()
        .find(|s| s.rows.len() > 1_048_576 || s.rows.iter().any(|r| r.len() > 16_384))
    {
        return Err(format!("“{}” is larger than Excel allows", big.name));
    }
    let mut types = format!(
        "{HEAD}<Types xmlns=\"{PACKAGE}/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/xl/workbook.xml\" ContentType=\"{KIND}.sheet.main+xml\"/>\
         <Override PartName=\"/xl/styles.xml\" ContentType=\"{KIND}.styles+xml\"/>"
    );
    let mut book = format!("{HEAD}<workbook xmlns=\"{MAIN}\" xmlns:r=\"{LINK}\"><sheets>");
    let mut links = format!(
        "{HEAD}<Relationships xmlns=\"{PACKAGE}/relationships\">\
         <Relationship Id=\"s\" Type=\"{LINK}/styles\" Target=\"styles.xml\"/>"
    );
    let mut parts = Vec::new();
    for (i, (sheet, name)) in sheets.iter().zip(names(sheets)).enumerate() {
        let n = i + 1;
        let _ = write!(
            types,
            "<Override PartName=\"/xl/worksheets/sheet{n}.xml\" ContentType=\"{KIND}.worksheet+xml\"/>"
        );
        let _ = write!(
            book,
            "<sheet name=\"{}\" sheetId=\"{n}\" r:id=\"r{n}\"/>",
            escape(&name)
        );
        let _ = write!(
            links,
            "<Relationship Id=\"r{n}\" Type=\"{LINK}/worksheet\" Target=\"worksheets/sheet{n}.xml\"/>"
        );
        let mut xml = format!("{HEAD}<worksheet xmlns=\"{MAIN}\"><sheetData>");
        for (r, row) in sheet.rows.iter().enumerate() {
            let _ = write!(xml, "<row r=\"{}\">", r + 1);
            for (c, cell) in row.iter().enumerate() {
                let place = format!("{}{}", column(c), r + 1);
                let _ = match cell {
                    Cell::Empty => Ok(()),
                    Cell::Number(v) if v.is_finite() => {
                        write!(xml, "<c r=\"{place}\"><v>{v}</v></c>")
                    }
                    Cell::Bool(v) => {
                        write!(xml, "<c r=\"{place}\" t=\"b\"><v>{}</v></c>", u8::from(*v))
                    }
                    Cell::Date(v, _) if *v >= 1.0 => {
                        let style = if v.fract() == 0.0 { 1 } else { 2 };
                        write!(xml, "<c r=\"{place}\" s=\"{style}\"><v>{v}</v></c>")
                    }
                    other => write!(
                        xml,
                        "<c r=\"{place}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                        escape(&other.text())
                    ),
                };
            }
            xml.push_str("</row>");
        }
        xml.push_str("</sheetData></worksheet>");
        parts.push((format!("xl/worksheets/sheet{n}.xml"), xml));
    }
    types.push_str("</Types>");
    book.push_str("</sheets></workbook>");
    links.push_str("</Relationships>");
    // Styles 1 and 2 are a date, and a date with its time.
    let styles = format!(
        "{HEAD}<styleSheet xmlns=\"{MAIN}\">\
         <numFmts count=\"2\"><numFmt numFmtId=\"164\" formatCode=\"yyyy\\-mm\\-dd\"/>\
         <numFmt numFmtId=\"165\" formatCode=\"yyyy\\-mm\\-dd\\ hh:mm:ss\"/></numFmts>\
         <fonts count=\"1\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts>\
         <fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill>\
         <fill><patternFill patternType=\"gray125\"/></fill></fills>\
         <borders count=\"1\"><border/></borders>\
         <cellStyleXfs count=\"1\"><xf/></cellStyleXfs>\
         <cellXfs count=\"3\"><xf xfId=\"0\"/><xf numFmtId=\"164\" xfId=\"0\" applyNumberFormat=\"1\"/>\
         <xf numFmtId=\"165\" xfId=\"0\" applyNumberFormat=\"1\"/></cellXfs></styleSheet>"
    );
    let start = format!(
        "{HEAD}<Relationships xmlns=\"{PACKAGE}/relationships\">\
         <Relationship Id=\"r1\" Type=\"{LINK}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"
    );
    let mut files: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", start.as_bytes()),
        ("xl/workbook.xml", book.as_bytes()),
        ("xl/_rels/workbook.xml.rels", links.as_bytes()),
        ("xl/styles.xml", styles.as_bytes()),
    ];
    files.extend(parts.iter().map(|(n, x)| (n.as_str(), x.as_bytes())));
    zipped(&files)
}

fn ods(sheets: &[Sheet]) -> Result<Vec<u8>, String> {
    let mut body = String::new();
    for (sheet, name) in sheets.iter().zip(names(sheets)) {
        let _ = write!(body, "<table:table table:name=\"{}\">", escape(&name));
        let wide = sheet.rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
        let _ = write!(
            body,
            "<table:table-column table:number-columns-repeated=\"{wide}\"/>"
        );
        for row in &sheet.rows {
            body.push_str("<table:table-row>");
            if row.is_empty() {
                body.push_str("<table:table-cell/>");
            }
            for cell in row {
                let text: String = cell
                    .text()
                    .lines()
                    .map(|l| format!("<text:p>{}</text:p>", escape(l)))
                    .collect();
                let kind = match cell {
                    Cell::Empty => {
                        body.push_str("<table:table-cell/>");
                        continue;
                    }
                    Cell::Number(v) => format!("\"float\" office:value=\"{v}\""),
                    Cell::Bool(v) => format!("\"boolean\" office:boolean-value=\"{v}\""),
                    Cell::Date(_, v) => {
                        format!("\"date\" office:date-value=\"{}\"", v.replace(' ', "T"))
                    }
                    Cell::Text(_) => "\"string\"".to_string(),
                };
                let _ = write!(
                    body,
                    "<table:table-cell office:value-type={kind}>{text}</table:table-cell>"
                );
            }
            body.push_str("</table:table-row>");
        }
        if sheet.rows.is_empty() {
            body.push_str("<table:table-row><table:table-cell/></table:table-row>");
        }
        body.push_str("</table:table>");
    }
    super::words::open_document("spreadsheet", &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_quotes_and_keeps_what_only_looks_like_a_number() {
        let rows = split(
            "a;b;c\r\n007;\"1;\"\"x\"\"\";-2.50\n12345678901234567890;;\"5\"",
            false,
        );
        let text = |t: &str| Cell::Text(t.to_string());
        assert_eq!(rows[1], [text("007"), text("1;\"x\""), Cell::Number(-2.5)]);
        assert_eq!(
            rows[2],
            [text("12345678901234567890"), Cell::Empty, text("5")]
        );
    }

    #[test]
    fn counts_days_and_columns_as_workbooks_do() {
        assert_eq!(days(1900, 3, 1), 61.0);
        assert_eq!(days(2024, 2, 29), 45351.0);
        assert_eq!(
            [0, 25, 26, 701, 702].map(column),
            ["A", "Z", "AA", "ZZ", "AAA"]
        );
    }
}
