//! Keyboard capture and injection: the half of phoga that touches the kernel.
//!
//! phoga reads keys by grabbing the real keyboards with `EVIOCGRAB` and writes them back
//! out through a `uinput` virtual keyboard. Grabbing is exclusive, so once it starts,
//! *every* key has to be re-emitted — including the ones phoga has no interest in. That
//! is the price of the design, and what buys the universality: the display server, the
//! toolkit and the application all see ordinary hardware key events, with no preedit to
//! render and no input-method protocol to get wrong.

pub mod devices;
pub mod keyboard;
pub mod virtual_kbd;

pub use devices::{is_own_device, keyboards, pointers, Found};
pub use keyboard::{breaks_word, is_modifier, AsciiResolver, CharResolver, Keystroke, Mods};
pub use virtual_kbd::VirtualKeyboard;
