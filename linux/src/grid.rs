//! A spreadsheet, drawn a screenful at a time: only the cells in sight are ever
//! laid out, so a sheet of a hundred thousand rows scrolls as a small one does.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, pango};
use periscope_core::{column_name, Table};

/// Room between a cell's words and its edges.
const PAD: f64 = 8.0;

/// The cells picked out: where the drag began and where it is now.
#[derive(Clone, Copy)]
struct Picked {
    from: (usize, usize),
    to: (usize, usize),
}

impl Picked {
    fn rows(self) -> (usize, usize) {
        (self.from.0.min(self.to.0), self.from.0.max(self.to.0))
    }
    fn columns(self) -> (usize, usize) {
        (self.from.1.min(self.to.1), self.from.1.max(self.to.1))
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Cells {
        pub table: RefCell<Option<Rc<Table>>>,
        pub sheet: Cell<usize>,
        /// Where each column starts, and where the last one ends.
        pub edges: RefCell<Vec<f64>>,
        pub row_height: Cell<f64>,
        /// The width of the row numbers.
        pub gutter: Cell<f64>,
        pub across: gtk::Adjustment,
        pub down: gtk::Adjustment,
        pub(super) picked: Cell<Option<Picked>>,
        /// Cells changed since the table was read, by sheet, row and column.
        pub changed: RefCell<HashMap<(usize, usize, usize), (String, bool)>>,
        /// Empty rows and columns past the end, to type into while editing.
        pub room: Cell<(usize, usize)>,
        /// Told of the cell picked.
        #[allow(clippy::type_complexity)]
        pub on_pick: RefCell<Option<Rc<dyn Fn()>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Cells {
        const NAME: &'static str = "PeriscopeCells";
        type Type = super::Cells;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_accessible_role(gtk::AccessibleRole::Grid);
        }
    }

    impl ObjectImpl for Cells {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_hexpand(true);
            obj.set_vexpand(true);
            obj.set_focusable(true);
            obj.set_overflow(gtk::Overflow::Hidden);
            obj.add_input();
        }
    }

    impl WidgetImpl for Cells {
        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            self.obj().bounds();
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.obj().draw(snapshot);
        }
    }
}

