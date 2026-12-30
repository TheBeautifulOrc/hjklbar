//! Wi-Fi, wired network and Bluetooth.
use super::{note, run};
use crate::bluetooth;
use crate::ctx::{Ctx, Topic};
use crate::network::{self, Security};
use crate::widgets::*;
use gtk4::{glib, prelude::*};
use std::cell::RefCell;
use std::rc::Rc;

pub(super) fn bluetooth(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    let power = switch(p, "Bluetooth");
    let note = note(p);
    let c = ctx.clone();
    let n = note.clone();
    power.connect_active_notify(move |s| {
        let b = c.bt.borrow().clone();
        if let (Some(bus), Some(a), true) = (c.bus.clone(), b.adapter, b.powered != s.is_active()) {
            let on = s.is_active();
            run(&c, &n, if on { "Turning on…" } else { "Turning off…" }, async move {
                bluetooth::set_bluetooth(&bus, &a, on).await
            });
        }
    });
    let head = heading(p, "Paired devices");
    let c = ctx.clone();
    let n = note.clone();
    let list = RowList::new(move |path| {
        let d = c.bt.borrow().devices.iter().find(|d| d.path == path).cloned();
        if let (Some(bus), Some(d)) = (c.bus.clone(), d) {
            let msg = format!("{} {}…", if d.connected { "Disconnecting" } else { "Connecting" }, d.name);
            run(&c, &n, &msg, async move { bluetooth::toggle_device(&bus, &d).await });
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

pub(super) fn network(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    let big = label("", "big");
    p.append(&big);
    let (iface, ip, gw, speed) =
        (info(p, "Interface"), info(p, "IP address"), info(p, "Gateway"), info(p, "Link speed"));
    let wifi = switch(p, "Wi-Fi");
    let note = note(p);
    let (c, n) = (ctx.clone(), note.clone());
    wifi.connect_active_notify(move |s| {
        let on = s.is_active();
        if let (Some(bus), true) = (c.bus.clone(), c.net.borrow().wifi_enabled != on) {
            run(&c, &n, if on { "Turning on…" } else { "Turning off…" }, async move {
                network::set_wifi(&bus, on).await
            });
        }
    });

    // Password prompt, shown for unknown protected networks
    let ask = vbox(6);
    ask.set_visible(false);
    let ask_title = label("", "");
    let entry = gtk4::PasswordEntry::builder().show_peek_icon(true).build();
    vim_entry(&entry);
    ask.append(&ask_title);
    ask.append(&entry);
    p.append(&ask);
    let target: Rc<RefCell<Option<network::Ap>>> = Default::default();

    let (c, n, a, t) = (ctx.clone(), note.clone(), ask.downgrade(), target.clone()); // weak: `ask` contains `entry`
    entry.connect_activate(move |e| {
        let (Some(bus), Some(dev)) = (c.bus.clone(), c.net.borrow().wifi_device.clone()) else {
            return;
        };
        let pw = e.text().to_string();
        if pw.len() < 8 {
            n.set_label("Wi-Fi passwords have at least 8 characters.");
            n.set_visible(true);
            return;
        }
        let Some(ap) = t.borrow_mut().take() else {
            return;
        };
        e.set_text("");
        if let Some(a) = a.upgrade() {
            a.set_visible(false);
        }
        run(&c, &n, &format!("Connecting to {}…", ap.ssid), async move {
            network::connect(&bus, &dev, &ap, Some(&pw)).await
        });
    });

    // Shows the prompt for a network
    let prompt = {
        let (n, a, t, title, e) = (note.clone(), ask.downgrade(), target.clone(), ask_title.clone(), entry.downgrade());
        Rc::new(move |ap: network::Ap, why: Option<&str>| {
            n.set_label(why.unwrap_or_default());
            n.set_visible(why.is_some());
            title.set_label(&format!("Password for {}", ap.ssid));
            *t.borrow_mut() = Some(ap);
            if let (Some(a), Some(e)) = (a.upgrade(), e.upgrade()) {
                a.set_visible(true);
                e.grab_focus();
                // Picking the network was the choice to type, so this one starts in insert mode
                e.set_editable(true);
            }
        })
    };

    let (c, n, a) = (ctx.clone(), note.clone(), ask.clone());
    let list = RowList::new(move |ssid| {
        let net = c.net.borrow().clone();
        let (Some(bus), Some(dev), Some(ap)) =
            (c.bus.clone(), net.wifi_device, net.aps.into_iter().find(|a| a.ssid == ssid))
        else {
            return;
        };
        a.set_visible(false);
        if ap.active {
            run(&c, &n, "Disconnecting…", async move { network::disconnect(&bus, &dev).await });
        } else if ap.saved.is_some() || ap.security == Security::Open {
            // If the saved password is missing or wrong, ask for it
            n.set_label(&format!("Connecting to {}…", ap.ssid));
            n.set_visible(true);
            let (c, n, prompt) = (c.clone(), n.clone(), prompt.clone());
            glib::spawn_future_local(async move {
                match network::connect(&bus, &dev, &ap, None).await {
                    Ok(()) => n.set_visible(false),
                    Err(e) if e == network::NEEDS_PASSWORD => prompt(ap, Some(&e)),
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
    let scroll = scroll(&list.root, 320);
    p.append(&scroll);

    // Look for networks now and every 15 s while the panel is open
    let (c, w) = (ctx.clone(), p.downgrade());
    let look = move || {
        if let (Some(bus), Some(dev)) = (c.bus.clone(), c.net.borrow().wifi_device.clone()) {
            glib::spawn_future_local(async move { network::scan(&bus, &dev).await });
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
        list.set(
            &n.aps
                .iter()
                .map(|a| Row {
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
                })
                .collect::<Vec<_>>(),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wifi_icons_cover_the_range() {
        for s in 0..=100 {
            wifi_icon(s);
        }
    }
}
