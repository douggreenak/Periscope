//! A document set in type: headings, lists, tables and the rest, in a text view
//! that wraps to the window.

use gtk::prelude::*;
use gtk::{glib, pango};
use periscope_core::{Block, Document, Span, Style};

/// The widest a line of words gets, however wide the window.
const MEASURE: i32 = 760;
/// Tables past this many cells are set as plain rows, which cost far less.
const MOST_BOXED: usize = 1500;

pub struct Page {
    pub root: gtk::ScrolledWindow,
    pub view: gtk::TextView,
}

impl Page {
    pub fn new() -> Page {
        let view = gtk::TextView::new();
        view.set_editable(false);
        view.set_cursor_visible(false);
        view.set_wrap_mode(gtk::WrapMode::WordChar);
        view.set_top_margin(24);
        view.set_bottom_margin(32);
        view.set_pixels_inside_wrap(3);
        view.set_extra_menu(Some(&crate::files::menu()));
        let root = gtk::ScrolledWindow::new();
        root.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        root.set_child(Some(&view));
        // Kept to the middle of a wide window.
        let weak = view.downgrade();
        root.hadjustment().connect_changed(move |a| {
            let Some(view) = weak.upgrade() else {
                return;
            };
            let margin = ((a.page_size() as i32 - MEASURE) / 2).max(24);
            if view.left_margin() != margin {
                // Not while the view is being laid out.
                glib::idle_add_local_once(move || {
                    view.set_left_margin(margin);
                    view.set_right_margin(margin);
                });
            }
        });
        Page { root, view }
    }

    pub fn show(&self, document: &Document) {
        let buffer = gtk::TextBuffer::new(None);
        self.view.set_buffer(Some(&buffer));
        tags(&buffer);
        let mut boxed = 0;
        for block in &document.blocks {
            match block {
                Block::Heading(level, spans) => {
                    let name = format!("h{level}");
                    put(&buffer, spans, &[&name]);
                    line(&buffer, &[&name]);
                }
                Block::Paragraph(spans) => {
                    put(&buffer, spans, &["p"]);
                    line(&buffer, &["p"]);
                }
                Block::Item(depth, marker, spans) => {
                    let name = format!("li{depth}");
                    let marker = if marker.is_empty() { " " } else { marker };
                    add(&buffer, &format!("{marker}\t"), &[&name]);
                    put(&buffer, spans, &[&name]);
                    line(&buffer, &[&name]);
                }
                Block::Quote(spans) => {
                    put(&buffer, spans, &["quote"]);
                    line(&buffer, &["quote"]);
                }
                Block::Code(text) => {
                    add(&buffer, text, &["pre"]);
                    line(&buffer, &["pre"]);
                    line(&buffer, &["gap"]);
                }
                Block::Rule => {
                    add(&buffer, "───────────────", &["rule"]);
                    line(&buffer, &["rule"]);
                }
                Block::Table(rows) => {
                    let cells: usize = rows.iter().map(Vec::len).sum();
                    if boxed + cells <= MOST_BOXED {
                        boxed += cells;
                        let mut end = buffer.end_iter();
                        let anchor = buffer.create_child_anchor(&mut end);
                        self.view.add_child_at_anchor(&table(rows), &anchor);
                        line(&buffer, &["p"]);
                    } else {
                        for row in rows {
                            let words: Vec<String> = row.iter().map(|c| plain(c)).collect();
                            add(&buffer, &words.join("\t"), &["pre"]);
                            line(&buffer, &["pre"]);
                        }
                        line(&buffer, &["gap"]);
                    }
                }
            }
        }
        buffer.place_cursor(&buffer.start_iter());
        self.root.vadjustment().set_value(0.0);
    }

    /// Lets go of the last document.
    pub fn clear(&self) {
        self.view.set_buffer(Some(&gtk::TextBuffer::new(None)));
    }
}

fn plain(spans: &[Span]) -> String {
    spans.iter().map(|s| s.text.replace('\n', " ")).collect()
}

