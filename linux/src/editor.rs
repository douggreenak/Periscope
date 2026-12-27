//! Editing, in a window of its own: a clear step that cannot be taken by a
//! stray key while looking through files. Nothing is written until Save.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib, pango};
use periscope_core::{column_name, EditKind, Editor};

use crate::grid::Grid;

/// What a line break inside a paragraph is written as in the box.
const BREAK: &str = "\u{2028}";
/// Room to type past the end of a sheet.
const ROOM: (usize, usize) = (100, 8);

struct State {
    editor: RefCell<Editor>,
    path: std::path::PathBuf,
    window: adw::Window,
    toasts: adw::ToastOverlay,
    save: gtk::Button,
    body: Body,
    /// Allowed to close without asking.
    leaving: Cell<bool>,
    saved: Box<dyn Fn()>,
    said: RefCell<Option<adw::Toast>>,
}

enum Body {
    Words(gtk::TextView),
    Cells {
        grid: Grid,
        name: gtk::Label,
        entry: gtk::Entry,
        why: gtk::Label,
        /// The cell in the entry, and what it was given.
        held: RefCell<Option<(String, usize, usize, String)>>,
    },
}

/// Opens the editor over `parent`; `saved` is told each time the file is
/// written. An error says why it cannot be edited.
pub fn open(
    parent: &adw::ApplicationWindow,
    path: &Path,
    saved: impl Fn() + 'static,
) -> Result<(), String> {
    let editor = Editor::open(path)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();

    let window = adw::Window::new();
    window.set_transient_for(Some(parent));
    window.set_modal(true);
    window.set_default_size(
        parent.width().clamp(640, 1100),
        parent.height().clamp(480, 900),
    );
    let title = adw::WindowTitle::new(&format!("Editing {name}"), "");
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&title));
    header.set_show_end_title_buttons(false);
    header.set_show_start_title_buttons(false);
    let close = gtk::Button::with_label("Close");
    header.pack_start(&close);
    let save = gtk::Button::with_label("Save");
    save.add_css_class("suggested-action");
    save.set_tooltip_text(Some("Save (Ctrl+S)"));
    header.pack_end(&save);

    let note = match editor.note() {
        "" => "Nothing is changed until you press Save.".to_string(),
        note => format!("Nothing is changed until you press Save. {note}"),
    };
    let banner = gtk::Label::new(Some(&note));
    banner.set_wrap(true);
    banner.set_xalign(0.0);
    banner.add_css_class("dim-label");
    banner.set_margin_start(12);
    banner.set_margin_end(12);
    banner.set_margin_top(6);
    banner.set_margin_bottom(6);

    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&banner);
    content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let body = if editor.kind() == EditKind::Sheet {
        let table = periscope_core::table(path)
            .ok_or("The cells of this file could not be read.".to_string())?;
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        bar.set_margin_start(8);
        bar.set_margin_end(8);
        bar.set_margin_top(6);
        bar.set_margin_bottom(6);
        let name = gtk::Label::new(None);
        name.set_width_chars(8);
        name.add_css_class("heading");
        let entry = gtk::Entry::new();
        entry.set_hexpand(true);
        entry.set_placeholder_text(Some("Pick a cell, type, and press Enter"));
        bar.append(&name);
        bar.append(&entry);
        let why = gtk::Label::new(None);
        why.set_wrap(true);
        why.set_xalign(0.0);
        why.add_css_class("warning");
        why.set_margin_start(12);
        why.set_visible(false);
        let grid = Grid::new();
        grid.cells.set_room(ROOM.0, ROOM.1);
        grid.show(Rc::new(table));
        grid.root.set_vexpand(true);
        content.append(&bar);
        content.append(&why);
        content.append(&grid.root);
        Body::Cells {
            grid,
            name,
            entry,
            why,
            held: RefCell::default(),
        }
    } else {
        let view = gtk::TextView::new();
        view.set_top_margin(12);
        view.set_bottom_margin(12);
        view.set_left_margin(16);
        view.set_right_margin(16);
        view.set_wrap_mode(gtk::WrapMode::WordChar);
        if editor.kind() == EditKind::Text {
            view.set_monospace(true);
        } else {
            view.set_pixels_below_lines(10);
        }
        fill(&view, &editor);
        let scrolled = gtk::ScrolledWindow::new();
        scrolled.set_child(Some(&view));
        scrolled.set_vexpand(true);
        content.append(&scrolled);
        Body::Words(view)
    };

    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&content));
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&toasts));
    window.set_content(Some(&view));

    let state = Rc::new(State {
        editor: RefCell::new(editor),
        path: path.to_path_buf(),
        window: window.clone(),
        toasts,
        save: save.clone(),
        body,
        leaving: Cell::new(false),
        saved: Box::new(saved),
        said: RefCell::default(),
    });
    connect(&state);

    let s = state.clone();
    save.connect_clicked(move |_| {
        s.save();
    });
    let s = window.downgrade();
    close.connect_clicked(move |_| {
        if let Some(window) = s.upgrade() {
            window.close();
        }
    });
    let s = state.clone();
    window.connect_close_request(move |_| {
        if s.leaving.get() || !s.unsaved() {
            return glib::Propagation::Proceed;
        }
        ask(&s);
        glib::Propagation::Stop
    });

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let s = Rc::downgrade(&state);
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        let Some(s) = s.upgrade() else {
            return glib::Propagation::Proceed;
        };
        s.key(key, modifiers)
    });
    window.add_controller(keys);
    window.present();
    match &state.body {
        Body::Words(view) => {
            view.grab_focus();
        }
        Body::Cells { grid, .. } => {
            grid.cells.grab_focus();
            grid.cells.pick(0, 0);
        }
    }
    Ok(())
}

