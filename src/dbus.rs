//! NetworkManager, BlueZ and logind over the system bus.
use gtk4::gio::{self, prelude::*};
use gtk4::glib::{self, Variant, variant::ObjectPath};
use std::collections::HashMap;

type Props = HashMap<String, Variant>;
type Objects = HashMap<String, HashMap<String, Props>>;

const NM: &str = "org.freedesktop.NetworkManager";
const NM_PATH: &str = "/org/freedesktop/NetworkManager";

fn entries(v: &Variant) -> impl Iterator<Item = (String, Variant)> + '_ {
    v.iter().map(|e| (e.child_value(0).str().unwrap_or_default().to_owned(), e.child_value(1)))
}
fn props(v: &Variant) -> Props {
    entries(v).filter_map(|(k, v)| Some((k, v.as_variant()?))).collect()
}
fn get<T: glib::variant::FromVariant>(p: Option<&Props>, k: &str) -> Option<T> {
    p?.get(k)?.get()
}
fn string(p: Option<&Props>, k: &str) -> String {
    p.and_then(|p| p.get(k)).and_then(|v| v.str().map(str::to_owned)).unwrap_or_default()
}
fn path(p: &str) -> Variant {
    ObjectPath::try_from(p.to_owned()).map(|p| p.to_variant()).expect("valid object path")
}

/// Calls that only read; everything else is skipped in a dry run.
const READS: [&str; 4] = ["GetManagedObjects", "GetSettings", "Get", "RequestScan"];

async fn call(bus: &gio::DBusConnection, name: &str, obj: &str, iface: &str, method: &str, args: Option<Variant>, ms: i32) -> Result<Variant, String> {
    // The arguments may contain a password, so they are not logged
    if !READS.contains(&method) && crate::dry_run(&format!("{method} on {obj}")) {
        return Err(format!("Dry run: {method}"));
    }
    bus.call_future(Some(name), obj, iface, method, args.as_ref(), None, gio::DBusCallFlags::NONE, ms).await.map_err(|mut e| {
        gio::DBusError::strip_remote_error(&mut e);
        e.message().to_owned()
    })
}
async fn set(bus: &gio::DBusConnection, name: &str, obj: &str, iface: &str, prop: &str, v: Variant) -> Result<(), String> {
    let args = Variant::tuple_from_iter([iface.to_variant(), prop.to_variant(), Variant::from_variant(&v)]);
    call(bus, name, obj, "org.freedesktop.DBus.Properties", "Set", Some(args), 10_000).await.map(drop)
}
async fn objects(bus: &gio::DBusConnection, name: &str, root: &str) -> Objects {
    match call(bus, name, root, "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", None, 5000).await {
        Ok(v) => entries(&v.child_value(0)).map(|(p, i)| (p, entries(&i).map(|(n, p)| (n, props(&p))).collect())).collect(),
        Err(_) => Objects::new(),
    }
}

/// Calls `f` whenever the service reports a change. Lives as long as the program.
pub fn watch(bus: &gio::DBusConnection, name: &str, f: impl Fn() + 'static) {
    std::mem::forget(bus.subscribe_to_signal(Some(name), None, None, None, None, gio::DBusSignalFlags::NONE, move |_| f()));
}

pub fn set_brightness(bus: &gio::DBusConnection, device: &str, value: u64) {
    let (bus, args) = (bus.clone(), ("backlight", device, value as u32).to_variant());
    glib::spawn_future_local(async move {
        let r = call(&bus, "org.freedesktop.login1", "/org/freedesktop/login1/session/auto", "org.freedesktop.login1.Session", "SetBrightness", Some(args), 2000).await;
        if let Err(e) = r {
            eprintln!("hjklbar: brightness: {e}");
        }
    });
}

