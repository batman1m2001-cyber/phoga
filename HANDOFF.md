# Handoff — the input stall: root cause found and fixed

> **Resolved in code, 2026-11-29.** The section "Leading hypothesis" below was wrong; it
> is kept because the evidence in it is real. Read this box first.
>
> **Root cause.** `Pool::reapply()` never discarded the `MappingNotify` events its own 18
> writes produced. The patch that was supposed to add that (`swallow_own_notifications`)
> was applied by string replacement, `cargo fmt` had re-wrapped the target line, the
> replacement silently matched nothing, and nobody checked. So: reapply → 18 of our own
> notifications left in the queue → next key or click → `mapping_changed()` sees them →
> reapply. One full 18-keycode rewrite **per keystroke and per mouse click**, forever.
> Every rewrite makes every X client reload its keymap; GNOME Shell could not keep up and
> input died. Mutter was never involved.
>
> **Fix.** The notification-driven design is gone, not patched. `Pool` no longer has
> `reapply`, `mapping_changed` or any event handling. It checks a binding with one
> read-only round trip at the moment of use and writes only if that keycode is wrong.
> There is no code path from "an event arrived" to "write the keymap".
>
> **Measured** with `phoga pool-check` (talks to X only, no input devices):
> 650 uses of bound characters → **0** `MappingNotify`. Seeding costs 18 once; each new
> character costs exactly 1.
>
> **Verified on the live session, 2026-11-29.** `phoga selftest` 9/9 on four consecutive
> runs, ~37 keymap changes per whole run. The service is running and enabled; the user is
> typing Vietnamese through it. A passive monitor (`phoga keymap-watch`) showed 0-8 keymap
> changes per 5 s during real typing, against ~150 per 5 s before the fix.
>
> **Second line of defence.** `Pool` now meters its own writes: more than 20 in 5 s and it
> refuses to write for 30 s. No future bug can turn into a keymap storm.
>
> **Known, benign:** the log shows occasional `binding for 'x' was overwritten, restoring
> it`, mostly just after startup or after a keyboard re-plugs. Something (probably GNOME
> re-applying the layout when a keyboard device appears) resets the scratch keycodes;
> check-before-use puts each one back once, on first use. Bounded at one write per
> character. Not yet root-caused — measure before changing it.
>
> **Lesson for patching this repo:** never apply an edit by string replacement without
> asserting the match count. Two bugs in this project's history come from exactly that.

---

*Original handoff follows.*

Status at 2026-11-28 ~23:50 +0700. Written for whoever picks this up next.

## Machine state right now — safe

- `phoga.service` is **stopped and disabled**. `pgrep -x phoga` → 0.
- No leftover `phoga *` devices in `/dev/input`.
- X keymap is clean: 0 Vietnamese keysyms, the 18 pool keycodes are empty again.
- IBus was removed earlier and **must not be reinstalled** — the user was explicit.
  He currently has no Vietnamese input method at all.

## What works, and is verified

- `phoga-engine`: 44 unit/integration tests pass. Tone placement, `qu-`/`gi-` onsets,
  the `ươ` horn pair, both orthographies, backspace, diff minimality.
- `phoga selftest`: 9/9 cases, repeatable across 3 runs, including alongside a running
  service. It types into a fake keyboard, intercepts the daemon's output with
  `EVIOCGRAB`, and resolves each keycode against the live X keymap.
- Keyboard hotplug/regrab after a USB reset.
- Panel indicator (ksni / StatusNotifierItem): V / dimmed E, left-click toggles,
  right-click menu, verified end to end over D-Bus and by screenshot.

## The open bug

