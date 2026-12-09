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
//! # What a reader sees moves on the grid, and no faster (#1257 round 6, H1)
//!
//! A refusal can follow what a person does: a question about a window is asked because text
//! changed in it. So what is *shown* (`complete`, the counters, and the ring's
//! `completeness_changed`) is a copy of the live state, taken only at a point of the text grid
//! (`throttle`), and shared by every window. A reader learns that the model changed in a step
//! and nothing about when in it. The counters that questions move count the steps in which
//! one was refused or unanswered, never the questions: one question is one keystroke, and a
//! count of them would be the length of what was typed. Losing track (a gap, a private time, the
//! bus going away) is not typing and is shown at once, as the gap that goes with it is.
//!
//! The model calls this when it applies a fact, and a change of what is shown in either direction
//! is an event in the ring (`screen::Kind::CompletenessChanged`), so a `since` reader is woken.

use std::time::Instant;

use serde::Serialize;

/// How many of each kind of refusal there has been since the model was last whole. Counters, not
/// a log: nothing here names an application or says when. The first two count steps of the text
/// grid in which one happened, not questions.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Incomplete {
    /// Steps in which a question was not asked: the connection or everyone had used their share.
    pub questions_refused: u32,
    /// Steps in which a question went unanswered, or a climb to a window ended short.
    pub questions_unanswered: u32,
    /// Applications a listing did not hear from, or heard only in part: not asked (busy, over the
    /// cap, not reached), asked and silent, or whose windows could not all be read.
    pub not_asked_in_listing: u32,
    /// Listings stopped by their own time limit.
    pub listing_cut: u32,
    /// Listings that did not work at all.
    pub listings_failed: u32,
    /// Windows announced by a connection that may not be asked, waiting for a listing.
    pub windows_held_back: u32,
    /// Windows waiting to be learned that were pushed out or given up on.
    pub slots_pushed_out: u32,
    /// Windows the model would not keep, or closed to make room.
    pub windows_refused: u32,
}

/// What the watcher refused, skipped or was cut short on, and how many times.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    QuestionsRefused,
    QuestionsUnanswered,
    NotAsked(u32),
    ListingCut,
    ListingFailed,
    WindowsHeldBack,
    SlotsPushedOut(u32),
    WindowsRefused(u32),
}

/// Where a change falls on the text grid: the step it is in, and the point at which what a reader
/// sees may take it in.
#[derive(Debug, Clone, Copy)]
pub struct Moment {
    pub step: u64,
    pub publish_at: Instant,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct State {
    complete: bool,
    why: Incomplete,
}

#[derive(Debug, Default)]
pub struct Completeness {
    /// What is true now.
    live: State,
    /// What a reader is shown: `live` as of the last grid point at which it was taken in.
    shown: State,
    /// When `live` is next taken in, if it differs from `shown`.
    due: Option<Instant>,
    /// The last step a refused, and an unanswered, question was counted in.
    refused_step: Option<u64>,
    unanswered_step: Option<u64>,
}

impl Completeness {
    /// What a reader is shown.
    pub fn complete(&self) -> bool {
        self.shown.complete
    }

    pub fn why(&self) -> Incomplete {
        self.shown.why
    }

    /// When what is shown next changes, if it will.
    pub fn next_due(&self) -> Option<Instant> {
        self.due
    }

    fn schedule(&mut self, at: Moment) {
        if self.live != self.shown && self.due.is_none() {
            self.due = Some(at.publish_at);
        }
    }

    /// Something was refused, skipped or cut short. A question counts once per step, whatever
    /// `n` questions were behind it.
    pub fn missed(&mut self, why: Why, at: Moment) {
        let counter = match why {
            Why::QuestionsRefused => step_once(&mut self.live.why.questions_refused, &mut self.refused_step, at.step),
            Why::QuestionsUnanswered => step_once(&mut self.live.why.questions_unanswered, &mut self.unanswered_step, at.step),
            Why::NotAsked(n) => (&mut self.live.why.not_asked_in_listing, n),
            Why::ListingCut => (&mut self.live.why.listing_cut, 1),
            Why::ListingFailed => (&mut self.live.why.listings_failed, 1),
            Why::WindowsHeldBack => (&mut self.live.why.windows_held_back, 1),
            Why::SlotsPushedOut(n) => (&mut self.live.why.slots_pushed_out, n),
            Why::WindowsRefused(n) => (&mut self.live.why.windows_refused, n),
        };
        *counter.0 = counter.0.saturating_add(counter.1);
        self.live.complete = false;
        self.schedule(at);
    }

    /// The model may be wrong in ways nothing counted: a gap, a private time, a bus that went
    /// away. Shown at once. True when this changed what is shown.
    pub fn lost(&mut self) -> bool {
        self.live.complete = false;
        std::mem::take(&mut self.shown.complete)
    }

