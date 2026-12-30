//! For a test whose code logs on a thread of its own, or on a thread the test harness owns (the one UI thread of the app
//! tests): the log of every thread of the test binary, from a mark on.

use std::sync::OnceLock;

use crate::log_catch::{stay_awake, Catch};

static ALL: OnceLock<Catch> = OnceLock::new();

/// Where the lines of every thread are kept, from the mark on.
pub struct Heard {
    from: usize,
}

/// Listen to every thread of this test binary (once, for the process) and mark the end of what was logged so far.
///
/// Other tests of the binary log meanwhile, and their lines are heard too: a test checks for **its own words**, and
/// for a marker that no other test uses. Panics if the binary has another global listener (there can be only one).
pub fn everywhere() -> Heard {
    stay_awake();
    let all = ALL.get_or_init(|| {
        let catch = Catch::default();
        tracing::subscriber::set_global_default(catch.clone()).expect("another global log listener is set in this test binary: use this one in its place");
        catch
    });
    Heard { from: all.0.lock().unwrap_or_else(|e| e.into_inner()).len() }
}

impl Heard {
    /// The lines logged since the mark, as `logged` gives them.
    pub fn lines(&self) -> Vec<String> {
        let all = ALL.get().expect("heard after everywhere()");
        all.0.lock().unwrap_or_else(|e| e.into_inner())[self.from..].to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::everywhere;

    #[test]
    fn a_line_of_another_thread_is_heard_from_the_mark_on() {
        tracing::info!("before the mark, 7f3a");
        let heard = everywhere();
        std::thread::spawn(|| tracing::warn!(kind = "other", "on a thread of its own, 7f3a")).join().unwrap();
        let lines = heard.lines();
        assert!(lines.iter().any(|l| l.contains("on a thread of its own, 7f3a") && l.contains("kind=\"other\"")), "{lines:?}");
        assert!(!lines.iter().any(|l| l.contains("before the mark, 7f3a")), "{lines:?}");
    }
}
