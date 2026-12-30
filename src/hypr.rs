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
fn json(cmd: &str) -> Value {
    request(&format!("j/{cmd}")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn text(v: &Value, k: &str) -> String {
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
            "workspacev2", "createworkspacev2", "destroyworkspacev2", "moveworkspacev2", "renameworkspace", "focusedmon",
            "monitoraddedv2", "monitorremovedv2", "configreloaded",
        ];
        let Some(path) = dir().map(|d| d.join(".socket2.sock")) else { return };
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

// ------------------------------------------------------- display setup

#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    pub name: String,
    pub description: String,
    pub enabled: bool,
    /// "1920x1080@60.02"
    pub mode: String,
    pub modes: Vec<String>,
    pub x: i64,
    pub y: i64,
    pub scale: f64,
    pub transform: i64,
}

pub fn displays() -> Vec<Display> {
    list(&json("monitors all")).iter().map(parse_display).collect()
}

fn parse_display(m: &Value) -> Display {
    let mut modes: Vec<String> =
        list(&m["availableModes"]).iter().filter_map(|x| x.as_str()).map(|s| s.trim_end_matches("Hz").to_owned()).collect();
    modes.dedup();
    let current = (m["width"].as_i64().unwrap_or(0), m["height"].as_i64().unwrap_or(0), m["refreshRate"].as_f64().unwrap_or(60.0));
    // Prefer the listed spelling of the current mode so the selector lines up
    let listed = modes
        .iter()
        .filter(|s| s.starts_with(&format!("{}x{}@", current.0, current.1)))
        .min_by(|a, b| (rate(a) - current.2).abs().total_cmp(&(rate(b) - current.2).abs()))
        .cloned();
    let mode = match listed {
        Some(m) => m,
        None if current.0 > 0 => format!("{}x{}@{:.2}", current.0, current.1, current.2),
        None => modes.first().cloned().unwrap_or_else(|| "preferred".into()),
    };
    if !modes.contains(&mode) {
        modes.insert(0, mode.clone());
    }
    Display {
        name: text(m, "name"),
        description: text(m, "description"),
        enabled: !m["disabled"].as_bool().unwrap_or(false),
        mode,
        modes,
        x: m["x"].as_i64().unwrap_or(0),
        y: m["y"].as_i64().unwrap_or(0),
        scale: m["scale"].as_f64().filter(|s| *s > 0.0).unwrap_or(1.0),
        transform: m["transform"].as_i64().unwrap_or(0),
    }
}
fn rate(mode: &str) -> f64 {
    mode.split('@').nth(1).and_then(|r| r.parse().ok()).unwrap_or(0.0)
}

impl Display {
    fn pixels(&self) -> (f64, f64) {
        let mut it = self.mode.split('@').next().unwrap_or("").split('x').map(|n| n.parse().unwrap_or(0.0));
        (it.next().unwrap_or(0.0), it.next().unwrap_or(0.0))
    }
    /// Size in layout coordinates, after rotation and scaling.
    pub fn size(&self) -> (i64, i64) {
        let (w, h) = self.pixels();
        let (w, h) = if self.transform % 2 == 1 { (h, w) } else { (w, h) };
        ((w / self.scale).round() as i64, (h / self.scale).round() as i64)
    }
    /// Scales that divide the resolution evenly; Hyprland rejects the others.
    pub fn scales(&self) -> Vec<f64> {
        let (w, h) = self.pixels();
        let whole = |x: f64| (x - x.round()).abs() < 0.01;
        let mut v: Vec<f64> = [1.0, 1.2, 1.25, 1.5, 1.6, 1.875, 2.0, 2.5, 3.0]
            .into_iter()
            .filter(|s| whole(w / s) && whole(h / s))
            .collect();
        if !v.iter().any(|s| (s - self.scale).abs() < 0.01) {
            v.push(self.scale);
            v.sort_by(f64::total_cmp);
        }
        v
    }
    fn fields(&self) -> Vec<(&'static str, String)> {
        let mut f = vec![("output", quote(&self.name))];
        if !self.enabled {
            f.push(("disabled", "true".into()));
            return f;
        }
        f.push(("mode", quote(&self.mode)));
        f.push(("position", quote(&format!("{}x{}", self.x, self.y))));
        f.push(("scale", format!("{}", (self.scale * 1000.0).round() / 1000.0)));
        f.push(("transform", self.transform.to_string()));
        f.push(("disabled", "false".into()));
        f
    }
    fn lua(&self) -> String {
        let f: Vec<_> = self.fields().into_iter().map(|(k, v)| format!("{k} = {v}")).collect();
        format!("hl.monitor({{ {} }})", f.join(", "))
    }
}

pub fn apply(displays: &[Display]) -> Result<(), String> {
    let lua: Vec<_> = displays.iter().map(Display::lua).collect();
    command(&format!("eval {}", lua.join("; ")))
}

pub fn monitors_lua(displays: &[Display]) -> String {
    let mut s = String::from(
        "------------------\n---- MONITORS ----\n------------------\n\n-- Machine-local (not tracked by git), written by hjklbar\n-- See https://wiki.hypr.land/configuring/core/monitors/\n",
    );
    for d in displays {
        s += "hl.monitor({\n";
        for (k, v) in d.fields() {
            s += &format!("\t{k} = {v},\n");
        }
        s += "})\n";
    }
    s
}

/// Saves the displays with the settings program if there is one (settings.rs), else writes
/// ~/.config/hypr/monitors.lua, keeping the previous version as a backup.
pub fn save(displays: &[Display]) -> std::io::Result<PathBuf> {
    if crate::settings::program().is_some() {
        if crate::dry_run("save displays with the settings program") {
            return Ok(PathBuf::from("settings program"));
        }
        return crate::settings::save_monitors(displays);
    }
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let file = home.join(".config/hypr/monitors.lua");
    let state = home.join(".local/state/hjklbar");
    if crate::dry_run("save monitors.lua") {
        return Ok(file);
    }
    std::fs::create_dir_all(&state)?;
    if file.exists() {
        std::fs::copy(&file, state.join("monitors.lua.bak"))?;
    }
    let tmp = file.with_extension("lua.tmp");
    std::fs::write(&tmp, monitors_lua(displays))?;
    std::fs::rename(&tmp, &file)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn workspaces_show_their_last_digit_and_stay_on_their_screen() {
        assert_eq!((digit(2), digit(12), digit(20), digit(21)), (2, 2, 10, 1));
        assert_eq!((base(1), base(10), base(11), base(30)), (0, 0, 10, 20));
        let ws = |id: i64, name: &str| Workspace { id, name: name.into(), monitor: String::new() };
        assert_eq!((short(&ws(12, "12")), short(&ws(20, "20")), short(&ws(3, "web"))), ("2".into(), "0".into(), "web".to_string()));
        let mon = |name: &str, active, focused| Mon { name: name.into(), active, focused };
        let st = State { workspaces: vec![], monitors: vec![mon("DP-1", 4, false), mon("DP-3", 14, true)] };
        assert_eq!((target(&st, "DP-1", 2), target(&st, "", 10), target(&st, "HDMI-A-1", 3)), (2, 20, 13));
    }
    fn laptop() -> Display {
        parse_display(&serde_json::json!({
            "name": "eDP-1", "description": "LG", "width": 1920, "height": 1080, "refreshRate": 60.02, "x": 0, "y": 0,
            "scale": 1, "transform": 0, "disabled": false, "availableModes": ["1920x1080@60.02Hz", "1920x1080@48.00Hz"]
        }))
    }
    #[test]
    fn current_mode_matches_list() {
        assert_eq!(laptop().mode, "1920x1080@60.02");
        assert_eq!(laptop().modes.len(), 2);
    }
    #[test]
    fn size_uses_rotation_and_scale() {
        let mut d = laptop();
        d.scale = 1.5;
        d.transform = 1;
        assert_eq!(d.size(), (720, 1280));
    }
    #[test]
    fn only_even_scales() {
        assert_eq!(laptop().scales(), vec![1.0, 1.2, 1.25, 1.5, 1.6, 1.875, 2.0, 2.5, 3.0]);
        let mut d = laptop();
        d.mode = "1366x768@60".into();
        assert_eq!(d.scales(), vec![1.0, 2.0]);
    }
    #[test]
    fn lua_output() {
        let mut d = laptop();
        assert_eq!(
            d.lua(),
            r#"hl.monitor({ output = "eDP-1", mode = "1920x1080@60.02", position = "0x0", scale = 1, transform = 0, disabled = false })"#
        );
        d.enabled = false;
        assert_eq!(d.lua(), r#"hl.monitor({ output = "eDP-1", disabled = true })"#);
        assert_eq!(quote("a\"b\\"), r#""a\"b\\""#);
    }
}
