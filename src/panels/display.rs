//! Monitor setup: tried first, kept only when confirmed.
use super::note;
use crate::ctx::{Ctx, Topic};
use crate::displays;
use crate::widgets::*;
use gtk4::{glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const ROTATIONS: [&str; 8] = ["None", "90°", "180°", "270°", "Flipped", "Flipped 90°", "Flipped 180°", "Flipped 270°"];

/// Where `d` can go relative to another display: label and top-left corner.
fn placements(d: &displays::Display, all: &[displays::Display]) -> Vec<(String, i64, i64)> {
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

pub(super) fn display(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    // `edit` is the draft; nothing changes on screen until Apply
    let edit = Rc::new(RefCell::new(displays::displays()));
    if edit.borrow().is_empty() {
        p.append(&label("Display setup needs Hyprland", "dim"));
        return;
    }
    let cur = Rc::new(Cell::new(0usize));
    let places: Rc<RefCell<Vec<(String, i64, i64)>>> = Default::default();
    let form = vbox(4);
    // Shows the draft of the current display; set once all controls exist
    let (sync, resync) = hook();
    let change = |f: fn(&mut displays::Display, usize)| {
        let (e, c, r) = (edit.clone(), cur.clone(), resync.clone());
        move |i: usize| {
            f(&mut e.borrow_mut()[c.get()], i);
            r();
        }
    };
    heading(&form, "Displays");
    // The display to change, then its settings in a card, like the settings drop-down
    let (c, r) = (cur.clone(), resync.clone());
    let pick = Stepper::new(&form, "Display", move |i| {
        c.set(i);
        r();
    });
    let desc = label("", "section");
    form.append(&desc);
    let card = vbox(4);
    card.add_css_class("group");
    form.append(&card);
    let state = Stepper::new(&card, "Enabled", change(|d, i| d.enabled = i == 1));
    let mode = Stepper::new(&card, "Resolution", change(|d, i| d.mode = d.modes[i].clone()));
    let scale = Stepper::new(&card, "Scale", change(|d, i| d.scale = d.scales()[i]));
    let rotate = Stepper::new(&card, "Rotation", change(|d, i| d.transform = i as i64));
    let (e, c, pl) = (edit.clone(), cur.clone(), places.clone());
    let place = Stepper::new(&card, "Position", move |i| {
        if let Some((_, x, y)) = pl.borrow().get(i) {
            let d = &mut e.borrow_mut()[c.get()];
            (d.x, d.y) = (*x, *y);
        }
    });
    // Which workspaces the screen gets: a field of the settings program, saved right away
    let fields: Rc<RefCell<Vec<serde_json::Value>>> = Default::default();
    // The note below the form, for what saving says; set once it exists
    let blocks_note: Rc<RefCell<Option<gtk4::Label>>> = Default::default();
    let (f, e, c, r, n) = (fields.clone(), edit.clone(), cur.clone(), resync.clone(), blocks_note.clone());
    let blocks = Stepper::new(&card, "Workspaces", move |i| {
        let name = e.borrow()[c.get()].name.clone();
        let Some(field) = f.borrow().iter().find(|x| x["screen"] == name.as_str()).cloned() else {
            return;
        };
        let Some(value) = field["options"].get(i).cloned() else {
            return;
        };
        let (f, r, n) = (f.clone(), r.clone(), n.clone());
        glib::spawn_future_local(async move {
            let input = serde_json::json!({ field["id"].as_str().unwrap_or_default(): value }).to_string();
            let reply = crate::settings::run("save", Some(input)).await;
            if let Some(note) = n.borrow().as_ref() {
                note.set_label(&match &reply {
                    Ok(_) => "Workspaces saved.".to_owned(),
                    Err(e) => format!("Couldn't save the workspaces: {e}"),
                });
                note.set_visible(true);
            }
            // Picking a taken block swaps, so every screen's value may have changed
            *f.borrow_mut() = screen_fields().await;
            r();
        });
    });
    blocks.root().set_visible(false);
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
    // Which workspaces each screen gets, kept by the settings program
    *blocks_note.borrow_mut() = Some(note.clone());
    let (f, r) = (fields.clone(), resync.clone());
    glib::spawn_future_local(async move {
        *f.borrow_mut() = screen_fields().await;
        r();
    });

    let (e, c, pl) = (edit.clone(), cur.clone(), places.clone());
    let fl = fields.clone();
    *sync.borrow_mut() = Some(Rc::new(move || {
        let all = e.borrow();
        let d = &all[c.get()];
        pick.set(all.iter().map(|d| d.name.clone()).collect(), c.get());
        desc.set_label(&d.description);
        // The last active display can't be switched off
        let can_disable = all.iter().filter(|x| x.enabled).count() > 1 || !d.enabled;
        state.set(
            if can_disable { vec!["Off".into(), "On".into()] } else { vec!["On (only display)".into()] },
            if can_disable { d.enabled as usize } else { 0 },
        );
        mode.set(
            d.modes.iter().map(|m| format!("{m} Hz").replace('@', " @ ")).collect(),
            d.modes.iter().position(|m| *m == d.mode).unwrap_or(0),
        );
        let sc = d.scales();
        scale.set(
            sc.iter().map(|s| format!("{:.0}%", s * 100.0)).collect(),
            sc.iter().position(|s| (s - d.scale).abs() < 0.01).unwrap_or(0),
        );
        rotate.set(ROTATIONS.map(String::from).into(), (d.transform as usize).min(7));
        let v = placements(d, &all);
        place.set(v.iter().map(|x| x.0.clone()).collect(), 0);
        *pl.borrow_mut() = v;
        let field = fl.borrow().iter().find(|x| x["screen"] == d.name.as_str()).cloned();
        blocks.root().set_visible(field.is_some());
        if let Some(f) = field {
            let options: Vec<String> =
                f["options"].as_array().into_iter().flatten().filter_map(|o| o.as_str().map(str::to_owned)).collect();
            blocks.set(options.clone(), options.iter().position(|o| f["value"] == o.as_str()).unwrap_or(0));
            if f["value"] == f["default"] {
                blocks.root().add_css_class("default")
            } else {
                blocks.root().remove_css_class("default")
            }
            blocks.root().set_tooltip_text(super::settings::tooltip(&f).as_deref());
        }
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
                *edit.borrow_mut() = displays::displays();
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

/// The settings program's fields that belong to a screen (`"screen"`), from its pages for this drop-down
async fn screen_fields() -> Vec<serde_json::Value> {
    let Ok(text) = crate::settings::run("pages", None).await else {
        return Vec::new();
    };
    let pages: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap_or_default();
    pages
        .iter()
        .filter(|p| p["place"] == "display")
        .flat_map(|p| p["fields"].as_array().cloned().unwrap_or_default())
        .filter(|f| f["screen"].is_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn placement_is_edge_to_edge() {
        let d = |n: &str, mode: &str, x| displays::Display {
            name: n.into(),
            description: String::new(),
            enabled: true,
            mode: mode.into(),
            modes: vec![],
            x,
            y: 0,
            scale: 1.0,
            transform: 0,
        };
        let all = [d("A", "2560x1440@60", 0), d("B", "1920x1080@60", 2560)];
        let v = placements(&all[1], &all);
        assert_eq!(v[1], ("Left of A".into(), -1920, 0));
        assert_eq!(v[2], ("Right of A".into(), 2560, 0));
        assert_eq!(v[3], ("Above A".into(), 0, -1080));
        assert_eq!(v[4], ("Below A".into(), 0, 1440));
    }
}
