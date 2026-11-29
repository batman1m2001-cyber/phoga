//! The Quartz side: an event tap in, synthetic key events out.

use core_foundation::base::TCFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::mach_port::CFMachPortRef;
use core_foundation::runloop::{kCFRunLoopCommonModes, CFRunLoop};
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventTapProxy, CGEventType, EventField,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use foreign_types::ForeignType;
use phoga_engine::{Config, Key, Method, Outcome, Session, ToneStyle, Transform};
use std::cell::{Cell, RefCell};
use std::os::raw::c_ulong;
use std::rc::Rc;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
    static kAXTrustedCheckOptionPrompt: CFStringRef;
    fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
    fn CGEventKeyboardGetUnicodeString(
        event: core_graphics::sys::CGEventRef,
        max_len: c_ulong,
        actual_len: *mut c_ulong,
        buf: *mut u16,
    );
}

/// Marks the events phoga posts, so the tap never mistakes its own typing for the user's.
const OURS: i64 = 0x70686f6761; // "phoga"

// Virtual keycodes, from Carbon's Events.h. These are positions on the keyboard, not
// characters, which is what makes them safe to match on for the non-printing keys.
const KC_RETURN: u16 = 36;
const KC_TAB: u16 = 48;
const KC_DELETE: u16 = 51; // the key labelled "delete": backspace
const KC_ESCAPE: u16 = 53;
const KC_KEYPAD_ENTER: u16 = 76;

/// Keys that move the caret or do something other than type: F-keys, Home/End, Page
/// Up/Down, forward delete, Help, and the arrows.
fn leaves_the_word(keycode: u16) -> bool {
    matches!(keycode, 96..=126)
}

struct State {
    session: Session,
    /// Control and Shift are down with nothing else pressed since: releasing them toggles.
    armed: bool,
}

pub fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_help();
        return;
    }
    if args.first().map(String::as_str) == Some("install") {
        if let Err(e) = install(&args[1..]) {
            eprintln!("phoga: {e}");
            std::process::exit(1);
        }
        return;
    }
    let cfg = match parse_config(&args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("phoga: {e}\n");
            print_help();
            std::process::exit(2);
        }
    };

    wait_for_accessibility();

    let state = Rc::new(RefCell::new(State {
        session: Session::new(cfg),
        armed: false,
    }));
    // The tap's own port, needed inside the callback to switch the tap back on. It does
    // not exist until the tap does, hence the cell.
    let port: Rc<Cell<CFMachPortRef>> = Rc::new(Cell::new(std::ptr::null_mut()));

    let tap = {
        let state = Rc::clone(&state);
        let port = Rc::clone(&port);
        CGEventTap::new(
            CGEventTapLocation::Session,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            vec![
                CGEventType::KeyDown,
                CGEventType::FlagsChanged,
                CGEventType::LeftMouseDown,
                CGEventType::RightMouseDown,
                CGEventType::OtherMouseDown,
            ],
            move |proxy, etype, event| {
                on_event(&state, port.get(), proxy, etype, event);
                // `None` means "deliver the event as it now is". Swallowing is done by
                // turning the event into a null event; see `swallow`.
                None
            },
        )
    };
    let Ok(tap) = tap else {
        eprintln!(
            "phoga: could not create the event tap. Check System Settings → Privacy & \
             Security → Accessibility, and that no other tool has secure input enabled."
        );
        std::process::exit(1);
    };
    port.set(tap.mach_port.as_concrete_TypeRef());

    let Ok(source) = tap.mach_port.create_runloop_source(0) else {
        eprintln!("phoga: could not attach the event tap to the run loop");
        std::process::exit(1);
    };
    unsafe {
        CFRunLoop::get_current().add_source(&source, kCFRunLoopCommonModes);
    }
    tap.enable();
    eprintln!("phoga: running. Control+Shift turns Vietnamese on and off; Esc undoes a word.");
    CFRunLoop::run_current();
}

fn on_event(
    state: &Rc<RefCell<State>>,
    port: CFMachPortRef,
    proxy: CGEventTapProxy,
    etype: CGEventType,
    event: &CGEvent,
) {
    let mut st = state.borrow_mut();
    match etype {
        // macOS switches a tap off if its callback is ever slow, and never back on. If
        // that were left alone, phoga would silently stop composing until restarted.
        CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
            if !port.is_null() {
                unsafe { CGEventTapEnable(port, true) };
            }
        }
        // A click moves the caret, so the word in progress is over.
        CGEventType::LeftMouseDown | CGEventType::RightMouseDown | CGEventType::OtherMouseDown => {
            st.armed = false;
            st.session.on_key(Key::Away);
        }
        CGEventType::FlagsChanged => on_flags(&mut st, event.get_flags()),
        CGEventType::KeyDown => on_key_down(&mut st, proxy, event),
        _ => {}
    }
}

