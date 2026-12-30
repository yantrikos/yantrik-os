//! Test help: what a piece of code logs, as lines of `level message field=value …`, caught without any subscriber crate.

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

struct Line(String);

impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let _ = write!(self.0, " {}={:?}", field.name(), value);
    }
}

#[derive(Clone, Default)]
pub(crate) struct Catch(pub(crate) Arc<Mutex<Vec<String>>>);

impl Subscriber for Catch {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }
    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn event(&self, event: &Event<'_>) {
        let mut line = Line(format!("{}", event.metadata().level()));
        event.record(&mut line);
        self.0.lock().unwrap().push(line.0);
    }
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
}

/// Two listeners that stay registered for as long as the tests run, and that no thread is told to log to.
///
/// A log line asks once whether anybody listens, and remembers it. While no more than one listener is registered, `tracing` asks only the
/// thread that reaches the line first: a test beside this one, with nobody listening, made the line silent for all, and the lines
/// were missing here (main was red with it on 30 December). With two registered it asks every one of them.
pub(crate) fn stay_awake() {
    static AWAKE: std::sync::OnceLock<[tracing::Dispatch; 2]> = std::sync::OnceLock::new();
    AWAKE.get_or_init(|| [tracing::Dispatch::new(Catch::default()), tracing::Dispatch::new(Catch::default())]);
}

/// Run `f` and give back the lines it logged.
pub fn logged<T>(f: impl FnOnce() -> T) -> (T, Vec<String>) {
    stay_awake();
    let catch = Catch::default();
    let out = tracing::subscriber::with_default(catch.clone(), f);
    let lines = catch.0.lock().unwrap().clone();
    (out, lines)
}
