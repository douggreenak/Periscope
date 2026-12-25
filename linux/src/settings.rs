//! What is remembered between runs, in the user's configuration folder.

use std::collections::HashMap;
use std::path::PathBuf;

use gtk::glib;
use periscope_core::Sort;

const GROUP: &str = "window";
/// The program each type opened in before Periscope became its default.
const DEFAULTS: &str = "defaults-before";

#[derive(Clone)]
pub struct Settings {
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    pub thumbnails: bool,
    pub details: bool,
    pub sort: Sort,
    pub descending: bool,
    pub auto_update: bool,
    /// Leaves folders and other files out of the listing.
    pub media_only: bool,
    pub hidden: bool,
    pub defaults_before: HashMap<String, String>,
    /// Seconds since 1970.
    pub checked: i64,
    /// The format last exported to, and the folder last chosen for it.
    pub export_format: String,
    pub export_folder: PathBuf,
    /// Whether that folder was used, rather than the one being viewed.
    pub export_elsewhere: bool,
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
            auto_update: true,
            media_only: false,
            hidden: false,
            defaults_before: HashMap::new(),
            checked: 0,
            export_format: String::new(),
            export_folder: PathBuf::new(),
            export_elsewhere: false,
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
        settings.auto_update = flag("auto-update", true);
        settings.media_only = flag("media-only", false);
        settings.hidden = flag("hidden-files", false);
        for kind in keys.keys(DEFAULTS).iter().flatten() {
            if let Ok(id) = keys.string(DEFAULTS, kind) {
                settings
                    .defaults_before
                    .insert(kind.to_string(), id.to_string());
            }
        }
        settings.checked = keys.int64(GROUP, "update-checked").unwrap_or(0);
        let text = |key| keys.string(GROUP, key).unwrap_or_default().to_string();
        settings.export_format = text("export-format");
        settings.export_folder = text("export-folder").into();
        settings.export_elsewhere = flag("export-elsewhere", false);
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
        keys.set_boolean(GROUP, "auto-update", self.auto_update);
        keys.set_boolean(GROUP, "media-only", self.media_only);
        keys.set_boolean(GROUP, "hidden-files", self.hidden);
        for (kind, id) in &self.defaults_before {
            keys.set_string(DEFAULTS, kind, id);
        }
        keys.set_int64(GROUP, "update-checked", self.checked);
        keys.set_string(GROUP, "sort", sort_name(self.sort));
        keys.set_string(GROUP, "export-format", &self.export_format);
        // Not every folder's name is text; one that is not is not remembered.
        let folder = self.export_folder.to_str().unwrap_or_default();
        keys.set_string(GROUP, "export-folder", folder);
        keys.set_boolean(GROUP, "export-elsewhere", self.export_elsewhere);
        let path = file();
        if let Some(folder) = path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let _ = keys.save_to_file(path);
    }
}
