//! Volume control through PipeWire's PulseAudio interface (`pactl`).
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct State {
    pub sinks: Vec<Device>,
    pub sources: Vec<Device>,
}
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Device {
    pub name: String,
    pub label: String,
    pub volume: u32,
    pub muted: bool,
    pub default: bool,
}
impl State {
    pub fn sink(&self) -> Option<&Device> {
        self.sinks.iter().find(|d| d.default)
    }
    pub fn source(&self) -> Option<&Device> {
        self.sources.iter().find(|d| d.default)
    }
}

fn pactl(args: &[&str]) -> String {
    let out = Command::new("pactl").env("LC_ALL", "C.UTF-8").args(args).output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()).unwrap_or_default()
}

pub fn parse(json: &str, default: &str) -> Vec<Device> {
    let v: Value = serde_json::from_str(json).unwrap_or_default();
    v.as_array()
        .into_iter()
        .flatten()
        .filter(|d| !d["name"].as_str().unwrap_or("").ends_with(".monitor"))
        .filter_map(|d| {
            let name = d["name"].as_str()?.to_owned();
            let ports = d["ports"].as_array().cloned().unwrap_or_default();
            let default = name == default;
            // Hide outputs with nothing plugged in
            if !default && !ports.is_empty() && ports.iter().all(|p| p["availability"] == "not available") {
                return None;
            }
            let port = ports.iter().find(|p| p["name"] == d["active_port"]).and_then(|p| p["description"].as_str());
            let desc = d["description"].as_str().unwrap_or(&name).to_owned();
            // For built-in cards the port ("Speaker") says more than the chip name
            let label = match port {
                Some(p) if d["properties"]["device.bus"] == "pci" => p.to_owned(),
                _ => desc,
            };
            let vol = d["volume"].as_object()?;
            let max = vol.values().filter_map(|c| c["value"].as_u64()).max().unwrap_or(0);
            Some(Device {
                name,
                label,
                volume: (max as f64 * 100.0 / 65536.0).round() as u32,
                muted: d["mute"].as_bool().unwrap_or(false),
                default,
            })
        })
        .collect()
}

fn state() -> State {
    State {
        sinks: parse(&pactl(&["-f", "json", "list", "sinks"]), &pactl(&["get-default-sink"])),
        sources: parse(&pactl(&["-f", "json", "list", "sources"]), &pactl(&["get-default-source"])),
    }
}

#[derive(Clone)]
pub struct Control(mpsc::Sender<Vec<String>>);
impl Control {
    fn send(&self, a: &[&str]) {
        if crate::dry_run(&format!("pactl {}", a.join(" "))) {
            return;
        }
        let _ = self.0.send(a.iter().map(|s| s.to_string()).collect());
    }
    pub fn volume(&self, sink: bool, pct: u32) {
        let p = format!("{}%", pct.min(100));
        if sink {
            self.send(&["set-sink-volume", "@DEFAULT_SINK@", &p])
        } else {
            self.send(&["set-source-volume", "@DEFAULT_SOURCE@", &p])
        }
    }
    pub fn mute(&self, sink: bool, on: bool) {
        let m = if on { "1" } else { "0" };
        if sink {
            self.send(&["set-sink-mute", "@DEFAULT_SINK@", m])
        } else {
            self.send(&["set-source-mute", "@DEFAULT_SOURCE@", m])
        }
    }
    pub fn select(&self, sink: bool, name: &str) {
        self.send(&[if sink { "set-default-sink" } else { "set-default-source" }, name]);
    }
}

pub fn spawn(tx: async_channel::Sender<State>) -> Control {
    let (ctl, rx) = mpsc::channel::<Vec<String>>();
    std::thread::spawn(move || {
        while let Ok(first) = rx.recv() {
            // While a slider is dragged only the newest value per command matters
            let mut queue = vec![first];
            while let Ok(c) = rx.try_recv() {
                queue.retain(|q| q[0] != c[0]);
                queue.push(c);
            }
            for c in queue {
                pactl(&c.iter().map(String::as_str).collect::<Vec<_>>());
            }
        }
    });
    std::thread::spawn(move || {
        loop {
            let mut subscribe = Command::new("pactl");
            subscribe.arg("subscribe").env("LC_ALL", "C").stdout(Stdio::piped()).stderr(Stdio::null());
            // Ends with the bar, however that ends: left over, each one would hold a connection, until PipeWire
            // refuses new ones ("too many client application connections")
            unsafe {
                subscribe.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                    Ok(())
                });
            }
            let child = subscribe.spawn();
            let mut last = state();
            if tx.send_blocking(last.clone()).is_err() {
                return;
            }
            if let Ok(mut child) = child {
                let (etx, erx) = mpsc::channel();
                let out = child.stdout.take().unwrap();
                std::thread::spawn(move || {
                    for l in BufReader::new(out).lines().map_while(Result::ok) {
                        // Client events are caused by our own pactl calls; reacting to them would loop
                        if [" sink #", " source #", " server", " card #"].iter().any(|k| l.contains(k))
                            && etx.send(()).is_err()
                        {
                            return;
                        }
                    }
                });
                while erx.recv().is_ok() {
                    std::thread::sleep(Duration::from_millis(30));
                    while erx.try_recv().is_ok() {}
                    let now = state();
                    if now != last {
                        last = now.clone();
                        if tx.send_blocking(now).is_err() {
                            let _ = child.kill();
                            return;
                        }
                    }
                }
                let _ = child.kill();
                let _ = child.wait();
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
    Control(ctl)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hides_unplugged_and_monitors() {
        let dev = |n: &str, avail: &str| {
            format!(
                r#"{{"name":"{n}","description":"Chip {n}","mute":false,"active_port":"p","volume":{{"l":{{"value":32768}}}},
                "properties":{{"device.bus":"pci"}},"ports":[{{"name":"p","description":"Port {n}","availability":"{avail}"}}]}}"#
            )
        };
        let j = format!(
            "[{},{},{}]",
            dev("hdmi", "not available"),
            dev("spk", "availability unknown"),
            dev("spk.monitor", "available")
        );
        let v = parse(&j, "spk");
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].label.as_str(), v[0].volume, v[0].default), ("Port spk", 50, true));
    }
}
