//! Type-in fields: vim-like insert mode, and fields for program names with completion.
use super::{hbox, label, vbox};
use gtk4::{glib, pango, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Type-in fields work like in vim: moving onto one with h/j/k/l doesn't type. `i` starts typing (insert mode),
/// Esc (bar.rs) or Enter stops it, and so does leaving the field. A click also starts typing.
pub fn vim_entry<E: IsA<gtk4::Editable> + IsA<gtk4::Widget>>(e: &E) {
    e.set_editable(false);
    let w = e.clone().upcast::<gtk4::Widget>();
    e.connect_notify_local(Some("editable"), move |e, _| {
        if e.upcast_ref::<gtk4::Editable>().is_editable() {
            w.add_css_class("insert")
        } else {
            w.remove_css_class("insert")
        }
    });
    let click = gtk4::GestureClick::new();
    click.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let ed = e.clone().upcast::<gtk4::Editable>();
    click.connect_pressed(move |_, _, _, _| ed.set_editable(true));
    e.add_controller(click);
    // After the field has done what Enter does there (like connecting with a password)
    let ed = e.clone().upcast::<gtk4::Editable>();
    e.connect_local("activate", true, move |_| {
        ed.set_editable(false);
        None
    });
    let focus = gtk4::EventControllerFocus::new();
    let ed = e.clone().upcast::<gtk4::Editable>();
    focus.connect_leave(move |_| ed.set_editable(false));
    e.add_controller(focus);
}

/// Names of all programs in $PATH, sorted; read again after a minute
pub fn programs() -> Rc<Vec<String>> {
    thread_local! {
        static CACHE: RefCell<Option<(std::time::Instant, Rc<Vec<String>>)>> = const { RefCell::new(None) };
    }
    if let Some(list) =
        CACHE.with_borrow(|c| c.as_ref().filter(|(t, _)| t.elapsed().as_secs() < 60).map(|(_, l)| l.clone()))
    {
        return list;
    }
    let dirs = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default();
    let mut names: Vec<String> = dirs
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flatten()
        .flatten()
        .filter(|e| is_program(&e.path()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    names.dedup();
    let list = Rc::new(names);
    CACHE.with_borrow_mut(|c| *c = Some((std::time::Instant::now(), list.clone())));
    list
}

fn is_program(path: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Whether a command's first word is a program: a name in $PATH or a path to one
pub fn resolves(names: &[String], command: &str) -> bool {
    let word = command.split_whitespace().next().unwrap_or_default();
    if word.contains('/') {
        is_program(std::path::Path::new(word))
    } else {
        names.binary_search_by(|n| n.as_str().cmp(word)).is_ok()
    }
}

/// Up to `max` names that start with `text`, then names that contain it
pub fn matches(names: &[String], text: &str, max: usize) -> Vec<String> {
    let text = text.trim();
    if text.is_empty() {
        return Vec::new();
    }
    let starts = names.iter().filter(|n| n.starts_with(text) && *n != text);
    let contains = names.iter().filter(|n| !n.starts_with(text) && n.contains(text));
    starts.chain(contains).take(max).cloned().collect()
}

/// A type-in field for a program, or a command whose first word is one. While typing, programs from $PATH are
/// suggested below it, vim-like: Ctrl+J/Ctrl+L (or Ctrl+N) pick the next, Ctrl+K/Ctrl+H (or Ctrl+P) the previous,
/// Enter takes the picked one. A first word that isn't a program is red, with a warning sign.
pub struct ProgramEntry {
    /// The field with the warning sign and the suggestions below
    pub root: gtk4::Box,
    /// The line of the field; callers may add buttons to it
    pub row: gtk4::Box,
    pub entry: gtk4::Entry,
}

impl ProgramEntry {
    pub fn new(text: &str) -> Self {
        let (root, row) = (vbox(2), hbox(8));
        let warn = label("\u{f0026}", "warn");
        warn.set_tooltip_text(Some("Not found: no program of this name in $PATH"));
        let entry = gtk4::Entry::builder().text(text).hexpand(true).build();
        vim_entry(&entry);
        let suggestions = label("", "suggest");
        suggestions.set_ellipsize(pango::EllipsizeMode::None);
        suggestions.set_wrap(true);
        row.append(&warn);
        row.append(&entry);
        root.append(&row);
        root.append(&suggestions);

        let names = programs();
        let found: Rc<RefCell<Vec<String>>> = Default::default();
        let picked = Rc::new(Cell::new(0usize));
        let show = {
            let (line, found, picked) = (suggestions, found.clone(), picked.clone());
            move || {
                let f = found.borrow();
                line.set_visible(!f.is_empty());
                let names: Vec<String> = f
                    .iter()
                    .enumerate()
                    .map(|(i, n)| {
                        let n = glib::markup_escape_text(n);
                        if i == picked.get() { format!("<b><u>{n}</u></b>") } else { n.to_string() }
                    })
                    .collect();
                line.set_markup(&format!("{}   <small>Ctrl+J/K pick, Enter takes</small>", names.join("   ")));
            }
        };
        // The first word is the program; arguments after it stay
        let update = {
            let (found, picked, show) = (found.clone(), picked.clone(), show.clone());
            move |e: &gtk4::Entry| {
                let text = e.text();
                let unknown = !text.trim().is_empty() && !resolves(&names, &text);
                warn.set_visible(unknown);
                if unknown {
                    e.add_css_class("unresolved")
                } else {
                    e.remove_css_class("unresolved")
                }
                let typing_word = e.is_editable() && !text.trim_start().contains(' ');
                *found.borrow_mut() = if typing_word { matches(&names, &text, 6) } else { Vec::new() };
                picked.set(0);
                show();
            }
        };
        update(&entry);
        let u = update.clone();
        entry.connect_changed(move |e| u(e));
        entry.connect_notify_local(Some("editable"), move |e, _| update(e));

        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let e = entry.downgrade();
        keys.connect_key_pressed(move |_, k, _, m| {
            use gtk4::gdk::{Key, ModifierType};
            let n = found.borrow().len();
            if n == 0 {
                return glib::Propagation::Proceed;
            }
            let ctrl = m.contains(ModifierType::CONTROL_MASK);
            match k {
                Key::j | Key::l | Key::n if ctrl => picked.set((picked.get() + 1) % n),
                Key::k | Key::h | Key::p if ctrl => picked.set((picked.get() + n - 1) % n),
                Key::Return | Key::KP_Enter if !ctrl => {
                    let name = found.borrow()[picked.get()].clone();
                    if let Some(e) = e.upgrade() {
                        e.set_text(&name);
                        e.set_position(-1);
                    }
                    return glib::Propagation::Stop;
                }
                _ => return glib::Propagation::Proceed,
            }
            show();
            glib::Propagation::Stop
        });
        entry.add_controller(keys);
        ProgramEntry { root, row, entry }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn suggestions_start_with_the_text_first() {
        let names: Vec<String> =
            ["blender", "gopls", "ollama", "opencode", "openssl", "pacman"].map(String::from).into();
        assert_eq!(matches(&names, "open", 6), ["opencode", "openssl"]);
        assert_eq!(matches(&names, "o", 6), ["ollama", "opencode", "openssl", "gopls"]);
        assert_eq!(matches(&names, "opencode", 6), Vec::<String>::new()); // already complete
        assert_eq!(matches(&names, "  ", 6), Vec::<String>::new());
        assert_eq!(matches(&names, "o", 2).len(), 2);
        assert!(resolves(&names, "pacman -Syu") && !resolves(&names, "pacmen") && !resolves(&names, ""));
        assert!(resolves(&names, "/bin/sh") && !resolves(&names, "/nonexistent/sh"));
    }
}
