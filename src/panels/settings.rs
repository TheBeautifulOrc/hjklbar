//! This machine's settings, as pages of fields described by the settings program.
use super::{note, run};
use crate::ctx::Ctx;
use crate::settings::{Page, Spec};
use crate::widgets::*;
use gtk4::{glib, prelude::*};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Width of the settings drop-down in pixels: every label and value in full; check this when adding settings
const SETTINGS_WIDTH: i32 = 560;

thread_local! {
    /// The settings page that was open last, shown again when the drop-down reopens
    static SETTINGS_PAGE: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn settings(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    // The title, and on its right the restore button once the settings are there
    let header = hbox(8);
    heading(&header, "Settings").set_hexpand(true);
    p.append(&header);
    p.set_width_request(SETTINGS_WIDTH);
    let loading = label("Loading…", "dim");
    p.append(&loading);
    let (c, w) = (ctx.clone(), p.downgrade());
    glib::spawn_future_local(async move {
        let pages = crate::settings::pages().await;
        let Some(p) = w.upgrade() else { return };
        p.remove(&loading);
        match pages {
            // A page with a "place" belongs in another drop-down
            Ok(pages) => pages_view(&c, &p, pages.into_iter().filter(|page| page.place.is_none()).collect(), &header),
            Err(e) => p.append(&label(&format!("Couldn't read the settings: {e}"), "dim")),
        }
    });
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

/// The control of a setting
enum Field {
    Text(gtk4::Entry),
    Switch(gtk4::Switch),
    Choice(Stepper, Vec<String>),
    Search(SearchChoice),
    /// The list and its fields, and a function that replaces the items
    List(gtk4::Box, Entries, Replace),
    /// The slider with its value, whether it is turned off, and a function that shows that
    Slider(gtk4::Box, gtk4::Scale, Rc<Cell<bool>>, Rc<dyn Fn()>),
}

impl Field {
    fn value(&self) -> Value {
        match self {
            Field::Text(e) => e.text().to_string().into(),
            Field::Switch(s) => s.is_active().into(),
            Field::Choice(s, options) => options.get(s.index()).cloned().unwrap_or_default().into(),
            Field::Search(s) => s.value().into(),
            Field::List(_, entries, _) => entries
                .borrow()
                .iter()
                .map(|e| e.text().trim().to_owned())
                .filter(|t| !t.is_empty())
                .map(Value::from)
                .collect(),
            Field::Slider(_, _, off, _) if off.get() => false.into(),
            Field::Slider(_, s, ..) => (s.value().round() as i64).into(),
        }
    }
    /// Shows `v`, a value as `value` gives it
    fn set(&self, v: &Value) {
        match self {
            Field::Text(e) => e.set_text(v.as_str().unwrap_or_default()),
            Field::Switch(s) => s.set_active(v.as_bool().unwrap_or(false)),
            Field::Choice(s, options) => s.set(options.clone(), position(options, v)),
            Field::Search(s) => s.set(v.as_str().unwrap_or_default()),
            Field::List(_, _, replace) => replace(&Spec::items(v)),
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
            Field::Search(s) => s.button.clone().upcast(),
            Field::List(b, ..) | Field::Slider(b, ..) => b.clone().upcast(),
        }
    }
}

/// Where `v` is among `options`; the first if it isn't
fn position(options: &[String], v: &Value) -> usize {
    options.iter().position(|o| v == o.as_str()).unwrap_or(0)
}

/// A setting: what the program said about it, its control and name, and the value last saved
struct Setting {
    spec: Spec,
    field: Field,
    title: gtk4::Label,
    saved: RefCell<Value>,
}

impl Setting {
    fn at_default(&self) -> bool {
        !self.spec.default.is_null() && self.field.value() == self.spec.default
    }
}

/// Shows a choice: its options and value, grey at its default, and its help. Also used by the display drop-down.
pub(super) fn show_choice(s: &Stepper, spec: &Spec) {
    s.set(spec.options.clone(), position(&spec.options, &spec.value));
    let root = s.root();
    if spec.value == spec.default {
        root.add_css_class("default")
    } else {
        root.remove_css_class("default")
    }
    root.set_tooltip_text(tooltip(spec).as_deref());
}

/// The help text of a field, followed by its default, broken into short lines
fn tooltip(spec: &Spec) -> Option<String> {
    let help = spec.help.as_deref()?;
    let d = &spec.default;
    let default = match spec.kind.as_str() {
        "text" => spec.placeholder.clone().filter(|p| !p.is_empty()),
        "switch" => d.as_bool().map(|on| if on { "on" } else { "off" }.to_owned()),
        "slider" => Some(if *d == false { "off".into() } else { format!("{d} {}", spec.unit) }),
        "list" => d.as_array().map(|_| {
            let items = Spec::items(d);
            if items.is_empty() { "none".into() } else { items.join(", ") }
        }),
        "search" => d.as_str().map(|d| spec.choices.iter().find(|c| c.value == d).map_or(d, |c| &c.label).to_owned()),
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

/// One type-in field per item, each with a remove button, and a button to add one. With `programs`, names are
/// completed from $PATH, and names that aren't there are marked red with a warning sign.
fn list_field(items: &[String], add: &str, programs: bool, changed: impl Fn() + Clone + 'static) -> Field {
    let root = vbox(4);
    root.add_css_class("list");
    let rows = vbox(4);
    root.append(&rows);
    let entries: Entries = Default::default();
    let (r, all) = (rows.clone(), entries.clone());
    let add_row = Rc::new(move |text: &str| -> gtk4::Entry {
        let (item, row, e) = if programs {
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
        let (rows, entries, c, it, en) = (r.clone(), all.clone(), changed.clone(), item.clone(), e.clone());
        remove.connect_clicked(move |_| {
            rows.remove(&it);
            entries.borrow_mut().retain(|x| x != &en);
            c();
        });
        r.append(&item);
        all.borrow_mut().push(e.clone());
        e
    });
    for t in items {
        add_row(t);
    }
    let (all, refill) = (entries.clone(), add_row.clone());
    let replace: Replace = Rc::new(move |items: &[String]| {
        while let Some(child) = rows.first_child() {
            rows.remove(&child);
        }
        all.borrow_mut().clear();
        items.iter().for_each(|t| drop(refill(t)));
    });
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

/// A slider with its value beside it. With `can_be_off`, a right-click or Enter turns it off and on again; moving it
/// turns it back on.
fn slider_field(spec: &Spec, changed: impl Fn() + Clone + 'static) -> Field {
    let min = spec.min.unwrap_or(0.0);
    let (max, step) = (spec.max.unwrap_or(100.0), spec.step.unwrap_or(1.0));
    let scale = gtk4::Scale::with_range(gtk4::Orientation::Horizontal, min, max, step);
    scale.add_css_class(USES_ARROWS);
    scale.set_size_request(200, -1);
    let off = Rc::new(Cell::new(spec.value == false));
    scale.set_value(spec.value.as_f64().or(spec.default.as_f64()).unwrap_or(min));
    let shown = label("", "slider-value");
    shown.set_width_chars(5);
    shown.set_xalign(1.0);
    let control = hbox(8);
    control.append(&scale);
    control.append(&shown);
    let (unit, s, c, o) = (spec.unit.clone(), scale.clone(), control.clone(), off.clone());
    let show: Rc<dyn Fn()> = Rc::new(move || {
        shown.set_label(&if o.get() { "off".into() } else { format!("{:.0} {unit}", s.value()) });
        if o.get() { c.add_css_class("off") } else { c.remove_css_class("off") }
    });
    show();
    let (o, s, c) = (off.clone(), show.clone(), changed.clone());
    scale.connect_value_changed(move |_| {
        o.set(false);
        s();
        c();
    });
    if spec.can_be_off {
        let (o, s) = (off.clone(), show.clone());
        let toggle = move || {
            o.set(!o.get());
            s();
            changed();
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

/// The control for `spec`, added to `card`: most go into a row beside the name, a choice brings its own name, a list
/// goes below its name, and a search opens its list below the row. Returns the control and the label that names it.
fn build_field(spec: &Spec, card: &gtk4::Box, changed: &(impl Fn() + Clone + 'static)) -> (Field, gtk4::Label) {
    let row = hbox(12);
    let title = setting_title(&spec.label);
    row.append(&title);
    let c = changed.clone();
    let field = match spec.kind.as_str() {
        "switch" => {
            let s = gtk4::Switch::builder().valign(gtk4::Align::Center).active(spec.value == true).build();
            s.connect_active_notify(move |_| c());
            row.append(&s);
            Field::Switch(s)
        }
        "choice" => {
            let s = Stepper::new(card, &spec.label, move |_| c());
            show_choice(&s, spec);
            return (Field::Choice(s.clone(), spec.options.clone()), s.title().clone());
        }
        "search" => {
            let choices: Choices = Rc::new(spec.choices.iter().map(|c| (c.value.clone(), c.label.clone())).collect());
            let s = SearchChoice::new(choices, spec.value.as_str().unwrap_or_default(), c);
            row.append(&s.button);
            card.append(&row);
            card.append(&s.list);
            return (Field::Search(s), title);
        }
        "list" => {
            let add = spec.add.as_deref().unwrap_or("Add");
            let field = list_field(&Spec::items(&spec.value), add, spec.completes_programs(), c);
            // A list under its own heading needs no name of its own; else its name starts a part of the card
            if !spec.label.is_empty() {
                title.add_css_class("subsection");
                card.append(&row);
            }
            card.append(&field.widget());
            return (field, title);
        }
        "slider" => {
            let field = slider_field(spec, c);
            row.append(&field.widget());
            field
        }
        _ => {
            let value = spec.value.as_str().unwrap_or_default();
            let e = if spec.completes_programs() {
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
            e.set_placeholder_text(spec.placeholder.as_deref());
            e.set_width_chars(26);
            e.connect_changed(move |_| c());
            Field::Text(e)
        }
    };
    card.append(&row);
    (field, title)
}

/// The pages with a switcher, a save button, and in `header` a button that puts every setting back to its default
fn pages_view(ctx: &Rc<Ctx>, p: &gtk4::Box, pages: Vec<Page>, header: &gtk4::Box) {
    // Held for 2 s, so that a stray click can't undo every setting; set once all settings exist
    let (restore_hook, restore_now) = hook();
    let restore = hold_button("\u{f099b}  Restore defaults", 2.0, restore_now);
    restore.set_tooltip_text(Some(
        "Hold for 2 s (mouse, Enter or Space): puts every\nsetting back to its default and saves",
    ));
    restore.add_css_class("restore");
    restore.set_valign(gtk4::Align::Center);
    header.append(&restore);

    let stack = gtk4::Stack::new();
    stack.set_vhomogeneous(false);
    // "Page 2/5" on the left, the page's name between the arrows
    let count = pages.len();
    let last = SETTINGS_PAGE.get().min(count.saturating_sub(1));
    let place: Rc<RefCell<Option<gtk4::Label>>> = Default::default();
    let (st, pl) = (stack.clone(), place.clone());
    let pick = Stepper::new(p, "Page", move |i| {
        SETTINGS_PAGE.set(i);
        st.set_visible_child_name(&i.to_string());
        if let Some(t) = pl.borrow().as_ref() {
            t.set_label(&format!("Page {}/{count}", i + 1));
        }
    });
    pick.set(pages.iter().map(|page| page.title.clone()).collect(), last);
    pick.title().set_label(&format!("Page {}/{count}", last + 1));
    *place.borrow_mut() = Some(pick.title().clone());

    // Runs after every change; set once all settings exist
    let (refresh, changed) = hook();
    let mut settings: Vec<Setting> = Vec::new();
    for (i, page) in pages.into_iter().enumerate() {
        let page_box = vbox(6);
        // Each heading starts a card that holds the settings below it
        let mut card = page_box.clone();
        for spec in page.fields {
            if spec.kind == "heading" {
                page_box.append(&label(&spec.label, "section"));
                card = vbox(8);
                card.add_css_class("group");
                page_box.append(&card);
                continue;
            }
            let (field, title) = build_field(&spec, &card, &changed);
            if let Some(help) = tooltip(&spec) {
                title.set_tooltip_text(Some(&help));
                field.widget().set_tooltip_text(Some(&help));
            }
            settings.push(Setting { saved: RefCell::new(field.value()), spec, field, title });
        }
        stack.add_named(&page_box, Some(&i.to_string()));
    }
    stack.set_visible_child_name(&last.to_string());
    // As much as the smallest screen allows next to the rest of the drop-down; longer pages scroll
    p.append(&scroll(&stack, settings_height()));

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
            let widget = s.field.widget();
            // At its default the value is grey; set here, the name is highlighted
            let default = s.at_default();
            if default {
                widget.add_css_class("default")
            } else {
                widget.remove_css_class("default")
            }
            let changed = !s.spec.default.is_null() && !default;
            if changed {
                s.title.add_css_class("changed")
            } else {
                s.title.remove_css_class("changed")
            }
            dirty += (s.field.value() != *s.saved.borrow()) as usize;
            let by = s.spec.disabled_by.as_ref();
            let off = s.spec.disabled
                || by.is_some_and(|by| all.iter().any(|o| o.spec.id == by.id && o.field.value() == by.value));
            widget.set_sensitive(!off);
            s.title.set_sensitive(!off);
        }
        sv.set_sensitive(dirty > 0);
        sv.set_label(&match dirty {
            0 => "Nothing to save".into(),
            1 => "Save 1 change".into(),
            d => format!("Save {d} changes"),
        });
        if dirty > 0 {
            n.set_visible(false);
        }
    });
    *refresh.borrow_mut() = Some(update.clone());
    update();

    let (all, up, n, sys) = (settings.clone(), update.clone(), note.clone(), system.clone());
    let save_now: Rc<dyn Fn()> = Rc::new(move || {
        let values = all.iter().map(|s| (s.spec.id.clone(), s.field.value())).collect();
        n.set_label("Saving…");
        n.set_visible(true);
        let (all, up, n, sys) = (all.clone(), up.clone(), n.clone(), sys.clone());
        glib::spawn_future_local(async move {
            match crate::settings::save(values).await {
                Ok(r) if r.ok => {
                    for s in all.iter() {
                        *s.saved.borrow_mut() = s.field.value();
                    }
                    up();
                    sys.set_visible(r.system);
                    n.set_label(&r.message);
                    n.set_visible(true);
                }
                Ok(r) => n.set_label(if r.message.is_empty() { "Couldn't save" } else { &r.message }),
                Err(e) => n.set_label(&format!("Couldn't save: {e}")),
            }
        });
    });
    let s = save_now.clone();
    save.connect_clicked(move |_| s());
    let (all, n) = (settings.clone(), note.clone());
    *restore_hook.borrow_mut() = Some(Rc::new(move || {
        for s in all.iter().filter(|s| !s.spec.default.is_null()) {
            s.field.set(&s.spec.default);
        }
        update();
        if all.iter().any(|s| s.field.value() != *s.saved.borrow()) {
            save_now();
        } else {
            n.set_label("Everything is at its default already.");
            n.set_visible(true);
        }
    }));
    let c = ctx.clone();
    system.connect_clicked(move |b| {
        b.set_visible(false);
        run(
            &c,
            &note,
            "Opening a terminal…",
            async move { crate::settings::run("apply-system", None).await.map(drop) },
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn spec(v: Value) -> Spec {
        serde_json::from_value(v).unwrap()
    }
    #[test]
    fn tooltips_name_the_default_in_short_lines() {
        let help = "Stay awake while the graphics card works harder than this, averaged over a second";
        let t =
            tooltip(&spec(serde_json::json!({"type": "slider", "help": help, "default": 30, "unit": "%"}))).unwrap();
        assert!(t.ends_with("\n\nDefault: 30 %"));
        assert!(t.lines().all(|l| l.chars().count() <= 50));
        let off = spec(serde_json::json!({"type": "slider", "help": "x", "default": false}));
        assert!(tooltip(&off).unwrap().ends_with("Default: off"));
        let list = spec(serde_json::json!({"type": "list", "help": "x", "default": []}));
        assert!(tooltip(&list).unwrap().ends_with("Default: none"));
        let search = spec(serde_json::json!({"type": "search", "help": "x", "default": "de",
            "choices": [{"value": "de", "label": "German"}]}));
        assert!(tooltip(&search).unwrap().ends_with("Default: German"));
        assert_eq!(wrap("aaa bbb ccc", 7), "aaa bbb\nccc");
    }
    #[test]
    fn fields_read_from_the_program() {
        let s = spec(serde_json::json!({"id": "x", "type": "slider", "min": 3, "max": 50, "can_be_off": true,
            "disabled_by": {"id": "y", "value": false}, "unknown": 1}));
        assert_eq!((s.min, s.max, s.can_be_off), (Some(3.0), Some(50.0), true));
        assert_eq!(s.disabled_by.unwrap().value, false);
        assert_eq!(position(&["a".into(), "b".into()], &"b".into()), 1);
    }
}
