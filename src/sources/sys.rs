//! Hardware readings, sampled on a background thread so the UI never blocks.
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Default, Debug)]
pub struct Snapshot {
    pub cpu: f64,
    pub cores: Vec<f64>,
    pub freq_mhz: f64,
    pub temp: Option<f64>,
    pub fan: Option<u64>,
    pub load: String,
    pub mem: Mem,
    pub battery: Option<Battery>,
    pub backlight: Option<Backlight>,
    pub gpus: Vec<GpuStats>,
    /// Only filled while a panel needs it.
    pub procs: Vec<Proc>,
}

#[derive(Clone, Default, Debug)]
pub struct Mem {
    pub total: u64,
    pub available: u64,
    pub cached: u64,
    pub swap_total: u64,
    pub swap_free: u64,
}
impl Mem {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.available)
    }
}

#[derive(Clone, Default, Debug)]
pub struct Proc {
    pub pid: u32,
    pub name: String,
    pub cpu: f64,
    pub rss: u64,
}

#[derive(Clone, Default, Debug)]
pub struct Battery {
    pub percent: u32,
    pub status: String,
    pub watts: f64,
    pub hours_left: Option<f64>,
    pub health: Option<f64>,
    pub cycles: Option<u64>,
    pub limit: Option<u64>,
}

#[derive(Clone, Default, Debug)]
pub struct Backlight {
    pub device: String,
    pub value: u64,
    pub max: u64,
}
impl Backlight {
    pub fn percent(&self) -> f64 {
        self.value as f64 * 100.0 / self.max.max(1) as f64
    }
}

fn read(p: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(p).ok().map(|s| s.trim().to_owned())
}
fn num(p: impl AsRef<Path>) -> Option<f64> {
    read(p)?.parse().ok()
}
fn dirs(p: &str) -> Vec<PathBuf> {
    let mut v: Vec<_> = fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect();
    v.sort();
    v
}
fn file_name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Per-line (busy, total) counters; line 0 is the aggregate.
pub fn parse_stat(s: &str) -> Vec<(u64, u64)> {
    s.lines()
        .take_while(|l| l.starts_with("cpu"))
        .map(|l| {
            let v: Vec<u64> = l.split_whitespace().skip(1).take(8).filter_map(|x| x.parse().ok()).collect();
            let total: u64 = v.iter().sum();
            let idle = v.get(3).unwrap_or(&0) + v.get(4).unwrap_or(&0);
            (total - idle, total)
        })
        .collect()
}

pub fn parse_meminfo(s: &str) -> Mem {
    let m: HashMap<&str, u64> = s
        .lines()
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            Some((k, v.split_whitespace().next()?.parse::<u64>().ok()? * 1024))
        })
        .collect();
    let g = |k| m.get(k).copied().unwrap_or(0);
    Mem {
        total: g("MemTotal"),
        available: g("MemAvailable"),
        cached: g("Cached") + g("SReclaimable"),
        swap_total: g("SwapTotal"),
        swap_free: g("SwapFree"),
    }
}

/// (name, cpu ticks, rss pages). The name may itself contain spaces and parentheses.
pub fn parse_proc_stat(s: &str) -> Option<(String, u64, u64)> {
    let (a, b) = (s.find('(')?, s.rfind(')')?);
    let f: Vec<&str> = s[b + 1..].split_whitespace().collect();
    let ticks = f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?;
    Some((s[a + 1..b].to_owned(), ticks, f.get(21)?.parse().ok()?))
}

fn hwmon(names: &[&str]) -> Option<PathBuf> {
    let all = dirs("/sys/class/hwmon");
    names.iter().find_map(|n| all.iter().find(|d| read(d.join("name")).as_deref() == Some(n)).cloned())
}

fn cpu_temp() -> Option<f64> {
    hwmon(&["coretemp", "k10temp", "zenpower", "cpu_thermal", "acpitz"])
        .and_then(|d| num(d.join("temp1_input")))
        .map(|t| t / 1000.0)
}

