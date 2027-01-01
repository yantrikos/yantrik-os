//! A held `harness.poll` (#1615).
//!
//! A poll that carries `"wait": true`, and finds nothing for its session, is held open until
//! something arrives for that session (a turn, a cancel, an ended conversation, an answer), the
//! session is dropped or replaced, another poll takes its place, or the hold runs out. It then
//! answers as an immediate poll would. A poll without `wait` is answered at once, as it always was.
//!
//! The wait is on a per-session [`Wake`], never on the host's lock: the state lock is not held
//! while a poll waits, and the one thread a held poll occupies is a blocking-pool thread of the
//! transport (the handler runs in `spawn_blocking`), not a runtime worker. The number of held polls
//! is capped; past the cap a poll answers at once.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::{Host, Peer};

/// How long a held poll waits before it answers empty.
pub const HOLD: Duration = Duration::from_secs(25);

/// How many polls the host holds open at once, in total. A poll past this answers at once.
pub const MAX_HELD: usize = 32;

/// What wakes a session's held poll.
#[derive(Default)]
pub(super) struct Wake {
    state: Mutex<WakeState>,
    cv: Condvar,
}

#[derive(Default)]
struct WakeState {
    /// Bumped by every [`Wake::notify`].
    seq: u64,
    /// The poll that holds this session now; an older one is ended by a newer one.
    holder: u64,
}

