//! The drop-down for each bar item. Panels are built when opened and dropped when closed.
use crate::ctx::{Ctx, Topic};
use crate::dbus::{self, Security};
use crate::hypr;
use crate::widgets::*;
use gtk4::{glib, prelude::*};
use std::cell::{Cell, RefCell};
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
        Kind::Workspaces => workspaces(ctx, &p),
        Kind::Cpu => cpu(ctx, &p),
        Kind::Memory => memory(ctx, &p),
        Kind::Gpu => gpu(ctx, &p),
        Kind::Battery => battery(ctx, &p),
        Kind::Brightness => brightness(ctx, &p),
        Kind::Volume => volume(ctx, &p),
        Kind::Bluetooth => bluetooth(ctx, &p),
        Kind::Network => network(ctx, &p),
        Kind::Display => display(ctx, &p),
        Kind::Clock => clock(&p),
        Kind::Settings => settings(ctx, &p),
        Kind::Power => power(ctx, &p),
    }
    p
}

fn workspaces(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    heading(p, "Workspaces");
    // "d:N" opens digit N on all screens, "ws:N" one named workspace
    let c = ctx.clone();
    let list = RowList::new(move |key| {
        if let Some(d) = key.strip_prefix("d:") {
            hypr::focus_workspace(hypr::target(&c.hypr.borrow(), "", d.parse().unwrap_or(1)));
        } else if let Some(id) = key.strip_prefix("ws:") {
            hypr::focus_workspace(id.parse().unwrap_or(1));
        } else {
            hypr::focus_window(key);
        }
    });
    p.append(&list.root);
    let c = ctx.clone();
    ctx.on(Topic::Hypr, p, move || {
        let clients = hypr::clients();
        let st = c.hypr.borrow();
        let many = st.monitors.len() > 1;
        let mut rows = Vec::new();
        // Numbered workspaces: one row per digit, with the windows of every screen
        let mut digits: Vec<i64> = st.workspaces.iter().filter(|w| w.id >= 1).map(|w| hypr::digit(w.id)).collect();
        digits.sort();
        digits.dedup();
        for d in digits {
            let shown = st.monitors.iter().any(|m| m.focused && m.active >= 1 && hypr::digit(m.active) == d);
            rows.push(Row { key: format!("d:{d}"), title: format!("Workspace {}", d % 10), active: shown, ..Default::default() });
            for w in st.workspaces.iter().filter(|w| w.id >= 1 && hypr::digit(w.id) == d) {
                for cl in clients.iter().filter(|c| c.workspace == w.id) {
                    let title = if cl.title.is_empty() { &cl.class } else { &cl.title };
                    let detail = if many { format!("{} · {}", cl.class, w.monitor) } else { cl.class.clone() };
                    rows.push(Row { key: cl.address.clone(), icon: "\u{f05af}".into(), title: title.clone(), detail, active: false });
                }
            }
        }
        for w in st.workspaces.iter().filter(|w| w.id < 1) {
            let shown = st.monitors.iter().any(|m| m.active == w.id);
            let on = if many { w.monitor.clone() } else { String::new() };
            rows.push(Row { key: format!("ws:{}", w.id), title: format!("Workspace {}", w.name), detail: on, active: shown, ..Default::default() });
            for cl in clients.iter().filter(|c| c.workspace == w.id) {
                let title = if cl.title.is_empty() { &cl.class } else { &cl.title };
                rows.push(Row { key: cl.address.clone(), icon: "\u{f05af}".into(), title: title.clone(), detail: cl.class.clone(), active: false });
            }
        }
        list.set(&rows);
    });
}

