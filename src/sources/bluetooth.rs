//! Bluetooth adapter and paired devices, from BlueZ.
use super::dbus::{call, get, objects, set, string};
use gtk4::gio;
use gtk4::glib::prelude::*;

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
