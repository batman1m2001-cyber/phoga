//! The Quartz side: an event tap in, synthetic key events out.

use core_foundation::base::TCFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::date::CFAbsoluteTimeGetCurrent;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::mach_port::CFMachPortRef;
use core_foundation::runloop::{
    kCFRunLoopCommonModes, CFRunLoop, CFRunLoopTimer, CFRunLoopTimerContext, CFRunLoopTimerRef,
};
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventTapProxy, CGEventType, EventField,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use foreign_types::ForeignType;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use phoga_engine::{Key, Method, Outcome, Session, ToneStyle, Transform};
use std::cell::{Cell, RefCell};
use std::os::raw::{c_ulong, c_void};
use std::rc::Rc;
use tray_icon::menu::MenuEvent;

use crate::menu::{Cmd, Ui};
use crate::settings::Settings;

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

/// Everything the program knows, in one place.
///
/// The event tap, the menu and the timer that builds the menu all run on the main thread,
/// one after another, so a thread-local cell is all the sharing they need.
struct App {
    session: Session,
    settings: Settings,
    /// Control and Shift are down with nothing else pressed since: releasing them toggles.
    armed: bool,
    /// The menu bar item. Absent until the run loop is going, and absent for good if it
    /// could not be made; typing works either way.
    ui: Option<Ui>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Run `f` on the app, if it exists and is not already in use further up the stack.
fn with_app(f: impl FnOnce(&mut App)) {
    APP.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            if let Some(app) = guard.as_mut() {
                f(app);
            }
        }
    });
}

impl App {
    fn refresh(&self) {
        if let Some(ui) = &self.ui {
            ui.refresh(self.session.is_enabled(), &self.settings);
        }
    }

    fn set_enabled(&mut self, on: bool) {
        self.session.set_enabled(on);
        self.refresh();
    }

    /// Take new settings: retype nothing, keep the language as it is, remember them.
    fn apply(&mut self, settings: Settings) {
        let on = self.session.is_enabled();
        self.settings = settings;
        self.session = Session::new(settings.engine());
        self.session.set_enabled(on);
        if let Err(e) = settings.save() {
            eprintln!("phoga: could not save {}: {e}", Settings::path().display());
        }
        self.refresh();
    }

    fn on_menu(&mut self, cmd: Cmd) {
        let mut s = self.settings;
        match cmd {
            Cmd::Toggle => return self.set_enabled(!self.session.is_enabled()),
            Cmd::SetMethod(m) => s.method = m,
            Cmd::SetToneStyle(t) => s.tone_style = t,
            Cmd::ToggleSpellCheck => s.spell_check = !s.spell_check,
            Cmd::OpenConfig => {
                // Make sure there is a file to open, holding what is in effect now.
                let _ = self.settings.save();
                let _ = std::process::Command::new("open")
                    .arg("-t")
                    .arg(Settings::path())
                    .spawn();
                return self.refresh();
            }
            // A clean exit, which the login item is told not to restart.
            Cmd::Quit => std::process::exit(0),
        }
        self.apply(s);
    }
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
    // For CI: put the menu bar item up, drive it, and leave. No keys are watched, so no
    // permission is needed, and a machine nobody is sitting at can run it.
    let smoke = args.first().map(String::as_str) == Some("--smoke-menu");
    let args = if smoke { &args[1..] } else { &args[..] };

    let mut settings = Settings::load();
    if let Err(e) = apply_flags(&mut settings, args) {
        eprintln!("phoga: {e}\n");
        print_help();
        std::process::exit(2);
    }

    if !smoke {
        wait_for_accessibility();
    }

    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("phoga: not on the main thread");
        std::process::exit(1);
    };
    // An accessory application: a menu bar item, no Dock icon, no menu of its own.
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let mut session = Session::new(settings.engine());
    session.set_enabled(settings.enabled_at_start);
    APP.with(|cell| {
        *cell.borrow_mut() = Some(App {
            session,
            settings,
            armed: false,
            ui: None,
        })
    });

    if smoke {
        let _menu_timer = once_after(0.2, show_menu_bar_item);
        let _check_timer = once_after(1.5, finish_smoke_test);
        app.run();
        return;
    }

    // The tap's own port, needed inside the callback to switch the tap back on. It does
    // not exist until the tap does, hence the cell.
    let port: Rc<Cell<CFMachPortRef>> = Rc::new(Cell::new(std::ptr::null_mut()));

    let tap = {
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
                with_app(|app| on_event(app, port.get(), proxy, etype, event));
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

    // Menu clicks arrive on the main thread, from inside the menu's own event tracking.
    MenuEvent::set_event_handler(Some(|event: MenuEvent| {
        if let Some(cmd) = Cmd::from_id(event.id.as_ref()) {
            with_app(|app| app.on_menu(cmd));
        }
    }));

    // The menu bar item has to be made once the application's run loop is going, so it is
    // made from the loop: a timer that fires once, a moment after `run` starts.
    let _menu_timer = once_after(0.2, show_menu_bar_item);

    eprintln!("phoga: running. Control+Shift turns Vietnamese on and off; Esc undoes a word.");
    app.run();
}

/// Call `callout` once on this thread's run loop, `seconds` from now. The timer has to be
/// kept alive until then.
fn once_after(
    seconds: f64,
    callout: extern "C" fn(CFRunLoopTimerRef, *mut c_void),
) -> CFRunLoopTimer {
    let mut context = CFRunLoopTimerContext {
        version: 0,
        info: std::ptr::null_mut(),
        retain: None,
        release: None,
        copyDescription: None,
    };
    let fire_at = unsafe { CFAbsoluteTimeGetCurrent() } + seconds;
    let timer = CFRunLoopTimer::new(fire_at, 0.0, 0, 0, callout, &mut context);
    unsafe {
        CFRunLoop::get_current().add_timer(&timer, kCFRunLoopCommonModes);
    }
    timer
}