fn cpu(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    let big = label("", "big");
    p.append(&big);
    let c = ctx.clone();
    let g = graph(p, move || c.history.borrow().cpu.iter().copied().collect());
    let grid = gtk4::Grid::builder().column_spacing(12).row_spacing(6).column_homogeneous(true).build();
    p.append(&grid);
    let (freq, load, fan) = (info(p, "Average clock"), info(p, "Load (1, 5, 15 min)"), info(p, "Fan"));
    heading(p, "Busiest processes");
    let top = table(p, 6);
    let cores = RefCell::new(Vec::<gtk4::ProgressBar>::new());
    let c = ctx.clone();
    ctx.on(Topic::Sys, p, move || {
        let s = c.sys.borrow();
        big.set_label(&match s.temp {
            Some(t) => format!("{:.0}%   {t:.0}°C", s.cpu),
            None => format!("{:.0}%", s.cpu),
        });
        let mut cores = cores.borrow_mut();
        while cores.len() < s.cores.len() {
            let (i, b) = (cores.len() as i32, gtk4::ProgressBar::new());
            b.set_hexpand(true);
            b.set_valign(gtk4::Align::Center);
            let cell = hbox(8);
            let n = label(&i.to_string(), "dim");
            n.set_width_chars(2);
            cell.append(&n);
            cell.append(&b);
            grid.attach(&cell, i % 2, i / 2, 1, 1);
            cores.push(b);
        }
        for (b, v) in cores.iter().zip(&s.cores) {
            b.set_fraction(v / 100.0);
        }
        show(&freq, (s.freq_mhz > 0.0).then(|| format!("{:.2} GHz", s.freq_mhz / 1000.0)));
        load.set_label(&s.load);
        show(&fan, s.fan.map(|f| format!("{f} RPM")));
        let mut v = s.procs.clone();
        v.retain(|p| p.cpu >= 0.1);
        v.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
        top(&v.iter().take(6).map(|p| (format!("{}  ({})", p.name, p.pid), format!("{:.1}%", p.cpu))).collect::<Vec<_>>());
        g.queue_draw();
    });
}

fn memory(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    let big = label("", "big");
    p.append(&big);
    let c = ctx.clone();
    let g = graph(p, move || c.history.borrow().mem.iter().copied().collect());
    let (avail, cache, swap) = (info(p, "Available"), info(p, "File cache"), info(p, "Swap"));
    heading(p, "Largest processes");
    let top = table(p, 6);
    let c = ctx.clone();
    ctx.on(Topic::Sys, p, move || {
        let s = c.sys.borrow();
        let m = &s.mem;
        big.set_label(&format!("{} of {}", bytes(m.used() as f64), bytes(m.total as f64)));
        avail.set_label(&bytes(m.available as f64));
        cache.set_label(&bytes(m.cached as f64));
        let used = m.swap_total - m.swap_free;
        show(&swap, (m.swap_total > 0).then(|| format!("{} of {}", bytes(used as f64), bytes(m.swap_total as f64))));
        let mut v = s.procs.clone();
        v.sort_by_key(|p| std::cmp::Reverse(p.rss));
        top(&v.iter().take(6).map(|p| (format!("{}  ({})", p.name, p.pid), bytes(p.rss as f64))).collect::<Vec<_>>());
        g.queue_draw();
    });
}

fn gpu(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    let count = ctx.sys.borrow().gpus.len();
    if count == 0 {
        p.append(&label("No graphics card found", "dim"));
    }
    for i in 0..count {
        let name = heading(p, "");
        let big = label("", "big");
        p.append(&big);
        let c = ctx.clone();
        let g = graph(p, move || c.history.borrow().gpu.get(i).map(|q| q.iter().copied().collect()).unwrap_or_default());
        let rows: Vec<_> = ["Clock", "Video memory", "Temperature", "Power", "Fan", "Driver"].map(|t| info(p, t)).into();
        let procs_head = heading(p, "Your apps using it");
        let top = table(p, 4);
        let c = ctx.clone();
        ctx.on(Topic::Sys, p, move || {
            let s = c.sys.borrow();
            let Some(x) = s.gpus.get(i) else { return };
            name.set_label(&x.name);
            big.set_label(&match x.util {
                _ if x.asleep => "Asleep".into(),
                Some(u) => format!("{u:.0}%"),
                None => "No usage data".into(),
            });
            show(&rows[0], x.freq.map(|f| match x.freq_max {
                Some(m) => format!("{f:.0} of {m:.0} MHz"),
                None => format!("{f:.0} MHz"),
            }));
            show(&rows[1], x.vram_used.zip(x.vram_total).map(|(u, t)| format!("{} of {}", bytes(u), bytes(t))));
            show(&rows[2], x.temp.map(|t| format!("{t:.0}°C")));
            show(&rows[3], x.power.map(|w| format!("{w:.0} W")));
            show(&rows[4], x.fan.clone());
            show(&rows[5], Some(x.driver.clone()));
            procs_head.set_visible(!x.procs.is_empty());
            top(&x.procs.iter().take(4).map(|(n, u)| (n.clone(), format!("{u:.1}%"))).collect::<Vec<_>>());
            g.queue_draw();
        });
    }
}

