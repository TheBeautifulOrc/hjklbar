//! A choice from many options: a button that opens a list with a search field.
use super::{hbox, label, vbox, vim_entry};
use gtk4::{glib, pango, prelude::*};
use std::cell::RefCell;
use std::rc::Rc;

/// Search fields have this class: while typing in one, Up and Down go through its list (bar.rs)
pub const SEARCHES: &str = "searches";

/// What can be picked: the value and how it is shown
pub type Choices = Rc<Vec<(String, String)>>;

/// Where the options that fit `text` are, best first: a value written exactly like it (like "de"), names that start
/// with it, names with a word that does, then the rest. Several words may be in any order.
pub fn search(choices: &[(String, String)], text: &str) -> Vec<usize> {
    let text = text.trim().to_lowercase();
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut found: Vec<(u8, usize)> = choices
        .iter()
        .enumerate()
        .filter_map(|(i, (value, name))| {
            let (value, name) = (value.to_lowercase(), name.to_lowercase());
            if !words.iter().all(|w| name.contains(w) || value.contains(w)) {
                return None;
            }
            let starts = |w: &&str| name.split(|c: char| !c.is_alphanumeric()).any(|part| part.starts_with(*w));
            let rank = match () {
                _ if text.is_empty() => 0,
                _ if value == text => 0,
                _ if name.starts_with(&text) => 1,
                _ if words.iter().all(starts) => 2,
                _ => 3,
            };
            Some((rank, i))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, i)| i).collect()
}

/// The button shows the picked option. Opened, the search field below it takes the typing right away; Up/Down or
/// the keys of `ProgramEntry` (Ctrl+J/Ctrl+K and so on) go through the list, Enter or a click takes an option, Esc keeps the old one.
#[derive(Clone)]
pub struct SearchChoice {
    pub button: gtk4::Button,
    /// The search field and the list, to put below the button
    pub list: gtk4::Box,
    shown: gtk4::Label,
    value: Rc<RefCell<String>>,
    choices: Choices,
}

