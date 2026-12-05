# tailnet-rs

What a small device needs to join a Tailscale network (a tailnet) by itself, in Rust: the node, the setup shell, and the ESP32 platform under them.
It is one crate, [`tailnet`](https://crates.io/crates/tailnet); features choose what is built.
There is no tailscaled: the node speaks the control protocol, WireGuard, DERP and disco itself.

It is the common part of the devices built on it:

- [serial-over-tailnet](https://github.com/signal-slot/serial-over-tailnet): the serial console of a board, on the tailnet.
- [eplug-bt-over-tailnet](https://github.com/signal-slot/eplug-bt-over-tailnet): Bluetooth smart plugs, switched from the tailnet.

## The crate

| Part | Feature | Contents |
| --- | --- | --- |
| the node (the crate's root modules) | always; `std` (default) adds the drivers | Control plane (ts2021 Noise and a minimal HTTP/2), WireGuard, DERP, disco, STUN, TCP termination with smoltcp. State machines without I/O that build with `alloc` alone, and drivers for `std` (a host, ESP-IDF) that run them on threads. |
| `shell` | always | The setup shell on a serial console: Wi-Fi, hostname, Tailscale login, status, reset. Needs only `alloc`; I/O and the device are traits, so the wizard is tested on the host. The device adds its own commands, status lines and settings through the same trait. |
| `esp` | `esp` | An ESP32 under ESP-IDF (`esp-idf-svc`): Wi-Fi, the store in NVS, TLS for the node, the consoles, the shell's platform, and the steps of a start (boot mode, network, shells, watchdog loop). Builds only for an ESP-IDF target. |
| | `small-ram` | Smaller stacks and buffers, for a device with a few hundred kilobytes of RAM in all (the ESP32-C3, the Raspberry Pi Pico 2 W). |

`tools/hostnode` (not published) runs the node on Linux for verification: it joins a real tailnet and serves an echo server.

The node is split into these modules.

| Module | Contents |
| --- | --- |
| `controlbase`, `h2`, `control` | `/key` fetch, Noise IK handshake over `POST /ts2021`, `/machine/register` and `/machine/map` over HTTP/2. `/key` is always TLS; the Noise transport tries plain :80 first and falls back to TLS. |
| `wireguard` | Noise IKpsk2 handshake (initiator and responder), transport, replay window, rekey and keepalive timers. |
| `derp` | DERP relay client (TLS, fast-start, ping/pong, NotePreferred). |
| `disco`, `stun` | ping, pong and call-me-maybe for direct paths; public endpoint discovery with STUN. |
| `magicsock` | Path selection between UDP and DERP, handshake handling, peer table. |
| `netstack` | TCP termination on the tailnet addresses with smoltcp. |
| `node` | Ties the above together in threads. Keys persist in NVS or a file. |

## Using it

An ESP32 firmware:

```toml
[dependencies]
tailnet = { version = "0.1", features = ["esp"] }
```

A target without an operating system (the Pico 2 W) takes the node and the shell without `std`:

```toml
[dependencies]
tailnet = { version = "0.1", default-features = false, features = ["small-ram"] }
```

On an ESP32 the firmware implements `tailnet::esp::App` (its name, its commands in the shell, its lines of `status`) and its `main` puts the steps of `tailnet::esp::boot` together around what the device does:

```rust
boot::init(PRODUCT, VERSION);
let store = Arc::new(NvsStore::open(nvs_part.clone(), "myapp")?);
let config = nvs_store::load_config(store.as_ref());
let setup_mode = boot::setup_mode(&store, &config, boot_button.held_at_boot());
let wifi = WifiManager::new(peripherals.modem, sysloop, nvs_part, None)?;
let platform = Arc::new(EspPlatform::new(store, wifi, setup_mode, MyApp::new()));
boot::start_network(&platform, &config)?;
if !setup_mode {
    let node = platform.node().expect("started in normal mode");
    // listen on the tailnet: node.listen(port)
}
boot::spawn_usb_shell(&platform, usb_console)?;
boot::supervise(platform, (!setup_mode).then_some(boot_button))
```

The firmware keeps what belongs to the ESP-IDF build: its `sdkconfig.defaults`, its partition table and its `.cargo/config.toml`.
`examples/esp` is the smallest such firmware, a TCP echo on the tailnet; CI builds it.

A board without PSRAM (the ESP32-C3) adds the feature `small-ram`.

## Building and testing

```bash
cargo test                                                  # the node and the shell on the host
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p tailnet --no-default-features --target thumbv8m.main-none-eabihf -- -D warnings   # without std
cargo run -p hostnode -- probe-control                      # control-plane check (an AuthURL from a keyless registration is enough)
cargo run -p hostnode -- run --hostname tailnet-test        # join a real tailnet and serve an echo server (prints the approval URL)
```

`hostnode run` stores its keys in plain text in `hostnode-state.json`.

The feature `esp` needs the `esp` toolchain (`espup`) and `ldproxy`; build it through a firmware:

```bash
cd examples/esp
cargo build --release          # ESP32-S3; ESP-IDF is fetched into .embuild/ on the first build
```

## License

MIT.