fn battery(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    let big = label("", "big");
    p.append(&big);
    let bar = gtk4::ProgressBar::new();
    p.append(&bar);
    let r: Vec<_> = ["Status", "Time left", "Time until full", "Power", "Battery health", "Charge cycles", "Charge limit"].map(|t| info(p, t)).into();
    let c = ctx.clone();
    ctx.on(Topic::Sys, p, move || {
        let s = c.sys.borrow();
        let Some(b) = &s.battery else {
            big.set_label("No battery");
            return;
        };
        big.set_label(&format!("{}%", b.percent));
        bar.set_fraction(b.percent as f64 / 100.0);
        r[0].set_label(&b.status);
        let time = b.hours_left.map(hours);
        show(&r[1], time.clone().filter(|_| b.status == "Discharging"));
        show(&r[2], time.filter(|_| b.status == "Charging"));
        show(&r[3], (b.watts > 0.05).then(|| format!("{:.1} W", b.watts)));
        show(&r[4], b.health.map(|h| format!("{h:.0}%")));
        show(&r[5], b.cycles.map(|c| c.to_string()));
        show(&r[6], b.limit.filter(|l| *l < 100).map(|l| format!("{l}%")));
    });
}

fn brightness(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    heading(p, "Brightness");
    let c = ctx.clone();
    let s = slider(p, "\u{f00df}", move |v| c.set_brightness(v));
    let c = ctx.clone();
    ctx.on(Topic::Sys, p, move || {
        if let Some(b) = &c.sys.borrow().backlight {
            // Skip rounding noise so the slider doesn't fight the user
            if (s.value() - b.percent()).abs() >= 1.0 {
                s.set_value(b.percent());
            }
        }
    });
}

fn volume(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    for sink in [true, false] {
        let part = vbox(8);
        p.append(&part);
        heading(&part, if sink { "Output" } else { "Microphone" });
        let c = ctx.clone();
        let s = slider(&part, if sink { "\u{f057e}" } else { "\u{f036c}" }, move |v| c.mixer.volume(sink, v.round() as u32));
        let mute = switch(&part, "Muted");
        let c = ctx.clone();
        mute.connect_active_notify(move |m| {
            let now = {
                let a = c.audio.borrow();
                if sink { a.sink() } else { a.source() }.map(|d| d.muted)
            };
            if now.is_some_and(|n| n != m.is_active()) {
                c.mixer.mute(sink, m.is_active());
            }
        });
        let c = ctx.clone();
        let list = RowList::new(move |name| c.mixer.select(sink, name));
        part.append(&list.root);
        let c = ctx.clone();
        let weak = part.downgrade();
        ctx.on(Topic::Audio, p, move || {
            let a = c.audio.borrow().clone();
            let (cur, all) = if sink { (a.sink(), &a.sinks) } else { (a.source(), &a.sources) };
            if let Some(part) = weak.upgrade() {
                part.set_visible(sink || !all.is_empty());
            }
            if let Some(d) = cur {
                if (s.value() - d.volume as f64).abs() >= 1.0 {
                    s.set_value(d.volume as f64);
                }
                mute.set_active(d.muted);
            }
            list.set(&all.iter().map(|d| Row { key: d.name.clone(), title: d.label.clone(), detail: if d.default { "in use".into() } else { String::new() }, active: d.default, ..Default::default() }).collect::<Vec<_>>());
        });
    }
}

/// Runs a service call, showing progress and errors in `note`.
fn run<F>(ctx: &Rc<Ctx>, note: &gtk4::Label, busy: &str, f: F)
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
fn note(p: &gtk4::Box) -> gtk4::Label {
    let n = label("", "note");
    n.set_wrap(true);
    n.set_ellipsize(gtk4::pango::EllipsizeMode::None);
    n.set_max_width_chars(36);
    n.set_visible(false);
    p.append(&n);
    n
}