/// Control+Shift, pressed and released with nothing in between, toggles Vietnamese.
fn on_flags(st: &mut State, flags: CGEventFlags) {
    let chord = CGEventFlags::CGEventFlagControl | CGEventFlags::CGEventFlagShift;
    let held =
        flags & (chord | CGEventFlags::CGEventFlagAlternate | CGEventFlags::CGEventFlagCommand);
    if held == chord {
        st.armed = true;
    } else if st.armed && chord.contains(held) {
        // One of the two came back up while the chord was intact.
        st.armed = false;
        let on = !st.session.is_enabled();
        st.session.set_enabled(on);
        announce(on);
    } else {
        st.armed = false;
    }
}

fn on_key_down(st: &mut State, proxy: CGEventTapProxy, event: &CGEvent) {
    if event.get_integer_value_field(EventField::EVENT_SOURCE_USER_DATA) == OURS {
        return;
    }
    // Any real key means Control+Shift was a shortcut, not the toggle.
    st.armed = false;

    let flags = event.get_flags();
    let keycode = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE) as u16;
    let repeating = event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) != 0;
    let shortcut = flags.intersects(
        CGEventFlags::CGEventFlagControl
            | CGEventFlags::CGEventFlagAlternate
            | CGEventFlags::CGEventFlagCommand,
    );

    let key = if repeating || shortcut || leaves_the_word(keycode) {
        // A held key wants the literal key repeated, not a diacritic.
        Key::Away
    } else {
        match keycode {
            KC_DELETE => Key::Backspace,
            KC_ESCAPE => Key::Undo,
            KC_RETURN | KC_KEYPAD_ENTER | KC_TAB => Key::Finish,
            // Ask the system what this key types, so the user's layout and the state of
            // Shift and Caps Lock are honoured without phoga knowing anything about them.
            _ => typed_char(event).map_or(Key::Away, Key::Char),
        }
    };

    match st.session.on_key(key) {
        Outcome::Pass => {}
        Outcome::Replace(edit) => {
            perform(proxy, &edit);
            swallow(event);
        }
        Outcome::Before(edit) => {
            // The edit has to land before this key. Posting is the only ordering phoga
            // controls, so the key itself is swallowed and posted again after the edit.
            perform(proxy, &edit);
            tap_key(proxy, keycode, flags, None);
            swallow(event);
        }
    }
}

/// The single character this key press types, if it types exactly one printable one.
fn typed_char(event: &CGEvent) -> Option<char> {
    let mut buf = [0u16; 4];
    let mut len: c_ulong = 0;
    unsafe {
        CGEventKeyboardGetUnicodeString(
            event.as_ptr(),
            buf.len() as c_ulong,
            &mut len,
            buf.as_mut_ptr(),
        );
    }
    let len = (len as usize).min(buf.len());
    let mut chars = char::decode_utf16(buf[..len].iter().copied());
    let c = chars.next()?.ok()?;
    if chars.next().is_some() || c.is_control() {
        return None;
    }
    Some(c)
}

/// Stop an event going any further.
///
/// The tap wrapper in the `core-graphics` crate cannot return "no event", so the event is
/// neutralised in place instead: a null event is delivered to nobody.
fn swallow(event: &CGEvent) {
    event.set_type(CGEventType::Null);
}

/// Carry out an edit: backspaces, then text.
fn perform(proxy: CGEventTapProxy, edit: &Transform) {
    for _ in 0..edit.backspaces {
        tap_key(proxy, KC_DELETE, CGEventFlags::CGEventFlagNull, None);
    }
    let mut utf8 = [0u8; 4];
    for c in edit.insert.chars() {
        // One event per character. A key event can carry a longer string, but not every
        // application reads past the first character of one.
        tap_key(
            proxy,
            0,
            CGEventFlags::CGEventFlagNull,
            Some(c.encode_utf8(&mut utf8)),
        );
    }
}

/// Post one key press and release, downstream of the tap.
///
/// With `text`, the event carries that string and the keycode is irrelevant: this is what
/// lets macOS type `ế` directly, with none of the keymap work the X11 backend needs.
fn tap_key(proxy: CGEventTapProxy, keycode: u16, flags: CGEventFlags, text: Option<&str>) {
    for down in [true, false] {
        let Ok(source) = CGEventSource::new(CGEventSourceStateID::HIDSystemState) else {
            return;
        };
        let Ok(event) = CGEvent::new_keyboard_event(source, keycode, down) else {
            return;
        };
        // Explicit flags: a synthetic event otherwise inherits whatever modifiers are
        // physically held, and Shift held over a backspace is not a backspace everywhere.
        event.set_flags(flags);
        if let Some(text) = text {
            event.set_string(text);
        }
        event.set_integer_value_field(EventField::EVENT_SOURCE_USER_DATA, OURS);
        event.post_from_tap(proxy);
    }
}

