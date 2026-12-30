//! Lists of clickable rows, like networks or devices.
use super::{hbox, label, vbox};
use gtk4::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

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
                let target =
                    rows.iter().find(|r| Some(&r.0) == key.as_ref()).or_else(|| rows.get(i.min(rows.len().max(1) - 1)));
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
