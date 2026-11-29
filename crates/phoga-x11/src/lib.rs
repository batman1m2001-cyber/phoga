//! Typing characters that no key on the keyboard produces.
//!
//! # The problem
//!
//! A `uinput` device sends keycodes, not text. X11 turns a keycode into a character by
//! looking it up in the keyboard mapping, so a character with no entry in that mapping
//! simply cannot be typed — and no normal layout has entries for `ế` or `ự`.
//!
//! The fix is to put them there. X11 keycodes run from 8 to 255 and a desktop layout
//! leaves some unused; this module claims the unused ones and binds them to Vietnamese
//! keysyms, after which typing `ế` is just tapping a key.
//!
//! # Why it is a pool and not a table
//!
//! There are 134 Vietnamese characters and, on a normal Ubuntu desktop, nowhere near 134
//! free keycodes — this machine has 18 usable. So the claimed keycodes are a cache: the
//! characters in it are free to type, and a character that is not gets bound to the
//! least-recently-used keycode first. [`Pool::stats`] reports the hit rate, and
//! `phoga doctor` prints it, because that number is the difference between typing that
//! feels instant and typing that waits on the X server.
//!
//! # One keysym per keycode
//!
//! Each claimed keycode carries exactly one keysym and phoga never holds Shift while
//! using it. Binding a lower/upper pair and letting Shift pick between them would halve
//! the number of keycodes needed, but it relies on the X server classifying a pair of
//! Vietnamese Unicode keysyms as a cased pair, which is not something to bet correctness
//! on. Uppercase characters get their own pool entry instead.

use anyhow::{bail, Context, Result};
use evdev::KeyCode;
use phoga_engine::chars;
use phoga_input::keyboard::{self, CharResolver, Keystroke};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt, Keysym};
use x11rb::rust_connection::RustConnection;

/// X11 keycode `n` is Linux evdev keycode `n - 8`.
const X_KEYCODE_OFFSET: u8 = 8;

/// Unicode code points map to keysyms by adding this, per the X11 keysym convention.
const UNICODE_KEYSYM_BASE: u32 = 0x0100_0000;

fn keysym_for(c: char) -> Keysym {
    UNICODE_KEYSYM_BASE + c as u32
}

/// Characters to bind at startup, most useful first.
///
/// A seed, not a ranking to trust: it holds the diacritics that show up in the commonest
/// Vietnamese words (`đã`, `được`, `của`, `người`, `một`, `những`) so the first sentence
/// someone types mostly hits. After that the LRU has the real answer, because it is
/// watching what this particular person writes.
const SEED: &str = "đàáạảơưộốếệâấậêôồớứừ";

/// Whether a keycode is available to phoga, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Claim {
    /// No keysym at all: free for the taking.
    Empty,
    /// Bound to a Vietnamese character by an earlier phoga, and safe to take back.
    Ours,
    /// Part of the real layout. Leave it alone.
    InUse,
}

/// Decide whether a keycode's keysyms mean it is available.
///
/// A keycode counts as a leftover of phoga's own only if *every* non-empty level holds the
/// same keysym and that keysym is one phoga itself writes. Both halves matter: phoga always
/// writes exactly one keysym, which the server replicates across levels, so a keycode with
/// genuinely different symbols at different levels belongs to a real layout — conceivably a
/// Vietnamese one — and overwriting it would break someone's keys.
fn classify(syms: &[Keysym], ours: &HashSet<Keysym>) -> Claim {
    let mut distinct = syms.iter().copied().filter(|s| *s != x11rb::NO_SYMBOL);
    let Some(first) = distinct.next() else {
        return Claim::Empty;
    };
    if distinct.any(|s| s != first) {
        return Claim::InUse;
    }
    if ours.contains(&first) {
        Claim::Ours
    } else {
        Claim::InUse
    }
}

/// One claimed keycode and whatever character is bound to it.
struct Slot {
    x_keycode: u8,
    bound: Option<char>,
    /// Monotonic counter: the lowest value is the least recently used slot.
    last_used: u64,
}

