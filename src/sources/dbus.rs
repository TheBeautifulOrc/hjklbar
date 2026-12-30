//! Talking to system services over D-Bus: shared helpers, and logind (power, brightness).
//! NetworkManager is in network.rs, BlueZ in bluetooth.rs.
use gtk4::gio::{self, prelude::*};
use gtk4::glib::{self, Variant, variant::ObjectPath};
use std::collections::HashMap;

pub type Props = HashMap<String, Variant>;
pub type Objects = HashMap<String, HashMap<String, Props>>;

pub fn entries(v: &Variant) -> impl Iterator<Item = (String, Variant)> + '_ {
    v.iter().map(|e| (e.child_value(0).str().unwrap_or_default().to_owned(), e.child_value(1)))
}
pub fn props(v: &Variant) -> Props {
    entries(v).filter_map(|(k, v)| Some((k, v.as_variant()?))).collect()
}
pub fn get<T: glib::variant::FromVariant>(p: Option<&Props>, k: &str) -> Option<T> {
    p?.get(k)?.get()
}
pub fn string(p: Option<&Props>, k: &str) -> String {
    p.and_then(|p| p.get(k)).and_then(|v| v.str().map(str::to_owned)).unwrap_or_default()
}
pub fn path(p: &str) -> Variant {
    ObjectPath::try_from(p.to_owned()).map(|p| p.to_variant()).expect("valid object path")
}

/// Calls that only read; everything else is skipped in a dry run.
const READS: [&str; 4] = ["GetManagedObjects", "GetSettings", "Get", "RequestScan"];

pub async fn call(
    bus: &gio::DBusConnection,
    name: &str,
    obj: &str,
    iface: &str,
    method: &str,
    args: Option<Variant>,
    ms: i32,
) -> Result<Variant, String> {
    // The arguments may contain a password, so they are not logged
    if !READS.contains(&method) && crate::dry_run(&format!("{method} on {obj}")) {
        return Err(format!("Dry run: {method}"));
    }
    bus.call_future(Some(name), obj, iface, method, args.as_ref(), None, gio::DBusCallFlags::NONE, ms).await.map_err(
        |mut e| {
            gio::DBusError::strip_remote_error(&mut e);
            e.message().to_owned()
        },
    )
}
pub async fn set(
    bus: &gio::DBusConnection,
    name: &str,
    obj: &str,
    iface: &str,
    prop: &str,
    v: Variant,
) -> Result<(), String> {
    let args = Variant::tuple_from_iter([iface.to_variant(), prop.to_variant(), Variant::from_variant(&v)]);
    call(bus, name, obj, "org.freedesktop.DBus.Properties", "Set", Some(args), 10_000).await.map(drop)
}
pub async fn objects(bus: &gio::DBusConnection, name: &str, root: &str) -> Objects {
    match call(bus, name, root, "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", None, 5000).await {
        Ok(v) => {
            entries(&v.child_value(0)).map(|(p, i)| (p, entries(&i).map(|(n, p)| (n, props(&p))).collect())).collect()
        }
        Err(_) => Objects::new(),
    }
}

/// Calls `f` whenever the service reports a change. Lives as long as the program.
pub fn watch(bus: &gio::DBusConnection, name: &str, f: impl Fn() + 'static) {
    std::mem::forget(bus.subscribe_to_signal(
        Some(name),
        None,
        None,
        None,
        None,
        gio::DBusSignalFlags::NONE,
        move |_| f(),
    ));
}

pub fn set_brightness(bus: &gio::DBusConnection, device: &str, value: u64) {
    let (bus, args) = (bus.clone(), ("backlight", device, value as u32).to_variant());
    glib::spawn_future_local(async move {
        let r = call(
            &bus,
            "org.freedesktop.login1",
            "/org/freedesktop/login1/session/auto",
            "org.freedesktop.login1.Session",
            "SetBrightness",
            Some(args),
            2000,
        )
        .await;
        if let Err(e) = r {
            eprintln!("hjklbar: brightness: {e}");
        }
    });
}

/// `method` is "Sleep", "Hibernate", "PowerOff" or "Reboot". Sleep is what systemd is set up for: suspend, hibernate or one after the other.
pub async fn power(bus: &gio::DBusConnection, method: &str) -> Result<(), String> {
    // Sleep takes flags, the others whether they may ask for a password
    let args = if method == "Sleep" { (0u64,).to_variant() } else { (true,).to_variant() };
    call(
        bus,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
        method,
        Some(args),
        60_000,
    )
    .await
    .map(drop)
}

/// Whether logind would do this right now without a password. Hibernation, for one, needs enough swap on a disk.
/// Waits for the answer, so that the panel opens with the right buttons; logind replies within milliseconds.
pub fn can(bus: &gio::DBusConnection, method: &str) -> bool {
    bus.call_sync(
        Some("org.freedesktop.login1"),
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
        &format!("Can{method}"),
        None,
        None,
        gio::DBusCallFlags::NONE,
        500,
        gio::Cancellable::NONE,
    )
    .is_ok_and(|v| v.child_value(0).str() == Some("yes"))
}
