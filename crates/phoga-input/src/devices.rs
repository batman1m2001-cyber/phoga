//! Finding the real keyboards, and the pointers we watch for clicks.

use anyhow::{Context, Result};
use evdev::{Device, KeyCode};
use std::path::{Path, PathBuf};

/// The name we give our own virtual keyboard, so we never grab ourselves.
pub const VIRTUAL_NAME: &str = "phoga virtual keyboard";

/// The fake keyboard `phoga selftest` creates.
pub const SELFTEST_NAME: &str = "phoga selftest keyboard";

/// The virtual keyboard the daemon under test writes to.
///
/// Distinct from [`VIRTUAL_NAME`] so the test can tell its own daemon's output from a
/// service daemon's. With both called the same thing, the test grabbed whichever node it
/// found first — and when that was the service's, it swallowed everything the person at
/// the machine typed for as long as the test ran.
pub const SELFTEST_SINK_NAME: &str = "phoga selftest output";

/// Every device phoga itself creates is named with this prefix.
pub const OWN_PREFIX: &str = "phoga ";

/// Is this one of phoga's own devices?
///
/// Grabbing one would be a loop at best: phoga reading what phoga just typed. A prefix
/// rather than a list because the set grows — the daemon's output, the test's fake
/// keyboard, the test daemon's output — and a device phoga forgot to exclude is not a
/// small bug.
pub fn is_own_device(name: &str) -> bool {
    name.starts_with(OWN_PREFIX)
}

/// A device we are interested in, with the path kept for logging and for re-opening.
pub struct Found {
    pub path: PathBuf,
    pub name: String,
    pub device: Device,
}

/// Does this device look like a keyboard someone types words on?
///
/// The test is "can it produce letters": a device advertising the whole alphabet plus
/// space. Power buttons, consumer-control endpoints and the "System Control" interfaces
/// that wireless dongles expose all advertise a handful of keys and would otherwise be
/// grabbed for nothing — a real problem on a dongle that presents six endpoints.
pub fn is_typing_keyboard(dev: &Device) -> bool {
    let Some(keys) = dev.supported_keys() else {
        return false;
    };
    let alphabet = [
        KeyCode::KEY_A,
        KeyCode::KEY_E,
        KeyCode::KEY_I,
        KeyCode::KEY_O,
        KeyCode::KEY_U,
        KeyCode::KEY_Z,
        KeyCode::KEY_SPACE,
        KeyCode::KEY_BACKSPACE,
    ];
    alphabet.iter().all(|k| keys.contains(*k))
}

/// Does this device have mouse buttons? A click moves the caret, so it ends a word.
pub fn is_pointer(dev: &Device) -> bool {
    dev.supported_keys()
        .is_some_and(|k| k.contains(KeyCode::BTN_LEFT))
}

/// All typing keyboards except our own virtual one.
pub fn keyboards() -> Vec<Found> {
    collect(is_typing_keyboard)
}

/// All pointing devices.
pub fn pointers() -> Vec<Found> {
    collect(is_pointer)
}

fn collect(pred: impl Fn(&Device) -> bool) -> Vec<Found> {
    evdev::enumerate()
        .filter_map(|(path, device)| {
            let name = device.name().unwrap_or("<unnamed>").to_string();
            if is_own_device(&name) || !pred(&device) {
                return None;
            }
            Some(Found { path, name, device })
        })
        .collect()
}

/// Open one device by path.
pub fn open(path: &Path) -> Result<Found> {
    let device = Device::open(path).with_context(|| format!("opening {}", path.display()))?;
    let name = device.name().unwrap_or("<unnamed>").to_string();
    Ok(Found {
        path: path.to_path_buf(),
        name,
        device,
    })
}
