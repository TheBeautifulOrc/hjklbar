//! One bar per monitor, including keyboard navigation.
use crate::ctx::{Ctx, Topic};
use crate::panels::{self, Kind};
use crate::widgets::{SEARCHES, USES_ARROWS, bytes, hbox, label};
use gtk4::{gdk, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

struct Item {
    kind: Kind,
    pill: gtk4::Box,
}

pub struct Bar {
    pub monitor: gdk::Monitor,
    window: gtk4::ApplicationWindow,
    /// Invisible area below the bar: clicking it leaves the bar
    scrim: gtk4::ApplicationWindow,
    ctx: Rc<Ctx>,
    items: Vec<Item>,
    current: Cell<usize>,
    active: Cell<bool>,
    popover: RefCell<Option<gtk4::Popover>>,
}

fn window(app: &gtk4::Application, monitor: &gdk::Monitor, name: &str) -> gtk4::ApplicationWindow {
    let w = gtk4::ApplicationWindow::new(app);
    w.init_layer_shell();
    w.set_namespace(Some(name));
    w.set_layer(Layer::Top);
    w.set_monitor(Some(monitor));
    w.add_css_class(name);
    for e in [Edge::Top, Edge::Left, Edge::Right] {
        w.set_anchor(e, true);
    }
    w
}

fn level(w: &gtk4::Box, v: f64, steps: [f64; 3]) {
    let class = ["", "medium", "heavy", "critical"][steps.iter().filter(|s| v >= **s).count()];
    for c in ["medium", "heavy", "critical"] {
        if c == class { w.add_css_class(c) } else { w.remove_css_class(c) }
    }
}

impl Bar {
    pub fn new(app: &gtk4::Application, ctx: &Rc<Ctx>, monitor: &gdk::Monitor) -> Rc<Self> {
        let win = window(app, monitor, "hjklbar");
        win.auto_exclusive_zone_enable();
        let scrim = window(app, monitor, "hjklbar-scrim");
        scrim.set_anchor(Edge::Bottom, true);

        let (left, right) = (hbox(5), hbox(5));
        right.set_halign(gtk4::Align::End);
        let root = gtk4::CenterBox::new();
        root.add_css_class("bar");
        root.set_start_widget(Some(&left));
        root.set_end_widget(Some(&right));
        win.set_child(Some(&root));

        let items: Vec<Item> = Kind::ALL
            .iter()
            .map(|(kind, name)| {
                let pill = hbox(0);
                pill.add_css_class("pill");
                pill.set_widget_name(name);
                pill.set_hexpand(false); // otherwise an open panel stretches its pill
                if *kind == Kind::Workspaces {
                    left.append(&pill)
                } else {
                    right.append(&pill)
                }
                Item { kind: *kind, pill }
            })
            .collect();
        for i in &items {
            fill(ctx, i.kind, &i.pill, monitor);
        }

        let bar = Rc::new(Bar {
            monitor: monitor.clone(),
            window: win,
            scrim,
            ctx: ctx.clone(),
            current: Cell::new(items.iter().position(|i| i.kind == Kind::Clock).unwrap_or(0)),
            items,
            active: Cell::new(false),
            popover: Default::default(),
        });

        for (i, item) in bar.items.iter().enumerate() {
            let click = gtk4::GestureClick::new();
            let b = Rc::downgrade(&bar);
            click.connect_released(move |_, _, _, _| {
                let Some(b) = b.upgrade() else { return };
                if b.popover.borrow().is_some() && b.current.get() == i {
                    b.leave();
                } else {
                    b.enter();
                    b.select(i);
                    b.open();
                }
            });
            // The workspace buttons handle their own clicks
            if item.kind != Kind::Workspaces {
                item.pill.add_controller(click);
            }
            if matches!(item.kind, Kind::Volume | Kind::Brightness) {
                let (scroll, c, kind) = (
                    gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::VERTICAL),
                    ctx.clone(),
                    item.kind,
                );
                scroll.connect_scroll(move |_, _, dy| {
                    let by = -dy.clamp(-1.0, 1.0) * 5.0;
                    if kind == Kind::Volume {
                        let v = c.audio.borrow().sink().map(|s| s.volume as f64);
                        if let Some(v) = v {
                            c.mixer.volume(true, (v + by).clamp(0.0, 100.0) as u32);
                        }
                    } else {
                        let v = c.sys.borrow().backlight.as_ref().map(|b| b.percent());
                        if let Some(v) = v {
                            c.set_brightness(v + by);
                        }
                    }
                    glib::Propagation::Stop
                });
                item.pill.add_controller(scroll);
            }
        }

        // While any bar is active, every screen catches clicks: a click leaves the bar and focuses the window under it.
        // The click itself can't go through, because the active bar holds the keyboard exclusively.
        let away = gtk4::GestureClick::new();
        away.set_button(0);
        let b = Rc::downgrade(&bar);
        away.connect_pressed(move |_, _, x, y| {
            let Some(b) = b.upgrade() else { return };
            b.ctx.bar_active.set(false);
            b.ctx.notify(Topic::Bars);
            let at = b.monitor.geometry();
            if let Some(w) = crate::hypr::window_at(at.x() as f64 + x, at.y() as f64 + y) {
                crate::hypr::focus_window(&w);
            }
        });
        bar.scrim.add_controller(away);
        let b = Rc::downgrade(&bar);
        ctx.on(Topic::Bars, &bar.window, move || {
            let Some(b) = b.upgrade() else { return };
            let any = b.ctx.bar_active.get();
            if b.active.get() && !any {
                b.leave();
            }
            b.scrim.set_visible(any);
        });

        bar.window.add_controller(bar.keys());
        bar.window.present();
        bar
    }

    /// Keys inside a popover don't pass through the window, so both get one of these.
    fn keys(self: &Rc<Self>) -> gtk4::EventControllerKey {
        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let b = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, k, _, m| match b.upgrade() {
            Some(b) if b.key(k, m) => glib::Propagation::Stop,
            _ => glib::Propagation::Proceed,
        });
        keys
    }

    pub fn is_active(&self) -> bool {
        self.active.get()
    }
    pub fn enter(self: &Rc<Self>) {
        if self.active.replace(true) {
            return;
        }
        self.window.set_keyboard_mode(KeyboardMode::Exclusive);
        self.ctx.bar_active.set(true);
        self.ctx.notify(Topic::Bars);
        if !self.items[self.current.get()].pill.is_visible() {
            self.step(1);
        }
        self.mark();
    }
    pub fn leave(&self) {
        self.close();
        let was = self.active.replace(false);
        self.window.set_keyboard_mode(KeyboardMode::None);
        self.mark();
        if was {
            self.ctx.bar_active.set(false);
            self.ctx.notify(Topic::Bars);
        }
    }
    pub fn open_kind(self: &Rc<Self>, kind: Kind) {
        if let Some(i) = self.items.iter().position(|i| i.kind == kind && i.pill.is_visible()) {
            self.enter();
            self.select(i);
            self.open();
        }
    }
    pub fn destroy(&self) {
        self.close();
        self.scrim.destroy();
        self.window.destroy();
    }

    fn mark(&self) {
        let open = self.popover.borrow().is_some();
        for (i, item) in self.items.iter().enumerate() {
            let here = self.active.get() && i == self.current.get();
            for (class, on) in [("selected", here && !open), ("open", here && open)] {
                if on { item.pill.add_css_class(class) } else { item.pill.remove_css_class(class) }
            }
        }
    }
    fn select(&self, i: usize) {
        if self.popover.borrow().is_some() {
            self.close();
        }
        self.current.set(i);
        self.mark();
    }
    /// Next visible item in the given direction, wrapping around.
    fn step(self: &Rc<Self>, by: isize) {
        let n = self.items.len() as isize;
        let mut i = self.current.get() as isize;
        for _ in 0..n {
            i = (i + by).rem_euclid(n);
            if self.items[i as usize].pill.is_visible() {
                break;
            }
        }
        let reopen = self.popover.borrow().is_some();
        self.select(i as usize);
        if reopen {
            self.open();
        }
    }
    fn open(self: &Rc<Self>) {
        self.close();
        let item = &self.items[self.current.get()];
        self.ctx.set_detail(item.kind.detail());
        let pop =
            gtk4::Popover::builder().autohide(false).has_arrow(false).position(gtk4::PositionType::Bottom).build();
        pop.set_offset(0, 6);
        let panel = panels::build(&self.ctx, item.kind);
        pop.set_child(Some(&panel));
        pop.add_controller(self.keys());
        pop.set_parent(&item.pill);
        pop.popup();
        panel.child_focus(gtk4::DirectionType::TabForward);
        *self.popover.borrow_mut() = Some(pop);
        self.mark();
    }
    fn close(&self) {
        let pop = self.popover.borrow_mut().take();
        if let Some(p) = pop {
            gtk4::prelude::GtkWindowExt::set_focus(&self.window, gtk4::Widget::NONE);
            p.popdown();
            p.set_child(gtk4::Widget::NONE);
            p.unparent();
        }
        self.ctx.set_detail(false);
        self.mark();
    }

    /// Returns true if the key was used.
    fn key(self: &Rc<Self>, k: gdk::Key, m: gdk::ModifierType) -> bool {
        use gdk::Key;
        if !self.active.get()
            || m.intersects(
                gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK,
            )
        {
            return false;
        }
        let panel = self.popover.borrow().as_ref().and_then(|p| p.child());
        let Some(panel) = panel else {
            match k {
                Key::Left | Key::h | Key::ISO_Left_Tab => self.step(-1),
                Key::Right | Key::l | Key::Tab => self.step(1),
                Key::Down | Key::j | Key::Return | Key::KP_Enter | Key::space => self.open(),
                Key::Escape | Key::q => self.leave(),
                k => match k.to_unicode().and_then(|c| c.to_digit(10)) {
                    Some(d) => {
                        let id = crate::hypr::target(
                            &self.ctx.hypr.borrow(),
                            &self.monitor.connector().unwrap_or_default(),
                            if d == 0 { 10 } else { d as i64 },
                        );
                        crate::hypr::focus_workspace(id);
                        self.leave();
                    }
                    None => return false,
                },
            }
            return true;
        };
        let focus = gtk4::prelude::GtkWindowExt::focus(&self.window);
        let mut field: Option<gtk4::Editable> = None;
        let mut arrows = false;
        let mut w = focus.clone();
        while let Some(x) = w {
            if field.is_none() && (x.is::<gtk4::Entry>() || x.is::<gtk4::PasswordEntry>()) {
                field = x.downcast_ref::<gtk4::Editable>().cloned();
            }
            arrows |= x.has_css_class(USES_ARROWS);
            w = x.parent();
        }
        // Type-in fields work like vim (widgets::vim_entry): `i` starts typing, Esc and Enter stop
        if let Some(f) = &field {
            match (f.is_editable(), k) {
                (true, Key::Escape) => {
                    f.set_editable(false);
                    return true;
                }
                (false, Key::i) => {
                    f.set_editable(true);
                    return true;
                }
                // Through the list below a search field
                (true, Key::Up | Key::Down) if f.has_css_class(SEARCHES) => return false,
                _ => {}
            }
        }
        let typing = field.as_ref().is_some_and(|f| f.is_editable());
        let calendar = focus.as_ref().is_some_and(|f| f.is::<gtk4::Calendar>());
        if let Some(s) = focus.as_ref().and_then(|f| f.downcast_ref::<gtk4::Switch>()) {
            // GTK doesn't bind these for switches inside a popover
            if matches!(k, Key::Return | Key::KP_Enter | Key::space) {
                s.set_active(!s.is_active());
                return true;
            }
        }
        // GTK only knows the arrow keys for sliders and the calendar
        if let Some(s) = focus.as_ref().and_then(|f| f.downcast_ref::<gtk4::Scale>()) {
            let to = match k {
                Key::h => Some(gtk4::ScrollType::StepLeft),
                Key::l => Some(gtk4::ScrollType::StepRight),
                _ => None,
            };
            if let Some(to) = to {
                s.emit_by_name::<()>("move-slider", &[&to]);
                return true;
            }
        }
        if let Some(c) = focus.as_ref().and_then(|f| f.downcast_ref::<gtk4::Calendar>()) {
            let days = match k {
                Key::h => -1,
                Key::l => 1,
                Key::k => -7,
                Key::j => 7,
                _ => 0,
            };
            if days != 0 {
                if let Ok(d) = c.date().add_days(days) {
                    c.select_day(&d);
                }
                return true;
            }
        }
        match k {
            Key::Escape => self.close(),
            Key::Up | Key::k if !calendar && !(typing && k == Key::k) => {
                if !panel.child_focus(gtk4::DirectionType::TabBackward) {
                    self.close(); // above the first control is the bar itself
                }
            }
            Key::Down | Key::j if !calendar && !(typing && k == Key::j) => {
                panel.child_focus(gtk4::DirectionType::TabForward);
            }
            Key::Left | Key::h if !typing && !arrows => self.step(-1),
            Key::Right | Key::l if !typing && !arrows => self.step(1),
            Key::Tab if !typing => self.step(1),
            Key::ISO_Left_Tab if !typing => self.step(-1),
            _ => return false,
        }
        true
    }
}