impl Wake {
    /// Something arrived for this session, or it is gone.
    pub(super) fn notify(&self) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.seq = s.seq.wrapping_add(1);
        self.cv.notify_all();
    }

    /// A poll starts: it becomes the session's holder (ending any earlier one), and says which
    /// `seq` it has seen, so anything after is not missed.
    fn begin(&self) -> (u64, u64) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.holder = s.holder.wrapping_add(1);
        s.seq = s.seq.wrapping_add(1);
        self.cv.notify_all();
        (s.holder, s.seq)
    }

    /// Wait until woken, replaced, closed or `until`. `true` when this poll is still the holder.
    fn wait(&self, ticket: u64, seen: u64, until: Instant, off: &dyn Fn() -> bool) -> bool {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if s.holder != ticket {
                return false;
            }
            let now = Instant::now();
            if s.seq != seen || off() || now >= until {
                return true;
            }
            s = self.cv.wait_timeout(s, until - now).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

/// One slot of the host's cap on held polls, given back when the poll ends.
struct Slot(Arc<AtomicUsize>);

impl Slot {
    fn take(held: &Arc<AtomicUsize>, max: usize) -> Option<Slot> {
        if held.fetch_add(1, Ordering::SeqCst) >= max {
            held.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        Some(Slot(held.clone()))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Whether a poll's answer says nothing: `{}`, or only the person's `initiative`, which every poll
/// carries.
fn says_nothing(reply: &serde_json::Value) -> bool {
    reply.as_object().is_some_and(|o| o.keys().all(|k| k == "initiative"))
}

impl Host {
    /// The same host, holding a polling session's poll for `hold` instead of 25 seconds: the seam
    /// the tests use for the clock.
    pub fn with_poll_hold(mut self, hold: Duration) -> Host {
        self.hold = hold;
        self
    }

    /// The same host, holding at most `max` polls open at once.
    pub fn with_max_held_polls(mut self, max: usize) -> Host {
        self.max_held = max;
        self
    }

    /// How many polls are held open now.
    pub fn held_polls(&self) -> usize {
        self.held.load(Ordering::SeqCst)
    }

    /// End every held poll at once (each answers as it stands), and hold no more. For the shell
    /// stopping: it stays so. A pause does the same until it ends ([`Host::pause`]).
    pub fn release_held_polls(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.wake_all();
    }

    /// Whether polls are being held back: the host is paused or the shell is stopping.
    fn holding_off(&self) -> bool {
        self.closing.load(Ordering::SeqCst) || self.stopped.load(Ordering::SeqCst)
    }

    pub(super) fn wake_all(&self) {
        let wakes: Vec<Arc<Wake>> = self.lock().attached.values().map(|a| a.wake.clone()).collect();
        for wake in wakes {
            wake.notify();
        }
    }

    /// `harness.poll`: answered at once unless the caller sent `wait: true` and nothing is waiting.
    pub(super) fn poll(&self, params: &serde_json::Value, peer: Peer) -> Result<serde_json::Value, String> {
        if params["wait"].as_bool() != Some(true) {
            return self.poll_now(params, peer);
        }
        let wake = {
            let mut state = self.lock();
            self.reap(&mut state);
            Self::touch(&mut state.attached, params, peer, &*self.descends)?.wake.clone()
        };
        // Taken before the look, so that whatever arrives after it is seen.
        let (ticket, seen) = wake.begin();
        let reply = self.poll_now(params, peer)?;
        if !says_nothing(&reply) || self.holding_off() || self.turn_waiting(params, peer) {
            return Ok(reply);
        }
        let Some(_slot) = Slot::take(&self.held, self.max_held) else { return Ok(reply) };
        #[cfg(test)]
        if let Some(hook) = &self.before_wait {
            hook();
        }
        if !wake.wait(ticket, seen, Instant::now() + self.hold, &|| self.holding_off()) {
            // Another poll for this session took over: this one ends empty.
            return Ok(reply);
        }
        self.poll_now(params, peer)
    }

    /// Whether a turn sits in the session's queue that a poll did not take (one waiting on the
    /// person's grants), which a held poll must not sleep on.
    fn turn_waiting(&self, params: &serde_json::Value, peer: Peer) -> bool {
        let mut state = self.lock();
        self.reap(&mut state);
        Self::touch(&mut state.attached, params, peer, &*self.descends)
            .map(|h| Self::next_waiting(h).is_some())
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::AgentId;
    use crate::protocol;
    use crate::Turn;
    use serde_json::json;
    use std::thread;

    fn host(hold: Duration) -> Host {
        Host::new(vec![]).with_poll_hold(hold)
    }

    fn attach(host: &Host, id: &str) -> String {
        host.handle(protocol::ATTACH, &json!({ "id": id, "name": id })).unwrap()["session"].as_str().unwrap().to_string()
    }

    fn waiting(session: &str) -> serde_json::Value {
        json!({ "session": session, "wait": true })
    }

    fn hooked(host: Host, hook: impl Fn() + Send + Sync + 'static) -> Host {
        let mut host = host;
        host.before_wait = Some(Arc::new(hook));
        host
    }

    fn held_for(host: &Host, n: usize) {
        let until = Instant::now() + Duration::from_secs(5);
        while host.held_polls() != n {
            assert!(Instant::now() < until, "{} held, wanted {n}", host.held_polls());
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_held_poll_answers_at_once_when_a_turn_arrives() {
        let host = host(Duration::from_secs(30));
        let session = attach(&host, "pi");
        let h = host.clone();
        let s = session.clone();
        let started = Instant::now();
        let poll = thread::spawn(move || h.handle(protocol::POLL, &waiting(&s)).unwrap());
        held_for(&host, 1);
        let _answer = host.send_to(&AgentId::new("pi", AgentId::MAIN), Turn::typed("hello")).unwrap();
        let reply = poll.join().unwrap();
        assert_eq!(reply["text"], "hello");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(host.held_polls(), 0);
    }

    #[test]
    fn a_held_poll_answers_empty_when_the_hold_runs_out() {
        let host = host(Duration::from_millis(300));
        let session = attach(&host, "pi");
        let started = Instant::now();
        let reply = host.handle(protocol::POLL, &waiting(&session)).unwrap();
        assert!(says_nothing(&reply), "{reply}");
        assert!(started.elapsed() >= Duration::from_millis(300), "it did not wait");
        assert_eq!(host.held_polls(), 0);
    }

    #[test]
    fn a_cancel_ends_the_hold() {
        let host = host(Duration::from_secs(30));
        let session = attach(&host, "pi");
        let agent = AgentId::new("pi", AgentId::MAIN);
        let h = host.clone();
        let s = session.clone();
        let poll = thread::spawn(move || h.handle(protocol::POLL, &waiting(&s)).unwrap());
        held_for(&host, 1);
        // A turn in flight, then stopped: the harness is told, and not after 30 seconds.
        let _answer = host.send_to(&agent, Turn::typed("x")).unwrap();
        let first = poll.join().unwrap();
        assert!(first["turn_id"].is_u64());
        let h = host.clone();
        let s = session.clone();
        let poll = thread::spawn(move || h.handle(protocol::POLL, &waiting(&s)).unwrap());
        held_for(&host, 1);
        assert!(host.stop_agent(&agent));
        let reply = poll.join().unwrap();
        assert_eq!(reply["cancelled"], json!([first["turn_id"]]));
    }

    #[test]
    fn a_second_poll_ends_the_first_with_an_empty_answer() {
        let host = host(Duration::from_secs(30));
        let session = attach(&host, "pi");
        let (h, s) = (host.clone(), session.clone());
        let first = thread::spawn(move || h.handle(protocol::POLL, &waiting(&s)).unwrap());
        held_for(&host, 1);
        let (h, s) = (host.clone(), session.clone());
        let second = thread::spawn(move || h.handle(protocol::POLL, &waiting(&s)).unwrap());
        let ended = first.join().unwrap();
        assert!(says_nothing(&ended), "{ended}");
        // The second still holds.
        held_for(&host, 1);
        assert!(!second.is_finished());
        host.release_held_polls();
        second.join().unwrap();
    }

    #[test]
    fn a_dropped_session_ends_its_held_poll_at_once() {
        let host = host(Duration::from_secs(30));
        let session = attach(&host, "pi");
        let (h, s) = (host.clone(), session.clone());
        let started = Instant::now();
        let poll = thread::spawn(move || h.handle(protocol::POLL, &waiting(&s)));
        held_for(&host, 1);
        host.handle(protocol::DETACH, &json!({ "session": session })).unwrap();
        let answer = poll.join().unwrap();
        // It ended, with the answer any call on a dropped session gets: attach again.
        assert!(answer.unwrap_err().contains("not attached"));
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(host.held_polls(), 0);
    }

    #[test]
    fn past_the_cap_a_poll_answers_at_once() {
        let host = host(Duration::from_secs(30)).with_max_held_polls(1);
        let (one, two) = (attach(&host, "pi"), attach(&host, "hermes"));
        let (h, s) = (host.clone(), one);
        let held = thread::spawn(move || h.handle(protocol::POLL, &waiting(&s)).unwrap());
        held_for(&host, 1);
        let started = Instant::now();
        let reply = host.handle(protocol::POLL, &waiting(&two)).unwrap();
        assert!(says_nothing(&reply));
        assert!(started.elapsed() < Duration::from_secs(5), "it was held past the cap");
        assert_eq!(host.held_polls(), 1);
        host.release_held_polls();
        held.join().unwrap();
    }

    #[test]
    fn a_poll_without_wait_is_answered_at_once() {
        let host = host(Duration::from_secs(30));
        let session = attach(&host, "pi");
        let started = Instant::now();
        let reply = host.handle(protocol::POLL, &json!({ "session": session })).unwrap();
        assert!(says_nothing(&reply));
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(host.held_polls(), 0);
    }

    #[test]
    fn a_turn_already_waiting_is_not_slept_on() {
        let host = host(Duration::from_secs(30));
        let session = attach(&host, "pi");
        let _answer = host.send_to(&AgentId::new("pi", AgentId::MAIN), Turn::typed("x")).unwrap();
        let started = Instant::now();
        let reply = host.handle(protocol::POLL, &waiting(&session)).unwrap();
        assert_eq!(reply["text"], "x");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn pause_ends_a_held_poll_and_polls_during_it_answer_at_once_and_hold_again_after() {
        let host = host(Duration::from_secs(30));
        let session = attach(&host, "pi");
        let (h, s) = (host.clone(), session.clone());
        let started = Instant::now();
        let poll = thread::spawn(move || h.handle(protocol::POLL, &waiting(&s)).unwrap());
        held_for(&host, 1);
        host.pause(Some("Private mode is on".into()));
        assert!(says_nothing(&poll.join().unwrap()));
        assert!(started.elapsed() < Duration::from_secs(5), "the pause did not end the hold");
        // During the pause a poll is answered at once.
        let during = Instant::now();
        assert!(says_nothing(&host.handle(protocol::POLL, &waiting(&session)).unwrap()));
        assert!(during.elapsed() < Duration::from_secs(5), "held during a pause");
        // After it, polls hold again.
        host.pause(None);
        let (h, s) = (host.clone(), session.clone());
        let again = thread::spawn(move || h.handle(protocol::POLL, &waiting(&s)).unwrap());
        held_for(&host, 1);
        assert!(!again.is_finished());
        host.release_held_polls();
        again.join().unwrap();
    }

    #[test]
    fn the_stop_path_ends_a_held_poll_and_none_is_held_after_it() {
        let host = host(Duration::from_secs(30));
        let session = attach(&host, "pi");
        let (h, s) = (host.clone(), session.clone());
        let started = Instant::now();
        let poll = thread::spawn(move || h.handle(protocol::POLL, &waiting(&s)).unwrap());
        held_for(&host, 1);
        host.release_held_polls();
        poll.join().unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));
        // A pause that ends after the shell began stopping does not let polls hold again.
        host.pause(None);
        let after = Instant::now();
        assert!(says_nothing(&host.handle(protocol::POLL, &waiting(&session)).unwrap()));
        assert!(after.elapsed() < Duration::from_secs(5), "held after stop");
    }

    /// A turn queued after the poll looked and before it waits must end the wait at once.
    #[test]
    fn a_turn_queued_between_the_look_and_the_wait_is_not_missed() {
        let slot: Arc<Mutex<Option<Host>>> = Arc::new(Mutex::new(None));
        let seam = slot.clone();
        let host = hooked(host(Duration::from_secs(30)), move || {
            let host = seam.lock().unwrap().clone().expect("host set");
            host.send_to(&AgentId::new("pi", AgentId::MAIN), Turn::typed("late")).unwrap();
        });
        *slot.lock().unwrap() = Some(host.clone());
        let session = attach(&host, "pi");
        let started = Instant::now();
        let reply = host.handle(protocol::POLL, &waiting(&session)).unwrap();
        assert_eq!(reply["text"], "late", "{reply}");
        assert!(started.elapsed() < Duration::from_secs(5), "the wait slept through the turn");
    }

    #[test]
    fn a_wake_after_begin_ends_wait_at_once() {
        let wake = Wake::default();
        let (ticket, seen) = wake.begin();
        wake.notify();
        let started = Instant::now();
        assert!(wake.wait(ticket, seen, Instant::now() + Duration::from_secs(30), &|| false));
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
