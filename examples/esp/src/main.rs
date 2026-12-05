//! The smallest firmware on `tailnet` with the feature `esp`: an ESP32-S3
//! (a Seeed Studio XIAO ESP32S3) that joins a tailnet by itself and echoes
//! what it is sent on TCP port 7.
//!
//! Setup is in the shell on its USB port (`screen /dev/ttyACM0`): Wi-Fi, a
//! hostname, the Tailscale login. After the reboot:
//!
//!     $ nc echo 7

use anyhow::{Context, Result};
use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::peripherals::Peripherals;
use esp_idf_svc::nvs::EspDefaultNvsPartition;
use log::{info, warn};
use std::sync::Arc;
use std::time::Duration;
use tailnet::esp::nvs_store::{self, NvsStore};
use tailnet::esp::{boot, button, console, flash_mode, wifi, App, EspPlatform};
use tailnet::node::Node;

const PRODUCT: &str = "esp-echo";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const PORT: u16 = 7;

/// This firmware's part of the setup shell: a name, and one line of status.
struct Echo;

impl App for Echo {
    fn product(&self) -> &str {
        PRODUCT
    }

    fn version(&self) -> &str {
        VERSION
    }

    fn default_hostname(&self) -> &str {
        "echo"
    }

    fn status(&self, platform: &EspPlatform<Self>) -> Vec<(String, String)> {
        let echo = if platform.setup_mode {
            "off (setup mode)".into()
        } else {
            format!("TCP port {PORT}")
        };
        vec![("Echo".into(), echo)]
    }
}

fn main() -> Result<()> {
    boot::init(PRODUCT, VERSION);

    let peripherals = Peripherals::take()?;
    let sysloop = EspSystemEventLoop::take()?;
    flash_mode::match_bootloader();
    let nvs_part = EspDefaultNvsPartition::take()?;
    let store = Arc::new(NvsStore::open(nvs_part.clone(), "echo")?);

    // BOOT is GPIO0 on the ESP32-S3.
    let mut boot_button = button::Button::new(peripherals.pins.gpio0)?;
    let config = nvs_store::load_config(store.as_ref());
    let setup_mode = boot::setup_mode(&store, &config, boot_button.held_at_boot());

    // This board's own antenna does not take the full transmit power.
    let wifi =
        wifi::WifiManager::new(peripherals.modem, sysloop, nvs_part, Some(60)).context("wifi")?;
    let _sntp = esp_idf_svc::sntp::EspSntp::new_default().ok();

    // USB D- and D+ are GPIO19 and GPIO20 on the ESP32-S3.
    let usb = console::UsbSerialConsole::install(
        peripherals.usb_serial,
        peripherals.pins.gpio19,
        peripherals.pins.gpio20,
    );

    let platform = Arc::new(EspPlatform::new(store, wifi, setup_mode, Echo));
    boot::start_network(&platform, &config)?;

    if !setup_mode {
        let node = platform.node().expect("node started in normal mode");
        tailnet::esp::spawn_thread("echo", 8 * 1024, true, Box::new(move || echo(node)))
            .context("echo")?;
    }

    match usb {
        Ok(usb) => boot::spawn_usb_shell(&platform, usb)?,
        Err(e) => warn!("USB serial console unavailable: {e:#}"),
    }
    boot::supervise(platform, (!setup_mode).then_some(boot_button))
}

/// One client at a time: what it sends comes back.
fn echo(node: Node) {
    let listener = node.listen(PORT);
    info!("echo: listening on tailnet port {PORT}");
    let mut buf = [0u8; 512];
    loop {
        let Some(conn) = listener.accept(Duration::from_secs(1)) else {
            continue;
        };
        loop {
            match conn.read(&mut buf, Duration::from_secs(60)) {
                Ok(n) if n > 0 => {
                    if conn.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                _ => break,
            }
        }
        conn.close();
    }
}
