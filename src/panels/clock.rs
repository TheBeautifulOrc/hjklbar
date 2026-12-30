//! Time and calendar.
use crate::widgets::*;
use gtk4::{glib, prelude::*};

pub(super) fn clock(p: &gtk4::Box) {
    let (time, date) = (label("", "big"), label("", "dim"));
    p.append(&time);
    p.append(&date);
    let cal = gtk4::Calendar::new();
    cal.add_css_class(USES_ARROWS);
    cal.set_show_week_numbers(true);
    p.append(&cal);
    let tick = move || {
        if let Ok(now) = glib::DateTime::now_local() {
            time.set_label(&now.format("%T").unwrap_or_default());
            date.set_label(&now.format("%A, %-d %B %Y, week %V").unwrap_or_default());
        }
    };
    tick();
    let w = p.downgrade();
    glib::timeout_add_seconds_local(1, move || {
        if w.upgrade().is_none() {
            return glib::ControlFlow::Break;
        }
        tick();
        glib::ControlFlow::Continue
    });
}