fn bluetooth(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    let power = switch(p, "Bluetooth");
    let note = note(p);
    let c = ctx.clone();
    let n = note.clone();
    power.connect_active_notify(move |s| {
        let b = c.bt.borrow().clone();
        if let (Some(bus), Some(a), true) = (c.bus.clone(), b.adapter, b.powered != s.is_active()) {
            let on = s.is_active();
            run(&c, &n, if on { "Turning on…" } else { "Turning off…" }, async move { dbus::set_bluetooth(&bus, &a, on).await });
        }
    });
    let head = heading(p, "Paired devices");
    let c = ctx.clone();
    let n = note.clone();
    let list = RowList::new(move |path| {
        let d = c.bt.borrow().devices.iter().find(|d| d.path == path).cloned();
        if let (Some(bus), Some(d)) = (c.bus.clone(), d) {
            let msg = format!("{} {}…", if d.connected { "Disconnecting" } else { "Connecting" }, d.name);
            run(&c, &n, &msg, async move { dbus::toggle_device(&bus, &d).await });
        }
    });
    p.append(&list.root);
    p.append(&label("Pair new devices with bluetui", "dim"));
    let c = ctx.clone();
    ctx.on(Topic::Bt, p, move || {
        let b = c.bt.borrow().clone();
        power.set_sensitive(b.adapter.is_some());
        power.set_active(b.powered);
        head.set_label(match (&b.adapter, b.powered, b.devices.is_empty()) {
            (None, _, _) => "No Bluetooth adapter",
            (_, false, _) => "Bluetooth is off",
            (_, _, true) => "No paired devices",
            _ => "Paired devices",
        });
        let icon = |k: &str| match k {
            k if k.starts_with("audio") => "\u{f02cb}",
            "input-keyboard" => "\u{f030c}",
            "input-mouse" => "\u{f037d}",
            "phone" => "\u{f011c}",
            _ => "\u{f00af}",
        };
        let rows = b.devices.iter().filter(|_| b.powered).map(|d| Row {
            key: d.path.clone(),
            icon: icon(&d.kind).into(),
            title: d.name.clone(),
            detail: match (d.connected, d.battery) {
                (true, Some(b)) => format!("connected, {b}%"),
                (true, None) => "connected".into(),
                _ => String::new(),
            },
            active: d.connected,
        });
        list.set(&rows.collect::<Vec<_>>());
    });
}

pub fn wifi_icon(strength: u8) -> &'static str {
    ["\u{f092f}", "\u{f091f}", "\u{f0922}", "\u{f0925}", "\u{f0928}"][(strength as usize + 12).min(100) / 25]
}

