//! `tailnet`: what a small device needs to join a Tailscale network (a
//! tailnet) by itself. There is no tailscaled: the node speaks the control
//! protocol, WireGuard, DERP and disco itself.
//!
//! The node, bottom up:
//! - [`crypto`], [`noise`], [`keys`]: primitives.
//! - [`controlbase`], [`hpack`]/[`h2`], [`controlconn`]: the ts2021 control-plane connection.
//! - [`wireguard`], [`disco`], [`derp`], [`stun`], [`magicsock`]: the data plane.
//! - [`netstack`]: smoltcp-based TCP termination on the node's tailnet addresses.
//! - [`node`]: the node's decisions (registration, map handling).
//!
//! These are state machines without I/O: they need only `alloc`, and the
//! time is passed in. The `std` feature (default) adds the drivers that run
//! them on threads with sockets: `node::Node`, `magicsock::MagicSock`,
//! `netstack::NetStack`, `derp::DerpClient`, `control` and `net`.
//!
//! Above the node:
//! - [`shell`]: the setup shell on a serial console (Wi-Fi, hostname,
//!   Tailscale login, status), with room for the device's own commands.
//!   Needs only `alloc`.
//! - `esp` (feature `esp`): an ESP32 under ESP-IDF: Wi-Fi, the store in NVS,
//!   TLS, the shell's consoles and platform, and the steps of a start.
//!
//! Keys and nonces come from `getrandom`. On a target without an operating
//! system, register the hardware's random source with
//! `getrandom::register_custom_getrandom!`.

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

#[cfg(feature = "std")]
pub mod control;
pub mod controlbase;
pub mod controlconn;
pub mod crypto;
pub mod derp;
pub mod disco;
#[cfg(feature = "esp")]
pub mod esp;
pub mod filter;
pub mod h2;
pub mod hpack;
pub mod http1;
pub mod keys;
pub mod magicsock;
#[cfg(feature = "std")]
pub mod net;
pub mod netstack;
pub mod node;
pub mod noise;
pub mod shell;
pub mod stun;
pub mod time;
pub mod types;
pub mod wireguard;
