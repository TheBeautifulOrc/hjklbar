//! Everything that reads or changes the system. Each part delivers plain data; ctx.rs keeps the newest.
pub mod audio;
pub mod bluetooth;
pub mod dbus;
pub mod displays;
pub mod hypr;
pub mod network;
pub mod settings;
pub mod sys;
