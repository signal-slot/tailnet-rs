//! `crate::shell::Platform` for the ESP32: wires the setup shell to Wi-Fi,
//! NVS and the Tailscale node, and to the application ([`App`]).

use crate::esp::nvs_store::{self, NvsStore};
use crate::esp::reset::last_reset;
use crate::esp::thread::{small_ram, spawn_thread, spawner};
use crate::esp::tls::EspDialer;
use crate::esp::wifi::WifiManager;
use crate::node::{Node, NodeConfig, NodeState as TsState};
use crate::shell::{ApInfo, NodeState, Platform, SavedConfig, StatusSnapshot};
use esp_idf_svc::sys;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What the device is for: its name, and its own part of the setup shell.
/// Its settings live in the platform's store, under keys of its own.
pub trait App: Sized + Send + Sync + 'static {
    /// The product's name, for the banner and the log.
    fn product(&self) -> &str;
    /// The firmware's version.
    fn version(&self) -> &str;
    /// The hostname on the tailnet when none is set.
    fn default_hostname(&self) -> &str;
    /// Its lines of `status`, as label and text.
    fn status(&self, _platform: &EspPlatform<Self>) -> Vec<(String, String)> {
        Vec::new()
    }
    /// Its lines of `help`.
    fn help(&self) -> &[&str] {
        &[]
    }
    /// Runs one of its commands and returns what to say; `None` when `verb`
    /// is not one of them.
    fn command(
        &self,
        _platform: &EspPlatform<Self>,
        _verb: &str,
        _args: &[&str],
    ) -> Option<String> {
        None
    }
    /// Its settings, for the `Config:` line of `status`.
    fn config(&self, _platform: &EspPlatform<Self>) -> String {
        String::new()
    }
    /// What the wizard says before the reboot that ends it.
    fn after_setup(&self) -> &str {
        ""
    }
}

pub struct EspPlatform<A: App> {
    pub store: Arc<NvsStore>,
    pub wifi: Arc<WifiManager>,
    node: Mutex<Option<Node>>,
    pub setup_mode: bool,
    pub app: A,
}

impl<A: App> EspPlatform<A> {
    pub fn new(store: Arc<NvsStore>, wifi: Arc<WifiManager>, setup_mode: bool, app: A) -> Self {
        EspPlatform {
            store,
            wifi,
            node: Mutex::new(None),
            setup_mode,
            app,
        }
    }

    /// The node, once it is started (in normal mode, or by `login`).
    pub fn node(&self) -> Option<Node> {
        self.node.lock().unwrap().clone()
    }

    /// Builds the node configuration from the saved settings.
    pub fn node_config(&self, cfg: &SavedConfig) -> NodeConfig {
        NodeConfig {
            control_url: "https://controlplane.tailscale.com".into(),
            auth_key: cfg.auth_key.clone(),
            hostname: if cfg.hostname.is_empty() {
                self.app.default_hostname().into()
            } else {
                cfg.hostname.clone()
            },
            version: self.app.version().into(),
            udp_port: 41641,
            local_ip: None,
            // Without PSRAM (the ESP32-C3) the stacks come out of the
            // internal RAM, which has no room for the usual sizes.
            // The worker threads seal disco messages (X25519) and run
            // WireGuard from inside lwIP sends; 6 KB overflowed on the
            // ESP32-C3 (seen with heap tracing, which adds to every call).
            worker_stack: small_ram(20 * 1024, 8 * 1024),
            control_stack: small_ram(40 * 1024, 16 * 1024),
            fallback_region_code: "tok".into(),
            spawner: Some(spawner()),
        }
    }
}

impl<A: App> Platform for EspPlatform<A> {
    fn product(&self) -> &str {
        self.app.product()
    }

    fn default_hostname(&self) -> &str {
        self.app.default_hostname()
    }

    fn app_help(&self) -> &[&str] {
        self.app.help()
    }

    fn app_command(&self, verb: &str, args: &[&str]) -> Option<String> {
        self.app.command(self, verb, args)
    }

    fn app_config(&self) -> String {
        self.app.config(self)
    }

    fn after_setup(&self) -> &str {
        self.app.after_setup()
    }

