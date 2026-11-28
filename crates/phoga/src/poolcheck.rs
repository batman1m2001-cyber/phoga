//! `phoga pool-check`: measure how many keymap changes the pool causes.
//!
//! Talks to the X server only — no input devices are created, grabbed or typed on — so it
//! is safe to run on a desktop in use. A second connection counts the `MappingNotify`
//! events every client receives while the pool is exercised.
//!
//! The number that matters is the one for repeated use of already-bound characters. It
//! must be zero: a keymap change makes every application on the desktop reload its
//! keymap, and a pool that causes one per keystroke stalls the compositor.

use anyhow::{bail, Context, Result};
use phoga_input::CharResolver;
use phoga_x11::Pool;
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::ConnectionExt;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

struct Counter {
    conn: RustConnection,
}

impl Counter {
    fn new() -> Result<Self> {
        let (conn, _) = x11rb::connect(None).context("connecting the counter to X")?;
        Ok(Counter { conn })
    }

    /// `MappingNotify` events received since the last call.
    fn take(&self) -> Result<usize> {
        // Give the server a moment, then force a round trip so everything it has sent is
        // in our queue.
        std::thread::sleep(Duration::from_millis(150));
        self.conn.get_input_focus()?.reply()?;
        let mut n = 0;
        while let Some(ev) = self.conn.poll_for_event()? {
            if matches!(ev, Event::MappingNotify(_)) {
                n += 1;
            }
        }
        Ok(n)
    }
}

pub fn run() -> Result<()> {
    let counter = Counter::new()?;
    counter.take()?;

    let mut pool = Pool::connect(Duration::from_millis(1))?;
    println!("pool: {} keycodes", pool.capacity());
    println!(
        "  connect (read-only)        : {:>4} MappingNotify",
        counter.take()?
    );

    pool.establish()?;
    let seeded = counter.take()?;
    println!("  establish (seed, once)     : {seeded:>4} MappingNotify");

    // The case that used to melt the desktop: ordinary typing of bound characters.
    for _ in 0..100 {
        for c in ['đ', 'ế', 'ư', 'ơ', 'á'] {
            pool.resolve(c).context("resolving a seeded character")?;
        }
    }
    let steady = counter.take()?;
    println!("  500 uses of bound chars    : {steady:>4} MappingNotify   <- must be 0");

    // Characters outside the seed each cost one rebind, and only one.
    for c in ['ỹ', 'ỵ', 'ỷ'] {
        pool.resolve(c).context("resolving an unseeded character")?;
    }
    let misses = counter.take()?;
    println!("  3 new characters           : {misses:>4} MappingNotify");
    for _ in 0..50 {
        for c in ['ỹ', 'ỵ', 'ỷ'] {
            pool.resolve(c);
        }
    }
    let again = counter.take()?;
    println!("  150 more uses of those     : {again:>4} MappingNotify   <- must be 0");

    // The circuit breaker: ask for far more new bindings than any typist could need and
    // check that the pool refuses instead of flooding the desktop.
    let mut refused = 0;
    for c in phoga_engine::chars::all_non_ascii().into_iter().take(60) {
        if pool.resolve(c).is_none() {
            refused += 1;
        }
    }
    let flood = counter.take()?;
    println!(
        "  60 new chars at once       : {flood:>4} MappingNotify, {refused} refused by the breaker"
    );
    if !pool.breaker_open() || flood > 25 {
        bail!("the circuit breaker did not stop a write flood");
    }

    let stats = pool.stats();
    pool.release()?;
    println!(
        "  release                    : {:>4} MappingNotify",
        counter.take()?
    );
    println!(
        "stats: {} hits, {} misses, {} repairs, {} dropped",
        stats.hits, stats.misses, stats.repairs, stats.dropped
    );

    if steady != 0 || again != 0 {
        bail!("the pool changes the keymap during ordinary use");
    }
    println!("\nOrdinary typing causes no keymap changes.");
    Ok(())
}

/// `phoga keymap-watch`: print how many keymap changes the desktop sees each second.
///
/// Purely passive. Run it next to a daemon to see whether typing disturbs the keymap.
pub fn watch(seconds: u64) -> Result<()> {
    let counter = Counter::new()?;
    counter.take()?;
    let mut total = 0;
    for s in 1..=seconds {
        std::thread::sleep(Duration::from_millis(850));
        let n = counter.take()?;
        total += n;
        println!("t={s:>3}s  {n:>4} MappingNotify");
    }
    println!("total {total} in {seconds}s");
    Ok(())
}
