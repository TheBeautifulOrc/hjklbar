//! Small building blocks shared by the drop-downs.
mod entry;
mod rows;
mod search;
mod stepper;

pub use entry::{ProgramEntry, vim_entry};
pub use rows::{Row, RowList};
pub use search::{Choices, SEARCHES, SearchChoice};
pub use stepper::Stepper;

use gtk4::{Align, Orientation, glib, pango, prelude::*};
use std::cell::RefCell;
use std::rc::Rc;

/// A button that acts only after being held down for `seconds`, with the mouse or with Enter or Space, and shows how
/// far along that is. Letting go early cancels.
pub fn hold_button(text: &str, seconds: f64, done: impl Fn() + 'static) -> gtk4::Button {
    let title = label(text, "");
    title.set_xalign(0.5);
    let progress = gtk4::ProgressBar::new();
    progress.add_css_class("hold");
    // Always takes its space, so that holding doesn't move anything; seen only while held
    progress.set_opacity(0.0);
    let content = vbox(4);
    content.append(&title);
    content.append(&progress);
    let b = gtk4::Button::builder().child(&content).build();
    b.add_css_class("action");
    let timer: Rc<RefCell<Option<glib::SourceId>>> = Default::default();
    let done = Rc::new(done);
    let stop = {
        let (timer, progress) = (timer.clone(), progress.clone());
        move || {
            if let Some(t) = timer.borrow_mut().take() {
                t.remove();
            }
            progress.set_opacity(0.0);
            progress.set_fraction(0.0);
        }
    };
    let start = {
        let stop = stop.clone();
        move || {
            if timer.borrow().is_some() {
                return; // held keys repeat
            }
            progress.set_opacity(1.0);
            let (begun, progress, timer2, stop, done) =
                (std::time::Instant::now(), progress.clone(), timer.clone(), stop.clone(), done.clone());
            let id = glib::timeout_add_local(std::time::Duration::from_millis(16), move || {
                let part = begun.elapsed().as_secs_f64() / seconds;
                progress.set_fraction(part.min(1.0));
                if part < 1.0 {
                    return glib::ControlFlow::Continue;
                }
                timer2.borrow_mut().take();
                stop();
                done();
                glib::ControlFlow::Break
            });
            *timer.borrow_mut() = Some(id);
        }
    };
    let press = gtk4::GestureClick::builder().propagation_phase(gtk4::PropagationPhase::Capture).build();
    let (s, t) = (start.clone(), stop.clone());
    press.connect_pressed(move |_, _, _, _| s());
    press.connect_released(move |_, _, _, _| t());
    let t = stop.clone();
    press.connect_cancel(move |_, _| t());
    b.add_controller(press);
    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let is_press =
        |k: gtk4::gdk::Key| matches!(k, gtk4::gdk::Key::Return | gtk4::gdk::Key::KP_Enter | gtk4::gdk::Key::space);
    keys.connect_key_pressed(move |_, k, _, _| {
        if !is_press(k) {
            return glib::Propagation::Proceed;
        }
        start();
        glib::Propagation::Stop
    });
    keys.connect_key_released(move |_, k, _, _| {
        if is_press(k) {
            stop();
        }
    });
    b.add_controller(keys);
    b
}

/// Scrolls `child` once it is taller than `max_height`, with a thin scrollbar beside it rather than over it
pub fn scroll(child: &impl IsA<gtk4::Widget>, max_height: i32) -> gtk4::ScrolledWindow {
    gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(max_height)
        .overlay_scrolling(false)
        .css_classes(["scroll"])
        .child(child)
        .build()
}

/// A function set once everything it uses exists
pub type Hook = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

/// A `Hook`, and a caller for closures made before the function exists: it does nothing until the hook is set,
/// and holds only a weak reference, so the hook can live in the widgets it updates.
pub fn hook() -> (Hook, impl Fn() + Clone + 'static) {
    let h: Hook = Default::default();
    let weak = Rc::downgrade(&h);
    let call = move || {
        if let Some(f) = weak.upgrade().and_then(|h| h.borrow().clone()) {
            f()
        }
    };
    (h, call)
}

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

pub fn bytes(b: f64) -> String {
    let gib = b / 1073741824.0;
    if gib >= 1.0 { format!("{gib:.1} GiB") } else { format!("{:.0} MiB", b / 1048576.0) }
}
pub fn hours(h: f64) -> String {
    let m = (h * 60.0).round() as u64;
    format!("{}:{:02} h", m / 60, m % 60)
}