fn tags(buffer: &gtk::TextBuffer) {
    let tag = |name: &str, set: &dyn Fn(&gtk::TextTag)| {
        let tag = gtk::TextTag::new(Some(name));
        set(&tag);
        buffer.tag_table().add(&tag);
    };
    for (level, scale) in [1.9, 1.5, 1.25, 1.1, 1.0, 1.0].into_iter().enumerate() {
        tag(&format!("h{}", level + 1), &|t| {
            t.set_scale(scale);
            t.set_weight(700);
            t.set_pixels_above_lines(14);
            t.set_pixels_below_lines(8);
        });
    }
    tag("p", &|t| t.set_pixels_below_lines(10));
    tag("gap", &|t| t.set_scale(0.6));
    for depth in 0..=6 {
        tag(&format!("li{depth}"), &|t| {
            let text = 28 * (depth + 1);
            t.set_accumulative_margin(true);
            t.set_left_margin(text);
            // The marker hangs to the left of the words.
            t.set_indent(-20);
            let mut stops = pango::TabArray::new(1, true);
            stops.set_tab(0, pango::TabAlign::Left, 20);
            t.set_tabs(Some(&stops));
            t.set_pixels_below_lines(4);
        });
    }
    let grey = gtk::gdk::RGBA::new(0.5, 0.5, 0.5, 1.0);
    let shade = gtk::gdk::RGBA::new(0.5, 0.5, 0.5, 0.14);
    tag("quote", &|t| {
        t.set_accumulative_margin(true);
        t.set_left_margin(28);
        t.set_style(pango::Style::Italic);
        t.set_foreground_rgba(Some(&grey));
        t.set_pixels_below_lines(10);
    });
    tag("pre", &|t| {
        t.set_family(Some("monospace"));
        t.set_scale(0.92);
        t.set_paragraph_background_rgba(Some(&shade));
        t.set_accumulative_margin(true);
        t.set_left_margin(12);
        t.set_wrap_mode(gtk::WrapMode::Char);
        t.set_pixels_inside_wrap(0);
    });
    tag("rule", &|t| {
        t.set_justification(gtk::Justification::Center);
        t.set_foreground_rgba(Some(&grey));
        t.set_pixels_above_lines(6);
        t.set_pixels_below_lines(14);
    });
    tag("b", &|t| t.set_weight(700));
    tag("i", &|t| t.set_style(pango::Style::Italic));
    tag("s", &|t| t.set_strikethrough(true));
    tag("code", &|t| {
        t.set_family(Some("monospace"));
        t.set_background_rgba(Some(&shade));
    });
    tag("link", &|t| {
        t.set_foreground_rgba(Some(&gtk::gdk::RGBA::new(0.21, 0.52, 0.89, 1.0)));
        t.set_underline(pango::Underline::Single);
    });
}

fn add(buffer: &gtk::TextBuffer, text: &str, tags: &[&str]) {
    let mut end = buffer.end_iter();
    buffer.insert_with_tags_by_name(&mut end, &text.replace('\0', ""), tags);
}

/// Ends a paragraph; its tags cover the break, so that spacing applies.
fn line(buffer: &gtk::TextBuffer, tags: &[&str]) {
    add(buffer, "\n", tags);
}

fn put(buffer: &gtk::TextBuffer, spans: &[Span], block: &[&str]) {
    for span in spans {
        let Style {
            bold,
            italic,
            code,
            strike,
            link,
        } = span.style;
        let mut tags = block.to_vec();
        let kinds = [
            (bold, "b"),
            (italic, "i"),
            (code, "code"),
            (strike, "s"),
            (link, "link"),
        ];
        tags.extend(kinds.iter().filter(|k| k.0).map(|k| k.1));
        // A new paragraph would start the block's spacing and marker again.
        add(buffer, &span.text.replace('\n', "\u{2028}"), &tags);
    }
}

fn table(rows: &[Vec<Vec<Span>>]) -> gtk::Widget {
    let grid = gtk::Grid::new();
    grid.add_css_class("card");
    grid.set_margin_bottom(6);
    let columns = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
    // A label left to itself wraps to a letter a line here, so each column is
    // given the room its longest cell asks for, within its share.
    let wide: Vec<i32> = (0..columns)
        .map(|c| {
            let longest = rows
                .iter()
                .filter_map(|r| r.get(c))
                .map(|spans| plain(spans).chars().count())
                .max();
            // Room to spare: a "character" is an average one.
            let asked = longest.unwrap_or(0) as i32 * 5 / 4 + 1;
            asked.clamp(2, (72 / columns as i32).clamp(8, 44))
        })
        .collect();
    for (r, row) in rows.iter().enumerate() {
        for (c, spans) in row.iter().enumerate() {
            let label = gtk::Label::new(None);
            label.set_markup(&markup(spans));
            label.set_wrap(true);
            label.set_wrap_mode(pango::WrapMode::WordChar);
            label.set_width_chars(wide[c]);
            label.set_max_width_chars(wide[c]);
            label.set_xalign(0.0);
            label.set_yalign(0.0);
            label.set_selectable(true);
            label.set_margin_start(10);
            label.set_margin_end(10);
            label.set_margin_top(5);
            label.set_margin_bottom(5);
            grid.attach(&label, c as i32, r as i32 * 2, 1, 1);
        }
        if r + 1 < rows.len() {
            let rule = gtk::Separator::new(gtk::Orientation::Horizontal);
            grid.attach(&rule, 0, r as i32 * 2 + 1, columns as i32, 1);
        }
    }
    grid.upcast()
}

fn markup(spans: &[Span]) -> String {
    let mut out = String::new();
    for span in spans {
        let mut text = glib::markup_escape_text(&span.text.replace('\0', "")).to_string();
        for (wanted, tag) in [
            (span.style.bold, "b"),
            (span.style.italic, "i"),
            (span.style.code, "tt"),
            (span.style.strike, "s"),
            (span.style.link, "u"),
        ] {
            if wanted {
                text = format!("<{tag}>{text}</{tag}>");
            }
        }
        out.push_str(&text);
    }
    out
}
