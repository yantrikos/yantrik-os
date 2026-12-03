//! What the watcher does about one window or element once a signal has been sorted: learn a
//! window, climb to the window an element is in, and tell the model what was focused, touched
//! or renamed. A child of `watch`, which owns the state these methods work on.

use std::time::Instant;

use super::{Watcher, CLIMB_LIMIT, MAX_HOPS, MAX_REMEMBERED};
use crate::asking::{ask, key_of, reference_of, within, Asked};
use crate::plan::{climb_blames_application, focus_fact};
use crate::questions::Questions;
use crate::screen::{Fact, Key, What};
use crate::signals::is_root;

impl<Q: Questions> Watcher<'_, Q> {
    /// Learn a window the model has not seen, from the window itself. Refused when its
    /// connection may not be asked now, and silent when it did not answer. An answer that there
    /// is no such window is an answer: there is nothing to learn.
    pub(super) fn learn(&mut self, key: &Key) -> Asked<()> {
        if self.sight.screen().knows(key) {
            return Asked::Answer(());
        }
        let Some(reference) = reference_of(key) else { return Asked::Answer(()) };
        match ask(self.runtime, &mut self.patience, &key.0, self.questions.window(&reference)) {
            Asked::Answer(Some(window)) => {
                self.apply(Fact::Opened(key.clone(), window));
                Asked::Answer(())
            }
            Asked::Answer(None) => Asked::Answer(()),
            Asked::Silent => Asked::Silent,
            Asked::Refused => Asked::Refused,
        }
    }

    /// Learn a window, and take it as the front if asked. A window whose question was refused or
    /// went unanswered is kept, and a listing is asked for: it does not depend on the budget, and
    /// finds the window as soon as the listing's spacing allows (#1257 review, H1; round 6, H2).
    pub(super) fn learn_or_keep(&mut self, key: Key, activate: bool) {
        if self.learn(&key) != Asked::Answer(()) {
            let now = Instant::now();
            let light = self.patience.is_light(&key.0, now);
            self.pending.refused(key, activate, light, now);
            self.relists.want();
            return;
        }
        if activate {
            self.apply(Fact::Activated(key));
        }
    }

    /// Ask again about the windows whose question was refused, before anything else, now that
    /// their connections may be asked.
    pub(super) fn retry_pending(&mut self) {
        for (key, activate) in self.pending.asks_due(Instant::now()) {
            if self.learn(&key) == Asked::Answer(()) {
                self.pending.answered(&key);
                if activate {
                    self.apply(Fact::Activated(key));
                }
            }
        }
    }

    /// The window an element is in: itself, a remembered answer, or a climb up its parents with
    /// one time limit for the whole climb.
    pub(super) fn window_of(&mut self, source: &Key) -> Option<Key> {
        if self.sight.screen().knows(source) {
            return Some(source.clone());
        }
        if let Some(found) = self.remembered.get(source) {
            return found.clone();
        }
        if !self.patience.allows(&source.0, Instant::now()) {
            // Not remembered: a quieter second may still find it.
            return None;
        }
        let deadline = Instant::now() + CLIMB_LIMIT;
        let mut current = source.clone();
        let mut found = None;
        // Whether the climb ended at the top of the tree. One that ended any other way (out of
        // time, out of hops, no answer, an answer that is not believed) did not find out that
        // there is no window, and is counted as a question that went unanswered.
        let mut at_the_top = false;
        for _ in 0..MAX_HOPS {
            let hop_started = Instant::now();
            let left = deadline.saturating_duration_since(hop_started);
            let Some(reference) = reference_of(&current) else { break };
            if left.is_zero() {
                break;
            }
            let parent = within(self.runtime, left, self.questions.parent_of(&reference));
            let now = Instant::now();
            let took = now.duration_since(hop_started);
            self.patience.spent(&source.0, took, now);
            let Some(parent) = parent else {
                // A climb that ran out of its shared limit on quick answers is not the
                // application's fault.
                if climb_blames_application(took, CLIMB_LIMIT) {
                    self.patience.timed_out(&source.0, now);
                }
                break;
            };
            // An application that says there is nothing above has answered.
            let Some(parent) = parent.map(|parent| key_of(&parent)) else {
                at_the_top = true;
                break;
            };
            // A parent on another connection is not this element's window, whatever it says.
            if parent.0 != source.0 || parent == current {
                break;
            }
            if self.sight.screen().knows(&parent) {
                found = Some(parent);
                break;
            }
            if is_root(&parent.1) || parent.1.ends_with("/null") {
                at_the_top = true;
                break;
            }
            current = parent;
        }
        if found.is_none() && !at_the_top {
            self.patience.note_unanswered();
        }
        if self.remembered.len() >= MAX_REMEMBERED {
            self.remembered.clear();
        }
        self.remembered.insert(source.clone(), found.clone());
        found
    }

    /// Something changed inside whatever `source` is in.
    pub(super) fn touched(&mut self, source: Key, what: What) {
        // Nobody is asked anything on the person's account while they are private.
        if self.private {
            return;
        }
        // An application with no window the model knows is not on screen: nothing to report. One
        // that may be being typed a password into is not asked anything either: nothing is told
        // for it, and a refusal or a silence here would be one count per key (#1257 round 6, H1).
        let app = {
            let screen = self.sight.screen();
            if screen.is_secret_for(&source.0) {
                return;
            }
            screen.app_on(&source.0).map(str::to_string)
        };
        let Some(app) = app else { return };
        let window = self.window_of(&source);
        self.apply(Fact::Touched { source, window, app, what });
    }

    pub(super) fn focused(&mut self, source: Key) {
        if self.private {
            return;
        }
        // Not learning what the element is does not leave the old focus in place: it is told as
        // an element of unknown role, which is treated as a password (`plan::focus_fact`).
        let learned = reference_of(&source).and_then(|reference| ask(self.runtime, &mut self.patience, &source.0, self.questions.role_and_name(&reference)).answer().flatten());
        let window = self.window_of(&source);
        self.apply(focus_fact(source, window, learned));
    }

    pub(super) fn renamed(&mut self, source: Key, name: Option<String>) {
        if !self.sight.screen().knows(&source) {
            return self.touched(source, What::Name);
        }
        let title = name.or_else(|| {
            let reference = reference_of(&source)?;
            ask(self.runtime, &mut self.patience, &source.0, self.questions.name_of(&reference)).answer().flatten()
        });
        if let Some(title) = title {
            self.apply(Fact::Renamed(source, title));
        }
    }
}