fn network(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    let big = label("", "big");
    p.append(&big);
    let (iface, ip, gw, speed) = (info(p, "Interface"), info(p, "IP address"), info(p, "Gateway"), info(p, "Link speed"));
    let wifi = switch(p, "Wi-Fi");
    let note = note(p);
    let (c, n) = (ctx.clone(), note.clone());
    wifi.connect_active_notify(move |s| {
        let on = s.is_active();
        if let (Some(bus), true) = (c.bus.clone(), c.net.borrow().wifi_enabled != on) {
            run(&c, &n, if on { "Turning on…" } else { "Turning off…" }, async move { dbus::set_wifi(&bus, on).await });
        }
    });

    // Password prompt, shown for unknown protected networks
    let ask = vbox(6);
    ask.set_visible(false);
    let ask_title = label("", "");
    let entry = gtk4::PasswordEntry::builder().show_peek_icon(true).build();
    ask.append(&ask_title);
    ask.append(&entry);
    p.append(&ask);
    let target: Rc<RefCell<Option<dbus::Ap>>> = Default::default();

    let (c, n, a, t) = (ctx.clone(), note.clone(), ask.downgrade(), target.clone()); // weak: `ask` contains `entry`
    entry.connect_activate(move |e| {
        let (Some(bus), Some(dev)) = (c.bus.clone(), c.net.borrow().wifi_device.clone()) else { return };
        let pw = e.text().to_string();
        if pw.len() < 8 {
            n.set_label("Wi-Fi passwords have at least 8 characters.");
            n.set_visible(true);
            return;
        }
        let Some(ap) = t.borrow_mut().take() else { return };
        e.set_text("");
        if let Some(a) = a.upgrade() {
            a.set_visible(false);
        }
        run(&c, &n, &format!("Connecting to {}…", ap.ssid), async move { dbus::connect(&bus, &dev, &ap, Some(&pw)).await });
    });

    // Shows the prompt for a network
    let prompt = {
        let (n, a, t, title, e) = (note.clone(), ask.downgrade(), target.clone(), ask_title.clone(), entry.downgrade());
        Rc::new(move |ap: dbus::Ap, why: Option<&str>| {
            n.set_label(why.unwrap_or_default());
            n.set_visible(why.is_some());
            title.set_label(&format!("Password for {}", ap.ssid));
            *t.borrow_mut() = Some(ap);
            if let (Some(a), Some(e)) = (a.upgrade(), e.upgrade()) {
                a.set_visible(true);
                e.grab_focus();
            }
        })
    };

    let (c, n, a) = (ctx.clone(), note.clone(), ask.clone());
    let list = RowList::new(move |ssid| {
        let net = c.net.borrow().clone();
        let (Some(bus), Some(dev), Some(ap)) = (c.bus.clone(), net.wifi_device, net.aps.into_iter().find(|a| a.ssid == ssid)) else { return };
        a.set_visible(false);
        if ap.active {
            run(&c, &n, "Disconnecting…", async move { dbus::disconnect(&bus, &dev).await });
        } else if ap.saved.is_some() || ap.security == Security::Open {
            // If the saved password is missing or wrong, ask for it
            n.set_label(&format!("Connecting to {}…", ap.ssid));
            n.set_visible(true);
            let (c, n, prompt) = (c.clone(), n.clone(), prompt.clone());
            glib::spawn_future_local(async move {
                match dbus::connect(&bus, &dev, &ap, None).await {
                    Ok(()) => n.set_visible(false),
                    Err(e) if e == dbus::NEEDS_PASSWORD => prompt(ap, Some(&e)),
                    Err(e) => {
                        c.notify(Topic::Net);
                        n.set_label(&e);
                    }
                }
            });
        } else if ap.security == Security::Enterprise {
            n.set_label("This network needs a user name and certificate. Set it up once with nmtui; after that you can connect here.");
            n.set_visible(true);
        } else {
            prompt(ap, None);
        }
    });
    let scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(320)
        .child(&list.root)
        .build();
    p.append(&scroll);

    // Look for networks now and every 15 s while the panel is open
    let (c, w) = (ctx.clone(), p.downgrade());
    let look = move || {
        if let (Some(bus), Some(dev)) = (c.bus.clone(), c.net.borrow().wifi_device.clone()) {
            glib::spawn_future_local(async move { dbus::scan(&bus, &dev).await });
        }
    };
    look();
    glib::timeout_add_seconds_local(15, move || {
        if w.upgrade().is_none() {
            return glib::ControlFlow::Break;
        }
        look();
        glib::ControlFlow::Continue
    });

    let c = ctx.clone();
    ctx.on(Topic::Net, p, move || {
        let n = c.net.borrow().clone();
        big.set_label(&match (&n.ssid, n.online, n.wired) {
            _ if !n.available => "NetworkManager isn't running".into(),
            (_, true, true) => "Wired".to_owned(),
            (Some(s), true, _) => s.clone(),
            _ => "Not connected".into(),
        });
        let on = |s: &str| (n.online && !s.is_empty()).then(|| s.to_owned());
        show(&iface, on(&n.interface));
        show(&ip, on(&n.ip));
        show(&gw, on(&n.gateway));
        show(&speed, (n.online && n.speed > 0).then(|| format!("{} Mbit/s", n.speed)));
        if let Some(row) = wifi.parent() {
            row.set_visible(n.wifi_device.is_some());
        }
        wifi.set_active(n.wifi_enabled);
        list.set(&n.aps.iter().map(|a| Row {
            key: a.ssid.clone(),
            icon: wifi_icon(a.strength).into(),
            title: a.ssid.clone(),
            detail: match (a.active, a.saved.is_some(), a.security) {
                (true, _, _) => "connected",
                (_, true, _) => "saved",
                (_, _, Security::Open) => "open",
                _ => "\u{f033e}",
            }
            .into(),
            active: a.active,
        }).collect::<Vec<_>>());
    });
}

