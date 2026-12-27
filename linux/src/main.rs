use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use adw::prelude::*;
use gtk::{gio, glib};
use periscope_core::{Loader, PixelOrder};

mod browser;
mod canvas;
mod editor;
mod export;
mod files;
mod grid;
mod page;
mod prefs;
mod settings;
mod update;
mod window;

pub const APP_ID: &str = "io.github.douggreenak.Periscope";

/// GTK keeps some files open for every video or sound it has played. At the
/// usual limit of 1,024, a few hundred of them would end the app.
fn raise_file_limit() {
    // SAFETY: both calls only read and write the struct given to them.
    unsafe {
        let mut limit: libc::rlimit = std::mem::zeroed();
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) == 0 {
            limit.rlim_cur = limit.rlim_max;
            libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
        }
    }
}

fn main() -> glib::ExitCode {
    if std::env::args_os().nth(1).is_some_and(|a| a == "--version") {
        println!("Periscope {}", update::VERSION);
        return glib::ExitCode::SUCCESS;
    }
    let started = Instant::now();
    raise_file_limit();
    // Start decoding the requested file while the window is still being built.
    let loader = Arc::new(Loader::new(PixelOrder::Rgba));
    // GTK's takes seconds and half a gigabyte for one large HEIC or AVIF.
    loader.set_heavy_fallback(Box::new(|path, max| {
        // Asked for more than there is, GTK would enlarge the picture.
        let max = (max < periscope_core::FULL).then_some(max as i32);
        window::system_load(path, max).ok()
    }));
    if let Some(path) = std::env::args_os().nth(1) {
        loader.prefetch([std::path::absolute(&path).unwrap_or_else(|_| path.into())]);
    }
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();

    let viewer: Rc<RefCell<Option<Rc<window::Viewer>>>> = Rc::default();
    app.connect_startup(|_| {
        // Full screen surrounds the picture with black, whatever the theme.
        let style = gtk::CssProvider::new();
        // Unpacked without being installed, its icon lies beside the program.
        let icons = std::env::current_exe().ok().and_then(|exe| {
            let icons = exe.parent()?.parent()?.join("share/icons");
            icons
                .join("hicolor/scalable/apps")
                .is_dir()
                .then_some(icons)
        });
        if let (Some(icons), Some(display)) = (icons, gtk::gdk::Display::default()) {
            gtk::IconTheme::for_display(&display).add_search_path(icons);
        }
        style.load_from_string("window.showing .stage { background: black; }");
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &style,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
    });
    let get = move |app: &adw::Application| {
        // Reuse the window while it is open.
        let existing = viewer
            .borrow()
            .clone()
            .filter(|v| v.window.application().is_some());
        let v = existing.unwrap_or_else(|| window::Viewer::new(app, loader.clone(), started));
        viewer.replace(Some(v.clone()));
        v.window.present();
        v
    };

    let activate = get.clone();
    app.connect_activate(move |app| {
        activate(app);
    });
    app.connect_open(move |app, files, _| {
        let v = get(app);
        if let Some(path) = files.first().and_then(|f| f.path()) {
            v.open(&path);
        }
    });
    app.run()
}
