//! Draws one picture with zoom, pan and rotation.

use std::cell::{Cell, RefCell};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};

type ZoomReport = Box<dyn Fn(Option<u32>)>;

/// What the mouse and zoom keys ask of a 3D model.
#[derive(Clone, Copy)]
pub enum Turn {
    Drag(f64, f64),
    Zoom(f64),
    Reset,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Canvas {
        pub texture: RefCell<Option<gdk::Texture>>,
        /// The same picture no larger than the screen, drawn in its place while
        /// that is as sharp: the whole of a photo takes long to draw.
        pub small: RefCell<Option<gdk::Texture>>,
        /// Screen pixels per picture pixel; `None` fits the window.
        pub zoom: Cell<Option<f64>>,
        /// Offset of the picture's centre from the window's, in widget units.
        pub pan: Cell<(f64, f64)>,
        pub quarter_turns: Cell<u8>,
        pub pointer: Cell<(f64, f64)>,
        /// A stand-in for a larger picture, so it may be drawn bigger than it is.
        pub preview: Cell<bool>,
        /// Told the zoom, in percent of actual size, when it changes.
        pub on_zoom: RefCell<Option<super::ZoomReport>>,
        pub reported: Cell<Option<u32>>,
        /// Set while a model is shown: the view is then its to change.
        pub orbit: RefCell<Option<std::rc::Rc<dyn Fn(super::Turn)>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "PeriscopeCanvas";
        type Type = super::Canvas;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Canvas {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_hexpand(true);
            obj.set_vexpand(true);
            obj.set_overflow(gtk::Overflow::Hidden);
            obj.add_gestures();
        }
    }

    impl WidgetImpl for Canvas {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let Some(texture) = self.texture.borrow().clone() else {
                return;
            };
            let scale = obj.scale();
            obj.report_zoom(scale);
            let (w, h) = (
                texture.width() as f32 * scale as f32,
                texture.height() as f32 * scale as f32,
            );
            let (dx, dy) = self.pan.get();
            // Show individual pixels when zoomed far in, smooth otherwise.
            let filter = if scale * obj.scale_factor() as f64 >= 4.0 {
                gsk::ScalingFilter::Nearest
            } else {
                gsk::ScalingFilter::Trilinear
            };
            snapshot.save();
            snapshot.translate(&graphene::Point::new(
                (obj.width() as f64 / 2.0 + dx) as f32,
                (obj.height() as f64 / 2.0 + dy) as f32,
            ));
            snapshot.rotate(90.0 * self.quarter_turns.get() as f32);
            let needed = w * obj.scale_factor() as f32;
            let small = self.small.borrow();
            let drawn = small
                .as_ref()
                .filter(|s| needed <= s.width() as f32 * 1.05)
                .unwrap_or(&texture);
            snapshot.append_scaled_texture(
                drawn,
                filter,
                &graphene::Rect::new(-w / 2.0, -h / 2.0, w, h),
            );
            snapshot.restore();
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            self.obj().clamp_pan();
        }
    }
}