/// The end of `--smoke-menu`: the item must be there, and must survive every command.
extern "C" fn finish_smoke_test(_timer: CFRunLoopTimerRef, _info: *mut c_void) {
    let mut ok = false;
    with_app(|app| {
        if app.ui.is_none() {
            return;
        }
        for cmd in [
            Cmd::Toggle,
            Cmd::SetMethod(Method::Vni),
            Cmd::SetToneStyle(ToneStyle::Modern),
            Cmd::ToggleSpellCheck,
            Cmd::Toggle,
        ] {
            app.on_menu(cmd);
        }
        ok = app.settings.method == Method::Vni
            && app.settings.tone_style == ToneStyle::Modern
            && app.settings.spell_check
            && Settings::load() == app.settings;
    });
    if ok {
        println!("menu bar item: ok");
        std::process::exit(0);
    }
    eprintln!("menu bar item: FAILED");
    std::process::exit(1);
}

extern "C" fn show_menu_bar_item(_timer: CFRunLoopTimerRef, _info: *mut c_void) {
    with_app(|app| {
        if app.ui.is_some() {
            return;
        }
        match Ui::new(app.session.is_enabled(), &app.settings) {
            Ok(ui) => app.ui = Some(ui),
            // Not fatal: the hotkey and the config file still work.
            Err(e) => eprintln!("phoga: no menu bar item: {e}"),
        }
    });
}

fn on_event(
    st: &mut App,
    port: CFMachPortRef,
    proxy: CGEventTapProxy,
    etype: CGEventType,
    event: &CGEvent,
) {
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
        CGEventType::FlagsChanged => on_flags(st, event.get_flags()),
        CGEventType::KeyDown => on_key_down(st, proxy, event),
        _ => {}
    }
}

/// Control+Shift, pressed and released with nothing in between, toggles Vietnamese.
fn on_flags(st: &mut App, flags: CGEventFlags) {
    let chord = CGEventFlags::CGEventFlagControl | CGEventFlags::CGEventFlagShift;
    let held =
        flags & (chord | CGEventFlags::CGEventFlagAlternate | CGEventFlags::CGEventFlagCommand);
    if held == chord {
        st.armed = true;
    } else if st.armed && chord.contains(held) {
        // One of the two came back up while the chord was intact.
        st.armed = false;
        let on = !st.session.is_enabled();
        st.set_enabled(on);
    } else {
        st.armed = false;
    }
}

fn on_key_down(st: &mut App, proxy: CGEventTapProxy, event: &CGEvent) {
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
    // Take the user straight to the right page instead of describing the way there.
    let _ = std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        .spawn();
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

/// Apply command-line options on top of the settings.
fn apply_flags(s: &mut Settings, args: &[String]) -> Result<(), String> {
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--method" => {
                s.method = match it.next().map(String::as_str) {
                    Some("telex") => Method::Telex,
                    Some("vni") => Method::Vni,
                    Some("both") => Method::Both,
                    other => {
                        return Err(format!("--method wants telex, vni or both, got {other:?}"))
                    }
                }
            }
            "--modern" => s.tone_style = ToneStyle::Modern,
            "--auto-restore" => s.auto_restore = true,
            // The default since 0.2.1. Still accepted, so an older login item keeps working.
            "--no-auto-restore" => s.auto_restore = false,
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(())
}

fn print_help() {
    println!(
        "phoga — phở gà, a Vietnamese input method\n\n\
         usage: phoga [options]            run in the foreground\n\
         \x20      phoga install [options]    start at login, remembering these options\n\n\
         options:\n\
         \x20 --method telex|vni|both   input method (default telex)\n\
         \x20 --modern                  hoà, thuỷ instead of hòa, thủy\n\
         \x20 --auto-restore            put English words back at the space\n\n\
         The menu bar item (V or E) changes the same settings, which are kept in\n\
         ~/.config/phoga/config.toml.\n\n\
         while running:\n\
         \x20 Control+Shift   turn Vietnamese on and off\n\
         \x20 Esc             give back the raw keys of the word just typed"
    );
}

const LABEL: &str = "io.github.batman1m2001-cyber.phoga";

/// Write a LaunchAgent so phoga starts at login, and load it.
fn install(options: &[String]) -> Result<(), String> {
    // Options given here become the saved settings. They are not put in the login item:
    // a setting changed from the menu later must not be undone at the next login.
    if !options.is_empty() {
        let mut settings = Settings::load();
        apply_flags(&mut settings, options)?;
        settings
            .save()
            .map_err(|e| format!("saving {}: {e}", Settings::path().display()))?;
    }
    let exe = std::env::current_exe().map_err(|e| format!("cannot find my own path: {e}"))?;
    let home = std::env::var("HOME").map_err(|_| "HOME is not set".to_string())?;
    let dir = format!("{home}/Library/LaunchAgents");
    std::fs::create_dir_all(&dir).map_err(|e| format!("creating {dir}: {e}"))?;
    let path = format!("{dir}/{LABEL}.plist");

    let arguments = format!(
        "        <string>{}</string>\n",
        xml_escape(&exe.to_string_lossy())
    );
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n\
         \x20   <key>Label</key>\n    <string>{LABEL}</string>\n\
         \x20   <key>ProgramArguments</key>\n    <array>\n{arguments}    </array>\n\
         \x20   <key>RunAtLoad</key>\n    <true/>\n\
         \x20   <key>KeepAlive</key>\n    <dict>\n\
         \x20       <key>SuccessfulExit</key>\n        <false/>\n    </dict>\n\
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
