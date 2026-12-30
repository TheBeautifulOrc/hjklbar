//! This machine's settings, as pages of fields described by the settings program.
use super::{note, run};
use crate::ctx::Ctx;
use crate::widgets::*;
use gtk4::{glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// This machine's settings, as pages of fields described by the settings program (settings.rs)
pub(super) fn settings(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    // The title, and on its right the restore button once the settings are there
    let header = hbox(8);
    let title = heading(&header, "Settings");
    title.set_hexpand(true);
    p.append(&header);
    // Wide enough for every label and value in full; check this when adding settings
    p.set_width_request(SETTINGS_WIDTH);
    embed(ctx, p, None, Some(header));
}

/// Shows the settings pages that belong in this drop-down: those whose "place" is `place`, or with `None` those
/// without one (the gear). Nothing without a settings program.
/// `restore`: where the button that restores the defaults goes, if wanted.
pub(super) fn embed(ctx: &Rc<Ctx>, p: &gtk4::Box, place: Option<&'static str>, restore: Option<gtk4::Box>) {
    if crate::settings::program().is_none() {
        return;
    }
    let loading = label("Loading…", "dim");
    p.append(&loading);
    let (c, w) = (ctx.clone(), p.downgrade());
    glib::spawn_future_local(async move {
        let pages = crate::settings::run("pages", None)
            .await
            .and_then(|s| serde_json::from_str::<Vec<serde_json::Value>>(&s).map_err(|e| e.to_string()));
        let Some(p) = w.upgrade() else { return };
        p.remove(&loading);
        match pages {
            Ok(pages) => {
                let here: Vec<_> = pages.into_iter().filter(|page| page["place"].as_str() == place).collect();
                if !here.is_empty() {
                    settings_pages(&c, &p, here, restore.as_ref());
                }
            }
            Err(e) => p.append(&label(&format!("Couldn't read the settings: {e}"), "dim")),
        }
    });
}

/// Width of the settings drop-down in pixels
const SETTINGS_WIDTH: i32 = 560;

thread_local! {
    /// The settings page that was open last, shown again when the drop-down reopens
    static SETTINGS_PAGE: Cell<usize> = const { Cell::new(0) };
}

/// Height for the pages: the smallest screen minus room for the bar, the page switcher and the buttons
fn settings_height() -> i32 {
    let smallest = gtk4::gdk::Display::default()
        .map(|d| d.monitors())
        .into_iter()
        .flat_map(|m| (0..m.n_items()).filter_map(move |i| m.item(i)?.downcast::<gtk4::gdk::Monitor>().ok()))
        .map(|m| m.geometry().height())
        .min()
        .unwrap_or(1080);
    (smallest - 300).clamp(300, 900)
}

/// A setting's name: wraps instead of being cut off
fn setting_title(text: &str) -> gtk4::Label {
    let t = label(text, "");
    t.set_hexpand(true);
    t.set_ellipsize(gtk4::pango::EllipsizeMode::None);
    t.set_wrap(true);
    t.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    t
}

/// The type-in fields of a list, in order
type Entries = Rc<RefCell<Vec<gtk4::Entry>>>;
/// Replaces the items of a list
type Replace = Rc<dyn Fn(&[String])>;

enum Field {
    Text(gtk4::Entry),
    Switch(gtk4::Switch),
    Choice(Stepper, Vec<String>),
    /// The list and its fields, and a function that replaces the items
    List(gtk4::Box, Entries, Replace),
    /// The slider with its value, whether it is turned off, and a function that shows that
    Slider(gtk4::Box, gtk4::Scale, Rc<Cell<bool>>, Rc<dyn Fn()>),
}
impl Field {
    fn value(&self) -> serde_json::Value {
        match self {
            Field::Text(e) => e.text().to_string().into(),
            Field::Switch(s) => s.is_active().into(),
            Field::Choice(s, options) => options.get(s.index()).cloned().unwrap_or_default().into(),
            Field::List(_, entries, _) => entries
                .borrow()
                .iter()
                .map(|e| e.text().trim().to_owned())
                .filter(|t| !t.is_empty())
                .map(serde_json::Value::from)
                .collect(),
            Field::Slider(_, _, off, _) if off.get() => false.into(),
            Field::Slider(_, s, ..) => (s.value().round() as i64).into(),
        }
    }
    /// Shows `v`, a value as `value` gives it
    fn set(&self, v: &serde_json::Value) {
        match self {
            Field::Text(e) => e.set_text(v.as_str().unwrap_or_default()),
            Field::Switch(s) => s.set_active(v.as_bool().unwrap_or(false)),
            Field::Choice(s, options) => {
                s.set(options.clone(), options.iter().position(|o| Some(o.as_str()) == v.as_str()).unwrap_or(0))
            }
            Field::List(_, _, replace) => replace(
                &v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_owned)).collect::<Vec<_>>(),
            ),
            Field::Slider(_, scale, off, show) => {
                if let Some(n) = v.as_f64() {
                    scale.set_value(n);
                }
                off.set(*v == false);
                show();
            }
        }
    }
    fn widget(&self) -> gtk4::Widget {
        match self {
            Field::Text(e) => e.clone().upcast(),
            Field::Switch(s) => s.clone().upcast(),
            Field::Choice(s, _) => s.root().clone(),
            Field::List(b, ..) | Field::Slider(b, ..) => b.clone().upcast(),
        }
    }
}

