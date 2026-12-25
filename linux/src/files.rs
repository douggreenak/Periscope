//! Commands on files, with the keys of GNOME's Files: copy, move, paste,
//! duplicate, trash, undo; and ways of getting to other folders.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use crate::prefs;
use crate::window::Viewer;

/// How Files marks what it puts on the clipboard, to tell cutting from copying.
const GNOME_FILES: &str = "x-special/gnome-copied-files";

/// One change to a file, which can be turned round.
#[derive(Clone, Debug)]
enum Step {
    Moved { from: PathBuf, to: PathBuf },
    Made(PathBuf),
    Trashed(PathBuf),
}

/// Steps that belong together, under what they were called.
type Change = (&'static str, Vec<Step>);

/// Where the window was: the file highlighted or shown, its folder, and
/// whether that was the grid.
#[derive(Clone)]
pub struct Place {
    pub file: PathBuf,
    pub folder: PathBuf,
    pub grid: bool,
}

#[derive(Default)]
pub struct Files {
    undo: RefCell<Vec<Change>>,
    redo: RefCell<Vec<Change>>,
    back: RefCell<Vec<Place>>,
    forward: RefCell<Vec<Place>>,
    /// What was last looked for by name.
    sought: RefCell<String>,
    /// Changes under way.
    busy: Cell<usize>,
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

fn exists(path: &Path) -> bool {
    // Also a link that leads nowhere.
    path.symlink_metadata().is_ok()
}

/// A name nothing has yet: `a.jpg`, then `a (copy).jpg`, then `a (copy 2).jpg`.
fn free(path: &Path) -> PathBuf {
    if !exists(path) {
        return path.to_path_buf();
    }
    let part = |p: Option<&std::ffi::OsStr>| p.unwrap_or_default().to_os_string();
    let (stem, ext) = if path.is_dir() {
        (part(path.file_name()), None)
    } else {
        (part(path.file_stem()), path.extension())
    };
    (1..)
        .map(|n| {
            // Not every name is text, so it is put together as it came.
            let mut name = stem.clone();
            name.push(match n {
                1 => " (copy)".to_string(),
                n => format!(" (copy {n})"),
            });
            if let Some(ext) = ext {
                name.push(".");
                name.push(ext);
            }
            path.with_file_name(name)
        })
        .find(|p| !exists(p))
        .unwrap_or_default()
}

fn why(e: glib::Error) -> String {
    e.message().to_string()
}

/// Copies a file or a whole folder. What was half copied is cleared away.
fn copy_all(from: &Path, to: &Path) -> Result<(), String> {
    let done = copy_tree(from, to);
    if done.is_err() && exists(to) {
        let _ = delete(to);
    }
    done
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    let kind = from
        .symlink_metadata()
        .map_err(|e| format!("{}: {e}", name_of(from)))?;
    if kind.is_dir() {
        std::fs::create_dir(to).map_err(|e| format!("{}: {e}", name_of(to)))?;
        let entries = std::fs::read_dir(from).map_err(|e| format!("{}: {e}", name_of(from)))?;
        for entry in entries {
            let entry = entry.map_err(|e| e.to_string())?;
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
        return Ok(());
    }
    // Reading from a pipe would never end.
    if !kind.is_file() && !kind.is_symlink() {
        return Err(format!(
            "{} is not a file that can be copied",
            name_of(from)
        ));
    }
    gio::File::for_path(from)
        .copy(
            &gio::File::for_path(to),
            gio::FileCopyFlags::NOFOLLOW_SYMLINKS | gio::FileCopyFlags::ALL_METADATA,
            gio::Cancellable::NONE,
            None,
        )
        .map_err(why)
}

fn delete(path: &Path) -> Result<(), String> {
    let kind = path.symlink_metadata().map_err(|e| e.to_string())?;
    let done = if kind.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    done.map_err(|e| format!("{}: {e}", name_of(path)))
}

/// Moves without ever replacing anything, also to another drive.
fn move_to(from: &Path, to: &Path) -> Result<(), String> {
    let moved = gio::File::for_path(from).move_(
        &gio::File::for_path(to),
        gio::FileCopyFlags::NOFOLLOW_SYMLINKS | gio::FileCopyFlags::ALL_METADATA,
        gio::Cancellable::NONE,
        None,
    );
    match moved {
        Err(e) if e.matches(gio::IOErrorEnum::WouldRecurse) => {
            // The original goes only once all of it has been copied.
            copy_all(from, to)?;
            delete(from)
        }
        other => other.map_err(why),
    }
}

fn trash(path: &Path) -> Result<(), String> {
    gio::File::for_path(path)
        .trash(gio::Cancellable::NONE)
        .map_err(why)
}

/// The trash folders that may hold what was at `path`, each with the folder
/// its notes count from: the one in the home folder, and those a drive has.
fn trashes(path: &Path) -> Vec<(PathBuf, PathBuf)> {
    let mut found = vec![(glib::user_data_dir().join("Trash"), PathBuf::from("/"))];
    let Some(user) = std::fs::metadata("/proc/self").ok().map(|m| m.uid()) else {
        return found;
    };
    for top in path.ancestors().skip(1) {
        found.push((top.join(format!(".Trash-{user}")), top.to_path_buf()));
        found.push((top.join(format!(".Trash/{user}")), top.to_path_buf()));
    }
    found
}

/// Takes back the newest thing in the trash that came from `path`. The trash
/// is read as freedesktop.org lays it out, since asking for `trash:///` needs a
/// service that not every desktop has and that lags behind.
fn restore(path: &Path) -> Result<(), String> {
    let mut newest: Option<(String, PathBuf, PathBuf)> = None;
    for (bin, top) in trashes(path) {
        let Ok(notes) = std::fs::read_dir(bin.join("info")) else {
            continue;
        };
        for note in notes.flatten().map(|n| n.path()) {
            if note.extension().is_none_or(|e| e != "trashinfo") {
                continue;
            }
            let text = std::fs::read_to_string(&note).unwrap_or_default();
            let value = |key: &str| text.lines().find_map(|l| l.strip_prefix(key));
            let from = value("Path=").map(unescape);
            if from.is_none_or(|from| top.join(from) != path) {
                continue;
            }
            let held = bin.join("files").join(note.file_stem().unwrap_or_default());
            let date = value("DeletionDate=").unwrap_or_default().to_string();
            if exists(&held) && newest.as_ref().is_none_or(|(d, ..)| date >= *d) {
                newest = Some((date, held, note));
            }
        }
    }
    let (_, held, note) = newest.ok_or("It is no longer in the trash")?;
    if exists(path) {
        return Err(format!("{} is there again", name_of(path)));
    }
    move_to(&held, path)?;
    let _ = std::fs::remove_file(note);
    Ok(())
}

/// A path as the trash notes it, with `%20` and the like for some bytes.
fn unescape(text: &str) -> PathBuf {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = bytes
            .get(at + 1..at + 3)
            .filter(|_| bytes[at] == b'%')
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        out.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    PathBuf::from(std::ffi::OsString::from_vec(out))
}

/// Turns a step round, and returns the one that turns it back.
fn reverse(step: &Step) -> Result<Step, String> {
    match step {
        Step::Moved { from, to } => {
            if exists(from) {
                return Err(format!("{} is there again", name_of(from)));
            }
            move_to(to, from)?;
            Ok(Step::Moved {
                from: to.clone(),
                to: from.clone(),
            })
        }
        Step::Made(path) => {
            trash(path)?;
            Ok(Step::Trashed(path.clone()))
        }
        Step::Trashed(path) => {
            restore(path)?;
            Ok(Step::Made(path.clone()))
        }
    }
}

/// Where a change's result is now, to go to it.
fn result(steps: &[Step]) -> Option<PathBuf> {
    steps.first().and_then(|s| match s {
        Step::Moved { to, .. } | Step::Made(to) => Some(to.clone()),
        Step::Trashed(_) => None,
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Stack {
    /// Something new, after which nothing is left to do again.
    New,
    Undo,
    Redo,
}

/// Does work on files away from the window, then shows the outcome. What was
/// done before something went wrong can still be undone.
fn change(
    viewer: &Rc<Viewer>,
    name: &'static str,
    stack: Stack,
    work: impl FnOnce(&mut Vec<Step>) -> Result<(), String> + Send + 'static,
) {
    let v = viewer.clone();
    v.actions.busy.set(v.actions.busy.get() + 1);
    glib::spawn_future_local(async move {
        let done = gio::spawn_blocking(move || {
            let mut steps = Vec::new();
            let outcome = work(&mut steps);
            (steps, outcome)
        })
        .await;
        v.actions.busy.set(v.actions.busy.get() - 1);
        let Ok((steps, outcome)) = done else {
            v.toast("Something went wrong");
            return;
        };
        let keep = result(&steps);
        if !steps.is_empty() {
            if stack == Stack::New {
                v.actions.redo.borrow_mut().clear();
            }
            let to = if stack == Stack::Redo {
                &v.actions.redo
            } else {
                &v.actions.undo
            };
            to.borrow_mut().push((name, steps));
        }
        v.refresh(keep);
        match outcome {
            Err(e) => v.toast(&e),
            Ok(()) if stack == Stack::New && name == "Move to Trash" => {
                let toast = adw::Toast::new("Moved to Trash");
                toast.set_button_label(Some("Undo"));
                toast.set_action_name(Some("win.undo"));
                toast.set_priority(adw::ToastPriority::High);
                v.toasts.add_toast(toast);
            }
            Ok(()) if stack == Stack::Redo => v.toast(&format!("Undone: {name}")),
            Ok(()) if stack == Stack::Undo => v.toast(&format!("Done again: {name}")),
            Ok(()) => {}
        }
    });
}

fn step_back(viewer: &Rc<Viewer>, redo: bool) {
    // The change before may not have been written down yet.
    if viewer.actions.busy.get() > 0 {
        return;
    }
    let from = if redo {
        &viewer.actions.redo
    } else {
        &viewer.actions.undo
    };
    let last = from.borrow_mut().pop();
    let Some((name, steps)) = last else {
        viewer.toast(if redo {
            "Nothing to do again"
        } else {
            "Nothing to undo"
        });
        return;
    };
    viewer.stop_video();
    let to = if redo { Stack::Undo } else { Stack::Redo };
    change(viewer, name, to, move |done| {
        for step in steps.iter().rev() {
            done.push(reverse(step)?);
        }
        Ok(())
    });
}

fn move_to_trash(viewer: &Rc<Viewer>) {
    let paths = viewer.chosen();
    if paths.is_empty() {
        return;
    }
    viewer.stop_video();
    change(viewer, "Move to Trash", Stack::New, move |done| {
        for path in paths {
            trash(&path)?;
            done.push(Step::Trashed(path));
        }
        Ok(())
    });
}

fn delete_for_good(viewer: &Rc<Viewer>) {
    let paths = viewer.chosen();
    let Some(first) = paths.first() else {
        return;
    };
    let what = match paths.len() {
        1 => format!("“{}”", name_of(first)),
        n => format!("{n} items"),
    };
    let dialog = adw::AlertDialog::new(
        Some("Delete Permanently?"),
        Some(&format!("{what} will be gone for good.")),
    );
    dialog.add_responses(&[("cancel", "Cancel"), ("delete", "Delete")]);
    dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let v = viewer.clone();
    let paths = RefCell::new(paths);
    dialog.connect_response(Some("delete"), move |_, _| {
        v.stop_video();
        let paths = paths.take();
        change(&v, "Delete", Stack::New, move |_| {
            paths.iter().try_for_each(|p| delete(p))
        });
    });
    dialog.present(Some(&viewer.window));
}

fn duplicate(viewer: &Rc<Viewer>) {
    let paths = viewer.chosen();
    change(viewer, "Duplicate", Stack::New, move |done| {
        for path in paths {
            let to = free(&path);
            copy_all(&path, &to)?;
            done.push(Step::Made(to));
        }
        Ok(())
    });
}

fn new_folder(viewer: &Rc<Viewer>) {
    let Some(folder) = viewer.directory() else {
        return;
    };
    let v = viewer.clone();
    ask(
        viewer,
        "New Folder",
        "",
        "Create",
        "New Folder",
        move |name| {
            if name.contains('/') || name == "." || name == ".." {
                v.toast("That cannot be a folder's name");
                return;
            }
            let path = folder.join(name);
            change(&v, "New Folder", Stack::New, move |done| {
                std::fs::create_dir(&path).map_err(|e| format!("{}: {e}", name_of(&path)))?;
                done.push(Step::Made(path));
                Ok(())
            });
        },
    );
}

/// Renames, never onto another file.
pub fn rename_to(viewer: &Rc<Viewer>, from: PathBuf, to: PathBuf) {
    viewer.stop_video();
    change(viewer, "Rename", Stack::New, move |done| {
        move_to(&from, &to)?;
        done.push(Step::Moved { from, to });
        Ok(())
    });
}

fn copy(viewer: &Rc<Viewer>, cut: bool) {
    let paths = viewer.chosen();
    if paths.is_empty() {
        return;
    }
    let files: Vec<gio::File> = paths.iter().map(gio::File::for_path).collect();
    let mut marked = String::from(if cut { "cut" } else { "copy" });
    for file in &files {
        marked.push('\n');
        marked.push_str(&file.uri());
    }
    let content = gdk::ContentProvider::new_union(&[
        gdk::ContentProvider::for_value(&gdk::FileList::from_array(&files).to_value()),
        gdk::ContentProvider::for_bytes(GNOME_FILES, &glib::Bytes::from_owned(marked)),
    ]);
    let what = match paths.len() {
        1 => name_of(&paths[0]),
        n => format!("{n} items"),
    };
    match viewer.window.clipboard().set_content(Some(&content)) {
        Ok(()) if cut => viewer.toast(&format!("{what} will move where it is pasted")),
        Ok(()) => viewer.toast(&format!("Copied {what}")),
        Err(e) => viewer.toast(&e.to_string()),
    }
}

fn paste(viewer: &Rc<Viewer>) {
    let Some(folder) = viewer.directory() else {
        return;
    };
    let v = viewer.clone();
    let clipboard = viewer.window.clipboard();
    glib::spawn_future_local(async move {
        let mut cut = false;
        let mut paths: Vec<PathBuf> = Vec::new();
        if clipboard.formats().contain_mime_type(GNOME_FILES) {
            let read = clipboard
                .read_future(&[GNOME_FILES], glib::Priority::DEFAULT)
                .await;
            if let Ok((stream, _)) = read {
                let out = gio::MemoryOutputStream::new_resizable();
                let flags = gio::OutputStreamSpliceFlags::CLOSE_SOURCE
                    | gio::OutputStreamSpliceFlags::CLOSE_TARGET;
                let _ = out
                    .splice_future(&stream, flags, glib::Priority::DEFAULT)
                    .await;
                let bytes = out.steal_as_bytes();
                let text = String::from_utf8_lossy(&bytes);
                let mut lines = text.lines();
                cut = lines.next() == Some("cut");
                paths = lines
                    .filter_map(|uri| gio::File::for_uri(uri).path())
                    .collect();
            }
        }
        if paths.is_empty() {
            let value = clipboard
                .read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT)
                .await;
            if let Some(list) = value.ok().and_then(|v| v.get::<gdk::FileList>().ok()) {
                paths = list.files().iter().filter_map(|f| f.path()).collect();
            }
        }
        if paths.is_empty() {
            v.toast("There are no files to paste");
            return;
        }
        if cut {
            // Moved once, they are not where the clipboard says any more.
            let _ = clipboard.set_content(gdk::ContentProvider::NONE);
        }
        let name = if cut { "Move" } else { "Paste" };
        change(&v, name, Stack::New, move |done| {
            for path in paths {
                if cut && path.parent() == Some(&folder) {
                    continue;
                }
                if folder.starts_with(&path) {
                    return Err(format!("{} cannot go inside itself", name_of(&path)));
                }
                let to = free(&folder.join(path.file_name().unwrap_or_default()));
                if cut {
                    move_to(&path, &to)?;
                    done.push(Step::Moved { from: path, to });
                } else {
                    copy_all(&path, &to)?;
                    done.push(Step::Made(to));
                }
            }
            Ok(())
        });
    });
}

fn copy_path(viewer: &Rc<Viewer>) {
    let paths = viewer.chosen();
    if paths.is_empty() {
        return;
    }
    let lines: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
    viewer.window.clipboard().set_text(&lines.join("\n"));
    viewer.toast("Copied the path");
}

/// Opens in the program the file's type belongs to or, where that is
/// Periscope, in the one it had before or the next that can.
fn open_default(viewer: &Rc<Viewer>) {
    let paths = viewer.chosen();
    let Some(first) = paths.first() else {
        return;
    };
    let kind = if first.is_dir() {
        "inode/directory".to_string()
    } else {
        gio::File::for_path(first)
            .query_info(
                "standard::content-type",
                gio::FileQueryInfoFlags::NONE,
                gio::Cancellable::NONE,
            )
            .ok()
            .and_then(|i| i.content_type())
            .unwrap_or_default()
            .to_string()
    };
    let Some(app) = prefs::usual_app(&viewer.settings.borrow(), &kind) else {
        viewer.toast("No other program is set up for this type");
        return;
    };
    if let Some(stream) = viewer.media() {
        stream.pause();
    }
    let files: Vec<gio::File> = paths.iter().map(gio::File::for_path).collect();
    let context = WidgetExt::display(&viewer.window).app_launch_context();
    match app.launch(&files, Some(&context)) {
        Ok(()) => viewer.toast(&format!("Opening in {}", app.name())),
        Err(e) => viewer.toast(e.message()),
    }
}

/// Into a folder, onto the screen from the grid, or into the file's program.
fn open_item(viewer: &Rc<Viewer>) {
    let Some(path) = viewer.chosen().into_iter().next() else {
        return;
    };
    if path.is_dir() {
        viewer.open(&path);
    } else if viewer.in_grid() {
        viewer.toggle_grid();
    } else {
        open_default(viewer);
    }
}

// Going places

/// Notes where the window was before it goes to another folder.
pub fn left(viewer: &Viewer, before: Option<Place>) {
    let moved = before.filter(|b| viewer.directory().is_some_and(|d| d != b.folder));
    if let Some(place) = moved {
        viewer.actions.back.borrow_mut().push(place);
        viewer.actions.forward.borrow_mut().clear();
    }
}

fn travel(viewer: &Rc<Viewer>, forward: bool) {
    let (from, to) = if forward {
        (&viewer.actions.forward, &viewer.actions.back)
    } else {
        (&viewer.actions.back, &viewer.actions.forward)
    };
    let last = from.borrow_mut().pop();
    let Some(place) = last else {
        return;
    };
    if let Some(here) = viewer.place() {
        to.borrow_mut().push(here);
    }
    viewer.return_to(&place);
}

fn go_to(viewer: &Rc<Viewer>) {
    let home = glib::home_dir();
    let here = viewer.directory().unwrap_or_else(|| home.clone());
    let v = viewer.clone();
    ask(
        viewer,
        "Go to Folder",
        "The path of a folder or file.",
        "Go",
        &here.display().to_string(),
        move |text| {
            let path = match text.strip_prefix('~') {
                Some(rest) => home.join(rest.trim_start_matches('/')),
                None => PathBuf::from(text),
            };
            v.open(&path);
        },
    );
}

fn find(viewer: &Rc<Viewer>) {
    if viewer.current().is_none() {
        return;
    }
    let v = viewer.clone();
    let before = viewer.actions.sought.borrow().clone();
    ask(
        viewer,
        "Find in This Folder",
        "Goes to the next file with this in its name.",
        "Find",
        &before,
        move |text| {
            v.actions.sought.replace(text.to_lowercase());
            find_next(&v);
        },
    );
}

fn find_next(viewer: &Rc<Viewer>) {
    let sought = viewer.actions.sought.borrow().clone();
    if sought.is_empty() {
        find(viewer);
        return;
    }
    if !viewer.go_to_next(|path| name_of(path).to_lowercase().contains(&sought)) {
        viewer.toast(&format!("No name here has “{sought}” in it"));
    }
}

/// A question answered with a line of text.
fn ask(
    viewer: &Rc<Viewer>,
    title: &str,
    note: &str,
    button: &str,
    text: &str,
    then: impl Fn(&str) + 'static,
) {
    if viewer.window.visible_dialog().is_some() {
        return;
    }
    let entry = gtk::Entry::new();
    entry.set_text(text);
    entry.set_activates_default(true);
    let dialog = adw::AlertDialog::new(Some(title), (!note.is_empty()).then_some(note));
    dialog.set_extra_child(Some(&entry));
    dialog.add_responses(&[("cancel", "Cancel"), ("go", button)]);
    dialog.set_response_appearance("go", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("go"));
    dialog.set_close_response("cancel");
    dialog.set_focus(Some(&entry));
    dialog.connect_response(Some("go"), move |_, _| {
        let text = entry.text();
        if !text.trim().is_empty() {
            then(text.trim());
        }
    });
    dialog.present(Some(&viewer.window));
}

pub fn add_actions(viewer: &Rc<Viewer>) {
    viewer.add_action("trash", move_to_trash);
    viewer.add_action("delete", delete_for_good);
    viewer.add_action("duplicate", duplicate);
    viewer.add_action("new-folder", new_folder);
    viewer.add_action("copy", |v| copy(v, false));
    viewer.add_action("cut", |v| copy(v, true));
    viewer.add_action("paste", paste);
    viewer.add_action("copy-path", copy_path);
    viewer.add_action("undo", |v| step_back(v, false));
    viewer.add_action("redo", |v| step_back(v, true));
    viewer.add_action("open-default", open_default);
    viewer.add_action("open-item", open_item);
    viewer.add_action("back", |v| travel(v, false));
    viewer.add_action("forward", |v| travel(v, true));
    viewer.add_action("home", |v| v.open(&glib::home_dir()));
    viewer.add_action("go-to", go_to);
    viewer.add_action("find", find);
    viewer.add_action("find-next", find_next);
    viewer.add_action("reload", |v| v.refresh(None));
    viewer.add_action("preferences", prefs::open);
}

/// The menu of a right click.
pub fn menu() -> gio::Menu {
    let menu = gio::Menu::new();
    for items in [
        &[
            ("Open in Default Program", "open-default", "<Ctrl>Return"),
            ("Open With…", "open-with", ""),
            ("Show in Files", "show-in-files", ""),
            ("Export…", "export", "<Ctrl>e"),
        ][..],
        &[
            ("Cut", "cut", "<Ctrl>x"),
            ("Copy", "copy", "<Ctrl>c"),
            ("Paste", "paste", "<Ctrl>v"),
            ("Copy Path", "copy-path", "<Ctrl><Shift>c"),
        ],
        &[
            ("Duplicate", "duplicate", "<Ctrl>d"),
            ("Rename…", "rename", "F2"),
            ("New Folder…", "new-folder", "<Ctrl><Shift>n"),
        ],
        &[
            ("Move to Trash", "trash", "Delete"),
            ("Undo", "undo", "<Ctrl>z"),
        ],
        &[("Details", "details", "<Alt>Return")],
    ] {
        let section = gio::Menu::new();
        for (label, action, key) in items {
            let item = gio::MenuItem::new(Some(label), Some(&format!("win.{action}")));
            if !key.is_empty() {
                item.set_attribute_value("accel", Some(&key.to_variant()));
            }
            section.append_item(&item);
        }
        menu.append_section(None, &section);
    }
    menu
}

/// Pops up the menu where `widget` was clicked.
pub fn pop_up(viewer: &Rc<Viewer>, widget: &impl IsA<gtk::Widget>, x: f64, y: f64) {
    if viewer.current().is_none() {
        return pop_up_for_folder(viewer, widget, x, y);
    }
    show_menu(viewer, &menu(), widget, x, y);
}

/// Where no file is: what can be done with the folder.
pub fn pop_up_for_folder(viewer: &Rc<Viewer>, widget: &impl IsA<gtk::Widget>, x: f64, y: f64) {
    let menu = gio::Menu::new();
    let section = |items: &[(&str, &str)]| {
        let section = gio::Menu::new();
        for (label, action) in items {
            section.append(Some(label), Some(&format!("win.{action}")));
        }
        menu.append_section(None, &section);
    };
    section(&[("Open File…", "open"), ("Open Folder…", "open-folder")]);
    if viewer.directory().is_some() {
        section(&[
            ("Paste", "paste"),
            ("New Folder…", "new-folder"),
            ("Undo", "undo"),
        ]);
        section(&[
            ("Folder Above", "up"),
            ("Photos and Videos Only", "media-only"),
            ("Hidden Files", "hidden"),
        ]);
    }
    show_menu(viewer, &menu, widget, x, y);
}

fn show_menu(
    viewer: &Rc<Viewer>,
    menu: &gio::Menu,
    widget: &impl IsA<gtk::Widget>,
    x: f64,
    y: f64,
) {
    let parent = &viewer.toasts;
    let at = gtk::graphene::Point::new(x as f32, y as f32);
    let at = widget.as_ref().compute_point(parent, &at).unwrap_or(at);
    let popover = gtk::PopoverMenu::from_model(Some(menu));
    popover.set_parent(parent);
    popover.set_has_arrow(false);
    popover.set_halign(gtk::Align::Start);
    popover.set_pointing_to(Some(&gdk::Rectangle::new(
        at.x() as i32,
        at.y() as i32,
        1,
        1,
    )));
    popover.connect_closed(|p| {
        // The item chosen acts after the menu closes, and needs it until then.
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    popover.popup();
    // Its first height leaves out the lines between the sections, and would cut
    // off the last item.
    let p = popover.clone();
    popover.add_tick_callback(move |_, _| {
        p.queue_resize();
        p.present();
        glib::ControlFlow::Break
    });
}

/// Paths still there out of those that were highlighted.
pub fn still(kept: Vec<PathBuf>, files: &[PathBuf]) -> Vec<u32> {
    let kept: HashSet<PathBuf> = kept.into_iter().collect();
    files
        .iter()
        .enumerate()
        .filter(|(_, f)| kept.contains(*f))
        .map(|(i, _)| i as u32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trash_notes_are_read() {
        assert_eq!(unescape("/a%20b/%C3%A9.jpg"), PathBuf::from("/a b/é.jpg"));
        assert_eq!(unescape("50%"), PathBuf::from("50%"));
        assert_eq!(unescape("%zz%2"), PathBuf::from("%zz%2"));
    }

    #[test]
    fn copies_get_names_of_their_own() {
        let dir = std::env::temp_dir().join(format!("periscope-names-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("folder.d")).unwrap();
        let file = dir.join("a.tar.jpg");
        assert_eq!(free(&file), file);
        std::fs::write(&file, "x").unwrap();
        assert_eq!(free(&file), dir.join("a.tar (copy).jpg"));
        std::fs::write(dir.join("a.tar (copy).jpg"), "x").unwrap();
        assert_eq!(free(&file), dir.join("a.tar (copy 2).jpg"));
        assert_eq!(free(&dir.join("folder.d")), dir.join("folder.d (copy)"));

        // Moving must not replace, and a copied folder is whole.
        std::fs::write(dir.join("folder.d/in.txt"), "in").unwrap();
        assert!(move_to(&file, &dir.join("a.tar (copy).jpg")).is_err());
        copy_all(&dir.join("folder.d"), &dir.join("two")).unwrap();
        assert_eq!(std::fs::read(dir.join("two/in.txt")).unwrap(), b"in");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
