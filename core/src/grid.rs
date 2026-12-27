//! Spreadsheets as rows and columns, for the apps to draw as a grid.

use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use calamine::{Data, DataRef, Reader, Xlsx};
use quick_xml::events::Event;

use crate::export::tables::{cell, guess, split_with, Cell};

/// Enough to scroll through, and no more than a second or so to read.
const MAX_ROWS: usize = 100_000;
const MAX_COLUMNS: usize = 256;
const MAX_CELLS: usize = 1_000_000;
const MAX_FILE: u64 = 64 * 1024 * 1024;
/// Text files past this are shown from the start only.
const MAX_TEXT: u64 = 8 * 1024 * 1024;
/// Widths in characters.
const NARROW: usize = 4;
const WIDE: usize = 48;

pub struct Value {
    pub text: String,
    /// Numbers and dates line up on the right.
    pub number: bool,
}

pub struct Sheet {
    pub name: String,
    /// Rows may be shorter than the sheet is wide.
    pub rows: Vec<Vec<Value>>,
    /// The width of each column, in characters.
    pub widths: Vec<u16>,
    /// Rows or columns were left out.
    pub cut: bool,
}

pub struct Table {
    pub sheets: Vec<Sheet>,
}

/// The sheets of `path`, or `None` if it is not a spreadsheet that can be read.
pub fn table(path: &Path) -> Option<Table> {
    let format = crate::format::of(path);
    if !crate::export::tables::reads(&format) {
        return None;
    }
    std::panic::catch_unwind(|| read(path, &format))
        .ok()
        .flatten()
        .filter(|t| !t.sheets.is_empty())
}

fn read(path: &Path, format: &str) -> Option<Table> {
    let info = std::fs::metadata(path).ok()?;
    if !info.is_file() {
        return None;
    }
    let text = matches!(format, "csv" | "tsv");
    if !text && info.len() > MAX_FILE {
        return None;
    }
    let sheets = match format {
        "csv" | "tsv" => vec![delimited(path, format == "tsv", info.len())?],
        "xlsx" | "xlsm" | "xltx" | "xltm" => open_xml(path)?,
        _ => others(path)?,
    };
    Some(Table { sheets })
}

fn delimited(path: &Path, tabs: bool, size: u64) -> Option<Sheet> {
    let mut data = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_TEXT)
        .read_to_end(&mut data)
        .ok()?;
    let mut cut = size > data.len() as u64;
    if cut {
        // To the last whole line.
        let end = data.iter().rposition(|&b| b == b'\n')?;
        data.truncate(end + 1);
    }
    let text = crate::text::plain(&data)?;
    let mut grid = Grid::default();
    // As written, so that 1.50 stays 1.50.
    let written = split_with(&text, tabs, |text, quoted| Value {
        number: !quoted && matches!(guess(text.clone()), Cell::Number(_)),
        text: tidy(text),
    });
    for (row, cells) in written.into_iter().enumerate() {
        let columns = cells.len();
        for (column, v) in cells.into_iter().enumerate() {
            grid.put(row, column, v);
        }
        // An empty line keeps its place.
        if columns > 0 && grid.rows.len() <= row && row < MAX_ROWS {
            grid.put_row(row);
        }
        if grid.full {
            break;
        }
    }
    cut |= grid.full;
    Some(grid.sheet(String::new(), cut))
}

#[derive(Default)]
struct Grid {
    rows: Vec<Vec<Value>>,
    cells: usize,
    full: bool,
}

impl Grid {
    fn put(&mut self, row: usize, column: usize, value: Value) {
        if value.text.is_empty() {
            return;
        }
        if row >= MAX_ROWS || column >= MAX_COLUMNS {
            self.full = true;
            return;
        }
        let new_rows = (row + 1).saturating_sub(self.rows.len());
        let held = self.rows.get(row).map_or(0, Vec::len);
        let new_cells = (column + 1).saturating_sub(held);
        if self.cells + new_rows + new_cells > MAX_CELLS {
            self.full = true;
            return;
        }
        self.cells += new_rows + new_cells;
        if new_rows > 0 {
            self.rows.resize_with(row + 1, Vec::new);
        }
        let cells = &mut self.rows[row];
        if new_cells > 0 {
            cells.resize_with(column + 1, || Value {
                text: String::new(),
                number: false,
            });
        }
        cells[column] = value;
    }

