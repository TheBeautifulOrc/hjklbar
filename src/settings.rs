//! Settings of this machine, kept by a separate program that the gear drop-down talks to.
//!
//! The program is `$HJKLBAR_SETTINGS`, else `~/.config/system/device`. It speaks JSON:
//!   `PROGRAM pages`         prints the settings: [{"title", "hint", "fields": [field, ...]}, ...]
//!   `PROGRAM save`          reads {"id": value, ...}, prints {"ok", "message", "system"}
//!   `PROGRAM monitors`      reads the displays (see `monitors_json`), saves them, prints the file it wrote
//!   `PROGRAM apply-system`  opens a terminal to apply system changes
//! A field is {"id", "label", "type": "text" | "integer" | "switch" | "heading", "value", "placeholder"}.
use gtk4::gio;
use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

pub fn program() -> Option<PathBuf> {
    let path = match std::env::var_os("HJKLBAR_SETTINGS") {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(std::env::var_os("HOME")?).join(".config/system/device"),
    };
    let executable = std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    executable.then_some(path)
}

/// Runs the program with one command, feeding `input`; returns what it printed.
pub async fn run(command: &str, input: Option<String>) -> Result<String, String> {
    let program = program().ok_or("No settings program")?;
    let args = [program.as_os_str(), OsStr::new(command)];
    let flags = gio::SubprocessFlags::STDIN_PIPE | gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE;
    let p = gio::Subprocess::newv(&args, flags).map_err(|e| e.to_string())?;
    let (out, err) = p.communicate_utf8_future(input).await.map_err(|e| e.to_string())?;
    if !p.is_successful() {
        let err = err.map(|e| e.trim().to_owned()).unwrap_or_default();
        return Err(if err.is_empty() { format!("{command} failed") } else { err.lines().last().unwrap_or_default().to_owned() });
    }
    Ok(out.map(|o| o.to_string()).unwrap_or_default())
}

pub fn monitors_json(displays: &[crate::hypr::Display]) -> String {
    let list: Vec<_> = displays
        .iter()
        .map(|d| {
            serde_json::json!({
                "name": d.name, "enabled": d.enabled, "mode": d.mode, "x": d.x, "y": d.y,
                "scale": (d.scale * 1000.0).round() / 1000.0, "transform": d.transform,
            })
        })
        .collect();
    serde_json::Value::Array(list).to_string()
}

/// Saves the displays through the program; returns the file it wrote.
pub fn save_monitors(displays: &[crate::hypr::Display]) -> std::io::Result<PathBuf> {
    use std::io::{Error, Write};
    use std::process::{Command, Stdio};
    let program = program().ok_or_else(|| Error::other("no settings program"))?;
    let mut child = Command::new(program).arg("monitors").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    child.stdin.take().ok_or_else(|| Error::other("no stdin"))?.write_all(monitors_json(displays).as_bytes())?;
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(Error::other(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("failed").to_owned()));
    }
    Ok(PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn displays_as_json() {
        let d = crate::hypr::Display {
            name: "DP-1".into(),
            description: String::new(),
            enabled: true,
            mode: "2560x1440@100.00".into(),
            modes: vec![],
            x: -1920,
            y: 350,
            scale: 1.2500001,
            transform: 1,
        };
        let v: serde_json::Value = serde_json::from_str(&monitors_json(&[d])).unwrap();
        assert_eq!(v[0]["name"], "DP-1");
        assert_eq!(v[0]["x"], -1920);
        assert_eq!(v[0]["scale"], 1.25);
        assert_eq!(v[0]["transform"], 1);
    }
}
