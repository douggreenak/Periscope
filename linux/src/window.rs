use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use periscope_core::{kind_of, Error, Folder, Image, Loader, MediaKind, Scene};

use crate::browser::Browser;
use crate::canvas::{Canvas, Turn};
use crate::export;
use crate::files;
use crate::grid;
use crate::page;
use crate::settings::{sort_from_name, sort_name, Settings};
use crate::update;

/// How far to read ahead, in the direction of travel and behind.
const PICTURES_AHEAD: isize = 3;
const PICTURES_BEHIND: isize = 1;
/// How near the bottom of the screen brings up the thumbnail row.
const REVEAL: i32 = 110;
/// Screen-sized pictures made ready for flipping.
const FLIP_AHEAD: isize = 24;
const FLIP_BEHIND: isize = 4;
/// How long flipping must pause before full decodes and videos start.
const FLIP_PAUSE: Duration = Duration::from_millis(150);
/// A file that takes longer than this to open gets a spinner.
const PATIENCE: Duration = Duration::from_millis(400);
/// How long a slideshow shows each picture.
const SLIDE: Duration = Duration::from_secs(4);
/// The long side of a drawn PDF page.
const PAGE: u32 = 2400;
/// Changes to a folder often come in bursts; wait for them to settle.
const SETTLE: Duration = Duration::from_millis(300);

const SHORTCUTS: &[(&str, &[(&str, &str)])] = &[
    (
        "Looking Around",
        &[
            ("← →", "Previous and next file"),
            ("Home, End", "First and last file"),
            ("G", "All files as a grid"),
            ("Enter", "Open a folder"),
            ("Alt+↑", "Folder above"),
            ("Alt+←, Alt+→", "Back and forward"),
            ("Alt+Home", "Home folder"),
            ("Ctrl+O, Ctrl+Shift+O", "Open a file or a folder"),
            ("Ctrl+L", "Go to a folder by its path"),
            ("Ctrl+F, F3", "Find by name, find next"),
        ],
    ),
    (
        "Viewing",
        &[
            ("+ −, mouse wheel", "Zoom"),
            ("0, 1", "Fit the window, actual size"),
            ("R, Shift+R", "Rotate right and left"),
            ("F", "Full screen"),
            ("S", "Slideshow"),
            ("Ctrl+U", "Source of a document or sheet"),
            ("Ctrl+Shift+E", "Edit a document or sheet"),
            ("Page Up, Page Down", "Turn pages"),
            ("I", "Details"),
            ("T", "Row of thumbnails"),
        ],
    ),
    (
        "Video and Sound",
        &[
            ("Space", "Play or pause"),
            ("Shift+← →", "Skip 5 seconds"),
            ("M, L", "Mute, repeat"),
        ],
    ),
    (
        "Files",
        &[
            ("Ctrl+Enter", "Open in the default program"),
            ("Ctrl+E", "Export to another format"),
            ("Ctrl+X, Ctrl+C, Ctrl+V", "Cut, copy, paste"),
            ("Ctrl+Shift+C", "Copy the path"),
            ("Ctrl+D, F2", "Duplicate, rename"),
            ("Ctrl+Shift+N", "New folder"),
            ("Delete, Shift+Delete", "Move to Trash, delete for good"),
            ("Ctrl+Z, Ctrl+Shift+Z", "Undo, redo"),
            ("Ctrl+H, F5", "Hidden files, list again"),
            ("Ctrl+,", "Preferences"),
        ],
    ),
];

pub struct Viewer {
    edit: gtk::Button,
    pub window: adw::ApplicationWindow,
    title: adw::WindowTitle,
    stack: gtk::Stack,
    canvas: Canvas,
    video: gtk::Video,
    audio: gtk::MediaControls,
    /// What can be done about the file, below its name or what is wrong.
    choices: gtk::Box,
    progress: gtk::ProgressBar,
    /// Set to stop making a copy of a video that can be played.
    converting: RefCell<Option<Arc<AtomicBool>>>,
    spinner: gtk::Spinner,
    /// Which change of picture is done waiting.
    ready: Cell<u64>,
    text: gtk::TextView,
    grid: grid::Grid,
    set_out: page::Page,
    /// The file whose source is asked for in place of its set-out form.
    source: RefCell<Option<PathBuf>>,
    /// The page buttons of a PDF.
    pager: gtk::Box,
    page_label: gtk::Label,
    /// The model or PDF on screen, and how it is being looked at.
    scene: RefCell<Option<Arc<Mutex<Scene>>>>,
    page: Cell<usize>,
    pages: Cell<usize>,
    /// Yaw, pitch and zoom of a model.
    view: Cell<(f32, f32, f32)>,
    drawing: Cell<bool>,
    redraw: Cell<bool>,
    status: adw::StatusPage,
    pub(crate) toasts: adw::ToastOverlay,
    /// A row for each export under way.
    pub(crate) exports: gtk::Box,
    pub(crate) actions: files::Files,
    browser: Browser,
    pub(crate) settings: RefCell<Settings>,
    /// The folder being shown, and the watch on it.
    folder: RefCell<Option<(PathBuf, gio::FileMonitor)>>,
    rescan: RefCell<Option<glib::SourceId>>,
    /// Files written to since the last listing.
    written: RefCell<Vec<PathBuf>>,
    slideshow: RefCell<Option<glib::SourceId>>,
    zoom: Cell<Option<u32>>,
    video_muted: Cell<bool>,
    video_loop: Cell<bool>,
    split: adw::OverlaySplitView,
    details: adw::PreferencesPage,
    details_group: RefCell<Option<adw::PreferencesGroup>>,
    /// Which change of picture the full-quality version has arrived for.
    sharp: Cell<u64>,
    /// Which change of picture has reached the screen.
    shown: Cell<u64>,
    /// The key being held, and whether this press is its auto-repeat.
    held: Cell<Option<gdk::Key>>,
    repeating: Cell<bool>,
    /// Waits for flipping to pause before the slower work.
    settle: RefCell<Option<glib::SourceId>>,
    /// When the current picture was asked for.
    asked: Cell<Instant>,
    loader: Arc<Loader>,
    files: RefCell<Vec<PathBuf>>,
    index: Cell<usize>,
    /// 1 after moving forwards, -1 after moving back.
    direction: Cell<isize>,
    /// Bumped on every change of picture, so late results are dropped.
    generation: Cell<u64>,
    started: Instant,
}