    fn put_row(&mut self, row: usize) {
        let new = (row + 1).saturating_sub(self.rows.len());
        if self.cells + new <= MAX_CELLS {
            self.cells += new;
            self.rows.resize_with(row + 1, Vec::new);
        }
    }

    fn sheet(self, name: String, cut: bool) -> Sheet {
        let columns = self.rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut widths = vec![NARROW; columns];
        for row in &self.rows {
            for (width, v) in widths.iter_mut().zip(row) {
                // No fewer bytes than characters: most need no counting.
                if v.text.len() > *width && *width < WIDE {
                    *width = (*width).max(v.text.chars().take(WIDE).count());
                }
            }
        }
        Sheet {
            name,
            rows: self.rows,
            widths: widths.into_iter().map(|w| w as u16).collect(),
            cut,
        }
    }
}

/// One line, and not so long that drawing it would stall.
fn tidy(text: String) -> String {
    const MOST: usize = 500;
    if text.len() <= MOST && !text.contains(|c: char| c.is_control()) {
        return text;
    }
    let mut out: String = text
        .chars()
        .take(MOST)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if text.chars().nth(MOST).is_some() {
        out.push('…');
    }
    out
}

fn value(c: &Cell) -> Value {
    Value {
        number: matches!(c, Cell::Number(_) | Cell::Date(..)),
        text: tidy(match c {
            // Without the tail that binary fractions leave: 0.1 + 0.2.
            Cell::Number(v) => plain_number(*v),
            c => c.text(),
        }),
    }
}

pub(crate) fn plain_number(v: f64) -> String {
    let short = format!("{v:.14e}").parse::<f64>().unwrap_or(v);
    short.to_string()
}

fn others(path: &Path) -> Option<Vec<Sheet>> {
    let mut book = calamine::open_workbook_auto(path).ok()?;
    let mut sheets = Vec::new();
    for name in book.sheet_names() {
        // Charts have a tab but no cells.
        let Ok(range) = book.worksheet_range(&name) else {
            continue;
        };
        let (top, left) = range.start().unwrap_or((0, 0));
        let mut grid = Grid::default();
        for (row, column, data) in range.used_cells() {
            grid.put(
                top as usize + row,
                left as usize + column,
                value(&cell(data)),
            );
        }
        let cut = grid.full;
        sheets.push(grid.sheet(name, cut));
    }
    Some(sheets)
}

/// Read a cell at a time, so that one stray cell a million rows down costs
/// nothing.
fn open_xml(path: &Path) -> Option<Vec<Sheet>> {
    let styles = styles(path);
    let mut book: Xlsx<_> = calamine::open_workbook(path).ok()?;
    let unworked = awaiting_values(path);
    let mut sheets = Vec::new();
    let mut read = 0usize;
    for name in book.sheet_names() {
        let Ok(mut cells) = book.worksheet_cells_reader(&name) else {
            continue;
        };
        let mut grid = Grid::default();
        let mut cut = false;
        while let Ok(Some((found, style))) = cells.next_cell_with_style_id() {
            read += 1;
            // Cells past the edges are passed over, but not for ever.
            if read > 2 * MAX_CELLS {
                cut = true;
                break;
            }
            let (row, column) = found.get_position();
            let data: &DataRef = found.get_value();
            let data = Data::from(data.clone());
            let shown = match (&data, styles.get(style)) {
                (Data::Float(v), Some(Some(form))) => Value {
                    text: form.show(*v),
                    number: true,
                },
                (Data::Int(v), Some(Some(form))) => Value {
                    text: form.show(*v as f64),
                    number: true,
                },
                _ => value(&cell(&data)),
            };
            grid.put(row as usize, column as usize, shown);
        }
        cut |= grid.full;
        drop(cells);
        if unworked {
            formulas_as_written(&mut book, &name, &mut grid);
        }
        sheets.push(grid.sheet(name, cut));
    }
    Some(sheets)
}

/// Whether the workbook asks to have its formulas worked out when opened, as
/// one saved by Periscope does. A new formula has no value until then.
fn awaiting_values(path: &Path) -> bool {
    let read = || -> Option<Vec<u8>> {
        let mut archive = zip::ZipArchive::new(BufReader::new(File::open(path).ok()?)).ok()?;
        crate::text::entry(&mut archive, "xl/workbook.xml", 8 * 1024 * 1024).ok()
    };
    read().is_some_and(|x| String::from_utf8_lossy(&x).contains("fullCalcOnLoad=\"1\""))
}