/// One setting: its control, the value meaning "as shared", the saved value and the switch that greys it out
struct Setting {
    id: String,
    field: Field,
    title: gtk4::Label,
    default: serde_json::Value,
    saved: RefCell<serde_json::Value>,
    /// Always greyed out, or while the field with this id has this value
    disabled: bool,
    disabled_by: Option<(String, serde_json::Value)>,
}

/// One type-in field per item, each with a remove button, and a button to add one. With `programs`, names are
/// completed from $PATH, and names that aren't there are marked red with a warning sign.
fn list_field(items: &[String], add: &str, are_programs: bool, changed: impl Fn() + Clone + 'static) -> Field {
    let root = vbox(4);
    root.add_css_class("list");
    let rows = vbox(4);
    root.append(&rows);
    let entries: Entries = Default::default();
    let add_row = {
        let (rows, entries) = (rows.clone(), entries.clone());
        Rc::new(move |text: &str| -> gtk4::Entry {
            let (item, row, e) = if are_programs {
                let p = ProgramEntry::new(text);
                (p.root, p.row, p.entry)
            } else {
                let (row, e) = (hbox(8), gtk4::Entry::builder().text(text).hexpand(true).build());
                vim_entry(&e);
                row.append(&e);
                (row.clone(), row, e)
            };
            let remove = gtk4::Button::with_label("\u{f0156}");
            remove.add_css_class("remove");
            remove.set_tooltip_text(Some("Remove"));
            row.append(&remove);
            let c = changed.clone();
            e.connect_changed(move |_| c());
            let (list, all, c, it, en) = (rows.clone(), entries.clone(), changed.clone(), item.clone(), e.clone());
            remove.connect_clicked(move |_| {
                list.remove(&it);
                all.borrow_mut().retain(|x| x != &en);
                c();
            });
            rows.append(&item);
            entries.borrow_mut().push(e.clone());
            e
        })
    };
    for t in items {
        add_row(t);
    }
    let replace: Replace = {
        let (rows, entries, add_row) = (rows.clone(), entries.clone(), add_row.clone());
        Rc::new(move |items: &[String]| {
            while let Some(child) = rows.first_child() {
                rows.remove(&child);
            }
            entries.borrow_mut().clear();
            for t in items {
                add_row(t);
            }
        })
    };
    let plus = button(&format!("\u{f0415}  {add}"));
    plus.add_css_class("add");
    plus.connect_clicked(move |_| {
        let e = add_row("");
        e.grab_focus();
        // Adding was the choice to type
        e.set_editable(true);
    });
    root.append(&plus);
    Field::List(root, entries, replace)
}

/// The help text of a field, followed by its default, broken into short lines
pub(super) fn tooltip(f: &serde_json::Value) -> Option<String> {
    let help = f["help"].as_str()?;
    let d = &f["default"];
    let default = match f["type"].as_str()? {
        "text" => f["placeholder"].as_str().filter(|p| !p.is_empty()).map(str::to_owned),
        "switch" => d.as_bool().map(|on| if on { "on" } else { "off" }.to_owned()),
        "slider" => {
            Some(if *d == false { "off".into() } else { format!("{} {}", d, f["unit"].as_str().unwrap_or_default()) })
        }
        "list" => d.as_array().map(|l| {
            let items: Vec<&str> = l.iter().filter_map(|x| x.as_str()).collect();
            if items.is_empty() { "none".into() } else { items.join(", ") }
        }),
        _ => d.as_str().map(str::to_owned),
    };
    let text = match default {
        Some(d) => format!("{help}\n\nDefault: {d}"),
        None => help.to_owned(),
    };
    Some(text.lines().map(|l| wrap(l, 50)).collect::<Vec<_>>().join("\n"))
}