fn fan() -> Option<u64> {
    dirs("/sys/class/hwmon")
        .iter()
        .filter(|d| read(d.join("name")).as_deref() != Some("amdgpu"))
        .find_map(|d| num(d.join("fan1_input")))
        .map(|f| f as u64)
}

fn freq() -> f64 {
    let v: Vec<f64> =
        dirs("/sys/devices/system/cpu").iter().filter_map(|d| num(d.join("cpufreq/scaling_cur_freq"))).collect();
    if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 / 1000.0 }
}

pub fn battery() -> Option<Battery> {
    let d = dirs("/sys/class/power_supply").into_iter().find(|d| {
        read(d.join("type")).as_deref() == Some("Battery") && read(d.join("scope")).as_deref() != Some("Device")
    })?;
    // Batteries report either energy (uWh/uW) or charge (uAh/uA)
    let volts = num(d.join("voltage_now")).unwrap_or(0.0) / 1e6;
    let pick = |e: &str, c: &str| num(d.join(e)).or_else(|| num(d.join(c)).map(|x| x * volts));
    let now = pick("energy_now", "charge_now");
    let full = pick("energy_full", "charge_full");
    let design = pick("energy_full_design", "charge_full_design");
    let power = pick("power_now", "current_now").unwrap_or(0.0).abs();
    let status = read(d.join("status")).unwrap_or_default();
    let hours_left = match (status.as_str(), now, full) {
        ("Discharging", Some(n), _) if power > 1e5 => Some(n / power),
        ("Charging", Some(n), Some(f)) if power > 1e5 => Some((f - n).max(0.0) / power),
        _ => None,
    };
    Some(Battery {
        percent: num(d.join("capacity"))? as u32,
        status,
        watts: power / 1e6,
        hours_left,
        health: full.zip(design).filter(|x| x.1 > 0.0).map(|(f, d)| f * 100.0 / d),
        cycles: num(d.join("cycle_count")).map(|c| c as u64).filter(|c| *c > 0),
        limit: num(d.join("charge_control_end_threshold")).map(|c| c as u64),
    })
}

fn backlight() -> Option<Backlight> {
    dirs("/sys/class/backlight").iter().find_map(|d| {
        Some(Backlight {
            device: file_name(d),
            value: num(d.join("brightness"))? as u64,
            max: num(d.join("max_brightness"))? as u64,
        })
    })
}

// ---------------------------------------------------------------- GPU

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Vendor {
    Intel,
    Amd,
    Nvidia,
    #[default]
    Other,
}

#[derive(Clone, Default, Debug)]
pub struct GpuStats {
    pub name: String,
    pub driver: String,
    pub asleep: bool,
    pub util: Option<f64>,
    pub freq: Option<f64>,
    pub freq_max: Option<f64>,
    pub vram_used: Option<f64>,
    pub vram_total: Option<f64>,
    pub temp: Option<f64>,
    pub power: Option<f64>,
    pub fan: Option<String>,
    /// Your own processes using this GPU, busiest first.
    pub procs: Vec<(String, f64)>,
}

struct Gpu {
    vendor: Vendor,
    name: String,
    driver: String,
    card: PathBuf,
    slot: String,
}

fn detect_gpus() -> Vec<Gpu> {
    dirs("/sys/class/drm")
        .into_iter()
        .filter(|p| file_name(p).strip_prefix("card").is_some_and(|n| n.chars().all(|c| c.is_ascii_digit())))
        .filter_map(|card| {
            let dev = card.join("device");
            let vendor = match read(dev.join("vendor"))?.as_str() {
                "0x8086" => Vendor::Intel,
                "0x1002" => Vendor::Amd,
                "0x10de" => Vendor::Nvidia,
                _ => Vendor::Other,
            };
            let slot = file_name(&fs::canonicalize(&dev).ok()?);
            let driver = fs::canonicalize(dev.join("driver")).map(|p| file_name(&p)).unwrap_or_default();
            let name = Command::new("lspci")
                .args(["-mm", "-s", &slot])
                .output()
                .ok()
                .and_then(|o| gpu_name(&String::from_utf8_lossy(&o.stdout)))
                .unwrap_or_else(|| format!("{driver} graphics"));
            Some(Gpu { vendor, name, driver, card, slot })
        })
        .collect()
}