const ROTATIONS: [&str; 8] = ["None", "90°", "180°", "270°", "Flipped", "Flipped 90°", "Flipped 180°", "Flipped 270°"];

/// Where `d` can go relative to another display: label and top-left corner.
fn placements(d: &hypr::Display, all: &[hypr::Display]) -> Vec<(String, i64, i64)> {
    let mut v = vec![(format!("{}, {}", d.x, d.y), d.x, d.y)];
    let (w, h) = d.size();
    for o in all.iter().filter(|o| o.name != d.name && o.enabled) {
        let (ow, oh) = o.size();
        v.push((format!("Left of {}", o.name), o.x - w, o.y));
        v.push((format!("Right of {}", o.name), o.x + ow, o.y));
        v.push((format!("Above {}", o.name), o.x, o.y - h));
        v.push((format!("Below {}", o.name), o.x, o.y + oh));
    }
    v
}

fn display(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    // `edit` is the draft; nothing changes on screen until Apply
    let edit = Rc::new(RefCell::new(hypr::displays()));
    if edit.borrow().is_empty() {
        p.append(&label("Display setup needs Hyprland", "dim"));
        return;
    }
    let cur = Rc::new(Cell::new(0usize));
    let places: Rc<RefCell<Vec<(String, i64, i64)>>> = Default::default();
    let form = vbox(4);
    let sync: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Default::default();
    let resync = {
        let s = Rc::downgrade(&sync);
        move || {
            let f = s.upgrade().and_then(|s| s.borrow().clone());
            if let Some(f) = f {
                f()
            }
        }
    };
    let change = |f: fn(&mut hypr::Display, usize)| {
        let (e, c, r) = (edit.clone(), cur.clone(), resync.clone());
        move |i: usize| {
            f(&mut e.borrow_mut()[c.get()], i);
            r();
        }
    };
    heading(&form, "Display setup");
    let (c, r) = (cur.clone(), resync.clone());
    let pick = Stepper::new(&form, "Display", move |i| {
        c.set(i);
        r();
    });
    let desc = label("", "dim");
    form.append(&desc);
    let state = Stepper::new(&form, "Enabled", change(|d, i| d.enabled = i == 1));
    let mode = Stepper::new(&form, "Resolution", change(|d, i| d.mode = d.modes[i].clone()));
    let scale = Stepper::new(&form, "Scale", change(|d, i| d.scale = d.scales()[i]));
    let rotate = Stepper::new(&form, "Rotation", change(|d, i| d.transform = i as i64));
    let (e, c, pl) = (edit.clone(), cur.clone(), places.clone());
    let place = Stepper::new(&form, "Position", move |i| {
        if let Some((_, x, y)) = pl.borrow().get(i) {
            let d = &mut e.borrow_mut()[c.get()];
            (d.x, d.y) = (*x, *y);
        }
    });
    let apply = button("Apply");
    form.append(&apply);
    p.append(&form);

    let confirm = vbox(8);
    let question = label("", "");
    let (keep, save, revert) = (button("Keep until logout"), button("Keep and save"), button("Revert"));
    confirm.append(&question);
    for b in [&keep, &save, &revert] {
        confirm.append(b);
    }
    p.append(&confirm);
    let note = note(p);

    let (e, c, pl) = (edit.clone(), cur.clone(), places.clone());
    *sync.borrow_mut() = Some(Rc::new(move || {
        let all = e.borrow();
        let d = &all[c.get()];
        pick.set(all.iter().map(|d| d.name.clone()).collect(), c.get());
        desc.set_label(&d.description);
        // The last active display can't be switched off
        let can_disable = all.iter().filter(|x| x.enabled).count() > 1 || !d.enabled;
        state.set(if can_disable { vec!["Off".into(), "On".into()] } else { vec!["On (only display)".into()] }, if can_disable { d.enabled as usize } else { 0 });
        mode.set(d.modes.iter().map(|m| format!("{m} Hz").replace('@', " @ ")).collect(), d.modes.iter().position(|m| *m == d.mode).unwrap_or(0));
        let sc = d.scales();
        scale.set(sc.iter().map(|s| format!("{:.0}%", s * 100.0)).collect(), sc.iter().position(|s| (s - d.scale).abs() < 0.01).unwrap_or(0));
        rotate.set(ROTATIONS.map(String::from).into(), (d.transform as usize).min(7));
        let v = placements(d, &all);
        place.set(v.iter().map(|x| x.0.clone()).collect(), 0);
        *pl.borrow_mut() = v;
    }));
    resync();

    let (c, e) = (ctx.clone(), edit.clone());
    apply.connect_clicked(move |_| c.apply_displays(e.borrow().clone()));
    let c = ctx.clone();
    keep.connect_clicked(move |_| c.keep_displays(false));
    let c = ctx.clone();
    save.connect_clicked(move |_| c.keep_displays(true));
    let c = ctx.clone();
    revert.connect_clicked(move |_| c.revert_displays());

    let c = ctx.clone();
    let was = Cell::new(false);
    // Moving `sync` in here ties its lifetime to the panel
    ctx.on(Topic::Display, p, move || {
        let left = c.pending.borrow().as_ref().map(|x| x.seconds);
        let pending = left.is_some();
        form.set_visible(!pending);
        confirm.set_visible(pending);
        if let Some(s) = left {
            question.set_label(&format!("Keep these settings? Reverting in {s} s"));
        }
        if pending != was.replace(pending) {
            if pending {
                revert.grab_focus();
            } else {
                *edit.borrow_mut() = hypr::displays();
                cur.set(cur.get().min(edit.borrow().len().max(1) - 1));
                let f = sync.borrow().clone();
                if let (Some(f), false) = (f, edit.borrow().is_empty()) {
                    f();
                }
                apply.grab_focus();
            }
        }
        let text = c.display_note.borrow().clone();
        note.set_visible(!text.is_empty() && !pending);
        note.set_label(&text);
    });
}

