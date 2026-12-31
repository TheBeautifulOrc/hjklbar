//! The settings program: this machine's settings, kept by a separate program that the gear drop-down talks to.
//! It is `$HJKLBAR_SETTINGS`, else `~/.config/system/device`; the JSON it speaks is described in the README.
use gtk4::gio;
use serde::Deserialize;
use serde_json::Value;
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
    let flags =
        gio::SubprocessFlags::STDIN_PIPE | gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE;
    let p = gio::Subprocess::newv(&args, flags).map_err(|e| e.to_string())?;
    let (out, err) = p.communicate_utf8_future(input).await.map_err(|e| e.to_string())?;
    if !p.is_successful() {
        let err = err.map(|e| e.trim().to_owned()).unwrap_or_default();
        return Err(if err.is_empty() {
            format!("{command} failed")
        } else {
            err.lines().last().unwrap_or_default().to_owned()
        });
    }
    Ok(out.map(|o| o.to_string()).unwrap_or_default())
}

/// A page of settings
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Page {
    pub title: String,
    /// The drop-down it belongs in, if not the settings
    pub place: Option<String>,
    pub fields: Vec<Spec>,
}

/// One field, as the settings program describes it
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Spec {
    pub id: String,
    pub label: String,
    /// "text", "switch", "choice", "search", "slider", "list" or "heading"
    #[serde(rename = "type")]
    pub kind: String,
    pub value: Value,
    /// The value that means "as shared"
    pub default: Value,
    pub help: Option<String>,
    pub placeholder: Option<String>,
    pub options: Vec<String>,
    /// What a "search" offers
    pub choices: Vec<Choice>,
    /// The name of a list's add button
    pub add: Option<String>,
    /// "programs": suggest program names and mark those that aren't one
    pub complete: Option<String>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub unit: String,
    pub can_be_off: bool,
    pub disabled: bool,
    pub disabled_by: Option<DisabledBy>,
    /// The screen it belongs to, for the display drop-down
    pub screen: Option<String>,
}

/// An option of a "search"
#[derive(Deserialize, Clone, Debug)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

/// Greys a field out while another field has a value
#[derive(Deserialize, Clone, Debug)]
pub struct DisabledBy {
    pub id: String,
    pub value: Value,
}

impl Spec {
    pub fn completes_programs(&self) -> bool {
        self.complete.as_deref() == Some("programs")
    }
    /// A value that is a list of strings, as lists have it
    pub fn items(v: &Value) -> Vec<String> {
        v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_owned)).collect()
    }
}

/// What `save` answers
#[derive(Deserialize, Debug, Default)]
#[serde(default)]
pub struct Reply {
    pub ok: bool,
    pub message: String,
    /// The system lists changed: applying them needs the password
    pub system: bool,
}

pub async fn pages() -> Result<Vec<Page>, String> {
    serde_json::from_str(&run("pages", None).await?).map_err(|e| e.to_string())
}

/// Saves some or all fields; the others keep their values
pub async fn save(values: serde_json::Map<String, Value>) -> Result<Reply, String> {
    serde_json::from_str(&run("save", Some(Value::Object(values).to_string())).await?).map_err(|e| e.to_string())
}

pub fn monitors_json(displays: &[crate::displays::Display]) -> String {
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
pub fn save_monitors(displays: &[crate::displays::Display]) -> std::io::Result<PathBuf> {
    use std::io::{Error, Write};
    use std::process::{Command, Stdio};
    let program = program().ok_or_else(|| Error::other("no settings program"))?;
    let mut child = Command::new(program)
        .arg("monitors")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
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
        let d = crate::displays::Display {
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
