//! The windows on each workspace, by digit across all screens.
use crate::ctx::{Ctx, Topic};
use crate::hypr;
use crate::widgets::*;
use gtk4::prelude::*;
use std::rc::Rc;

pub(super) fn workspaces(ctx: &Rc<Ctx>, p: &gtk4::Box) {
    heading(p, "Workspaces");
    // "d:N" opens digit N on all screens, "ws:N" one named workspace
    let c = ctx.clone();
    let list = RowList::new(move |key| {
        if let Some(d) = key.strip_prefix("d:") {
            hypr::focus_workspace(hypr::target(&c.hypr.borrow(), "", d.parse().unwrap_or(1)));
        } else if let Some(id) = key.strip_prefix("ws:") {
            hypr::focus_workspace(id.parse().unwrap_or(1));
        } else {
            hypr::focus_window(key);
        }
    });
    p.append(&list.root);
    let c = ctx.clone();
    ctx.on(Topic::Hypr, p, move || {
        let clients = hypr::clients();
        let st = c.hypr.borrow();
        let many = st.monitors.len() > 1;
        let mut rows = Vec::new();
        // Numbered workspaces: one row per digit, with the windows of every screen
        let mut digits: Vec<i64> = st.workspaces.iter().filter(|w| w.id >= 1).map(|w| hypr::digit(w.id)).collect();
        digits.sort();
        digits.dedup();
        for d in digits {
            let shown = st.monitors.iter().any(|m| m.focused && m.active >= 1 && hypr::digit(m.active) == d);
            rows.push(Row {
                key: format!("d:{d}"),
                title: format!("Workspace {}", d % 10),
                active: shown,
                ..Default::default()
            });
            for w in st.workspaces.iter().filter(|w| w.id >= 1 && hypr::digit(w.id) == d) {
                for cl in clients.iter().filter(|c| c.workspace == w.id) {
                    let title = if cl.title.is_empty() { &cl.class } else { &cl.title };
                    let detail = if many { format!("{} · {}", cl.class, w.monitor) } else { cl.class.clone() };
                    rows.push(Row {
                        key: cl.address.clone(),
                        icon: "\u{f05af}".into(),
                        title: title.clone(),
                        detail,
                        active: false,
                    });
                }
            }
        }
        for w in st.workspaces.iter().filter(|w| w.id < 1) {
            let shown = st.monitors.iter().any(|m| m.active == w.id);
            let on = if many { w.monitor.clone() } else { String::new() };
            rows.push(Row {
                key: format!("ws:{}", w.id),
                title: format!("Workspace {}", w.name),
                detail: on,
                active: shown,
                ..Default::default()
            });
            for cl in clients.iter().filter(|c| c.workspace == w.id) {
                let title = if cl.title.is_empty() { &cl.class } else { &cl.title };
                rows.push(Row {
                    key: cl.address.clone(),
                    icon: "\u{f05af}".into(),
                    title: title.clone(),
                    detail: cl.class.clone(),
                    active: false,
                });
            }
        }
        list.set(&rows);
    });
}
