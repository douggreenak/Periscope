//! The row of thumbnails under the picture.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

use gtk::prelude::*;
use gtk::{gio, glib};
use periscope_core::{kind_of, Loader, MediaKind};

use crate::window::texture;

const SIZE: u32 = 192;

type Job = (PathBuf, glib::SendWeakRef<gtk::Image>);

/// Newest request first, so what is on screen now is drawn before what
/// scrolled past.
#[derive(Default)]
struct Queue {
    jobs: Mutex<Vec<Job>>,
    ready: Condvar,
}

pub struct Strip {
    pub widget: gtk::ScrolledWindow,
    list: gtk::ListView,
    names: gtk::StringList,
    selection: gtk::SingleSelection,
}

impl Strip {
    /// `chosen` is called with the position the user clicks.
    pub fn new(loader: Arc<Loader>, chosen: impl Fn(usize) + 'static) -> Strip {
        let queue = Arc::new(Queue::default());
        for _ in 0..Loader::thumbnail_threads() {
            let (queue, loader) = (queue.clone(), loader.clone());
            std::thread::spawn(move || worker(&queue, &loader));
        }

        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            let image = gtk::Image::new();
            image.set_pixel_size(72);
            image.set_size_request(96, 72);
            if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
                item.set_child(Some(&image));
            }
        });
        factory.connect_bind(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let (Some(image), Some(path)) = (
                item.child().and_downcast::<gtk::Image>(),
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
            if kind_of(&path) == Some(MediaKind::Video) {
                image.set_icon_name(Some("video-x-generic-symbolic"));
                return;
            }
            image.set_icon_name(Some("image-x-generic-symbolic"));
            queue
                .jobs
                .lock()
                .unwrap()
                .push((path, image.downgrade().into()));
            queue.ready.notify_one();
        });

        let names = gtk::StringList::new(&[]);
        let selection = gtk::SingleSelection::new(Some(names.clone()));
        let list = gtk::ListView::new(Some(selection.clone()), Some(factory));
        list.set_orientation(gtk::Orientation::Horizontal);
        list.set_single_click_activate(true);
        list.add_css_class("navigation-sidebar");
        list.connect_activate(move |_, position| chosen(position as usize));

        let widget = gtk::ScrolledWindow::builder()
            .vscrollbar_policy(gtk::PolicyType::Never)
            .child(&list)
            .build();
        Strip {
            widget,
            list,
            names,
            selection,
        }
    }

    pub fn set_files(&self, files: &[PathBuf]) {
        let uris: Vec<String> = files.iter().map(|p| uri(p)).collect();
        let uris: Vec<&str> = uris.iter().map(String::as_str).collect();
        self.names.splice(0, self.names.n_items(), &uris);
    }

    pub fn select(&self, index: usize) {
        if (index as u32) < self.names.n_items() {
            self.selection.set_selected(index as u32);
            // At launch the row has no size yet and would ignore the request,
            // so ask again on each frame until it has one.
            let selection = self.selection.clone();
            self.list.add_tick_callback(move |list, _| {
                if list.width() == 0 {
                    return glib::ControlFlow::Continue;
                }
                list.scroll_to(selection.selected(), gtk::ListScrollFlags::NONE, None);
                glib::ControlFlow::Break
            });
        }
    }
}

fn uri(path: &Path) -> String {
    gio::File::for_path(path).uri().into()
}

fn worker(queue: &Queue, loader: &Loader) {
    loop {
        let (path, target) = {
            let mut jobs = queue.jobs.lock().unwrap();
            loop {
                match jobs.pop() {
                    Some(job) => break job,
                    None => jobs = queue.ready.wait(jobs).unwrap(),
                }
            }
        };
        let Ok(picture) = loader
            .thumbnail(&path, SIZE)
            .or_else(|_| system_thumbnail(&path))
        else {
            continue;
        };
        let wanted = uri(&path);
        glib::idle_add_once(move || {
            // The widget may have been reused for another file meanwhile.
            if let Some(image) = target.upgrade() {
                if image.widget_name() == wanted {
                    image.set_paintable(Some(&texture(&picture, 0)));
                }
            }
        });
    }
}

/// For formats only the system reads.
fn system_thumbnail(path: &Path) -> Result<Arc<periscope_core::Image>, periscope_core::Error> {
    crate::window::system_load(path, Some(SIZE as i32))
        .map(Arc::new)
        .map_err(periscope_core::Error::Failed)
}
