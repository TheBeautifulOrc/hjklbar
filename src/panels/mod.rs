//! The drop-down for each bar item. Panels are built when opened and dropped when closed.
mod clock;
mod controls;
mod display;
mod network;
mod power;
mod settings;
mod system;
mod workspaces;

pub use network::wifi_icon;

use crate::ctx::{Ctx, Topic};
use crate::widgets::{label, vbox};
use gtk4::{glib, prelude::*};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Workspaces,
    Cpu,
    Memory,
    Gpu,
    Battery,
    Brightness,
    Volume,
    Bluetooth,
    Network,
    Display,
    Clock,
    Settings,
    Power,
}
impl Kind {
    pub const ALL: [(Kind, &'static str); 13] = [
        (Kind::Workspaces, "workspaces"),
        (Kind::Cpu, "cpu"),
        (Kind::Memory, "memory"),
        (Kind::Gpu, "gpu"),
        (Kind::Battery, "battery"),
        (Kind::Brightness, "brightness"),
        (Kind::Volume, "volume"),
        (Kind::Bluetooth, "bluetooth"),
        (Kind::Network, "network"),
        (Kind::Display, "display"),
        (Kind::Clock, "clock"),
        (Kind::Settings, "settings"),
        (Kind::Power, "power"),
    ];
    pub fn parse(s: &str) -> Option<Kind> {
        Self::ALL.iter().find(|k| k.1 == s).map(|k| k.0)
    }
    /// Needs process lists and other costly readings.
    pub fn detail(self) -> bool {
        matches!(self, Kind::Cpu | Kind::Memory | Kind::Gpu)
    }
}

pub fn build(ctx: &Rc<Ctx>, kind: Kind) -> gtk4::Box {
    let p = vbox(8);
    p.add_css_class("panel");
    match kind {
        Kind::Workspaces => workspaces::workspaces(ctx, &p),
        Kind::Cpu => system::cpu(ctx, &p),
        Kind::Memory => system::memory(ctx, &p),
        Kind::Gpu => system::gpu(ctx, &p),
        Kind::Battery => system::battery(ctx, &p),
        Kind::Brightness => controls::brightness(ctx, &p),
        Kind::Volume => controls::volume(ctx, &p),
        Kind::Bluetooth => network::bluetooth(ctx, &p),
        Kind::Network => network::network(ctx, &p),
        Kind::Display => display::display(ctx, &p),
        Kind::Clock => clock::clock(&p),
        Kind::Settings => settings::settings(ctx, &p),
        Kind::Power => power::power(ctx, &p),
    }
    p
}

/// Runs a service call, showing progress and errors in `note`.
pub(super) fn run<F>(ctx: &Rc<Ctx>, note: &gtk4::Label, busy: &str, f: F)
where
    F: std::future::Future<Output = Result<(), String>> + 'static,
{
    note.set_label(busy);
    note.set_visible(true);
    let (ctx, note) = (ctx.clone(), note.clone());
    glib::spawn_future_local(async move {
        let r = f.await;
        if r.is_err() {
            // Put switches back to the real state
            ctx.notify(Topic::Net);
            ctx.notify(Topic::Bt);
        }
        note.set_visible(r.is_err());
        note.set_label(&r.err().unwrap_or_default());
    });
}
pub(super) fn note(p: &gtk4::Box) -> gtk4::Label {
    let n = label("", "note");
    n.set_wrap(true);
    n.set_ellipsize(gtk4::pango::EllipsizeMode::None);
    n.set_max_width_chars(36);
    n.set_visible(false);
    p.append(&n);
    n
}
