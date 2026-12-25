//! Small building blocks shared by the panels.
use gtk4::{Align, Orientation, glib, pango, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Widgets with this class use Left/Right themselves instead of switching panels.
pub const USES_ARROWS: &str = "uses-arrows";

pub fn label(text: &str, class: &str) -> gtk4::Label {
    let l = gtk4::Label::builder().label(text).xalign(0.0).ellipsize(pango::EllipsizeMode::End).build();
    if !class.is_empty() {
        l.add_css_class(class);
    }
    l
}
pub fn vbox(spacing: i32) -> gtk4::Box {
    gtk4::Box::new(Orientation::Vertical, spacing)
}
pub fn hbox(spacing: i32) -> gtk4::Box {
    gtk4::Box::new(Orientation::Horizontal, spacing)
}
pub fn heading(parent: &gtk4::Box, text: &str) -> gtk4::Label {
    let l = label(text, "heading");
    parent.append(&l);
    l
}
/// "Title ........ value"; returns the value label.
pub fn info(parent: &gtk4::Box, title: &str) -> gtk4::Label {
    let row = hbox(12);
    let t = label(title, "dim");
    t.set_hexpand(true);
    let v = label("", "");
    v.set_xalign(1.0);
    row.append(&t);
    row.append(&v);
    parent.append(&row);
    v
}
/// Like `info`, hiding the whole row when there is no value.
pub fn show(l: &gtk4::Label, text: Option<String>) {
    if let Some(row) = l.parent() {
        row.set_visible(text.is_some());
    }
    l.set_label(&text.unwrap_or_default());
}
pub fn button(text: &str) -> gtk4::Button {
    let b = gtk4::Button::with_label(text);
    b.add_css_class("action");
    b
}
/// "Title ........ [switch]"
pub fn switch(parent: &gtk4::Box, title: &str) -> gtk4::Switch {
    let row = hbox(12);
    let t = label(title, "");
    t.set_hexpand(true);
    let s = gtk4::Switch::builder().valign(Align::Center).build();
    row.append(&t);
    row.append(&s);
    parent.append(&row);
    s
}
/// Slider from 0 to 100 with a live value; `changed` only fires for user input.
pub fn slider(parent: &gtk4::Box, icon: &str, changed: impl Fn(f64) + 'static) -> gtk4::Scale {
    let row = hbox(10);
    let i = label(icon, "icon");
    let s = gtk4::Scale::with_range(Orientation::Horizontal, 0.0, 100.0, 5.0);
    s.set_hexpand(true);
    s.add_css_class(USES_ARROWS);
    let v = label("", "");
    v.set_width_chars(5);
    v.set_xalign(1.0);
    let v2 = v.clone();
    s.connect_value_changed(move |s| v2.set_label(&format!("{:.0}%", s.value())));
    s.connect_change_value(move |_, _, x| {
        changed(x.clamp(0.0, 100.0));
        glib::Propagation::Proceed
    });
    row.append(&i);
    row.append(&s);
    row.append(&v);
    parent.append(&row);
    s
}

/// Line graph of percentages; the newest value is on the right.
pub fn graph(parent: &gtk4::Box, data: impl Fn() -> Vec<f64> + 'static) -> gtk4::DrawingArea {
    let a = gtk4::DrawingArea::builder().content_height(64).hexpand(true).build();
    a.add_css_class("graph");
    a.set_draw_func(move |a, cr, w, h| {
        let (w, h) = (w as f64, h as f64);
        let c = a.color();
        let (r, g, b) = (c.red() as f64, c.green() as f64, c.blue() as f64);
        cr.set_line_width(1.0);
        cr.set_source_rgba(r, g, b, 0.12);
        for i in 1..4 {
            let y = (h * i as f64 / 4.0).round() + 0.5;
            cr.move_to(0.0, y);
            cr.line_to(w, y);
        }
        let _ = cr.stroke();
        let v = data();
        if v.len() < 2 {
            return;
        }
        let step = w / (crate::ctx::HISTORY - 1) as f64;
        let x0 = w - step * (v.len() - 1) as f64;
        for (i, p) in v.iter().enumerate() {
            cr.line_to(x0 + step * i as f64, h - 1.0 - p.clamp(0.0, 100.0) / 100.0 * (h - 2.0));
        }
        cr.set_source_rgba(r, g, b, 0.9);
        cr.set_line_width(1.5);
        let _ = cr.stroke_preserve();
        cr.line_to(w, h);
        cr.line_to(x0, h);
        cr.close_path();
        cr.set_source_rgba(r, g, b, 0.18);
        let _ = cr.fill();
    });
    parent.append(&a);
    a
}

/// Fixed-size table of "name ... value" lines, for process lists.
pub fn table(parent: &gtk4::Box, rows: usize) -> impl Fn(&[(String, String)]) + 'static {
    let rows: Vec<(gtk4::Box, gtk4::Label, gtk4::Label)> = (0..rows)
        .map(|_| {
            let row = hbox(12);
            let n = label("", "");
            n.set_hexpand(true);
            let v = label("", "dim");
            v.set_xalign(1.0);
            row.append(&n);
            row.append(&v);
            parent.append(&row);
            (row, n, v)
        })
        .collect();
    move |data| {
        for (i, (row, n, v)) in rows.iter().enumerate() {
            row.set_opacity(if i < data.len() { 1.0 } else { 0.0 });
            if let Some((a, b)) = data.get(i) {
                n.set_label(a);
                v.set_label(b);
            }
        }
    }
}