/// Puts the words in the box, with headings set large and what cannot be
/// changed greyed and fixed.
fn fill(view: &gtk::TextView, editor: &Editor) {
    let buffer = view.buffer();
    buffer.set_enable_undo(false);
    buffer.set_text(&editor.text());
    let tag = |name: &str| {
        let tag = gtk::TextTag::new(Some(name));
        buffer.tag_table().add(&tag);
        tag
    };
    for (level, scale) in [1.7, 1.4, 1.2, 1.1, 1.0, 1.0].into_iter().enumerate() {
        let heading = tag(&format!("h{}", level + 1));
        heading.set_scale(scale);
        heading.set_weight(700);
    }
    let locked = tag("locked");
    locked.set_editable(false);
    locked.set_foreground_rgba(Some(&gdk::RGBA::new(0.5, 0.5, 0.5, 1.0)));
    locked.set_style(pango::Style::Italic);
    for (line, paragraph) in editor.paragraphs().iter().enumerate() {
        let Some(start) = buffer.iter_at_line(line as i32) else {
            continue;
        };
        let mut end = start;
        end.forward_to_line_end();
        if start.line() != end.line() {
            end = start;
        }
        if paragraph.heading > 0 {
            buffer.apply_tag_by_name(&format!("h{}", paragraph.heading), &start, &end);
        }
        if paragraph.locked.is_some() {
            end.forward_char();
            buffer.apply_tag_by_name("locked", &start, &end);
        }
    }
    buffer.place_cursor(&buffer.start_iter());
    buffer.set_enable_undo(true);
    buffer.set_modified(false);
}

fn connect(state: &Rc<State>) {
    match &state.body {
        Body::Words(view) => {
            if state.editor.borrow().kind() != EditKind::Paragraphs {
                return;
            }
            // A line to a paragraph, which is neither added nor taken away.
            let buffer = view.buffer();
            let s = Rc::downgrade(state);
            buffer.connect_insert_text(move |buffer, at, text| {
                let Some(s) = s.upgrade() else {
                    return;
                };
                let locked = s.locked(at.line());
                if text.contains(['\n', '\r']) || locked.is_some() {
                    buffer.stop_signal_emission_by_name("insert-text");
                    s.say(locked.as_deref().unwrap_or(
                        "Paragraphs cannot be added here. Shift+Enter starts a new line.",
                    ));
                }
            });
            let s = Rc::downgrade(state);
            buffer.connect_delete_range(move |buffer, from, to| {
                let Some(s) = s.upgrade() else {
                    return;
                };
                let locked = s.locked(from.line());
                if from.line() != to.line() || locked.is_some() {
                    buffer.stop_signal_emission_by_name("delete-range");
                    s.say(
                        locked
                            .as_deref()
                            .unwrap_or("Paragraphs cannot be joined or removed here."),
                    );
                }
            });
        }
        Body::Cells { grid, entry, .. } => {
            let s = Rc::downgrade(state);
            grid.cells.connect_pick(move || {
                if let Some(s) = s.upgrade() {
                    s.picked();
                }
            });
            let s = Rc::downgrade(state);
            entry.connect_activate(move |_| {
                let Some(s) = s.upgrade() else {
                    return;
                };
                if s.commit() {
                    if let Body::Cells { grid, .. } = &s.body {
                        grid.cells.grab_focus();
                        grid.cells.move_by(1, 0, false);
                    }
                }
            });
        }
    }
}