    fn status(&self) -> StatusSnapshot {
        let node = self.node().map(|n| n.status());
        let (derp, peers) = match &node {
            Some(s) => (
                if s.home_derp == 0 {
                    "none".to_string()
                } else {
                    format!(
                        "region {}{}",
                        s.home_derp,
                        if s.derp_connected {
                            " (connected)"
                        } else {
                            " (down)"
                        }
                    )
                },
                {
                    let active: Vec<String> = s
                        .peers
                        .iter()
                        .filter(|p| p.active || p.has_session)
                        .map(|p| {
                            format!(
                                "{}{}",
                                p.name,
                                p.direct
                                    .map(|d| format!("@{d}"))
                                    .unwrap_or_else(|| "@derp".into())
                            )
                        })
                        .collect();
                    format!(
                        "{} known, active: {}",
                        s.peers.len(),
                        if active.is_empty() {
                            "-".into()
                        } else {
                            active.join(", ")
                        }
                    )
                },
            ),
            None => ("-".into(), "-".into()),
        };
        let heap = unsafe {
            format!(
                "free {} KB, min {} KB, internal {} KB (min {} KB, largest block {} KB)",
                sys::esp_get_free_heap_size() / 1024,
                sys::esp_get_minimum_free_heap_size() / 1024,
                sys::esp_get_free_internal_heap_size() / 1024,
                sys::heap_caps_get_minimum_free_size(sys::MALLOC_CAP_INTERNAL) / 1024,
                sys::heap_caps_get_largest_free_block(sys::MALLOC_CAP_INTERNAL) / 1024
            )
        };
        StatusSnapshot {
            firmware: self.app.version().into(),
            setup_mode: self.setup_mode,
            wifi: self.wifi.describe(),
            node: Some(self.node_state()),
            derp,
            peers,
            app: self.app.status(self),
            heap,
            last_reset: last_reset().describe(),
        }
    }

    fn scan_wifi(&self) -> Result<Vec<ApInfo>, String> {
        self.wifi.scan().map_err(|e| e.to_string())
    }

    fn connect_wifi(&self, ssid: &str, password: &str) -> Result<String, String> {
        self.wifi
            .connect(ssid, password, Duration::from_secs(20))
            .map(|ip| ip.to_string())
            .map_err(|e| e.to_string())
    }

    fn reconnect_wifi(&self) -> Result<String, String> {
        if let Some(c) = self.config() {
            self.wifi.set_networks(c.networks);
        }
        self.wifi
            .connect_best(Duration::from_secs(30))
            .map(|ip| ip.to_string())
            .map_err(|e| e.to_string())
    }

    fn config(&self) -> Option<SavedConfig> {
        nvs_store::load_config(self.store.as_ref())
    }

    fn save_config(&self, cfg: &SavedConfig) -> Result<(), String> {
        nvs_store::save_config(self.store.as_ref(), cfg).map_err(|e| e.to_string())?;
        self.wifi.set_networks(cfg.networks.clone());
        Ok(())
    }

    fn start_node(&self) -> Result<(), String> {
        let mut slot = self.node.lock().unwrap();
        if slot.is_some() {
            return Ok(());
        }
        let cfg = self.config().ok_or("not configured")?;
        let node = Node::start(
            self.node_config(&cfg),
            self.store.clone(),
            Arc::new(EspDialer),
        )
        .map_err(|e| e.to_string())?;
        if cfg.auth_key.is_some() {
            // Once registered the key is not needed again; drop it from flash.
            let (n, store) = (node.clone(), self.store.clone());
            let _ = spawn_thread(
                "authkey-scrub",
                6 * 1024,
                true,
                Box::new(move || {
                    while !matches!(n.status().state, TsState::Running) {
                        std::thread::sleep(Duration::from_secs(5));
                    }
                    match nvs_store::forget_auth_key(store.as_ref()) {
                        Ok(()) => log::info!("auth key removed from flash after registration"),
                        Err(e) => log::warn!("could not remove auth key: {e}"),
                    }
                }),
            );
        }
        *slot = Some(node);
        Ok(())
    }

    fn node_state(&self) -> NodeState {
        match self.node() {
            None => NodeState::Off,
            Some(n) => {
                let s = n.status();
                match s.state {
                    TsState::Starting | TsState::ConnectingControl | TsState::Registering => {
                        NodeState::Connecting
                    }
                    TsState::NeedsLogin(url) => NodeState::NeedsLogin(url),
                    TsState::Running => NodeState::Running {
                        addresses: s.addresses.iter().map(|a| a.to_string()).collect(),
                        dns_name: s.dns_name,
                    },
                    TsState::Error(e) => NodeState::Error(e),
                }
            }
        }
    }

    fn is_registered(&self) -> bool {
        nvs_store::is_registered(self.store.as_ref())
    }

    fn factory_reset(&self) -> Result<(), String> {
        nvs_store::factory_reset(self.store.as_ref()).map_err(|e| e.to_string())
    }

    fn reboot(&self) -> ! {
        std::thread::sleep(Duration::from_millis(300));
        unsafe { sys::esp_restart() }
    }
}