impl Viewer {
    pub fn new(app: &adw::Application, loader: Arc<Loader>, started: Instant) -> Rc<Viewer> {
        loader.set_screen(longest_screen_side());
        let title = adw::WindowTitle::new("Periscope", "");
        let header = adw::HeaderBar::new();
        header.set_title_widget(Some(&title));

        let button = |icon: &str, tip: &str, action: &str| {
            let b = gtk::Button::from_icon_name(icon);
            b.set_tooltip_text(Some(tip));
            b.set_action_name(Some(action));
            b
        };
        header.pack_start(&button(
            "document-open-symbolic",
            "Open File (Ctrl+O)",
            "win.open",
        ));
        header.pack_start(&button(
            "go-previous-symbolic",
            "Previous (←)",
            "win.previous",
        ));
        header.pack_start(&button("go-next-symbolic", "Next (→)", "win.next"));
        header.pack_start(&button("view-grid-symbolic", "Grid (G)", "win.grid"));
        let up = button("go-up-symbolic", "Folder Above (Alt+↑)", "win.up");
        header.pack_start(&up);

        let section = |items: &[(&str, &str)]| {
            let section = gio::Menu::new();
            for (label, action) in items {
                section.append(Some(label), Some(action));
            }
            section
        };
        let menu = gio::Menu::new();
        menu.append_section(
            None,
            &section(&[
                ("Open File…", "win.open"),
                ("Open Folder…", "win.open-folder"),
            ]),
        );
        menu.append_section(
            None,
            &section(&[
                ("Full Screen", "win.fullscreen"),
                ("Slideshow", "win.slideshow"),
            ]),
        );
        let zoom = section(&[
            ("Zoom In", "win.zoom-in"),
            ("Zoom Out", "win.zoom-out"),
            ("Fit to Window", "win.fit"),
            ("Actual Size", "win.actual-size"),
        ]);
        let showing = gio::Menu::new();
        showing.append_section(
            None,
            &section(&[
                ("Row of Thumbnails", "win.thumbnails"),
                ("Details", "win.details-shown"),
                ("Edit…", "win.edit"),
                ("Source of Document", "win.source"),
            ]),
        );
        showing.append_section(
            None,
            &section(&[
                ("Photos and Videos Only", "win.media-only"),
                ("Hidden Files", "win.hidden"),
            ]),
        );
        let sorting = gio::Menu::new();
        sorting.append_section(
            None,
            &section(&[
                ("Name", "win.sort::name"),
                ("Date Changed", "win.sort::date"),
                ("Size", "win.sort::size"),
            ]),
        );
        sorting.append_section(None, &section(&[("Reverse Order", "win.descending")]));
        let looks = gio::Menu::new();
        looks.append_submenu(Some("Zoom"), &zoom);
        looks.append_submenu(Some("Show"), &showing);
        looks.append_submenu(Some("Sort By"), &sorting);
        menu.append_section(None, &looks);
        menu.append_section(
            None,
            &section(&[
                ("Go to Folder…", "win.go-to"),
                ("Find…", "win.find"),
                ("New Folder…", "win.new-folder"),
            ]),
        );
        menu.append_section(
            None,
            &section(&[
                ("Check for Updates…", "win.update"),
                ("Preferences", "win.preferences"),
                ("Keyboard Shortcuts", "win.shortcuts"),
                ("About Periscope", "win.about"),
            ]),
        );
        let menu_button = gtk::MenuButton::new();
        menu_button.set_icon_name("open-menu-symbolic");
        menu_button.set_tooltip_text(Some("Menu"));
        menu_button.set_menu_model(Some(&menu));
        header.pack_end(&menu_button);
        let full = button(
            "view-fullscreen-symbolic",
            "Full Screen (F)",
            "win.fullscreen",
        );
        header.pack_end(&full);
        // Only for files that can be changed; editing is never a stray key.
        let edit = gtk::Button::from_icon_name("document-edit-symbolic");
        edit.set_tooltip_text(Some("Edit (Ctrl+Shift+E)"));
        edit.set_action_name(Some("win.edit"));
        edit.set_visible(false);
        header.pack_end(&button(
            "user-trash-symbolic",
            "Move to Trash (Del)",
            "win.trash",
        ));
        header.pack_end(&button(
            "document-save-as-symbolic",
            "Export to Another Format (Ctrl+E)",
            "win.export",
        ));
        let default = button(
            "send-to-symbolic",
            "Open in Default Program (Ctrl+Enter)",
            "win.open-default",
        );
        header.pack_end(&default);
        header.pack_end(&edit);
        let rotate = button("object-rotate-right-symbolic", "Rotate (R)", "win.rotate");
        header.pack_end(&rotate);

        let canvas = Canvas::default();
        let video = gtk::Video::new();
        video.set_autoplay(true);
        canvas.add_css_class("stage");
        video.add_css_class("stage");
        let status = adw::StatusPage::new();
        let audio = gtk::MediaControls::new(gtk::MediaStream::NONE);
        audio.set_width_request(420);
        audio.set_halign(gtk::Align::Center);
        let choices = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        choices.set_halign(gtk::Align::Center);
        let progress = gtk::ProgressBar::new();
        progress.set_width_request(320);
        progress.set_halign(gtk::Align::Center);
        progress.set_visible(false);
        let below = gtk::Box::new(gtk::Orientation::Vertical, 18);
        below.append(&audio);
        below.append(&progress);
        below.append(&choices);
        status.set_child(Some(&below));
        let text = gtk::TextView::new();
        text.set_editable(false);
        text.set_cursor_visible(false);
        text.set_monospace(true);
        text.set_left_margin(16);
        text.set_right_margin(16);
        text.set_top_margin(12);
        text.set_bottom_margin(12);
        // After its own entries for the text.
        text.set_extra_menu(Some(&files::menu()));
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_child(Some(&text));
        let pager = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        pager.add_css_class("osd");
        pager.add_css_class("toolbar");
        pager.set_halign(gtk::Align::Center);
        pager.set_valign(gtk::Align::End);
        pager.set_margin_bottom(16);
        pager.set_visible(false);
        let page_label = gtk::Label::new(None);
        pager.append(&button(
            "go-previous-symbolic",
            "Previous Page (Page Up)",
            "win.page-back",
        ));
        pager.append(&page_label);
        pager.append(&button(
            "go-next-symbolic",
            "Next Page (Page Down)",
            "win.page",
        ));
        let stack = gtk::Stack::new();
        stack.add_named(&scroller, Some("text"));
        let grid = grid::Grid::new();
        let page = page::Page::new();
        stack.add_named(&grid.root, Some("table"));
        stack.add_named(&page.root, Some("document"));
        stack.add_named(&status, Some("status"));
        stack.add_named(&canvas, Some("picture"));
        stack.add_named(&video, Some("video"));
        let toasts = adw::ToastOverlay::new();
        let paged = gtk::Overlay::new();
        paged.set_child(Some(&stack));
        paged.add_overlay(&pager);
        let spinner = gtk::Spinner::new();
        spinner.set_size_request(48, 48);
        spinner.set_halign(gtk::Align::Center);
        spinner.set_valign(gtk::Align::Center);
        spinner.set_can_target(false);
        spinner.set_visible(false);
        paged.add_overlay(&spinner);
        toasts.set_child(Some(&paged));

        let details = adw::PreferencesPage::new();
        let split = adw::OverlaySplitView::new();
        split.set_content(Some(&toasts));
        split.set_sidebar(Some(&details));
        split.set_sidebar_position(gtk::PackType::End);
        split.set_show_sidebar(false);

        // Thumbnails need the viewer to act on clicks, which does not exist yet.
        let this: Rc<RefCell<std::rc::Weak<Viewer>>> = Rc::default();
        let act = |run: fn(&Rc<Viewer>, usize)| {
            let this = this.clone();
            move |index| {
                let viewer = this.borrow().upgrade();
                if let Some(viewer) = viewer {
                    run(&viewer, index);
                }
            }
        };
        let browser = Browser::new(
            loader.clone(),
            act(|v, index| v.go(index)),
            act(|v, index| {
                v.leave_grid(index);
                v.enter();
            }),
        );
        stack.add_named(&browser.grid, Some("grid"));
        let settings = Settings::load();
        periscope_core::show_hidden(settings.hidden);
        browser.strip.set_visible(settings.thumbnails);
        split.set_show_sidebar(settings.details);

        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(&split));
        let exports = gtk::Box::new(gtk::Orientation::Vertical, 0);
        exports.set_visible(false);
        view.add_bottom_bar(&exports);
        view.add_bottom_bar(&browser.strip);

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .default_width(settings.width)
            .default_height(settings.height)
            .maximized(settings.maximized)
            .title("Periscope")
            .content(&view)
            .width_request(360)
            .height_request(294)
            .build();
        // A narrow window keeps the buttons that have no quick way around them.
        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            680.0,
            adw::LengthUnit::Sp,
        ));
        narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
        for spare in [&rotate, &default, &up, &full] {
            narrow.add_setter(spare, "visible", Some(&false.to_value()));
        }
        window.add_breakpoint(narrow);
        // In full screen the picture has it all; the thumbnail row slides over
        // it while the pointer is near the bottom.
        let motion = gtk::EventControllerMotion::new();
        motion.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (bars, over) = (view.clone(), window.clone());
        motion.connect_motion(move |_, _, y| {
            if over.is_fullscreen() {
                let near = y > f64::from(over.height() - REVEAL);
                bars.set_reveal_bottom_bars(near);
            }
        });
        window.add_controller(motion);
        let row = browser.strip.clone();
        window.connect_fullscreened_notify(move |w| {
            let full = w.is_fullscreen();
            view.set_extend_content_to_bottom_edge(full);
            if full {
                w.add_css_class("showing");
            } else {
                w.remove_css_class("showing");
            }
            view.set_reveal_top_bars(!full);
            view.set_reveal_bottom_bars(!full);
            // Over the picture the row needs a background of its own.
            if full {
                row.add_css_class("background");
            } else {
                row.remove_css_class("background");
            }
        });

        let viewer = Rc::new(Viewer {
            window,
            edit,
            title,
            stack,
            canvas,
            video,
            audio,
            choices,
            progress,
            converting: RefCell::default(),
            spinner,
            ready: Cell::new(0),
            text,
            grid,
            set_out: page,
            source: RefCell::new(None),
            pager,
            page_label,
            scene: RefCell::default(),
            page: Cell::new(0),
            pages: Cell::new(0),
            view: Cell::new((0.0, 0.0, 1.0)),
            drawing: Cell::new(false),
            redraw: Cell::new(false),
            status,
            toasts,
            exports,
            actions: files::Files::default(),
            browser,
            settings: RefCell::new(settings),
            folder: RefCell::default(),
            rescan: RefCell::default(),
            written: RefCell::default(),
            slideshow: RefCell::default(),
            zoom: Cell::new(None),
            video_muted: Cell::new(false),
            video_loop: Cell::new(false),
            split,
            details,
            details_group: RefCell::default(),
            sharp: Cell::new(0),
            shown: Cell::new(0),
            held: Cell::new(None),
            repeating: Cell::new(false),
            settle: RefCell::default(),
            asked: Cell::new(started),
            loader,
            files: RefCell::default(),
            index: Cell::new(0),
            direction: Cell::new(1),
            generation: Cell::new(0),
            started,
        });
        this.replace(Rc::downgrade(&viewer));
        viewer.add_actions();
        viewer.add_input();
        viewer.note_stalls();
        viewer.show_empty();
        let weak = Rc::downgrade(&viewer);
        viewer.canvas.connect_zoom(move |percent| {
            if let Some(v) = weak.upgrade() {
                v.zoom.set(percent);
                v.update_title();
            }
        });
        let weak = Rc::downgrade(&viewer);
        viewer.stack.connect_visible_child_notify(move |_| {
            // The zoom belongs to pictures alone.
            if let Some(v) = weak.upgrade() {
                v.update_title();
            }
        });
        let weak = Rc::downgrade(&viewer);
        viewer.window.connect_close_request(move |_| {
            if let Some(v) = weak.upgrade() {
                v.save_settings();
                if !export::may_close(&v) {
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        });
        viewer
    }

    pub fn open(self: &Rc<Self>, path: &Path) {
        let before = self.place();
        self.show_path(path);
        files::left(self, before);
    }

    /// Goes back to where the window was.
    pub(crate) fn return_to(self: &Rc<Self>, place: &files::Place) {
        // By its folder, so that a highlighted folder is not gone into.
        self.show_path(&place.folder);
        let at = self.files.borrow().iter().position(|f| *f == place.file);
        if let Some(at) = at {
            self.index.set(at);
            self.browser.select(at);
            self.browser.enter_grid();
            self.update_title();
        }
        if !place.grid && self.in_grid() {
            self.leave_grid(self.index.get());
        }
    }

    pub(crate) fn directory(&self) -> Option<PathBuf> {
        self.folder.borrow().as_ref().map(|(d, _)| d.clone())
    }

    pub(crate) fn place(&self) -> Option<files::Place> {
        let folder = self.directory()?;
        Some(files::Place {
            file: self.chosen().into_iter().next().unwrap_or_default(),
            folder,
            grid: self.in_grid(),
        })
    }

    /// What a command acts on: everything highlighted in the grid, or else the
    /// file on screen.
    pub(crate) fn chosen(&self) -> Vec<PathBuf> {
        if !self.in_grid() {
            return self.current().into_iter().collect();
        }
        let files = self.files.borrow();
        let marked = self.browser.highlighted();
        marked
            .iter()
            .filter_map(|i| files.get(*i).cloned())
            .collect()
    }

    /// Goes to the next file, wrapping round, that `wanted` picks.
    pub(crate) fn go_to_next(self: &Rc<Self>, wanted: impl Fn(&Path) -> bool) -> bool {
        let len = self.files.borrow().len();
        let from = match self.browser.selected().filter(|_| self.in_grid()) {
            Some(at) => at,
            None => self.index.get(),
        };
        let found = {
            let files = self.files.borrow();
            (1..=len)
                .map(|n| (from + n) % len)
                .find(|i| wanted(&files[*i]))
        };
        let Some(at) = found else {
            return false;
        };
        if self.in_grid() {
            self.index.set(at);
            self.browser.select(at);
            self.browser.enter_grid();
            self.update_title();
        } else {
            self.go(at);
        }
        true
    }

    fn show_path(self: &Rc<Self>, path: &Path) {
        self.stop_slideshow();
        match self.list(path) {
            Ok(folder) => {
                self.watch(path, &folder);
                self.index.set(folder.index);
                self.files.replace(folder.files);
                self.browser.set_files(&self.files.borrow());
                // A folder opens as a grid, a file as that picture. The grid
                // comes up directly: nothing is decoded or played behind it.
                if path.is_dir() && !self.files.borrow().is_empty() {
                    self.generation.set(self.generation.get() + 1);
                    self.set_actions_enabled(true);
                    self.browser.select(self.index.get());
                    self.show_details();
                    self.enter_grid();
                    self.update_title();
                } else {
                    self.show();
                }
            }
            Err(e) => {
                let name = path.file_name().unwrap_or(path.as_os_str());
                let name = name.to_string_lossy();
                self.toast(&match e.kind() {
                    std::io::ErrorKind::NotFound => format!("{name} is not there any more"),
                    std::io::ErrorKind::PermissionDenied => {
                        format!("You are not allowed to open {name}")
                    }
                    _ => format!("Cannot open {name}: {e}"),
                });
            }
        }
    }

    fn list(&self, path: &Path) -> std::io::Result<Folder> {
        let settings = self.settings.borrow();
        Folder::open_sorted(
            path,
            settings.sort,
            settings.descending,
            settings.media_only,
        )
    }

    /// Follows files being added to and removed from the folder.
    fn watch(self: &Rc<Self>, opened: &Path, folder: &Folder) {
        let directory = if opened.is_dir() {
            std::path::absolute(opened).ok()
        } else {
            folder
                .files
                .get(folder.index)
                .and_then(|f| f.parent().map(Path::to_path_buf))
        };
        let watch = directory.and_then(|directory| {
            let monitor = gio::File::for_path(&directory)
                .monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
                .ok()?;
            let viewer = Rc::downgrade(self);
            monitor.connect_changed(move |_, file, other, event| {
                use gio::FileMonitorEvent as Event;
                if matches!(
                    event,
                    Event::ChangesDoneHint
                        | Event::Deleted
                        | Event::MovedIn
                        | Event::MovedOut
                        | Event::Renamed
                ) {
                    if let Some(v) = viewer.upgrade() {
                        // A rename onto a file arrives with the new name second.
                        let written = match event {
                            Event::ChangesDoneHint | Event::MovedIn => Some(file),
                            Event::Renamed => other,
                            _ => None,
                        };
                        v.written
                            .borrow_mut()
                            .extend(written.and_then(|f| f.path()));
                        v.rescan_soon();
                    }
                }
            });
            Some((directory, monitor))
        });
        self.folder.replace(watch);
    }

    fn rescan_soon(self: &Rc<Self>) {
        if let Some(pending) = self.rescan.take() {
            pending.remove();
        }
        let viewer = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(SETTLE, move || {
            if let Some(v) = viewer.upgrade() {
                v.rescan.take();
                v.refresh(None);
            }
        });
        self.rescan.replace(Some(id));
    }

    /// Lists the folder again, staying on `keep` or else the current file.
    pub(crate) fn refresh(self: &Rc<Self>, keep: Option<PathBuf>) {
        let Some(directory) = self.folder.borrow().as_ref().map(|(d, _)| d.clone()) else {
            return;
        };
        let Ok(folder) = self.list(&directory) else {
            return;
        };
        let before = self.current();
        let keeping = keep.is_some();
        let wanted = keep.or_else(|| before.clone());
        let found = wanted.and_then(|w| folder.files.iter().position(|f| *f == w));
        // If the current file has gone, stay at its place in the order.
        let index =
            found.unwrap_or_else(|| self.index.get().min(folder.files.len().saturating_sub(1)));
        let same_list = *self.files.borrow() == folder.files;
        // Files come into an empty folder as they would show on opening it.
        let in_grid = self.in_grid() || self.files.borrow().is_empty();
        let marked = if in_grid && !same_list {
            self.chosen()
        } else {
            Vec::new()
        };
        self.index.set(index);
        self.files.replace(folder.files);
        let written = self.written.take();
        if !same_list {
            self.browser.set_files(&self.files.borrow());
        } else {
            for (at, file) in self.files.borrow().iter().enumerate() {
                if written.contains(file) {
                    self.browser.reload(at);
                }
            }
        }
        let rewritten = before.as_ref().is_some_and(|b| written.contains(b));
        if self.current() != before || rewritten {
            self.show();
            if in_grid {
                self.enter_grid();
            }
        } else {
            // A listing that is the same must not undo a longer highlight.
            if !same_list || keeping {
                self.browser.select(index);
                if in_grid {
                    self.browser.enter_grid();
                }
            }
            self.update_title();
        }
        if marked.len() > 1 && !keeping {
            let still = files::still(marked, &self.files.borrow());
            if !still.is_empty() {
                self.browser.highlight(&still);
            }
        }
    }

    pub(crate) fn save_settings(&self) {
        let mut settings = self.settings.borrow_mut();
        settings.maximized = self.window.is_maximized();
        if !settings.maximized && !self.window.is_fullscreen() {
            let (width, height) = self.window.default_size();
            (settings.width, settings.height) = (width, height);
        }
        settings.details = self.split.shows_sidebar();
        settings.save();
    }

    fn update_title(&self) {
        let Some(path) = self.current() else {
            return;
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.title.set_title(&name);
        let mut subtitle = format!("{} of {}", self.index.get() + 1, self.files.borrow().len());
        if let Some(zoom) = self.zoom.get().filter(|_| self.on_picture()) {
            subtitle.push_str(&format!(" · {zoom}%"));
        }
        self.title.set_subtitle(&subtitle);
        self.window.set_title(Some(&format!("{name} — Periscope")));
    }

    fn on_picture(&self) -> bool {
        self.stack.visible_child_name().as_deref() == Some("picture")
    }

    pub(crate) fn in_grid(&self) -> bool {
        self.stack.visible_child_name().as_deref() == Some("grid")
    }

    /// Opens the folder above, on the one just left.
    fn up(self: &Rc<Self>) {
        let Some(here) = self.folder.borrow().as_ref().map(|(d, _)| d.clone()) else {
            return;
        };
        let Some(above) = here.parent() else {
            return;
        };
        self.open(above);
        let at = self.files.borrow().iter().position(|f| *f == here);
        if let Some(at) = at {
            self.index.set(at);
            self.browser.select(at);
            self.update_title();
        }
    }

    /// Goes into the current file, if it is a folder.
    fn enter(self: &Rc<Self>) {
        if let Some(folder) = self.current().filter(|p| p.is_dir()) {
            self.open(&folder);
        }
    }

    fn enter_grid(&self) {
        if self.files.borrow().is_empty() {
            return;
        }
        self.stop_slideshow();
        self.stop_video();
        self.close_scene();
        self.done_waiting();
        self.loader.read_ahead([]);
        self.browser.strip.set_visible(false);
        self.stack.set_visible_child_name("grid");
        self.browser.enter_grid();
        // The zoom in the title belonged to the picture just left.
        self.update_title();
    }

    /// Returns from the grid to the file at `index`.
    fn leave_grid(self: &Rc<Self>, index: usize) {
        self.index
            .set(index.min(self.files.borrow().len().saturating_sub(1)));
        // The last picture viewed must not flash up while this one loads.
        self.canvas.show_picture(None);
        self.stack.set_visible_child_name("picture");
        self.show();
    }

    pub(crate) fn toggle_grid(self: &Rc<Self>) {
        if self.in_grid() {
            self.leave_grid(self.browser.selected().unwrap_or(self.index.get()));
        } else {
            self.enter_grid();
        }
    }

    fn stop_slideshow(&self) {
        if let Some(timer) = self.slideshow.take() {
            timer.remove();
            self.window.set_fullscreened(false);
        }
    }

    fn toggle_slideshow(self: &Rc<Self>) {
        if self.slideshow.borrow().is_some() {
            self.stop_slideshow();
            return;
        }
        if self.files.borrow().len() < 2 {
            return;
        }
        if self.in_grid() {
            self.leave_grid(self.browser.selected().unwrap_or(self.index.get()));
        }
        self.window.set_fullscreened(true);
        let viewer = Rc::downgrade(self);
        let id = glib::timeout_add_local(SLIDE, move || {
            let Some(v) = viewer.upgrade() else {
                return glib::ControlFlow::Break;
            };
            // A video plays to its end before the show moves on.
            let playing =
                v.media().is_some_and(|s| s.is_playing()) || v.converting.borrow().is_some();
            if !playing {
                v.step(1);
            }
            glib::ControlFlow::Continue
        });
        self.slideshow.replace(Some(id));
    }

    fn rename(self: &Rc<Self>) {
        let Some(path) = self.current() else {
            return;
        };
        // Only the name is edited: losing the extension by accident would
        // leave a file that nothing recognises.
        let text = |part: Option<&std::ffi::OsStr>| {
            part.and_then(|p| p.to_str())
                .unwrap_or_default()
                .to_string()
        };
        let (name, extension) = if path.is_dir() {
            (text(path.file_name()), String::new())
        } else {
            (text(path.file_stem()), text(path.extension()))
        };
        let entry = gtk::Entry::new();
        entry.set_text(&name);
        entry.set_activates_default(true);
        entry.set_hexpand(true);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.append(&entry);
        if !extension.is_empty() {
            let suffix = gtk::Label::new(Some(&format!(".{extension}")));
            suffix.add_css_class("dim-label");
            row.append(&suffix);
        }
        let dialog = adw::AlertDialog::new(Some("Rename"), None);
        dialog.set_extra_child(Some(&row));
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("rename", "Rename");
        dialog.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("rename"));
        dialog.set_close_response("cancel");
        dialog.set_focus(Some(&entry));
        let viewer = Rc::downgrade(self);
        dialog.connect_response(Some("rename"), move |_, _| {
            let Some(v) = viewer.upgrade() else {
                return;
            };
            let new = entry.text();
            if new.is_empty() || new == name {
                return;
            }
            if new.contains('/') {
                v.toast("A name cannot contain /");
                return;
            }
            let target = if extension.is_empty() {
                path.with_file_name(&new)
            } else {
                path.with_file_name(format!("{new}.{extension}"))
            };
            files::rename_to(&v, path.clone(), target);
        });
        dialog.present(Some(&self.window));
    }

    fn show_shortcuts(&self) {
        let page = adw::PreferencesPage::new();
        for (title, keys) in SHORTCUTS {
            let group = adw::PreferencesGroup::builder().title(*title).build();
            for (keys, what) in *keys {
                let row = adw::ActionRow::builder().title(*what).build();
                let label = gtk::Label::new(Some(keys));
                label.add_css_class("dim-label");
                row.add_suffix(&label);
                group.add(&row);
            }
            page.add(&group);
        }
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        view.set_content(Some(&page));
        let dialog = adw::Dialog::builder()
            .title("Keyboard Shortcuts")
            .content_width(460)
            .content_height(640)
            .child(&view)
            .build();
        dialog.present(Some(&self.window));
    }

    fn seek(&self, seconds: i64) {
        if let Some(stream) = self.media() {
            let to = (stream.timestamp() + seconds * 1_000_000).clamp(0, stream.duration().max(0));
            stream.seek(to);
        }
    }

    /// A bad moment to put a question in front of the user unasked.
    pub(crate) fn busy_showing(&self) -> bool {
        self.window.is_fullscreen()
            || self.slideshow.borrow().is_some()
            || self.window.visible_dialog().is_some()
    }

    fn reading_has_selection(&self, shown: Option<&str>) -> bool {
        let view = if shown == Some("document") {
            &self.set_out.view
        } else {
            &self.text
        };
        view.buffer().has_selection()
    }

    pub(crate) fn loader(&self) -> Arc<Loader> {
        self.loader.clone()
    }

    pub(crate) fn current(&self) -> Option<PathBuf> {
        self.files.borrow().get(self.index.get()).cloned()
    }

    fn go(self: &Rc<Self>, to: usize) {
        let len = self.files.borrow().len();
        if len > 0 && (to % len != self.index.get() || self.in_grid()) {
            self.index.set(to % len);
            self.show();
        }
    }

    fn step(self: &Rc<Self>, by: isize) {
        if self.in_grid() {
            return;
        }
        self.direction.set(by.signum());
        let len = self.files.borrow().len() as isize;
        if len > 0 {
            self.go((self.index.get() as isize + by).rem_euclid(len) as usize);
        }
    }

    /// What is playing, video or sound.
    pub(crate) fn media(&self) -> Option<gtk::MediaStream> {
        self.video
            .media_stream()
            .or_else(|| self.audio.media_stream())
    }

    /// A file without a picture: its icon and name.
    fn show_card(&self, icon: &str, path: &Path) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.set_status(icon, &name, "");
        // The colourful icon that file managers have for it.
        if let Some(icon) = crate::browser::file_icon(path) {
            let theme = gtk::IconTheme::for_display(&WidgetExt::display(&self.window));
            let icon = theme.lookup_by_gicon(
                &icon,
                128,
                self.window.scale_factor(),
                gtk::TextDirection::None,
                gtk::IconLookupFlags::empty(),
            );
            self.status.set_paintable(Some(&icon));
        }
        if path.is_dir() {
            self.offer(&[("Open Folder", "win.enter")]);
        }
    }

    /// A page of an icon, a title and some words, with nothing to press yet.
    fn set_status(&self, icon: &str, title: &str, words: &str) {
        self.status.set_paintable(gdk::Paintable::NONE);
        self.status.set_icon_name(Some(icon));
        self.status.set_title(&glib::markup_escape_text(title));
        let words = glib::markup_escape_text(words);
        self.status
            .set_description(Some(&*words).filter(|w| !w.is_empty()));
        self.audio.set_visible(false);
        self.progress.set_visible(false);
        self.offer(&[]);
        self.stack.set_visible_child_name("status");
    }

    /// Buttons below a page's words, the first being the likeliest.
    fn offer(&self, choices: &[(&str, &str)]) {
        while let Some(old) = self.choices.first_child() {
            self.choices.remove(&old);
        }
        for (i, (label, action)) in choices.iter().enumerate() {
            let b = gtk::Button::with_label(label);
            b.add_css_class("pill");
            if i == 0 {
                b.add_css_class("suggested-action");
            }
            b.set_action_name(Some(action));
            self.choices.append(&b);
        }
        self.choices.set_visible(!choices.is_empty());
    }

    /// Nothing is open yet, or there is nothing in the folder.
    fn show_empty(&self) {
        self.title.set_title("Periscope");
        self.title.set_subtitle("");
        self.window.set_title(Some("Periscope"));
        self.set_actions_enabled(false);
        let Some(folder) = self.directory() else {
            self.set_status(
                "",
                "Open Anything",
                "Photos, videos, documents, 3D models and almost any other file. \
                 Choose one, or drop it here.\n\nThe arrow keys then go through \
                 everything in its folder.",
            );
            let icon = glib::Bytes::from_static(include_bytes!("../data/icon-256.png"));
            if let Ok(icon) = gdk::Texture::from_bytes(&icon) {
                self.status.set_paintable(Some(&icon));
            }
            self.offer(&[
                ("Open File…", "win.open"),
                ("Open Folder…", "win.open-folder"),
            ]);
            return;
        };
        let name = folder.file_name().unwrap_or(folder.as_os_str());
        self.title.set_title(&name.to_string_lossy());
        self.set_action_enabled("up", true);
        // It may only look empty.
        if self.settings.borrow().media_only {
            self.set_status(
                "folder-pictures-symbolic",
                "No Photos or Videos Here",
                "Other files in this folder are not being shown.",
            );
            self.offer(&[
                ("Show All Files", "win.media-only"),
                ("Folder Above", "win.up"),
            ]);
        } else {
            self.set_status("folder-symbolic", "Empty Folder", "");
            self.offer(&[
                ("Folder Above", "win.up"),
                ("Open Folder…", "win.open-folder"),
            ]);
        }
    }

    /// Puts up a spinner if the current file is still not there in a while.
    fn wait_for(self: &Rc<Self>, generation: u64) {
        let viewer = Rc::downgrade(self);
        glib::timeout_add_local_once(PATIENCE, move || {
            let Some(v) = viewer.upgrade() else {
                return;
            };
            if v.generation.get() == generation && v.ready.get() != generation && !v.in_grid() {
                // Not over the file that was there before.
                if v.stack.visible_child_name().as_deref() != Some("video") {
                    v.canvas.show_picture(None);
                    v.stack.set_visible_child_name("picture");
                }
                v.spinner.set_visible(true);
                v.spinner.start();
            }
        });
    }

    fn done_waiting(&self) {
        self.ready.set(self.generation.get());
        self.spinner.stop();
        self.spinner.set_visible(false);
        if let Some(stop) = self.converting.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    fn set_actions_enabled(&self, enabled: bool) {
        for name in [
            "previous",
            "next",
            "zoom-in",
            "zoom-out",
            "fit",
            "actual-size",
            "rotate",
            "trash",
            "copy",
            "cut",
            "copy-path",
            "duplicate",
            "delete",
            "open-default",
            "open-item",
            "export",
            "show-in-files",
            "rename",
            "open-with",
            "grid",
            "slideshow",
            "up",
        ] {
            self.set_action_enabled(name, enabled);
        }
    }

    fn set_action_enabled(&self, name: &str, enabled: bool) {
        if let Some(a) = self.window.lookup_action(name) {
            if let Some(a) = a.downcast_ref::<gio::SimpleAction>() {
                a.set_enabled(enabled);
            }
        }
    }

    pub(crate) fn stop_video(&self) {
        let streams = [self.video.media_stream(), self.audio.media_stream()];
        self.video.set_media_stream(gtk::MediaStream::NONE);
        self.audio.set_media_stream(gtk::MediaStream::NONE);
        for stream in streams.into_iter().flatten() {
            stream.pause();
            // Closes the file now, whoever else still holds the stream.
            if let Some(file) = stream.downcast_ref::<gtk::MediaFile>() {
                file.clear();
            }
        }
    }

    fn show_error(&self, why: &str) {
        self.done_waiting();
        self.set_status("dialog-warning-symbolic", "Cannot Show This File", why);
        self.offer(&[("Open in Default Program", "win.open-default")]);
    }

    /// This system cannot play the file. FFmpeg can make a copy that it can.
    fn show_unplayable(self: &Rc<Self>, converted: bool) {
        self.stop_video();
        self.done_waiting();
        let download = periscope_core::playable_download();
        match download {
            Some(0) if !converted => return self.convert_to_play(),
            Some(size) if !converted => {
                self.set_status(
                    "video-x-generic-symbolic",
                    "This System Cannot Play It Yet",
                    &format!(
                        "Periscope can, with a converter that it downloads once ({} MB).",
                        size.div_ceil(1_000_000)
                    ),
                );
                self.offer(&[
                    ("Download and Play", "win.convert-to-play"),
                    ("Open in Default Program", "win.open-default"),
                ]);
            }
            _ => self.show_error(
                "This system lacks what it takes to play it. That is usually in the packages \
                 gstreamer1.0-libav, gstreamer1.0-plugins-bad and gstreamer1.0-plugins-ugly.",
            ),
        }
    }

    /// Makes a copy of the video or sound that can be played, then plays it.
    fn convert_to_play(self: &Rc<Self>) {
        let Some(path) = self.current() else {
            return;
        };
        let generation = self.generation.get();
        self.done_waiting();
        self.set_status(
            "video-x-generic-symbolic",
            "Getting This Ready to Play",
            "This system cannot play it as it is, so Periscope is making a copy that it can. \
             The file itself stays as it was.",
        );
        self.progress.set_fraction(0.0);
        self.progress.set_visible(true);
        self.offer(&[("Open in Default Program", "win.open-default")]);
        let stop = Arc::new(AtomicBool::new(false));
        self.converting.replace(Some(stop.clone()));
        let done = Arc::new(AtomicU64::new(0));
        let (seen, bar) = (done.clone(), self.progress.clone());
        let ticker = glib::timeout_add_local(Duration::from_millis(150), move || {
            bar.set_fraction(seen.load(Ordering::Relaxed) as f64 / 1000.0);
            glib::ControlFlow::Continue
        });
        let viewer = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let made = gio::spawn_blocking(move || {
                periscope_core::playable(&path, &mut |part| {
                    done.store((part * 1000.0) as u64, Ordering::Relaxed);
                    !stop.load(Ordering::Relaxed)
                })
            })
            .await
            .unwrap_or_else(|_| Err("The converter crashed.".to_string()));
            ticker.remove();
            let Some(v) = viewer.upgrade() else {
                return;
            };
            if v.generation.get() != generation || v.in_grid() {
                return;
            }
            v.converting.take();
            match made {
                Ok(copy) => v.play_file(&copy, generation, true),
                Err(why) => v.show_error(&why),
            }
        });
    }

    /// Puts the current file on screen: at once with whatever is ready, and in
    /// full once no other change follows.
    fn show(self: &Rc<Self>) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        let tapped = self.asked.replace(Instant::now()).elapsed() < FLIP_PAUSE && generation > 1;
        if let Some(waiting) = self.settle.take() {
            waiting.remove();
        }
        self.stop_video();
        self.close_scene();
        self.done_waiting();
        self.ready.set(0);
        let thumbnails = self.settings.borrow().thumbnails;
        self.browser.strip.set_visible(thumbnails);
        // Nothing but the pictures coming up should compete with this one.
        self.loader.prefetch([]);

        let Some(path) = self.current() else {
            self.edit.set_visible(false);
            self.canvas.show_picture(None);
            self.show_details();
            self.show_empty();
            return;
        };
        self.update_title();
        self.set_actions_enabled(true);
        self.edit.set_visible(periscope_core::editable(&path));
        self.browser.select(self.index.get());
        self.read_ahead();

        let kind = kind_of(&path);
        // The rest have a page of their own to look at meanwhile.
        if matches!(kind, MediaKind::Image | MediaKind::Video) {
            self.wait_for(generation);
        }
        if kind == MediaKind::Video {
            self.canvas.show_picture(None);
            self.stack.set_visible_child_name("picture");
            self.shown.set(generation);
        } else if kind != MediaKind::Image {
            self.canvas.show_picture(None);
            let icon = match kind {
                MediaKind::Audio => "audio-x-generic-symbolic",
                MediaKind::Folder => "folder-symbolic",
                _ => "text-x-generic-symbolic",
            };
            self.show_card(icon, &path);
            self.shown.set(generation);
        } else if let Some((picture, complete)) = self.loader.quick_ready(&path) {
            self.show_quick(picture, complete, generation);
        } else {
            let viewer = self.clone();
            let loader = self.loader.clone();
            let path = path.clone();
            glib::spawn_future_local(async move {
                let result = gio::spawn_blocking(move || loader.quick(&path)).await;
                if viewer.generation.get() != generation {
                    return;
                }
                match result {
                    Ok(Ok((picture, complete))) => viewer.show_quick(picture, complete, generation),
                    // The full load says what is wrong.
                    _ => viewer.load_full(generation),
                }
            });
        }

        // Starting videos and full decodes would only be thrown away while
        // the key is still down, or tapped quickly. GTK (4.22) also never frees
        // the drawing context of a player, some 10 MB, so none is made in vain.
        let wait = if self.repeating.get() || tapped {
            FLIP_PAUSE
        } else {
            Duration::ZERO
        };
        let viewer = Rc::downgrade(self);
        let source = glib::timeout_add_local_once(wait, move || {
            if let Some(v) = viewer.upgrade() {
                v.settle.take();
                v.settled(generation);
            }
        });
        self.settle.replace(Some(source));
    }

    fn show_quick(self: &Rc<Self>, picture: Arc<Image>, complete: bool, generation: u64) {
        if self.sharp.get() == generation {
            return;
        }
        if complete {
            self.present(picture, generation);
            return;
        }
        self.shown.set(generation);
        self.done_waiting();
        // The first frame of an animation is at its real size already.
        if picture.frames[0].delay_ms > 0 {
            self.canvas.show_picture(Some(texture(&picture, 0)));
        } else {
            self.canvas.show_preview(texture(&picture, 0));
        }
        if !self.in_grid() {
            self.stack.set_visible_child_name("picture");
        }
        self.note_timing("preview");
    }

    fn settled(self: &Rc<Self>, generation: u64) {
        let Some(path) = self.current().filter(|_| !self.in_grid()) else {
            return;
        };
        self.show_details();
        match kind_of(&path) {
            MediaKind::Video | MediaKind::Audio => self.play_file(&path, generation, false),
            MediaKind::Text => self.show_text(path, generation),
            MediaKind::Folder => self.done_waiting(),
            MediaKind::Image => {
                if Scene::is_for(&path) {
                    self.open_scene(path, generation);
                } else if !matches!(self.loader.quick_ready(&path), Some((_, true))) {
                    self.load_full(generation);
                }
                self.prefetch();
            }
        }
    }

    /// Plays a video or sound, or a copy made because this system cannot play
    /// the file itself.
    fn play_file(self: &Rc<Self>, path: &Path, generation: u64, converted: bool) {
        let Some(shown) = self.current() else {
            return;
        };
        // GStreamer would take seconds to give up on these, saying nothing.
        let hopeless = shown.extension().is_some_and(|e| {
            let of = |x: &&str| e.eq_ignore_ascii_case(x);
            ["rm", "rmvb", "ra", "dsf", "dff"].iter().any(of)
        });
        if hopeless && !converted {
            return self.show_unplayable(false);
        }
        let media = self.media_file(path, generation, converted);
        if kind_of(&shown) == MediaKind::Audio {
            if converted {
                self.show_card("audio-x-generic-symbolic", &shown);
            }
            self.audio.set_media_stream(Some(&media));
            self.audio.set_visible(true);
            media.play();
        } else {
            self.video.set_media_stream(Some(&media));
            self.stack.set_visible_child_name("video");
        }
        self.update_title();
    }

    fn show_text(self: &Rc<Self>, path: PathBuf, generation: u64) {
        let viewer = self.clone();
        let source = self.source.borrow().as_ref() == Some(&path);
        glib::spawn_future_local(async move {
            let read = gio::spawn_blocking(move || Reading::of(&path, source)).await;
            if viewer.generation.get() != generation || viewer.in_grid() {
                return;
            }
            viewer.done_waiting();
            match read.unwrap_or_else(|_| Reading::Text(String::new())) {
                Reading::Table(table) => {
                    viewer.grid.show(Rc::new(table));
                    viewer.stack.set_visible_child_name("table");
                    viewer.grid.cells.grab_focus();
                }
                Reading::Document(document) => {
                    viewer.set_out.show(&document);
                    viewer.stack.set_visible_child_name("document");
                    viewer.set_out.view.grab_focus();
                }
                Reading::Text(text) => viewer.set_text(&text),
            }
            // Only the one on screen is held on to.
            let shown = viewer.stack.visible_child_name();
            if shown.as_deref() != Some("table") {
                viewer.grid.clear();
            }
            if shown.as_deref() != Some("document") {
                viewer.set_out.clear();
            }
        });
    }

    fn set_text(&self, text: &str) {
        self.text.buffer().set_text(&text.replace('\0', ""));
        let start = self.text.buffer().start_iter();
        self.text.buffer().place_cursor(&start);
        self.stack.set_visible_child_name("text");
        // Back to the top left, whatever the last file was scrolled to.
        for adjustment in [self.text.hadjustment(), self.text.vadjustment()] {
            adjustment.into_iter().for_each(|a| a.set_value(0.0));
        }
        self.text.grab_focus();
    }

    /// Opens the editor, if this file is one that can be changed.
    fn edit(self: &Rc<Self>) {
        let Some(path) = self.current() else {
            return;
        };
        if self.in_grid() || !periscope_core::editable(&path) {
            return;
        }
        self.stop_slideshow();
        let viewer = Rc::downgrade(self);
        let saved = move || {
            if let Some(v) = viewer.upgrade() {
                v.show();
            }
        };
        if let Err(why) = crate::editor::open(&self.window, &path, saved) {
            let dialog = adw::AlertDialog::new(Some("Cannot Edit This File"), Some(&why));
            dialog.add_response("ok", "OK");
            dialog.present(Some(&self.window));
        }
    }

    /// Turns between a document set out and what is written in its file.
    fn toggle_source(self: &Rc<Self>) {
        let Some(path) = self.current() else {
            return;
        };
        let asked = self.source.borrow().as_ref() == Some(&path);
        self.source.replace((!asked).then_some(path));
        self.show();
    }

    /// Keys that move about a sheet. Left and right still turn to other files,
    /// until a cell is picked.
    fn sheet_key(&self, key: gdk::Key, ctrl: bool, shift: bool) -> bool {
        use gdk::Key;
        let cells = &self.grid.cells;
        match key {
            Key::a if ctrl => self.grid.select_all(),
            Key::c if ctrl && cells.has_picked() => cells.copy(),
            _ if ctrl => return false,
            Key::Escape if cells.has_picked() => cells.unpick(),
            Key::Up | Key::Down if cells.has_picked() || shift => {
                cells.move_by(if key == Key::Up { -1 } else { 1 }, 0, shift)
            }
            Key::Left | Key::Right if cells.has_picked() => {
                cells.move_by(0, if key == Key::Left { -1 } else { 1 }, shift)
            }
            Key::Up => cells.scroll(-1.0, false),
            Key::Down => cells.scroll(1.0, false),
            Key::Page_Up => cells.scroll(-1.0, true),
            Key::Page_Down => cells.scroll(1.0, true),
            Key::Home => cells.scroll_to(false),
            Key::End => cells.scroll_to(true),
            _ => return false,
        }
        true
    }

    fn close_scene(&self) {
        self.scene.take();
        self.pages.set(0);
        self.pager.set_visible(false);
        self.redraw.set(false);
    }

    /// Opens a model or PDF, so that it can be turned or paged through.
    fn open_scene(self: &Rc<Self>, path: PathBuf, generation: u64) {
        let viewer = self.clone();
        glib::spawn_future_local(async move {
            let opened =
                gio::spawn_blocking(move || Scene::open(&path).map(|scene| (scene.pages(), scene)))
                    .await;
            // The picture of it says what is wrong, if anything.
            let Ok(Ok((pages, scene))) = opened else {
                return;
            };
            if viewer.generation.get() != generation || viewer.in_grid() {
                return;
            }
            viewer.scene.replace(Some(Arc::new(Mutex::new(scene))));
            viewer.page.set(0);
            viewer.pages.set(pages);
            viewer.view.set((0.6, 0.5, 1.0));
            if pages > 1 {
                viewer.pager.set_visible(true);
                viewer.page_label.set_text(&format!("1 of {pages}"));
            }
            if pages == 0 {
                viewer.turn_with_mouse();
                // A picture still on its way would undo the turning.
                viewer.sharp.set(generation);
                viewer.draw_model();
            }
        });
    }

    fn turn_with_mouse(self: &Rc<Self>) {
        let viewer = Rc::downgrade(self);
        self.canvas.set_orbit(move |turn| {
            let Some(v) = viewer.upgrade() else {
                return;
            };
            let (yaw, pitch, zoom) = v.view.get();
            v.view.set(match turn {
                Turn::Drag(x, y) => (
                    yaw + x as f32 * 0.01,
                    (pitch + y as f32 * 0.01).clamp(-1.57, 1.57),
                    zoom,
                ),
                Turn::Zoom(by) => (yaw, pitch, (zoom * by as f32).clamp(0.05, 50.0)),
                Turn::Reset => (0.6, 0.5, 1.0),
            });
            v.draw_model();
        });
    }

    /// Draws the model as now viewed; changes made meanwhile are drawn next.
    fn draw_model(self: &Rc<Self>) {
        let Some(scene) = self.scene.borrow().clone() else {
            return;
        };
        if self.drawing.replace(true) {
            self.redraw.set(true);
            return;
        }
        let (yaw, pitch, zoom) = self.view.get();
        let scale = self.canvas.scale_factor();
        let (width, height) = (
            (self.canvas.width() * scale).max(640) as u32,
            (self.canvas.height() * scale).max(480) as u32,
        );
        let generation = self.generation.get();
        let viewer = self.clone();
        glib::spawn_future_local(async move {
            let drawn = gio::spawn_blocking(move || {
                let scene = scene.lock().unwrap_or_else(|e| e.into_inner());
                scene.view(yaw, pitch, zoom, width, height)
            })
            .await;
            viewer.drawing.set(false);
            if viewer.generation.get() == generation {
                if let Ok(Ok(picture)) = drawn {
                    viewer.done_waiting();
                    viewer.canvas.set_frame(texture(&Arc::new(picture), 0));
                    viewer.stack.set_visible_child_name("picture");
                }
            }
            if viewer.redraw.replace(false) {
                viewer.draw_model();
            }
        });
    }

    fn turn_page(self: &Rc<Self>, by: isize) {
        let pages = self.pages.get();
        let Some(scene) = self.scene.borrow().clone().filter(|_| pages > 1) else {
            return;
        };
        let page = self.page.get().saturating_add_signed(by).min(pages - 1);
        if page == self.page.replace(page) {
            return;
        }
        self.page_label
            .set_text(&format!("{} of {pages}", page + 1));
        let generation = self.generation.get();
        let viewer = self.clone();
        glib::spawn_future_local(async move {
            let drawn = gio::spawn_blocking(move || {
                let scene = scene.lock().unwrap_or_else(|e| e.into_inner());
                scene.page(page, PAGE)
            })
            .await;
            if viewer.generation.get() != generation || viewer.page.get() != page {
                return;
            }
            match drawn {
                Ok(Ok(picture)) => viewer.canvas.show_preview(texture(&Arc::new(picture), 0)),
                _ => viewer.toast("That page could not be drawn"),
            }
        });
    }

    fn load_full(self: &Rc<Self>, generation: u64) {
        let Some(path) = self.current() else {
            return;
        };
        let viewer = self.clone();
        let loader = self.loader.clone();
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || load(&loader, &path)).await;
            if viewer.generation.get() != generation || viewer.sharp.get() == generation {
                return;
            }
            match result {
                Ok(Ok(picture)) => viewer.present(picture, generation),
                Ok(Err(why)) => {
                    viewer.canvas.show_picture(None);
                    viewer.show_error(&why);
                    viewer.shown.set(generation);
                }
                Err(_) => {
                    viewer.show_error("Something went wrong while reading the file.");
                    viewer.shown.set(generation);
                }
            }
        });
    }

    fn media_file(
        self: &Rc<Self>,
        path: &Path,
        generation: u64,
        converted: bool,
    ) -> gtk::MediaFile {
        let media = gtk::MediaFile::for_filename(path);
        let viewer = Rc::downgrade(self);
        media.connect_error_notify(move |m| {
            if let (Some(v), Some(_)) = (viewer.upgrade(), m.error()) {
                if v.generation.get() == generation {
                    // Not while the player is still telling of it.
                    glib::idle_add_local_once(move || {
                        if v.generation.get() == generation {
                            v.show_unplayable(converted);
                        }
                    });
                }
            }
        });
        let viewer = Rc::downgrade(self);
        media.connect_prepared_notify(move |m| {
            if let Some(v) = viewer.upgrade() {
                if v.generation.get() == generation && m.is_prepared() {
                    v.done_waiting();
                }
            }
        });
        // GStreamer says nothing about some files it can do nothing with.
        let viewer = Rc::downgrade(self);
        let waiting = media.downgrade();
        glib::timeout_add_local_once(Duration::from_secs(6), move || {
            let (Some(v), Some(m)) = (viewer.upgrade(), waiting.upgrade()) else {
                return;
            };
            if v.generation.get() == generation && !m.is_prepared() && m.error().is_none() {
                v.show_unplayable(converted);
            }
        });
        media.set_muted(self.video_muted.get());
        media.set_loop(self.video_loop.get());
        media
    }

    /// Has the pictures coming up made ready, mostly in the direction of travel.
    fn read_ahead(&self) {
        let files = self.files.borrow();
        let len = files.len() as isize;
        if len == 0 {
            return;
        }
        let at = self.index.get() as isize;
        let way = self.direction.get();
        let mut seen = std::collections::HashSet::new();
        let order = (0..=FLIP_AHEAD).chain((1..=FLIP_BEHIND).map(|d| -d));
        let wanted: Vec<PathBuf> = order
            .map(|distance| (at + distance * way).rem_euclid(len) as usize)
            .filter(|&i| seen.insert(i) && kind_of(&files[i]) == MediaKind::Image)
            .map(|i| files[i].clone())
            .collect();
        self.loader.read_ahead(wanted);
    }

    /// With `PERISCOPE_TIMING` set, tells of each time the window stood still.
    fn note_stalls(self: &Rc<Self>) {
        if std::env::var_os("PERISCOPE_TIMING").is_none() {
            return;
        }
        let viewer = Rc::downgrade(self);
        let last = Cell::new(Instant::now());
        glib::timeout_add_local_full(Duration::from_millis(20), glib::Priority::HIGH, move || {
            let Some(v) = viewer.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let stood = last.replace(Instant::now()).elapsed();
            if stood > Duration::from_millis(120) {
                let name = v.current().and_then(|p| Some(p.file_name()?.to_owned()));
                eprintln!(
                    "stalled {} ms at {:?}",
                    stood.as_millis(),
                    name.unwrap_or_default()
                );
            }
            glib::ControlFlow::Continue
        });
    }

    fn note_timing(&self, what: &str) {
        if std::env::var_os("PERISCOPE_TIMING").is_some() {
            eprintln!(
                "{what} ready {:.0} ms after start, {:.0} ms after asking",
                self.started.elapsed().as_secs_f64() * 1000.0,
                self.asked.get().elapsed().as_secs_f64() * 1000.0
            );
        }
    }

    /// Fills the side panel, if it is open.
    fn show_details(self: &Rc<Self>) {
        if let Some(group) = self.details_group.take() {
            self.details.remove(&group);
        }
        let Some(path) = self.current() else {
            return;
        };
        if !self.split.shows_sidebar() {
            return;
        }
        let generation = self.generation.get();
        let viewer = self.clone();
        glib::spawn_future_local(async move {
            let rows = gio::spawn_blocking(move || {
                let mut rows = periscope_core::info(&path);
                // What the system knows, in its own words.
                let at = rows
                    .iter()
                    .take_while(|(label, _)| *label != "Size")
                    .count();
                rows.splice(at..at, system_info(&path));
                rows
            })
            .await;
            if viewer.generation.get() != generation {
                return;
            }
            let group = adw::PreferencesGroup::new();
            group.set_title("Details");
            for (label, value) in rows.unwrap_or_default() {
                let row = adw::ActionRow::new();
                row.set_title(label);
                row.set_subtitle(&glib::markup_escape_text(&value));
                row.set_subtitle_selectable(true);
                row.add_css_class("property");
                group.add(&row);
            }
            if let Some(old) = viewer.details_group.replace(Some(group.clone())) {
                viewer.details.remove(&old);
            }
            viewer.details.add(&group);
        });
    }

    fn present(self: &Rc<Self>, picture: Arc<Image>, generation: u64) {
        self.sharp.set(generation);
        self.shown.set(generation);
        self.done_waiting();
        self.canvas.show_picture(Some(texture(&picture, 0)));
        let copy = self.current().and_then(|p| self.loader.screen_copy(&p));
        if let Some(copy) = copy {
            self.canvas.set_small(texture(&copy, 0));
        }
        if !self.in_grid() {
            self.stack.set_visible_child_name("picture");
            self.update_title();
        }
        self.note_timing("picture");
        if picture.frames.len() > 1 {
            self.animate(picture, 0, generation);
        }
    }

    fn animate(self: &Rc<Self>, picture: Arc<Image>, frame: usize, generation: u64) {
        let delay = Duration::from_millis(picture.frames[frame].delay_ms.into());
        let viewer = Rc::downgrade(self);
        glib::timeout_add_local_once(delay, move || {
            let Some(viewer) = viewer.upgrade() else {
                return;
            };
            if viewer.generation.get() == generation {
                let next = (frame + 1) % picture.frames.len();
                viewer.canvas.set_frame(texture(&picture, next));
                viewer.animate(picture, next, generation);
            }
        });
    }

    fn prefetch(&self) {
        let files = self.files.borrow();
        let len = files.len() as isize;
        let at = self.index.get() as isize;
        let way = self.direction.get();
        let mut wanted = Vec::new();
        // Nearest first: the next one, the one just left, then further ahead.
        let order = [1, -PICTURES_BEHIND].into_iter().chain(2..=PICTURES_AHEAD);
        for distance in order.filter(|_| len > 1) {
            let path = &files[(at + distance * way).rem_euclid(len) as usize];
            let current = &files[at as usize];
            if path != current && kind_of(path) == MediaKind::Image && !wanted.contains(path) {
                wanted.push(path.clone());
            }
        }
        self.loader.prefetch(wanted);
    }

    pub(crate) fn toast(&self, message: &str) {
        let toast = adw::Toast::new(&glib::markup_escape_text(message));
        // The newest matters most: waiting its turn, it would come too late.
        toast.set_priority(adw::ToastPriority::High);
        toast.set_timeout(3);
        self.toasts.add_toast(toast);
    }

    fn choose_file(self: &Rc<Self>) {
        let dialog = self.chooser("Open File");
        let viewer = self.clone();
        dialog.open(Some(&self.window), gio::Cancellable::NONE, move |result| {
            if let Some(path) = result.ok().and_then(|f| f.path()) {
                viewer.open(&path);
            }
        });
    }

    fn choose_folder(self: &Rc<Self>) {
        let dialog = self.chooser("Open Folder");
        let viewer = self.clone();
        dialog.select_folder(Some(&self.window), gio::Cancellable::NONE, move |result| {
            if let Some(path) = result.ok().and_then(|f| f.path()) {
                viewer.open(&path);
            }
        });
    }

    /// Starts in the folder being viewed.
    fn chooser(&self, title: &str) -> gtk::FileDialog {
        let dialog = gtk::FileDialog::builder().title(title).modal(true).build();
        if let Some(here) = self.directory() {
            dialog.set_initial_folder(Some(&gio::File::for_path(here)));
        }
        dialog
    }

    fn show_about(&self) {
        let about = adw::AboutDialog::builder()
            .application_name("Periscope")
            .application_icon(crate::APP_ID)
            .version(update::VERSION)
            .developer_name("The Periscope project")
            .comments("A fast viewer for every kind of file.")
            .website("https://github.com/douggreenak/Periscope")
            .issue_url("https://github.com/douggreenak/Periscope/issues")
            .license_type(gtk::License::Gpl30)
            .build();
        about.present(Some(&self.window));
    }

    pub(crate) fn add_action(self: &Rc<Self>, name: &str, run: impl Fn(&Rc<Viewer>) + 'static) {
        let action = gio::SimpleAction::new(name, None);
        let viewer = Rc::downgrade(self);
        action.connect_activate(move |_, _| {
            if let Some(v) = viewer.upgrade() {
                run(&v);
            }
        });
        self.window.add_action(&action);
    }

    fn add_actions(self: &Rc<Self>) {
        self.add_action("open", |v| v.choose_file());
        self.add_action("open-folder", |v| v.choose_folder());
        self.add_action("convert-to-play", |v| v.convert_to_play());
        self.add_action("about", |v| v.show_about());
        self.add_action("previous", |v| v.step(-1));
        self.add_action("next", |v| v.step(1));
        self.add_action("up", |v| v.up());
        self.add_action("enter", |v| v.enter());
        self.add_action("page", |v| v.turn_page(1));
        self.add_action("page-back", |v| v.turn_page(-1));
        let media_only = gio::SimpleAction::new_stateful(
            "media-only",
            None,
            &self.settings.borrow().media_only.to_variant(),
        );
        let viewer = Rc::downgrade(self);
        media_only.connect_activate(move |action, _| {
            if let Some(v) = viewer.upgrade() {
                let only = !v.settings.borrow().media_only;
                action.set_state(&only.to_variant());
                v.settings.borrow_mut().media_only = only;
                v.save_settings();
                v.refresh(None);
            }
        });
        self.window.add_action(&media_only);
        let hidden = gio::SimpleAction::new_stateful(
            "hidden",
            None,
            &self.settings.borrow().hidden.to_variant(),
        );
        let viewer = Rc::downgrade(self);
        hidden.connect_activate(move |action, _| {
            if let Some(v) = viewer.upgrade() {
                let show = !v.settings.borrow().hidden;
                action.set_state(&show.to_variant());
                v.settings.borrow_mut().hidden = show;
                periscope_core::show_hidden(show);
                v.save_settings();
                v.refresh(None);
            }
        });
        self.window.add_action(&hidden);
        self.add_action("first", |v| v.go(0));
        self.add_action("last", |v| v.go(v.files.borrow().len().saturating_sub(1)));
        self.add_action("fit", |v| v.canvas.fit());
        self.add_action("actual-size", |v| v.canvas.actual_size());
        self.add_action("zoom-in", |v| v.canvas.zoom_by(1.25, None));
        self.add_action("zoom-out", |v| v.canvas.zoom_by(0.8, None));
        self.add_action("rotate", |v| v.canvas.rotate(true));
        self.add_action("rotate-back", |v| v.canvas.rotate(false));
        files::add_actions(self);
        let thumbnails = gio::SimpleAction::new_stateful(
            "thumbnails",
            None,
            &self.settings.borrow().thumbnails.to_variant(),
        );
        let viewer = Rc::downgrade(self);
        thumbnails.connect_activate(move |action, _| {
            if let Some(v) = viewer.upgrade() {
                let shown = !v.settings.borrow().thumbnails;
                action.set_state(&shown.to_variant());
                v.settings.borrow_mut().thumbnails = shown;
                v.browser.strip.set_visible(shown && !v.in_grid());
            }
        });
        self.window.add_action(&thumbnails);
        self.add_action("grid", |v| v.toggle_grid());
        self.add_action("slideshow", |v| v.toggle_slideshow());
        self.add_action("rename", |v| v.rename());
        self.add_action("source", |v| v.toggle_source());
        self.add_action("shortcuts", |v| v.show_shortcuts());
        self.add_action("seek-back", |v| v.seek(-5));
        self.add_action("seek", |v| v.seek(5));
        self.add_action("mute", |v| {
            v.video_muted.set(!v.video_muted.get());
            if let Some(stream) = v.media() {
                stream.set_muted(v.video_muted.get());
            }
            v.toast(if v.video_muted.get() {
                "Muted"
            } else {
                "Sound on"
            });
        });
        self.add_action("loop", |v| {
            v.video_loop.set(!v.video_loop.get());
            if let Some(stream) = v.media() {
                stream.set_loop(v.video_loop.get());
            }
            v.toast(if v.video_loop.get() {
                "Video repeats"
            } else {
                "Video plays once"
            });
        });
        self.add_action("open-with", |v| {
            if let Some(path) = v.current() {
                let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
                launcher.set_always_ask(true);
                let viewer = Rc::downgrade(v);
                launcher.launch(Some(&v.window), gio::Cancellable::NONE, move |result| {
                    // Closing the chooser is not worth a message.
                    if let (Err(e), Some(v)) = (result, viewer.upgrade()) {
                        if !e.matches(gtk::DialogError::Dismissed) {
                            v.toast(e.message());
                        }
                    }
                });
            }
        });
        let sort = gio::SimpleAction::new_stateful(
            "sort",
            Some(glib::VariantTy::STRING),
            &sort_name(self.settings.borrow().sort).to_variant(),
        );
        let viewer = Rc::downgrade(self);
        sort.connect_activate(move |action, value| {
            if let (Some(v), Some(value)) = (viewer.upgrade(), value) {
                action.set_state(value);
                v.settings.borrow_mut().sort = sort_from_name(value.str().unwrap_or_default());
                v.refresh(None);
            }
        });
        self.window.add_action(&sort);
        let descending = gio::SimpleAction::new_stateful(
            "descending",
            None,
            &self.settings.borrow().descending.to_variant(),
        );
        let viewer = Rc::downgrade(self);
        descending.connect_activate(move |action, _| {
            if let Some(v) = viewer.upgrade() {
                let reversed = !v.settings.borrow().descending;
                action.set_state(&reversed.to_variant());
                v.settings.borrow_mut().descending = reversed;
                v.refresh(None);
            }
        });
        self.window.add_action(&descending);
        self.add_action("update", |v| update::check(v, true));
        let automatic = gio::SimpleAction::new_stateful(
            "auto-update",
            None,
            &self.settings.borrow().auto_update.to_variant(),
        );
        let viewer = Rc::downgrade(self);
        automatic.connect_activate(move |action, _| {
            if let Some(v) = viewer.upgrade() {
                let on = !v.settings.borrow().auto_update;
                action.set_state(&on.to_variant());
                v.settings.borrow_mut().auto_update = on;
                v.save_settings();
            }
        });
        self.window.add_action(&automatic);
        update::check_soon(self);
        self.add_action("details", |v| {
            v.split.set_show_sidebar(!v.split.shows_sidebar())
        });
        // The same with a tick in the menu.
        let shown = gio::PropertyAction::new("details-shown", &self.split, "show-sidebar");
        self.window.add_action(&shown);
        let viewer = Rc::downgrade(self);
        self.split.connect_show_sidebar_notify(move |_| {
            if let Some(v) = viewer.upgrade() {
                v.show_details();
            }
        });
        self.add_action("export", export::open);
        self.add_action("edit", |v| v.edit());
        self.add_action("fullscreen", |v| {
            v.window.set_fullscreened(!v.window.is_fullscreen())
        });
        self.add_action("show-in-files", |v| {
            if let Some(path) = v.current() {
                let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
                launcher.open_containing_folder(Some(&v.window), gio::Cancellable::NONE, |_| {});
            }
        });
    }

    fn add_input(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let viewer = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            use gdk::Key;
            let Some(v) = viewer.upgrade() else {
                return glib::Propagation::Proceed;
            };
            // Dialogs and the menu have their own keys.
            if v.window.visible_dialog().is_some() {
                return glib::Propagation::Proceed;
            }
            let ctrl = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
            let shift = modifiers.contains(gdk::ModifierType::SHIFT_MASK);
            let alt = modifiers.contains(gdk::ModifierType::ALT_MASK);
            // The same in the grid as on a picture.
            let shown = v.stack.visible_child_name();
            let shown = shown.as_deref();
            let reading = matches!(shown, Some("text" | "document"));
            if shown == Some("table") && !v.in_grid() && !alt && v.sheet_key(key, ctrl, shift) {
                return glib::Propagation::Stop;
            }
            let action = match key {
                Key::Up if alt => "up",
                Key::Down if alt => "open-item",
                Key::Left if alt => "back",
                Key::Right if alt => "forward",
                Key::Home if alt => "home",
                Key::Return | Key::KP_Enter if alt => "details",
                Key::Return | Key::KP_Enter if ctrl => "open-default",
                Key::N if ctrl => "new-folder",
                Key::C if ctrl => "copy-path",
                Key::a if ctrl && reading => return glib::Propagation::Proceed,
                Key::c if ctrl && reading && v.reading_has_selection(shown) => {
                    return glib::Propagation::Proceed
                }
                Key::c if ctrl => "copy",
                Key::x if ctrl => "cut",
                Key::v if ctrl => "paste",
                Key::d if ctrl => "duplicate",
                Key::z if ctrl => "undo",
                Key::Z | Key::y if ctrl => "redo",
                Key::l if ctrl => "go-to",
                Key::h if ctrl => "hidden",
                Key::f if ctrl => "find",
                Key::g if ctrl => "find-next",
                Key::F3 => "find-next",
                Key::i if ctrl => "details",
                Key::r if ctrl => "reload",
                Key::u if ctrl => "source",
                Key::F5 => "reload",
                Key::comma if ctrl => "preferences",
                Key::o if ctrl => "open",
                Key::O if ctrl => "open-folder",
                Key::E if ctrl => "edit",
                Key::e if ctrl => "export",
                Key::Delete if shift => "delete",
                Key::Menu => {
                    files::pop_up(&v, &v.toasts, 40.0, 40.0);
                    return glib::Propagation::Stop;
                }
                Key::F10 if shift => {
                    files::pop_up(&v, &v.toasts, 40.0, 40.0);
                    return glib::Propagation::Stop;
                }
                Key::q | Key::w if ctrl => {
                    v.window.close();
                    return glib::Propagation::Stop;
                }
                _ => "",
            };
            if !action.is_empty() {
                v.held.set(None);
                if let Some(at) = v.browser.selected().filter(|_| v.in_grid()) {
                    v.index.set(at);
                }
                let _ = WidgetExt::activate_action(&v.window, &format!("win.{action}"), None);
                return glib::Propagation::Stop;
            }
            // In the grid the arrows, Enter and Space move about it.
            if v.in_grid() {
                let action = match key {
                    // Selecting all and the like is the grid's own.
                    _ if ctrl => return glib::Propagation::Proceed,
                    Key::g | Key::Escape => "grid",
                    Key::Delete => "trash",
                    Key::F2 => "rename",
                    Key::f | Key::F11 => "fullscreen",
                    Key::question | Key::F1 => "shortcuts",
                    _ => return glib::Propagation::Proceed,
                };
                // Act on the highlighted file, not the one last viewed.
                if let Some(at) = v.browser.selected() {
                    v.index.set(at);
                }
                let _ = WidgetExt::activate_action(&v.window, &format!("win.{action}"), None);
                return glib::Propagation::Stop;
            }
            // Text scrolls for itself.
            if reading
                && matches!(
                    key,
                    Key::Up | Key::Down | Key::Page_Up | Key::Page_Down | Key::Home | Key::End
                )
            {
                return glib::Propagation::Proceed;
            }
            let paged = v.pages.get() > 1;
            let action = match key {
                _ if ctrl || modifiers.contains(gdk::ModifierType::ALT_MASK) => {
                    return glib::Propagation::Proceed
                }
                Key::Left if shift && v.video.media_stream().is_some() => "seek-back",
                Key::Right if shift && v.video.media_stream().is_some() => "seek",
                Key::Page_Up | Key::Up if paged => "page-back",
                Key::Page_Down | Key::Down if paged => "page",
                Key::Return | Key::KP_Enter => "enter",
                Key::Left | Key::Page_Up | Key::BackSpace => "previous",
                Key::Right | Key::Page_Down => "next",
                Key::space => match v.media() {
                    Some(stream) => {
                        stream.set_playing(!stream.is_playing());
                        return glib::Propagation::Stop;
                    }
                    None => "next",
                },
                Key::Home => "first",
                Key::End => "last",
                Key::plus | Key::equal | Key::KP_Add => "zoom-in",
                Key::minus | Key::KP_Subtract => "zoom-out",
                Key::_0 | Key::KP_0 => "fit",
                Key::_1 | Key::KP_1 => "actual-size",
                Key::r => "rotate",
                Key::R => "rotate-back",
                Key::f | Key::F11 => "fullscreen",
                Key::Delete => "trash",
                Key::t => "thumbnails",
                Key::i => "details",
                Key::g => "grid",
                Key::s => "slideshow",
                Key::m => "mute",
                Key::l => "loop",
                Key::F2 => "rename",
                Key::question | Key::F1 => "shortcuts",
                Key::Escape if v.slideshow.borrow().is_some() => "slideshow",
                Key::Escape if v.window.is_fullscreen() => "fullscreen",
                _ => return glib::Propagation::Proceed,
            };
            let repeat = v.held.replace(Some(key)) == Some(key);
            if matches!(action, "previous" | "next") {
                // Every picture passed gets seen: a held key waits for the screen.
                if repeat && v.shown.get() != v.generation.get() {
                    return glib::Propagation::Stop;
                }
                v.repeating.set(repeat);
            }
            let _ = WidgetExt::activate_action(&v.window, &format!("win.{action}"), None);
            v.repeating.set(false);
            glib::Propagation::Stop
        });
        let viewer = Rc::downgrade(self);
        keys.connect_key_released(move |_, _, _, _| {
            if let Some(v) = viewer.upgrade() {
                v.held.set(None);
            }
        });
        self.window.add_controller(keys);

        let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let viewer = Rc::downgrade(self);
        drop.connect_drop(move |_, value, _, _| {
            let path = value
                .get::<gdk::FileList>()
                .ok()
                .and_then(|l| l.files().first().and_then(|f| f.path()));
            match (viewer.upgrade(), path) {
                (Some(v), Some(p)) => {
                    v.open(&p);
                    true
                }
                _ => false,
            }
        });
        self.window.add_controller(drop);

        for list in [&self.browser.strip, &self.browser.grid] {
            let click = gtk::GestureClick::new();
            click.set_button(gdk::BUTTON_SECONDARY);
            // Before the list takes the click for its own.
            click.set_propagation_phase(gtk::PropagationPhase::Capture);
            let viewer = Rc::downgrade(self);
            click.connect_pressed(move |click, _, x, y| {
                let list = click.widget().and_downcast::<gtk::ScrolledWindow>();
                let (Some(v), Some(list)) = (viewer.upgrade(), list) else {
                    return;
                };
                click.set_state(gtk::EventSequenceState::Claimed);
                let Some(file) = Browser::file_at(&list, x, y) else {
                    if v.in_grid() {
                        files::pop_up_for_folder(&v, &list, x, y);
                    }
                    return;
                };
                let at = v.files.borrow().iter().position(|f| *f == file);
                let Some(at) = at else {
                    return;
                };
                if !v.in_grid() {
                    v.go(at);
                } else {
                    // Within a longer highlight the commands are for all of it.
                    if !v.browser.highlighted().contains(&at) {
                        v.browser.select(at);
                    }
                    v.index.set(at);
                }
                files::pop_up(&v, &list, x, y);
            });
            list.add_controller(click);
        }
        for stage in [
            self.canvas.upcast_ref::<gtk::Widget>(),
            self.video.upcast_ref(),
            self.status.upcast_ref(),
        ] {
            let click = gtk::GestureClick::new();
            click.set_button(gdk::BUTTON_SECONDARY);
            let viewer = Rc::downgrade(self);
            click.connect_pressed(move |click, _, x, y| {
                if let (Some(v), Some(on)) = (viewer.upgrade(), click.widget()) {
                    files::pop_up(&v, &on, x, y);
                }
            });
            stage.add_controller(click);
        }

        let double = gtk::GestureClick::new();
        let viewer = Rc::downgrade(self);
        double.connect_pressed(move |_, presses, _, _| {
            if let (2, Some(v)) = (presses, viewer.upgrade()) {
                v.window.set_fullscreened(!v.window.is_fullscreen());
            }
        });
        self.canvas.add_controller(double);
    }
}

