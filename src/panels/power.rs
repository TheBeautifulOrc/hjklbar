//! Sleep, shutdown and what keeps the machine awake.
use super::{note, run};
use crate::ctx::Ctx;
use crate::dbus::{self};
use crate::widgets::*;
use gtk4::{glib, prelude::*};
use std::cell::Cell;
use std::rc::Rc;

pub(super) fn power(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    heading(p, "Power");
    let harmless = |method| matches!(method, "Sleep" | "Hibernate");
    let buttons: Vec<_> = [
        ("Sleep", "Sleep", "Going to sleep…"),
        ("Hibernate", "Hibernate", "Hibernating…"),
        ("Shut down", "PowerOff", "Shutting down…"),
        ("Restart", "Reboot", "Restarting…"),
    ]
    .into_iter()
    .filter(|(_, method, _)| !harmless(method) || ctx.bus.as_ref().is_some_and(|b| dbus::can(b, method)))
    .map(|(name, method, busy)| (button(name), name, method, busy))
    .collect();
    for (b, ..) in &buttons {
        p.append(b);
    }
    let note = note(p);
    sleep_blockers(p);
    for (b, name, method, busy) in buttons {
        // The first press only arms the button; moving away disarms it. Sleeping loses nothing, so it needs no second press.
        let armed = Rc::new(Cell::new(false));
        let a = armed.clone();
        b.connect_has_focus_notify(move |b| {
            if !b.has_focus() && a.replace(false) {
                b.set_label(name);
                b.remove_css_class("armed");
            }
        });
        let (c, note) = (ctx.clone(), note.clone());
        b.connect_clicked(move |b| {
            if !harmless(method) && !armed.replace(true) {
                b.grab_focus();
                b.set_label(&format!("{name}: press again to confirm"));
                b.add_css_class("armed");
                return;
            }
            armed.set(false);
            b.set_label(name);
            b.remove_css_class("armed");
            match c.bus.clone() {
                Some(bus) => run(&c, &note, busy, async move { dbus::power(&bus, method).await }),
                None => {
                    note.set_label("No connection to the system bus");
                    note.set_visible(true);
                }
            }
        });
    }
}

/// What keeps the machine from going to sleep by itself, from the settings program; updated while open
fn sleep_blockers(p: &gtk4::Box) {
    if crate::settings::program().is_none() {
        return;
    }
    heading(p, "Going to sleep by itself");
    let list = vbox(2);
    p.append(&list);
    let w = list.downgrade();
    glib::spawn_future_local(async move {
        loop {
            let reasons =
                crate::settings::run("why", None).await.ok().and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok());
            let Some(list) = w.upgrade() else { return };
            while let Some(c) = list.first_child() {
                list.remove(&c);
            }
            match reasons {
                Some(r) if r.is_empty() => list.append(&label("Nothing holds it up", "dim")),
                Some(r) => {
                    for reason in r {
                        let l = label(&format!("\u{f04b2}  {reason}"), "");
                        l.set_wrap(true);
                        l.set_ellipsize(gtk4::pango::EllipsizeMode::None);
                        l.set_max_width_chars(36);
                        list.append(&l);
                    }
                }
                None => list.append(&label("Unknown", "dim")),
            }
            drop(list);
            glib::timeout_future_seconds(5).await;
        }
    });
}
