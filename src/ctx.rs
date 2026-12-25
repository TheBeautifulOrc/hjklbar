//! Shared state: the newest readings plus the widgets listening to them.
use crate::{audio, dbus, hypr, sys};
use gtk4::{gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Topic {
    Sys,
    Audio,
    Net,
    Bt,
    Hypr,
    Display,
}

struct Listener {
    topic: Topic,
    owner: glib::WeakRef<gtk4::Widget>,
    run: Rc<dyn Fn()>,
}

/// A display change waiting for confirmation; undone unless kept.
pub struct PendingDisplay {
    pub previous: Vec<hypr::Display>,
    pub applied: Vec<hypr::Display>,
    pub seconds: u32,
}

pub const HISTORY: usize = 120;

#[derive(Default)]
pub struct History {
    pub cpu: VecDeque<f64>,
    pub mem: VecDeque<f64>,
    pub gpu: Vec<VecDeque<f64>>,
}

pub struct Ctx {
    pub sys: RefCell<sys::Snapshot>,
    pub audio: RefCell<audio::State>,
    pub net: RefCell<dbus::Net>,
    pub bt: RefCell<dbus::Bt>,
    pub hypr: RefCell<hypr::State>,
    pub history: RefCell<History>,
    pub pending: RefCell<Option<PendingDisplay>>,
    pub display_note: RefCell<String>,
    pub bus: Option<gio::DBusConnection>,
    pub mixer: audio::Control,
    detail: Arc<AtomicBool>,
    listeners: RefCell<Vec<Listener>>,
    net_queued: Cell<bool>,
    bt_queued: Cell<bool>,
}

fn push(q: &mut VecDeque<f64>, v: f64) {
    if q.len() == HISTORY {
        q.pop_front();
    }
    q.push_back(v);
}

impl Ctx {
    pub fn new() -> Rc<Self> {
        let detail = Arc::new(AtomicBool::new(false));
        let (atx, arx) = async_channel::unbounded();
        let ctx = Rc::new(Ctx {
            sys: Default::default(),
            audio: Default::default(),
            net: Default::default(),
            bt: Default::default(),
            hypr: RefCell::new(hypr::state()),
            history: Default::default(),
            pending: Default::default(),
            display_note: Default::default(),
            bus: gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE).map_err(|e| eprintln!("hjklbar: system bus: {e}")).ok(),
            mixer: audio::spawn(atx),
            detail: detail.clone(),
            listeners: Default::default(),
            net_queued: Cell::new(false),
            bt_queued: Cell::new(false),
        });

        let (stx, srx) = async_channel::unbounded();
        sys::spawn(stx, detail);
        let c = ctx.clone();
        glib::spawn_future_local(async move {
            while let Ok(s) = srx.recv().await {
                {
                    let mut h = c.history.borrow_mut();
                    push(&mut h.cpu, s.cpu);
                    push(&mut h.mem, s.mem.used() as f64 * 100.0 / s.mem.total.max(1) as f64);
                    h.gpu.resize_with(s.gpus.len(), VecDeque::new);
                    for (q, g) in h.gpu.iter_mut().zip(&s.gpus) {
                        push(q, g.util.unwrap_or(0.0));
                    }
                }
                *c.sys.borrow_mut() = s;
                c.notify(Topic::Sys);
            }
        });
        let c = ctx.clone();
        glib::spawn_future_local(async move {
            while let Ok(s) = arx.recv().await {
                *c.audio.borrow_mut() = s;
                c.notify(Topic::Audio);
            }
        });
        let (htx, hrx) = async_channel::unbounded();
        hypr::spawn(htx);
        let c = ctx.clone();
        glib::spawn_future_local(async move {
            while let Ok(s) = hrx.recv().await {
                *c.hypr.borrow_mut() = s;
                c.notify(Topic::Hypr);
            }
        });
        if let Some(bus) = &ctx.bus {
            let c = ctx.clone();
            dbus::watch(bus, "org.freedesktop.NetworkManager", move || c.refresh_net());
            let c = ctx.clone();
            dbus::watch(bus, "org.bluez", move || c.refresh_bt());
        }
        ctx.refresh_net();
        ctx.refresh_bt();
        ctx
    }

    /// Runs `f` now and on every change of `topic`, until `owner` is destroyed.
    /// `f` must not hold a strong reference to `owner`.
    pub fn on(&self, topic: Topic, owner: &impl IsA<gtk4::Widget>, f: impl Fn() + 'static) {
        f();
        self.listeners.borrow_mut().push(Listener { topic, owner: owner.upcast_ref::<gtk4::Widget>().downgrade(), run: Rc::new(f) });
    }
    pub fn notify(&self, topic: Topic) {
        self.listeners.borrow_mut().retain(|l| l.owner.upgrade().is_some());
        // Collected first: a listener may open a panel and so register new listeners
        let run: Vec<_> = self.listeners.borrow().iter().filter(|l| l.topic == topic).map(|l| l.run.clone()).collect();
        run.iter().for_each(|f| f());
    }

    /// Process lists and GPU details cost CPU time, so they are only gathered while shown.
    pub fn set_detail(&self, on: bool) {
        self.detail.store(on, Ordering::Relaxed);
    }

    // Services send bursts of signals; collect each burst into one refresh
    pub fn refresh_net(self: &Rc<Self>) {
        let Some(bus) = self.bus.clone().filter(|_| !self.net_queued.replace(true)) else { return };
        let c = self.clone();
        glib::spawn_future_local(async move {
            glib::timeout_future(Duration::from_millis(400)).await;
            c.net_queued.set(false);
            let n = dbus::network(&bus).await;
            if *c.net.borrow() != n {
                *c.net.borrow_mut() = n;
                c.notify(Topic::Net);
            }
        });
    }
    pub fn refresh_bt(self: &Rc<Self>) {
        let Some(bus) = self.bus.clone().filter(|_| !self.bt_queued.replace(true)) else { return };
        let c = self.clone();
        glib::spawn_future_local(async move {
            glib::timeout_future(Duration::from_millis(200)).await;
            c.bt_queued.set(false);
            let b = dbus::bluetooth(&bus).await;
            if *c.bt.borrow() != b {
                *c.bt.borrow_mut() = b;
                c.notify(Topic::Bt);
            }
        });
    }

    pub fn set_brightness(&self, percent: f64) {
        let (Some(bus), Some(b)) = (&self.bus, self.sys.borrow().backlight.clone()) else { return };
        // Never go fully dark
        let value = ((percent.clamp(1.0, 100.0) / 100.0 * b.max as f64).round() as u64).max(1);
        dbus::set_brightness(bus, &b.device, value);
        if let Some(b) = self.sys.borrow_mut().backlight.as_mut() {
            b.value = value;
        }
        self.notify(Topic::Sys);
    }

    pub fn apply_displays(self: &Rc<Self>, next: Vec<hypr::Display>) {
        if self.pending.borrow().is_some() {
            return;
        }
        let previous = hypr::displays();
        if let Err(e) = hypr::apply(&next) {
            let _ = hypr::apply(&previous);
            *self.display_note.borrow_mut() = format!("Hyprland rejected this: {e}");
            self.notify(Topic::Display);
            return;
        }
        self.display_note.borrow_mut().clear();
        *self.pending.borrow_mut() = Some(PendingDisplay { previous, applied: next, seconds: 10 });
        self.notify(Topic::Display);
        // The countdown lives here, not in the panel, so it still fires if the panel or its screen is gone
        let c = self.clone();
        glib::timeout_add_seconds_local(1, move || {
            let left = match c.pending.borrow_mut().as_mut() {
                Some(p) => {
                    p.seconds -= 1;
                    p.seconds
                }
                None => return glib::ControlFlow::Break,
            };
            if left == 0 {
                c.revert_displays();
                return glib::ControlFlow::Break;
            }
            c.notify(Topic::Display);
            glib::ControlFlow::Continue
        });
    }
    pub fn revert_displays(&self) {
        let Some(p) = self.pending.borrow_mut().take() else { return };
        *self.display_note.borrow_mut() = match hypr::apply(&p.previous) {
            Ok(()) => "Reverted to the previous settings.".into(),
            Err(e) => format!("Couldn't revert: {e}"),
        };
        self.notify(Topic::Display);
    }
    pub fn keep_displays(&self, save: bool) {
        let Some(p) = self.pending.borrow_mut().take() else { return };
        *self.display_note.borrow_mut() = if !save {
            "Kept until you log out.".into()
        } else {
            match hypr::save(&p.applied) {
                Ok(f) => format!("Saved to {}", f.display()),
                Err(e) => format!("Couldn't save: {e}"),
            }
        };
        self.notify(Topic::Display);
    }
}