glib::wrapper! {
    pub struct Cells(ObjectSubclass<imp::Cells>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Cells {
    fn new() -> Self {
        glib::Object::new()
    }

    fn size(&self) -> (usize, usize) {
        let imp = self.imp();
        imp.table
            .borrow()
            .as_ref()
            .and_then(|t| t.sheets.get(imp.sheet.get()))
            .map_or((0, 0), |s| {
                let (rows, columns) = imp.room.get();
                (s.rows.len() + rows, s.widths.len() + columns)
            })
    }

    /// Room to type past what is there.
    pub fn set_room(&self, rows: usize, columns: usize) {
        self.imp().room.set((rows, columns));
    }

    pub fn connect_pick(&self, told: impl Fn() + 'static) {
        self.imp().on_pick.replace(Some(Rc::new(told)));
    }

    fn told(&self) {
        let told = self.imp().on_pick.borrow().clone();
        if let Some(told) = told {
            told();
        }
    }

    /// The sheet's name and the cell the next keys go to.
    pub fn picked(&self) -> Option<(String, usize, usize)> {
        let imp = self.imp();
        let (row, column) = imp.picked.get()?.to;
        let table = imp.table.borrow().clone()?;
        let sheet = table.sheets.get(imp.sheet.get())?;
        Some((sheet.name.clone(), row, column))
    }

    pub fn pick(&self, row: usize, column: usize) {
        self.imp().picked.set(Some(Picked {
            from: (row, column),
            to: (row, column),
        }));
        self.reveal((row, column));
        self.queue_draw();
        self.told();
    }

    /// Shows `text` in a cell of the sheet in sight.
    pub fn set_value(&self, row: usize, column: usize, text: String, number: bool) {
        let imp = self.imp();
        let key = (imp.sheet.get(), row, column);
        imp.changed.borrow_mut().insert(key, (text, number));
        self.queue_draw();
    }

    fn show_sheet(&self, sheet: usize) {
        let imp = self.imp();
        imp.sheet.set(sheet);
        imp.picked.set(None);
        let layout = self.create_pango_layout(Some("0"));
        let (digit, line) = layout.pixel_size();
        let digit = f64::from(digit.max(5));
        imp.row_height.set((f64::from(line) + 8.0).round());
        let mut edges = vec![0.0];
        if let Some(s) = imp
            .table
            .borrow()
            .as_ref()
            .and_then(|t| t.sheets.get(sheet))
        {
            let mut at = 0.0;
            let room = std::iter::repeat_n(&10u16, imp.room.get().1);
            for &characters in s.widths.iter().chain(room) {
                at += (f64::from(characters) * digit + 2.0 * PAD + 2.0).round();
                edges.push(at);
            }
            let digits = (s.rows.len() + imp.room.get().0).max(1).ilog10() + 1;
            imp.gutter
                .set((f64::from(digits.max(2)) * digit + 2.0 * PAD).round());
        }
        imp.edges.replace(edges);
        imp.across.set_value(0.0);
        imp.down.set_value(0.0);
        self.bounds();
        self.queue_draw();
    }

    /// Tells the scroll bars how much there is to scroll over.
    fn bounds(&self) {
        let imp = self.imp();
        let height = imp.row_height.get().max(1.0);
        let wide = imp.edges.borrow().last().copied().unwrap_or(0.0);
        let tall = self.size().0 as f64 * height;
        let page = (
            (f64::from(self.width()) - imp.gutter.get()).max(0.0),
            (f64::from(self.height()) - height).max(0.0),
        );
        for (adjustment, upper, page, step) in [
            (&imp.across, wide, page.0, 40.0),
            (&imp.down, tall, page.1, height),
        ] {
            let upper = upper.max(page);
            let value = adjustment.value().clamp(0.0, upper - page);
            adjustment.configure(value, 0.0, upper, step, page * 0.9, page);
        }
    }

    /// The row and column under a point, the nearest if it is over a heading.
    fn cell_at(&self, x: f64, y: f64) -> Option<(usize, usize)> {
        let imp = self.imp();
        let (rows, columns) = self.size();
        if rows == 0 || columns == 0 {
            return None;
        }
        let row = (y - imp.row_height.get() + imp.down.value()) / imp.row_height.get();
        let across = x - imp.gutter.get() + imp.across.value();
        let column = imp.edges.borrow().partition_point(|&e| e <= across);
        Some((
            (row.max(0.0) as usize).min(rows - 1),
            column.saturating_sub(1).min(columns - 1),
        ))
    }

    /// Scrolls so that a cell is in sight.
    fn reveal(&self, (row, column): (usize, usize)) {
        let imp = self.imp();
        let height = imp.row_height.get();
        let top = row as f64 * height;
        imp.down.clamp_page(top, top + height);
        let edges = imp.edges.borrow();
        if let (Some(&from), Some(&to)) = (edges.get(column), edges.get(column + 1)) {
            imp.across.clamp_page(from, to);
        }
    }

    /// Moves the picked cell, or stretches the picking to it.
    pub fn move_by(&self, rows: isize, columns: isize, stretch: bool) {
        let (all_rows, all_columns) = self.size();
        if all_rows == 0 || all_columns == 0 {
            return;
        }
        let imp = self.imp();
        let step = |at: usize, by: isize, all: usize| at.saturating_add_signed(by).min(all - 1);
        let next = match imp.picked.get() {
            None => Picked {
                from: (0, 0),
                to: (0, 0),
            },
            Some(picked) => {
                let to = (
                    step(picked.to.0, rows, all_rows),
                    step(picked.to.1, columns, all_columns),
                );
                Picked {
                    from: if stretch { picked.from } else { to },
                    to,
                }
            }
        };
        imp.picked.set(Some(next));
        self.reveal(next.to);
        self.queue_draw();
        self.told();
    }

    fn pick_all(&self) {
        let (rows, columns) = self.size();
        if rows > 0 && columns > 0 {
            self.imp().picked.set(Some(Picked {
                from: (0, 0),
                to: (rows - 1, columns - 1),
            }));
            self.queue_draw();
        }
    }

    pub fn unpick(&self) {
        self.imp().picked.set(None);
        self.queue_draw();
    }

    /// By a few rows, or by nearly a windowful.
    pub fn scroll(&self, way: f64, page: bool) {
        let down = &self.imp().down;
        let by = if page {
            down.page_size() * 0.9
        } else {
            self.imp().row_height.get() * 3.0
        };
        down.set_value(down.value() + way * by);
    }

    pub fn scroll_to(&self, end: bool) {
        let down = &self.imp().down;
        down.set_value(if end { down.upper() } else { 0.0 });
    }

    pub fn has_picked(&self) -> bool {
        self.imp().picked.get().is_some()
    }

    /// The picked cells with tabs between, as other spreadsheets take them.
    pub fn copy(&self) {
        let imp = self.imp();
        let (Some(picked), Some(table)) = (imp.picked.get(), imp.table.borrow().clone()) else {
            return;
        };
        let Some(sheet) = table.sheets.get(imp.sheet.get()) else {
            return;
        };
        let (first, last) = picked.rows();
        let (left, right) = picked.columns();
        let mut out = String::new();
        for row in sheet.rows.iter().take(last + 1).skip(first) {
            for column in left..=right {
                if column > left {
                    out.push('\t');
                }
                out.push_str(row.get(column).map_or("", |v| &v.text));
            }
            if first != last {
                out.push('\n');
            }
        }
        self.clipboard().set_text(&out);
    }

    fn draw(&self, snapshot: &gtk::Snapshot) {
        let imp = self.imp();
        let Some(table) = imp.table.borrow().clone() else {
            return;
        };
        let Some(sheet) = table.sheets.get(imp.sheet.get()) else {
            return;
        };
        let (width, height) = (f64::from(self.width()), f64::from(self.height()));
        let (row, gutter) = (imp.row_height.get(), imp.gutter.get());
        let (across, down) = (imp.across.value().round(), imp.down.value().round());
        let edges = imp.edges.borrow();
        let ink = self.color();
        let faded = |alpha: f32| gdk::RGBA::new(ink.red(), ink.green(), ink.blue(), alpha);
        let picked = imp.picked.get();
        let fill = |colour: &gdk::RGBA, x: f64, y: f64, w: f64, h: f64| {
            snapshot.append_color(
                colour,
                &graphene::Rect::new(x as f32, y as f32, w as f32, h as f32),
            );
        };
        let layout = self.create_pango_layout(None);
        layout.set_ellipsize(pango::EllipsizeMode::End);
        layout.set_single_paragraph_mode(true);
        // Words in a box, against its left edge, its right or its middle.
        let write = |text: &str, x: f64, y: f64, w: f64, side: pango::Alignment, c: &gdk::RGBA| {
            layout.set_text(text);
            layout.set_width(((w - 2.0 * PAD).max(1.0) * f64::from(pango::SCALE)) as i32);
            layout.set_alignment(side);
            snapshot.save();
            snapshot.translate(&graphene::Point::new((x + PAD) as f32, (y + 4.0) as f32));
            snapshot.append_layout(&layout, c);
            snapshot.restore();
        };

        let first_row = (down / row) as usize;
        let last_row = (((down + height) / row) as usize + 1).min(self.size().0);
        let first_column = edges.partition_point(|&e| e <= across).saturating_sub(1);
        let columns = self.size().1;
        let changed = imp.changed.borrow();

        // The cells.
        snapshot.push_clip(&graphene::Rect::new(
            gutter as f32,
            row as f32,
            (width - gutter).max(0.0) as f32,
            (height - row).max(0.0) as f32,
        ));
        let line = faded(0.14);
        for r in first_row..last_row {
            let y = row + r as f64 * row - down;
            for c in first_column..columns {
                let x = gutter + edges[c] - across;
                if x >= width {
                    break;
                }
                let w = edges[c + 1] - edges[c];
                if picked.is_some_and(|p| {
                    (p.rows().0..=p.rows().1).contains(&r)
                        && (p.columns().0..=p.columns().1).contains(&c)
                }) {
                    fill(&gdk::RGBA::new(0.21, 0.52, 0.89, 0.28), x, y, w, row);
                }
                let held = sheet.rows.get(r).and_then(|cells| cells.get(c));
                let shown = changed
                    .get(&(imp.sheet.get(), r, c))
                    .map(|v| (v.0.as_str(), v.1))
                    .or_else(|| held.map(|v| (v.text.as_str(), v.number)));
                if let Some((text, number)) = shown.filter(|v| !v.0.is_empty()) {
                    let side = if number {
                        pango::Alignment::Right
                    } else {
                        pango::Alignment::Left
                    };
                    write(text, x, y, w, side, &ink);
                }
                fill(&line, x + w - 1.0, y, 1.0, row);
            }
            let end = edges.last().copied().unwrap_or(0.0) - across;
            fill(&line, gutter, y + row - 1.0, end.min(width), 1.0);
        }
        snapshot.pop();

        // The headings, which stay put.
        let head = faded(0.07);
        let dim = faded(0.62);
        fill(&head, 0.0, 0.0, width, row);
        fill(&head, 0.0, row, gutter, height - row);
        snapshot.push_clip(&graphene::Rect::new(
            gutter as f32,
            0.0,
            (width - gutter).max(0.0) as f32,
            row as f32,
        ));
        for c in first_column..columns {
            let x = gutter + edges[c] - across;
            if x >= width {
                break;
            }
            let w = edges[c + 1] - edges[c];
            write(&column_name(c), x, 0.0, w, pango::Alignment::Center, &dim);
            fill(&line, x + w - 1.0, 0.0, 1.0, row);
        }
        snapshot.pop();
        snapshot.push_clip(&graphene::Rect::new(
            0.0,
            row as f32,
            gutter as f32,
            (height - row).max(0.0) as f32,
        ));
        for r in first_row..last_row {
            let y = row + r as f64 * row - down;
            let number = (r + 1).to_string();
            write(&number, 0.0, y, gutter, pango::Alignment::Right, &dim);
            fill(&line, 0.0, y + row - 1.0, gutter, 1.0);
        }
        snapshot.pop();
        fill(&faded(0.25), 0.0, row - 1.0, width, 1.0);
        fill(&faded(0.25), gutter - 1.0, 0.0, 1.0, height);
    }

    fn add_input(&self) {
        let imp = self.imp();
        for adjustment in [&imp.across, &imp.down] {
            let cells = self.downgrade();
            adjustment.connect_value_changed(move |_| {
                if let Some(c) = cells.upgrade() {
                    c.queue_draw();
                }
            });
        }

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        let cells = self.downgrade();
        scroll.connect_scroll(move |scroll, dx, dy| {
            let Some(c) = cells.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let imp = c.imp();
            // A wheel turns in notches, a touch pad moves in points.
            let by = if scroll.unit() == gdk::ScrollUnit::Wheel {
                imp.row_height.get() * 3.0
            } else {
                1.0
            };
            let shift = scroll
                .current_event_state()
                .contains(gdk::ModifierType::SHIFT_MASK);
            let (dx, dy) = if shift && dx == 0.0 {
                (dy, 0.0)
            } else {
                (dx, dy)
            };
            imp.across.set_value(imp.across.value() + dx * by);
            imp.down.set_value(imp.down.value() + dy * by);
            glib::Propagation::Stop
        });
        self.add_controller(scroll);

        let drag = gtk::GestureDrag::new();
        let cells = self.downgrade();
        drag.connect_drag_begin(move |drag, x, y| {
            let Some(c) = cells.upgrade() else {
                return;
            };
            c.grab_focus();
            if let Some(to) = c.cell_at(x, y) {
                let stretch = drag
                    .current_event_state()
                    .contains(gdk::ModifierType::SHIFT_MASK);
                let from = c.imp().picked.get().filter(|_| stretch).map(|p| p.from);
                c.imp().picked.set(Some(Picked {
                    from: from.unwrap_or(to),
                    to,
                }));
                c.queue_draw();
                c.told();
            }
        });
        let cells = self.downgrade();
        drag.connect_drag_update(move |drag, dx, dy| {
            let (Some(c), Some((x, y))) = (cells.upgrade(), drag.start_point()) else {
                return;
            };
            if let (Some(to), Some(picked)) = (c.cell_at(x + dx, y + dy), c.imp().picked.get()) {
                c.imp().picked.set(Some(Picked { to, ..picked }));
                c.reveal(to);
                c.queue_draw();
            }
        });
        self.add_controller(drag);
    }
}

/// The grid with its scroll bars, sheet tabs and any notice.
pub struct Grid {
    pub root: gtk::Box,
    pub cells: Cells,
    tabs: gtk::Box,
    notice: gtk::Label,
}

impl Grid {
    pub fn new() -> Grid {
        let cells = Cells::new();
        let table = gtk::Grid::new();
        table.attach(&cells, 0, 0, 1, 1);
        let across = gtk::Scrollbar::new(gtk::Orientation::Horizontal, Some(&cells.imp().across));
        let down = gtk::Scrollbar::new(gtk::Orientation::Vertical, Some(&cells.imp().down));
        table.attach(&down, 1, 0, 1, 1);
        table.attach(&across, 0, 1, 1, 1);
        // Only while there is somewhere to go.
        for (bar, adjustment) in [(&across, &cells.imp().across), (&down, &cells.imp().down)] {
            let bar = bar.downgrade();
            adjustment.connect_changed(move |a| {
                if let Some(bar) = bar.upgrade() {
                    bar.set_visible(a.upper() > a.page_size() + 0.5);
                }
            });
        }
        let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        tabs.add_css_class("linked");
        let strip = gtk::ScrolledWindow::new();
        strip.set_policy(gtk::PolicyType::External, gtk::PolicyType::Never);
        strip.set_child(Some(&tabs));
        strip.set_hexpand(true);
        let notice = gtk::Label::new(None);
        notice.add_css_class("dim-label");
        let foot = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        foot.set_margin_start(8);
        foot.set_margin_end(8);
        foot.set_margin_top(4);
        foot.set_margin_bottom(4);
        foot.append(&strip);
        foot.append(&notice);
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&table);
        root.append(&foot);
        Grid {
            root,
            cells,
            tabs,
            notice,
        }
    }

    pub fn show(&self, table: Rc<Table>) {
        self.show_at(table, 0);
    }

    pub fn show_at(&self, table: Rc<Table>, at: usize) {
        while let Some(tab) = self.tabs.first_child() {
            self.tabs.remove(&tab);
        }
        self.cells.imp().table.replace(Some(table.clone()));
        self.cells.imp().changed.borrow_mut().clear();
        let named = table.sheets.len() > 1;
        let mut group: Option<gtk::ToggleButton> = None;
        for (i, sheet) in table.sheets.iter().enumerate().filter(|_| named) {
            let tab = gtk::ToggleButton::with_label(&sheet.name);
            tab.set_group(group.as_ref());
            tab.set_active(i == at);
            group.get_or_insert_with(|| tab.clone());
            let (cells, notice) = (self.cells.clone(), self.notice.clone());
            let all = table.clone();
            tab.connect_toggled(move |tab| {
                if tab.is_active() {
                    cells.show_sheet(i);
                    say(&notice, &all, i);
                    cells.grab_focus();
                    cells.told();
                }
            });
            self.tabs.append(&tab);
        }
        self.cells.show_sheet(at);
        say(&self.notice, &table, at);
        if let Some(foot) = self.notice.parent() {
            foot.set_visible(named || self.notice.is_visible());
        }
    }

    /// Lets go of the last file's cells.
    pub fn clear(&self) {
        self.cells.imp().table.take();
        self.cells.imp().picked.set(None);
        self.cells.imp().changed.borrow_mut().clear();
    }

    pub fn select_all(&self) {
        self.cells.pick_all();
    }
}

fn say(notice: &gtk::Label, table: &Table, sheet: usize) {
    let sheet = &table.sheets[sheet];
    let text = if sheet.cut {
        "Only the start of this sheet is shown"
    } else if sheet.rows.is_empty() {
        "This sheet is empty"
    } else {
        ""
    };
    notice.set_text(text);
    notice.set_visible(!text.is_empty());
    if let Some(foot) = notice.parent() {
        foot.set_visible(table.sheets.len() > 1 || !text.is_empty());
    }
}
