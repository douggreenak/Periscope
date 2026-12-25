//! The window that saves a file in another format, and what shows while it does.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gio, glib};
use periscope_core::{targets, Target};

use crate::window::Viewer;

/// Asks for a format and a folder for the file on screen.
pub fn open(viewer: &Rc<Viewer>) {
    let Some(path) = viewer.current() else {
        return;
    };
    // One question at a time.
    if viewer.window.visible_dialog().is_some() {
        return;
    }
    let weak = Rc::downgrade(viewer);
    glib::spawn_future_local(async move {
        let of = path.clone();
        let found = gio::spawn_blocking(move || targets(&of)).await;
        let Some(v) = weak.upgrade() else {
            return;
        };
        match found {
            Ok(list) if !list.is_empty() => ask(&v, path, list),
            _ => v.toast("This file cannot be exported"),
        }
    });
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

fn ask(viewer: &Rc<Viewer>, path: PathBuf, list: Vec<Target>) {
    let here = path.parent().unwrap_or(Path::new("/")).to_path_buf();
    let (last, other) = {
        let settings = viewer.settings.borrow();
        let other = settings.export_folder.clone();
        (settings.export_format.clone(), other)
    };
    let start = list.iter().position(|t| t.id == last).unwrap_or(0);
    let chosen = Rc::new(Cell::new(start));

    let cancel = gtk::Button::with_label("Cancel");
    let export = gtk::Button::with_label("Export");
    export.add_css_class("suggested-action");
    let header = adw::HeaderBar::new();
    header.set_show_start_title_buttons(false);
    header.set_show_end_title_buttons(false);
    header.pack_start(&cancel);
    header.pack_end(&export);
    header.set_title_widget(Some(&adw::WindowTitle::new("Export", &name_of(&path))));

    // The formats scroll; where the file goes stays in sight below them.
    let formats = adw::PreferencesGroup::builder().title("Format").build();
    let mut first: Option<gtk::CheckButton> = None;
    let note = gtk::Label::builder()
        .wrap(true)
        .xalign(0.0)
        .css_classes(["dim-label", "caption"])
        .build();
    let list = Rc::new(list);
    let tell = {
        let (list, note, export, chosen) =
            (list.clone(), note.clone(), export.clone(), chosen.clone());
        move || {
            let download = list[chosen.get()].download;
            note.set_visible(download > 0);
            note.set_label(&format!(
                "This needs FFmpeg, which Periscope downloads once: {} MB.",
                download.div_ceil(1_000_000)
            ));
            export.set_label(if download > 0 {
                "Download and Export"
            } else {
                "Export"
            });
        }
    };
    tell();
    let mut shown = None;
    for (i, target) in list.iter().enumerate() {
        let check = gtk::CheckButton::new();
        check.set_group(first.as_ref());
        check.set_active(i == start);
        first.get_or_insert_with(|| check.clone());
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(target.name))
            .activatable_widget(&check)
            .build();
        row.add_prefix(&check);
        let ending = gtk::Label::new(Some(&format!(".{}", target.id)));
        ending.add_css_class("dim-label");
        row.add_suffix(&ending);
        let (chosen, tell) = (chosen.clone(), tell.clone());
        check.connect_toggled(move |c| {
            if c.is_active() {
                chosen.set(i);
                tell();
            }
        });
        if i == start {
            shown = Some(check.clone());
        }
        formats.add(&row);
    }
    let page = adw::PreferencesPage::new();
    page.add(&formats);

    let same = gtk::CheckButton::new();
    let elsewhere = gtk::CheckButton::new();
    elsewhere.set_group(Some(&same));
    let same_row = adw::ActionRow::builder()
        .title("The folder being viewed")
        .subtitle(glib::markup_escape_text(&here.to_string_lossy()))
        .activatable_widget(&same)
        .build();
    same_row.add_prefix(&same);
    let other_row = adw::ActionRow::builder()
        .title("Another folder")
        .activatable_widget(&elsewhere)
        .build();
    other_row.add_prefix(&elsewhere);
    let choose = gtk::Button::with_label("Choose…");
    choose.set_valign(gtk::Align::Center);
    other_row.add_suffix(&choose);
    for row in [&same_row, &other_row] {
        row.set_subtitle_lines(1);
    }
    let other = Rc::new(RefCell::new(
        Some(other).filter(|o| o.is_dir() && *o != here),
    ));
    let show_other = {
        let (row, other) = (other_row.clone(), other.clone());
        move || {
            row.set_subtitle(&match &*other.borrow() {
                Some(o) => glib::markup_escape_text(&o.to_string_lossy()).to_string(),
                None => "None chosen yet".to_string(),
            });
        }
    };
    show_other();
    // Whichever was used last time.
    let there = viewer.settings.borrow().export_elsewhere && other.borrow().is_some();
    same.set_active(!there);
    elsewhere.set_active(there);
    let place = adw::PreferencesGroup::builder().title("Save In").build();
    place.add(&same_row);
    place.add(&other_row);
    let below = gtk::Box::new(gtk::Orientation::Vertical, 12);
    below.set_margin_start(18);
    below.set_margin_end(18);
    below.set_margin_top(12);
    below.set_margin_bottom(18);
    below.append(&place);
    below.append(&note);

    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&page));
    view.add_bottom_bar(&below);
    view.set_bottom_bar_style(adw::ToolbarStyle::RaisedBorder);
    let dialog = adw::Dialog::builder()
        .title("Export")
        .content_width(460)
        .content_height(620)
        .child(&view)
        .default_widget(&export)
        .build();

    let pick = {
        let window = viewer.window.clone();
        let (other, elsewhere, same) = (other.clone(), elsewhere.clone(), same.clone());
        let here = here.clone();
        Rc::new(move || {
            let start = other.borrow().clone().unwrap_or_else(|| here.clone());
            let picker = gtk::FileDialog::builder()
                .title("Save Exported Files In")
                .accept_label("Select")
                .initial_folder(&gio::File::for_path(start))
                .modal(true)
                .build();
            let (other, elsewhere, same) = (other.clone(), elsewhere.clone(), same.clone());
            let show_other = show_other.clone();
            picker.select_folder(Some(&window), gio::Cancellable::NONE, move |result| {
                if let Some(folder) = result.ok().and_then(|f| f.path()) {
                    other.replace(Some(folder));
                    show_other();
                    elsewhere.set_active(true);
                } else if other.borrow().is_none() {
                    same.set_active(true);
                }
            });
        })
    };
    let asked = pick.clone();
    choose.connect_clicked(move |_| asked());
    // Picking "another" without having one leads straight to the chooser.
    let none = other.clone();
    elsewhere.connect_toggled(move |c| {
        if c.is_active() && none.borrow().is_none() {
            pick();
        }
    });

    let closing = dialog.clone();
    cancel.connect_clicked(move |_| {
        closing.close();
    });
    let weak = Rc::downgrade(viewer);
    let closing = dialog.clone();
    export.connect_clicked(move |_| {
        let Some(v) = weak.upgrade() else {
            return;
        };
        let away = elsewhere.is_active();
        let folder = match &*other.borrow() {
            Some(o) if away => o.clone(),
            _ if away => return,
            _ => here.clone(),
        };
        let target = &list[chosen.get()];
        {
            let mut settings = v.settings.borrow_mut();
            settings.export_format = target.id.to_string();
            settings.export_elsewhere = away;
            if away {
                settings.export_folder = folder.clone();
            }
        }
        v.save_settings();
        closing.close();
        run(&v, path.clone(), target.id, folder);
    });
    dialog.present(Some(&viewer.window));
    // Focus brings the last format used into sight.
    if let Some(check) = shown {
        glib::idle_add_local_once(move || {
            check.grab_focus();
        });
    }
}