fn formulas_as_written<R: Read + Seek>(book: &mut Xlsx<R>, name: &str, grid: &mut Grid) {
    let Ok(mut cells) = book.worksheet_cells_reader(name) else {
        return;
    };
    let mut read = 0;
    while let Ok(Some(cell)) = cells.next_formula() {
        read += 1;
        if read > 2 * MAX_CELLS {
            break;
        }
        let (row, column) = cell.get_position();
        let (row, column) = (row as usize, column as usize);
        let shown = grid.rows.get(row).and_then(|r| r.get(column));
        if !cell.get_value().is_empty() && shown.is_none_or(|v| v.text.is_empty()) {
            let text = tidy(format!("={}", cell.get_value()));
            grid.put(
                row,
                column,
                Value {
                    text,
                    number: false,
                },
            );
        }
    }
}

/// The parts of a number format that change how a number reads.
#[derive(Clone, Default, PartialEq, Debug)]
pub(crate) struct Form {
    pub(crate) percent: bool,
    pub(crate) grouped: bool,
    decimals: Option<usize>,
    pub(crate) before: String,
    pub(crate) after: String,
}

impl Form {
    /// `None` for a format that says nothing this can use.
    pub(crate) fn of(id: u32, code: Option<&str>) -> Option<Form> {
        let code = match (code, id) {
            (Some(code), _) => code,
            (None, 2) => "0.00",
            (None, 3) => "#,##0",
            (None, 4) => "#,##0.00",
            (None, 5 | 6) => "$#,##0",
            (None, 7 | 8) => "$#,##0.00",
            (None, 9) => "0%",
            (None, 10) => "0.00%",
            (None, 37 | 38) => "#,##0",
            (None, 39 | 40) => "#,##0.00",
            (None, 42) => "$#,##0",
            (None, 44) => "$#,##0.00",
            _ => return None,
        };
        // Only the form for positive numbers.
        let code = code.split(';').next().unwrap_or_default();
        let mut form = Form::default();
        let mut digits = false;
        let mut point = false;
        let mut chars = code.chars();
        while let Some(c) = chars.next() {
            let literal = |form: &mut Form, text: &str| {
                let side = if digits {
                    &mut form.after
                } else {
                    &mut form.before
                };
                side.push_str(text);
            };
            match c {
                '0' | '#' | '?' => {
                    digits = true;
                    if point && c == '0' {
                        form.decimals = Some(form.decimals.unwrap_or(0) + 1);
                    }
                }
                '.' => {
                    point = true;
                    form.decimals.get_or_insert(0);
                }
                ',' => form.grouped |= digits,
                '%' => form.percent = true,
                '"' => {
                    let text: String = chars.by_ref().take_while(|&c| c != '"').collect();
                    literal(&mut form, &text);
                }
                '\\' => {
                    if let Some(c) = chars.next() {
                        literal(&mut form, &c.to_string());
                    }
                }
                // A colour, a condition, or a currency by its country.
                '[' => {
                    let text: String = chars.by_ref().take_while(|&c| c != ']').collect();
                    if let Some(money) = text.strip_prefix('$') {
                        literal(&mut form, money.split('-').next().unwrap_or_default());
                    }
                }
                // Room left or filled, which means nothing here.
                '_' | '*' => {
                    chars.next();
                }
                '$' | '€' | '£' | '¥' => literal(&mut form, &c.to_string()),
                // Dates, times, fractions and powers are left alone.
                'y' | 'm' | 'd' | 'h' | 's' | '/' | 'E' | 'e' | '@' => return None,
                ' ' => literal(&mut form, " "),
                _ => {}
            }
        }
        if digits && form.decimals.is_none() {
            form.decimals = Some(0);
        }
        form.before = form.before.trim_start().to_string();
        form.after = form.after.trim_end().to_string();
        digits.then_some(form)
    }