impl SearchChoice {
    pub fn new(choices: Choices, value: &str, changed: impl Fn() + 'static) -> Self {
        let shown = label("", "");
        shown.set_hexpand(true);
        shown.set_width_chars(26);
        shown.set_max_width_chars(26);
        let inside = hbox(6);
        inside.append(&shown);
        inside.append(&label("\u{f0140}", "arrow"));
        let button = gtk4::Button::builder().child(&inside).build();
        // All the same width; otherwise the label inside would make it take the room next to the name
        button.set_hexpand(false);
        button.add_css_class("search");
        // A click would take the focus from the search field, which closes the list, and then open it again
        button.set_focus_on_click(false);

        let entry = gtk4::Entry::builder().placeholder_text("Type to search").build();
        entry.add_css_class(SEARCHES);
        vim_entry(&entry);
        let names = gtk4::StringList::new(&[]);
        let picked = gtk4::SingleSelection::new(Some(names.clone()));
        let view = gtk4::ListView::builder()
            .model(&picked)
            .factory(&rows())
            .single_click_activate(true)
            // The search field keeps the focus; losing it closes the list
            .can_focus(false)
            .build();
        let scrolled = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .min_content_height(220)
            .max_content_height(220)
            .overlay_scrolling(false)
            .css_classes(["scroll"])
            .child(&view)
            .build();
        let nothing = label("Nothing found", "dim");
        let hint = label("Ctrl+J/K or arrows pick, Enter takes, Esc closes", "suggest");
        let list = vbox(6);
        list.add_css_class("search-list");
        list.set_visible(false);
        for w in [entry.upcast_ref::<gtk4::Widget>(), scrolled.upcast_ref(), nothing.upcast_ref(), hint.upcast_ref()] {
            list.append(w);
        }

        let s = SearchChoice { button, list, shown, value: Default::default(), choices };
        s.set(value);

        // Which options the list shows
        let found: Rc<RefCell<Vec<usize>>> = Default::default();
        let fill = {
            let (s, found, view, picked) = (s.clone(), found.clone(), view.clone(), picked.clone());
            move |text: &str| {
                let hits = search(&s.choices, text);
                let labels: Vec<&str> = hits.iter().map(|i| s.choices[*i].1.as_str()).collect();
                names.splice(0, names.n_items(), &labels);
                scrolled.set_visible(!hits.is_empty());
                nothing.set_visible(hits.is_empty());
                // Without a search, start at the current option
                let now = s.value.borrow();
                let at = if text.trim().is_empty() { hits.iter().position(|i| s.choices[*i].0 == *now) } else { None };
                let any = !hits.is_empty();
                *found.borrow_mut() = hits;
                if any {
                    let at = at.unwrap_or(0) as u32;
                    picked.set_selected(at);
                    view.scroll_to(at, gtk4::ListScrollFlags::NONE, None);
                }
            }
        };
        let f = fill.clone();
        entry.connect_changed(move |e| {
            if e.is_editable() {
                f(&e.text())
            }
        });
        let (s2, e) = (s.clone(), entry.clone());
        s.button.connect_clicked(move |_| {
            if s2.list.is_visible() {
                e.set_editable(false);
                return;
            }
            e.set_text("");
            s2.list.set_visible(true);
            e.grab_focus();
            e.set_editable(true);
            fill("");
            // Once it has its place: scroll the drop-down so that the whole list can be seen
            let list = s2.list.clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(60), move || {
                if let Some(v) = list.ancestor(gtk4::Viewport::static_type()).and_downcast::<gtk4::Viewport>() {
                    v.scroll_to(&list, None);
                }
            });
        });
        // Every way to stop typing closes the list: Esc (bar.rs), taking an option, going elsewhere
        let (list, button) = (s.list.clone(), s.button.clone());
        entry.connect_notify_local(Some("editable"), move |e, _| {
            if !e.is_editable() && list.is_visible() {
                if e.has_focus() || e.focus_child().is_some() {
                    button.grab_focus();
                }
                list.set_visible(false);
            }
        });
        let take = {
            let (s, e, found, changed) = (s.clone(), entry.clone(), found.clone(), Rc::new(changed));
            move |at: u32| {
                let Some(i) = found.borrow().get(at as usize).copied() else { return };
                let value = s.choices[i].0.clone();
                let new = *s.value.borrow() != value;
                s.set(&value);
                e.set_editable(false);
                if new {
                    changed();
                }
            }
        };
        let t = take.clone();
        view.connect_activate(move |_, at| t(at));
        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        keys.connect_key_pressed(move |_, k, _, m| {
            use gtk4::gdk::{Key, ModifierType};
            let ctrl = m.contains(ModifierType::CONTROL_MASK);
            let (at, n) = (picked.selected(), picked.n_items());
            let to = match k {
                Key::Return | Key::KP_Enter => {
                    take(at);
                    return glib::Propagation::Stop;
                }
                Key::Down => at + 1,
                Key::Up => at.saturating_sub(1),
                Key::Page_Down => at + 7,
                Key::Page_Up => at.saturating_sub(7),
                Key::j | Key::l | Key::n if ctrl => at + 1,
                Key::k | Key::h | Key::p if ctrl => at.saturating_sub(1),
                _ => return glib::Propagation::Proceed,
            };
            if n > 0 {
                let to = to.min(n - 1);
                picked.set_selected(to);
                view.scroll_to(to, gtk4::ListScrollFlags::NONE, None);
            }
            glib::Propagation::Stop
        });
        entry.add_controller(keys);
        s
    }
    pub fn value(&self) -> String {
        self.value.borrow().clone()
    }
    /// Shows `value`; one that isn't among the options is shown as it is
    pub fn set(&self, value: &str) {
        self.shown.set_label(self.choices.iter().find(|c| c.0 == value).map_or(value, |c| c.1.as_str()));
        *self.value.borrow_mut() = value.to_owned();
    }
}

