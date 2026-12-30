//! Processor, memory, graphics card and battery.
use crate::ctx::{Ctx, Topic};
use crate::widgets::*;
use gtk4::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

pub(super) fn cpu(ctx: &Rc<Ctx>, p: &gtk4::Box) {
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
        top(&v
            .iter()
            .take(6)
            .map(|p| (format!("{}  ({})", p.name, p.pid), format!("{:.1}%", p.cpu)))
            .collect::<Vec<_>>());
        g.queue_draw();
    });
}

pub(super) fn memory(ctx: &Rc<Ctx>, p: &gtk4::Box) {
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

pub(super) fn gpu(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    let count = ctx.sys.borrow().gpus.len();
    if count == 0 {
        p.append(&label("No graphics card found", "dim"));
    }
    for i in 0..count {
        let name = heading(p, "");
        let big = label("", "big");
        p.append(&big);
        let c = ctx.clone();
        let g =
            graph(p, move || c.history.borrow().gpu.get(i).map(|q| q.iter().copied().collect()).unwrap_or_default());
        let rows: Vec<_> =
            ["Clock", "Video memory", "Temperature", "Power", "Fan", "Driver"].map(|t| info(p, t)).into();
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
            show(
                &rows[0],
                x.freq.map(|f| match x.freq_max {
                    Some(m) => format!("{f:.0} of {m:.0} MHz"),
                    None => format!("{f:.0} MHz"),
                }),
            );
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

pub(super) fn battery(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    let big = label("", "big");
    p.append(&big);
    let bar = gtk4::ProgressBar::new();
    p.append(&bar);
    let r: Vec<_> =
        ["Status", "Time left", "Time until full", "Power", "Battery health", "Charge cycles", "Charge limit"]
            .map(|t| info(p, t))
            .into();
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