**Symptom (user's words):** during and after `phoga selftest`, the keyboard stops
responding *and* mouse clicks stop working — the pointer still moves, but clicking does
nothing anywhere on screen. Severe enough that he killed phoga to escape. It also happens
in normal use, more slowly.

**Measured evidence** (`journalctl --user -u phoga.service`):

```
total "restoring the keycode pool" in ~3h : 665
worst seconds                             : 30, 30, 28, 28, 28, 26, 26 per second
still firing when idle                    : every 1-16 s, long after selftest ended
```

Each "restoring" is `Pool::reapply`, which issues **18 `ChangeKeyboardMapping` requests
plus a sync**. At 30/s that is ~540 X requests per second, and the X server broadcasts a
`MappingNotify` to **every** client for each one. On X11, GNOME Shell *is* the compositor
and handles all input on a single JS thread; flooding it with keymap rebuilds stalls input
processing. The cursor keeps moving because pointer motion is drawn by the X server, which
is exactly the reported symptom.

**The rate tracks the key-event rate.** `Daemon::pump` only calls
`Pool::mapping_changed()` after processing an `Ev`, so ~30 reapplies/s during selftest
(which injects keys at that rate) and irregular 1-16 s gaps when the user is merely typing
or clicking. That means `mapping_changed()` is returning `true` on essentially *every*
event: there is always a pending `MappingNotify`.

## Ruled out by experiment

**Mutter is not wiping phoga's keycodes.** With phoga stopped, `xmodmap -e "keycode 93 =
U1EBF"` survived unchanged for 21 s (checked at 1, 3, 6, 11, 21 s). So the loop is not
"mutter erases, phoga restores".

## Leading hypothesis

A two-party feedback loop between phoga and mutter in which **the keymap contents never
change**:

1. phoga writes its 18 keycodes → X emits `MappingNotify` to all clients.
2. mutter, like any correct client, reloads its keymap in response — and that reload
   itself emits a `MappingNotify`.
3. phoga's `mapping_changed()` sees it and calls `reapply()`, which unconditionally
   rewrites all 18 keycodes. Back to step 1.

This explains every observation, including why the content test above showed no wiping:
nobody is changing the *values*, both sides are just reacting to notifications.

`Pool::swallow_own_notifications()` (added to break exactly this loop) is evidently not
sufficient — either it drains too early, or the notifications it needs to ignore are
mutter's reaction rather than phoga's own request.

## The fix I would make

In `crates/phoga-x11/src/lib.rs`:

1. **Make the repair read-only unless something is actually broken.** Replace the
   unconditional `reapply()` on `MappingNotify` with a `repair()` that first reads the
   keyboard mapping back and compares each bound slot against `keysym_for(c)`, then
   rewrites **only** the slots that lost their keysym. If nothing is broken it must issue
   zero `ChangeKeyboardMapping` requests — that is what breaks the loop, because phoga
   then gives mutter nothing to react to.
2. **Rate-limit the check**: a floor of ~500 ms between read-backs, so even a pathological
   case costs 2 round trips per second instead of 540.
3. **Back off and warn** if repairs are needed repeatedly, rather than fighting forever.
4. Drop the per-reapply `log::info!` to `debug` — 665 log lines is its own problem.

Relevant code: `Pool::reapply`, `Pool::mapping_changed`, `Pool::swallow_own_notifications`
in `crates/phoga-x11/src/lib.rs`; the call site is in `Daemon::pump`,
`crates/phoga/src/daemon.rs`.

## Rules for testing on this machine — learned the hard way

The user's session has been broken three separate times by the test harness. Do not repeat
these:

1. **Never take X keyboard focus.** The first harness used a 1x1 focused window; for as
   long as it ran, everything the user typed went into an invisible window and his
   keystrokes corrupted the test. Evidence at the time: a failing case returned
   `"enuowcbug "` — `bug` was what *he* was typing.
2. **Never let a test daemon grab the real keyboards.** Use `--only-device`. Verify the
   filter first: `phoga run --only-device "does-not-exist"` must grab 0 and exit.
3. **Every phoga-created device is named with the `phoga ` prefix and no daemon grabs that
   prefix** unless `--only-device` names it. Without this the *service* grabbed the test's
   fake keyboard and the test's keystrokes went out through the service into whatever
   window had focus.
4. **The test daemon's virtual keyboard has its own name** (`phoga selftest output`). When
   it shared the service's name, the test's `EVIOCGRAB` landed on the *service's* output
   device and swallowed everything the user typed for the length of the run.
5. **Do not sleep and hope.** Wait until the daemon is observed holding the fake keyboard
   via `/proc/<pid>/fd`. A sleep-based version of the replug case passed for days while
   the regrab was not happening at all.
6. **Ask before running `phoga selftest` on the live session again.** Given the stall above
   is still unfixed, assume running it will freeze his desktop.

## Other known issues

- Removing IBus breaks text input in applications that were already running, until each is
  restarted. Looks like phoga's fault; is not.
- `phoga selftest` does not cover the last hop, X server → toolkit → text field.
- No Wayland backend.
- The commit message of `d4f1b5d` has one mangled line: backticks inside a double-quoted
  shell `-m` argument were run as command substitution. Code is unaffected.
