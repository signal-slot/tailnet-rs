//! The steps of a start that every application shares: the boot mode, the
//! network, the shells, and the loop that watches over the rest.

use crate::esp::button::Button;
use crate::esp::console::UsbSerialConsole;
use crate::esp::nvs_store::{self, NvsStore};
use crate::esp::platform::{App, EspPlatform};
use crate::esp::reset::last_reset;
use crate::esp::thread::{small_ram, spawn_thread};
use crate::shell::{Console, Platform, SavedConfig, Shell};
use anyhow::{Context, Result};
use esp_idf_svc::log::EspLogger;
use log::{info, warn};
use std::sync::Arc;
use std::time::Duration;

/// The first thing in `main`: the IDF's patches, the logger, and why the
/// chip started.
pub fn init(product: &str, version: &str) {
    esp_idf_svc::sys::link_patches();
    EspLogger::initialize_default();
    info!("{product} firmware {version} starting");
    let reset = last_reset();
    if reset.is_fault() {
        warn!("last reset: {}", reset.describe());
    } else {
        info!("last reset: {}", reset.describe());
    }
}

/// Whether this start is in setup mode: BOOT was held (`requested`), or
/// Wi-Fi or the Tailscale login is missing. Logs which.
pub fn setup_mode(store: &NvsStore, config: &Option<SavedConfig>, requested: bool) -> bool {
    let registered = nvs_store::is_registered(store);
    let wifi = nvs_store::has_wifi(config);
    info!(
        "boot mode: {}",
        if requested {
            "setup (button)"
        } else if !wifi {
            "setup (no Wi-Fi configured)"
        } else if !registered {
            "setup (Tailscale login not completed)"
        } else {
            "normal"
        }
    );
    requested || !wifi || !registered
}

/// Brings Wi-Fi up in the background (the shell can still reconfigure it)
/// and, in normal mode, starts the node.
pub fn start_network<A: App>(
    platform: &Arc<EspPlatform<A>>,
    config: &Option<SavedConfig>,
) -> Result<()> {
    let Some(cfg) = config.as_ref().filter(|c| !c.networks.is_empty()) else {
        return Ok(());
    };
    platform.wifi.set_networks(cfg.networks.clone());
    let w = platform.wifi.clone();
    spawn_thread(
        "wifi-connect",
        6 * 1024,
        false,
        Box::new(move || {
            if let Err(e) = w.connect_best(Duration::from_secs(30)) {
                warn!("wifi: {e}");
            }
        }),
    )?;
    if !platform.setup_mode {
        platform
            .start_node()
            .map_err(|e| anyhow::anyhow!(e))
            .context("node")?;
    }
    Ok(())
}

/// The shell on the chip's USB Serial/JTAG port. In setup mode the wizard
/// runs when a terminal opens; in normal mode the shell is quiet until a key
/// is pressed.
pub fn spawn_usb_shell<A: App>(
    platform: &Arc<EspPlatform<A>>,
    mut cdc: UsbSerialConsole,
) -> Result<()> {
    let p = platform.clone();
    spawn_thread(
        "shell-usb",
        small_ram(12 * 1024, 8 * 1024),
        false,
        Box::new(move || {
            while !cdc.terminal_open() {
                std::thread::sleep(Duration::from_millis(100));
            }
            std::thread::sleep(Duration::from_millis(300));
            let setup = p.setup_mode;
            Shell::new(&mut cdc, p.as_ref()).run(setup, !setup);
        }),
    )?;
    Ok(())
}

/// A shell on another console (a UART that also carries the log), quiet
/// until Enter.
pub fn spawn_quiet_shell<A: App, C: Console + Send + 'static>(
    platform: &Arc<EspPlatform<A>>,
    name: &str,
    mut console: C,
) -> Result<()> {
    let p = platform.clone();
    spawn_thread(
        name,
        12 * 1024,
        false,
        Box::new(move || Shell::new(&mut console, p.as_ref()).run(false, true)),
    )?;
    Ok(())
}

/// Periodic status log, subscribed to the Task Watchdog. Building the status
/// takes the node, magicsock and DERP locks, so a deadlock or a stuck network
/// thread stops this loop and the watchdog (60 s, panic and reboot) fires.
/// Meant for the main task, which has nothing else to do by then: a thread
/// of its own would cost a stack.
///
/// With `boot_button` (normal mode) it also watches the BOOT button: held
/// for a second, the device restarts, and since the button is still down
/// when the firmware looks at it, into setup mode. A board whose only USB
/// port is the chip's own cannot get there by holding BOOT while it is
/// plugged in: the chip reads the button first and waits for a download. A
/// restart by software does not read it again.
pub fn supervise<A: App>(platform: Arc<EspPlatform<A>>, boot_button: Option<Button>) -> ! {
    unsafe {
        esp_idf_svc::sys::esp_task_wdt_add(core::ptr::null_mut());
    }
    let mut tick = 0u32;
    loop {
        let mut held = 0;
        for _ in 0..50 {
            std::thread::sleep(Duration::from_millis(100));
            held = match &boot_button {
                Some(b) if b.is_pressed() => held + 1,
                _ => 0,
            };
            if held >= 10 {
                info!("BOOT held: restarting into setup mode");
                std::thread::sleep(Duration::from_millis(100));
                unsafe { esp_idf_svc::sys::esp_restart() }
            }
        }
        let s = platform.status();
        unsafe {
            esp_idf_svc::sys::esp_task_wdt_reset();
        }
        tick += 1;
        if tick % 6 == 0 {
            let app: String = s
                .app
                .iter()
                .map(|(label, text)| format!(" {}={text}", label.to_lowercase()))
                .collect();
            info!(
                "status: wifi={} node={:?} derp={} peers={}{app} heap={}",
                s.wifi, s.node, s.derp, s.peers, s.heap
            );
        }
    }
}