pub fn gpu_name(lspci: &str) -> Option<String> {
    let device = lspci.split('"').nth(5)?;
    let marketing = device.split_once('[').and_then(|(_, r)| r.split_once(']')).map(|(n, _)| n);
    Some(marketing.unwrap_or(device).to_owned()).filter(|s| !s.is_empty())
}

/// slot -> client id -> (process, engine -> busy ns)
type Clients = HashMap<(String, String), (String, HashMap<String, u64>)>;

fn drm_clients() -> Clients {
    let me = fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(0);
    let mut out = Clients::new();
    for p in dirs("/proc") {
        if !file_name(&p).starts_with(|c: char| c.is_ascii_digit())
            || fs::metadata(&p).map(|m| m.uid()).ok() != Some(me)
        {
            continue;
        }
        for fd in fs::read_dir(p.join("fd")).into_iter().flatten().flatten() {
            if !fs::read_link(fd.path()).is_ok_and(|t| t.starts_with("/dev/dri")) {
                continue;
            }
            let Some(info) = read(p.join("fdinfo").join(fd.file_name())) else {
                continue;
            };
            let (mut slot, mut id, mut eng) = (String::new(), String::new(), HashMap::new());
            for (k, v) in info.lines().filter_map(|l| l.split_once(':')) {
                match k {
                    "drm-pdev" => slot = v.trim().into(),
                    "drm-client-id" => id = v.trim().into(),
                    _ => {
                        if let (Some(e), Some(ns)) = (k.strip_prefix("drm-engine-"), v.trim().strip_suffix(" ns")) {
                            eng.insert(e.to_owned(), ns.parse().unwrap_or(0));
                        }
                    }
                }
            }
            if !id.is_empty() {
                out.entry((slot, id)).or_insert_with(|| (read(p.join("comm")).unwrap_or_default(), eng));
            }
        }
    }
    out
}

/// Busiest engine overall, plus each process's busiest engine.
fn gpu_usage(old: &Clients, new: &Clients, slot: &str, dt: f64) -> (f64, Vec<(String, f64)>) {
    let mut engines: HashMap<&str, f64> = HashMap::new();
    let mut procs: HashMap<&str, f64> = HashMap::new();
    for (key, (name, eng)) in new.iter().filter(|(k, _)| k.0 == slot) {
        let Some((_, before)) = old.get(key) else {
            continue;
        };
        let mut top = 0f64;
        for (e, ns) in eng {
            let pct = ns.saturating_sub(*before.get(e).unwrap_or(ns)) as f64 / 1e7 / dt;
            *engines.entry(e).or_default() += pct;
            top = top.max(pct);
        }
        *procs.entry(name).or_default() += top;
    }
    let mut procs: Vec<_> =
        procs.into_iter().filter(|p| p.1 >= 0.1).map(|(n, p)| (n.to_owned(), p.min(100.0))).collect();
    procs.sort_by(|a, b| b.1.total_cmp(&a.1));
    (engines.values().fold(0f64, |a, b| a.max(*b)).min(100.0), procs)
}

