//! Monitor setup: reading, trying and saving modes, positions, scale and rotation.
use super::hypr::{command, json, list, quote, text};
use serde_json::Value;
use std::path::PathBuf;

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
    let mut modes: Vec<String> = list(&m["availableModes"])
        .iter()
        .filter_map(|x| x.as_str())
        .map(|s| s.trim_end_matches("Hz").to_owned())
        .collect();
    modes.dedup();
    let current = (
        m["width"].as_i64().unwrap_or(0),
        m["height"].as_i64().unwrap_or(0),
        m["refreshRate"].as_f64().unwrap_or(60.0),
    );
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
