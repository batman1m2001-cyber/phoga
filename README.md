# phoga

**phở gà** — a Vietnamese input method for Linux that types real keystrokes instead of a preedit.

```
$ phoga doctor
  [ ok ] session        x11
  [ ok ] uinput         /dev/uinput is writable
  [ ok ] keyboards      1 found
  [warn] keycode pool   18 free X11 keycodes for 134 Vietnamese characters
  [ ok ] engine         Telex / Traditional
```

## Why

Every IBus-based Vietnamese engine works the same way: it holds the letters you have typed
in a *preedit* buffer, asks the application to display them underlined, and commits them
when the word ends. Three things fall out of that design, and they are the reason this
repository exists:

| Symptom | Cause |
| --- | --- |
| Dropped characters when typing fast | The preedit is updated over asynchronous D-Bus while you keep typing |
| An underline under every word | The preedit is *supposed* to be drawn that way; the application decides how |
| Vietnamese does not work in VS Code | Electron handles preedit and surrounding-text differently from GTK |

phoga has no preedit. It grabs the keyboard, works out what should be on screen, and types
it with ordinary key events through a virtual keyboard. Applications see hardware
keystrokes and nothing else — no input-method protocol, nothing to render, nothing to get
wrong. Type `tieengs` and the screen goes `t`, `ti`, `tie`, `tiê`, `tiên`, `tiêng`,
`tiếng`, each step a real edit.

That makes it work the same in VS Code, in a terminal, in a game, and on a login screen.

## Install

### macOS

```sh
curl -fsSL https://github.com/batman1m2001-cyber/phoga/releases/latest/download/install-macos.sh | bash
```

That downloads a universal binary (Apple Silicon and Intel) to `~/.local/bin/phoga` and
sets it to start at login. No sudo, no Homebrew, no input source to add. It opens
**System Settings → Privacy & Security → Accessibility** for you; switch phoga on there
and it starts typing Vietnamese.

A badge sits in the menu bar — white **VI** on light green when Vietnamese is on, white
**EN** on blue when it is off, the same badge as on Linux. Its menu is the same as the Linux
indicator's — on and off, Telex or VNI, where the tone mark goes, spell check — and the
settings are kept in the same `~/.config/phoga/config.toml`. `Control`+`Shift` toggles,
`Esc` undoes a word.

**Accessibility is the one permission phoga needs, and there is no way around it.**
Typing without the underlined preedit means watching keys and posting keys, and on macOS
that is what Accessibility gates. The alternative is to be an input source, which needs no
permission and brings the underline back.

On macOS phoga is an event tap rather than an input source. A key event there can carry a
Unicode string, so it types `ế` directly and needs none of the keycode pool described
below. Things to know:

- **The macOS front end is compiled and linked in CI on a real Mac runner, and its typing
  logic is shared with Linux and covered by the same tests — but it has not yet been run
  by hand on a Mac.** Treat the first install as a test and report what you see.
- It is not signed by an Apple-registered developer. Releases are signed with the
  project's own certificate, so the signer is the same from one release to the next and
  an update should keep its Accessibility grant. A release built without that certificate
  is signed ad hoc, and then the switch has to be turned on again after updating.
- Password fields use Secure Input, which blocks every event tap. phoga does nothing
  there, by design of macOS.
- The menu bar item is created and driven in CI on a Mac runner, so it is known to come
  up; what it looks like next to your other items has not been checked by eye.
- Fields that autocomplete as you type — a browser's address bar, Spotlight — can react
  oddly to the backspaces phoga sends. Press `Control`+`Shift` there if it gets in the way.

### Linux (X11)

```sh
cargo install --git https://github.com/batman1m2001-cyber/phoga phoga
phoga install     # writes a udev rule and a systemd user service, then tells you
phoga doctor      # are the pieces there?
phoga pool-check  # does the keycode pool leave the keymap alone? (talks to X only)
phoga selftest    # do they add up?
systemctl --user enable --now phoga.service
```

`phoga install` does not use `sudo` itself. It stages the udev rule and prints the three
root commands for you to read and run, because granting a group access to `/dev/uinput`
means granting it the ability to synthesise keystrokes.

If IBus is running, switch its engine to English — otherwise both will try to compose.