/// This machine's settings, as pages of fields described by the settings program (settings.rs)
fn settings(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    heading(p, "Settings");
    let loading = label("Loading…", "dim");
    p.append(&loading);
    let (c, w) = (ctx.clone(), p.downgrade());
    glib::spawn_future_local(async move {
        let pages = crate::settings::run("pages", None).await.and_then(|s| serde_json::from_str::<serde_json::Value>(&s).map_err(|e| e.to_string()));
        let Some(p) = w.upgrade() else { return };
        p.remove(&loading);
        match pages {
            Ok(pages) => settings_pages(&c, &p, &pages),
            Err(e) => p.append(&label(&format!("Couldn't read the settings: {e}"), "dim")),
        }
    });
}

enum Field {
    Text(gtk4::Entry),
    Switch(gtk4::Switch),
}

fn settings_pages(ctx: &Rc<Ctx>, p: &gtk4::Box, pages: &serde_json::Value) {
    let pages = pages.as_array().cloned().unwrap_or_default();
    let stack = gtk4::Stack::new();
    stack.set_vhomogeneous(false);
    let mut fields: Vec<(String, Field)> = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        let box_ = vbox(6);
        let hint = page["hint"].as_str().unwrap_or_default();
        if !hint.is_empty() {
            let h = label(hint, "dim");
            h.set_wrap(true);
            h.set_ellipsize(gtk4::pango::EllipsizeMode::None);
            h.set_max_width_chars(40);
            box_.append(&h);
        }
        for f in page["fields"].as_array().into_iter().flatten() {
            let (id, text) = (f["id"].as_str().unwrap_or_default().to_owned(), f["label"].as_str().unwrap_or_default());
            match f["type"].as_str().unwrap_or_default() {
                "heading" => drop(heading(&box_, text)),
                "switch" => {
                    let s = switch(&box_, text);
                    s.set_active(f["value"].as_bool().unwrap_or(false));
                    fields.push((id, Field::Switch(s)));
                }
                kind => {
                    let row = hbox(12);
                    let t = label(text, "");
                    t.set_hexpand(true);
                    let e = gtk4::Entry::builder()
                        .text(f["value"].as_str().unwrap_or_default())
                        .placeholder_text(f["placeholder"].as_str().unwrap_or_default())
                        .width_chars(16)
                        .build();
                    if kind == "integer" {
                        e.set_input_purpose(gtk4::InputPurpose::Digits);
                    }
                    row.append(&t);
                    row.append(&e);
                    box_.append(&row);
                    fields.push((id, Field::Text(e)));
                }
            }
        }
        stack.add_named(&box_, Some(&i.to_string()));
    }
    let titles: Vec<String> = pages.iter().map(|x| x["title"].as_str().unwrap_or_default().to_owned()).collect();
    let st = stack.clone();
    let pick = Stepper::new(p, "Page", move |i| st.set_visible_child_name(&i.to_string()));
    pick.set(titles, 0);
    let scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(380)
        .child(&stack)
        .build();
    p.append(&scroll);

    let save = button("Save");
    p.append(&save);
    let system = button("Apply system changes…");
    system.set_visible(false);
    p.append(&system);
    let note = note(p);

    let fields = Rc::new(fields);
    let (n, sys) = (note.clone(), system.clone());
    save.connect_clicked(move |_| {
        let values: serde_json::Map<String, serde_json::Value> = fields
            .iter()
            .map(|(id, f)| {
                let v = match f {
                    Field::Text(e) => serde_json::Value::String(e.text().to_string()),
                    Field::Switch(s) => serde_json::Value::Bool(s.is_active()),
                };
                (id.clone(), v)
            })
            .collect();
        n.set_label("Saving…");
        n.set_visible(true);
        let (n, sys) = (n.clone(), sys.clone());
        glib::spawn_future_local(async move {
            let reply = crate::settings::run("save", Some(serde_json::Value::Object(values).to_string()))
                .await
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).map_err(|e| e.to_string()));
            match reply {
                Ok(r) => {
                    n.set_label(r["message"].as_str().unwrap_or_default());
                    sys.set_visible(r["system"].as_bool().unwrap_or(false));
                }
                Err(e) => n.set_label(&format!("Couldn't save: {e}")),
            }
        });
    });
    let (c, n) = (ctx.clone(), note);
    system.connect_clicked(move |b| {
        b.set_visible(false);
        run(&c, &n, "Opening a terminal…", async move { crate::settings::run("apply-system", None).await.map(drop) });
    });
}