/// "Title      ‹ value ›": Left/Right or a click on an arrow picks the previous/next
/// option, Enter cycles. It is a button because GTK boxes can't take keyboard focus.
#[derive(Clone)]
pub struct Stepper {
    value: gtk4::Label,
    options: Rc<RefCell<Vec<String>>>,
    index: Rc<Cell<usize>>,
}
impl Stepper {
    pub fn new(parent: &gtk4::Box, title: &str, changed: impl Fn(usize) + 'static) -> Self {
        let row = hbox(6);
        let outer = gtk4::Button::builder().child(&row).build();
        outer.add_css_class("stepper");
        outer.add_css_class(USES_ARROWS);
        let t = label(title, "");
        t.set_hexpand(true);
        let value = label("", "");
        value.set_xalign(0.5);
        value.set_width_chars(16);
        let (prev, next) = (label("‹", "arrow"), label("›", "arrow"));
        for w in [&t, &prev, &value, &next] {
            row.append(w);
        }
        parent.append(&outer);
        let s = Stepper { value, options: Default::default(), index: Default::default() };
        let changed = Rc::new(changed);
        let step = {
            let s = s.clone();
            move |by: isize| {
                let n = s.options.borrow().len();
                let mut i = s.index.get().saturating_add_signed(by);
                if by == 0 && n > 0 {
                    i = (i + 1) % n;
                }
                if i < n && i != s.index.get() {
                    s.index.set(i);
                    s.sync();
                    changed(i);
                }
            }
        };
        for (w, by) in [(&prev, -1), (&next, 1)] {
            let (click, step) = (gtk4::GestureClick::new(), step.clone());
            click.connect_pressed(move |g, _, _, _| {
                g.set_state(gtk4::EventSequenceState::Claimed);
                step(by);
            });
            w.add_controller(click);
        }
        let cycle = step.clone();
        outer.connect_clicked(move |_| cycle(0));
        let keys = gtk4::EventControllerKey::new();
        keys.connect_key_pressed(move |_, k, _, _| {
            use gtk4::gdk::Key;
            match k {
                Key::Left | Key::h => step(-1),
                Key::Right | Key::l => step(1),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        outer.add_controller(keys);
        s
    }
    fn sync(&self) {
        self.value.set_label(self.options.borrow().get(self.index.get()).map_or("", |s| s));
    }
    pub fn set(&self, options: Vec<String>, index: usize) {
        *self.options.borrow_mut() = options;
        self.index.set(index);
        self.sync();
    }
}

#[derive(Clone, PartialEq, Default)]
pub struct Row {
    pub key: String,
    pub icon: String,
    pub title: String,
    pub detail: String,
    pub active: bool,
}

/// Clickable rows that keep keyboard focus on the same entry when the data changes.
pub struct RowList {
    pub root: gtk4::Box,
    rows: RefCell<Vec<(String, gtk4::Button, [gtk4::Label; 3])>>,
    click: Rc<dyn Fn(&str)>,
}
impl RowList {
    pub fn new(click: impl Fn(&str) + 'static) -> Self {
        RowList { root: vbox(2), rows: Default::default(), click: Rc::new(click) }
    }
    pub fn set(&self, data: &[Row]) {
        let same = {
            let r = self.rows.borrow();
            r.len() == data.len() && r.iter().zip(data).all(|(a, b)| a.0 == b.key)
        };
        if !same {
            let old = self.rows.take();
            let focused = old.iter().position(|r| r.1.has_focus());
            let key = focused.map(|i| old[i].0.clone());
            for d in data {
                let b = gtk4::Button::new();
                b.add_css_class("row");
                let line = hbox(10);
                let l = [label("", "icon"), label("", ""), label("", "dim")];
                l[1].set_hexpand(true);
                l[1].set_max_width_chars(28);
                l.iter().for_each(|l| line.append(l));
                b.set_child(Some(&line));
                let (click, k) = (self.click.clone(), d.key.clone());
                b.connect_clicked(move |_| click(&k));
                self.root.append(&b);
                self.rows.borrow_mut().push((d.key.clone(), b, l));
            }
            if let Some(i) = focused {
                let rows = self.rows.borrow();
                let target = rows.iter().find(|r| Some(&r.0) == key.as_ref()).or_else(|| rows.get(i.min(rows.len().max(1) - 1)));
                if let Some(t) = target {
                    t.1.grab_focus();
                }
            }
            old.iter().for_each(|r| self.root.remove(&r.1));
        }
        for ((_, b, l), d) in self.rows.borrow().iter().zip(data) {
            l[0].set_label(&d.icon);
            l[0].set_visible(!d.icon.is_empty());
            l[1].set_label(&d.title);
            l[2].set_label(&d.detail);
            if d.active { b.add_css_class("active") } else { b.remove_css_class("active") }
        }
    }
}

pub fn bytes(b: f64) -> String {
    let gib = b / 1073741824.0;
    if gib >= 1.0 { format!("{gib:.1} GiB") } else { format!("{:.0} MiB", b / 1048576.0) }
}
pub fn hours(h: f64) -> String {
    let m = (h * 60.0).round() as u64;
    format!("{}:{:02} h", m / 60, m % 60)
}