`phoga selftest` is the one worth running. `doctor` checks that the pieces are present;
`selftest` checks that they add up. It takes about ten seconds and does not disturb the
session it runs in — see [Testing without breaking the session](#testing-without-breaking-the-session).

```
  [ ok ] tieengs     → tiếng
  [ ok ] nuowcs      → nước
  [ ok ] quas        → quá
  [ ok ] nguoiwf     → người
  [ ok ] hoaf        → hòa
  [ ok ] +backspace  → tiến
  [ ok ] replugged   → tiếng

Vietnamese typing works: engine, keycode pool, backspace and replug.
```

## Typing

Telex by default, VNI if you ask:

| | Telex | VNI |
| --- | --- | --- |
| tones | `s f r x j`, `z` to clear | `1 2 3 4 5`, `0` to clear |
| `â ê ô` | `aa ee oo` | `6` |
| `ă` | `aw` | `8` |
| `ơ ư` | `ow uw`, bare `w` for `ư` | `7` |
| `đ` | `dd` | `9` |

Press a diacritic key twice to escape it: `ass` is `as`, `aaa` is `aa`.

### Typing English without switching off

Telex eats English: `windows` wants to become `wíndow`. Three things give it back, and
none needs the toggle.

**Press the key twice** to get the letter instead of the mark: `ww` is `w`, `ass` is `as`.
From there to the end of the word that kind of key stays a plain letter.

**English detection** (`auto_restore = true`) gives English words back by itself, at the
space or as soon as a word cannot be Vietnamese — `windows` never shows a `ư` on the way.
It judges each word the way a reader would, and it is built on one promise: **Vietnamese
always types**. In order:

- A word that cannot be Vietnamese in any spelling (`windows`, `class`, `password`) goes
  back to its keystrokes. A slip on a Vietnamese word (`khôngg`) does not: a letter you
  reshaped on purpose (`aa`, `dd`, `ow`) says it was Vietnamese.
- A word whose Telex form *is* a real syllable — `test`/`tét`, `this`/`thí`, `been`/`bên`
  — is weighed: how common the English word is, how common the syllable is, and what
  language the sentence is in. Everyday Vietnamese wins outright: `bên`, `thế`, `cả`, `á`
  stay Vietnamese unless the two words before them were plainly English.
- Pairs Vietnamese writes together settle both words: `thí điểm`, `bố thí`, `rôm rả`.
- A plainly English word right after a common lookalike turns it back: `This is`.

What remains are rare syllables that are letter for letter a common English word — `tét`
(test), `bét` (best), `tã` (tax) — and English words that lose to a commoner syllable in a
Vietnamese sentence, like `docs`/`dóc`. For those, **press `Esc` once**. phoga swaps the
word and remembers it: from then on that word is decided your way. The lists live in
`~/.config/phoga/english.txt` and `vietnamese.txt`, one word (as typed) per line, and you
can edit them.

The numbers, and how to reproduce them, are in [`crates/phoga-engine/examples`](crates/phoga-engine/examples):
`eval` types real text through the engine and counts damaged words; `vncheck` types every
one of ~9,900 Vietnamese syllables in four contexts and lists those that need `Esc`.

**`Esc` swaps the word you just typed**: mid-word it gives back the keystrokes (or, on a
word detection let through as English, composes it after all); straight after the word it
swaps it for the other form and learns. `Esc` is only swallowed when there is something to
swap; otherwise it is an ordinary Escape.

`Ctrl`+`Shift` turns Vietnamese on and off. It fires only when you press and release those
two by themselves, so it stays out of the way of every `Ctrl`+`Shift`+*key* shortcut you
already have.

## The indicator

phoga puts a badge in the panel: white **VI** on light green when Vietnamese is on, white
**EN** on blue when it is off — the same badge the macOS menu bar shows. Left-click toggles; right-click opens the menu for the input method, the tone style,
the spell check and the config file.

Without it the toggle hotkey is two modifier keys that leave no trace, and the only way to
find out which mode you are in is to type something and look. The indicator and the hotkey
stay in step in both directions: pressing `Ctrl`+`Shift` updates the icon, because the
daemon owns the state and the menu only ever asks.

It needs a StatusNotifierItem host — on Ubuntu's GNOME that is the AppIndicator extension,
which is installed by default. If there is none, phoga logs a line and runs without an
icon; it is never a reason not to type. `--no-tray` turns it off.

## Configuration

`~/.config/phoga/config.toml`. Write the defaults out with `phoga config --write`.

```toml
method = "telex"            # telex | vni | both
tone_style = "traditional"  # hòa, thủy  |  "modern" → hoà, thuỷ
spell_check = false
auto_restore = false        # true: English detection (see above)
esc_restores = true         # Esc swaps the word just typed, and learns it
toggle = "ctrl+shift"
enabled_at_start = true
remap_settle_ms = 10
ignore_devices = []         # evdev name substrings to leave alone
only_devices = []           # if set, grab ONLY keyboards matching these
tray = true                 # show the panel indicator
```

`only_devices` (also `--only-device`, repeatable) is the inverse of `ignore_devices` and
the safer one when experimenting: a daemon restricted to one device cannot take over the
keyboard you are typing on.

`tone_style` is the one setting worth knowing about. Both spellings are accepted
Vietnamese; `traditional` puts the mark on the first vowel of `oa`, `oe` and `uy`, which is
what Unikey does out of the box and what most people have typed for twenty years.

## How it works

```
   real keyboard
        │  EVIOCGRAB — exclusive, nothing else sees these
        ▼
   ┌─────────────────────────────────────────┐
   │ phoga-input    read keys, track modifiers│
   │ phoga-engine   letters + tone → Transform│  "3 backspaces, then ếng"
   │ phoga-x11      char → a spare keycode    │
   └─────────────────────────────────────────┘
        │  uinput — a virtual keyboard
        ▼
   X11 → GTK / Qt / Electron / tty / games
```

Five crates, and the interesting parts are in their module documentation:

- **`phoga-engine`** — pure logic, no I/O. Keystrokes in, a `Transform` out: a count of
  backspaces and a string to type. Every character it emits is a single precomposed code
  point, which is what makes "one character costs one backspace" true and the whole
  design safe.
- **`phoga-input`** — grabbing keyboards, the virtual keyboard, the US layout both ways.
- **`phoga-x11`** — the part that needs explaining; see below.
- **`phoga-badge`** — the VI/EN badge, drawn the same for the Linux panel and the macOS
  menu bar, in Ubuntu Bold bundled under the Ubuntu Font Licence.
- **`phoga`** — the Linux daemon: config, the event loop, the indicator, `doctor`.
- **`phoga-macos`** — the macOS front end: a Quartz event tap around
  `phoga_engine::Session`, which holds every decision about what a key should do and is
  tested without a keyboard.

### Tone placement

The part that decides whether an input method feels right. In priority order: a vowel
carrying a modifier wins (`tiếng`, `buồn`, and `rượu` where `ươ` puts it on the `ơ`); then
a single-vowel nucleus; then, with a final consonant, the last vowel (`hoáng`, `nguyễn`);
then, without one, the second-to-last (`khoái`, `khuỷu`).

Two consonant clusters make this subtle. In `qu-` the `u` and in `gi-` the `i` belong to
the onset, not the nucleus, so the tone goes on the vowel after them: `quá` and `giá`, not
`qúa` and `gía`. Getting that wrong is the classic giveaway of a broken Vietnamese IME, so
it has its own tests.

### Testing without breaking the session

`phoga selftest` has to type on a keyboard and read what a real X server makes of it,
inside the session someone is using. The first version did that by taking keyboard focus
with a 1×1 window and reading `KeyPress` events. It worked and it was unusable: while it
ran, everything the person typed went into an invisible window instead of their editor, so
the desktop appeared to hang — and their keystrokes landed in the test and corrupted its
results. A measurement that destroys what it measures.

The current version touches nothing:

- the daemon under test runs with `--only-device`, restricted to a fake keyboard, so the
  real keyboards are never grabbed and typing keeps working throughout;
- its output is intercepted with `EVIOCGRAB` on its own virtual keyboard, at the kernel
  level, so the X server never receives it and nothing is typed into any application;
- no window is created and focus is never changed.

Each emitted keycode is still resolved against the live X keyboard mapping, which is the
question that matters: does the X server agree that this keycode means `ế`? The one hop it
does not cover is X server to toolkit to text field.

Two rules keep it from colliding with a daemon that is already running, both learned the
hard way:

- **Every device phoga creates is named `phoga …`, and no daemon grabs a device with that
  prefix** unless `--only-device` names it. Without this the service grabbed the test's
  fake keyboard first, so the test's keystrokes went through the *service* and out into
  whatever window had focus — junk in someone's editor, and a failure the test caused
  itself.
- **The test daemon's virtual keyboard has its own name**, `phoga selftest output`. When
  it shared the service's name, the test grabbed whichever node it found first; when that
  was the service's, it swallowed everything the person at the machine typed for as long
  as the test ran.

And nothing is typed until the daemon is observed holding the fake keyboard — its
`/proc/<pid>/fd` is checked, rather than sleeping and hoping. That is also what makes the
replug case an assertion instead of a hopeful pause: before the supervisor existed, the
wait times out.

### Typing characters that have no key

A `uinput` device sends keycodes, and X11 turns a keycode into a character by looking it up
in the keyboard mapping. No layout has an entry for `ế`, so phoga adds one: it finds the
keycodes the current layout leaves unused and binds them to Vietnamese keysyms.

There are 134 Vietnamese characters and nowhere near 134 free keycodes — a stock Ubuntu
22.04 desktop has **18** usable, which `phoga doctor` will tell you. So the claimed
keycodes are an LRU cache seeded with the diacritics of the commonest Vietnamese words. A
character already in the pool costs nothing; one that is not costs a rebind, an X round
trip and `remap_settle_ms`. In practice the pool converges on what you actually write.

**Changing the keymap is the most expensive thing phoga can do to a desktop**: every
change makes every application reload its keymap. So the pool never writes in response to
a notification. It checks a binding with one read-only round trip at the moment of use and
writes only if that keycode is wrong, and it meters its own writes — more than 20 in five
seconds and it refuses for thirty, dropping characters rather than flooding the desktop.
An earlier version that rewrote the pool on every `MappingNotify` ended up rewriting it on
every keystroke and froze GNOME Shell's input handling outright. `phoga keymap-watch` shows
the live rate; ordinary typing should read 0.

Startup *reclaims* keycodes a previous phoga left bound, rather than relying on releasing
them on exit. A daemon that is killed never gets to clean up, and without reclaiming, the
next start would find nothing free and refuse to run — with `Restart=on-failure` in front
of it, refuse forever. Reclaiming survives `SIGKILL`, a panic and a power cut. A keycode
only counts as phoga's if every level holds the same keysym and it is one phoga writes, so
a real Vietnamese XKB layout is left alone.

## Known limits

Read this part. It is the honest list.

- **X11 only.** Capture and injection are display-server agnostic, but binding a character
  to a keycode is not. Wayland needs a different backend (`virtual-keyboard-v1` with a
  generated keymap) and does not have one yet.
- **The keycode pool is small.** 18 slots on a normal desktop. Misses are correct, just
  slower. If a rarely used character ever comes out wrong, raise `remap_settle_ms`:
  toolkits cache the keyboard mapping and a rebind takes a moment to propagate.
- **Grabbing is exclusive and total.** Once phoga runs, *every* key you press is re-emitted
  by it, including ones it has no interest in. If it is killed, the kernel releases the
  grab when the process's file descriptors close, so your keyboard cannot be left dead —
  but a hang would be felt immediately, which is why the service has a short
  `TimeoutStopSec`.
- **Removing IBus breaks text input in applications that are already running**, until each
  is restarted or you log out. They were started with `GTK_IM_MODULE=ibus` and keep trying
  to load a module that is no longer installed. This catches people out because it looks
  like phoga's fault: the keyboard works everywhere except one window you had open.
- **Telex eats some English words.** `down` becomes `dơn`, because that is what Telex
  means. `spell_check` rejects diacritics that would make a word impossible in Vietnamese,
  but it is a shape check and not a dictionary, so it cannot save `test` from `tét` — that
  is a well-formed syllable. Use the toggle.
- **Not tested with a second keyboard layout.** phoga reads keycodes as US QWERTY.

## Status

Early, but it works: 44 tests, and `phoga selftest` passes all nine cases on Ubuntu 22.04 /
X11 / GNOME 42, repeatably, including alongside a running phoga service. It has far less mileage on it than Unikey or ibus-bamboo have.
Bug reports with the output of `phoga doctor` and `phoga selftest` are the useful kind.

## License

MIT or Apache-2.0, at your option.