/// `method` is "Sleep", "Hibernate", "PowerOff" or "Reboot". Sleep is what systemd is set up for: suspend, hibernate or one after the other.
pub async fn power(bus: &gio::DBusConnection, method: &str) -> Result<(), String> {
    // Sleep takes flags, the others whether they may ask for a password
    let args = if method == "Sleep" { (0u64,).to_variant() } else { (true,).to_variant() };
    call(bus, "org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager", method, Some(args), 60_000).await.map(drop)
}

/// Whether logind would do this right now without a password. Hibernation, for one, needs enough swap on a disk.
/// Waits for the answer, so that the panel opens with the right buttons; logind replies within milliseconds.
pub fn can(bus: &gio::DBusConnection, method: &str) -> bool {
    bus.call_sync(Some("org.freedesktop.login1"), "/org/freedesktop/login1", "org.freedesktop.login1.Manager", &format!("Can{method}"), None, None, gio::DBusCallFlags::NONE, 500, gio::Cancellable::NONE)
        .is_ok_and(|v| v.child_value(0).str() == Some("yes"))
}

// ------------------------------------------------------------- network

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Net {
    pub available: bool,
    pub wifi_enabled: bool,
    pub wifi_device: Option<String>,
    pub interface: String,
    pub wired: bool,
    pub online: bool,
    pub ssid: Option<String>,
    pub ip: String,
    pub gateway: String,
    /// Mbit/s
    pub speed: u32,
    pub aps: Vec<Ap>,
}
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub enum Security {
    #[default]
    Open,
    Psk,
    Sae,
    Enterprise,
}
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Ap {
    pub path: String,
    pub ssid: String,
    pub strength: u8,
    pub security: Security,
    pub active: bool,
    /// Saved connection for this network, if any
    pub saved: Option<String>,
}

pub fn security(flags: u32, wpa: u32, rsn: u32) -> Security {
    let k = wpa | rsn;
    if k & 0x200 != 0 {
        Security::Enterprise
    } else if k & 0x100 != 0 {
        Security::Psk
    } else if k & 0x400 != 0 {
        Security::Sae
    } else if flags & 1 != 0 {
        Security::Psk
    } else {
        Security::Open
    }
}

