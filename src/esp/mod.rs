//! What a device on an ESP32 needs to join a tailnet by itself, whatever it
//! is for: Wi-Fi, the store in NVS, TLS for the node, the setup shell's
//! consoles and platform, and the steps of a start.
//!
//! The application supplies an [`App`] (its name, its commands, its lines of
//! status) and its `main` puts the steps of [`boot`] together around what it
//! does itself.

pub mod boot;
pub mod button;
pub mod console;
pub mod flash_mode;
pub mod nvs_store;
pub mod platform;
pub mod reset;
pub mod thread;
pub mod tls;
pub mod wifi;

pub use platform::{App, EspPlatform};
pub use thread::{small_ram, spawn_thread};
