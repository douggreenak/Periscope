//! The folder's thumbnails: a row under the picture and a grid that replaces
//! it, sharing one list and one selection.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use gtk::prelude::*;
use gtk::{gio, glib};
use periscope_core::{kind_of, Loader, MediaKind};

use crate::window::texture;

const SIZE: u32 = 192;

struct Job {
    position: u32,
    path: PathBuf,
    target: glib::SendWeakRef<gtk::Image>,
}

/// Thumbnails waiting to be made. In the row the ones nearest the selection
/// come first, as the list asks for many that are out of sight. The grid is
/// scrolled freely, so there the newest request is the likeliest on screen.
#[derive(Default)]
struct Queue {
    jobs: Mutex<Vec<Job>>,
    ready: Condvar,
    /// The selection, or `u32::MAX` while the grid is up.
    near: AtomicU32,
}

pub struct Browser {
    pub strip: gtk::ScrolledWindow,
    pub grid: gtk::ScrolledWindow,
    strip_list: gtk::ListView,
    /// The row is being changed by the program, not by a click.
    busy: Rc<Cell<bool>>,
    grid_list: gtk::GridView,
    names: gtk::StringList,
    selection: gtk::SingleSelection,
    /// The grid's own, as several may be highlighted there.
    many: gtk::MultiSelection,
    queue: Arc<Queue>,
}

impl Browser {
    /// `chosen` is called with the position the user clicks in the row, and
    /// `opened` with the one double-clicked or entered in the grid.
    pub fn new(
        loader: Arc<Loader>,
        chosen: impl Fn(usize) + 'static,
        opened: impl Fn(usize) + 'static,
    ) -> Browser {
        let queue = Arc::new(Queue::default());
        for _ in 0..Loader::thumbnail_threads() {
            let (queue, loader) = (queue.clone(), loader.clone());
            std::thread::spawn(move || worker(&queue, &loader));
        }

        let names = gtk::StringList::new(&[]);
        let selection = gtk::SingleSelection::new(Some(names.clone()));

        let many = gtk::MultiSelection::new(Some(names.clone()));

        let strip_list = gtk::ListView::new(
            Some(selection.clone()),
            Some(factory(&queue, 96, 64, false)),
        );
        strip_list.set_orientation(gtk::Orientation::Horizontal);
        // The arrow keys go from file to file wherever the focus is.
        strip_list.set_can_focus(false);
        strip_list.add_css_class("navigation-sidebar");
        // One click opens. GTK's own way to do that also moves the highlight to
        // whatever is under the pointer.
        let busy = Rc::new(Cell::new(false));
        let ours = busy.clone();
        selection.connect_selected_notify(move |s| {
            if !ours.get() && s.selected() != gtk::INVALID_LIST_POSITION {
                chosen(s.selected() as usize);
            }
        });
        let strip = gtk::ScrolledWindow::builder()
            .vscrollbar_policy(gtk::PolicyType::Never)
            .child(&strip_list)
            .build();

        let grid_list =
            gtk::GridView::new(Some(many.clone()), Some(factory(&queue, 192, 144, true)));
        grid_list.set_max_columns(32);
        grid_list.add_css_class("navigation-sidebar");
        grid_list.connect_activate(move |_, position| opened(position as usize));
        let grid = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&grid_list)
            .build();

