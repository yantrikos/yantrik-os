//! Whether the model can be trusted to be whole, decided in one place (#1257 round 5, P3).
//!
//! Any program on the accessibility bus runs as the person, so this service does not promise
//! that such a program cannot delay a window out of the model. It promises something it can
//! keep: **the model is never silently wrong.** Whenever the watcher refused, skipped or was cut
//! short on anything, `complete` is false and `incomplete` says, in small counters, what kind of
//! thing it was. A reader that sees `complete: false` looks at the screen instead.
//!
//! - It starts false, and is false again after a gap, a private time and a bus that went away.
//! - It goes false at the first refusal, whatever kind. Each kind is a counter, with no names and
//!   no times.
//! - It becomes true only through [`Completeness::heard_everything`]: a listing that asked every
//!   registered application, heard all of them, and left nothing waiting. That clears the
//!   counters too.
//!
//! The model calls this when it applies a fact, and a change of `complete` in either direction is
//! an event in the ring (`screen::Kind::CompletenessChanged`), so a `since` reader is woken.

use serde::Serialize;

/// How many of each kind of refusal there has been since the model was last whole. Counters, not
/// a log: nothing here names an application or says when.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Incomplete {
    /// Questions the watcher would not ask: the connection or everyone had used their share.
    pub questions_refused: u32,
    /// Applications a listing did not hear from: not asked (busy, over the cap, not reached), or
    /// asked and silent.
    pub not_asked_in_listing: u32,
    /// Listings stopped by their own time limit.
    pub listing_cut: u32,
    /// Windows waiting to be learned that were pushed out or given up on.
    pub slots_pushed_out: u32,
    /// Windows the model would not keep, or closed to make room.
    pub windows_refused: u32,
}

/// What the watcher refused, skipped or was cut short on, and how many times.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    QuestionsRefused(u32),
    NotAsked(u32),
    ListingCut,
    SlotsPushedOut(u32),
    WindowsRefused(u32),
}

#[derive(Debug, Default)]
pub struct Completeness {
    complete: bool,
    why: Incomplete,
}

impl Completeness {
    pub fn complete(&self) -> bool {
        self.complete
    }

    pub fn why(&self) -> Incomplete {
        self.why
    }

    /// Something was refused, skipped or cut short. True when this made the model incomplete.
    pub fn missed(&mut self, why: Why) -> bool {
        let counter = match why {
            Why::QuestionsRefused(n) => (&mut self.why.questions_refused, n),
            Why::NotAsked(n) => (&mut self.why.not_asked_in_listing, n),
            Why::ListingCut => (&mut self.why.listing_cut, 1),
            Why::SlotsPushedOut(n) => (&mut self.why.slots_pushed_out, n),
            Why::WindowsRefused(n) => (&mut self.why.windows_refused, n),
        };
        *counter.0 = counter.0.saturating_add(counter.1);
        std::mem::take(&mut self.complete)
    }

    /// The model may be wrong in ways nothing counted: a gap, a private time, a bus that went
    /// away. True when this made it incomplete.
    pub fn lost(&mut self) -> bool {
        std::mem::take(&mut self.complete)
    }

    /// A listing asked every registered application, heard all of them, and left nothing
    /// waiting. True when this made the model complete.
    pub fn heard_everything(&mut self) -> bool {
        self.why = Incomplete::default();
        !std::mem::replace(&mut self.complete, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_starts_incomplete_and_only_a_full_listing_makes_it_complete() {
        let mut state = Completeness::default();
        assert!(!state.complete(), "until the first full listing");
        assert!(state.heard_everything());
        assert!(state.complete());
        assert!(!state.heard_everything(), "saying it again is not a change");
    }

    #[test]
    fn each_kind_of_refusal_counts_and_the_first_makes_it_incomplete() {
        let mut state = Completeness::default();
        state.heard_everything();
        assert!(state.missed(Why::QuestionsRefused(2)), "the first one is a change");
        assert!(!state.missed(Why::NotAsked(3)));
        state.missed(Why::ListingCut);
        state.missed(Why::SlotsPushedOut(1));
        state.missed(Why::WindowsRefused(4));
        assert_eq!(state.why(), Incomplete { questions_refused: 2, not_asked_in_listing: 3, listing_cut: 1, slots_pushed_out: 1, windows_refused: 4 });
        assert!(!state.complete());
    }

    #[test]
    fn a_full_listing_clears_the_counters_too() {
        let mut state = Completeness::default();
        state.missed(Why::QuestionsRefused(5));
        assert!(state.heard_everything());
        assert_eq!(state.why(), Incomplete::default());
    }

    #[test]
    fn losing_track_makes_it_incomplete_once() {
        let mut state = Completeness::default();
        state.heard_everything();
        assert!(state.lost());
        assert!(!state.lost());
    }

    #[test]
    fn the_counters_do_not_wrap() {
        let mut state = Completeness::default();
        state.missed(Why::QuestionsRefused(u32::MAX));
        state.missed(Why::QuestionsRefused(7));
        assert_eq!(state.why().questions_refused, u32::MAX);
    }
}