/// The kind of file, when it was changed and where it is.
fn system_info(path: &Path) -> Vec<(&'static str, String)> {
    let mut rows = Vec::new();
    if let Ok(about) = gio::File::for_path(path).query_info(
        "standard::content-type,time::modified",
        gio::FileQueryInfoFlags::NONE,
        gio::Cancellable::NONE,
    ) {
        if let Some(kind) = about.content_type() {
            rows.push(("Kind", gio::content_type_get_description(&kind).to_string()));
        }
        let changed = about
            .modification_date_time()
            .and_then(|t| t.to_local().ok());
        if let Some(changed) = changed.and_then(|t| t.format("%x %R").ok()) {
            rows.push(("Changed", changed.to_string()));
        }
    }
    if let Some(folder) = path.parent() {
        rows.push(("Folder", folder.to_string_lossy().into_owned()));
    }
    rows
}

/// Runs off the main thread. Formats the core cannot read go to the system's
/// loaders (HEIC, AVIF, JPEG XL and whatever else is installed).
fn load(loader: &Loader, path: &Path) -> Result<Arc<Image>, String> {
    match loader.load(path) {
        Ok(picture) => Ok(picture),
        Err(Error::Failed(why)) => Err(periscope_core::explain(path, Some(&why))),
        // The system's loaders have had their try too.
        Err(Error::Unsupported) => Err(periscope_core::explain(path, None)),
    }
}

