//! Hyprland IPC: workspaces, windows, and monitor configuration.
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct State {
    pub workspaces: Vec<Workspace>,
    pub monitors: Vec<Mon>,
}
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Workspace {
    pub id: i64,
    pub name: String,
    pub monitor: String,
}
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Mon {
    pub name: String,
    pub active: i64,
    pub focused: bool,
}
#[derive(Clone, Debug)]
pub struct Client {
    pub address: String,
    pub workspace: i64,
    pub class: String,
    pub title: String,
}

fn dir() -> Option<PathBuf> {
    let rt = std::env::var_os("XDG_RUNTIME_DIR")?;
    Some(PathBuf::from(rt).join("hypr").join(std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?))
}

pub fn request(cmd: &str) -> Result<String, String> {
    let path = dir().ok_or("Hyprland is not running")?.join(".socket.sock");
    let run = || -> std::io::Result<String> {
        let mut s = UnixStream::connect(path)?;
        s.set_read_timeout(Some(Duration::from_secs(2)))?;
        s.write_all(cmd.as_bytes())?;
        let mut out = String::new();
        s.read_to_string(&mut out)?;
        Ok(out)
    };
    run().map_err(|e| e.to_string())
}
/// For commands that change something; these answer "ok" on success.
pub fn command(cmd: &str) -> Result<(), String> {
    if crate::dry_run(cmd) {
        return Ok(());
    }
    match request(cmd)?.trim() {
        "ok" => Ok(()),
        other => Err(other.to_owned()),
    }
}
pub fn json(cmd: &str) -> Value {
    request(&format!("j/{cmd}")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}
pub fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
pub fn text(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_owned()
}

pub fn state() -> State {
    let mut workspaces: Vec<Workspace> = list(&json("workspaces"))
        .iter()
        .map(|w| Workspace { id: w["id"].as_i64().unwrap_or(0), name: text(w, "name"), monitor: text(w, "monitor") })
        .filter(|w| !w.name.starts_with("special"))
        .collect();
    workspaces.sort_by_key(|w| w.id);
    let monitors = list(&json("monitors"))
        .iter()
        .map(|m| Mon {
            name: text(m, "name"),
            active: m["activeWorkspace"]["id"].as_i64().unwrap_or(0),
            focused: m["focused"].as_bool().unwrap_or(false),
        })
        .collect();
    State { workspaces, monitors }
}

// Each screen has its own block of ten workspaces (1-10, 11-20, ...) and all
// screens switch together, so the bar shows only the last digit.

/// Workspace 12 -> 2, workspace 20 -> 10
pub fn digit(id: i64) -> i64 {
    (id - 1).rem_euclid(10) + 1
}
/// First workspace of the block that `id` is in, minus one: 12 -> 10
pub fn base(id: i64) -> i64 {
    (id - 1).div_euclid(10) * 10
}
/// What the bar shows for a workspace: the last digit, or the name for named ones
pub fn short(ws: &Workspace) -> String {
    if ws.id >= 1 && ws.name == ws.id.to_string() { (ws.id % 10).to_string() } else { ws.name.clone() }
}
/// Workspace with digit `d` (1-10) in the block of the screen `monitor`
/// (the focused one if empty or unknown)
pub fn target(st: &State, monitor: &str, d: i64) -> i64 {
    let m = st.monitors.iter().find(|m| m.name == monitor).or_else(|| st.monitors.iter().find(|m| m.focused));
    m.map_or(0, |m| if m.active >= 1 { base(m.active) } else { 0 }) + d
}

pub fn clients() -> Vec<Client> {
    list(&json("clients"))
        .iter()
        .map(|c| Client {
            address: text(c, "address"),
            workspace: c["workspace"]["id"].as_i64().unwrap_or(0),
            class: text(c, "class"),
            title: text(c, "title"),
        })
        .collect()
}

/// The address of the window at a point in the layout (logical pixels), if any
pub fn window_at(x: f64, y: f64) -> Option<String> {
    pick_window(&json("monitors"), &json("clients"), x, y)
}

/// Among the windows shown on a monitor, the one at the point; floating ones lie on top, the most recently used first
fn pick_window(monitors: &Value, clients: &Value, x: f64, y: f64) -> Option<String> {
    let shown: Vec<i64> = list(monitors)
        .iter()
        .flat_map(|m| [m["activeWorkspace"]["id"].as_i64(), m["specialWorkspace"]["id"].as_i64().filter(|id| *id != 0)])
        .flatten()
        .collect();
    let num = |c: &Value, k: &str, i: usize| c[k][i].as_f64().unwrap_or(0.0);
    list(clients)
        .iter()
        .filter(|c| shown.contains(&c["workspace"]["id"].as_i64().unwrap_or(0)) && c["hidden"].as_bool() != Some(true))
        .filter(|c| {
            let (left, top) = (num(c, "at", 0), num(c, "at", 1));
            x >= left && x < left + num(c, "size", 0) && y >= top && y < top + num(c, "size", 1)
        })
        .min_by_key(|c| (c["floating"].as_bool() != Some(true), c["focusHistoryID"].as_i64().unwrap_or(i64::MAX)))
        .map(|c| text(c, "address"))
}

pub fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
}
pub fn focus_workspace(id: i64) {
    let _ = command(&format!("dispatch hl.dsp.focus({{ workspace = {id} }})"));
}
pub fn focus_window(address: &str) {
    let _ = command(&format!("dispatch hl.dsp.focus({{ window = {} }})", quote(&format!("address:{address}"))));
}