    pub(crate) fn show(&self, v: f64) -> String {
        let v = if self.percent { v * 100.0 } else { v };
        let decimals = self.decimals.unwrap_or(0).min(15);
        let digits = format!("{:.decimals$}", v.abs());
        let (whole, rest) = digits.split_at(digits.find('.').unwrap_or(digits.len()));
        let mut out = String::new();
        if v < 0.0 && digits.bytes().any(|b| b.is_ascii_digit() && b != b'0') {
            out.push('-');
        }
        out.push_str(&self.before);
        for (i, c) in whole.chars().enumerate() {
            if self.grouped && i > 0 && (whole.len() - i) % 3 == 0 {
                out.push(',');
            }
            out.push(c);
        }
        out.push_str(rest);
        if self.percent {
            out.push('%');
        }
        out.push_str(&self.after);
        out
    }
}

/// The number format of each cell style of a workbook, by its number.
fn styles(path: &Path) -> Vec<Option<Form>> {
    let read = || -> Option<Vec<u8>> {
        let mut archive = zip::ZipArchive::new(BufReader::new(File::open(path).ok()?)).ok()?;
        crate::text::entry(&mut archive, "xl/styles.xml", 8 * 1024 * 1024).ok()
    };
    read().map(|xml| forms(&xml)).unwrap_or_default()
}

fn attribute<R: Read + Seek>(
    e: &quick_xml::events::BytesStart,
    reader: &quick_xml::Reader<R>,
    name: &[u8],
) -> Option<String> {
    let found = e.attributes().flatten().find(|a| a.key.as_ref() == name)?;
    found
        .decode_and_unescape_value(reader.decoder())
        .ok()
        .map(|v| v.into_owned())
}

fn forms(xml: &[u8]) -> Vec<Option<Form>> {
    let mut reader = quick_xml::Reader::from_reader(std::io::Cursor::new(xml));
    let mut buffer = Vec::new();
    let mut codes = std::collections::HashMap::new();
    let mut styles = Vec::new();
    let mut cell_styles = false;
    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Start(e) | Event::Empty(e)) => match e.local_name().as_ref() {
                b"numFmt" => {
                    let id =
                        attribute(&e, &reader, b"numFmtId").and_then(|v| v.parse::<u32>().ok());
                    let code = attribute(&e, &reader, b"formatCode");
                    if let (Some(id), Some(code)) = (id, code) {
                        codes.insert(id, code);
                    }
                }
                b"cellXfs" => cell_styles = true,
                b"xf" if cell_styles && styles.len() < 65_536 => {
                    let id = attribute(&e, &reader, b"numFmtId")
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(0);
                    styles.push(Form::of(id, codes.get(&id).map(String::as_str)));
                }
                _ => {}
            },
            Ok(Event::End(e)) if e.local_name().as_ref() == b"cellXfs" => cell_styles = false,
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buffer.clear();
    }
    styles
}

/// The letters a spreadsheet heads column `n` with, counting from nought.
pub fn column_name(mut n: usize) -> String {
    let mut name = Vec::new();
    loop {
        name.push(b'A' + (n % 26) as u8);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    name.reverse();
    String::from_utf8_lossy(&name).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_formats() {
        let show = |id, code: Option<&str>, v| Form::of(id, code).map(|f| f.show(v));
        assert_eq!(show(10, None, 0.256), Some("25.60%".into()));
        assert_eq!(show(4, None, -1234567.5), Some("-1,234,567.50".into()));
        assert_eq!(show(164, Some("\"$\"#,##0"), 1500.0), Some("$1,500".into()));
        assert_eq!(
            show(165, Some("#,##0.00\\ [$€-407]"), 2.0),
            Some("2.00 €".into())
        );
        assert_eq!(show(14, Some("yyyy-mm-dd"), 1.0), None);
        assert_eq!(show(0, None, 1.0), None);
    }

    #[test]
    fn column_letters() {
        assert_eq!(column_name(0), "A");
        assert_eq!(column_name(25), "Z");
        assert_eq!(column_name(26), "AA");
        assert_eq!(column_name(255), "IV");
    }

    #[test]
    fn a_csv_file_keeps_its_places() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.csv");
        std::fs::write(&path, "name,size\n\"a, b\",1.50\n\nx,0.1\n").unwrap();
        let table = table(&path).unwrap();
        let sheet = &table.sheets[0];
        assert_eq!(sheet.rows.len(), 4);
        assert_eq!(sheet.rows[1][0].text, "a, b");
        assert!(sheet.rows[1][1].number);
        assert!(sheet.rows[2].is_empty());
        assert_eq!(sheet.widths, [4, 4]);
    }
}