fn sample_gpu(g: &Gpu, old: &Clients, new: &Clients, dt: f64) -> GpuStats {
    let dev = g.card.join("device");
    let mut s = GpuStats { name: g.name.clone(), driver: g.driver.clone(), ..Default::default() };
    // Never wake a powered-down laptop GPU just to measure it
    if read(dev.join("power/runtime_status")).as_deref() == Some("suspended") {
        s.asleep = true;
        return s;
    }
    let (util, procs) = gpu_usage(old, new, &g.slot, dt);
    s.procs = procs;
    match g.vendor {
        Vendor::Intel => {
            s.util = Some(util);
            s.freq = num(g.card.join("gt_act_freq_mhz")).or_else(|| num(dev.join("tile0/gt0/freq0/act_freq")));
            s.freq_max = num(g.card.join("gt_max_freq_mhz")).or_else(|| num(dev.join("tile0/gt0/freq0/max_freq")));
        }
        Vendor::Amd => {
            s.util = num(dev.join("gpu_busy_percent"));
            s.vram_used = num(dev.join("mem_info_vram_used"));
            s.vram_total = num(dev.join("mem_info_vram_total"));
            if let Some(h) = dirs(&dev.join("hwmon").to_string_lossy()).first() {
                s.temp = num(h.join("temp1_input")).map(|t| t / 1000.0);
                s.power = num(h.join("power1_average")).or_else(|| num(h.join("power1_input"))).map(|p| p / 1e6);
                s.freq = num(h.join("freq1_input")).map(|f| f / 1e6);
                s.fan = num(h.join("fan1_input")).map(|f| format!("{f:.0} RPM"));
            }
        }
        Vendor::Nvidia => {
            let q =
                "utilization.gpu,memory.used,memory.total,temperature.gpu,power.draw,clocks.gr,clocks.max.gr,fan.speed";
            if let Ok(o) = Command::new("nvidia-smi")
                .args([&format!("--query-gpu={q}"), "--format=csv,noheader,nounits", &format!("--id={}", g.slot)])
                .output()
            {
                parse_nvidia(&String::from_utf8_lossy(&o.stdout), &mut s);
            }
        }
        Vendor::Other => {}
    }
    s
}

pub fn parse_nvidia(line: &str, s: &mut GpuStats) {
    let v: Vec<Option<f64>> = line.trim().split(',').map(|x| x.trim().parse().ok()).collect();
    let g = |i: usize| v.get(i).copied().flatten();
    s.util = g(0);
    s.vram_used = g(1).map(|m| m * 1048576.0);
    s.vram_total = g(2).map(|m| m * 1048576.0);
    s.temp = g(3);
    s.power = g(4);
    s.freq = g(5);
    s.freq_max = g(6);
    s.fan = g(7).map(|f| format!("{f:.0}%"));
}

// ------------------------------------------------------------ sampler

fn scan_procs() -> HashMap<u32, (String, u64, u64)> {
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            Some((pid, parse_proc_stat(&fs::read_to_string(e.path().join("stat")).ok()?)?))
        })
        .collect()
}

/// CPU time of each process when last read: name, user time, system time
type ProcTimes = HashMap<u32, (String, u64, u64)>;

