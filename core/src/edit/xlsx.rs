//! Changing cells of an Excel workbook. A changed cell keeps its style; every
//! other byte of the sheet, and every other part of the file, stays as it was.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use super::xml::{escape, parse, splice, tag, El};
use super::{Package, Value};
use crate::grid::{plain_number, Form};

pub const MAX_ROW: usize = 1_048_576;
pub const MAX_COLUMN: usize = 16_384;

struct Style {
    form: Option<Form>,
    date: bool,
}

struct Page {
    xml: Vec<u8>,
    root: El,
    /// Why nothing here can be changed.
    protected: bool,
    /// Ranges that cannot be changed, and why.
    locks: Vec<(Area, &'static str, bool)>,
}

#[derive(Clone, Copy)]
struct Area {
    top: usize,
    left: usize,
    bottom: usize,
    right: usize,
}

impl Area {
    fn of(text: &str) -> Option<Area> {
        let (a, b) = text.split_once(':').unwrap_or((text, text));
        let (top, left) = place(a)?;
        let (bottom, right) = place(b)?;
        Some(Area {
            top,
            left,
            bottom,
            right,
        })
    }

    fn holds(&self, row: usize, column: usize) -> bool {
        (self.top..=self.bottom).contains(&row) && (self.left..=self.right).contains(&column)
    }
}

/// Row and column, from nought, of `B3`.
fn place(text: &str) -> Option<(usize, usize)> {
    let text = text.replace('$', "");
    let at = text.find(|c: char| !c.is_ascii_alphabetic())?;
    let column = text[..at].bytes().try_fold(0usize, |n, b| {
        n.checked_mul(26)?
            .checked_add(usize::from(b.to_ascii_uppercase() - b'A') + 1)
    })?;
    let row: usize = text[at..].parse().ok()?;
    Some((row.checked_sub(1)?, column.checked_sub(1)?))
}

pub struct Book {
    /// Name and part of each sheet of cells.
    sheets: Vec<(String, String)>,
    pages: HashMap<String, Page>,
    strings: Vec<String>,
    styles: Vec<Style>,
    since_1904: bool,
    edits: BTreeMap<(usize, usize, usize), String>,
}

/// Where `target`, named in the relationships of `from`, is in the archive.
fn resolve(from: &str, target: &str) -> String {
    if let Some(rooted) = target.strip_prefix('/') {
        return rooted.to_string();
    }
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for part in target.split('/') {
        match part {
            ".." => {
                parts.pop();
            }
            "." => {}
            p => parts.push(p),
        }
    }
    parts.join("/")
}

fn rels_of(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((folder, name)) => format!("{folder}/_rels/{name}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

/// Id, type and target of each relationship of `part`.
fn related(package: &Package, part: &str) -> Vec<(String, String, String)> {
    let Some(root) = package.read(&rels_of(part)).and_then(|x| parse(&x).ok()) else {
        return Vec::new();
    };
    root.elements()
        .filter(|e| e.attr("TargetMode") != Some("External"))
        .map(|e| {
            let get = |n| e.attr(n).unwrap_or_default().to_string();
            (get("Id"), get("Type"), resolve(part, &get("Target")))
        })
        .collect()
}

const WORKBOOK: &str = "xl/workbook.xml";

fn is_date(id: u32, code: Option<&str>) -> bool {
    let Some(code) = code else {
        return matches!(id, 14..=22 | 45..=47);
    };
    let (mut quoted, mut bracket, mut skip) = (false, false, false);
    code.chars().any(|c| {
        if skip {
            skip = false;
        } else if quoted {
            quoted = c != '"';
        } else if bracket {
            bracket = c != ']';
        } else {
            match c {
                '"' => quoted = true,
                '[' => bracket = true,
                '\\' | '_' | '*' => skip = true,
                'y' | 'm' | 'd' | 'h' | 's' | 'Y' | 'M' | 'D' | 'H' | 'S' => return true,
                _ => {}
            }
        }
        false
    })
}

fn styles(package: &Package) -> Vec<Style> {
    let Some(root) = package.read("xl/styles.xml").and_then(|x| parse(&x).ok()) else {
        return Vec::new();
    };
    let mut codes = HashMap::new();
    for f in root.child("numFmts").into_iter().flat_map(El::elements) {
        let id = f.attr("numFmtId").and_then(|v| v.parse::<u32>().ok());
        if let (Some(id), Some(code)) = (id, f.attr("formatCode")) {
            codes.insert(id, code.to_string());
        }
    }
    root.child("cellXfs")
        .into_iter()
        .flat_map(El::elements)
        .map(|x| {
            let id = x.attr("numFmtId").and_then(|v| v.parse().ok()).unwrap_or(0);
            let code = codes.get(&id).map(String::as_str);
            Style {
                form: Form::of(id, code),
                date: is_date(id, code),
            }
        })
        .collect()
}

/// The words of a string, leaving out the guides to how it is said.
fn said(e: &El, out: &mut String) {
    for child in e.elements() {
        match child.local() {
            "t" => child.words(out),
            "r" => said(child, out),
            _ => {}
        }
    }
}

/// Days since the end of 1899.
fn serial(text: &str, since_1904: bool) -> Option<f64> {
    let (date, time) = text.split_once(' ').unwrap_or((text, ""));
    let mut parts = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    if parts.next().is_some() || !(1900..=9999).contains(&y) || !(1..=12).contains(&m) {
        return None;
    }
    // Days from the civil calendar (Howard Hinnant's way).
    let year = if m <= 2 { y - 1 } else { y };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let day = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    let days = day + 25_569;
    if !(1..=31).contains(&d) || written_date(days as f64, false) != date_text(y, m, d) {
        return None;
    }
    let mut part = 0.0;
    if !time.is_empty() {
        let mut t = time.split(':').map(|p| p.parse::<u32>().ok());
        let (h, min) = (t.next()??, t.next()??);
        let s = t.next().unwrap_or(Some(0))?;
        if h > 23 || min > 59 || s > 59 {
            return None;
        }
        part = f64::from(h * 3600 + min * 60 + s) / 86_400.0;
    }
    let shift = if since_1904 { 1462 } else { 0 };
    Some((days - shift) as f64 + part)
}

fn date_text(y: i64, m: i64, d: i64) -> String {
    format!("{y:04}-{m:02}-{d:02}")
}

fn written_date(value: f64, since_1904: bool) -> String {
    let value = value + if since_1904 { 1462.0 } else { 0.0 };
    let seconds = (value * 86_400.0).round() as i64;
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let z = days - 25_569 + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z - era * 146_097;
    let yoe = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * of_year + 2) / 153;
    let d = of_year - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let mut out = date_text(y, m, d);
    if rest != 0 {
        out.push_str(&format!(
            " {:02}:{:02}:{:02}",
            rest / 3600,
            rest / 60 % 60,
            rest % 60
        ));
    }
    out
}

/// What goes into a cell.
enum Entry {
    Nothing,
    Number(f64),
    Bool(bool),
    Text(String),
    Formula(String),
}

pub fn number(text: &str, form: Option<&Form>) -> Option<f64> {
    let mut t = text.trim().to_string();
    if let Some(form) = form {
        // As the cell shows it: $1,850.00
        if form.grouped {
            t.retain(|c| c != ',');
        }
        for mark in [form.before.trim(), form.after.trim()] {
            if !mark.is_empty() {
                t = t.replacen(mark, "", 1);
            }
        }
        if form.percent {
            if let Some(n) = t.strip_suffix('%') {
                return plain(n).map(|v| v / 100.0);
            }
        }
    }
    plain(&t)
}

fn plain(text: &str) -> Option<f64> {
    match crate::export::tables::guess(text.to_string()) {
        crate::export::tables::Cell::Number(v) => Some(v),
        _ => None,
    }
}

/// Excel reads `_x0041_` in a string as `A`.
fn guarded(text: &str) -> String {
    text.replace("_x", "_x005F_x")
}

impl Book {
    pub fn open(package: &Package) -> Result<Book, String> {
        let bad = || "This workbook is not laid out in a way Periscope can change.".to_string();
        let root = parse(&package.read(WORKBOOK).ok_or_else(bad)?)?;
        let relations = related(package, WORKBOOK);
        let mut sheets = Vec::new();
        for sheet in root.child("sheets").into_iter().flat_map(El::elements) {
            let name = sheet.attr("name").ok_or_else(bad)?;
            let id = sheet
                .attrs
                .iter()
                .find(|(n, _)| n.ends_with(":id"))
                .ok_or_else(bad)?;
            if let Some((_, kind, part)) = relations.iter().find(|r| r.0 == id.1) {
                if kind.ends_with("/worksheet") {
                    sheets.push((name.to_string(), part.clone()));
                }
            }
        }
        let strings = relations
            .iter()
            .find(|r| r.1.ends_with("/sharedStrings"))
            .and_then(|r| package.read(&r.2))
            .map(|x| parse(&x))
            .transpose()?
            .map(|root| {
                root.elements()
                    .map(|si| {
                        let mut out = String::new();
                        said(si, &mut out);
                        out
                    })
                    .collect()
            })
            .unwrap_or_default();
        let since_1904 = root
            .child("workbookPr")
            .and_then(|p| p.attr("date1904"))
            .is_some_and(|v| v == "1" || v == "true");
        Ok(Book {
            sheets,
            pages: HashMap::new(),
            strings,
            styles: styles(package),
            since_1904,
            edits: BTreeMap::new(),
        })
    }

    pub fn dirty(&self) -> bool {
        !self.edits.is_empty()
    }

    fn page(&mut self, package: &Package, sheet: &str) -> Result<(usize, &Page), String> {
        let i = self
            .sheets
            .iter()
            .position(|s| s.0 == sheet)
            .ok_or("There are no cells on this sheet.")?;
        let part = self.sheets[i].1.clone();
        if !self.pages.contains_key(&part) {
            let xml = package
                .read(&part)
                .ok_or("The sheet is too large to edit.")?;
            let root = parse(&xml)?;
            let page = read_page(package, &part, xml, root);
            self.pages.insert(part.clone(), page);
        }
        Ok((i, &self.pages[&part]))
    }

    /// What to put in the box for a cell, or why it cannot be changed.
    pub fn input(
        &mut self,
        package: &Package,
        sheet: &str,
        row: usize,
        column: usize,
    ) -> Result<String, String> {
        if row >= MAX_ROW || column >= MAX_COLUMN {
            return Err("That is past the end of the sheet.".to_string());
        }
        let (i, _) = self.page(package, sheet)?;
        let page = &self.pages[&self.sheets[i].1];
        if page.protected {
            return Err("This sheet is protected. Remove the protection in Excel first.".into());
        }
        if let Some(lock) = page
            .locks
            .iter()
            .find(|l| l.0.holds(row, column) && !(l.2 && (l.0.top, l.0.left) == (row, column)))
        {
            return Err(lock.1.to_string());
        }
        if let Some(edit) = self.edits.get(&(i, row, column)) {
            return Ok(edit.clone());
        }
        let Some(c) = find_cell(&page.root, row, column) else {
            return Ok(String::new());
        };
        if c.attr("cm").is_some() || c.attr("vm").is_some() {
            return Err("This cell holds data only Excel can change.".to_string());
        }
        if let Some(f) = c.child("f") {
            let mut text = String::new();
            f.words(&mut text);
            if f.attr("t") == Some("shared") && f.attr("ref").is_some() {
                return Err("Other cells copy their formula from this one.".to_string());
            }
            if !text.is_empty() {
                return Ok(format!("={text}"));
            }
        }
        let mut value = String::new();
        if let Some(v) = c.child("v") {
            v.words(&mut value);
        }
        let style = self.style(c);
        Ok(match c.attr("t") {
            Some("s") => value
                .parse::<usize>()
                .ok()
                .and_then(|i| self.strings.get(i))
                .cloned()
                .unwrap_or_default(),
            Some("inlineStr") => {
                let mut out = String::new();
                if let Some(is) = c.child("is") {
                    said(is, &mut out);
                }
                out
            }
            Some("b") => if value == "1" { "TRUE" } else { "FALSE" }.to_string(),
            Some("str" | "e" | "d") => value,
            _ => match value.parse::<f64>() {
                Ok(v) if style.is_some_and(|s| s.date) => written_date(v, self.since_1904),
                Ok(v) if style.is_some_and(|s| s.form.as_ref().is_some_and(|f| f.percent)) => {
                    format!("{}%", plain_number(v * 100.0))
                }
                Ok(v) => plain_number(v),
                Err(_) => value,
            },
        })
    }

    fn style(&self, c: &El) -> Option<&Style> {
        let s = c.attr("s").and_then(|s| s.parse().ok()).unwrap_or(0usize);
        self.styles.get(s)
    }

    fn entry(&self, text: &str, style: Option<&Style>) -> Result<Entry, String> {
        if text.is_empty() {
            return Ok(Entry::Nothing);
        }
        if let Some(formula) = text.strip_prefix('=').filter(|f| !f.is_empty()) {
            return if super::formula::well_formed(formula) {
                Ok(Entry::Formula(formula.to_string()))
            } else {
                Err(
                    "Periscope cannot be sure Excel would accept this formula. Type it in \
                     Excel, or start with ' to keep it as text."
                        .to_string(),
                )
            };
        }
        if let Some(text) = text.strip_prefix('\'') {
            return Ok(Entry::Text(text.to_string()));
        }
        if text.eq_ignore_ascii_case("true") || text.eq_ignore_ascii_case("false") {
            return Ok(Entry::Bool(text.eq_ignore_ascii_case("true")));
        }
        if style.is_some_and(|s| s.date) {
            if let Some(v) = serial(text.trim(), self.since_1904) {
                return Ok(Entry::Number(v));
            }
        }
        Ok(number(text, style.and_then(|s| s.form.as_ref()))
            .map_or_else(|| Entry::Text(text.to_string()), Entry::Number))
    }

    /// Sets a cell, and gives how it will read.
    pub fn set(
        &mut self,
        package: &Package,
        sheet: &str,
        row: usize,
        column: usize,
        text: &str,
    ) -> Result<Value, String> {
        let before = self.input(package, sheet, row, column)?;
        if text.chars().count() > 32_767 {
            return Err("A cell holds at most 32,767 characters.".to_string());
        }
        let (i, _) = self.page(package, sheet)?;
        let page = &self.pages[&self.sheets[i].1];
        let cell = find_cell(&page.root, row, column);
        let style = match cell {
            Some(c) => self.style(c),
            None => self.styles.get(new_style(&page.root, row, column)),
        };
        let shown = match self.entry(text, style)? {
            Entry::Nothing => Value::default(),
            Entry::Number(v) => Value {
                text: match style {
                    Some(s) if s.date => written_date(v, self.since_1904),
                    Some(Style { form: Some(f), .. }) => f.show(v),
                    _ => plain_number(v),
                },
                number: true,
            },
            Entry::Bool(v) => Value {
                text: if v { "TRUE" } else { "FALSE" }.to_string(),
                number: false,
            },
            Entry::Text(t) => Value {
                text: t,
                number: false,
            },
            Entry::Formula(f) => Value {
                text: format!("={f}"),
                number: false,
            },
        };
        // Left as it was, it is not written again.
        if text != before {
            self.edits.insert((i, row, column), text.to_string());
        }
        Ok(shown)
    }

    pub fn save(&self, package: &mut Package) -> Result<(), String> {
        let mut dropped_formula = false;
        for (i, (_, part)) in self.sheets.iter().enumerate() {
            let edits: Vec<((usize, usize), &str)> = self
                .edits
                .range((i, 0, 0)..(i + 1, 0, 0))
                .map(|(k, v)| ((k.1, k.2), v.as_str()))
                .collect();
            if edits.is_empty() {
                continue;
            }
            let page = self.pages.get(part).ok_or("The sheet was not read.")?;
            let xml = self.written(page, &edits, &mut dropped_formula)?;
            parse(&xml)?;
            package.put(part, xml);
        }
        recalculate(package, dropped_formula)
    }

    /// The new cell element for `text`.
    fn element(
        &self,
        prefix: &str,
        row: usize,
        column: usize,
        style: usize,
        text: &str,
    ) -> Result<String, String> {
        let p = prefix;
        let mut open = format!("<{p}c r=\"{}{}\"", crate::column_name(column), row + 1);
        if style > 0 {
            open.push_str(&format!(" s=\"{style}\""));
        }
        Ok(match self.entry(text, self.styles.get(style))? {
            Entry::Nothing => format!("{open}/>"),
            Entry::Number(v) => format!("{open}><{p}v>{v}</{p}v></{p}c>"),
            Entry::Bool(v) => format!("{open} t=\"b\"><{p}v>{}</{p}v></{p}c>", u8::from(v)),
            Entry::Text(t) => format!(
                "{open} t=\"inlineStr\"><{p}is><{p}t xml:space=\"preserve\">{}</{p}t></{p}is></{p}c>",
                escape(&guarded(&t))
            ),
            Entry::Formula(f) => format!("{open}><{p}f>{}</{p}f></{p}c>", escape(&f)),
        })
    }

    fn written(
        &self,
        page: &Page,
        edits: &[((usize, usize), &str)],
        dropped_formula: &mut bool,
    ) -> Result<Vec<u8>, String> {
        let data = page
            .root
            .child("sheetData")
            .ok_or("This sheet has no place for cells.")?;
        let p = page.root.prefix();
        let rows = numbered_rows(data);
        let mut by_row: BTreeMap<usize, Vec<(usize, &str)>> = BTreeMap::new();
        for &((row, column), text) in edits {
            by_row.entry(row).or_default().push((column, text));
        }
        let mut changes: Vec<(Range<usize>, String)> = Vec::new();
        // For a `<sheetData/>`, which is replaced whole.
        let mut all_new = String::new();
        for (row, cells) in by_row {
            let found = rows.iter().find(|r| r.0 == row).map(|r| r.1);
            let held: Vec<(usize, &El)> = found.map(numbered_cells).unwrap_or_default();
            let mut new_cells = Vec::new();
            for (column, text) in cells {
                match held.iter().find(|c| c.0 == column) {
                    Some(&(_, c)) => {
                        *dropped_formula |= c.child("f").is_some();
                        let style = c.attr("s").and_then(|s| s.parse().ok()).unwrap_or(0);
                        changes.push((c.start..c.end, self.element(p, row, column, style, text)?));
                    }
                    None => {
                        let style = new_style(&page.root, row, column);
                        new_cells.push((column, self.element(p, row, column, style, text)?));
                    }
                }
            }
            if new_cells.is_empty() {
                continue;
            }
            match found {
                Some(e) => {
                    // `spans` is only a hint, and would now be wrong.
                    let mut open = tag(e, |n| n == "spans");
                    if e.is_empty() {
                        let cells: String = new_cells.into_iter().map(|c| c.1).collect();
                        changes.push((e.start..e.end, format!("{open}>{cells}</{}>", e.name)));
                        continue;
                    }
                    open.push('>');
                    changes.push((e.start..e.inner, open));
                    for (column, xml) in new_cells {
                        let at = held
                            .iter()
                            .find(|c| c.0 > column)
                            .map_or(e.close, |c| c.1.start);
                        changes.push((at..at, xml));
                    }
                }
                None => {
                    let cells: String = new_cells.into_iter().map(|c| c.1).collect();
                    let xml = format!("<{p}row r=\"{}\">{cells}</{p}row>", row + 1);
                    if data.is_empty() {
                        all_new.push_str(&xml);
                    } else {
                        let at = rows
                            .iter()
                            .find(|r| r.0 > row)
                            .map_or(data.close, |r| r.1.start);
                        changes.push((at..at, xml));
                    }
                }
            }
        }
        if !all_new.is_empty() {
            changes.push((
                data.start..data.end,
                format!("<{0}>{all_new}</{0}>", data.name),
            ));
        }
        Ok(splice(&page.xml, changes))
    }
}

fn numbered_rows(data: &El) -> Vec<(usize, &El)> {
    let mut next = 0;
    data.elements()
        .filter(|e| e.local() == "row")
        .map(|e| {
            let at = e.attr("r").and_then(|r| r.parse::<usize>().ok());
            let row = at.and_then(|r| r.checked_sub(1)).unwrap_or(next);
            next = row + 1;
            (row, e)
        })
        .collect()
}

fn numbered_cells(row: &El) -> Vec<(usize, &El)> {
    let mut next = 0;
    row.elements()
        .filter(|e| e.local() == "c")
        .map(|e| {
            let column = e.attr("r").and_then(place).map_or(next, |p| p.1);
            next = column + 1;
            (column, e)
        })
        .collect()
}

fn find_cell(root: &El, row: usize, column: usize) -> Option<&El> {
    let data = root.child("sheetData")?;
    let found = numbered_rows(data).into_iter().find(|r| r.0 == row)?.1;
    numbered_cells(found)
        .into_iter()
        .find(|c| c.0 == column)
        .map(|c| c.1)
}

/// The style a cell that did not exist takes: its row's, or its column's.
fn new_style(root: &El, row: usize, column: usize) -> usize {
    let number = |v: Option<&str>| v.and_then(|v| v.parse::<usize>().ok());
    let of_row = root
        .child("sheetData")
        .and_then(|d| numbered_rows(d).into_iter().find(|r| r.0 == row))
        .filter(|r| matches!(r.1.attr("customFormat"), Some("1" | "true")))
        .and_then(|r| number(r.1.attr("s")));
    of_row
        .or_else(|| {
            root.child("cols")?
                .elements()
                .find(|c| {
                    let first = number(c.attr("min")).unwrap_or(0);
                    let last = number(c.attr("max")).unwrap_or(0);
                    (first..=last).contains(&(column + 1))
                })
                .and_then(|c| number(c.attr("style")))
        })
        .unwrap_or(0)
}

fn read_page(package: &Package, part: &str, xml: Vec<u8>, root: El) -> Page {
    let protected = root
        .child("sheetProtection")
        .and_then(|p| p.attr("sheet"))
        .is_some_and(|v| v == "1" || v == "true");
    let mut locks = Vec::new();
    for m in root.child("mergeCells").into_iter().flat_map(El::elements) {
        if let Some(a) = m.attr("ref").and_then(Area::of) {
            // All but its first cell, which holds what is shown.
            locks.push((a, "This cell is part of a merged cell.", true));
        }
    }
    let mut formulas = Vec::new();
    root.find("f", &mut formulas);
    for f in formulas {
        if matches!(f.attr("t"), Some("array" | "dataTable")) {
            if let Some(a) = f.attr("ref").and_then(Area::of) {
                locks.push((a, "This is part of an array formula.", false));
            }
        }
    }
    for (_, kind, target) in related(package, part) {
        let is_table = kind.ends_with("/table");
        if !is_table && !kind.ends_with("/pivotTable") {
            continue;
        }
        let Some(e) = package.read(&target).and_then(|x| parse(&x).ok()) else {
            continue;
        };
        if is_table {
            if let Some(mut a) = e.attr("ref").and_then(Area::of) {
                if e.attr("headerRowCount") != Some("0") {
                    a.bottom = a.top;
                    locks.push((a, "A table takes its column name from this cell.", false));
                }
            }
        } else if let Some(a) = e
            .child("location")
            .and_then(|l| l.attr("ref"))
            .and_then(Area::of)
        {
            locks.push((a, "This is part of a pivot table.", false));
        }
    }
    Page {
        xml,
        root,
        protected,
        locks,
    }
}

/// Has Excel work every formula out again when it opens the file, and forgets
/// the order it last did them in if a formula is gone.
fn recalculate(package: &mut Package, forget_order: bool) -> Result<(), String> {
    let xml = package
        .read(WORKBOOK)
        .ok_or("The workbook cannot be read.")?;
    let root = parse(&xml)?;
    let p = root.prefix();
    let change = match root.child("calcPr") {
        Some(c) => {
            let mut open = tag(c, |n| n == "fullCalcOnLoad");
            open.push_str(" fullCalcOnLoad=\"1\"");
            open.push_str(if c.is_empty() { "/>" } else { ">" });
            (c.start..c.inner, open)
        }
        None => {
            let after = [
                "sheets",
                "functionGroups",
                "externalReferences",
                "definedNames",
            ];
            let at = root
                .elements()
                .filter(|e| after.contains(&e.local()))
                .last()
                .ok_or("The workbook has no sheets.")?
                .end;
            (at..at, format!("<{p}calcPr fullCalcOnLoad=\"1\"/>"))
        }
    };
    let new = splice(&xml, vec![change]);
    parse(&new)?;
    package.put(WORKBOOK, new);
    if !forget_order {
        return Ok(());
    }
    let chain = related(package, WORKBOOK)
        .into_iter()
        .find(|r| r.1.ends_with("/calcChain"));
    if let Some((id, _, part)) = chain {
        for (list, of) in [
            (rels_of(WORKBOOK), ("Id", id.clone())),
            (
                "[Content_Types].xml".to_string(),
                ("PartName", format!("/{part}")),
            ),
        ] {
            let xml = package
                .read(&list)
                .ok_or("The workbook's index cannot be read.")?;
            let root = parse(&xml)?;
            let gone = root
                .elements()
                .filter(|e| e.attr(of.0) == Some(of.1.as_str()))
                .map(|e| (e.start..e.end, String::new()))
                .collect();
            let new = splice(&xml, gone);
            package.put(&list, new);
        }
        package.remove(&part);
    }
    Ok(())
}
