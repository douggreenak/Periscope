//! The preferences: a page of switches, and one of which types of file
//! Periscope opens by default.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::gio;
use periscope_core::GROUPS;

use crate::settings::Settings;
use crate::window::Viewer;
use crate::APP_ID;

fn is_ours(app: &gio::AppInfo) -> bool {
    app.id().is_some_and(|id| id == format!("{APP_ID}.desktop"))
}

/// Periscope as the system knows it, if it was installed as a package.
fn ours() -> Option<gio::AppInfo> {
    gio::AppInfo::all().into_iter().find(is_ours)
}

/// What the system calls files with this extension.
fn kind_of(ext: &str) -> Option<String> {
    let (kind, _) = gio::content_type_guess(Some(format!("x.{ext}")), None::<&[u8]>);
    // That is any file at all.
    (kind != "application/octet-stream").then(|| kind.to_string())
}

/// The program for a type other than Periscope: the default, or the one that
/// was before Periscope took over, or the next best.
pub fn usual_app(settings: &Settings, kind: &str) -> Option<gio::AppInfo> {
    if let Some(app) = gio::AppInfo::default_for_type(kind, false).filter(|a| !is_ours(a)) {
        return Some(app);
    }
    let others: Vec<gio::AppInfo> = gio::AppInfo::all_for_type(kind)
        .into_iter()
        .filter(|a| !is_ours(a))
        .collect();
    let before = settings.defaults_before.get(kind);
    let had = others
        .iter()
        .find(|a| a.id().is_some_and(|id| before.is_some_and(|b| *b == id)));
    had.or(others.first()).cloned()
}

/// Makes Periscope the default for a type, or gives it back.
fn set_default(
    viewer: &Viewer,
    us: &gio::AppInfo,
    kind: &str,
    on: bool,
) -> Result<(), gtk::glib::Error> {
    let now = gio::AppInfo::default_for_type(kind, false);
    if now.as_ref().is_some_and(is_ours) == on {
        return Ok(());
    }
    if on {
        if let Some(id) = now.and_then(|a| a.id()) {
            let mut settings = viewer.settings.borrow_mut();
            settings
                .defaults_before
                .insert(kind.to_string(), id.to_string());
        }
        return us.set_as_default_for_type(kind);
    }
    let before = usual_app(&viewer.settings.borrow(), kind);
    match before {
        Some(app) => app.set_as_default_for_type(kind),
        None => {
            gio::AppInfo::reset_type_associations(kind);
            Ok(())
        }
    }
}

/// A switch that starts as a window action's state and works that action.
fn mirror(viewer: &Rc<Viewer>, title: &str, action: &'static str) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder().title(title).build();
    let state = |v: &Viewer| {
        let state = v.window.lookup_action(action).and_then(|a| a.state());
        state.and_then(|s| s.get::<bool>()).unwrap_or(false)
    };
    row.set_active(state(viewer));
    let v = viewer.clone();
    row.connect_active_notify(move |row| {
        if row.is_active() != state(&v) {
            let _ = WidgetExt::activate_action(&v.window, &format!("win.{action}"), None);
        }
    });
    row
}

pub fn open(viewer: &Rc<Viewer>) {
    if viewer.window.visible_dialog().is_some() {
        return;
    }
    let dialog = adw::PreferencesDialog::new();
    dialog.set_search_enabled(true);
    let general = adw::PreferencesPage::builder()
        .title("General")
        .icon_name("preferences-system-symbolic")
        .build();
    let listing = adw::PreferencesGroup::builder().title("Folders").build();
    listing.add(&mirror(viewer, "Show Hidden Files", "hidden"));
    listing.add(&mirror(viewer, "Photos and Videos Only", "media-only"));
    general.add(&listing);
    let updates = adw::PreferencesGroup::builder().title("Updates").build();
    updates.add(&mirror(
        viewer,
        "Look for Updates Once a Day",
        "auto-update",
    ));
    general.add(&updates);
    dialog.add(&general);
    dialog.add(&types_page(viewer));
    let v = viewer.clone();
    dialog.connect_closed(move |_| v.save_settings());
    dialog.present(Some(&viewer.window));
}