pub fn spawn(tx: async_channel::Sender<Snapshot>, detail: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let gpus = detect_gpus();
        let mut stat = parse_stat(&read("/proc/stat").unwrap_or_default());
        let mut procs: Option<(ProcTimes, Instant)> = None;
        let (mut clients, mut gpu_at, mut gpu_stats) = (drm_clients(), Instant::now(), Vec::new());
        let mut tick = 0u32;
        let mut first = true;
        loop {
            std::thread::sleep(if first { Duration::from_millis(250) } else { Duration::from_secs(1) });
            first = false;
            let wanted = detail.load(Ordering::Relaxed);
            let new = parse_stat(&read("/proc/stat").unwrap_or_default());
            let pct: Vec<f64> = new
                .iter()
                .zip(&stat)
                .map(|(n, o)| {
                    let total = n.1.saturating_sub(o.1);
                    if total == 0 { 0.0 } else { n.0.saturating_sub(o.0) as f64 * 100.0 / total as f64 }
                })
                .collect();
            stat = new;

            if tick.is_multiple_of(if wanted { 1 } else { 3 }) && !gpus.is_empty() {
                let now = drm_clients();
                let dt = gpu_at.elapsed().as_secs_f64().max(0.05);
                gpu_stats = gpus.iter().map(|g| sample_gpu(g, &clients, &now, dt)).collect();
                clients = now;
                gpu_at = Instant::now();
            }
            tick = tick.wrapping_add(1);

            let mut list = Vec::new();
            if wanted {
                let now = scan_procs();
                if let Some((old, at)) = &procs {
                    let dt = at.elapsed().as_secs_f64().max(0.05);
                    list = now
                        .iter()
                        .map(|(pid, (name, t, rss))| Proc {
                            pid: *pid,
                            name: name.clone(),
                            // USER_HZ is 100 on every Linux architecture we care about
                            cpu: old.get(pid).map_or(0.0, |o| t.saturating_sub(o.1) as f64 / dt),
                            rss: rss * 4096,
                        })
                        .collect();
                }
                procs = Some((now, Instant::now()));
            } else {
                procs = None;
            }

            let snap = Snapshot {
                cpu: pct.first().copied().unwrap_or(0.0),
                cores: pct.get(1..).unwrap_or_default().to_vec(),
                freq_mhz: if wanted { freq() } else { 0.0 },
                temp: cpu_temp(),
                fan: if wanted { fan() } else { None },
                load: read("/proc/loadavg")
                    .map(|l| l.split(' ').take(3).collect::<Vec<_>>().join("  "))
                    .unwrap_or_default(),
                mem: parse_meminfo(&read("/proc/meminfo").unwrap_or_default()),
                battery: battery(),
                backlight: backlight(),
                gpus: gpu_stats.clone(),
                procs: list,
            };
            if tx.send_blocking(snap).is_err() {
                return;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_counts_iowait_as_idle() {
        let v = parse_stat("cpu  10 0 10 70 10 0 0 0 0 0\ncpu0 1 1 1 1 1 1 1 1 9 9\nintr 5\n");
        assert_eq!(v, vec![(20, 100), (6, 8)]);
    }
    #[test]
    fn process_names_with_parentheses() {
        let s = "42 (a (b) c) S 1 1 1 0 -1 4 0 0 0 0 30 12 0 0 20 0 1 0 100 1000 256 18446744073709551615";
        assert_eq!(parse_proc_stat(s), Some(("a (b) c".into(), 42, 256)));
    }
    #[test]
    fn meminfo_used() {
        let m = parse_meminfo("MemTotal: 1000 kB\nMemFree: 1 kB\nMemAvailable: 600 kB\n");
        assert_eq!(m.used(), 400 * 1024);
    }
    #[test]
    fn gpu_names() {
        let l = r#"00:02.0 "VGA compatible controller" "Intel Corporation" "WhiskeyLake-U GT2 [UHD Graphics 620]" -r02 "Lenovo" "Device 2292""#;
        assert_eq!(gpu_name(l).unwrap(), "UHD Graphics 620");
        assert_eq!(gpu_name(""), None);
    }
    #[test]
    fn nvidia_handles_unsupported_fields() {
        let mut s = GpuStats::default();
        parse_nvidia("12, 1024, 8192, 45, [N/A], 1500, 2100, 30\n", &mut s);
        assert_eq!((s.util, s.power, s.vram_used), (Some(12.0), None, Some(1073741824.0)));
    }
    #[test]
    fn gpu_usage_picks_busiest_engine() {
        let c = |r: u64, v: u64| {
            Clients::from([(
                ("s".into(), "1".into()),
                ("app".into(), HashMap::from([("render".into(), r), ("video".into(), v)])),
            )])
        };
        let (u, p) = gpu_usage(&c(0, 0), &c(500_000_000, 100_000_000), "s", 1.0);
        assert!((u - 50.0).abs() < 0.01 && p[0].0 == "app");
    }
}
