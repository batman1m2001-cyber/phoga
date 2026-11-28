//! The virtual keyboard everything is typed on.
//!
//! Once the real keyboards are grabbed, nothing else reaches the display server, so this
//! device is responsible for *all* output: the keys the user pressed, the backspaces that
//! undo a half-finished word, and the Vietnamese characters that replace it.

use anyhow::{Context, Result};
use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, EventType, InputEvent, KeyCode};

use crate::keyboard::Keystroke;

/// Linux keycodes run to 255, and `KEY_RESERVED` (0) is not usable.
const MAX_KEY: u16 = 248;

/// Taps to send back to back before pausing. See [`VirtualKeyboard::tap`].
const BURST: u32 = 8;
const BREATHER: std::time::Duration = std::time::Duration::from_millis(2);

pub struct VirtualKeyboard {
    dev: VirtualDevice,
    /// Taps sent since the last pause.
    burst: u32,
}

impl VirtualKeyboard {
    /// Create the device under `name`, advertising every keycode.
    ///
    /// The name must start with [`crate::devices::OWN_PREFIX`] so that every phoga daemon
    /// knows to leave it alone.
    ///
    /// Claiming the whole range matters for more than completeness: the X11 backend types
    /// Vietnamese by binding spare keycodes to Vietnamese keysyms, and a keycode the
    /// device never advertised would be dropped by the kernel before X ever saw it.
    pub fn new(name: &str) -> Result<Self> {
        let mut keys = AttributeSet::<KeyCode>::new();
        for code in 1..=MAX_KEY {
            keys.insert(KeyCode::new(code));
        }
        let dev = VirtualDevice::builder()
            .context("opening /dev/uinput — is the uinput module loaded and writable?")?
            .name(name)
            .with_keys(&keys)
            .context("declaring keys on the virtual keyboard")?
            .build()
            .context("creating the virtual keyboard")?;
        Ok(VirtualKeyboard { dev, burst: 0 })
    }

    /// Send a raw key event. `value` is 1 for press, 0 for release, 2 for auto-repeat.
    pub fn raw(&mut self, code: KeyCode, value: i32) -> Result<()> {
        self.dev
            .emit(&[InputEvent::new(EventType::KEY.0, code.code(), value)])
            .context("emitting a key event")?;
        Ok(())
    }

    /// Press and release one key.
    ///
    /// Paced. The kernel keeps only about 64 events per reader of an input device, and
    /// one tap is four of them, so sixteen taps written in a single burst overflow the
    /// display server's queue and the kernel throws events away. A long edit — putting
    /// back a mangled word is easily a dozen backspaces and a dozen letters — would lose
    /// characters. A two millisecond pause every eight taps lets the reader catch up and
    /// is far below what anyone can perceive.
    pub fn tap(&mut self, code: KeyCode) -> Result<()> {
        self.raw(code, 1)?;
        self.raw(code, 0)?;
        self.burst += 1;
        if self.burst >= BURST {
            self.burst = 0;
            std::thread::sleep(BREATHER);
        }
        Ok(())
    }

    /// Press and release one key, holding shift if the keystroke needs it.
    ///
    /// Shift is pressed and released around each keystroke rather than held across a run.
    /// That costs two extra events per shifted character and buys correctness: a run of
    /// mixed-case text cannot leave shift stuck down if a write fails midway.
    pub fn send(&mut self, k: Keystroke) -> Result<()> {
        if k.shift {
            self.raw(KeyCode::KEY_LEFTSHIFT, 1)?;
            let r = self.tap(k.code);
            self.raw(KeyCode::KEY_LEFTSHIFT, 0)?;
            r
        } else {
            self.tap(k.code)
        }
    }

    /// Run `f` with every held modifier key temporarily released.
    ///
    /// The real keyboards are grabbed, so a modifier the user is holding was re-emitted
    /// on this device and the display server believes it is down. Both of phoga's output
    /// primitives break under that: `Ctrl`+`Backspace` deletes a whole word instead of a
    /// character, and `Shift` plus a keycode bound to a Vietnamese character selects a
    /// level that has no keysym, so nothing is typed at all. Dropping the modifiers for
    /// the duration of the edit and putting them back afterwards keeps the user's own
    /// keystrokes intact while making phoga's own unambiguous.
    pub fn without_mods<T>(
        &mut self,
        held: &[KeyCode],
        f: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        for code in held {
            self.raw(*code, 0)?;
        }
        let out = f(self);
        // Restore even if the edit failed, or the user is left with a stuck modifier.
        for code in held {
            self.raw(*code, 1)?;
        }
        out
    }

    /// Send `n` backspaces.
    pub fn backspace(&mut self, n: usize) -> Result<()> {
        for _ in 0..n {
            self.tap(KeyCode::KEY_BACKSPACE)?;
        }
        Ok(())
    }
}
