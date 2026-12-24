use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use periscope_core::{kind_of, Error, Folder, Image, Loader, MediaKind};

use crate::canvas::Canvas;
use crate::strip::Strip;

/// How far to read ahead, in the direction of travel and behind.
const PICTURES_AHEAD: isize = 3;
const PICTURES_BEHIND: isize = 1;

pub struct Viewer {
    pub window: adw::ApplicationWindow,
    title: adw::WindowTitle,
    stack: gtk::Stack,
    canvas: Canvas,
    video: gtk::Video,
    status: adw::StatusPage,
    toasts: adw::ToastOverlay,
    strip: Strip,
    split: adw::OverlaySplitView,
    details: adw::PreferencesPage,
    details_group: RefCell<Option<adw::PreferencesGroup>>,
    /// Which change of picture the full-quality version has arrived for.
    sharp: Cell<u64>,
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
            "Open (Ctrl+O)",
            "win.open",
        ));
        header.pack_start(&button(
            "go-previous-symbolic",
            "Previous (←)",
            "win.previous",
        ));
        header.pack_start(&button("go-next-symbolic", "Next (→)", "win.next"));

        let menu = gio::Menu::new();
        for (label, action) in [
            ("Fit to Window", "win.fit"),
            ("Actual Size", "win.actual-size"),
            ("Thumbnails", "win.thumbnails"),
            ("Details", "win.details"),
            ("Full Screen", "win.fullscreen"),
            ("Show in Files", "win.show-in-files"),
            ("Copy", "win.copy"),
        ] {
            menu.append(Some(label), Some(action));
        }
        let menu_button = gtk::MenuButton::new();
        menu_button.set_icon_name("open-menu-symbolic");
        menu_button.set_tooltip_text(Some("Menu"));
        menu_button.set_menu_model(Some(&menu));
        header.pack_end(&menu_button);
        header.pack_end(&button(
            "user-trash-symbolic",
            "Move to Trash (Del)",
            "win.trash",
        ));
        header.pack_end(&button(
            "object-rotate-right-symbolic",
            "Rotate (R)",
            "win.rotate",
        ));

        let canvas = Canvas::default();
        let video = gtk::Video::new();
        video.set_autoplay(true);
        let status = adw::StatusPage::new();
        let stack = gtk::Stack::new();
        stack.add_named(&status, Some("status"));
        stack.add_named(&canvas, Some("picture"));
        stack.add_named(&video, Some("video"));
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&stack));

        let details = adw::PreferencesPage::new();
        let split = adw::OverlaySplitView::new();
        split.set_content(Some(&toasts));
        split.set_sidebar(Some(&details));
        split.set_sidebar_position(gtk::PackType::End);
        split.set_show_sidebar(false);

        // The strip needs the viewer to act on clicks, which does not exist yet.
        let this: Rc<RefCell<std::rc::Weak<Viewer>>> = Rc::default();
        let clicked = this.clone();
        let strip = Strip::new(loader.clone(), move |index| {
            let viewer = clicked.borrow().upgrade();
            if let Some(viewer) = viewer {
                viewer.go(index);
            }
        });

        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(&split));
        view.add_bottom_bar(&strip.widget);

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .default_width(1100)
            .default_height(760)
            .title("Periscope")
            .content(&view)
            .build();
        window.connect_fullscreened_notify(move |w| {
            view.set_reveal_top_bars(!w.is_fullscreen());
            view.set_reveal_bottom_bars(!w.is_fullscreen());
        });

        let viewer = Rc::new(Viewer {
            window,
            title,
            stack,
            canvas,
            video,
            status,
            toasts,
            strip,
            split,
            details,
            details_group: RefCell::default(),
            sharp: Cell::new(0),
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
        viewer.show_empty();
        viewer
    }

    pub fn open(self: &Rc<Self>, path: &Path) {
        match Folder::open(path) {
            Ok(folder) => {
                self.index.set(folder.index);
                self.files.replace(folder.files);
                self.strip.set_files(&self.files.borrow());
                self.show();
            }
            Err(e) => self.toast(&format!("Cannot open: {e}")),
        }
    }

    fn current(&self) -> Option<PathBuf> {
        self.files.borrow().get(self.index.get()).cloned()
    }

    fn go(self: &Rc<Self>, to: usize) {
        let len = self.files.borrow().len();
        if len > 0 && to % len != self.index.get() {
            self.index.set(to % len);
            self.show();
        }
    }

    fn step(self: &Rc<Self>, by: isize) {
        self.direction.set(by.signum());
        let len = self.files.borrow().len() as isize;
        if len > 0 {
            self.go((self.index.get() as isize + by).rem_euclid(len) as usize);
        }
    }

    fn show_empty(&self) {
        self.status.set_icon_name(Some("image-x-generic-symbolic"));
        self.status.set_title("No Picture Open");
        self.status
            .set_description(Some("Press Ctrl+O, or drop a file or folder here."));
        self.stack.set_visible_child_name("status");
        self.title.set_title("Periscope");
        self.title.set_subtitle("");
        self.set_actions_enabled(false);
    }

    fn set_actions_enabled(&self, enabled: bool) {
        for name in [
            "previous",
            "next",
            "fit",
            "actual-size",
            "rotate",
            "trash",
            "copy",
            "show-in-files",
        ] {
            if let Some(a) = self.window.lookup_action(name) {
                if let Some(a) = a.downcast_ref::<gio::SimpleAction>() {
                    a.set_enabled(enabled);
                }
            }
        }
    }

    fn stop_video(&self) {
        if let Some(stream) = self.video.media_stream() {
            stream.pause();
        }
        self.video.set_media_stream(gtk::MediaStream::NONE);
    }

    fn show_error(&self, why: &str) {
        self.status.set_icon_name(Some("dialog-warning-symbolic"));
        self.status.set_title("Cannot Show This File");
        self.status
            .set_description(Some(&glib::markup_escape_text(why)));
        self.stack.set_visible_child_name("status");
    }

    /// Displays the current file and reads its neighbours ahead.
    fn show(self: &Rc<Self>) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        self.asked.set(Instant::now());
        self.stop_video();

        let Some(path) = self.current() else {
            self.canvas.show_picture(None);
            self.show_details();
            self.show_empty();
            return;
        };
        let count = self.files.borrow().len();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.title.set_title(&name);
        self.title
            .set_subtitle(&format!("{} of {count}", self.index.get() + 1));
        self.window.set_title(Some(&format!("{name} — Periscope")));
        self.set_actions_enabled(true);
        self.strip.select(self.index.get());
        self.show_details();
        self.prefetch();

        if kind_of(&path) == Some(MediaKind::Video) {
            self.canvas.show_picture(None);
            let media = gtk::MediaFile::for_filename(&path);
            let viewer = Rc::downgrade(self);
            media.connect_error_notify(move |m| {
                if let (Some(v), Some(e)) = (viewer.upgrade(), m.error()) {
                    if v.generation.get() == generation {
                        v.show_error(e.message());
                    }
                }
            });
            self.video.set_media_stream(Some(&media));
            self.stack.set_visible_child_name("video");
            return;
        }

        if !self.loader.is_cached(&path) {
            self.show_preview(&path, generation);
        }

        let viewer = self.clone();
        let loader = self.loader.clone();
        glib::spawn_future_local(async move {
            let worker_path = path.clone();
            let result = gio::spawn_blocking(move || load(&loader, &worker_path)).await;
            if viewer.generation.get() != generation {
                return;
            }
            match result {
                Ok(Ok(picture)) => viewer.present(picture, generation),
                Ok(Err(why)) => {
                    viewer.canvas.show_picture(None);
                    viewer.show_error(&why);
                }
                Err(_) => viewer.show_error("The decoder crashed."),
            }
        });
    }

    /// Shows the camera's own preview while the full picture decodes.
    fn show_preview(self: &Rc<Self>, path: &Path, generation: u64) {
        let viewer = self.clone();
        let loader = self.loader.clone();
        let path = path.to_path_buf();
        glib::spawn_future_local(async move {
            let preview = gio::spawn_blocking(move || loader.preview(&path)).await;
            if viewer.generation.get() != generation || viewer.sharp.get() == generation {
                return;
            }
            if let Ok(Some(preview)) = preview {
                let preview = Arc::new(preview);
                viewer.canvas.show_preview(texture(&preview, 0));
                viewer.stack.set_visible_child_name("picture");
                viewer.note_timing("preview");
            }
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
            let rows = gio::spawn_blocking(move || periscope_core::info(&path)).await;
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
        self.canvas.show_picture(Some(texture(&picture, 0)));
        self.stack.set_visible_child_name("picture");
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
            if path != current && kind_of(path) != Some(MediaKind::Video) && !wanted.contains(path)
            {
                wanted.push(path.clone());
            }
        }
        self.loader.prefetch(wanted);
    }

    fn toast(&self, message: &str) {
        self.toasts
            .add_toast(adw::Toast::new(&glib::markup_escape_text(message)));
    }

    fn choose_file(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::builder().title("Open").modal(true).build();
        let viewer = self.clone();
        dialog.open(Some(&self.window), gio::Cancellable::NONE, move |result| {
            if let Some(path) = result.ok().and_then(|f| f.path()) {
                viewer.open(&path);
            }
        });
    }

    fn trash(self: &Rc<Self>) {
        let Some(path) = self.current() else {
            return;
        };
        self.stop_video();
        match gio::File::for_path(&path).trash(gio::Cancellable::NONE) {
            Ok(()) => {
                let mut files = self.files.borrow_mut();
                files.retain(|p| *p != path);
                let last = files.len().saturating_sub(1);
                drop(files);
                self.strip.set_files(&self.files.borrow());
                self.index.set(self.index.get().min(last));
                self.show();
                self.toast("Moved to Trash");
            }
            Err(e) => self.toast(e.message()),
        }
    }

    fn copy(&self) {
        let Some(path) = self.current() else {
            return;
        };
        let file = gio::File::for_path(&path);
        let list = gdk::FileList::from_array(&[file]);
        let content = gdk::ContentProvider::for_value(&list.to_value());
        match self.window.clipboard().set_content(Some(&content)) {
            Ok(()) => self.toast("Copied"),
            Err(e) => self.toast(&e.to_string()),
        }
    }

    fn add_action(self: &Rc<Self>, name: &str, run: impl Fn(&Rc<Viewer>) + 'static) {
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
        self.add_action("previous", |v| v.step(-1));
        self.add_action("next", |v| v.step(1));
        self.add_action("first", |v| v.go(0));
        self.add_action("last", |v| v.go(v.files.borrow().len().saturating_sub(1)));
        self.add_action("fit", |v| v.canvas.fit());
        self.add_action("actual-size", |v| v.canvas.actual_size());
        self.add_action("zoom-in", |v| v.canvas.zoom_by(1.25, None));
        self.add_action("zoom-out", |v| v.canvas.zoom_by(0.8, None));
        self.add_action("rotate", |v| v.canvas.rotate(true));
        self.add_action("rotate-back", |v| v.canvas.rotate(false));
        self.add_action("trash", |v| v.trash());
        self.add_action("thumbnails", |v| {
            v.strip.widget.set_visible(!v.strip.widget.is_visible())
        });
        self.add_action("details", |v| {
            v.split.set_show_sidebar(!v.split.shows_sidebar());
            v.show_details();
        });
        self.add_action("copy", |v| v.copy());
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
            let ctrl = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
            let action = match key {
                Key::o if ctrl => "open",
                Key::c if ctrl => "copy",
                Key::q | Key::w if ctrl => {
                    v.window.close();
                    return glib::Propagation::Stop;
                }
                _ if ctrl || modifiers.contains(gdk::ModifierType::ALT_MASK) => {
                    return glib::Propagation::Proceed
                }
                Key::Left | Key::Page_Up | Key::BackSpace => "previous",
                Key::Right | Key::Page_Down => "next",
                Key::space => match v.video.media_stream() {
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
                Key::Escape if v.window.is_fullscreen() => "fullscreen",
                _ => return glib::Propagation::Proceed,
            };
            let _ = WidgetExt::activate_action(&v.window, &format!("win.{action}"), None);
            glib::Propagation::Stop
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

/// Runs off the main thread. Formats the core cannot read go to the system's
/// loaders (HEIC, AVIF, JPEG XL and whatever else is installed).
fn load(loader: &Loader, path: &Path) -> Result<Arc<Image>, String> {
    match loader.load(path) {
        Ok(picture) => Ok(picture),
        Err(Error::Failed(why)) => Err(why),
        Err(Error::Unsupported) => system_load(path, None).map(Arc::new),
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