pub async fn network(bus: &gio::DBusConnection) -> Net {
    let o = objects(bus, NM, "/org/freedesktop").await;
    let iface = |p: &str, i: &str| o.get(p).and_then(|x| x.get(&format!("{NM}{i}")));
    let Some(root) = iface(NM_PATH, "") else { return Net::default() };
    let mut n = Net { available: true, wifi_enabled: get(Some(root), "WirelessEnabled").unwrap_or(false), ..Default::default() };

    // Saved profiles by SSID. There can be several: one per Wi-Fi adapter the network was used with.
    let mut saved: HashMap<Vec<u8>, Vec<Profile>> = HashMap::new();
    for (p, _) in o.iter().filter(|(_, i)| i.contains_key(&format!("{NM}.Settings.Connection"))) {
        if let Ok(v) = call(bus, NM, p, &format!("{NM}.Settings.Connection"), "GetSettings", None, 2000).await {
            let sections: HashMap<String, Props> = entries(&v.child_value(0)).map(|(k, v)| (k, props(&v))).collect();
            let wifi = sections.get("802-11-wireless");
            if let Some(ssid) = get::<Vec<u8>>(wifi, "ssid") {
                saved.entry(ssid).or_default().push(Profile {
                    path: p.clone(),
                    interface: string(sections.get("connection"), "interface-name"),
                    mac: get(wifi, "mac-address").unwrap_or_default(),
                });
            }
        }
    }

    let primary = string(Some(root), "PrimaryConnection");
    let mut devices: Vec<_> = o.iter().filter_map(|(p, i)| Some((p, i.get(&format!("{NM}.Device"))?))).collect();
    devices.sort_by(|a, b| a.0.cmp(b.0));
    for (p, d) in devices {
        let kind = get::<u32>(Some(d), "DeviceType").unwrap_or(0);
        if kind != 1 && kind != 2 {
            continue;
        }
        let connected = get::<u32>(Some(d), "State") == Some(100);
        let active = string(Some(d), "ActiveConnection");
        let main = connected && (active == primary || (primary == "/" && !n.online));
        if main {
            n.online = true;
            n.wired = kind == 1;
            n.interface = string(Some(d), "Interface");
            let ip = iface(&string(Some(d), "Ip4Config"), ".IP4Config");
            n.gateway = string(ip, "Gateway");
            if let Some(a) = ip.and_then(|i| i.get("AddressData")).and_then(|a| a.iter().next()) {
                n.ip = string(Some(&props(&a)), "address");
            }
            n.speed = if n.wired { get(iface(p, ".Device.Wired"), "Speed").unwrap_or(0) } else { get::<u32>(iface(p, ".Device.Wireless"), "Bitrate").unwrap_or(0) / 1000 };
        }
        if kind == 2 && n.wifi_device.is_none() {
            n.wifi_device = Some(p.clone());
            let (ifname, hw) = (string(Some(d), "Interface"), mac(&string(Some(d), "HwAddress")));
            if n.interface.is_empty() {
                n.interface = string(Some(d), "Interface");
            }
            let current = string(iface(p, ".Device.Wireless"), "ActiveAccessPoint");
            let mut best: HashMap<Vec<u8>, Ap> = HashMap::new();
            for ap_path in iface(p, ".Device.Wireless").and_then(|w| w.get("AccessPoints")).into_iter().flat_map(|v| v.iter().collect::<Vec<_>>()) {
                let ap_path = ap_path.str().unwrap_or_default().to_owned();
                let ap = iface(&ap_path, ".AccessPoint");
                let raw: Vec<u8> = get(ap, "Ssid").unwrap_or_default();
                if raw.iter().all(|b| *b == 0) {
                    continue; // hidden network
                }
                let flag = |k| get::<u32>(ap, k).unwrap_or(0);
                let entry = Ap {
                    active: connected && ap_path == current,
                    path: ap_path,
                    ssid: String::from_utf8_lossy(&raw).into_owned(),
                    strength: get(ap, "Strength").unwrap_or(0),
                    security: security(flag("Flags"), flag("WpaFlags"), flag("RsnFlags")),
                    saved: usable(saved.get(&raw), &ifname, &hw),
                };
                if entry.active {
                    n.ssid = Some(entry.ssid.clone());
                }
                // One row per network: the connected access point, else the strongest
                match best.get(&raw) {
                    Some(b) if b.active || (!entry.active && b.strength >= entry.strength) => {}
                    _ => drop(best.insert(raw, entry)),
                }
            }
            n.aps = best.into_values().collect();
            n.aps.sort_by_key(|a| (!a.active, a.saved.is_none(), 4 - a.strength.min(99) / 25, a.ssid.to_lowercase()));
        }
    }
    n
}

/// A saved Wi-Fi profile. It can be tied to one interface name or MAC address.
#[derive(Debug)]
struct Profile {
    path: String,
    interface: String,
    mac: Vec<u8>,
}

/// The saved profile NetworkManager will activate on this device, if any. A profile tied to another
/// interface or MAC address is refused ("profile is not compatible with device"); old adapters leave
/// such profiles behind, e.g. for wlan1. Profiles tied to this device come first, then the oldest.
fn usable(profiles: Option<&Vec<Profile>>, interface: &str, mac: &[u8]) -> Option<String> {
    let fits = |p: &&Profile| (p.interface.is_empty() || p.interface == interface) && (p.mac.is_empty() || p.mac == mac);
    profiles?.iter().filter(fits).min_by_key(|p| (p.interface.is_empty() && p.mac.is_empty(), p.path.len(), p.path.clone())).map(|p| p.path.clone())
}

/// "0C:DD:24:81:D0:F8" as bytes
fn mac(s: &str) -> Vec<u8> {
    s.split(':').filter_map(|h| u8::from_str_radix(h, 16).ok()).collect()
}