/// Each type's switch, by what the system calls it: one may cover several.
type Switches = Rc<RefCell<HashMap<String, Vec<gtk::Switch>>>>;

/// What shows each group's own switch as its types are.
type Heads = Rc<RefCell<Vec<Rc<dyn Fn()>>>>;

fn types_page(viewer: &Rc<Viewer>) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::builder()
        .title("Default App")
        .icon_name("starred-symbolic")
        .build();
    let Some(us) = ours() else {
        page.add(
            &adw::PreferencesGroup::builder()
                .title("Default App")
                .description(
                    "Periscope has to be installed from its package before it can be the \
                     default for any type of file.",
                )
                .build(),
        );
        return page;
    };
    let group = adw::PreferencesGroup::builder()
        .title("Open With Periscope")
        .description(
            "Turn on a kind of file, or open it up for single types. Turning one off gives it \
             back to the program it opened in before.",
        )
        .build();
    let us = Rc::new(us);
    // Held while switches are set to show how things are.
    let showing = Rc::new(Cell::new(false));
    let all: Switches = Rc::default();
    let heads: Heads = Rc::default();
    let refresh: Rc<dyn Fn()> = {
        let (all, heads, showing) = (all.clone(), heads.clone(), showing.clone());
        Rc::new(move || {
            showing.set(true);
            for (kind, switches) in all.borrow().iter() {
                let app = gio::AppInfo::default_for_type(kind, false);
                let on = app.as_ref().is_some_and(is_ours);
                switches.iter().for_each(|s| s.set_active(on));
            }
            heads.borrow().iter().for_each(|show| show());
            showing.set(false);
        })
    };
    for (name, types) in GROUPS {
        let known: Vec<(&str, String)> = types
            .iter()
            .filter_map(|ext| Some((*ext, kind_of(ext)?)))
            .collect();
        if known.is_empty() {
            continue;
        }
        let expander = adw::ExpanderRow::builder().title(*name).build();
        let whole = gtk::Switch::builder().valign(gtk::Align::Center).build();
        whole.update_property(&[gtk::accessible::Property::Label(name)]);
        expander.add_suffix(&whole);
        let mut mine = Vec::new();
        for (ext, kind) in &known {
            let row = adw::ActionRow::builder()
                .title(format!(".{ext}"))
                .subtitle(gio::content_type_get_description(kind))
                .build();
            let switch = gtk::Switch::builder().valign(gtk::Align::Center).build();
            row.add_suffix(&switch);
            row.set_activatable_widget(Some(&switch));
            expander.add_row(&row);
            let (v, us, kind2) = (viewer.clone(), us.clone(), kind.clone());
            let (showing, refresh) = (showing.clone(), refresh.clone());
            switch.connect_active_notify(move |s| {
                if showing.get() {
                    return;
                }
                if let Err(e) = set_default(&v, &us, &kind2, s.is_active()) {
                    v.toast(e.message());
                }
                refresh();
            });
            mine.push(switch.clone());
            all.borrow_mut()
                .entry(kind.clone())
                .or_default()
                .push(switch);
        }
        let head: Rc<dyn Fn()> = {
            let (expander, whole, mine) = (expander.clone(), whole.clone(), mine);
            Rc::new(move || {
                let on = mine.iter().filter(|s| s.is_active()).count();
                whole.set_active(on == mine.len());
                expander.set_subtitle(&match on {
                    0 => String::new(),
                    n => format!("{n} of {}", mine.len()),
                });
            })
        };
        heads.borrow_mut().push(head);
        let (v, us) = (viewer.clone(), us.clone());
        let (showing, refresh) = (showing.clone(), refresh.clone());
        whole.connect_active_notify(move |s| {
            if showing.get() {
                return;
            }
            for (_, kind) in &known {
                if let Err(e) = set_default(&v, &us, kind, s.is_active()) {
                    v.toast(e.message());
                    break;
                }
            }
            refresh();
        });
        group.add(&expander);
    }
    refresh();
    page.add(&group);
    page
}