/// Tell the user which mode they are in. There is no menu bar icon yet, so a notification
/// is the only feedback the toggle has.
fn announce(on: bool) {
    let text = if on {
        "Tiếng Việt: BẬT"
    } else {
        "Tiếng Việt: TẮT"
    };
    let script = format!("display notification \"{text}\" with title \"phoga\"");
    let _ = std::process::Command::new("osascript")
        .arg("-e")
        .arg(script)
        .spawn();
}

/// Block until the user has granted Accessibility, prompting once.
fn wait_for_accessibility() {
    if is_trusted(true) {
        return;
    }
    eprintln!(
        "phoga needs permission to watch and type keys.\n\
         Open System Settings → Privacy & Security → Accessibility and switch phoga on\n\
         (or the terminal you started it from). Waiting…"
    );
    while !is_trusted(false) {
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    eprintln!("phoga: permission granted.");
}

fn is_trusted(prompt: bool) -> bool {
    unsafe {
        let key = CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt);
        let value = if prompt {
            CFBoolean::true_value()
        } else {
            CFBoolean::false_value()
        };
        let options = CFDictionary::from_CFType_pairs(&[(key.as_CFType(), value.as_CFType())]);
        AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef())
    }
}

fn parse_config(args: &[String]) -> Result<Config, String> {
    let mut cfg = Config::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--method" => {
                cfg.method = match it.next().map(String::as_str) {
                    Some("telex") => Method::Telex,
                    Some("vni") => Method::Vni,
                    Some("both") => Method::Both,
                    other => {
                        return Err(format!("--method wants telex, vni or both, got {other:?}"))
                    }
                }
            }
            "--modern" => cfg.tone_style = ToneStyle::Modern,
            "--auto-restore" => cfg.auto_restore = true,
            // The default since 0.2.1. Still accepted, so an older login item keeps working.
            "--no-auto-restore" => cfg.auto_restore = false,
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(cfg)
}

fn print_help() {
    println!(
        "phoga — phở gà, a Vietnamese input method\n\n\
         usage: phoga [options]            run in the foreground\n\
         \x20      phoga install [options]    start at login with these options\n\n\
         options:\n\
         \x20 --method telex|vni|both   input method (default telex)\n\
         \x20 --modern                  hoà, thuỷ instead of hòa, thủy\n\
         \x20 --auto-restore            put English words back at the space\n\n\
         while running:\n\
         \x20 Control+Shift   turn Vietnamese on and off\n\
         \x20 Esc             give back the raw keys of the word just typed"
    );
}

const LABEL: &str = "io.github.batman1m2001-cyber.phoga";

/// Write a LaunchAgent so phoga starts at login, and load it.
fn install(options: &[String]) -> Result<(), String> {
    parse_config(options)?;
    let exe = std::env::current_exe().map_err(|e| format!("cannot find my own path: {e}"))?;
    let home = std::env::var("HOME").map_err(|_| "HOME is not set".to_string())?;
    let dir = format!("{home}/Library/LaunchAgents");
    std::fs::create_dir_all(&dir).map_err(|e| format!("creating {dir}: {e}"))?;
    let path = format!("{dir}/{LABEL}.plist");

    let mut arguments = format!(
        "        <string>{}</string>\n",
        xml_escape(&exe.to_string_lossy())
    );
    for o in options {
        arguments.push_str(&format!("        <string>{}</string>\n", xml_escape(o)));
    }
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n\
         \x20   <key>Label</key>\n    <string>{LABEL}</string>\n\
         \x20   <key>ProgramArguments</key>\n    <array>\n{arguments}    </array>\n\
         \x20   <key>RunAtLoad</key>\n    <true/>\n\
         \x20   <key>KeepAlive</key>\n    <true/>\n\
         \x20   <key>StandardErrorPath</key>\n    <string>/tmp/phoga.log</string>\n\
         </dict>\n</plist>\n"
    );
    std::fs::write(&path, plist).map_err(|e| format!("writing {path}: {e}"))?;
    println!("wrote {path}");

    // Reload, in case an older copy is already running.
    let _ = std::process::Command::new("launchctl")
        .args(["unload", &path])
        .output();
    let loaded = std::process::Command::new("launchctl")
        .args(["load", "-w", &path])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if loaded {
        println!("phoga will now start at login, and is starting now.");
        println!("The first time, macOS will ask for Accessibility permission for phoga.");
        println!("Log: /tmp/phoga.log    Stop: launchctl unload {path}");
        Ok(())
    } else {
        Err(format!("launchctl could not load {path}"))
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