pub async fn set_wifi(bus: &gio::DBusConnection, on: bool) -> Result<(), String> {
    set(bus, NM, NM_PATH, NM, "WirelessEnabled", on.to_variant()).await
}
pub async fn scan(bus: &gio::DBusConnection, dev: &str) {
    let args = Variant::tuple_from_iter([glib::VariantDict::new(None).end()]);
    let _ = call(bus, NM, dev, &format!("{NM}.Device.Wireless"), "RequestScan", Some(args), 5000).await;
}
pub async fn disconnect(bus: &gio::DBusConnection, dev: &str) -> Result<(), String> {
    call(bus, NM, dev, &format!("{NM}.Device"), "Disconnect", None, 10_000).await.map(drop)
}
pub async fn forget(bus: &gio::DBusConnection, saved: &str) -> Result<(), String> {
    call(bus, NM, saved, &format!("{NM}.Settings.Connection"), "Delete", None, 5000).await.map(drop)
}

/// The a{sa{sv}} settings for a new connection; NetworkManager fills in the rest from the access point.
fn wifi_settings(sec: Security, password: Option<&str>) -> Variant {
    let outer = glib::VariantTy::new("{sa{sv}}").unwrap();
    let section: Vec<Variant> = password
        .map(|pw| {
            let d = glib::VariantDict::new(None);
            d.insert("key-mgmt", if sec == Security::Sae { "sae" } else { "wpa-psk" });
            d.insert("psk", pw);
            Variant::from_dict_entry(&"802-11-wireless-security".to_variant(), &d.end())
        })
        .into_iter()
        .collect();
    Variant::array_from_iter_with_type(outer, section)
}

/// Returned by `connect` when a saved profile of a protected network fails: its password is missing or wrong
pub const NEEDS_PASSWORD: &str = "The saved password didn't work.";

/// Connects with the saved profile, or with a new one if a password is given. A new profile replaces the saved one
/// once it works.
pub async fn connect(bus: &gio::DBusConnection, dev: &str, ap: &Ap, password: Option<&str>) -> Result<(), String> {
    let (active, created) = match (&ap.saved, password) {
        (Some(s), None) => {
            let v = call(bus, NM, NM_PATH, NM, "ActivateConnection", Some(Variant::tuple_from_iter([path(s), path(dev), path(&ap.path)])), 15_000).await?;
            (v.child_value(0).str().unwrap_or_default().to_owned(), None)
        }
        _ => {
            let args = Variant::tuple_from_iter([wifi_settings(ap.security, password), path(dev), path(&ap.path)]);
            let v = call(bus, NM, NM_PATH, NM, "AddAndActivateConnection", Some(args), 15_000).await?;
            (v.child_value(1).str().unwrap_or_default().to_owned(), v.child_value(0).str().map(str::to_owned))
        }
    };
    // Wait for the outcome: 2 = activated, 3/4 or a vanished object = failed
    for _ in 0..60 {
        glib::timeout_future(std::time::Duration::from_millis(500)).await;
        let args = (format!("{NM}.Connection.Active"), "State").to_variant();
        let state = call(bus, NM, &active, "org.freedesktop.DBus.Properties", "Get", Some(args), 2000).await;
        match state.ok().and_then(|v| v.child_value(0).as_variant()?.get::<u32>()) {
            Some(2) => {
                if let (Some(_), Some(old)) = (&created, &ap.saved) {
                    let _ = forget(bus, old).await;
                }
                return Ok(());
            }
            Some(0 | 1) => continue,
            _ => break,
        }
    }
    // Don't keep a profile with a wrong password
    if let Some(c) = created {
        let _ = forget(bus, &c).await;
        return Err("Couldn't connect. Check the password.".into());
    }
    if ap.security != Security::Open && ap.security != Security::Enterprise {
        return Err(NEEDS_PASSWORD.into());
    }
    Err("Couldn't connect.".into())
}