pub fn spawn(tx: async_channel::Sender<State>) {
    std::thread::spawn(move || {
        const RELEVANT: [&str; 9] = [
            "workspacev2",
            "createworkspacev2",
            "destroyworkspacev2",
            "moveworkspacev2",
            "renameworkspace",
            "focusedmon",
            "monitoraddedv2",
            "monitorremovedv2",
            "configreloaded",
        ];
        let Some(path) = dir().map(|d| d.join(".socket2.sock")) else {
            return;
        };
        loop {
            if tx.send_blocking(state()).is_err() {
                return;
            }
            if let Ok(s) = UnixStream::connect(&path) {
                for line in BufReader::new(s).lines().map_while(Result::ok) {
                    let event = line.split(">>").next().unwrap_or_default();
                    if RELEVANT.contains(&event) && tx.send_blocking(state()).is_err() {
                        return;
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn workspaces_show_their_last_digit_and_stay_on_their_screen() {
        assert_eq!((digit(2), digit(12), digit(20), digit(21)), (2, 2, 10, 1));
        assert_eq!((base(1), base(10), base(11), base(30)), (0, 0, 10, 20));
        let ws = |id: i64, name: &str| Workspace { id, name: name.into(), monitor: String::new() };
        assert_eq!(
            (short(&ws(12, "12")), short(&ws(20, "20")), short(&ws(3, "web"))),
            ("2".into(), "0".into(), "web".to_string())
        );
        let mon = |name: &str, active, focused| Mon { name: name.into(), active, focused };
        let st = State { workspaces: vec![], monitors: vec![mon("DP-1", 4, false), mon("DP-3", 14, true)] };
        assert_eq!((target(&st, "DP-1", 2), target(&st, "", 10), target(&st, "HDMI-A-1", 3)), (2, 20, 13));
    }
    #[test]
    fn the_window_under_a_click() {
        let monitors = serde_json::json!([{"activeWorkspace": {"id": 1}, "specialWorkspace": {"id": 0}}]);
        let window = |address: &str, ws, x, floating, recent| {
            serde_json::json!({"address": address, "workspace": {"id": ws}, "at": [x, 0], "size": [100, 100],
                               "floating": floating, "focusHistoryID": recent, "hidden": false})
        };
        let clients = serde_json::json!([
            window("tiled", 1, 0, false, 0),
            window("float", 1, 50, true, 3),
            window("away", 2, 0, true, 1)
        ]);
        assert_eq!(pick_window(&monitors, &clients, 10.0, 10.0).as_deref(), Some("tiled"));
        assert_eq!(pick_window(&monitors, &clients, 60.0, 10.0).as_deref(), Some("float")); // on top
        assert_eq!(pick_window(&monitors, &clients, 300.0, 10.0), None);
    }
}
