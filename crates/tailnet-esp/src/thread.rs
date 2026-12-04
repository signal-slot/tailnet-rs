//! Threads: where their stacks are, and what they are called.

use std::sync::{Arc, Mutex};
use tsnode::net::Spawner;

/// Thread spawner that puts the stacks of network worker threads in PSRAM.
/// Threads that may write flash (NVS) must keep internal-RAM stacks because
/// the flash cache is disabled during writes; only the control thread does.
///
/// On a chip without PSRAM the node's worker stacks are small, and a DERP
/// thread, which runs a TLS connection, gets more than the others.
pub fn spawner() -> Spawner {
    Arc::new(|name: &str, stack: usize, f: Box<dyn FnOnce() + Send>| {
        let stack = if name.starts_with("derp-") {
            stack.max(small_ram(0, 8 * 1024))
        } else {
            stack
        };
        spawn_thread(name, stack, name != "control", f)
    })
}

/// `normal`, or `small` on a board without PSRAM (feature `small-ram`; the
/// XIAO ESP32C3 is one), where
/// every stack and buffer comes out of the 300 KB or so of internal RAM. The
/// small stacks leave a few kilobytes above the most each thread was seen to
/// use.
pub const fn small_ram(normal: usize, small: usize) -> usize {
    if cfg!(feature = "small-ram") {
        small
    } else {
        normal
    }
}

pub fn spawn_thread(
    name: &str,
    stack: usize,
    psram: bool,
    f: Box<dyn FnOnce() + Send>,
) -> std::io::Result<()> {
    use esp_idf_svc::hal::task::thread::{MallocCap, ThreadSpawnConfiguration};
    let cfg = ThreadSpawnConfiguration {
        name: Some(task_name(name)),
        stack_size: stack,
        inherit: false,
        // A chip without PSRAM (the ESP32-C3) has only internal RAM.
        stack_alloc_caps: if psram && cfg!(not(feature = "small-ram")) {
            MallocCap::Spiram | MallocCap::Cap8bit
        } else {
            MallocCap::Internal | MallocCap::Cap8bit
        },
        ..Default::default()
    };
    cfg.set()
        .map_err(|e| std::io::Error::other(format!("thread config: {e}")))?;
    let r = std::thread::Builder::new()
        .name(name.to_string())
        .stack_size(stack)
        .spawn(f)
        .map(|_| ());
    let _ = ThreadSpawnConfiguration::default().set();
    r
}

/// The FreeRTOS task name for a thread, so that a stack overflow or a
/// watchdog report names it (they all read "pthread" otherwise). Task names
/// live for ever and are at most 15 characters, so threads with numbered
/// names (`derp-7`, `bridge-rx35930`) share the name without the number.
fn task_name(name: &str) -> &'static core::ffi::CStr {
    static NAMES: Mutex<Vec<&'static core::ffi::CStr>> = Mutex::new(Vec::new());
    let base = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let base = base.strip_suffix('-').unwrap_or(base);
    let base: String = base.chars().filter(|c| *c != '\0').take(15).collect();
    let mut names = NAMES.lock().unwrap();
    if let Some(known) = names.iter().find(|n| n.to_bytes() == base.as_bytes()) {
        return known;
    }
    let Ok(new) = std::ffi::CString::new(base) else {
        return c"pthread";
    };
    // Leaked on purpose: one per kind of thread.
    let new: &'static core::ffi::CStr = Box::leak(new.into_boxed_c_str());
    names.push(new);
    new
}
