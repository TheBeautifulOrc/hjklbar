//! Screen brightness and sound.
use crate::ctx::{Ctx, Topic};
use crate::widgets::*;
use gtk4::prelude::*;
use std::rc::Rc;

pub(super) fn brightness(ctx: &Rc<Ctx>, p: &gtk4::Box) {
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

pub(super) fn volume(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    for sink in [true, false] {
        let part = vbox(8);
        p.append(&part);
        heading(&part, if sink { "Output" } else { "Microphone" });
        let c = ctx.clone();
        let s = slider(&part, if sink { "\u{f057e}" } else { "\u{f036c}" }, move |v| {
            c.mixer.volume(sink, v.round() as u32)
        });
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
            list.set(
                &all.iter()
                    .map(|d| Row {
                        key: d.name.clone(),
                        title: d.label.clone(),
                        detail: if d.default { "in use".into() } else { String::new() },
                        active: d.default,
                        ..Default::default()
                    })
                    .collect::<Vec<_>>(),
            );
        });
    }
}