fn battery_icon(percent: u32, charging: bool) -> &'static str {
    if charging {
        return "\u{f0084}";
    }
    [
        "\u{f008e}",
        "\u{f007a}",
        "\u{f007b}",
        "\u{f007c}",
        "\u{f007d}",
        "\u{f007e}",
        "\u{f007f}",
        "\u{f0080}",
        "\u{f0081}",
        "\u{f0082}",
        "\u{f0079}",
    ][(percent.min(100) / 10) as usize]
}

/// Keeps a pill's text current.
fn fill(ctx: &Rc<Ctx>, kind: Kind, pill: &gtk4::Box, monitor: &gdk::Monitor) {
    let c = ctx.clone();
    if kind == Kind::Workspaces {
        pill.add_css_class("workspaces");
        let (w, m) = (pill.downgrade(), monitor.clone());
        ctx.on(Topic::Hypr, pill, move || {
            let Some(pill) = w.upgrade() else { return };
            // The panel's popover is also a child, so only replace our labels
            let mut child = pill.first_child();
            while let Some(x) = child {
                child = x.next_sibling();
                if x.is::<gtk4::Label>() {
                    pill.remove(&x);
                }
            }
            let st = c.hypr.borrow();
            let name = m.connector().unwrap_or_default();
            let here = st.monitors.iter().find(|x| x.name == name);
            pill.set_visible(!st.workspaces.is_empty());
            // Workspaces of another block (a screen that was unplugged) keep their full name
            let block = here.map(|h| crate::hypr::base(h.active));
            for ws in st.workspaces.iter().filter(|x| here.is_none() || x.monitor == name) {
                let text = if block.is_none_or(|b| crate::hypr::base(ws.id) == b) {
                    crate::hypr::short(ws)
                } else {
                    ws.name.clone()
                };
                let l = label(&text, "workspace");
                if here.map_or_else(|| st.monitors.iter().any(|m| m.active == ws.id), |h| h.active == ws.id) {
                    l.add_css_class("active");
                }
                let (click, id) = (gtk4::GestureClick::new(), ws.id);
                click.connect_released(move |_, _, _, _| crate::hypr::focus_workspace(id));
                l.add_controller(click);
                pill.append(&l);
            }
        });
        return;
    }
    let l = label("", "");
    l.set_ellipsize(gtk4::pango::EllipsizeMode::None);
    // Centered, so that a pill with just an icon is a circle (min-width in style.css)
    l.set_xalign(0.5);
    l.set_hexpand(true);
    pill.append(&l);
    let w = pill.downgrade();
    let set = move |text: Option<String>| {
        if let Some(p) = w.upgrade() {
            if p.is_visible() != text.is_some() {
                p.set_visible(text.is_some());
            }
            if let Some(t) = text
                && l.label() != t
            {
                l.set_label(&t);
            }
        }
    };
    let p = pill.downgrade();
    let warn = move |v: f64, steps| {
        if let Some(p) = p.upgrade() {
            level(&p, v, steps)
        }
    };
    let topic = match kind {
        Kind::Volume => Topic::Audio,
        Kind::Bluetooth => Topic::Bt,
        Kind::Network => Topic::Net,
        Kind::Display | Kind::Power => Topic::Display,
        _ => Topic::Sys,
    };
    let update = move || match kind {
        Kind::Cpu => {
            let s = c.sys.borrow();
            warn(s.cpu, [50.0, 75.0, 90.0]);
            set(Some(match s.temp {
                Some(t) => format!("\u{f4bc} {:.0}% | {t:.0}°C", s.cpu),
                None => format!("\u{f4bc} {:.0}%", s.cpu),
            }))
        }
        Kind::Memory => {
            let m = &c.sys.borrow().mem;
            warn(m.used() as f64 * 100.0 / m.total.max(1) as f64, [70.0, 85.0, 95.0]);
            set(Some(format!("\u{efc5} {:.1}/{}", m.used() as f64 / 1073741824.0, bytes(m.total as f64))))
        }
        Kind::Gpu => {
            let s = c.sys.borrow();
            // On machines with two cards show the busier one
            let best =
                s.gpus.iter().filter_map(|g| g.util).fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b))));
            set((!s.gpus.is_empty()).then(|| match best {
                Some(u) => format!("\u{f08ae} {u:.0}%"),
                None => "\u{f08ae}".into(),
            }))
        }
        Kind::Battery => {
            let s = c.sys.borrow();
            let b = s.battery.as_ref();
            warn(b.filter(|b| b.status == "Discharging").map_or(0.0, |b| 100.0 - b.percent as f64), [80.0, 88.0, 94.0]);
            set(b.map(|b| format!("{} {}%", battery_icon(b.percent, b.status == "Charging"), b.percent)))
        }
        Kind::Brightness => set(c.sys.borrow().backlight.as_ref().map(|b| format!("\u{f00df} {:.0}%", b.percent()))),
        Kind::Volume => set(c.audio.borrow().sink().map(|s| {
            if s.muted {
                "\u{f075f} muted".into()
            } else {
                format!("{} {}%", ["\u{f057f}", "\u{f0580}", "\u{f057e}"][(s.volume as usize / 34).min(2)], s.volume)
            }
        })),
        Kind::Bluetooth => {
            let b = c.bt.borrow();
            set(b.adapter.as_ref().map(|_| match b.devices.iter().find(|d| d.connected) {
                _ if !b.powered => "\u{f00b2} off".into(),
                Some(d) => format!("\u{f00b1} {}", d.name),
                None => "\u{f00af} on".into(),
            }))
        }
        Kind::Network => {
            let n = c.net.borrow();
            set(n.available.then(|| match &n.ssid {
                _ if n.online && n.wired => format!("\u{f0200} {}", n.interface),
                Some(s) if n.online => {
                    format!("{} {s}", panels::wifi_icon(n.aps.iter().find(|a| a.active).map_or(100, |a| a.strength)))
                }
                _ => "\u{f05aa} offline".into(),
            }))
        }
        Kind::Display => set(Some("\u{f0379}".into())),
        // Only with a settings program (settings.rs)
        Kind::Settings => set(crate::settings::program().map(|_| "\u{f0493}".into())),
        Kind::Power => set(Some("\u{f0425}".into())),
        Kind::Clock => {
            set(glib::DateTime::now_local().and_then(|n| n.format("%a. %d.%m.%Y - %T")).ok().map(Into::into))
        }
        Kind::Workspaces => {}
    };
    if kind == Kind::Clock {
        // Tick right after each full second instead of drifting
        update();
        let w = pill.downgrade();
        glib::spawn_future_local(async move {
            loop {
                let us = glib::DateTime::now_local().map_or(0, |n| n.microsecond()) as u64;
                glib::timeout_future(std::time::Duration::from_micros(1_005_000 - us)).await;
                if w.upgrade().is_none() {
                    return;
                }
                update();
            }
        });
    } else {
        ctx.on(topic, pill, update);
    }
}