/// How well the pool is holding up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Characters typed straight from a keycode already bound to them.
    pub hits: u64,
    /// Characters that needed a keycode rebound first, costing a keymap change.
    pub misses: u64,
    /// Bindings found overwritten by someone else and put back.
    pub repairs: u64,
    /// Characters phoga had nowhere to put, and therefore could not type.
    pub dropped: u64,
}

impl Stats {
    pub fn hit_rate(&self) -> f64 {
        let total = self.hits + self.misses;
        if total == 0 {
            return 1.0;
        }
        self.hits as f64 / total as f64
    }
}

/// A set of X11 keycodes claimed for typing Vietnamese.
///
/// # The one rule: never write in response to a notification
///
/// Changing the keyboard mapping is the most expensive thing phoga can do to a desktop.
/// Every `ChangeKeyboardMapping` makes the X server notify *every* client, and every
/// client — the compositor, each browser, each editor — reloads its keymap in response.
///
/// An earlier version listened for `MappingNotify` and rewrote the whole pool whenever
/// one arrived, to recover from someone else reloading the layout. But its own writes
/// produce `MappingNotify` too, and the code meant to discard those was missing from one
/// path. The result was a loop that rewrote all eighteen keycodes on every keystroke and
/// every mouse click, which stalled GNOME Shell's input handling so badly that the
/// keyboard and mouse both stopped responding.
///
/// So this type has no notification handling at all, and cannot grow that bug back.
/// Instead it checks a binding at the moment it is about to be used — one read-only round
/// trip — and writes only if that specific keycode is wrong. A healthy pool therefore
/// issues zero keymap changes no matter what notifications fly past.
pub struct Pool {
    conn: RustConnection,
    slots: Vec<Slot>,
    /// Character to index in `slots`, kept in step with `Slot::bound`.
    bound: HashMap<char, usize>,
    clock: u64,
    stats: Stats,
    settle: std::time::Duration,
    /// When recent keymap writes happened, for the circuit breaker.
    recent_writes: VecDeque<Instant>,
    /// Set while the breaker is open: no keymap writes until this time.
    tripped_until: Option<Instant>,
}

/// The most keymap writes allowed in [`WRITE_WINDOW`] during normal operation.
///
/// A person typing Vietnamese needs a new binding perhaps once a second at the very
/// worst. Twenty in five seconds is far beyond that and far below what hurts a desktop.
const WRITE_BUDGET: usize = 20;
const WRITE_WINDOW: Duration = Duration::from_secs(5);
/// How long the breaker stays open once tripped.
const COOL_DOWN: Duration = Duration::from_secs(30);

impl Pool {
    /// Connect to X and work out which keycodes are available. Writes nothing.
    ///
    /// Read-only on purpose, so `phoga doctor` can inspect the pool without disturbing a
    /// running daemon's bindings. Call [`Pool::establish`] to actually bind characters.
    ///
    /// `settle` is how long to wait after rebinding a keycode before using it. Toolkits
    /// cache the keyboard mapping and refresh it when the server tells them it changed,
    /// so a character typed in the same instant as the rebind can be read against the old
    /// mapping and come out wrong. The wait only happens when a binding is written.
    pub fn connect(settle: std::time::Duration) -> Result<Self> {
        let (conn, _screen) = x11rb::connect(None).context("connecting to the X server")?;
        let mut pool = Pool {
            conn,
            slots: Vec::new(),
            bound: HashMap::new(),
            clock: 0,
            stats: Stats::default(),
            settle,
            recent_writes: VecDeque::new(),
            tripped_until: None,
        };
        pool.claim_free_keycodes()?;
        if pool.slots.is_empty() {
            bail!("no free X11 keycodes: phoga has nowhere to put Vietnamese characters");
        }
        Ok(pool)
    }

