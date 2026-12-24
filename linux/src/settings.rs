//! What is remembered between runs, in the user's configuration folder.

use std::path::PathBuf;

use gtk::glib;
use periscope_core::Sort;

const GROUP: &str = "window";

#[derive(Clone)]
pub struct Settings {
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    pub thumbnails: bool,
    pub details: bool,
    pub sort: Sort,
    pub descending: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            width: 1100,
            height: 760,
            maximized: false,
            thumbnails: true,
            details: false,
            sort: Sort::Name,
            descending: false,
        }
    }
}

pub fn sort_name(sort: Sort) -> &'static str {
    match sort {
        Sort::Name => "name",
        Sort::Date => "date",
        Sort::Size => "size",
    }
}

pub fn sort_from_name(name: &str) -> Sort {
    match name {
        "date" => Sort::Date,
        "size" => Sort::Size,
        _ => Sort::Name,
    }
}

fn file() -> PathBuf {
    glib::user_config_dir()
        .join("periscope")
        .join("settings.ini")
}

impl Settings {
    pub fn load() -> Settings {
        let mut settings = Settings::default();
        let keys = glib::KeyFile::new();
        if keys
            .load_from_file(file(), glib::KeyFileFlags::NONE)
            .is_err()
        {
            return settings;
        }
        let number = |key, fallback| keys.integer(GROUP, key).unwrap_or(fallback);
        let flag = |key, fallback| keys.boolean(GROUP, key).unwrap_or(fallback);
        settings.width = number("width", settings.width).clamp(360, 16_384);
        settings.height = number("height", settings.height).clamp(240, 16_384);
        settings.maximized = flag("maximized", false);
        settings.thumbnails = flag("thumbnails", true);
        settings.details = flag("details", false);
        settings.descending = flag("descending", false);
        if let Ok(sort) = keys.string(GROUP, "sort") {
            settings.sort = sort_from_name(&sort);
        }
        settings
    }

    /// Losing the settings only costs a window size, so errors are ignored.
    pub fn save(&self) {
        let keys = glib::KeyFile::new();
        keys.set_integer(GROUP, "width", self.width);
        keys.set_integer(GROUP, "height", self.height);
        keys.set_boolean(GROUP, "maximized", self.maximized);
        keys.set_boolean(GROUP, "thumbnails", self.thumbnails);
        keys.set_boolean(GROUP, "details", self.details);
        keys.set_boolean(GROUP, "descending", self.descending);
        keys.set_string(GROUP, "sort", sort_name(self.sort));
        let path = file();
        if let Some(folder) = path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let _ = keys.save_to_file(path);
    }
}
