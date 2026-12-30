mod bar;
mod ctx;
mod panels;
mod sources;
mod widgets;

use sources::{audio, bluetooth, dbus, displays, hypr, network, settings, sys};

use gtk4::{gdk, gio, glib, prelude::*};
use std::cell::RefCell;
use std::rc::Rc;

/// With HJKLBAR_DRY_RUN set, every change to the system is logged instead of made.
/// Used for testing; returns true if the action must be skipped.
pub fn dry_run(what: &str) -> bool {
    let dry = std::env::var_os("HJKLBAR_DRY_RUN").is_some();
    if dry {
        eprintln!("dry-run: {what}");
    }
    dry
}

fn help() -> String {
    let names: Vec<&str> = panels::Kind::ALL.iter().map(|k| k.1).collect();
    format!(
        "hjklbar - status bar with keyboard-driven drop-downs

  hjklbar            start the bar
  hjklbar toggle     enter or leave the bar (bind this to SUPER+TAB)
  hjklbar open NAME  open one drop-down
  hjklbar quit       stop the bar

NAME: {}

Keys: h/j/k/l move like the arrow keys everywhere: Left/Right between items, Down or Enter to open, Up/Down inside a
drop-down, Left/Right to change a value, Tab for the next drop-down, Esc to go back, 0-9 for a workspace.
Type-in fields: i starts typing, Esc stops.
",
        names.join(" ")
    )
}

type Bars = Rc<RefCell<Vec<Rc<bar::Bar>>>>;

fn load_css(display: &gdk::Display) {
    let add = |f: &dyn Fn(&gtk4::CssProvider), priority| {
        let p = gtk4::CssProvider::new();
        p.connect_parsing_error(|_, s, e| {
            eprintln!("hjklbar: css line {}: {}", s.start_location().lines() + 1, e.message())
        });
        f(&p);
        gtk4::style_context_add_provider_for_display(display, &p, priority);
    };
    add(&|p| p.load_from_string(include_str!("style.css")), gtk4::STYLE_PROVIDER_PRIORITY_USER);
    let user = glib::user_config_dir().join("hjklbar/style.css");
    if user.exists() {
        add(&|p| p.load_from_path(&user), gtk4::STYLE_PROVIDER_PRIORITY_USER + 1);
    }
}

fn start(app: &gtk4::Application, bars: &Bars) {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    if !gtk4_layer_shell::is_supported() {
        eprintln!("hjklbar: this compositor doesn't support layer-shell");
        app.quit();
        return;
    }
    load_css(&display);
    // Keep running while every monitor is unplugged or asleep
    std::mem::forget(app.hold());
    let ctx = ctx::Ctx::new();
    let monitors = display.monitors();
    let (a, b) = (app.clone(), bars.clone());
    let sync = move |list: &gio::ListModel| {
        let now: Vec<gdk::Monitor> = list.iter::<gdk::Monitor>().flatten().collect();
        b.borrow_mut().retain(|bar| {
            let keep = now.contains(&bar.monitor);
            if !keep {
                bar.destroy();
            }
            keep
        });
        for m in now {
            if !b.borrow().iter().any(|bar| bar.monitor == m) {
                let bar = bar::Bar::new(&a, &ctx, &m);
                b.borrow_mut().push(bar);
            }
        }
    };
    sync(&monitors);
    monitors.connect_items_changed(move |l, _, _, _| sync(l));
}

/// The bar on the focused monitor.
fn focused(bars: &Bars) -> Option<Rc<bar::Bar>> {
    let bars = bars.borrow();
    let name = hypr::state().monitors.into_iter().find(|m| m.focused).map(|m| m.name);
    bars.iter().find(|b| b.monitor.connector().map(String::from) == name).or(bars.first()).cloned()
}

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let valid = match args[..] {
        [] | ["toggle"] | ["quit"] => true,
        ["open", n] => panels::Kind::parse(n).is_some(),
        _ => false,
    };
    if !valid {
        print!("{}", help());
        return if matches!(args[..], ["-h" | "--help" | "help"]) {
            glib::ExitCode::SUCCESS
        } else {
            glib::ExitCode::from(2)
        };
    }

    let app = gtk4::Application::new(Some("io.github.hjklbar"), gio::ApplicationFlags::HANDLES_COMMAND_LINE);
    let bars: Bars = Default::default();
    let b = bars.clone();
    app.connect_startup(move |app| start(app, &b));
    app.connect_command_line(move |app, cl| {
        let args: Vec<String> = cl.arguments().iter().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
        match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["toggle"] => {
                let active: Vec<_> = bars.borrow().iter().filter(|b| b.is_active()).cloned().collect();
                if active.is_empty()
                    && let Some(b) = focused(&bars)
                {
                    b.enter();
                }
                active.iter().for_each(|b| b.leave());
            }
            ["open", name] => {
                if let (Some(b), Some(k)) = (focused(&bars), panels::Kind::parse(name)) {
                    b.open_kind(k);
                }
            }
            ["quit"] => app.quit(),
            _ => {}
        }
        glib::ExitCode::SUCCESS
    });
    app.run()
}