impl State {
    fn say(&self, what: &str) {
        if let Some(last) = self.said.take() {
            last.dismiss();
        }
        let toast = adw::Toast::new(&glib::markup_escape_text(what));
        self.said.replace(Some(toast.clone()));
        self.toasts.add_toast(toast);
    }

    /// Why the paragraph on a line cannot be changed.
    fn locked(&self, line: i32) -> Option<String> {
        let editor = self.editor.try_borrow().ok()?;
        let paragraph = editor.paragraphs().get(usize::try_from(line).ok()?)?;
        paragraph.locked.clone()
    }

    /// Puts what was typed into the cell it was typed for. False, with the
    /// reason said, if it cannot go there.
    fn commit(&self) -> bool {
        let Body::Cells {
            grid,
            entry,
            why,
            held,
            ..
        } = &self.body
        else {
            return true;
        };
        let Some((sheet, row, column, given)) = held.borrow().clone() else {
            return true;
        };
        let typed = entry.text().to_string();
        if typed == given {
            return true;
        }
        let set = self
            .editor
            .borrow_mut()
            .set_cell(&sheet, row, column, &typed);
        match set {
            Ok(value) => {
                // Only the sheet in sight can be drawn on.
                if grid.cells.picked().is_some_and(|p| p.0 == sheet) {
                    grid.cells.set_value(row, column, value.text, value.number);
                }
                held.replace(Some((sheet, row, column, typed)));
                why.set_visible(false);
                true
            }
            Err(reason) => {
                why.set_text(&reason);
                why.set_visible(true);
                false
            }
        }
    }

    /// Another cell is picked: the last one's words go in, and its are shown.
    fn picked(&self) {
        let Body::Cells {
            grid,
            name,
            entry,
            why,
            held,
        } = &self.body
        else {
            return;
        };
        let now = grid.cells.picked();
        let had = held.borrow().as_ref().map(|h| (h.0.clone(), h.1, h.2));
        if now == had {
            return;
        }
        let kept = self.commit();
        let failure = (!kept).then(|| why.text());
        held.replace(None);
        let Some((sheet, row, column)) = now else {
            name.set_text("");
            entry.set_text("");
            entry.set_sensitive(false);
            return;
        };
        name.set_text(&format!("{}{}", column_name(column), row + 1));
        let cell = self.editor.borrow_mut().cell(&sheet, row, column);
        match cell {
            Ok(input) => {
                entry.set_sensitive(true);
                entry.set_text(&input);
                held.replace(Some((sheet, row, column, input)));
                why.set_visible(false);
            }
            Err(reason) => {
                entry.set_sensitive(false);
                entry.set_text("");
                why.set_text(&reason);
                why.set_visible(true);
            }
        }
        // What was wrong with the last cell is still worth reading.
        if let Some(failure) = failure {
            self.say(&failure);
        }
    }

    /// Gives the editor what is in the window.
    fn gather(&self) -> Result<(), String> {
        match &self.body {
            Body::Words(view) => {
                let buffer = view.buffer();
                let (start, end) = buffer.bounds();
                let text = buffer.text(&start, &end, true);
                self.editor.borrow_mut().set_text(&text)
            }
            Body::Cells { why, .. } => {
                if self.commit() {
                    Ok(())
                } else {
                    Err(why.text().to_string())
                }
            }
        }
    }

    fn unsaved(&self) -> bool {
        self.gather().is_err() || self.editor.borrow().dirty()
    }