        Browser {
            strip,
            grid,
            strip_list,
            grid_list,
            names,
            selection,
            many,
            queue,
            busy,
        }
    }

    /// Changes the row without that counting as a click.
    fn quietly(&self, change: impl FnOnce()) {
        let before = self.busy.replace(true);
        change();
        self.busy.set(before);
    }

    pub fn set_files(&self, files: &[PathBuf]) {
        let uris: Vec<String> = files.iter().map(|p| uri(p)).collect();
        let uris: Vec<&str> = uris.iter().map(String::as_str).collect();
        self.quietly(|| self.names.splice(0, self.names.n_items(), &uris));
    }

    /// Draws one thumbnail again, for a file whose contents changed.
    pub fn reload(&self, index: usize) {
        if let Some(name) = self.names.string(index as u32) {
            let selected = self.selection.selected();
            let marked = self.many.is_selected(index as u32);
            self.quietly(|| {
                self.names.splice(index as u32, 1, &[&name]);
                self.selection.set_selected(selected);
            });
            if marked {
                self.many.select_item(index as u32, false);
            }
        }
    }

    /// Every position highlighted in the grid.
    pub fn highlighted(&self) -> Vec<usize> {
        let set = self.many.selection();
        (0..set.size() as u32)
            .map(|n| set.nth(n) as usize)
            .collect()
    }

    pub fn highlight(&self, positions: &[u32]) {
        let mask = gtk::Bitset::new_empty();
        for at in positions {
            mask.add(*at);
        }
        let all = gtk::Bitset::new_range(0, self.names.n_items());
        self.many.set_selection(&mask, &all);
    }

    /// The first position highlighted in the grid, if any.
    pub fn selected(&self) -> Option<usize> {
        let set = self.many.selection();
        (!set.is_empty()).then(|| set.minimum() as usize)
    }

    pub fn select(&self, index: usize) {
        self.queue.near.store(index as u32, Ordering::Relaxed);
        if (index as u32) < self.names.n_items() {
            self.quietly(|| self.selection.set_selected(index as u32));
            self.many.select_item(index as u32, true);
            reveal(&self.strip_list, index as u32, |list, at| {
                list.scroll_to(at, gtk::ListScrollFlags::NONE, None);
                // In the middle, to show what comes next as well. All are as wide.
                let (Some(room), Some(files)) = (list.hadjustment(), list.model()) else {
                    return;
                };
                let each = room.upper() / f64::from(files.n_items().max(1));
                room.set_value(each * (f64::from(at) + 0.5) - room.page_size() / 2.0);
            });
        }
    }

    /// Scrolls the grid to the selection and gives it the keyboard.
    pub fn enter_grid(&self) {
        self.queue.near.store(u32::MAX, Ordering::Relaxed);
        if let Some(at) = self.selected() {
            reveal(&self.grid_list, at as u32, |grid, at| {
                grid.scroll_to(at, gtk::ListScrollFlags::FOCUS, None);
                grid.grab_focus();
            });
        }
    }

    /// The file under a point of the row or the grid.
    pub fn file_at(list: &gtk::ScrolledWindow, x: f64, y: f64) -> Option<PathBuf> {
        let mut widget = list.pick(x, y, gtk::PickFlags::DEFAULT);
        while let Some(at) = widget {
            // Past the cell itself there would only be its neighbours.
            if at == *list || at.is::<gtk::ListView>() || at.is::<gtk::GridView>() {
                return None;
            }
            let cell = at.clone().downcast::<gtk::Box>().ok();
            let cell = cell.or_else(|| at.first_child().and_downcast());
            let image = cell
                .and_then(|c| c.first_child())
                .and_downcast::<gtk::Image>();
            if let Some(image) = image {
                return gio::File::for_uri(&image.widget_name()).path();
            }
            widget = at.parent();
        }
        None
    }
}

/// A list without a size yet ignores a request to scroll, so ask on each frame
/// until it has one.
fn reveal<W: IsA<gtk::Widget>>(list: &W, at: u32, scroll: impl Fn(&W, u32) + 'static) {
    // Only the latest matters where several wait for the first layout.
    let known = list.as_ref();
    known.set_widget_name(&at.to_string());
    list.add_tick_callback(move |list, _| {
        if list.width() == 0 {
            return glib::ControlFlow::Continue;
        }
        if list.widget_name() == at.to_string() {
            scroll(list, at);
        }
        glib::ControlFlow::Break
    });
}

/// The icon file managers have for a file of this name.
pub fn file_icon(path: &Path) -> Option<gio::Icon> {
    if kind_of(path) == MediaKind::Folder {
        return Some(gio::ThemedIcon::new("folder").upcast());
    }
    let (kind, _) = gio::content_type_guess(path.file_name().map(Path::new), None::<&[u8]>);
    Some(gio::content_type_get_icon(&kind))
}