    /// A listing asked every registered application, heard all of them, and left nothing
    /// waiting.
    pub fn heard_everything(&mut self, at: Moment) {
        self.live = State { complete: true, why: Incomplete::default() };
        self.refused_step = None;
        self.unanswered_step = None;
        self.schedule(at);
    }

    /// Take `live` in if the grid point has come. What is told: whether `complete` changed.
    pub fn publish(&mut self, now: Instant) -> Option<bool> {
        if self.due.is_none_or(|due| now < due) {
            return None;
        }
        self.due = None;
        let changed = self.shown.complete != self.live.complete;
        self.shown = self.live;
        changed.then_some(self.shown.complete)
    }
}

/// A counter that moves by one at most once per step: `n` is how many things happened.
fn step_once<'a>(counter: &'a mut u32, last: &mut Option<u64>, step: u64) -> (&'a mut u32, u32) {
    let first = last.replace(step) != Some(step);
    (counter, u32::from(first))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(step: u64) -> Moment {
        Moment { step, publish_at: Instant::now() }
    }

    fn shown_after(state: &mut Completeness) {
        state.publish(Instant::now() + std::time::Duration::from_secs(60));
    }

    #[test]
    fn it_starts_incomplete_and_only_a_full_listing_makes_it_complete() {
        let mut state = Completeness::default();
        assert!(!state.complete(), "until the first full listing");
        state.heard_everything(at(0));
        assert!(!state.complete(), "and not before the grid point");
        assert_eq!(state.publish(Instant::now() + std::time::Duration::from_secs(60)), Some(true));
        assert!(state.complete());
        state.heard_everything(at(1));
        assert_eq!(state.publish(Instant::now() + std::time::Duration::from_secs(60)), None, "saying it again is not a change");
    }

    #[test]
    fn each_kind_of_refusal_counts_and_makes_it_incomplete_at_the_grid_point() {
        let mut state = Completeness::default();
        state.heard_everything(at(0));
        shown_after(&mut state);
        state.missed(Why::NotAsked(3), at(1));
        state.missed(Why::ListingCut, at(1));
        state.missed(Why::ListingFailed, at(1));
        state.missed(Why::WindowsHeldBack, at(1));
        state.missed(Why::SlotsPushedOut(1), at(1));
        state.missed(Why::WindowsRefused(4), at(1));
        assert!(state.complete(), "not shown before the grid point");
        assert_eq!(state.publish(Instant::now() + std::time::Duration::from_secs(60)), Some(false));
        assert_eq!(state.why(), Incomplete { not_asked_in_listing: 3, listing_cut: 1, listings_failed: 1, windows_held_back: 1, slots_pushed_out: 1, windows_refused: 4, ..Incomplete::default() });
    }

    #[test]
    fn a_question_counts_once_per_step_however_many_there_were() {
        let mut state = Completeness::default();
        for _ in 0..12 {
            state.missed(Why::QuestionsRefused, at(7));
            state.missed(Why::QuestionsUnanswered, at(7));
        }
        shown_after(&mut state);
        assert_eq!((state.why().questions_refused, state.why().questions_unanswered), (1, 1));
        state.missed(Why::QuestionsRefused, at(8));
        shown_after(&mut state);
        assert_eq!(state.why().questions_refused, 2, "the next step counts again");
    }

    #[test]
    fn a_full_listing_clears_the_counters_too() {
        let mut state = Completeness::default();
        state.missed(Why::NotAsked(5), at(0));
        state.heard_everything(at(0));
        shown_after(&mut state);
        assert_eq!(state.why(), Incomplete::default());
    }

    #[test]
    fn losing_track_is_shown_at_once_and_once() {
        let mut state = Completeness::default();
        state.heard_everything(at(0));
        shown_after(&mut state);
        assert!(state.lost());
        assert!(!state.complete());
        assert!(!state.lost());
    }

    #[test]
    fn a_change_that_is_undone_before_the_grid_point_tells_nothing() {
        let mut state = Completeness::default();
        state.heard_everything(at(0));
        shown_after(&mut state);
        state.missed(Why::NotAsked(1), at(1));
        state.heard_everything(at(1));
        assert_eq!(state.publish(Instant::now() + std::time::Duration::from_secs(60)), None);
    }

    #[test]
    fn the_counters_do_not_wrap() {
        let mut state = Completeness::default();
        state.missed(Why::NotAsked(u32::MAX), at(0));
        state.missed(Why::NotAsked(7), at(0));
        shown_after(&mut state);
        assert_eq!(state.why().not_asked_in_listing, u32::MAX);
    }

    #[test]
    fn a_whole_listing_forgets_which_step_a_question_was_counted_in() {
        let mut state = Completeness::default();
        state.missed(Why::QuestionsRefused, at(3));
        state.heard_everything(at(3));
        state.missed(Why::QuestionsRefused, at(3));
        state.missed(Why::QuestionsUnanswered, at(3));
        shown_after(&mut state);
        assert_eq!(state.why().questions_refused, 1);
        assert_eq!(state.why().questions_unanswered, 1);
    }
}