pub fn system_load(path: &Path, max: Option<i32>) -> Result<Image, String> {
    use gtk::gdk_pixbuf::Pixbuf;
    let picture = match max {
        Some(max) => Pixbuf::from_file_at_size(path, max, max),
        None => Pixbuf::from_file(path),
    }
    .map_err(|e| e.message().to_string())?;
    let picture = picture.apply_embedded_orientation().unwrap_or(picture);
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let (stride, channels) = (picture.rowstride() as usize, picture.n_channels() as usize);
    let data = picture.read_pixel_bytes();
    let mut pixels = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for p in data[y * stride..y * stride + width * channels].chunks_exact(channels) {
            let a = if channels == 4 { p[3] as u32 } else { 255 };
            pixels.extend(p[..3].iter().map(|&c| ((c as u32 * a + 127) / 255) as u8));
            pixels.push(a as u8);
        }
    }
    Ok(Image {
        width: width as u32,
        height: height as u32,
        frames: vec![periscope_core::Frame {
            pixels,
            delay_ms: 0,
        }],
    })
}

/// The longest side of any screen, in its own pixels.
fn longest_screen_side() -> u32 {
    let Some(display) = gdk::Display::default() else {
        return 0;
    };
    let monitors = display.monitors();
    (0..monitors.n_items())
        .filter_map(|i| monitors.item(i).and_downcast::<gdk::Monitor>())
        .map(|m| {
            let size = m.geometry();
            (size.width().max(size.height()) * m.scale_factor()).max(0) as u32
        })
        .max()
        .unwrap_or(0)
}

/// Wraps a frame without copying it; the texture keeps the picture alive.
pub fn texture(picture: &Arc<Image>, frame: usize) -> gdk::Texture {
    struct Pixels(Arc<Image>, usize);
    impl AsRef<[u8]> for Pixels {
        fn as_ref(&self) -> &[u8] {
            &self.0.frames[self.1].pixels
        }
    }
    let bytes = glib::Bytes::from_owned(Pixels(picture.clone(), frame));
    gdk::MemoryTexture::new(
        picture.width as i32,
        picture.height as i32,
        gdk::MemoryFormat::R8g8b8a8Premultiplied,
        &bytes,
        picture.width as usize * 4,
    )
    .upcast()
}

/// What a file with no picture and nothing to play is shown as.
enum Reading {
    Table(periscope_core::Table),
    Document(periscope_core::Document),
    Text(String),
}

impl Reading {
    /// Blocks.
    fn of(path: &Path, source: bool) -> Reading {
        if !source {
            if let Some(table) = periscope_core::table(path) {
                return Reading::Table(table);
            }
            if let Some(document) = periscope_core::document(path) {
                return Reading::Document(document);
            }
        }
        Reading::Text(periscope_core::text(path))
    }
}