fn factory(queue: &Arc<Queue>, width: i32, height: i32, named: bool) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, item| {
        let image = gtk::Image::new();
        image.set_pixel_size(height);
        image.set_size_request(width, height);
        let label = gtk::Label::new(None);
        label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        label.set_max_width_chars(1);
        label.set_hexpand(true);
        label.add_css_class("caption");
        let both = gtk::Box::new(gtk::Orientation::Vertical, 2);
        both.append(&image);
        both.append(&label);
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            item.set_child(Some(&both));
        }
    });
    let queue = queue.clone();
    factory.connect_bind(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let (Some(image), Some(path)) = (
            item.child()
                .and_then(|c| c.first_child())
                .and_downcast::<gtk::Image>(),
            item.item().and_downcast::<gtk::StringObject>(),
        ) else {
            return;
        };
        // Paths travel as URIs so names that are not UTF-8 survive.
        let uri = path.string();
        let Some(path) = gio::File::for_uri(&uri).path() else {
            return;
        };
        image.set_widget_name(&uri);
        image.set_tooltip_text(path.file_name().and_then(|n| n.to_str()));
        let kind = kind_of(&path);
        if let Some(label) = image.next_sibling().and_downcast::<gtk::Label>() {
            label.set_text(&path.file_name().unwrap_or_default().to_string_lossy());
            // The row of thumbnails names only what a picture does not show.
            label.set_visible(named || kind != MediaKind::Image);
        }
        // Icons are drawn for these sizes; a thumbnail takes all the room.
        image.set_pixel_size(if height > 100 { 96 } else { 48 });
        image.set_from_gicon(
            &file_icon(&path).unwrap_or_else(|| gio::ThemedIcon::new("text-x-generic").upcast()),
        );
        if !matches!(kind, MediaKind::Image | MediaKind::Video) {
            let mut jobs = queue.jobs.lock().unwrap();
            jobs.retain(|j| j.target.upgrade().is_some_and(|t| t != image));
            return;
        }
        let mut jobs = queue.jobs.lock().unwrap();
        // Widgets are reused, and only each one's latest file matters. This
        // also keeps the queue no longer than the number of widgets.
        jobs.retain(|j| j.target.upgrade().is_some_and(|t| t != image));
        jobs.push(Job {
            position: item.position(),
            path,
            target: image.downgrade().into(),
        });
        queue.ready.notify_one();
    });
    factory
}

fn uri(path: &Path) -> String {
    gio::File::for_path(path).uri().into()
}

fn worker(queue: &Queue, loader: &Loader) {
    loop {
        let Job { path, target, .. } = {
            let mut jobs = queue.jobs.lock().unwrap();
            loop {
                let near = queue.near.load(Ordering::Relaxed);
                let next = if near == u32::MAX {
                    jobs.len().checked_sub(1)
                } else {
                    (0..jobs.len()).min_by_key(|&i| jobs[i].position.abs_diff(near))
                };
                match next {
                    Some(i) => break jobs.remove(i),
                    None => jobs = queue.ready.wait(jobs).unwrap(),
                }
            }
        };
        let made = loader
            .thumbnail(&path, SIZE)
            .or_else(|_| system_thumbnail(&path));
        let wanted = uri(&path);
        glib::idle_add_once(move || {
            // The widget may have been reused for another file meanwhile.
            let Some(image) = target.upgrade().filter(|i| i.widget_name() == wanted) else {
                return;
            };
            if let Ok(picture) = made {
                image.set_pixel_size(image.height_request());
                image.set_paintable(Some(&texture(&picture, 0)));
            } else if let Some(name) = image.next_sibling() {
                // An icon alone does not say which file it is.
                name.set_visible(true);
            }
        });
    }
}

/// For formats only the system reads.
fn system_thumbnail(path: &Path) -> Result<Arc<periscope_core::Image>, periscope_core::Error> {
    if kind_of(path) == MediaKind::Video {
        // One the file manager has made, if any.
        let made = gio::File::for_path(path)
            .query_info(
                "thumbnail::path,thumbnail::is-valid",
                gio::FileQueryInfoFlags::NONE,
                gio::Cancellable::NONE,
            )
            .ok()
            .filter(|i| i.boolean("thumbnail::is-valid"))
            .and_then(|i| i.attribute_byte_string("thumbnail::path"))
            .ok_or(periscope_core::Error::Unsupported)?;
        return periscope_core::decode(Path::new(made.as_str())).map(Arc::new);
    }
    crate::window::system_load(path, Some(SIZE as i32))
        .map(Arc::new)
        .map_err(periscope_core::Error::Failed)
}