glib::wrapper! {
    pub struct Canvas(ObjectSubclass<imp::Canvas>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for Canvas {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl Canvas {
    /// Shows a new picture, fitted and unrotated.
    pub fn show_picture(&self, texture: Option<gdk::Texture>) {
        let imp = self.imp();
        imp.orbit.take();
        imp.preview.set(false);
        imp.texture.replace(texture);
        imp.small.take();
        imp.zoom.set(None);
        imp.pan.set((0.0, 0.0));
        imp.quarter_turns.set(0);
        self.queue_draw();
    }

    /// Shows a smaller version of the coming picture, filling the window.
    pub fn show_preview(&self, texture: gdk::Texture) {
        self.show_picture(Some(texture));
        self.imp().preview.set(true);
    }

    /// Gives a screen-sized copy of the picture now shown.
    pub fn set_small(&self, texture: gdk::Texture) {
        self.imp().small.replace(Some(texture));
    }

    pub fn set_orbit(&self, turn: impl Fn(Turn) + 'static) {
        self.imp().orbit.replace(Some(std::rc::Rc::new(turn)));
    }

    /// True if a model took the request.
    fn turn(&self, by: Turn) -> bool {
        let orbit = self.imp().orbit.borrow().clone();
        orbit.inspect(|orbit| orbit(by)).is_some()
    }

    pub fn connect_zoom(&self, report: impl Fn(Option<u32>) + 'static) {
        self.imp().on_zoom.replace(Some(Box::new(report)));
    }

    /// Passes on the zoom once drawing is over, as changing labels must wait.
    fn report_zoom(&self, scale: f64) {
        let imp = self.imp();
        let percent = (!imp.preview.get())
            .then(|| (scale * self.scale_factor() as f64 * 100.0).round() as u32);
        if imp.reported.replace(percent) != percent {
            let canvas = self.downgrade();
            glib::idle_add_local_once(move || {
                if let Some(canvas) = canvas.upgrade() {
                    if let Some(report) = &*canvas.imp().on_zoom.borrow() {
                        report(canvas.imp().reported.get());
                    }
                }
            });
        }
    }

    /// Replaces the pixels, keeping the view: used for animation frames.
    pub fn set_frame(&self, texture: gdk::Texture) {
        self.imp().texture.replace(Some(texture));
        self.imp().small.take();
        self.queue_draw();
    }

    /// Picture size as it appears, so width and height swap when turned.
    fn shown_size(&self) -> Option<(f64, f64)> {
        let texture = self.imp().texture.borrow();
        let t = texture.as_ref()?;
        let (w, h) = (t.width() as f64, t.height() as f64);
        Some(if self.imp().quarter_turns.get() % 2 == 1 {
            (h, w)
        } else {
            (w, h)
        })
    }

    fn fit_scale(&self) -> f64 {
        let Some((w, h)) = self.shown_size() else {
            return 1.0;
        };
        let fit = (self.width() as f64 / w).min(self.height() as f64 / h);
        // Small pictures stay at their real size.
        let largest = if self.imp().preview.get() {
            f64::MAX
        } else {
            1.0 / self.scale_factor() as f64
        };
        fit.min(largest).max(0.0001)
    }

    /// Widget units per picture pixel.
    fn scale(&self) -> f64 {
        match self.imp().zoom.get() {
            Some(z) => z / self.scale_factor() as f64,
            None => self.fit_scale(),
        }
    }

    pub fn fit(&self) {
        if self.turn(Turn::Reset) {
            return;
        }
        self.imp().zoom.set(None);
        self.imp().pan.set((0.0, 0.0));
        self.queue_draw();
    }

    pub fn actual_size(&self) {
        self.imp().zoom.set(Some(1.0));
        self.clamp_pan();
        self.queue_draw();
    }

    /// Zooms by `factor`, keeping the point `at` (widget coordinates) still.
    pub fn zoom_by(&self, factor: f64, at: Option<(f64, f64)>) {
        if self.shown_size().is_none() || self.turn(Turn::Zoom(factor)) {
            return;
        }
        let device = self.scale_factor() as f64;
        let old = self.scale();
        let lowest = self.fit_scale().min(1.0 / device);
        let new = (old * factor).clamp(lowest, 32.0 / device);
        let centre = (self.width() as f64 / 2.0, self.height() as f64 / 2.0);
        let at = at.unwrap_or(centre);
        let (px, py) = self.imp().pan.get();
        let ratio = new / old;
        let (ox, oy) = (at.0 - centre.0, at.1 - centre.1);
        self.imp()
            .pan
            .set((ox - (ox - px) * ratio, oy - (oy - py) * ratio));
        self.imp().zoom.set(Some(new * device));
        self.clamp_pan();
        self.queue_draw();
    }

    pub fn rotate(&self, clockwise: bool) {
        let step = if clockwise { 1 } else { 3 };
        let turns = &self.imp().quarter_turns;
        turns.set((turns.get() + step) % 4);
        self.fit();
    }

    fn clamp_pan(&self) {
        let Some((w, h)) = self.shown_size() else {
            return;
        };
        let scale = self.scale();
        let max_x = ((w * scale - self.width() as f64) / 2.0).max(0.0);
        let max_y = ((h * scale - self.height() as f64) / 2.0).max(0.0);
        let (x, y) = self.imp().pan.get();
        self.imp()
            .pan
            .set((x.clamp(-max_x, max_x), y.clamp(-max_y, max_y)));
    }

    fn add_gestures(&self) {
        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion(glib::clone!(
            #[weak(rename_to = canvas)]
            self,
            move |_, x, y| canvas.imp().pointer.set((x, y))
        ));
        self.add_controller(motion);

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        scroll.connect_scroll(glib::clone!(
            #[weak(rename_to = canvas)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |controller, _, dy| {
                // Touchpads report pixels, wheels report notches.
                let notches = match controller.unit() {
                    gdk::ScrollUnit::Surface => dy / 50.0,
                    _ => dy,
                };
                canvas.zoom_by(1.2f64.powf(-notches), Some(canvas.imp().pointer.get()));
                glib::Propagation::Stop
            }
        ));
        self.add_controller(scroll);

        let drag = gtk::GestureDrag::new();
        let origin = std::rc::Rc::new(Cell::new((0.0, 0.0)));
        let last_drag = std::rc::Rc::new(Cell::new((0.0, 0.0)));
        drag.connect_drag_begin(glib::clone!(
            #[weak(rename_to = canvas)]
            self,
            #[strong]
            origin,
            #[strong]
            last_drag,
            move |_, _, _| {
                origin.set(canvas.imp().pan.get());
                last_drag.set((0.0, 0.0));
            }
        ));
        drag.connect_drag_update(glib::clone!(
            #[weak(rename_to = canvas)]
            self,
            move |_, dx, dy| {
                let (lx, ly) = last_drag.replace((dx, dy));
                if canvas.turn(Turn::Drag(dx - lx, dy - ly)) {
                    return;
                }
                let (x, y) = origin.get();
                canvas.imp().pan.set((x + dx, y + dy));
                canvas.clamp_pan();
                canvas.queue_draw();
            }
        ));
        self.add_controller(drag);

        let pinch = gtk::GestureZoom::new();
        let last = std::rc::Rc::new(Cell::new(1.0));
        pinch.connect_begin(glib::clone!(
            #[strong]
            last,
            move |_, _| last.set(1.0)
        ));
        pinch.connect_scale_changed(glib::clone!(
            #[weak(rename_to = canvas)]
            self,
            move |gesture, total| {
                canvas.zoom_by(total / last.replace(total), gesture.bounding_box_center());
            }
        ));
        self.add_controller(pinch);
    }
}