/// Makes the list's rows: one label each
fn rows() -> gtk4::SignalListItemFactory {
    let factory = gtk4::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        if let Some(item) = item.downcast_ref::<gtk4::ListItem>() {
            let l = label("", "");
            l.set_ellipsize(pango::EllipsizeMode::End);
            item.set_child(Some(&l));
        }
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk4::ListItem>() else { return };
        let text = item.item().and_downcast::<gtk4::StringObject>().map(|s| s.string());
        if let (Some(l), Some(text)) = (item.child().and_downcast::<gtk4::Label>(), text) {
            l.set_label(&text);
        }
    });
    factory
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn best_matches_come_first() {
        let list = [
            ("dk", "Danish"),
            ("us(de_se_fi)", "English (US, with German letters)"),
            ("de", "German"),
            ("at", "German (Austria)"),
            ("de(nodeadkeys)", "German (no dead keys)"),
            ("dz(azerty-deadkeys)", "Kabyle (AZERTY, with dead keys)"),
        ]
        .map(|(v, n)| (v.to_owned(), n.to_owned()));
        let found = |text: &str| search(&list, text).iter().map(|i| list[*i].0.as_str()).collect::<Vec<_>>();
        assert_eq!(found("de")[0], "de");
        assert_eq!(found("Ger"), ["de", "at", "de(nodeadkeys)", "us(de_se_fi)"]);
        assert_eq!(found("dead german"), ["de(nodeadkeys)"]);
        assert_eq!(found("AUSTRIA"), ["at"]);
        assert_eq!(found("  ").len(), list.len());
        assert!(found("klingon").is_empty());
    }

    /// Needs a screen, so it only runs with: cargo test -- --ignored
    #[test]
    #[ignore]
    fn opens_searches_and_takes() {
        use gtk4::gdk::{Key, ModifierType};
        gtk4::init().unwrap();
        let wait = |ms| {
            let done = Rc::new(std::cell::Cell::new(false));
            let d = done.clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || d.set(true));
            while !done.get() {
                glib::MainContext::default().iteration(true);
            }
        };
        let list = [("de", "German"), ("fr", "French"), ("at", "German (Austria)"), ("us", "English (US)")];
        let choices: Choices = Rc::new(list.map(|(v, n)| (v.to_owned(), n.to_owned())).into());
        let changes = Rc::new(std::cell::Cell::new(0));
        let c = changes.clone();
        let s = SearchChoice::new(choices, "fr", move || c.set(c.get() + 1));
        let all = vbox(6);
        all.append(&s.button);
        all.append(&s.list);
        let window = gtk4::Window::builder().title("searchtest").child(&all).build();
        window.present();
        wait(400);
        let entry = s.list.first_child().and_downcast::<gtk4::Entry>().unwrap();
        let press = |k: Key, m: ModifierType| {
            for c in entry.observe_controllers().snapshot() {
                if let Ok(c) = c.downcast::<gtk4::EventControllerKey>()
                    && c.propagation_phase() == gtk4::PropagationPhase::Capture
                {
                    c.emit_by_name::<bool>("key-pressed", &[&glib::translate::IntoGlib::into_glib(k), &0u32, &m]);
                }
            }
        };
        let none = ModifierType::empty();

        // Opened, it takes typing; the best match is picked; Enter takes it
        s.button.emit_clicked();
        wait(200);
        assert!(s.list.is_visible() && entry.is_editable());
        entry.set_text("ger");
        press(Key::Return, none);
        assert_eq!((s.value().as_str(), changes.get(), s.list.is_visible()), ("de", 1, false));
        // Down and Ctrl+J go on from the current option, Up goes back
        s.button.emit_clicked();
        wait(100);
        assert_eq!(entry.text(), "");
        press(Key::Down, none);
        press(Key::j, ModifierType::CONTROL_MASK);
        press(Key::Up, none);
        press(Key::l, ModifierType::CONTROL_MASK);
        press(Key::h, ModifierType::CONTROL_MASK);
        press(Key::Return, none);
        assert_eq!((s.value().as_str(), changes.get()), ("fr", 2));
        // Esc (bar.rs ends the typing) keeps the option, and so does Enter without a match
        s.button.emit_clicked();
        wait(100);
        entry.set_text("klingon");
        press(Key::Down, none);
        press(Key::Return, none);
        assert!(s.list.is_visible());
        entry.set_editable(false);
        assert_eq!((s.value().as_str(), changes.get(), s.list.is_visible()), ("fr", 2, false));
        // A click on the button closes it again; it must not take the focus first, which would close it, too
        assert!(!s.button.gets_focus_on_click());
        s.button.emit_clicked();
        s.button.emit_clicked();
        assert!(!s.list.is_visible());
        // An unknown value is shown as it is
        s.set("xx");
        assert_eq!((s.value().as_str(), s.shown.label().as_str()), ("xx", "xx"));
        window.destroy();
    }
}
