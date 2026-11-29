//! phở gà for macOS.
//!
//! The same idea as the Linux daemon — watch the keys, work out the edit, type it with
//! ordinary key events — on top of a Quartz event tap. There is no input source to
//! install: run it, grant Accessibility once, type. A `V` or an `E` in the menu bar shows
//! which language is on, and its menu holds the same settings as the Linux indicator.
//!
//! All the decisions live in `phoga_engine::Session`, which is tested on every platform.
//! What is in `mac.rs` only translates Quartz events into `Key`s and carries out the
//! `Outcome`s.

// Used by the macOS build only, but compiled and tested everywhere.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod settings;

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
mod menu;

#[cfg(target_os = "macos")]
fn main() {
    mac::main()
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("phoga-macos only runs on macOS. On Linux, install the `phoga` crate instead.");
    std::process::exit(1);
}