fn clock(p: &gtk4::Box) {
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

fn power(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    heading(p, "Power");
    let harmless = |method| matches!(method, "Sleep" | "Hibernate");
    let buttons: Vec<_> = [("Sleep", "Sleep", "Going to sleep…"), ("Hibernate", "Hibernate", "Hibernating…"), ("Shut down", "PowerOff", "Shutting down…"), ("Restart", "Reboot", "Restarting…")]
        .into_iter()
        .filter(|(_, method, _)| !harmless(method) || ctx.bus.as_ref().is_some_and(|b| dbus::can(b, method)))
        .map(|(name, method, busy)| (button(name), name, method, busy))
        .collect();
    for (b, ..) in &buttons {
        p.append(b);
    }
    let note = note(p);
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn placement_is_edge_to_edge() {
        let d = |n: &str, mode: &str, x| hypr::Display {
            name: n.into(), description: String::new(), enabled: true, mode: mode.into(), modes: vec![], x, y: 0, scale: 1.0, transform: 0,
        };
        let all = [d("A", "2560x1440@60", 0), d("B", "1920x1080@60", 2560)];
        let v = placements(&all[1], &all);
        assert_eq!(v[1], ("Left of A".into(), -1920, 0));
        assert_eq!(v[2], ("Right of A".into(), 2560, 0));
        assert_eq!(v[3], ("Above A".into(), 0, -1080));
        assert_eq!(v[4], ("Below A".into(), 0, 1440));
    }
    #[test]
    fn wifi_icons_cover_the_range() {
        for s in 0..=100 {
            wifi_icon(s);
        }
    }
}
