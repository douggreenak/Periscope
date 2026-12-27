//! Editing: what was asked changes, and nothing else does.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use periscope_core::{table, Editor};

fn file(dir: &Path, name: &str, data: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, data).unwrap();
    path
}

fn zipped(dir: &Path, name: &str, parts: &[(&str, &str)]) -> PathBuf {
    let path = dir.join(name);
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (name, data) in parts {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(data.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    path
}

fn part(path: &Path, name: &str) -> Option<String> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut out = String::new();
    zip.by_name(name).ok()?.read_to_string(&mut out).unwrap();
    Some(out)
}

fn workbook(dir: &Path, sheet: &str) -> PathBuf {
    let rels = r#"<Relationships><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="x/calcChain" Target="calcChain.xml"/></Relationships>"#;
    let book = r#"<workbook xmlns:r="r"><sheets><sheet name="One" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
    let types = r#"<Types><Override PartName="/xl/calcChain.xml" ContentType="c"/></Types>"#;
    zipped(
        dir,
        "book.xlsm",
        &[
            ("[Content_Types].xml", types),
            (
                "_rels/.rels",
                r#"<Relationships><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
            ),
            ("xl/workbook.xml", book),
            ("xl/_rels/workbook.xml.rels", rels),
            ("xl/worksheets/sheet1.xml", sheet),
            ("xl/calcChain.xml", "<calcChain/>"),
            ("xl/extra.bin", "the macros"),
        ],
    )
}

const SHEET: &str = r#"<?xml version="1.0"?><worksheet xmlns="m"><sheetData><row r="1" spans="1:2"><c r="A1" t="inlineStr"><is><t>name</t></is></c><c r="B1"><f>1+1</f><v>2</v></c></row><row r="3"><c r="A3"><v>7</v></c></row></sheetData><mergeCells count="1"><mergeCell ref="C1:D1"/></mergeCells><extLst><ext uri="unknown"/></extLst></worksheet>"#;

#[test]
fn a_workbook_keeps_everything_but_the_cells_changed() {
    let dir = tempfile::tempdir().unwrap();
    let path = workbook(dir.path(), SHEET);
    let mut editor = Editor::open(&path).unwrap();
    assert_eq!(editor.cell("One", 0, 1).unwrap(), "=1+1");
    assert!(editor.cell("One", 0, 3).is_err(), "inside a merged cell");
    assert!(editor.set_cell("One", 0, 1, "=SUM(").is_err());
    editor.set_cell("One", 0, 1, "5").unwrap();
    editor.set_cell("One", 1, 0, "a <b> & c").unwrap();
    editor.set_cell("One", 2, 2, "=A3*2").unwrap();
    editor.set_cell("One", 9, 0, "last").unwrap();
    editor.save_keeping(&dir.path().join("backups")).unwrap();

    let sheet = part(&path, "xl/worksheets/sheet1.xml").unwrap();
    assert!(sheet.contains(r#"<c r="A1" t="inlineStr"><is><t>name</t></is></c>"#));
    assert!(sheet.contains(r#"<extLst><ext uri="unknown"/></extLst></worksheet>"#));
    assert_eq!(part(&path, "xl/extra.bin").unwrap(), "the macros");
    assert!(part(&path, "xl/workbook.xml")
        .unwrap()
        .contains("fullCalcOnLoad=\"1\""));
    // A formula went, so the order they were worked out in goes too.
    assert_eq!(part(&path, "xl/calcChain.xml"), None);
    assert!(!part(&path, "[Content_Types].xml")
        .unwrap()
        .contains("calcChain"));

    let shown = table(&path).unwrap();
    let rows = &shown.sheets[0].rows;
    assert_eq!(rows[0][1].text, "5");
    assert_eq!(rows[1][0].text, "a <b> & c");
    assert_eq!(rows[2][2].text, "=A3*2");
    assert_eq!(rows[9][0].text, "last");
    assert_eq!(
        std::fs::read_dir(dir.path().join("backups"))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn nothing_is_saved_over_someone_elses_change() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), "a.txt", b"one\n");
    let mut editor = Editor::open(&path).unwrap();
    editor.set_text("two\n").unwrap();
    std::fs::write(&path, "three\n").unwrap();
    assert!(editor.save_keeping(&dir.path().join("b")).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"three\n");
}

#[test]
fn text_keeps_its_encoding_and_line_endings() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), "a.txt", b"caf\xe9\r\nb\nc\r\n");
    let mut editor = Editor::open(&path).unwrap();
    assert_eq!(editor.text(), "café\nb\nc\n");
    editor.set_text("café\nb!\nc\n").unwrap();
    editor.save_keeping(&dir.path().join("b")).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"caf\xe9\r\nb!\nc\r\n");
    editor.set_text("日本").unwrap();
    assert!(editor.save_keeping(&dir.path().join("b")).is_err());
}

#[test]
fn a_table_of_values_changes_only_its_fields() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), "a.csv", b"\"a\",b\r\n007,1.50\r\n");
    let mut editor = Editor::open(&path).unwrap();
    editor.set_cell("", 1, 0, "x,y").unwrap();
    editor.set_cell("", 0, 3, "d").unwrap();
    editor.set_cell("", 2, 1, "new").unwrap();
    editor.save_keeping(&dir.path().join("b")).unwrap();
    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"\"a\",b,,d\r\n\"x,y\",1.50\r\n,new\r\n"
    );
}

#[test]
fn a_document_keeps_its_runs_and_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let body = r#"<w:document xmlns:w="w"><w:body><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Big </w:t></w:r><w:r><w:drawing>art</w:drawing><w:t>red dog</w:t></w:r></w:p><w:p/><w:p><w:ins><w:r><w:t>new</w:t></w:r></w:ins></w:p></w:body></w:document>"#;
    let path = zipped(dir.path(), "a.docm", &[("word/document.xml", body)]);
    let mut editor = Editor::open(&path).unwrap();
    assert_eq!(editor.paragraphs().len(), 3);
    assert!(editor.set_paragraph(2, "old").is_err(), "tracked changes");
    editor.set_paragraph(0, "Big brown dog").unwrap();
    editor.set_paragraph(1, "a\tb").unwrap();
    editor.save_keeping(&dir.path().join("b")).unwrap();
    let body = part(&path, "word/document.xml").unwrap();
    assert!(
        body.contains("<w:rPr><w:b/></w:rPr><w:t>Big </w:t>"),
        "{body}"
    );
    assert!(body.contains("<w:drawing>art</w:drawing>"));
    assert!(body.contains("brown dog"));
    let editor = Editor::open(&path).unwrap();
    assert_eq!(editor.paragraph(0), "Big brown dog");
    assert_eq!(editor.paragraph(1), "a\tb");
    let mut editor = editor;
    assert_eq!(editor.text(), "Big brown dog\na\tb\nnew");
    assert!(editor.set_text("one line").is_err());
    assert!(editor.set_text("x\ny\nchanged tracked").is_err());
    assert!(!editor.dirty());
    editor.set_text("Big brown\u{2028}dog\na\tb\nnew").unwrap();
    assert_eq!(editor.paragraph(0), "Big brown\ndog");
}

#[test]
fn signed_and_locked_files_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let signed = zipped(dir.path(), "a.docx", &[("_xmlsignatures/sig1.xml", "<s/>")]);
    assert!(Editor::open(&signed).is_err());
    let locked = file(dir.path(), "a.xlsx", b"\xd0\xcf\x11\xe0 encrypted");
    assert!(Editor::open(&locked).is_err());
}