    fn save(&self) -> bool {
        if let Err(why) = self.gather() {
            self.say(&why);
            return false;
        }
        if !self.editor.borrow().dirty() {
            self.say("There is nothing new to save.");
            return true;
        }
        self.save.set_sensitive(false);
        let saved = self.editor.borrow_mut().save();
        self.save.set_sensitive(true);
        match saved {
            Ok(()) => {
                if let Body::Cells { grid, .. } = &self.body {
                    // Read again, so that what shows is what was written.
                    let at = grid.cells.picked();
                    if let Some(table) = periscope_core::table(&self.path) {
                        let sheet = at
                            .as_ref()
                            .and_then(|a| table.sheets.iter().position(|s| s.name == a.0));
                        grid.show_at(Rc::new(table), sheet.unwrap_or(0));
                        if let Some((_, row, column)) = at {
                            grid.cells.pick(row, column);
                        }
                    }
                }
                (self.saved)();
                self.say("Saved. The file as it was is kept in Periscope's backups.");
                true
            }
            Err(why) => {
                let dialog = adw::AlertDialog::new(Some("Not Saved"), Some(&why));
                dialog.add_response("ok", "OK");
                dialog.present(Some(&self.window));
                false
            }
        }
    }

    fn key(&self, key: gdk::Key, modifiers: gdk::ModifierType) -> glib::Propagation {
        use gdk::Key;
        if self.window.visible_dialog().is_some() {
            return glib::Propagation::Proceed;
        }
        let ctrl = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
        let shift = modifiers.contains(gdk::ModifierType::SHIFT_MASK);
        match key {
            Key::s if ctrl => {
                self.save();
                return glib::Propagation::Stop;
            }
            Key::w | Key::q if ctrl => {
                self.window.close();
                return glib::Propagation::Stop;
            }
            _ => {}
        }
        match &self.body {
            Body::Words(view) => {
                if shift && matches!(key, Key::Return | Key::KP_Enter) {
                    if self.editor.borrow().kind() == EditKind::Paragraphs {
                        view.buffer().insert_at_cursor(BREAK);
                        return glib::Propagation::Stop;
                    }
                }
            }
            Body::Cells {
                grid, entry, held, ..
            } => {
                let typing = self
                    .window
                    .upcast_ref::<gtk::Window>()
                    .property::<Option<gtk::Widget>>("focus-widget")
                    .is_some_and(|f| f == *entry || f.is_ancestor(entry));
                if typing {
                    if key == Key::Escape {
                        if let Some(h) = held.borrow().as_ref() {
                            entry.set_text(&h.3);
                        }
                        grid.cells.grab_focus();
                        return glib::Propagation::Stop;
                    }
                    return glib::Propagation::Proceed;
                }
                if !grid.cells.has_focus() || ctrl {
                    if ctrl && key == Key::c && grid.cells.has_focus() {
                        grid.cells.copy();
                        return glib::Propagation::Stop;
                    }
                    return glib::Propagation::Proceed;
                }
                match key {
                    Key::Up => grid.cells.move_by(-1, 0, shift),
                    Key::Down => grid.cells.move_by(1, 0, shift),
                    Key::Left => grid.cells.move_by(0, -1, shift),
                    Key::Right | Key::Tab => grid.cells.move_by(0, 1, false),
                    Key::ISO_Left_Tab => grid.cells.move_by(0, -1, false),
                    Key::Return | Key::KP_Enter | Key::F2 => {
                        if entry.is_sensitive() {
                            entry.grab_focus_without_selecting();
                            entry.set_position(-1);
                        }
                    }
                    Key::Delete | Key::BackSpace => {
                        if entry.is_sensitive() {
                            entry.set_text("");
                            self.commit();
                        }
                    }
                    Key::Escape => {}
                    key => {
                        // Typing over a cell, as in any spreadsheet.
                        match key.to_unicode().filter(|c| !c.is_control()) {
                            Some(c) if entry.is_sensitive() => {
                                entry.grab_focus_without_selecting();
                                entry.set_text(&c.to_string());
                                entry.set_position(-1);
                            }
                            _ => return glib::Propagation::Proceed,
                        }
                    }
                }
                return glib::Propagation::Stop;
            }
        }
        glib::Propagation::Proceed
    }
}

/// Leaving with changes not saved.
fn ask(state: &Rc<State>) {
    let dialog = adw::AlertDialog::new(
        Some("Save Changes?"),
        Some("Your changes are lost if they are not saved."),
    );
    dialog.add_response("cancel", "Keep Editing");
    dialog.add_response("discard", "Discard");
    dialog.add_response("save", "Save");
    dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
    dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    dialog.set_close_response("cancel");
    let s = state.clone();
    dialog.choose(
        Some(&state.window),
        gio::Cancellable::NONE,
        move |response| {
            let done = match response.as_str() {
                "discard" => true,
                "save" => s.save(),
                _ => false,
            };
            if done {
                s.leaving.set(true);
                s.window.close();
            }
        },
    );
}