    /// Wait until the X server has taken in the input device called `name`.
    ///
    /// Creating a `uinput` device returns as soon as the kernel has it; the X server
    /// only learns of it a moment later, through udev. Bindings written in that gap miss
    /// the new device, which then joins with the stock layout — and since it is the very
    /// device phoga types on, every seeded character would have to be repaired on first
    /// use. Returns whether the device showed up in time; not finding it is not fatal,
    /// because check-before-use repairs whatever was missed.
    pub fn wait_for_device(&self, name: &str, timeout: Duration) -> bool {
        use x11rb::protocol::xinput::ConnectionExt as _;
        let deadline = Instant::now() + timeout;
        loop {
            let seen = self
                .conn
                .xinput_list_input_devices()
                .ok()
                .and_then(|c| c.reply().ok())
                .is_some_and(|r| r.names.iter().any(|n| n.name == name.as_bytes()));
            if seen {
                return true;
            }
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Write the starting bindings: the seed characters, once.
    ///
    /// Call this *after* creating the virtual keyboard. A core-protocol keymap change is
    /// applied to every keyboard device that exists at that moment; a device created
    /// later starts from the stock layout and would not know these keycodes.
    pub fn establish(&mut self) -> Result<()> {
        let free = self.slots.len();
        for c in SEED.chars().take(free) {
            self.bind_lru(c)?;
        }
        self.sync().context("syncing the seeded keyboard mapping")?;
        self.discard_events();
        log::info!("bound {} characters to X11 keycodes", self.bound.len());
        Ok(())
    }

    /// Wait until the server has processed everything sent so far.
    ///
    /// x11rb has no `sync`, so this does what Xlib's does: issue a request that demands a
    /// reply and block on it. Any request queued earlier must have been handled by the
    /// time the reply comes back.
    fn sync(&self) -> Result<()> {
        self.conn
            .get_input_focus()
            .context("sending a sync request")?
            .reply()
            .context("waiting for the X server to catch up")?;
        Ok(())
    }

    /// Throw away whatever events the server has sent us.
    ///
    /// phoga asks for no events, but `MappingNotify` is delivered to every client
    /// regardless. They are never acted on — see the type-level docs — and are drained
    /// only so the connection's queue cannot grow without bound.
    fn discard_events(&self) {
        while let Ok(Some(_)) = self.conn.poll_for_event() {}
    }

    /// How many keycodes were claimed.
    /// Is Caps Lock on, as the X server sees it? Read-only.
    pub fn caps_lock(&self) -> Option<bool> {
        let root = self.conn.setup().roots.first()?.root;
        let reply = self.conn.query_pointer(root).ok()?.reply().ok()?;
        Some(u16::from(reply.mask) & u16::from(x11rb::protocol::xproto::KeyButMask::LOCK) != 0)
    }

    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// Find the keycodes phoga may use.
    ///
    /// Two kinds qualify. The obvious one is a keycode the layout leaves empty. The other
    /// is a keycode still holding a binding from an *earlier* phoga: a daemon that was
    /// killed or crashed never got to hand its keycodes back, and without this they would
    /// look occupied forever, and the first restart after a crash would refuse to start.
    ///
    /// A keycode is only usable if it also fits in a Linux keycode, since phoga types by
    /// sending one through `uinput`. That rules out X keycode 8, which maps to evdev 0,
    /// `KEY_RESERVED`.
    fn claim_free_keycodes(&mut self) -> Result<()> {
        let setup = self.conn.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let count = max - min + 1;
        let map = self
            .conn
            .get_keyboard_mapping(min, count)
            .context("requesting the keyboard mapping")?
            .reply()
            .context("reading the keyboard mapping")?;

        let ours: HashSet<Keysym> = chars::all_non_ascii().into_iter().map(keysym_for).collect();
        let per = map.keysyms_per_keycode.max(1) as usize;
        let mut reclaimed = 0;
        for (i, syms) in map.keysyms.chunks(per).enumerate() {
            let x_keycode = min + i as u8;
            if x_keycode <= X_KEYCODE_OFFSET {
                continue;
            }
            match classify(syms, &ours) {
                Claim::Empty => {}
                Claim::Ours => reclaimed += 1,
                Claim::InUse => continue,
            }
            self.slots.push(Slot {
                x_keycode,
                bound: None,
                last_used: 0,
            });
        }
        log::info!(
            "{} X11 keycodes available ({reclaimed} left over from an earlier phoga)",
            self.slots.len()
        );
        Ok(())
    }

    /// Bind `c` to the least recently used slot and return that slot's index.
    fn bind_lru(&mut self, c: char) -> Result<usize> {
        let idx = self
            .slots
            .iter()
            .enumerate()
            .min_by_key(|(_, s)| (s.bound.is_some(), s.last_used))
            .map(|(i, _)| i)
            .expect("pool is never empty");

        if let Some(old) = self.slots[idx].bound.take() {
            self.bound.remove(&old);
            log::debug!(
                "evicting {old:?} from keycode {}",
                self.slots[idx].x_keycode
            );
        }
        self.write(idx, c)?;
        self.slots[idx].bound = Some(c);
        self.bound.insert(c, idx);
        Ok(idx)
    }

    /// May a keymap write go ahead right now?
    ///
    /// The circuit breaker. A storm of keymap changes freezes the whole desktop — it has
    /// happened — and no bug in phoga, present or future, should be able to do that
    /// again. So writes are metered: past the budget, phoga stops writing for a while and
    /// drops the characters it cannot type. Losing a few diacritics is a nuisance; a
    /// desktop that ignores the keyboard and mouse is not recoverable without a second
    /// machine.
    fn write_allowed(&mut self) -> bool {
        let now = Instant::now();
        if let Some(until) = self.tripped_until {
            if now < until {
                return false;
            }
            self.tripped_until = None;
            self.recent_writes.clear();
            log::warn!("keymap write breaker closed again");
        }
        while self
            .recent_writes
            .front()
            .is_some_and(|t| now.duration_since(*t) > WRITE_WINDOW)
        {
            self.recent_writes.pop_front();
        }
        if self.recent_writes.len() >= WRITE_BUDGET {
            self.tripped_until = Some(now + COOL_DOWN);
            log::error!(
                "more than {WRITE_BUDGET} keymap writes in {WRITE_WINDOW:?}: refusing to \
                 write for {COOL_DOWN:?} to protect the desktop. This is a bug in phoga."
            );
            return false;
        }
        self.recent_writes.push_back(now);
        true
    }

    /// Has the breaker tripped at any point? For `pool-check` and the logs.
    pub fn breaker_open(&self) -> bool {
        self.tripped_until.is_some()
    }

    /// Send one binding to the server. The only place a keymap change is issued, apart
    /// from [`Pool::release`].
    fn write(&self, idx: usize, c: char) -> Result<()> {
        let keycode = self.slots[idx].x_keycode;
        self.conn
            .change_keyboard_mapping(1, keycode, 1, &[keysym_for(c)])
            .with_context(|| format!("binding {c:?} to X keycode {keycode}"))?;
        Ok(())
    }

    /// Does the server still agree that this slot's keycode means `c`? Read-only.
    fn intact(&self, idx: usize, c: char) -> bool {
        let keycode = self.slots[idx].x_keycode;
        let Ok(cookie) = self.conn.get_keyboard_mapping(keycode, 1) else {
            return false;
        };
        let Ok(map) = cookie.reply() else {
            return false;
        };
        map.keysyms.first() == Some(&keysym_for(c))
    }

    /// Wait for a binding that was just written to take effect everywhere.
    fn settle_after_write(&self) {
        // The change must be in effect, and visible to the application, before the key
        // event arrives by the entirely separate path through the kernel.
        let _ = self.sync();
        self.discard_events();
        std::thread::sleep(self.settle);
    }

    /// Release every claimed keycode, leaving the layout as it was found.
    pub fn release(&mut self) -> Result<()> {
        for slot in &self.slots {
            if slot.bound.is_some() {
                let _ =
                    self.conn
                        .change_keyboard_mapping(1, slot.x_keycode, 1, &[x11rb::NO_SYMBOL]);
            }
        }
        self.sync()
            .context("syncing the released keyboard mapping")?;
        self.discard_events();
        self.bound.clear();
        for slot in &mut self.slots {
            slot.bound = None;
        }
        Ok(())
    }
}

impl CharResolver for Pool {
    fn resolve(&mut self, c: char) -> Option<Keystroke> {
        if let Some(k) = keyboard::from_char(c) {
            return Some(k);
        }
        self.clock += 1;

        let idx = match self.bound.get(&c).copied() {
            Some(i) => {
                // Check before use instead of reacting to notifications. If something
                // reloaded the layout since this keycode was bound, this is where it is
                // noticed, and only this one keycode is put back.
                if self.intact(i, c) {
                    self.stats.hits += 1;
                } else {
                    if !self.write_allowed() {
                        self.stats.dropped += 1;
                        return None;
                    }
                    self.stats.repairs += 1;
                    log::info!("binding for {c:?} was overwritten, restoring it");
                    if let Err(e) = self.write(i, c) {
                        log::error!("cannot type {c:?}: {e:#}");
                        self.stats.dropped += 1;
                        return None;
                    }
                    self.settle_after_write();
                }
                i
            }
            None => {
                if !self.write_allowed() {
                    self.stats.dropped += 1;
                    return None;
                }
                self.stats.misses += 1;
                match self.bind_lru(c) {
                    Ok(i) => {
                        self.settle_after_write();
                        i
                    }
                    Err(e) => {
                        log::error!("cannot type {c:?}: {e:#}");
                        self.stats.dropped += 1;
                        return None;
                    }
                }
            }
        };
        self.discard_events();

        self.slots[idx].last_used = self.clock;
        let evdev_code = self.slots[idx].x_keycode - X_KEYCODE_OFFSET;
        Some(Keystroke {
            code: KeyCode::new(evdev_code as u16),
            shift: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ours() -> HashSet<Keysym> {
        chars::all_non_ascii().into_iter().map(keysym_for).collect()
    }

    const NONE: Keysym = x11rb::NO_SYMBOL;

    #[test]
    fn empty_keycodes_are_free() {
        assert_eq!(classify(&[NONE, NONE, NONE, NONE], &ours()), Claim::Empty);
        assert_eq!(classify(&[], &ours()), Claim::Empty);
    }

    #[test]
    fn reclaims_a_keycode_an_earlier_phoga_left_bound() {
        // Exactly the shape the X server reports back after phoga binds one keysym: the
        // single symbol replicated across levels. This is the case that was bricking
        // restarts after any abnormal exit.
        let d = keysym_for('\u{111}');
        assert_eq!(classify(&[d, NONE, d], &ours()), Claim::Ours);
        assert_eq!(classify(&[keysym_for('\u{1ebf}')], &ours()), Claim::Ours);
    }

    #[test]
    fn leaves_the_real_layout_alone() {
        let a = 0x0061; // XK_a
        let shift_a = 0x0041; // XK_A
        assert_eq!(classify(&[a, shift_a], &ours()), Claim::InUse);
        assert_eq!(classify(&[a, NONE, a], &ours()), Claim::InUse);
    }

    #[test]
    fn leaves_a_multi_level_vietnamese_layout_alone() {
        // Someone running a real Vietnamese XKB layout has distinct symbols per level.
        // Those keys are theirs, not ours, even though the symbols are Vietnamese.
        let lower = keysym_for('\u{1ebf}');
        let upper = keysym_for('\u{1ebe}');
        assert_eq!(classify(&[lower, upper], &ours()), Claim::InUse);
    }

    #[test]
    fn unicode_keysyms_follow_the_x11_convention() {
        assert_eq!(keysym_for('\u{111}'), 0x0100_0111);
        assert_eq!(keysym_for('\u{1ebf}'), 0x0100_1ebf);
    }
}