/// Breaks a line into lines of at most `width` characters, at spaces
fn wrap(line: &str, width: usize) -> String {
    let mut out = String::new();
    let mut len = 0;
    for word in line.split(' ') {
        if len > 0 && len + 1 + word.chars().count() > width {
            out.push('\n');
            len = 0;
        } else if len > 0 {
            out.push(' ');
            len += 1;
        }
        out.push_str(word);
        len += word.chars().count();
    }
    out
}

/// A slider with its value beside it. With "can_be_off", a right-click or Enter turns it off and on again; moving it
/// turns it back on.
fn slider_field(f: &serde_json::Value, changed: impl Fn() + Clone + 'static) -> Field {
    let (min, max) = (f["min"].as_f64().unwrap_or(0.0), f["max"].as_f64().unwrap_or(100.0));
    let scale = gtk4::Scale::with_range(gtk4::Orientation::Horizontal, min, max, f["step"].as_f64().unwrap_or(1.0));
    scale.add_css_class(USES_ARROWS);
    scale.set_size_request(200, -1);
    let off = Rc::new(Cell::new(f["value"] == false));
    scale.set_value(f["value"].as_f64().unwrap_or(f["default"].as_f64().unwrap_or(min)));
    let shown = label("", "slider-value");
    shown.set_width_chars(5);
    shown.set_xalign(1.0);
    let control = hbox(8);
    control.append(&scale);
    control.append(&shown);
    let unit = f["unit"].as_str().unwrap_or_default().to_owned();
    let show: Rc<dyn Fn()> = {
        let (scale, shown, control, off) = (scale.clone(), shown.clone(), control.clone(), off.clone());
        Rc::new(move || {
            shown.set_label(&if off.get() { "off".into() } else { format!("{:.0} {unit}", scale.value()) });
            if off.get() { control.add_css_class("off") } else { control.remove_css_class("off") }
        })
    };
    show();
    let (o, s, c) = (off.clone(), show.clone(), changed.clone());
    scale.connect_value_changed(move |_| {
        o.set(false);
        s();
        c();
    });
    if f["can_be_off"].as_bool() == Some(true) {
        let toggle = {
            let (off, show) = (off.clone(), show.clone());
            move || {
                off.set(!off.get());
                show();
                changed();
            }
        };
        // The slider claims every click on itself, so the row takes right-clicks before it does
        let click = gtk4::GestureClick::builder()
            .button(gtk4::gdk::BUTTON_SECONDARY)
            .propagation_phase(gtk4::PropagationPhase::Capture)
            .build();
        let t = toggle.clone();
        click.connect_pressed(move |g, _, _, _| {
            g.set_state(gtk4::EventSequenceState::Claimed);
            t();
        });
        control.add_controller(click);
        let keys = gtk4::EventControllerKey::new();
        keys.connect_key_pressed(move |_, k, _, _| {
            if matches!(k, gtk4::gdk::Key::Return | gtk4::gdk::Key::KP_Enter) {
                toggle();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        scale.add_controller(keys);
    }
    Field::Slider(control, scale, off, show)
}

/// The pages with a switcher if there are several, a save button, and in `restore` a button that puts every
/// setting back to its default
fn settings_pages(ctx: &Rc<Ctx>, p: &gtk4::Box, pages: Vec<serde_json::Value>, restore: Option<&gtk4::Box>) {
    // Held for 2 s, so that a stray click can't undo every setting; set once all settings exist
    let (restore_hook, restore_now) = hook();
    if let Some(place) = restore {
        let b = hold_button("\u{f099b}  Restore defaults", 2.0, restore_now);
        b.set_tooltip_text(Some(
            "Hold for 2 s (mouse, Enter or Space): puts every\nsetting back to its default and saves",
        ));
        b.add_css_class("restore");
        b.set_valign(gtk4::Align::Center);
        place.append(&b);
    }
    let stack = gtk4::Stack::new();
    stack.set_vhomogeneous(false);
    let titles: Vec<String> = pages.iter().map(|x| x["title"].as_str().unwrap_or_default().to_owned()).collect();
    // "Page 2/5" on the left, the page's name between the arrows
    let count = titles.len();
    // A single page (like the workspaces in the display drop-down) needs no switcher
    let last = if count > 1 { SETTINGS_PAGE.get().min(count - 1) } else { 0 };
    if count > 1 {
        let place: Rc<RefCell<Option<gtk4::Label>>> = Default::default();
        let (st, pl) = (stack.clone(), place.clone());
        let pick = Stepper::new(p, "Page", move |i| {
            SETTINGS_PAGE.set(i);
            st.set_visible_child_name(&i.to_string());
            if let Some(t) = pl.borrow().as_ref() {
                t.set_label(&format!("Page {}/{count}", i + 1));
            }
        });
        pick.set(titles.clone(), last);
        pick.title().set_label(&format!("Page {}/{count}", last + 1));
        *place.borrow_mut() = Some(pick.title().clone());
    }

    // Runs after every change; set once all settings exist
    let (refresh, changed) = hook();
    let mut settings: Vec<Setting> = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        let page_box = vbox(6);
        // Each heading starts a card that holds the settings below it
        let mut box_ = page_box.clone();
        for f in page["fields"].as_array().into_iter().flatten() {
            let text = f["label"].as_str().unwrap_or_default();
            let kind = f["type"].as_str().unwrap_or_default();
            if kind == "heading" {
                page_box.append(&label(text, "section"));
                box_ = vbox(8);
                box_.add_css_class("group");
                page_box.append(&box_);
                continue;
            }
            let row = hbox(12);
            let title = setting_title(text);
            row.append(&title);
            let field = match kind {
                "switch" => {
                    let s = gtk4::Switch::builder()
                        .valign(gtk4::Align::Center)
                        .active(f["value"].as_bool().unwrap_or(false))
                        .build();
                    let c = changed.clone();
                    s.connect_active_notify(move |_| c());
                    row.append(&s);
                    Field::Switch(s)
                }
                "list" => {
                    let items: Vec<String> = f["value"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|o| o.as_str().map(str::to_owned))
                        .collect();
                    let field = list_field(
                        &items,
                        f["add"].as_str().unwrap_or("Add"),
                        f["complete"].as_str() == Some("programs"),
                        changed.clone(),
                    );
                    // A list under its own heading needs no name of its own; else its name starts a part of the card
                    if !text.is_empty() {
                        title.add_css_class("subsection");
                        box_.append(&row);
                    }
                    box_.append(&field.widget());
                    field
                }
                "slider" => {
                    let field = slider_field(f, changed.clone());
                    row.append(&field.widget());
                    field
                }
                "choice" => {
                    let options: Vec<String> = f["options"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|o| o.as_str().map(str::to_owned))
                        .collect();
                    let c = changed.clone();
                    // The stepper brings its own title
                    let s = Stepper::new(&box_, text, move |_| c());
                    let at = options.iter().position(|o| Some(o.as_str()) == f["value"].as_str()).unwrap_or(0);
                    s.set(options.clone(), at);
                    Field::Choice(s, options)
                }
                _ => {
                    let value = f["value"].as_str().unwrap_or_default();
                    let e = if f["complete"].as_str() == Some("programs") {
                        let p = ProgramEntry::new(value);
                        // Same width as the other fields, instead of taking leftover space next to the name
                        p.root.set_hexpand(false);
                        row.append(&p.root);
                        p.entry
                    } else {
                        let e = gtk4::Entry::builder().text(value).build();
                        vim_entry(&e);
                        row.append(&e);
                        e
                    };
                    e.set_placeholder_text(f["placeholder"].as_str());
                    e.set_width_chars(26);
                    let c = changed.clone();
                    e.connect_changed(move |_| c());
                    Field::Text(e)
                }
            };
            let title = match &field {
                Field::Choice(s, _) => s.title().clone(),
                Field::List(..) => title,
                _ => {
                    box_.append(&row);
                    title
                }
            };
            if let Some(help) = tooltip(f) {
                title.set_tooltip_text(Some(&help));
                field.widget().set_tooltip_text(Some(&help));
            }
            let value = field.value();
            settings.push(Setting {
                id: f["id"].as_str().unwrap_or_default().to_owned(),
                field,
                title,
                default: f.get("default").cloned().unwrap_or(serde_json::Value::Null),
                saved: RefCell::new(value),
                disabled: f["disabled"].as_bool().unwrap_or(false),
                disabled_by: match &f["disabled_by"] {
                    serde_json::Value::String(id) => Some((id.clone(), true.into())),
                    serde_json::Value::Object(o) => o
                        .get("id")
                        .and_then(|i| i.as_str())
                        .map(|i| (i.to_owned(), o.get("value").cloned().unwrap_or(true.into()))),
                    _ => None,
                },
            });
        }
        stack.add_named(&page_box, Some(&i.to_string()));
    }
    stack.set_visible_child_name(&last.to_string());
    // As much as the smallest screen allows next to the rest of the drop-down; longer pages scroll
    let scroll = scroll(&stack, settings_height());
    p.append(&scroll);

    let save = button("Save");
    p.append(&save);
    let system = button("Apply system changes…");
    system.set_visible(false);
    p.append(&system);
    let note = note(p);

    let settings = Rc::new(settings);
    let (all, sv, n) = (settings.clone(), save.clone(), note.clone());
    let update: Rc<dyn Fn()> = Rc::new(move || {
        let mut dirty = 0;
        for s in all.iter() {
            let v = s.field.value();
            // At its default the value is grey; set here, the name is highlighted
            let default = !s.default.is_null() && v == s.default;
            if default {
                s.field.widget().add_css_class("default")
            } else {
                s.field.widget().remove_css_class("default")
            }
            if !s.default.is_null() && !default {
                s.title.add_css_class("changed")
            } else {
                s.title.remove_css_class("changed")
            }
            dirty += (v != *s.saved.borrow()) as usize;
            let off = s.disabled
                || s.disabled_by
                    .as_ref()
                    .is_some_and(|(by, when)| all.iter().any(|o| &o.id == by && o.field.value() == *when));
            s.field.widget().set_sensitive(!off);
            s.title.set_sensitive(!off);
        }
        sv.set_sensitive(dirty > 0);
        sv.set_label(
            match dirty {
                0 => "Nothing to save".into(),
                1 => "Save 1 change".into(),
                d => format!("Save {d} changes"),
            }
            .as_str(),
        );
        if dirty > 0 {
            n.set_visible(false);
        }
    });
    *refresh.borrow_mut() = Some(update.clone());
    update();

    let (n, sys, all, up) = (note.clone(), system.clone(), settings.clone(), update.clone());
    let save_now: Rc<dyn Fn()> = Rc::new(move || {
        let values: serde_json::Map<String, serde_json::Value> =
            all.iter().map(|s| (s.id.clone(), s.field.value())).collect();
        n.set_label("Saving…");
        n.set_visible(true);
        let (n, sys, all, up) = (n.clone(), sys.clone(), all.clone(), up.clone());
        glib::spawn_future_local(async move {
            let reply = crate::settings::run("save", Some(serde_json::Value::Object(values).to_string()))
                .await
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).map_err(|e| e.to_string()));
            match reply {
                Ok(r) if r["ok"].as_bool() == Some(true) => {
                    for s in all.iter() {
                        *s.saved.borrow_mut() = s.field.value();
                    }
                    up();
                    sys.set_visible(r["system"].as_bool().unwrap_or(false));
                    n.set_label(r["message"].as_str().unwrap_or_default());
                    n.set_visible(true);
                }
                Ok(r) => n.set_label(r["message"].as_str().unwrap_or("Couldn't save")),
                Err(e) => n.set_label(&format!("Couldn't save: {e}")),
            }
        });
    });
    let s = save_now.clone();
    save.connect_clicked(move |_| s());
    let (all, n) = (settings.clone(), note.clone());
    *restore_hook.borrow_mut() = Some(Rc::new(move || {
        for s in all.iter().filter(|s| !s.default.is_null()) {
            s.field.set(&s.default);
        }
        update();
        if all.iter().any(|s| s.field.value() != *s.saved.borrow()) {
            save_now();
        } else {
            n.set_label("Everything is at its default already.");
            n.set_visible(true);
        }
    }));
    let (c, n) = (ctx.clone(), note);
    system.connect_clicked(move |b| {
        b.set_visible(false);
        run(&c, &n, "Opening a terminal…", async move { crate::settings::run("apply-system", None).await.map(drop) });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tooltips_name_the_default_in_short_lines() {
        let f = serde_json::json!({"type": "slider", "help": "Stay awake while the graphics card works harder than this, averaged over a second", "default": 30, "unit": "%"});
        let t = tooltip(&f).unwrap();
        assert!(t.ends_with("\n\nDefault: 30 %"));
        assert!(t.lines().all(|l| l.chars().count() <= 50));
        let off = serde_json::json!({"type": "slider", "help": "x", "default": false});
        assert!(tooltip(&off).unwrap().ends_with("Default: off"));
        let list = serde_json::json!({"type": "list", "help": "x", "default": []});
        assert!(tooltip(&list).unwrap().ends_with("Default: none"));
        assert_eq!(wrap("aaa bbb ccc", 7), "aaa bbb\nccc");
    }
}
