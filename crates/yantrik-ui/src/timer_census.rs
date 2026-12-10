//! Which `Timer` wakes the UI thread, and how often (#1615).
//!
//! At rest the UI thread wakes about 20 times a second and nothing on screen changes. Reading the
//! code gives candidates, not an answer, so every repeating `Timer` that lives for the whole run
//! calls [`tick`] first thing in its callback. With `YANTRIK_TIMER_CENSUS` unset that is one
//! relaxed atomic load. With it set (to anything), each name's count is logged at `info`, once
//! every [`EVERY`], as `timer census` with a per-second rate, busiest first — the line that names
//! the 20 a second on the test VM.
//!
//! Also counted, by the same names-and-rates line: every `slint::invoke_from_event_loop` post
//! ([`post`], the call site's `file:line`), which is how a worker wakes the UI thread without a
//! timer. A channel polled with a timeout on the UI thread can only be inside a `Timer` callback
//! (counted there) or a blocking `recv_timeout` on the UI thread itself; none of the `recv_timeout`
//! calls was wrapped: they sit in bridge, capture, voice and worker modules and I did not trace each to
//! its thread, so a UI-thread `recv_timeout` is the one wake-up this census cannot see.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How often the counts are logged and reset.
pub const EVERY: Duration = Duration::from_secs(10);

/// 0 unknown, 1 off, 2 on.
static MODE: AtomicU8 = AtomicU8::new(0);
static COUNTS: Mutex<Option<(Instant, HashMap<&'static str, u64>)>> = Mutex::new(None);

fn on() -> bool {
    match MODE.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => {
            let set = std::env::var_os("YANTRIK_TIMER_CENSUS").is_some();
            MODE.store(if set { 2 } else { 1 }, Ordering::Relaxed);
            set
        }
    }
}

/// One firing of the timer called `name`. Call it on the UI thread, from the timer's callback.
pub fn tick(name: &'static str) {
    if !on() {
        return;
    }
    let report = {
        let mut guard = COUNTS.lock().unwrap_or_else(|e| e.into_inner());
        let (since, counts) = guard.get_or_insert_with(|| (Instant::now(), HashMap::new()));
        *counts.entry(name).or_default() += 1;
        if since.elapsed() >= EVERY {
            let secs = since.elapsed().as_secs_f64();
            let line = lines(counts, secs);
            *since = Instant::now();
            counts.clear();
            Some(line)
        } else {
            None
        }
    };
    if let Some(line) = report {
        tracing::info!(target: "timer_census", "timer census: {line}");
    }
}

/// `slint::invoke_from_event_loop`, counted: one post to the UI thread from any thread. A post
/// wakes the UI thread as surely as a timer does, and a worker that posts several times a second
/// at rest is a wake-up no `Timer` count would show. `name` is the call site (`file!():line!()`).
pub fn post<F: FnOnce() + Send + 'static>(name: &'static str, f: F) -> Result<(), slint::EventLoopError> {
    tick(name);
    slint::invoke_from_event_loop(f)
}

/// `Weak::upgrade_in_event_loop`, counted the same way.
pub fn upgrade<T: slint::ComponentHandle + 'static, F: FnOnce(T) + Send + 'static>(
    weak: &slint::Weak<T>,
    name: &'static str,
    f: F,
) -> Result<(), slint::EventLoopError> {
    tick(name);
    weak.upgrade_in_event_loop(f)
}

/// `name 10.0/s, other 4.0/s`, busiest first.
fn lines(counts: &HashMap<&'static str, u64>, secs: f64) -> String {
    let mut all: Vec<(&&str, &u64)> = counts.iter().collect();
    all.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    all.iter().map(|(n, c)| format!("{n} {:.1}/s", **c as f64 / secs.max(0.001))).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_names_the_busiest_timer_first_with_a_rate() {
        let counts = HashMap::from([("agents", 40), ("cards", 100), ("boot", 1)]);
        assert_eq!(lines(&counts, 10.0), "cards 10.0/s, agents 4.0/s, boot 0.1/s");
    }
}
