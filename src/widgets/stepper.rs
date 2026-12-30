//! A choice from a few options, picked with Left/Right.
use super::{USES_ARROWS, hbox, label};
use gtk4::{glib, pango, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// "Title      ‹ value ›": Left/Right or a click on an arrow picks the previous/next
/// option, Enter cycles. It is a button because GTK boxes can't take keyboard focus.
#[derive(Clone)]
pub struct Stepper {
    root: gtk4::Widget,
    title: gtk4::Label,
    value: gtk4::Label,
    arrows: [gtk4::Label; 2],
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
        t.set_ellipsize(pango::EllipsizeMode::None);
        let value = label("", "stepper-value");
        value.set_xalign(0.5);
        value.set_width_chars(16);
        // A choice is never cut off
        value.set_ellipsize(pango::EllipsizeMode::None);
        let (prev, next) = (label("‹", "arrow"), label("›", "arrow"));
        for w in [&t, &prev, &value, &next] {
            row.append(w);
        }
        parent.append(&outer);
        let s = Stepper {
            root: outer.clone().upcast(),
            title: t.clone(),
            value,
            arrows: [prev.clone(), next.clone()],
            options: Default::default(),
            index: Default::default(),
        };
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
        let (i, n) = (self.index.get(), self.options.borrow().len());
        self.value.set_label(self.options.borrow().get(i).map_or("", |s| s));
        // Greyed out where there is nothing more in that direction
        for (arrow, end) in self.arrows.iter().zip([i == 0, i + 1 >= n]) {
            if end { arrow.add_css_class("end") } else { arrow.remove_css_class("end") }
        }
    }
    pub fn root(&self) -> &gtk4::Widget {
        &self.root
    }
    pub fn title(&self) -> &gtk4::Label {
        &self.title
    }
    pub fn index(&self) -> usize {
        self.index.get()
    }
    pub fn set(&self, options: Vec<String>, index: usize) {
        *self.options.borrow_mut() = options;
        self.index.set(index);
        self.sync();
    }
}