/// Exports in the background, with a row at the bottom of the window to follow
/// it by. Browsing goes on meanwhile, and so may other exports.
fn run(viewer: &Rc<Viewer>, path: PathBuf, id: &'static str, folder: PathBuf) {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    for side in [gtk::Widget::set_margin_start, gtk::Widget::set_margin_end] {
        side(row.upcast_ref(), 12);
    }
    let name = gtk::Label::new(Some(&format!("Exporting {} to .{id}", name_of(&path))));
    name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    let bar = gtk::ProgressBar::new();
    bar.set_hexpand(true);
    bar.set_valign(gtk::Align::Center);
    let cancel = gtk::Button::from_icon_name("process-stop-symbolic");
    cancel.set_tooltip_text(Some("Cancel"));
    cancel.add_css_class("flat");
    row.append(&name);
    row.append(&bar);
    row.append(&cancel);
    viewer.exports.append(&row);
    viewer.exports.set_visible(true);

    let done = Arc::new(AtomicU64::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let asked = stop.clone();
    cancel.connect_clicked(move |b| {
        asked.store(true, Ordering::Relaxed);
        b.set_sensitive(false);
    });
    let seen = done.clone();
    let ticker = glib::timeout_add_local(Duration::from_millis(150), move || {
        bar.set_fraction(seen.load(Ordering::Relaxed) as f64 / 1000.0);
        glib::ControlFlow::Continue
    });

    let loader = viewer.loader();
    let weak = Rc::downgrade(viewer);
    glib::spawn_future_local(async move {
        let result = gio::spawn_blocking(move || {
            loader.export(&path, id, &folder, &mut |part| {
                done.store((part * 1000.0) as u64, Ordering::Relaxed);
                !stop.load(Ordering::Relaxed)
            })
        })
        .await
        .unwrap_or_else(|_| Err("the converter crashed".to_string()));
        ticker.remove();
        let Some(v) = weak.upgrade() else {
            return;
        };
        v.exports.remove(&row);
        v.exports.set_visible(v.exports.first_child().is_some());
        match result {
            Ok(made) => saved(&v, made),
            Err(e) if e == "cancelled" => {}
            Err(e) => {
                let dialog = adw::AlertDialog::new(Some("Could Not Export"), Some(&e));
                dialog.add_response("close", "Close");
                dialog.present(Some(&v.window));
            }
        }
    });
}

fn saved(viewer: &Viewer, made: PathBuf) {
    let title = format!("Saved {}", name_of(&made));
    let toast = adw::Toast::new(&glib::markup_escape_text(&title));
    toast.set_button_label(Some("Show"));
    let window = viewer.window.clone();
    toast.connect_button_clicked(move |_| {
        let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(&made)));
        launcher.open_containing_folder(Some(&window), gio::Cancellable::NONE, |_| {});
    });
    viewer.toasts.add_toast(toast);
}

/// Asks before closing on exports under way. Returns whether to close now.
pub fn may_close(viewer: &Rc<Viewer>) -> bool {
    if viewer.loader().exporting() == 0 {
        return true;
    }
    let dialog = adw::AlertDialog::new(
        Some("Stop Exporting?"),
        Some("An export is not finished. Closing Periscope stops it."),
    );
    dialog.add_response("keep", "Keep Open");
    dialog.add_response("close", "Stop and Close");
    dialog.set_response_appearance("close", adw::ResponseAppearance::Destructive);
    dialog.set_close_response("keep");
    let weak = Rc::downgrade(viewer);
    dialog.connect_response(Some("close"), move |_, _| {
        if let Some(v) = weak.upgrade() {
            v.loader().stop_exports();
            v.window.destroy();
        }
    });
    dialog.present(Some(&viewer.window));
    false
}