// ----------------------------------------------------------- bluetooth

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Bt {
    pub adapter: Option<String>,
    pub powered: bool,
    pub devices: Vec<BtDevice>,
}
#[derive(Clone, Default, Debug, PartialEq)]
pub struct BtDevice {
    pub path: String,
    pub name: String,
    pub kind: String,
    pub connected: bool,
    pub battery: Option<u8>,
}

pub async fn bluetooth(bus: &gio::DBusConnection) -> Bt {
    let o = objects(bus, "org.bluez", "/").await;
    let mut b = Bt::default();
    let mut adapters: Vec<_> = o.iter().filter(|(_, i)| i.contains_key("org.bluez.Adapter1")).collect();
    adapters.sort_by(|a, b| a.0.cmp(b.0));
    if let Some((p, i)) = adapters.first() {
        b.adapter = Some(p.to_string());
        b.powered = get(i.get("org.bluez.Adapter1"), "Powered").unwrap_or(false);
    }
    for (p, i) in &o {
        let d = i.get("org.bluez.Device1");
        if d.is_none() || !get(d, "Paired").unwrap_or(false) {
            continue;
        }
        b.devices.push(BtDevice {
            path: p.clone(),
            name: string(d, "Alias"),
            kind: string(d, "Icon"),
            connected: get(d, "Connected").unwrap_or(false),
            battery: get(i.get("org.bluez.Battery1"), "Percentage"),
        });
    }
    b.devices.sort_by_key(|d| (!d.connected, d.name.to_lowercase()));
    b
}
pub async fn set_bluetooth(bus: &gio::DBusConnection, adapter: &str, on: bool) -> Result<(), String> {
    set(bus, "org.bluez", adapter, "org.bluez.Adapter1", "Powered", on.to_variant()).await
}
pub async fn toggle_device(bus: &gio::DBusConnection, d: &BtDevice) -> Result<(), String> {
    let method = if d.connected { "Disconnect" } else { "Connect" };
    call(bus, "org.bluez", &d.path, "org.bluez.Device1", method, None, 30_000).await.map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn security_kinds() {
        assert_eq!(security(0, 0, 0), Security::Open);
        assert_eq!(security(1, 0, 0x188), Security::Psk);
        assert_eq!(security(1, 0, 0x588), Security::Psk); // WPA2/WPA3 mixed
        assert_eq!(security(1, 0, 0x488), Security::Sae);
        assert_eq!(security(1, 0, 0x288), Security::Enterprise);
    }
    #[test]
    fn only_profiles_for_this_device_are_used() {
        let p = |path: &str, interface: &str, mac: &[u8]| Profile { path: path.into(), interface: interface.into(), mac: mac.into() };
        let hw = [0x0c, 0xdd, 0x24, 0x81, 0xd0, 0xf8];
        assert_eq!(mac("0C:DD:24:81:D0:F8"), hw);
        // The real case: a duplicate tied to an adapter that is gone
        let both = vec![p("/s/13", "wlan1", &[]), p("/s/2", "wlan0", &[])];
        assert_eq!(usable(Some(&both), "wlan0", &hw).as_deref(), Some("/s/2"));
        // Tied to this device beats untied
        let mixed = vec![p("/s/1", "", &[]), p("/s/9", "wlan0", &[])];
        assert_eq!(usable(Some(&mixed), "wlan0", &hw).as_deref(), Some("/s/9"));
        // Untied fits any device
        assert_eq!(usable(Some(&vec![p("/s/1", "", &[])]), "wlan0", &hw).as_deref(), Some("/s/1"));
        // Only other devices: treated as not saved, so the password is asked
        assert_eq!(usable(Some(&vec![p("/s/1", "wlan1", &[]), p("/s/2", "", &[1, 2, 3, 4, 5, 6])]), "wlan0", &hw), None);
        assert_eq!(usable(None, "wlan0", &hw), None);
    }
    #[test]
    fn settings_have_the_right_dbus_type() {
        for v in [wifi_settings(Security::Open, None), wifi_settings(Security::Psk, Some("secret"))] {
            assert_eq!(v.type_().as_str(), "a{sa{sv}}");
        }
    }
}
